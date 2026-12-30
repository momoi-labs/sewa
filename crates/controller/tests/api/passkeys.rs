use super::*;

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

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn another_admin_can_revoke_the_last_passkey_once(pool: PgPool) {
    let app = app(pool.clone());
    let key = passkey();
    let (status, created) = register_passkey(&app, &key, ORIGIN).await;
    assert_eq!(status, StatusCode::CREATED);
    let id = created["id"].as_str().unwrap();
    let uri = format!("/api/passkeys/{id}");
    assert_eq!(
        json_call(&app, OTHER_USER, "DELETE", &uri, None).await,
        (StatusCode::FORBIDDEN, json!({ "error": "not_admin" }))
    );
    assert_eq!(
        json_call(&app, SECOND_ADMIN, "DELETE", &uri, None).await.0,
        StatusCode::NO_CONTENT
    );
    for path in [
        uri,
        format!("/api/passkeys/{}", Uuid::new_v4()),
        "/api/passkeys/invalid".to_owned(),
    ] {
        assert_eq!(
            json_call(&app, ADMIN, "DELETE", &path, None).await,
            (StatusCode::NOT_FOUND, json!({ "error": "unknown_passkey" }))
        );
    }
    let revoked: Vec<Value> =
        sqlx::query_scalar("SELECT data FROM events WHERE kind = 'passkey.revoked'")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(
        revoked,
        [json!({ "by": "ops@example.com", "passkey_id": id, "name": "laptop" })]
    );
    assert_eq!(
        json_call(&app, ADMIN, "GET", "/api/passkeys", None).await,
        (StatusCode::OK, json!([]))
    );
    let (_, approvers) = json_call(&app, NODE, "GET", "/approvers", None).await;
    assert_eq!(approvers["keys"], json!([]));
    let (_, options) = json_call(&app, ADMIN, "POST", "/api/passkeys/options", None).await;
    assert_eq!(
        options["exclude_credentials"],
        json!([created["credential_id"]])
    );
    assert_eq!(
        register_passkey(&app, &key, ORIGIN).await,
        (StatusCode::CONFLICT, json!({ "error": "passkey_exists" }))
    );
    let (host, _, _) = planned_host(&app, "build-1").await;
    let sync = start_sync(&app, json!([host])).await;
    assert_eq!(
        approve_with(&app, &sync, &key, None).await,
        (StatusCode::CONFLICT, json!({ "error": "no_passkey" }))
    );
}

#[sqlx::test(migrator = "sewa_controller::MIGRATOR")]
async fn a_revoked_passkey_keeps_its_history_but_cannot_sign_again(pool: PgPool) {
    let app = app(pool);
    let key = passkey();
    let (_, created) = register_passkey(&app, &key, ORIGIN).await;
    let other = Authenticator::generate(Algorithm::Es384, 2);
    let (_, active) = register_passkey(&app, &other, ORIGIN).await;
    let (host, _, _) = planned_host(&app, "build-1").await;
    let first = start_sync(&app, json!([host])).await;
    let (status, signed) = approve_with(&app, &first, &key, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(signed["approvals"][0]["passkey"], "laptop");

    let next = start_sync(&app, json!([host])).await;
    let approval = format!("/api/syncs/{next}/approval");
    let (_, options) = json_call(&app, ADMIN, "POST", &approval, None).await;
    let body = sign_approval(&key, &options);

    let uri = format!("/api/passkeys/{}", created["id"].as_str().unwrap());
    assert_eq!(
        json_call(&app, ADMIN, "DELETE", &uri, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get_sync(&app, &first).await["approvals"],
        signed["approvals"]
    );
    let (_, list) = json_call(&app, ADMIN, "GET", "/api/passkeys", None).await;
    assert_eq!(list, json!([active]));
    let (_, approvers) = json_call(&app, NODE, "GET", "/approvers", None).await;
    assert_eq!(
        approvers["keys"],
        json!([other.approver("admin@example.com")])
    );
    let (_, options) = json_call(&app, ADMIN, "POST", &approval, None).await;
    assert_eq!(
        options["allow_credentials"],
        json!([active["credential_id"]])
    );
    let approve = format!("/api/syncs/{next}/approve");
    assert_eq!(
        json_call(&app, ADMIN, "POST", &approve, Some(body)).await,
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "invalid_assertion" })
        )
    );
    assert_eq!(get_sync(&app, &next).await["approvals"], json!([]));
    assert_eq!(
        approve_with(&app, &next, &other, None).await.0,
        StatusCode::OK
    );
}
