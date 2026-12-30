use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use prost::Message;
use serde_json::{Value, json};
use sewa_approval::testing::Authenticator;
use sewa_approval::{Algorithm, Outcome, Pinned, Signed};
use sewa_controller::install::AgentFiles;
use sewa_controller::opamp::proto::{
    AgentDescription, AgentToServer, AnyValue, CustomMessage, KeyValue, RemoteConfigStatus,
    ServerToAgent, ServerToAgentFlags, any_value,
};
use sewa_controller::whois::{Identity, IpNet, Peer, WhoIs, WhoIsFuture};
use sewa_controller::{AppState, router, status};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

const ADMIN: &str = "192.0.2.1:50000";
const OTHER_USER: &str = "192.0.2.2:50000";
const NODE: &str = "192.0.2.3:50000";
const OFF_TAILNET: &str = "198.51.100.1:50000";

struct FakeWhoIs(HashMap<std::net::IpAddr, Identity>);

impl WhoIs for FakeWhoIs {
    fn whois(&self, peer: Peer) -> WhoIsFuture<'_> {
        let identity = self.0.get(&peer.ip()).cloned();
        Box::pin(async move { Ok(identity) })
    }
}

fn identity(login: &str, node: &str) -> Identity {
    Identity {
        login: login.to_owned(),
        node: node.to_owned(),
    }
}

fn app(pool: PgPool) -> Router {
    app_with_proxies(pool, Vec::new())
}

fn app_with_proxies(pool: PgPool, trusted_proxies: Vec<IpNet>) -> Router {
    let ip = |address: &str| address.parse::<SocketAddr>().unwrap().ip();
    let whois = FakeWhoIs(HashMap::from([
        (ip(ADMIN), identity("admin@example.com", "laptop")),
        (ip(OTHER_USER), identity("guest@example.com", "phone")),
        (ip(NODE), identity("admin@example.com", "node-1")),
    ]));
    router(AppState {
        pool,
        whois: Arc::new(whois),
        admins: Arc::new(vec!["admin@example.com".to_owned()]),
        public_url: "http://controller.example:8080".to_owned(),
        agent_files: Arc::new(
            AgentFiles::default().with_binary("x86_64-unknown-linux-musl", b"agent"),
        ),
        trusted_proxies: Arc::new(trusted_proxies),
    })
}

async fn call(app: &Router, from: &str, request: Request<Body>) -> (StatusCode, Vec<u8>) {
    let mut request = request;
    request
        .extensions_mut()
        .insert(ConnectInfo(from.parse::<SocketAddr>().unwrap()));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, body.to_vec())
}

async fn json_call(
    app: &Router,
    from: &str,
    method: &str,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.map_or_else(Body::empty, |body| Body::from(body.to_string())))
        .unwrap();
    let (status, body) = call(app, from, request).await;
    let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    (status, value)
}

