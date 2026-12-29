use std::net::SocketAddr;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use prost::Message;
use serde_json::{Value, json};
use sewa_approval::testing::Authenticator;
use sewa_approval::{Algorithm, Pinned, Signed};
use sewa_controller::install::AgentFiles;
use sewa_controller::opamp::proto::{
    AgentDescription, AgentToServer, AnyValue, CustomMessage, KeyValue, ServerToAgent, any_value,
};
use sewa_controller::whois::{Identity, Peer, WhoIs, WhoIsFuture};
use sewa_controller::{AppState, router};
use sqlx::PgPool;
use uuid::Uuid;

const RP_ID: &str = "controller.example";
const ORIGIN: &str = "http://controller.example:8080";
const LOGIN: &str = "admin@example.com";

struct Loopback;

impl WhoIs for Loopback {
    fn whois(&self, peer: Peer) -> WhoIsFuture<'_> {
        let identity = peer.ip().is_loopback().then(|| Identity {
            login: LOGIN.to_owned(),
            node: "node-1".to_owned(),
        });
        Box::pin(async move { Ok(identity) })
    }
}

struct Controller {
    url: String,
}

impl Controller {
    async fn start(pool: PgPool) -> Self {
        let app = router(AppState {
            pool,
            whois: Arc::new(Loopback),
            admins: Arc::new(vec![LOGIN.to_owned()]),
            public_url: ORIGIN.to_owned(),
            agent_files: Arc::new(AgentFiles::default()),
            trusted_proxies: Arc::new(Vec::new()),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        Self { url }
    }

    async fn send(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let url = format!("{}{path}", self.url);
        let method = method.to_owned();
        tokio::task::spawn_blocking(move || {
            let agent: ureq::Agent = ureq::Agent::config_builder()
                .http_status_as_error(false)
                .build()
                .into();
            let mut response = match body {
                Some(body) => agent
                    .run(
                        ureq::http::Request::builder()
                            .method(method.as_str())
                            .uri(&url)
                            .header("Content-Type", "application/json")
                            .body(body.to_string())
                            .unwrap(),
                    )
                    .unwrap(),
                None => agent
                    .run(
                        ureq::http::Request::builder()
                            .method(method.as_str())
                            .uri(&url)
                            .body(())
                            .unwrap(),
                    )
                    .unwrap(),
            };
            let status = response.status().as_u16();
            let text = response.body_mut().read_to_string().unwrap();
            (status, serde_json::from_str(&text).unwrap_or(Value::Null))
        })
        .await
        .unwrap()
    }

    async fn opamp(&self, credential: &str, message: AgentToServer) -> ServerToAgent {
        let url = format!("{}/v1/opamp", self.url);
        let credential = credential.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut response = ureq::post(&url)
                .header("Content-Type", "application/x-protobuf")
                .header("Authorization", &format!("Bearer {credential}"))
                .send(message.encode_to_vec())
                .unwrap();
            let body = response.body_mut().read_to_vec().unwrap();
            ServerToAgent::decode(&body[..]).unwrap()
        })
        .await
        .unwrap()
    }
}

async fn agent(args: Vec<String>) -> (bool, String) {
    tokio::task::spawn_blocking(move || {
        let output = Command::new(env!("CARGO_BIN_EXE_sewa-agent"))
            .arg("--log-format=pretty")
            .args(&args)
            .output()
            .unwrap();
        (
            output.status.success(),
            String::from_utf8_lossy(&output.stdout).into_owned()
                + &String::from_utf8_lossy(&output.stderr),
        )
    })
    .await
    .unwrap()
}

fn attribute(key: &str, value: &str) -> KeyValue {
    KeyValue {
        key: key.to_owned(),
        value: Some(AnyValue {
            value: Some(any_value::Value::StringValue(value.to_owned())),
        }),
    }
}

