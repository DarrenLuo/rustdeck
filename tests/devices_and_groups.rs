mod common;

use axum::http::{Method, StatusCode};
use common::{login_like_flutter, post_heartbeat, post_sysinfo, send_empty, send_json, setup_app};
use serde_json::json;

#[tokio::test]
async fn batch_rejects_bad_inputs_before_changing_devices() {
    use common::{expect_ok_json, login_as, post_json};
    let app = setup_app().await;
    let token = login_as(&app, "admin", "admin123456").await;
    let id = "123456";
    let devices = "/api/console/devices";
    let batch = "/api/console/devices/batch";
    expect_ok_json(
        &app,
        Method::POST,
        devices,
        Some(&token),
        Some(json!({"id":id})),
    )
    .await;
    let ids: Vec<_> = (123456..=123656).map(|i| i.to_string()).collect();
    let (status, response, _) = post_json(
        &app,
        batch,
        Some(&token),
        Some(json!({"action":"delete","device_ids":ids})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        response["error"],
        "Batch size cannot exceed 200 devices per request"
    );
    for mut payload in [
        json!({"action":"assign_group"}),
        json!({"action":"assign_strategy"}),
        json!({"action":"set_watch_offline"}),
        json!({"action":"set_watch"}),
        json!({"action":"set_watch","watch_enabled":"true"}),
        json!({"action":"set_status"}),
        json!({"action":"set_status","status":2}),
    ] {
        payload["device_ids"] = json!([id]);
        let (status, _, raw) = post_json(&app, batch, Some(&token), Some(payload)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{raw}");
    }
    for mut payload in [
        json!({"action":"assign_group","group_id":null}),
        json!({"action":"assign_strategy","strategy_id":null}),
        json!({"action":"set_watch","watch_enabled":true}),
    ] {
        payload["device_ids"] = json!(vec![id; 201]);
        let result = expect_ok_json(&app, Method::POST, batch, Some(&token), Some(payload)).await;
        assert_eq!(result["succeeded"], json!([id]));
    }
}

#[tokio::test]
async fn test_sysinfo_heartbeat_and_multi_machine_visibility() {
    let app = setup_app().await;

    // Machine A logs in first (Windows)
    let (status, login_a, raw) = login_like_flutter(
        &app,
        "admin",
        "admin123456",
        Some("111222333"),
        Some("u-a"),
        Some("Home-PC"),
        Some("windows"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login A failed: {raw}");
    let _token_a = login_a["access_token"].as_str().unwrap().to_string();

    // Background daemon on unknown Machine B sends heartbeat (unauthenticated, text/plain body like sync.rs)
    let (status, hb_val, text) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "222333444",
            "uuid": "u-b",
            "ver": 10307,
            "modified_at": 0
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "heartbeat B failed: {text}");
    assert_eq!(
        hb_val["sysinfo"],
        json!(1),
        "unknown machine heartbeat should request sysinfo"
    );

    // POST /api/sysinfo_ver -> literal "1"
    let (status, _, text) = send_empty(&app, Method::POST, "/api/sysinfo_ver", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, "1");

    // Machine A and Machine B upload sysinfo (unauthenticated, plain text body like sync.rs)
    let (status, text) = post_sysinfo(
        &app,
        Some("text/plain"),
        json!({
            "id": "111222333",
            "uuid": "u-a",
            "hostname": "Home-PC",
            "username": "alice",
            "os": "windows / Windows 11 Pro",
            "cpu": "AMD Ryzen 9 7950X",
            "memory": "32GB",
            "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, "SYSINFO_UPDATED");

    let (status, text) = post_sysinfo(
        &app,
        Some("text/plain"),
        json!({
            "id": "222333444",
            "uuid": "u-b",
            "hostname": "Ubuntu-Lab",
            "username": "devops",
            "os": "ubuntu / Ubuntu 24.04",
            "cpu": "Intel Xeon E5",
            "memory": "64GB",
            "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, "SYSINFO_UPDATED");

    // Machine B sends heartbeat again -> now returns {} without sysinfo request
    let (status, hb_after, _) = post_heartbeat(
        &app,
        None,
        json!({
            "id": "222333444",
            "uuid": "u-b",
            "ver": 10307,
            "modified_at": 0
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        hb_after.get("sysinfo").is_none(),
        "heartbeat after sysinfo upload should not prompt for sysinfo: {hb_after}"
    );

    // Machine B logs in with the SAME admin account -> sees both machines
    let (status, login_b, raw) = login_like_flutter(
        &app,
        "admin",
        "admin123456",
        Some("222333444"),
        Some("u-b"),
        Some("Ubuntu-Lab"),
        Some("linux"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "login B failed: {raw}");
    let token_b = login_b["access_token"].as_str().unwrap();

    // GET /api/peers?current=1&pageSize=100&accessible=&status=1 -> returns BOTH Machine A and B
    let (status, peers_resp, raw) = send_json(
        &app,
        Method::GET,
        "/api/peers?current=1&pageSize=100&accessible=&status=1",
        Some(token_b),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "get peers failed: {raw}");
    assert_eq!(peers_resp["total"], 2);
    let peers = peers_resp["data"].as_array().expect("peers data array");
    assert_eq!(peers.len(), 2);

    let peer_a = peers
        .iter()
        .find(|p| p["id"] == "111222333")
        .expect("Machine A in /api/peers");
    assert_eq!(peer_a["info"]["device_name"], "Home-PC");
    assert_eq!(peer_a["info"]["username"], "alice");
    assert!(
        peer_a["info"]["os"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .starts_with("windows"),
        "Windows info.os must start with windows: {:?}",
        peer_a["info"]["os"]
    );
    assert_eq!(peer_a["user_name"], "admin");

    let peer_b = peers
        .iter()
        .find(|p| p["id"] == "222333444")
        .expect("Machine B in /api/peers");
    assert_eq!(peer_b["info"]["device_name"], "Ubuntu-Lab");
    assert_eq!(peer_b["info"]["username"], "devops");
    assert!(
        peer_b["info"]["os"]
            .as_str()
            .unwrap_or("")
            .to_lowercase()
            .starts_with("linux"),
        "Ubuntu info.os must be prefixed with linux so PeerPayload._platform() parses Linux: {:?}",
        peer_b["info"]["os"]
    );
    assert_eq!(peer_b["user_name"], "admin");

    // GET /api/users?current=1&pageSize=100&accessible=&status=1
    let (status, users_resp, raw) = send_json(
        &app,
        Method::GET,
        "/api/users?current=1&pageSize=100&accessible=&status=1",
        Some(token_b),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "get users failed: {raw}");
    assert_eq!(users_resp["total"], 1);
    assert_eq!(users_resp["data"][0]["name"], "admin");

    // GET /api/device-group/accessible
    let (status, dg_resp, raw) = send_json(
        &app,
        Method::GET,
        "/api/device-group/accessible?current=1&pageSize=100",
        Some(token_b),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "get accessible device groups failed: {raw}"
    );
    assert_eq!(dg_resp["total"], 0);
    assert!(dg_resp["data"].is_array());
}