async fn create_host(app: &Router, name: &str) -> (String, String) {
    let (status, created) = json_call(
        app,
        ADMIN,
        "POST",
        "/api/hosts",
        Some(json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let command = created["install_command"].as_str().unwrap();
    let token = command
        .rsplit(' ')
        .next()
        .unwrap()
        .trim_matches('\'')
        .to_owned();
    (created["host"]["id"].as_str().unwrap().to_owned(), token)
}

async fn enroll(app: &Router, from: &str, token: &str) -> (StatusCode, String) {
    let request = Request::post("/v1/enroll")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(json!({ "token": token }).to_string()))
        .unwrap();
    let (status, body) = call(app, from, request).await;
    (status, String::from_utf8(body).unwrap().trim().to_owned())
}

fn attribute(key: &str, value: &str) -> KeyValue {
    KeyValue {
        key: key.to_owned(),
        value: Some(AnyValue {
            value: Some(any_value::Value::StringValue(value.to_owned())),
        }),
    }
}

fn report(instance: Uuid, described: bool) -> AgentToServer {
    report_os(instance, described, "linux")
}

fn report_os(instance: Uuid, described: bool, os: &str) -> AgentToServer {
    AgentToServer {
        instance_uid: instance.as_bytes().to_vec(),
        agent_description: described.then(|| AgentDescription {
            identifying_attributes: vec![attribute("service.version", "0.1.0")],
            non_identifying_attributes: vec![
                attribute("host.name", "node-1"),
                attribute("os.type", os),
                attribute("host.arch", "amd64"),
                attribute("process.owner", "root"),
            ],
        }),
        ..Default::default()
    }
}

async fn opamp(app: &Router, credential: &str, message: &AgentToServer) -> (StatusCode, Vec<u8>) {
    let request = Request::post("/v1/opamp")
        .header(header::CONTENT_TYPE, "application/x-protobuf")
        .header(header::AUTHORIZATION, format!("Bearer {credential}"))
        .body(Body::from(message.encode_to_vec()))
        .unwrap();
    call(app, NODE, request).await
}

async fn events(pool: &PgPool, host: &str) -> Vec<String> {
    sqlx::query_scalar("SELECT kind FROM events WHERE host_id = $1::uuid ORDER BY id")
        .bind(host)
        .fetch_all(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn only_admins_on_the_tailnet_use_the_api(pool: PgPool) {
    let app = app(pool);
    let (status, body) = json_call(&app, OTHER_USER, "GET", "/api/hosts", None).await;
    assert_eq!(
        (status, body),
        (StatusCode::FORBIDDEN, json!({ "error": "not_admin" }))
    );
    let (status, body) = json_call(&app, OFF_TAILNET, "GET", "/api/hosts", None).await;
    assert_eq!(
        (status, body),
        (StatusCode::FORBIDDEN, json!({ "error": "not_tailnet" }))
    );
    let (status, body) = json_call(&app, ADMIN, "GET", "/api/hosts", None).await;
    assert_eq!((status, body), (StatusCode::OK, json!([])));
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn instance_identifies_the_controller_and_the_caller(pool: PgPool) {
    let (status, instance) = json_call(&app(pool), ADMIN, "GET", "/api/instance", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(instance["address"], ORIGIN);
    assert_eq!(instance["login"], "admin@example.com");
    assert_eq!(instance["version"], env!("CARGO_PKG_VERSION"));
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_new_host_waits_with_an_install_command(pool: PgPool) {
    let app = app(pool.clone());
    let (status, created) = json_call(
        &app,
        ADMIN,
        "POST",
        "/api/hosts",
        Some(json!({ "name": "node-1" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["host"]["status"], "waiting");
    assert_eq!(created["host"]["os"], Value::Null);
    assert!(
        created["install_command"]
            .as_str()
            .unwrap()
            .starts_with("curl -fsSL 'http://controller.example:8080/install' | sudo sh -s -- '")
    );
    let (_, hosts) = json_call(&app, ADMIN, "GET", "/api/hosts", None).await;
    assert_eq!(hosts[0]["name"], "node-1");
    assert_eq!(hosts[0]["os"], Value::Null);
    assert_eq!(hosts[0]["status"], "waiting");
    assert_eq!(hosts[0]["agent"], Value::Null);
    let id = created["host"]["id"].as_str().unwrap();
    assert_eq!(events(&pool, id).await, ["host.created"]);

    let (status, body) = json_call(
        &app,
        ADMIN,
        "POST",
        "/api/hosts",
        Some(json!({ "name": "node-1" })),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::CONFLICT, json!({ "error": "name_taken" }))
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_token_enrolls_once_from_the_tailnet(pool: PgPool) {
    let app = app(pool.clone());
    let (id, token) = create_host(&app, "node-1").await;
    assert_eq!(
        enroll(&app, OFF_TAILNET, &token).await.0,
        StatusCode::FORBIDDEN
    );
    let (status, credential) = enroll(&app, NODE, &token).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!credential.is_empty());
    assert_eq!(enroll(&app, NODE, &token).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        enroll(&app, NODE, "unknown").await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(events(&pool, &id).await, ["host.created", "host.enrolled"]);
    let stored: Vec<u8> = sqlx::query_scalar("SELECT credential_hash FROM agent_credentials")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_ne!(stored, credential.as_bytes());
    let (_, hosts) = json_call(&app, ADMIN, "GET", "/api/hosts", None).await;
    assert_eq!(hosts[0]["status"], "disconnected");
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn an_expired_token_does_not_enroll(pool: PgPool) {
    let app = app(pool.clone());
    let (_, token) = create_host(&app, "node-1").await;
    sqlx::query("UPDATE install_tokens SET expires_at = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(enroll(&app, NODE, &token).await.0, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn reports_connect_the_host_until_it_goes_quiet(pool: PgPool) {
    let app = app(pool.clone());
    let (id, token) = create_host(&app, "node-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    let instance = Uuid::new_v4();

    assert_eq!(
        opamp(&app, "wrong", &report(instance, true)).await.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, body) = opamp(&app, &credential, &report(instance, true)).await;
    assert_eq!(status, StatusCode::OK);
    let answer = ServerToAgent::decode(&body[..]).unwrap();
    assert_eq!(answer.instance_uid, instance.as_bytes().to_vec());
    assert_eq!(answer.flags, 0);
    assert_eq!(
        opamp(&app, &credential, &report(instance, false)).await.0,
        StatusCode::OK
    );

    let (_, hosts) = json_call(&app, ADMIN, "GET", "/api/hosts", None).await;
    assert_eq!(hosts[0]["status"], "connected");
    assert_eq!(
        hosts[0]["agent"],
        json!({ "version": "0.1.0", "hostname": "node-1", "os": "linux", "arch": "amd64", "user": "root" })
    );

    let (_, body) = opamp(&app, &credential, &report(Uuid::new_v4(), false)).await;
    assert_eq!(
        ServerToAgent::decode(&body[..]).unwrap().flags,
        ServerToAgentFlags::ReportFullState as u64
    );

    assert_eq!(status::sweep(&pool).await.unwrap(), 0);
    sqlx::query("UPDATE hosts SET last_seen_at = now() - interval '91 seconds'")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(status::sweep(&pool).await.unwrap(), 1);
    assert_eq!(status::sweep(&pool).await.unwrap(), 0);
    let (_, hosts) = json_call(&app, ADMIN, "GET", "/api/hosts", None).await;
    assert_eq!(hosts[0]["status"], "disconnected");

    assert_eq!(
        opamp(&app, &credential, &report(instance, true)).await.0,
        StatusCode::OK
    );
    assert_eq!(
        events(&pool, &id).await,
        [
            "host.created",
            "host.enrolled",
            "host.connected",
            "host.disconnected",
            "host.offline",
            "host.connected"
        ]
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_revoked_credential_is_refused(pool: PgPool) {
    let app = app(pool.clone());
    let (_, token) = create_host(&app, "node-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    sqlx::query("UPDATE agent_credentials SET revoked_at = now()")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        opamp(&app, &credential, &report(Uuid::new_v4(), true))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn events_are_append_only(pool: PgPool) {
    let app = app(pool.clone());
    create_host(&app, "node-1").await;
    assert!(
        sqlx::query("DELETE FROM events")
            .execute(&pool)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("UPDATE events SET kind = 'host.enrolled'")
            .execute(&pool)
            .await
            .is_err()
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn serves_the_script_and_the_binaries(pool: PgPool) {
    let app = app(pool);
    let (status, script) = call(
        &app,
        OFF_TAILNET,
        Request::get("/install").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let script = String::from_utf8(script).unwrap();
    assert!(script.contains("x86_64-unknown-linux-musl) sum='"));
    let (status, binary) = call(
        &app,
        OFF_TAILNET,
        Request::get("/files/sewa-agent-x86_64-unknown-linux-musl")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(
        (status, binary.as_slice()),
        (StatusCode::OK, b"agent".as_slice())
    );
    let (status, _) = call(
        &app,
        OFF_TAILNET,
        Request::get("/files/other").body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_host_reads_with_its_events_newest_first(pool: PgPool) {
    let app = app(pool);
    let (id, token) = create_host(&app, "node-1").await;
    enroll(&app, NODE, &token).await;

    let (status, host) = json_call(&app, ADMIN, "GET", &format!("/api/hosts/{id}"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(host["name"], "node-1");
    assert_eq!(host["status"], "disconnected");

    let uri = format!("/api/hosts/{id}/events");
    let (status, events) = json_call(&app, ADMIN, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::OK);
    let kinds: Vec<&str> = events
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["host.enrolled", "host.created"]);
    assert_eq!(events[1]["data"], json!({ "name": "node-1" }));
    assert!(events[1]["at"].is_string());

    let (status, _) = json_call(&app, OTHER_USER, "GET", &uri, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    for uri in [
        format!("/api/hosts/{}", Uuid::new_v4()),
        format!("/api/hosts/{}/events", Uuid::new_v4()),
        "/api/hosts/not-an-id".to_owned(),
        "/api/unknown".to_owned(),
    ] {
        let (status, body) = json_call(&app, ADMIN, "GET", &uri, None).await;
        assert_eq!(
            (status, body),
            (StatusCode::NOT_FOUND, json!({ "error": "not_found" })),
            "{uri}"
        );
    }
}

async fn create_role(app: &Router, name: &str) -> String {
    let (status, role) = json_call(
        app,
        ADMIN,
        "POST",
        "/api/roles",
        Some(json!({ "name": name })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    role["id"].as_str().unwrap().to_owned()
}

async fn save_role(app: &Router, role: &str, body: Value) -> (StatusCode, Value) {
    json_call(app, ADMIN, "PUT", &format!("/api/roles/{role}"), Some(body)).await
}

async fn host_edits(app: &Router, host: &str, edits: Value) -> (StatusCode, Value) {
    json_call(
        app,
        ADMIN,
        "POST",
        &format!("/api/hosts/{host}/edits"),
        Some(json!({ "edits": edits })),
    )
    .await
}

async fn host_state(app: &Router, host: &str) -> Value {
    let (status, state) =
        json_call(app, ADMIN, "GET", &format!("/api/hosts/{host}/state"), None).await;
    assert_eq!(status, StatusCode::OK, "{state}");
    state
}

fn plan_message(instance: Uuid, plan: Value) -> AgentToServer {
    AgentToServer {
        custom_message: Some(CustomMessage {
            capability: "io.sewa.plan".to_owned(),
            r#type: "plan".to_owned(),
            data: plan.to_string().into_bytes(),
        }),
        ..report(instance, false)
    }
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn roles_are_created_with_their_items(pool: PgPool) {
    let app = app(pool.clone());
    let jq = json!({ "kind": "package", "name": "jq", "version": "latest", "os": null });
    let node = json!({ "kind": "tool", "name": "node", "version": "22", "os": null });
    let (status, role) = json_call(
        &app,
        ADMIN,
        "POST",
        "/api/roles",
        Some(json!({ "name": "devtools", "items": [node, jq] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{role}");
    assert_eq!(role["items"], json!([jq, node]));
    let id = role["id"].as_str().unwrap();
    let (status, read) = json_call(&app, ADMIN, "GET", &format!("/api/roles/{id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["items"], json!([jq, node]));
    let data: Value = sqlx::query_scalar("SELECT data FROM events WHERE kind = 'role.created'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(data["items"], json!([jq, node]));

    for (items, error) in [
        (
            json!([{ "kind": "tool", "name": "node", "version": "absent" }]),
            "invalid_item",
        ),
        (json!([jq, jq]), "duplicate_item"),
    ] {
        let (status, body) = json_call(
            &app,
            ADMIN,
            "POST",
            "/api/roles",
            Some(json!({ "name": "other", "items": items })),
        )
        .await;
        assert_eq!(
            (status, body),
            (StatusCode::BAD_REQUEST, json!({ "error": error }))
        );
    }
    let roles: i64 = sqlx::query_scalar("SELECT count(*) FROM roles WHERE name = 'other'")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(roles, 0);
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn roles_save_directly_and_record_what_changed(pool: PgPool) {
    let app = app(pool.clone());
    let role = create_role(&app, "base").await;
    let (status, body) = json_call(
        &app,
        ADMIN,
        "POST",
        "/api/roles",
        Some(json!({ "name": "base" })),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::CONFLICT, json!({ "error": "name_taken" }))
    );

    let jq = json!({ "kind": "package", "name": "jq", "version": "latest", "os": null });
    let node = json!({ "kind": "tool", "name": "node", "version": "24", "os": "macos" });
    let (status, saved) =
        save_role(&app, &role, json!({ "name": "base", "items": [jq, node] })).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["items"], json!([jq, node]));

    for (body, error) in [
        (
            json!({ "name": "base", "items": [{ "kind": "tool", "name": "node", "version": "absent" }] }),
            "invalid_item",
        ),
        (
            json!({ "name": "base", "items": [{ "kind": "tool", "name": "node", "version": "1", "os": "windows" }] }),
            "invalid_item",
        ),
        (
            json!({ "name": "base", "items": [jq, jq] }),
            "duplicate_item",
        ),
        (json!({ "name": "two words", "items": [] }), "invalid_name"),
    ] {
        let (status, body) = save_role(&app, &role, body).await;
        assert_eq!(
            (status, body),
            (StatusCode::BAD_REQUEST, json!({ "error": error }))
        );
    }

    let (status, saved) = save_role(
        &app,
        &role,
        json!({ "name": "devtools", "items": [{ "kind": "tool", "name": "node", "version": "22", "os": "macos" }] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["name"], "devtools");
    let data: Vec<Value> =
        sqlx::query_scalar("SELECT data FROM events WHERE kind = 'role.saved' ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(data.len(), 2);
    assert_eq!(data[1]["renamed_from"], "base");
    assert_eq!(data[1]["removed"][0]["name"], "jq");
    assert_eq!(data[1]["changed"][0]["version"], "22");
    assert_eq!(data[1]["added"], json!([]));

    let (_, edits) = json_call(&app, ADMIN, "GET", "/api/syncs/edits", None).await;
    assert_eq!(edits["since"], Value::Null);
    assert_eq!(edits["edits"].as_array().unwrap().len(), 2);
    assert_eq!(edits["edits"][1]["role"]["name"], "devtools");
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn latest_is_stored_in_lower_case_whatever_the_client_sends(pool: PgPool) {
    let app = app(pool.clone());
    let role = create_role(&app, "base").await;
    let items: Vec<Value> = ["Latest", "LATEST", " Latest "]
        .iter()
        .enumerate()
        .map(|(i, version)| json!({ "kind": "package", "name": format!("p{i}"), "version": version }))
        .collect();
    let (status, saved) = save_role(&app, &role, json!({ "name": "base", "items": items })).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let stored: Vec<String> =
        sqlx::query_scalar("SELECT version FROM role_items WHERE name LIKE 'p%' ORDER BY name")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(stored, ["latest", "latest", "latest"]);

    let (host, _) = create_host(&app, "box").await;
    let (status, body) = host_edits(
        &app,
        &host,
        json!([{ "op": "host_item_set", "kind": "package", "name": "jq", "version": "Latest" }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let adjusted: Vec<String> = sqlx::query_scalar("SELECT version FROM host_adjustments")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(adjusted, ["latest"]);
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn the_bootstrap_role_is_built_in(pool: PgPool) {
    let app = app(pool.clone());
    let (_, roles) = json_call(&app, ADMIN, "GET", "/api/roles", None).await;
    let bootstrap = &roles[0];
    assert_eq!(bootstrap["name"], "bootstrap");
    assert_eq!(bootstrap["builtin"], true);
    assert_eq!(
        bootstrap["items"],
        json!([{ "kind": "package", "name": "mise", "version": "latest", "os": null }])
    );
    let id = bootstrap["id"].as_str().unwrap();
    for saved in [
        json!({ "name": "base", "items": [] }),
        json!({ "name": "bootstrap", "items": [] }),
        json!({ "name": "bootstrap", "items": [
            { "kind": "package", "name": "mise", "version": "2026.1.0" }
        ] }),
        json!({ "name": "bootstrap", "items": [
            { "kind": "package", "name": "mise", "version": "latest" },
            { "kind": "package", "name": "git", "version": "latest" }
        ] }),
        json!({ "name": "bootstrap", "items": [
            { "kind": "package", "name": "mise", "version": "latest" }
        ] }),
    ] {
        let (status, body) = save_role(&app, id, saved).await;
        assert_eq!(
            (status, body),
            (StatusCode::CONFLICT, json!({ "error": "builtin_role" }))
        );
    }
    let (_, roles) = json_call(&app, ADMIN, "GET", "/api/roles", None).await;
    assert_eq!(roles[0]["items"], bootstrap["items"]);
    let (linux, token) = create_host(&app, "build-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    opamp(&app, &credential, &report(Uuid::new_v4(), true)).await;
    let (mac, token) = create_host(&app, "mac-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    opamp(
        &app,
        &credential,
        &report_os(Uuid::new_v4(), true, "darwin"),
    )
    .await;
    let mac = mac.as_str();
    let config = host_state(&app, &linux).await["config"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(config.contains("\"pacman:mise\" = \"latest\""), "{config}");
    let config = host_state(&app, mac).await["config"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(config.contains("\"brew:mise\" = \"latest\""), "{config}");

    let (status, body) = json_call(
        &app,
        ADMIN,
        "POST",
        &format!("/api/hosts/{linux}/drift/adopt"),
        Some(json!({ "package": "git", "role": id })),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::CONFLICT, json!({ "error": "builtin_role" }))
    );

    let (status, body) = host_edits(
        &app,
        &linux,
        json!([{ "op": "host_role_remove", "role": id }]),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::BAD_REQUEST, json!({ "error": "unknown_role" }))
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn the_agent_reports_the_hosts_os(pool: PgPool) {
    let app = app(pool);
    let (host, token) = create_host(&app, "build-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    let uri = format!("/api/hosts/{host}");
    let os = |app: Router, uri: String| async move {
        json_call(&app, ADMIN, "GET", &uri, None).await.1["os"].clone()
    };
    assert_eq!(os(app.clone(), uri.clone()).await, Value::Null);

    let instance = Uuid::new_v4();
    let (status, body) = opamp(&app, &credential, &report_os(instance, true, "darwin")).await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let remote = ServerToAgent::decode(&body[..])
        .unwrap()
        .remote_config
        .unwrap();
    let config =
        String::from_utf8_lossy(&remote.config.unwrap().config_map["current"].body).into_owned();
    assert!(config.contains("\"brew:mise\" = \"latest\""), "{config}");
    assert_eq!(os(app.clone(), uri.clone()).await, "macos");

    opamp(&app, &credential, &report_os(instance, true, "linux")).await;
    assert_eq!(os(app.clone(), uri.clone()).await, "linux");
    opamp(&app, &credential, &report_os(instance, false, "darwin")).await;
    opamp(&app, &credential, &report_os(instance, true, "freebsd")).await;
    assert_eq!(os(app.clone(), uri.clone()).await, "linux");
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn hosts_get_roles_and_items_for_their_os(pool: PgPool) {
    let app = app(pool.clone());
    let (host, token) = create_host(&app, "build-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    opamp(&app, &credential, &report(Uuid::new_v4(), true)).await;
    let role = create_role(&app, "base").await;
    save_role(
        &app,
        &role,
        json!({ "name": "base", "items": [
            { "kind": "package", "name": "jq", "version": "latest" },
            { "kind": "package", "name": "brew-cask:firefox", "version": "latest", "os": "macos" },
            { "kind": "tool", "name": "node", "version": "24", "os": "linux" }
        ] }),
    )
    .await;
    let (status, state) = host_edits(
        &app,
        &host,
        json!([
            { "op": "host_role_add", "role": role },
            { "op": "host_item_set", "kind": "package", "name": "sl", "version": "latest" }
        ]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{state}");
    assert_eq!(state["roles"][0]["name"], "base");
    let config = state["config"].as_str().unwrap();
    assert!(config.contains("\"jq\" = \"latest\""), "{config}");
    assert!(config.contains("\"sl\" = \"latest\""), "{config}");
    assert!(config.contains("\"node\" = \"24\""), "{config}");
    assert!(!config.contains("firefox"), "{config}");

    let (status, body) = host_edits(
        &app,
        &host,
        json!([{ "op": "host_role_add", "role": Uuid::new_v4() }]),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::BAD_REQUEST, json!({ "error": "unknown_role" }))
    );
    let (status, body) = host_edits(
        &app,
        &host,
        json!([{ "op": "host_item_set", "kind": "tool", "name": "node", "version": "absent" }]),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::BAD_REQUEST, json!({ "error": "invalid_edit" }))
    );
    let (status, state) = host_edits(
        &app,
        &host,
        json!([{ "op": "host_role_remove", "role": role }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(state["roles"], json!([]));
    let kinds = events(&pool, &host).await;
    assert_eq!(
        kinds
            .iter()
            .filter(|kind| kind.starts_with("host.") && kind.ends_with("_set"))
            .cloned()
            .collect::<Vec<_>>(),
        ["host.roles_set", "host.items_set", "host.roles_set"]
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn the_host_list_has_each_hosts_roles_without_the_built_in_one(pool: PgPool) {
    let app = app(pool);
    let (first, _) = create_host(&app, "build-1").await;
    let (_second, _) = create_host(&app, "build-2").await;
    let web = create_role(&app, "web").await;
    let db = create_role(&app, "db").await;
    let (status, body) = host_edits(
        &app,
        &first,
        json!([{ "op": "host_role_add", "role": web }, { "op": "host_role_add", "role": db }]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (status, hosts) = json_call(&app, ADMIN, "GET", "/api/hosts", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        hosts[0]["roles"],
        json!([{ "id": db, "name": "db" }, { "id": web, "name": "web" }])
    );
    assert_eq!(hosts[1]["roles"], json!([]));
    assert_eq!(hosts[0]["name"], "build-1");
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn the_agent_gets_its_config_and_reports_plans(pool: PgPool) {
    let app = app(pool.clone());
    let (host, token) = create_host(&app, "build-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    let instance = Uuid::new_v4();
    let role = create_role(&app, "base").await;
    host_edits(
        &app,
        &host,
        json!([{ "op": "host_role_add", "role": role }]),
    )
    .await;
    save_role(
        &app,
        &role,
        json!({ "name": "base", "items": [{ "kind": "package", "name": "jq", "version": "latest" }] }),
    )
    .await;

    let (_, body) = opamp(&app, &credential, &report(instance, true)).await;
    let remote = ServerToAgent::decode(&body[..])
        .unwrap()
        .remote_config
        .unwrap();
    let configs = remote.config.unwrap().config_map;
    assert_eq!(configs.keys().collect::<Vec<_>>(), ["current"]);
    let current = &configs["current"];
    assert_eq!(current.content_type, "application/toml");
    let body = String::from_utf8_lossy(&current.body).into_owned();
    assert!(body.contains("\"jq\" = \"latest\""), "{body}");
    assert_eq!(body, host_state(&app, &host).await["config"]);

    let mut known = report(instance, false);
    known.remote_config_status = Some(RemoteConfigStatus {
        last_remote_config_hash: remote.config_hash.clone(),
        ..Default::default()
    });
    let (_, answer) = opamp(&app, &credential, &known).await;
    assert!(
        ServerToAgent::decode(&answer[..])
            .unwrap()
            .remote_config
            .is_none()
    );

    let config_hash = sewa_controller::desired::hash(&body);
    let plan = json!({
        "resources": [{ "id": { "kind": "package", "name": "pacman:jq" }, "action": "create" }],
        "summary": { "create": 1 }
    });
    let (status, _) = opamp(
        &app,
        &credential,
        &plan_message(
            instance,
            json!({ "config": "current", "config_hash": config_hash, "plan_hash": "p1", "exit_code": 2, "plan": plan, "error": null }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let state = host_state(&app, &host).await;
    assert_eq!(state["drift"]["plan"], plan);
    assert_eq!(state["drift"]["stale"], false);
    let (status, _) = opamp(
        &app,
        &credential,
        &plan_message(
            instance,
            json!({ "config": format!("change/{}", Uuid::new_v4()), "config_hash": "x", "plan_hash": "p9", "exit_code": 2, "plan": {}, "error": null }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    save_role(
        &app,
        &role,
        json!({ "name": "base", "items": [{ "kind": "package", "name": "git", "version": "latest" }] }),
    )
    .await;
    assert_eq!(host_state(&app, &host).await["drift"]["stale"], true);
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn drift_is_recorded_once_and_undeclared_packages_show(pool: PgPool) {
    let app = app(pool.clone());
    let (host, token) = create_host(&app, "node-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    let instance = Uuid::new_v4();
    opamp(&app, &credential, &report(instance, true)).await;
    let role = create_role(&app, "base").await;
    sqlx::query("INSERT INTO role_items VALUES ($1::uuid, 'package', 'jq', 'latest')")
        .bind(&role)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO host_roles VALUES ($1::uuid, $2::uuid)")
        .bind(&host)
        .bind(&role)
        .execute(&pool)
        .await
        .unwrap();

    let current = |exit_code: i32, plan_hash: &str| {
        plan_message(
            instance,
            json!({
                "config": "current", "config_hash": "c", "plan_hash": plan_hash,
                "exit_code": exit_code, "plan": { "resources": [] }, "error": null,
                "explicit": { "manager": "pacman", "packages": ["git", "jq", "sl"] }
            }),
        )
    };
    for message in [
        current(2, "a"),
        current(2, "a"),
        current(0, "z"),
        current(2, "a"),
        current(2, "b"),
    ] {
        assert_eq!(opamp(&app, &credential, &message).await.0, StatusCode::OK);
    }
    let drifts = events(&pool, &host)
        .await
        .into_iter()
        .filter(|kind| kind == "drift.detected")
        .count();
    assert_eq!(drifts, 3);

    let (_, state) = json_call(
        &app,
        ADMIN,
        "GET",
        &format!("/api/hosts/{host}/state"),
        None,
    )
    .await;
    assert_eq!(state["roles"][0]["name"], "base");
    assert_eq!(state["drift"]["status"], "drift");
    assert_eq!(state["drift"]["plan_hash"], "b");
    assert_eq!(state["undeclared"]["manager"], "pacman");
    assert_eq!(state["undeclared"]["packages"], json!(["git", "sl"]));
    assert_eq!(state["undeclared"]["explicit_count"], 3);
    assert_eq!(state["drift"]["received_at"], Value::Null);
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn reports_kept_while_offline_keep_their_time(pool: PgPool) {
    let app = app(pool.clone());
    let (host, token) = create_host(&app, "web-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    let instance = Uuid::new_v4();
    opamp(&app, &credential, &report(instance, true)).await;
    let last_seen: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
        "UPDATE hosts SET last_seen_at = now() - interval '1 hour' RETURNING last_seen_at",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let now = chrono::Utc::now();
    let ago = |minutes: i64| now - chrono::Duration::minutes(minutes);
    let plan = |exit_code: i32, plan_hash: &str, at: chrono::DateTime<chrono::Utc>| {
        plan_message(
            instance,
            json!({
                "config": "current", "config_hash": "c", "plan_hash": plan_hash,
                "exit_code": exit_code, "plan": { "summary": { "drifted": 1 } },
                "error": null,
                "explicit": { "manager": "pacman", "packages": ["sl"] },
                "at": at.timestamp_millis(),
            }),
        )
    };
    for message in [
        plan(2, "a", ago(30)),
        plan(2, "a", ago(20)),
        plan(0, "z", ago(40)),
    ] {
        assert_eq!(opamp(&app, &credential, &message).await.0, StatusCode::OK);
    }

    let (_, state) = json_call(
        &app,
        ADMIN,
        "GET",
        &format!("/api/hosts/{host}/state"),
        None,
    )
    .await;
    assert_eq!(state["drift"]["status"], "drift");
    let time = |value: &Value| {
        chrono::DateTime::parse_from_rfc3339(value.as_str().unwrap())
            .unwrap()
            .timestamp_millis()
    };
    assert_eq!(
        time(&state["drift"]["reported_at"]),
        ago(20).timestamp_millis()
    );
    assert!(time(&state["drift"]["received_at"]) >= now.timestamp_millis());
    assert_eq!(
        time(&state["undeclared"]["reported_at"]),
        ago(20).timestamp_millis()
    );

    let (_, history) = json_call(
        &app,
        ADMIN,
        "GET",
        &format!("/api/hosts/{host}/events"),
        None,
    )
    .await;
    let history = history.as_array().unwrap();
    assert!(history.is_sorted_by(|a, b| time(&a["at"]) >= time(&b["at"])));
    let kinds: Vec<&str> = history
        .iter()
        .map(|event| event["kind"].as_str().unwrap())
        .filter(|kind| ["drift.detected", "host.offline"].contains(kind))
        .collect();
    assert_eq!(kinds, ["drift.detected", "host.offline"]);
    let find = |kind: &str| history.iter().find(|event| event["kind"] == kind).unwrap();
    let drift = find("drift.detected");
    assert_eq!(time(&drift["at"]), ago(30).timestamp_millis());
    assert!(time(&drift["data"]["received_at"]) >= now.timestamp_millis());
    let offline = find("host.offline");
    assert_eq!(time(&offline["at"]), last_seen.timestamp_millis());
    assert_eq!(time(&offline["data"]["from"]), last_seen.timestamp_millis());

    let ahead = now + chrono::Duration::hours(1);
    opamp(&app, &credential, &plan(0, "z", ahead)).await;
    let (_, state) = json_call(
        &app,
        ADMIN,
        "GET",
        &format!("/api/hosts/{host}/state"),
        None,
    )
    .await;
    assert!(time(&state["drift"]["reported_at"]) <= chrono::Utc::now().timestamp_millis());
    assert_eq!(state["drift"]["received_at"], Value::Null);
}

const RP_ID: &str = "controller.example";
const ORIGIN: &str = "http://controller.example:8080";

fn passkey() -> Authenticator {
    Authenticator::generate(Algorithm::MlDsa87, 1)
}

async fn register_passkey(app: &Router, key: &Authenticator, origin: &str) -> (StatusCode, Value) {
    let (status, options) = json_call(app, ADMIN, "POST", "/api/passkeys/options", None).await;
    assert_eq!(status, StatusCode::OK, "{options}");
    assert_eq!(options["rp"]["id"], RP_ID);
    assert_eq!(options["algorithms"], json!([-49, -50, -48, -35, -257]));
    let challenge = sewa_approval::decode(options["challenge"].as_str().unwrap()).unwrap();
    let client_data = Authenticator::client_data("webauthn.create", &challenge, origin);
    let authenticator_data = key.registration_data(RP_ID);
    json_call(
        app,
        ADMIN,
        "POST",
        "/api/passkeys",
        Some(json!({
            "name": "laptop",
            "credential_id": sewa_approval::encode(&key.id),
            "algorithm": key.algorithm().cose(),
            "authenticator_data": sewa_approval::encode(&authenticator_data),
            "client_data_json": sewa_approval::encode(&client_data),
        })),
    )
    .await
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn passkeys_register_and_get_pinned_at_install(pool: PgPool) {
    let app = app(pool.clone());
    let key = passkey();
    let (_, script) = call(
        &app,
        NODE,
        Request::get("/install").body(Body::empty()).unwrap(),
    )
    .await;
    assert!(String::from_utf8(script).unwrap().contains(r#""keys":[]"#));

    let (status, body) = register_passkey(&app, &key, "https://evil.example.com").await;
    assert_eq!(
        (status, body),
        (StatusCode::BAD_REQUEST, json!({ "error": "wrong_origin" }))
    );
    let (status, created) = register_passkey(&app, &key, ORIGIN).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["login"], "admin@example.com");
    let (status, body) = register_passkey(&app, &key, ORIGIN).await;
    assert_eq!(
        (status, body),
        (StatusCode::CONFLICT, json!({ "error": "passkey_exists" }))
    );
    let (_, list) = json_call(&app, ADMIN, "GET", "/api/passkeys", None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["credential_id"], sewa_approval::encode(&key.id));

    let (_, script) = call(
        &app,
        NODE,
        Request::get("/install").body(Body::empty()).unwrap(),
    )
    .await;
    let script = String::from_utf8(script).unwrap();
    assert!(script.contains(&key.public_key()), "{script}");
    assert!(script.contains(r#""algorithm":-50"#), "{script}");
    assert!(script.contains(r#""rp_id":"controller.example""#));
    let (status, approvers) = json_call(&app, NODE, "GET", "/approvers", None).await;
    assert_eq!(status, StatusCode::OK);
    let approvers: Pinned = serde_json::from_value(approvers).unwrap();
    assert_eq!(approvers.rp_id, RP_ID);
    assert_eq!(approvers.keys, vec![key.approver("admin@example.com")]);
    let kinds: Vec<String> = sqlx::query_scalar("SELECT kind FROM events ORDER BY id")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(kinds.contains(&"passkey.registered".to_owned()));
}

async fn plan_current(
    app: &Router,
    host: &str,
    credential: &str,
    instance: Uuid,
    exit_code: i32,
    plan_hash: &str,
) {
    let config = host_state(app, host).await["config"]
        .as_str()
        .unwrap()
        .to_owned();
    let config_hash = sewa_controller::desired::hash(&config);
    let (status, _) = opamp(
        app,
        credential,
        &plan_message(
            instance,
            json!({ "config": "current", "config_hash": config_hash, "plan_hash": plan_hash, "exit_code": exit_code, "plan": {}, "error": null }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

async fn planned_host(app: &Router, name: &str) -> (String, String, Uuid) {
    let (host, token) = create_host(app, name).await;
    let (_, credential) = enroll(app, NODE, &token).await;
    let instance = Uuid::new_v4();
    opamp(app, &credential, &report(instance, true)).await;
    let role = create_role(app, &format!("{name}-role")).await;
    save_role(
        app,
        &role,
        json!({ "name": format!("{name}-role"), "items": [{ "kind": "package", "name": "jq", "version": "latest" }] }),
    )
    .await;
    host_edits(app, &host, json!([{ "op": "host_role_add", "role": role }])).await;
    plan_current(app, &host, &credential, instance, 2, "p1").await;
    (host, credential, instance)
}

async fn start_sync(app: &Router, hosts: Value) -> String {
    let (status, sync) = json_call(
        app,
        ADMIN,
        "POST",
        "/api/syncs",
        Some(json!({ "hosts": hosts })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{sync}");
    sync["id"].as_str().unwrap().to_owned()
}

async fn get_sync(app: &Router, id: &str) -> Value {
    let (status, sync) = json_call(app, ADMIN, "GET", &format!("/api/syncs/{id}"), None).await;
    assert_eq!(status, StatusCode::OK, "{sync}");
    sync
}

fn outcome_message(instance: Uuid, outcome: &Outcome) -> AgentToServer {
    AgentToServer {
        custom_message: Some(CustomMessage {
            capability: "io.sewa.approval".to_owned(),
            r#type: "result".to_owned(),
            data: serde_json::to_vec(outcome).unwrap(),
        }),
        ..report(instance, false)
    }
}

async fn sent_approval(app: &Router, credential: &str, instance: Uuid) -> Option<Signed> {
    let (_, body) = opamp(app, credential, &report(instance, false)).await;
    let custom = ServerToAgent::decode(&body[..]).unwrap().custom_message?;
    assert_eq!(custom.capability, "io.sewa.approval");
    assert_eq!(custom.r#type, "approval");
    Some(serde_json::from_slice(&custom.data).unwrap())
}

async fn approve_with(
    app: &Router,
    id: &str,
    key: &Authenticator,
    hosts: Option<Value>,
) -> (StatusCode, Value) {
    let only = json!({ "hosts": hosts });
    let (status, options) = json_call(
        app,
        ADMIN,
        "POST",
        &format!("/api/syncs/{id}/approval"),
        Some(only),
    )
    .await;
    if status != StatusCode::OK {
        return (status, options);
    }
    let challenge = sewa_approval::decode(options["challenge"].as_str().unwrap()).unwrap();
    let mut body = serde_json::to_value(key.assert(RP_ID, ORIGIN, &challenge)).unwrap();
    body["approval_id"] = options["approval_id"].clone();
    body["hosts"] = hosts.unwrap_or(Value::Null);
    json_call(
        app,
        ADMIN,
        "POST",
        &format!("/api/syncs/{id}/approve"),
        Some(body),
    )
    .await
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_sync_goes_to_the_agents_and_back(pool: PgPool) {
    let app = app(pool.clone());
    let (host, credential, instance) = planned_host(&app, "build-1").await;
    let (quiet, quiet_credential, quiet_instance) = planned_host(&app, "build-2").await;
    plan_current(&app, &quiet, &quiet_credential, quiet_instance, 0, "p0").await;
    let (silent, token) = create_host(&app, "build-3").await;
    enroll(&app, NODE, &token).await;
    let (pending, _) = create_host(&app, "build-4").await;

    for (hosts, error) in [
        (json!([]), "no_hosts"),
        (json!([pending]), "unknown_host"),
        (json!([Uuid::new_v4()]), "unknown_host"),
    ] {
        let (status, body) = json_call(
            &app,
            ADMIN,
            "POST",
            "/api/syncs",
            Some(json!({ "hosts": hosts })),
        )
        .await;
        assert_eq!(
            (status, body),
            (StatusCode::BAD_REQUEST, json!({ "error": error }))
        );
    }
    let id = start_sync(&app, json!([host, quiet, silent])).await;
    let sync = get_sync(&app, &id).await;
    assert_eq!(sync["status"], "ready", "{sync}");
    assert_eq!(sync["created_by"], "admin@example.com");
    let steps: Vec<&Value> = sync["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| &h["step"])
        .collect();
    assert_eq!(steps, ["picked", "picked", "picked"]);
    assert_eq!(sync["hosts"][0]["plan"]["plan_hash"], "p1");
    let (_, syncs) = json_call(&app, ADMIN, "GET", "/api/syncs", None).await;
    assert_eq!(syncs[0]["id"], id);
    assert_eq!(syncs[0]["host_count"], 3);
    assert_eq!(syncs[0]["failed_count"], 0);

    let approval_uri = format!("/api/syncs/{id}/approval");
    let (status, body) = json_call(&app, ADMIN, "POST", &approval_uri, None).await;
    assert_eq!(
        (status, body),
        (StatusCode::CONFLICT, json!({ "error": "no_passkey" }))
    );
    let key = passkey();
    register_passkey(&app, &key, ORIGIN).await;

    let (status, options) = json_call(&app, ADMIN, "POST", &approval_uri, None).await;
    assert_eq!(status, StatusCode::OK, "{options}");
    assert_eq!(options["change_id"], id);
    assert_eq!(options["hosts"].as_array().unwrap().len(), 1);
    assert_eq!(options["hosts"][0]["host_id"], host);
    assert_eq!(options["hosts"][0]["instance_uid"], instance.to_string());
    assert_eq!(options["hosts"][0]["plan_hash"], "p1");
    assert!(
        options["signed_text"]
            .as_str()
            .unwrap()
            .starts_with(&format!(
                "sewa approval v1\napproval {}\nchange {id}\n",
                options["approval_id"].as_str().unwrap()
            ))
    );
    let approve_body = |assertion: &sewa_approval::Assertion| {
        let mut body = serde_json::to_value(assertion).unwrap();
        body["approval_id"] = options["approval_id"].clone();
        body
    };
    let challenge = sewa_approval::decode(options["challenge"].as_str().unwrap()).unwrap();
    let approve_uri = format!("/api/syncs/{id}/approve");
    let forged = Authenticator::new(2).assert(RP_ID, ORIGIN, &challenge);
    let (status, body) = json_call(
        &app,
        ADMIN,
        "POST",
        &approve_uri,
        Some(approve_body(&forged)),
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "invalid_assertion" })
        )
    );
    let stale = key.assert(RP_ID, ORIGIN, &[0; 32]);
    let (status, body) = json_call(
        &app,
        ADMIN,
        "POST",
        &approve_uri,
        Some(approve_body(&stale)),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::CONFLICT, json!({ "error": "plans_changed" }))
    );
    assert!(sent_approval(&app, &credential, instance).await.is_none());

    let assertion = key.assert(RP_ID, ORIGIN, &challenge);
    let (status, sync) = json_call(
        &app,
        ADMIN,
        "POST",
        &approve_uri,
        Some(approve_body(&assertion)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sync}");
    assert_eq!(sync["status"], "applying");
    let steps: Vec<&Value> = sync["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| &h["step"])
        .collect();
    assert_eq!(steps, ["waiting", "in_sync", "skipped"]);
    assert_eq!(sync["approvals"][0]["by"], "admin@example.com");
    assert_eq!(sync["approvals"][0]["host_count"], 1);

    let signed = sent_approval(&app, &credential, instance).await.unwrap();
    assert_eq!(signed.approval.change_id.to_string(), id);
    let pinned = Pinned {
        rp_id: RP_ID.to_owned(),
        origin: ORIGIN.to_owned(),
        keys: vec![key.approver("admin@example.com")],
    };
    assert!(
        sewa_approval::verify(&pinned, &signed.assertion, &signed.approval.challenge()).is_ok()
    );
    assert!(sent_approval(&app, &credential, instance).await.is_some());
    assert!(
        sent_approval(&app, &quiet_credential, quiet_instance)
            .await
            .is_none()
    );
    let outcome = Outcome {
        approval_id: signed.approval.approval_id,
        change_id: signed.approval.change_id,
        status: "applied".to_owned(),
        plan_hash: Some("p1".to_owned()),
        log: "installed jq".to_owned(),
        at: Some((chrono::Utc::now() - chrono::Duration::minutes(5)).timestamp_millis()),
    };
    opamp(&app, &credential, &outcome_message(instance, &outcome)).await;
    assert!(sent_approval(&app, &credential, instance).await.is_none());
    let sync = get_sync(&app, &id).await;
    assert_eq!(sync["status"], "done");
    let result = &sync["hosts"][0]["result"];
    assert_eq!(sync["hosts"][0]["step"], "applied");
    assert_eq!(result["log"], "installed jq");
    assert_eq!(sync["hosts"][0]["progress"], Value::Null);
    let reported = chrono::DateTime::parse_from_rfc3339(result["reported_at"].as_str().unwrap())
        .unwrap()
        .timestamp_millis();
    assert_eq!(Some(reported), outcome.at);
    assert!(result["received_at"].is_string());
    let kinds = events(&pool, &host).await;
    assert!(kinds.ends_with(&["sync.approved".to_owned(), "plan.applied".to_owned()]));
    let (_, edits) = json_call(&app, ADMIN, "GET", "/api/syncs/edits", None).await;
    assert_eq!(edits["since"], sync["created_at"]);
    assert_eq!(edits["edits"], json!([]));
}

fn progress_message(
    instance: Uuid,
    signed: &Signed,
    step: &str,
    at: i64,
    log: &str,
) -> AgentToServer {
    AgentToServer {
        custom_message: Some(CustomMessage {
            capability: "io.sewa.approval".to_owned(),
            r#type: "progress".to_owned(),
            data: serde_json::to_vec(&json!({
                "approval_id": signed.approval.approval_id,
                "change_id": signed.approval.change_id,
                "step": step,
                "started_at": at - 1000,
                "at": at,
                "log": log,
            }))
            .unwrap(),
        }),
        ..report(instance, false)
    }
}

async fn applying_host(app: &Router) -> (String, String, Uuid, String, Signed) {
    let (host, credential, instance) = planned_host(app, "build-1").await;
    let key = passkey();
    register_passkey(app, &key, ORIGIN).await;
    let id = start_sync(app, json!([host])).await;
    let (status, _) = approve_with(app, &id, &key, None).await;
    assert_eq!(status, StatusCode::OK);
    let signed = sent_approval(app, &credential, instance).await.unwrap();
    (host, credential, instance, id, signed)
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn progress_shows_the_apply_until_its_outcome(pool: PgPool) {
    let app = app(pool.clone());
    let (host, credential, instance, id, signed) = applying_host(&app).await;
    let start = chrono::Utc::now().timestamp_millis() - 60_000;
    let send = |step: &'static str, at: i64, log: &'static str| {
        let message = progress_message(instance, &signed, step, at, log);
        let app = app.clone();
        let credential = credential.clone();
        async move {
            let (status, _) = opamp(&app, &credential, &message).await;
            assert_eq!(status, StatusCode::OK);
        }
    };

    send("native", start, "").await;
    send("mise", start + 10_000, "go@1.22.5 downloading\n").await;
    let sync = get_sync(&app, &id).await;
    assert_eq!(sync["status"], "applying");
    let row = &sync["hosts"][0];
    assert_eq!(row["step"], "applying");
    assert_eq!(row["status"], "connected");
    assert_eq!(row["result"]["log"], "go@1.22.5 downloading\n");
    assert_eq!(row["progress"]["step"], "mise");
    let steps: Vec<&Value> = row["progress"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["step"])
        .collect();
    assert_eq!(steps, ["native", "mise"]);
    let started =
        chrono::DateTime::parse_from_rfc3339(row["progress"]["started_at"].as_str().unwrap())
            .unwrap()
            .timestamp_millis();
    assert_eq!(started, start - 1000);
    assert!(sent_approval(&app, &credential, instance).await.is_none());

    send("mise", start + 5_000, "older\n").await;
    send(
        "mise",
        start + 20_000,
        "go@1.22.5 downloading\n✓ go@1.22.5\n",
    )
    .await;
    let row = &get_sync(&app, &id).await["hosts"][0];
    assert_eq!(row["result"]["log"], "go@1.22.5 downloading\n✓ go@1.22.5\n");
    assert_eq!(row["progress"]["steps"].as_array().unwrap().len(), 2);

    let outcome = Outcome {
        approval_id: signed.approval.approval_id,
        change_id: signed.approval.change_id,
        status: "applied".to_owned(),
        plan_hash: Some("p1".to_owned()),
        log: "full log".to_owned(),
        at: Some(start + 30_000),
    };
    opamp(&app, &credential, &outcome_message(instance, &outcome)).await;
    send("mise", start + 40_000, "late\n").await;
    let sync = get_sync(&app, &id).await;
    assert_eq!(sync["status"], "done");
    let row = &sync["hosts"][0];
    assert_eq!(row["step"], "applied");
    assert_eq!(row["result"]["log"], "full log");
    assert_eq!(row["progress"]["steps"].as_array().unwrap().len(), 2);
    let kinds = events(&pool, &host).await;
    assert!(kinds.ends_with(&["sync.approved".to_owned(), "plan.applied".to_owned()]));
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_host_disabled_while_applying_fails_its_row(pool: PgPool) {
    let app = app(pool.clone());
    let (host, credential, instance, id, signed) = applying_host(&app).await;
    let now = chrono::Utc::now().timestamp_millis();
    opamp(
        &app,
        &credential,
        &progress_message(instance, &signed, "mise", now, ""),
    )
    .await;
    assert_eq!(get_sync(&app, &id).await["hosts"][0]["step"], "applying");
    let (status, _) = json_call(
        &app,
        ADMIN,
        "POST",
        &format!("/api/hosts/{host}/disable"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let row = &get_sync(&app, &id).await["hosts"][0];
    assert_eq!(row["step"], "failed");
    assert_eq!(
        row["result"]["log"],
        "The host was disabled before its agent reported."
    );
}

#[sqlx::test(migrations = false)]
async fn a_passkey_from_before_0009_still_approves_as_es256(pool: PgPool) {
    sewa_controller::MIGRATOR.run_to(8, &pool).await.unwrap();
    let key = Authenticator::new(1);
    sqlx::query(
        "INSERT INTO passkeys (login, name, credential_id, public_key)
         VALUES ('admin@example.com', 'old', $1, $2)",
    )
    .bind(&key.id)
    .bind(key.stored_key())
    .execute(&pool)
    .await
    .unwrap();
    sewa_controller::MIGRATOR.run(&pool).await.unwrap();
    let app = app(pool.clone());
    let (status, approvers) = json_call(&app, NODE, "GET", "/approvers", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(approvers["keys"][0]["algorithm"], -7);
    let (host, _, _) = planned_host(&app, "build-1").await;
    let id = start_sync(&app, json!([host])).await;
    let (status, sync) = approve_with(&app, &id, &key, None).await;
    assert_eq!(status, StatusCode::OK, "{sync}");
}

#[sqlx::test(migrations = false)]
async fn migration_0008_keeps_rows_in_every_status(pool: PgPool) {
    sewa_controller::MIGRATOR.run_to(7, &pool).await.unwrap();
    let host: Uuid = sqlx::query_scalar("INSERT INTO hosts (name) VALUES ('m') RETURNING id")
        .fetch_one(&pool)
        .await
        .unwrap();
    let passkey: Uuid = sqlx::query_scalar(
        "INSERT INTO passkeys (login, name, credential_id, public_key)
         VALUES ('a', 'k', '\\x01', '\\x02') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let statuses = [
        "picked", "in_sync", "skipped", "waiting", "applied", "failed", "replan",
    ];
    for status in statuses {
        let sync: Uuid =
            sqlx::query_scalar("INSERT INTO syncs (created_by) VALUES ('a') RETURNING id")
                .fetch_one(&pool)
                .await
                .unwrap();
        let signed = matches!(status, "waiting" | "applied" | "failed" | "replan");
        let approval: Option<Uuid> = if signed {
            Some(
                sqlx::query_scalar(
                    "INSERT INTO approvals (sync_id, by, passkey_id, hosts, assertion)
                     VALUES ($1, 'a', $2, '[]', '{}') RETURNING id",
                )
                .bind(sync)
                .bind(passkey)
                .fetch_one(&pool)
                .await
                .unwrap(),
            )
        } else {
            None
        };
        sqlx::query(
            "INSERT INTO sync_hosts (sync_id, host_id, status, approval_id, log)
             VALUES ($1, $2, $3, $4, 'kept')",
        )
        .bind(sync)
        .bind(host)
        .bind(status)
        .bind(approval)
        .execute(&pool)
        .await
        .unwrap();
    }
    sewa_controller::MIGRATOR.run(&pool).await.unwrap();
    let rows: Vec<(String, Option<String>, Option<String>, Value)> =
        sqlx::query_as("SELECT status, log, step, steps FROM sync_hosts ORDER BY status")
            .fetch_all(&pool)
            .await
            .unwrap();
    let mut expected = statuses.to_vec();
    expected.sort_unstable();
    assert_eq!(
        rows.iter().map(|row| row.0.as_str()).collect::<Vec<_>>(),
        expected
    );
    for (_, log, step, steps) in &rows {
        assert_eq!(log.as_deref(), Some("kept"));
        assert_eq!(*step, None);
        assert_eq!(*steps, json!([]));
    }
    let unsigned = sqlx::query("UPDATE sync_hosts SET status = 'applying' WHERE status = 'picked'")
        .execute(&pool)
        .await;
    assert!(unsigned.is_err(), "applying needs an approval");
    sqlx::query("UPDATE sync_hosts SET status = 'applying' WHERE status = 'waiting'")
        .execute(&pool)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_signature_signs_once(pool: PgPool) {
    let app = app(pool.clone());
    let (host, credential, instance) = planned_host(&app, "build-1").await;
    let key = passkey();
    register_passkey(&app, &key, ORIGIN).await;
    let id = start_sync(&app, json!([host])).await;
    let (_, options) = json_call(
        &app,
        ADMIN,
        "POST",
        &format!("/api/syncs/{id}/approval"),
        None,
    )
    .await;
    let challenge = sewa_approval::decode(options["challenge"].as_str().unwrap()).unwrap();
    let mut body = serde_json::to_value(key.assert(RP_ID, ORIGIN, &challenge)).unwrap();
    body["approval_id"] = options["approval_id"].clone();
    let approve_uri = format!("/api/syncs/{id}/approve");
    let (status, _) = json_call(&app, ADMIN, "POST", &approve_uri, Some(body.clone())).await;
    assert_eq!(status, StatusCode::OK);
    let signed = sent_approval(&app, &credential, instance).await.unwrap();
    let failed = Outcome {
        approval_id: signed.approval.approval_id,
        change_id: signed.approval.change_id,
        status: "failed".to_owned(),
        plan_hash: Some("p1".to_owned()),
        log: "failed".to_owned(),
        at: None,
    };
    opamp(&app, &credential, &outcome_message(instance, &failed)).await;
    let (status, body) = json_call(&app, ADMIN, "POST", &approve_uri, Some(body)).await;
    assert_eq!(
        (status, body),
        (StatusCode::CONFLICT, json!({ "error": "plans_changed" }))
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_failed_or_replanned_host_is_signed_again(pool: PgPool) {
    let app = app(pool.clone());
    let (host, credential, instance) = planned_host(&app, "build-1").await;
    let (other, other_credential, other_instance) = planned_host(&app, "build-2").await;
    let key = passkey();
    register_passkey(&app, &key, ORIGIN).await;
    let id = start_sync(&app, json!([host, other])).await;
    let (status, sync) = approve_with(&app, &id, &key, None).await;
    assert_eq!(status, StatusCode::OK, "{sync}");

    let signed = sent_approval(&app, &credential, instance).await.unwrap();
    let replan = Outcome {
        approval_id: signed.approval.approval_id,
        change_id: signed.approval.change_id,
        status: "replan".to_owned(),
        plan_hash: Some("p2".to_owned()),
        log: "the plan changed since the approval".to_owned(),
        at: None,
    };
    opamp(&app, &credential, &outcome_message(instance, &replan)).await;
    let other_signed = sent_approval(&app, &other_credential, other_instance)
        .await
        .unwrap();
    let failed = Outcome {
        approval_id: other_signed.approval.approval_id,
        change_id: other_signed.approval.change_id,
        status: "failed".to_owned(),
        plan_hash: Some("p1".to_owned()),
        log: "pacman: target not found: jq".to_owned(),
        at: None,
    };
    opamp(
        &app,
        &other_credential,
        &outcome_message(other_instance, &failed),
    )
    .await;
    let sync = get_sync(&app, &id).await;
    let steps: Vec<&Value> = sync["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| &h["step"])
        .collect();
    assert_eq!(steps, ["replan", "failed"]);
    let (_, syncs) = json_call(&app, ADMIN, "GET", "/api/syncs", None).await;
    assert_eq!(syncs[0]["status"], "done");
    assert_eq!(syncs[0]["failed_count"], 2);
    assert_eq!(
        sync["hosts"][1]["result"]["log"],
        "pacman: target not found: jq"
    );

    plan_current(&app, &host, &credential, instance, 2, "p2").await;
    let (status, sync) = approve_with(&app, &id, &key, Some(json!([host]))).await;
    assert_eq!(status, StatusCode::OK, "{sync}");
    let steps: Vec<&Value> = sync["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| &h["step"])
        .collect();
    assert_eq!(steps, ["waiting", "failed"]);
    let (_, syncs) = json_call(&app, ADMIN, "GET", "/api/syncs", None).await;
    assert_eq!(syncs[0]["failed_count"], 1);
    let again = sent_approval(&app, &credential, instance).await.unwrap();
    assert_ne!(again.approval.approval_id, signed.approval.approval_id);
    assert_eq!(again.approval.hosts.len(), 1);
    assert_eq!(again.approval.hosts[0].plan_hash, "p2");
    assert!(
        sent_approval(&app, &other_credential, other_instance)
            .await
            .is_none()
    );
    let (status, sync) = approve_with(&app, &id, &key, Some(json!([other]))).await;
    assert_eq!(status, StatusCode::OK, "{sync}");
    assert_eq!(sync["hosts"][1]["step"], "waiting");
    assert_eq!(sync["hosts"][1]["result"]["log"], Value::Null);
    let (status, body) = approve_with(&app, &id, &key, None).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::CONFLICT,
            json!({ "error": "nothing_to_approve" })
        )
    );
    let kinds = events(&pool, &host).await;
    assert_eq!(
        kinds.iter().filter(|kind| *kind == "sync.approved").count(),
        2
    );
    assert!(kinds.contains(&"apply.replan".to_owned()));
    assert!(
        events(&pool, &other)
            .await
            .contains(&"apply.failed".to_owned())
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn drift_can_be_adopted_or_ignored(pool: PgPool) {
    let app = app(pool.clone());
    let (host, token) = create_host(&app, "build-1").await;
    let (_, credential) = enroll(&app, NODE, &token).await;
    let instance = Uuid::new_v4();
    opamp(&app, &credential, &report(instance, true)).await;
    let config = host_state(&app, &host).await["config"]
        .as_str()
        .unwrap()
        .to_owned();
    let current = sewa_controller::desired::hash(&config);
    opamp(
        &app,
        &credential,
        &plan_message(
            instance,
            json!({
                "config": "current", "config_hash": current, "plan_hash": "d1",
                "exit_code": 2, "plan": { "resources": [] }, "error": null,
                "explicit": { "manager": "pacman", "packages": ["git", "mise", "sl", "yay"] }
            }),
        ),
    )
    .await;
    let drift = format!("/api/hosts/{host}/drift");
    assert_eq!(
        host_state(&app, &host).await["undeclared"]["packages"],
        json!(["git", "sl", "yay"])
    );

    let (status, _) = json_call(
        &app,
        ADMIN,
        "POST",
        &format!("{drift}/adopt"),
        Some(json!({ "package": "sl", "role": null })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let role = create_role(&app, "base").await;
    let (status, _) = json_call(
        &app,
        ADMIN,
        "POST",
        &format!("{drift}/adopt"),
        Some(json!({ "package": "git", "role": role })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = json_call(
        &app,
        ADMIN,
        "POST",
        &format!("{drift}/adopt"),
        Some(json!({ "package": "git", "role": Uuid::new_v4() })),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::BAD_REQUEST, json!({ "error": "unknown_role" }))
    );
    let state = host_state(&app, &host).await;
    assert_eq!(
        state["adjustments"],
        json!([{ "action": "set", "kind": "package", "name": "sl", "version": "latest" }]),
        "{state}"
    );
    let (_, base) = json_call(&app, ADMIN, "GET", &format!("/api/roles/{role}"), None).await;
    assert_eq!(base["items"][0]["name"], "git");

    let (status, _) = json_call(&app, ADMIN, "POST", &format!("{drift}/ignore"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let state = host_state(&app, &host).await;
    assert_eq!(state["drift"]["stale"], true);
    assert_eq!(state["undeclared"]["packages"], json!([]));
    let kinds = events(&pool, &host).await;
    for kind in ["drift.adopted", "drift.ignored"] {
        assert!(kinds.contains(&kind.to_owned()), "{kind} in {kinds:?}");
    }
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_disabled_host_is_refused_keeps_its_history_and_enables_with_a_new_token(pool: PgPool) {
    let app = app(pool.clone());
    let (host, credential, _) = planned_host(&app, "build-1").await;
    let (other, _, _) = planned_host(&app, "build-2").await;
    let key = passkey();
    register_passkey(&app, &key, ORIGIN).await;
    let signed = start_sync(&app, json!([host])).await;
    approve_with(&app, &signed, &key, None).await;
    assert_eq!(get_sync(&app, &signed).await["hosts"][0]["step"], "waiting");
    let picked = start_sync(&app, json!([host])).await;

    let uri = format!("/api/hosts/{host}/disable");
    let (status, disabled) = json_call(&app, ADMIN, "POST", &uri, None).await;
    assert_eq!(status, StatusCode::OK, "{disabled}");
    assert_eq!(disabled["status"], "disabled");
    assert!(disabled["disabled_at"].is_string());
    assert_eq!(
        json_call(&app, ADMIN, "POST", &uri, None).await,
        (StatusCode::CONFLICT, json!({ "error": "already_disabled" }))
    );
    assert_eq!(
        opamp(&app, &credential, &report(Uuid::new_v4(), true))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(get_sync(&app, &signed).await["hosts"][0]["step"], "failed");
    assert_eq!(get_sync(&app, &picked).await["hosts"][0]["step"], "skipped");
    assert_eq!(
        json_call(
            &app,
            ADMIN,
            "POST",
            "/api/syncs",
            Some(json!({ "hosts": [host] }))
        )
        .await,
        (StatusCode::BAD_REQUEST, json!({ "error": "unknown_host" }))
    );

    let (_, listed) = json_call(&app, ADMIN, "GET", "/api/hosts", None).await;
    assert_eq!(listed[0]["status"], "disabled");
    assert_ne!(listed[1]["status"], "disabled");
    let (status, _) = json_call(
        &app,
        ADMIN,
        "GET",
        &format!("/api/hosts/{host}/state"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let kinds = events(&pool, &host).await;
    assert_eq!(kinds.last().map(String::as_str), Some("host.disabled"));
    assert!(kinds.contains(&"host.enrolled".to_owned()));

    assert_eq!(
        json_call(
            &app,
            ADMIN,
            "POST",
            &format!("/api/hosts/{other}/enable"),
            None
        )
        .await,
        (StatusCode::CONFLICT, json!({ "error": "not_disabled" }))
    );
    let (status, enabled) = json_call(
        &app,
        ADMIN,
        "POST",
        &format!("/api/hosts/{host}/enable"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{enabled}");
    assert_eq!(enabled["host"]["status"], "waiting");
    assert!(enabled["token_expires_at"].is_string());
    assert_eq!(
        opamp(&app, &credential, &report(Uuid::new_v4(), true))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let command = enabled["install_command"].as_str().unwrap();
    let token = command.rsplit(' ').next().unwrap().trim_matches('\'');
    let (status, fresh) = enroll(&app, NODE, token).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        opamp(&app, &fresh, &report(Uuid::new_v4(), true)).await.0,
        StatusCode::OK
    );
    assert_eq!(enroll(&app, NODE, token).await.0, StatusCode::UNAUTHORIZED);
    let (_, shown) = json_call(&app, ADMIN, "GET", &format!("/api/hosts/{host}"), None).await;
    assert_eq!(shown["status"], "connected");
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_disabled_host_does_not_enroll_with_an_old_token(pool: PgPool) {
    let app = app(pool);
    let (host, token) = create_host(&app, "node-1").await;
    json_call(
        &app,
        ADMIN,
        "POST",
        &format!("/api/hosts/{host}/disable"),
        None,
    )
    .await;
    assert_eq!(enroll(&app, NODE, &token).await.0, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn deleting_a_host_removes_what_belongs_only_to_it(pool: PgPool) {
    let app = app(pool.clone());
    let (host, credential, _) = planned_host(&app, "build-1").await;
    let (other, other_credential, _) = planned_host(&app, "build-2").await;
    let key = passkey();
    register_passkey(&app, &key, ORIGIN).await;
    let shared = start_sync(&app, json!([host, other])).await;
    approve_with(&app, &shared, &key, None).await;
    let solo = start_sync(&app, json!([host])).await;
    let other_events = events(&pool, &other).await;

    let uri = format!("/api/hosts/{host}");
    let (status, _) = call(
        &app,
        ADMIN,
        Request::delete(&uri).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for path in [
        uri.clone(),
        format!("{uri}/events"),
        format!("{uri}/state"),
        format!("/api/syncs/{solo}"),
    ] {
        assert_eq!(
            json_call(&app, ADMIN, "GET", &path, None).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    assert_eq!(
        opamp(&app, &credential, &report(Uuid::new_v4(), true))
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    let kept = get_sync(&app, &shared).await;
    assert_eq!(kept["hosts"].as_array().unwrap().len(), 1);
    assert_eq!(kept["hosts"][0]["id"], other);
    assert_eq!(kept["approvals"].as_array().unwrap().len(), 1);
    assert_eq!(events(&pool, &other).await, other_events);
    assert_eq!(
        opamp(&app, &other_credential, &report(Uuid::new_v4(), false))
            .await
            .0,
        StatusCode::OK
    );
    let leftovers: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM events WHERE host_id IS NULL AND sync_id = $1)
              + (SELECT count(*) FROM approvals WHERE sync_id = $1)",
    )
    .bind(solo.parse::<Uuid>().unwrap())
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(leftovers, 0);
    assert!(
        sqlx::query("DELETE FROM events")
            .execute(&pool)
            .await
            .is_err()
    );
    assert_eq!(
        json_call(
            &app,
            ADMIN,
            "POST",
            &format!("/api/hosts/{other}/disable"),
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, _) = call(
        &app,
        ADMIN,
        Request::delete(format!("/api/hosts/{other}"))
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        &app,
        ADMIN,
        Request::delete(&uri).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn an_outcome_locks_the_host_before_its_sync_row(pool: PgPool) {
    let host: Uuid =
        sqlx::query_scalar("INSERT INTO hosts (name) VALUES ('outcome-host') RETURNING id")
            .fetch_one(&pool)
            .await
            .unwrap();
    let passkey: Uuid = sqlx::query_scalar(
        "INSERT INTO passkeys (login, name, credential_id, public_key)
         VALUES ('a', 'k', '\\x01', '\\x02') RETURNING id",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let sync: Uuid = sqlx::query_scalar("INSERT INTO syncs (created_by) VALUES ('a') RETURNING id")
        .fetch_one(&pool)
        .await
        .unwrap();
    let approval: Uuid = sqlx::query_scalar(
        "INSERT INTO approvals (sync_id, by, passkey_id, hosts, assertion)
         VALUES ($1, 'a', $2, '[]', '{}') RETURNING id",
    )
    .bind(sync)
    .bind(passkey)
    .fetch_one(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO sync_hosts (sync_id, host_id, status, approval_id, plan_hash)
         VALUES ($1, $2, 'waiting', $3, 'p')",
    )
    .bind(sync)
    .bind(host)
    .bind(approval)
    .execute(&pool)
    .await
    .unwrap();
    let mut deleting = pool.begin().await.unwrap();
    sqlx::query("SELECT 1 FROM hosts WHERE id = $1 FOR UPDATE")
        .bind(host)
        .execute(&mut *deleting)
        .await
        .unwrap();
    let outcome: Outcome = serde_json::from_value(json!({
        "approval_id": approval, "change_id": sync, "status": "failed",
        "plan_hash": "p", "log": "",
    }))
    .unwrap();
    let saving = tokio::spawn({
        let pool = pool.clone();
        async move { sewa_controller::syncs::save_outcome(&pool, host, &outcome).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    sqlx::query("DELETE FROM sync_hosts WHERE host_id = $1")
        .bind(host)
        .execute(&mut *deleting)
        .await
        .unwrap();
    deleting.commit().await.unwrap();
    saving.await.unwrap().unwrap();
}

#[derive(Clone, Default)]
struct LogBuffer(Arc<std::sync::Mutex<Vec<u8>>>);

impl LogBuffer {
    fn output(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

struct LogBufferGuard(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for LogBufferGuard {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuffer {
    type Writer = LogBufferGuard;

    fn make_writer(&'a self) -> Self::Writer {
        LogBufferGuard(self.0.clone())
    }
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn router_emits_flat_otel_json_logs_and_echoes_trace_headers(pool: PgPool) {
    use sewa_controller::logging::{LogFormat, SERVICE_NAME, make_subscriber, parse_traceparent};
    use tracing::instrument::WithSubscriber;
    use tracing_subscriber::EnvFilter;

    let app = app(pool);
    let buffer = LogBuffer::default();
    let subscriber = make_subscriber(LogFormat::Json, EnvFilter::new("info"), buffer.clone());

    let incoming = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
    let (ok_response, forbidden_response, not_found_response) = async {
        let mut ok_req = Request::get("/api/instance?token=secret-query-token")
            .header("traceparent", incoming)
            .header(header::AUTHORIZATION, "Bearer secret-auth-header")
            .body(Body::empty())
            .unwrap();
        ok_req
            .extensions_mut()
            .insert(ConnectInfo(ADMIN.parse::<SocketAddr>().unwrap()));
        let ok_resp = app.clone().oneshot(ok_req).await.unwrap();

        let mut forbidden_req = Request::get("/api/hosts").body(Body::empty()).unwrap();
        forbidden_req
            .extensions_mut()
            .insert(ConnectInfo(OFF_TAILNET.parse::<SocketAddr>().unwrap()));
        let forbidden_resp = app.clone().oneshot(forbidden_req).await.unwrap();

        let mut missing_req = Request::get("/api/does-not-exist")
            .body(Body::empty())
            .unwrap();
        missing_req
            .extensions_mut()
            .insert(ConnectInfo(ADMIN.parse::<SocketAddr>().unwrap()));
        let missing_resp = app.clone().oneshot(missing_req).await.unwrap();

        (ok_resp, forbidden_resp, missing_resp)
    }
    .with_subscriber(subscriber)
    .await;

    assert_eq!(ok_response.status(), StatusCode::OK);
    let ok_traceparent = ok_response
        .headers()
        .get("traceparent")
        .unwrap()
        .to_str()
        .unwrap();
    let (trace_id, flags) = parse_traceparent(ok_traceparent).unwrap();
    assert_eq!(trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
    assert_eq!(flags, "01");
    let ok_span_id = ok_traceparent.split('-').nth(2).unwrap();
    assert_ne!(ok_span_id, "00f067aa0ba902b7");
    let ok_req_id = ok_response
        .headers()
        .get("x-request-id")
        .unwrap()
        .to_str()
        .unwrap();
    assert_eq!(Uuid::parse_str(ok_req_id).unwrap().get_version_num(), 4);

    assert_eq!(forbidden_response.status(), StatusCode::FORBIDDEN);
    assert!(
        parse_traceparent(
            forbidden_response
                .headers()
                .get("traceparent")
                .unwrap()
                .to_str()
                .unwrap()
        )
        .is_some()
    );
    assert_eq!(not_found_response.status(), StatusCode::NOT_FOUND);

    let raw = buffer.output();
    assert!(!raw.contains("secret-query-token"));
    assert!(!raw.contains("secret-auth-header"));

    let events: Vec<Value> = raw
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(events.len(), 3);

    assert_eq!(events[0]["level"], "INFO");
    assert_eq!(events[0]["service.name"], SERVICE_NAME);
    assert_eq!(events[0]["trace_id"], "4bf92f3577b34da6a3ce929d0e0e4736");
    assert_eq!(events[0]["span_id"], ok_span_id);
    assert_eq!(events[0]["http.request.method"], "GET");
    assert_eq!(events[0]["http.response.status_code"], 200);
    assert_eq!(events[0]["url.path"], "/api/instance");
    assert!(events[0]["http.response.body.size"].as_u64().unwrap() > 0);
    assert!(events[0]["duration_ms"].is_number());
    assert!(events[0].get("fields").is_none());

    assert_eq!(events[1]["level"], "WARN");
    assert_eq!(events[1]["http.response.status_code"], 403);
    assert_eq!(events[1]["url.path"], "/api/hosts");

    assert_eq!(events[2]["level"], "WARN");
    assert_eq!(events[2]["http.response.status_code"], 404);
    assert_eq!(events[2]["url.path"], "/api/does-not-exist");
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn router_pretty_format_emits_single_line_non_json(pool: PgPool) {
    use sewa_controller::logging::{LogFormat, make_subscriber};
    use tracing::instrument::WithSubscriber;
    use tracing_subscriber::EnvFilter;

    let app = app(pool);
    let buffer = LogBuffer::default();
    let subscriber = make_subscriber(LogFormat::Pretty, EnvFilter::new("info"), buffer.clone());

    let mut request = Request::get("/api/instance").body(Body::empty()).unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(ADMIN.parse::<SocketAddr>().unwrap()));
    let response = app
        .oneshot(request)
        .with_subscriber(subscriber)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);

    let output = buffer.output();
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(lines.len(), 1);
    assert!(serde_json::from_str::<Value>(lines[0]).is_err());
    assert!(lines[0].contains("http request completed"));
    assert!(lines[0].contains("url.path"));
    assert!(lines[0].contains("/api/instance"));
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn trust_proxy_uses_rightmost_forwarded_ip_only_from_trusted_peers(pool: PgPool) {
    let direct = app(pool.clone());
    let spoofed = Request::get("/api/hosts")
        .header("x-forwarded-for", "192.0.2.1")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&direct, "127.0.0.1:41000", spoofed).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let proxied = app_with_proxies(
        pool,
        vec![
            IpNet::parse("127.0.0.1").unwrap(),
            IpNet::parse("::1").unwrap(),
        ],
    );

    let request = Request::get("/api/hosts")
        .header("x-forwarded-for", "192.0.2.1")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&proxied, "127.0.0.1:41000", request).await;
    assert_eq!(status, StatusCode::OK);

    let chained = Request::get("/api/hosts")
        .header("x-forwarded-for", "198.51.100.1, 192.0.2.1")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&proxied, "127.0.0.1:41000", chained).await;
    assert_eq!(status, StatusCode::OK);

    let spoofed_chain = Request::get("/api/hosts")
        .header("x-forwarded-for", "192.0.2.1, 198.51.100.1")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&proxied, "127.0.0.1:41000", spoofed_chain).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let malformed = Request::get("/api/hosts")
        .header("x-forwarded-for", "not-an-ip")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&proxied, "127.0.0.1:41000", malformed).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let missing = Request::get("/api/hosts").body(Body::empty()).unwrap();
    let (status, _) = call(&proxied, "127.0.0.1:41000", missing).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let untrusted = Request::get("/api/hosts")
        .header("x-forwarded-for", "192.0.2.1")
        .body(Body::empty())
        .unwrap();
    let (status, _) = call(&proxied, OFF_TAILNET, untrusted).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, token) = create_host(&proxied, "proxied-node").await;
    let enroll_req = Request::post("/v1/enroll")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", "192.0.2.3")
        .body(Body::from(json!({ "token": token }).to_string()))
        .unwrap();
    let (status, _) = call(&proxied, "[::1]:41000", enroll_req).await;
    assert_eq!(status, StatusCode::OK);
}