fn report(instance: Uuid, custom_message: Option<CustomMessage>) -> AgentToServer {
    AgentToServer {
        instance_uid: instance.as_bytes().to_vec(),
        agent_description: Some(AgentDescription {
            identifying_attributes: vec![attribute("service.version", "0.1.0")],
            non_identifying_attributes: vec![
                attribute("host.name", "node-1"),
                attribute("os.type", "linux"),
                attribute("host.arch", "amd64"),
                attribute("process.owner", "root"),
            ],
        }),
        custom_message,
        ..Default::default()
    }
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_spent_token_agent_refreshes_its_pins_and_takes_the_new_key(pool: PgPool) {
    let controller = Controller::start(pool.clone()).await;
    let state = tempfile::tempdir().unwrap();
    let state_dir = state.path().to_str().unwrap().to_owned();

    let (status, created) = controller
        .send("POST", "/api/hosts", Some(json!({ "name": "build-1" })))
        .await;
    assert_eq!(status, 201, "{created}");
    let host = created["host"]["id"].as_str().unwrap().to_owned();
    let token = created["install_command"]
        .as_str()
        .unwrap()
        .rsplit(' ')
        .next()
        .unwrap()
        .trim_matches('\'')
        .to_owned();
    let enroll = vec![
        "enroll".to_owned(),
        "--server".to_owned(),
        controller.url.clone(),
        "--token".to_owned(),
        token,
        "--state-dir".to_owned(),
        state_dir.clone(),
    ];
    let (enrolled, log) = agent(enroll.clone()).await;
    assert!(enrolled, "{log}");
    let credential = read(state.path(), "credential");
    let (enrolled_again, log) = agent(enroll).await;
    assert!(!enrolled_again, "the install token is spent: {log}");
    assert!(log.contains("unknown, used, or expired"), "{log}");

    let legacy = Authenticator::new(9);
    sqlx::query(
        "INSERT INTO passkeys (login, name, credential_id, public_key)
         VALUES ($1, 'old', $2, $3)",
    )
    .bind(LOGIN)
    .bind(&legacy.id)
    .bind(legacy.stored_key())
    .execute(&pool)
    .await
    .unwrap();
    let key = Authenticator::generate(Algorithm::MlDsa87, 1);
    let (status, options) = controller.send("POST", "/api/passkeys/options", None).await;
    assert_eq!(status, 200, "{options}");
    let challenge = sewa_approval::decode(options["challenge"].as_str().unwrap()).unwrap();
    let (status, registered) = controller
        .send(
            "POST",
            "/api/passkeys",
            Some(json!({
                "name": "laptop",
                "credential_id": sewa_approval::encode(&key.id),
                "algorithm": key.algorithm().cose(),
                "authenticator_data": sewa_approval::encode(&key.registration_data(RP_ID)),
                "client_data_json": sewa_approval::encode(&Authenticator::client_data("webauthn.create", &challenge, ORIGIN)),
            })),
        )
        .await;
    assert_eq!(status, 201, "{registered}");

    let (pinned, log) = agent(vec![
        "pin".to_owned(),
        "--from-controller".to_owned(),
        "--state-dir".to_owned(),
        state_dir,
    ])
    .await;
    assert!(pinned, "{log}");
    assert!(
        log.contains("ES256,ML-DSA-87") || log.contains("ML-DSA-87,ES256"),
        "{log}"
    );
    assert_eq!(read(state.path(), "credential"), credential);
    let pinned: Pinned = serde_json::from_str(&read(state.path(), "approvers.json")).unwrap();
    assert_eq!(pinned.rp_id, RP_ID);
    assert_eq!(pinned.keys.len(), 2);
    assert!(pinned.keys.contains(&key.approver(LOGIN)));
    assert!(
        pinned
            .keys
            .iter()
            .any(|approver| approver.algorithm == Algorithm::Es256
                && approver.id == sewa_approval::encode(&legacy.id))
    );

    let credential = credential.trim();
    let instance = Uuid::new_v4();
    controller.opamp(credential, report(instance, None)).await;
    let (status, role) = controller
        .send("POST", "/api/roles", Some(json!({ "name": "build-role" })))
        .await;
    assert_eq!(status, 201, "{role}");
    let role = role["id"].as_str().unwrap().to_owned();
    let (status, _) = controller
        .send(
            "PUT",
            &format!("/api/roles/{role}"),
            Some(json!({ "name": "build-role", "items": [{ "kind": "package", "name": "jq", "version": "latest" }] })),
        )
        .await;
    assert_eq!(status, 200);
    let (status, _) = controller
        .send(
            "POST",
            &format!("/api/hosts/{host}/edits"),
            Some(json!({ "edits": [{ "op": "host_role_add", "role": role }] })),
        )
        .await;
    assert_eq!(status, 200);
    let (_, host_state) = controller
        .send("GET", &format!("/api/hosts/{host}/state"), None)
        .await;
    let config_hash = sewa_controller::desired::hash(host_state["config"].as_str().unwrap());
    let plan = json!({ "config": "current", "config_hash": config_hash, "plan_hash": "p1", "exit_code": 2, "plan": {}, "error": null });
    controller
        .opamp(
            credential,
            report(
                instance,
                Some(CustomMessage {
                    capability: "io.sewa.plan".to_owned(),
                    r#type: "plan".to_owned(),
                    data: plan.to_string().into_bytes(),
                }),
            ),
        )
        .await;

    let (status, sync) = controller
        .send("POST", "/api/syncs", Some(json!({ "hosts": [host] })))
        .await;
    assert_eq!(status, 201, "{sync}");
    let id = sync["id"].as_str().unwrap().to_owned();
    let (status, options) = controller
        .send(
            "POST",
            &format!("/api/syncs/{id}/approval"),
            Some(json!({ "hosts": null })),
        )
        .await;
    assert_eq!(status, 200, "{options}");
    let challenge = sewa_approval::decode(options["challenge"].as_str().unwrap()).unwrap();
    let mut body = serde_json::to_value(key.assert(RP_ID, ORIGIN, &challenge)).unwrap();
    body["approval_id"] = options["approval_id"].clone();
    let (status, approved) = controller
        .send("POST", &format!("/api/syncs/{id}/approve"), Some(body))
        .await;
    assert_eq!(status, 200, "{approved}");

    let custom = controller
        .opamp(credential, report(instance, None))
        .await
        .custom_message
        .unwrap();
    assert_eq!(custom.r#type, "approval");
    let signed: Signed = serde_json::from_slice(&custom.data).unwrap();
    let approver =
        sewa_approval::verify(&pinned, &signed.assertion, &signed.approval.challenge()).unwrap();
    assert_eq!(approver.algorithm, Algorithm::MlDsa87);
}

#[test]
fn pin_from_controller_refuses_plain_http_and_changes_nothing() {
    let state = tempfile::tempdir().unwrap();
    let legacy = Authenticator::new(9);
    let pinned = Pinned {
        rp_id: RP_ID.to_owned(),
        origin: ORIGIN.to_owned(),
        keys: vec![legacy.approver(LOGIN)],
    };
    std::fs::write(
        state.path().join("server"),
        "http://controller.example:8080\n",
    )
    .unwrap();
    std::fs::write(state.path().join("credential"), "secret\n").unwrap();
    std::fs::write(
        state.path().join("approvers.json"),
        serde_json::to_vec_pretty(&pinned).unwrap(),
    )
    .unwrap();
    let files = || {
        ["server", "credential", "approvers.json"]
            .map(|name| std::fs::read(state.path().join(name)).unwrap())
    };
    let before = files();

    let output = Command::new(env!("CARGO_BIN_EXE_sewa-agent"))
        .args([
            "--log-format=pretty",
            "pin",
            "--from-controller",
            "--state-dir",
        ])
        .arg(state.path())
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success(), "{log}");
    assert!(
        log.contains("http://controller.example:8080 does not use https"),
        "{log}"
    );
    assert!(log.contains("pin from stdin"), "{log}");
    assert_eq!(files(), before);
}
