mod common;

use axum::http::{Method, StatusCode};
use common::{
    login_as, login_like_flutter, post_heartbeat, post_sysinfo, send_json, send_raw, setup_app,
};
use serde_json::json;

#[tokio::test]
async fn test_strategy_push_and_blocked_option_filtering() {
    let app = setup_app().await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // 1. Admin creates strategy with valid options + forbidden RustDesk blocked keys
    let (status, strat, raw) = send_json(
        &app,
        Method::POST,
        "/api/console/strategies",
        Some(&admin_token),
        Some(json!({
            "name": "Strict Security Policy",
            "note": "Disable clipboard & enforce auto-disconnect",
            "config_options": {
                "enable-clipboard": "N",
                "allow-auto-disconnect": "Y",
                "auto-disconnect-timeout": "15",
                "api-server": "http://evil",
                "key": "evil",
                "custom-rendezvous-server": "evil",
                "stop-service": "Y"
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "create strategy failed: {raw}");
    let strat_id = strat["id"].as_i64().expect("strategy id");
    let strat_updated_v1 = strat["updated_at"].as_i64().expect("strategy updated_at");
    let opts = strat["config_options"]
        .as_object()
        .expect("config_options obj");
    assert_eq!(opts.get("enable-clipboard"), Some(&json!("N")));
    assert_eq!(opts.get("allow-auto-disconnect"), Some(&json!("Y")));
    assert_eq!(opts.get("auto-disconnect-timeout"), Some(&json!("15")));
    assert!(
        opts.get("api-server").is_none(),
        "api-server must be stripped"
    );
    assert!(opts.get("key").is_none(), "key must be stripped");
    assert!(
        opts.get("custom-rendezvous-server").is_none(),
        "custom-rendezvous-server must be stripped"
    );
    assert!(
        opts.get("stop-service").is_none(),
        "stop-service must be stripped"
    );

    // 2. Register device + bind strategy via device group
    let (status, _) = post_sysinfo(
        &app,
        None,
        json!({
            "id": "555111222",
            "uuid": "u-strat",
            "hostname": "Managed-PC",
            "username": "ops",
            "os": "windows / Windows 11",
            "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, group, raw) = send_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&admin_token),
        Some(json!({
            "name": "Managed Workstations",
            "note": "Policy bound group",
            "user_ids": [],
            "strategy_id": strat_id
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "create group with strategy failed: {raw}"
    );
    let group_id = group["id"].as_i64().unwrap();
    assert_eq!(group["strategy_id"], strat_id);
    assert_eq!(group["strategy_name"], "Strict Security Policy");

    let (status, _, raw) = send_json(
        &app,
        Method::PUT,
        "/api/console/devices/555111222",
        Some(&admin_token),
        Some(json!({ "device_group_id": group_id })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "assign device to group failed: {raw}"
    );

    // 3. Heartbeat with modified_at: 0 -> receives strategy.config_options + modified_at == updated_at
    let (status, hb1, text) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "555111222",
            "uuid": "u-strat",
            "ver": 10307,
            "modified_at": 0
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "heartbeat 1 failed: {text}");
    assert_eq!(hb1["modified_at"], strat_updated_v1);
    let pushed_opts = hb1["strategy"]["config_options"]
        .as_object()
        .expect("heartbeat strategy.config_options");
    assert_eq!(pushed_opts.get("enable-clipboard"), Some(&json!("N")));
    assert_eq!(pushed_opts.get("allow-auto-disconnect"), Some(&json!("Y")));
    assert_eq!(
        pushed_opts.get("auto-disconnect-timeout"),
        Some(&json!("15"))
    );
    assert!(pushed_opts.get("api-server").is_none());
    assert!(pushed_opts.get("key").is_none());
    assert!(pushed_opts.get("custom-rendezvous-server").is_none());

    // 4. Next heartbeat with matching modified_at -> does NOT re-send strategy
    let (status, hb2, text) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "555111222",
            "uuid": "u-strat",
            "ver": 10307,
            "modified_at": strat_updated_v1
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "heartbeat 2 failed: {text}");
    assert!(
        hb2.get("strategy").is_none(),
        "matching modified_at must not re-send strategy: {hb2}"
    );
    assert!(
        hb2.get("modified_at").is_none(),
        "matching modified_at must not re-send modified_at: {hb2}"
    );

    // 5. Admin updates strategy -> updated_at strictly advances -> heartbeat with old modified_at receives update
    let (status, strat_v2, raw) = send_json(
        &app,
        Method::PUT,
        &format!("/api/console/strategies/{strat_id}"),
        Some(&admin_token),
        Some(json!({
            "name": "Strict Security Policy",
            "note": "Updated v2",
            "config_options": {
                "enable-clipboard": "Y",
                "enable-file-transfer": "N",
                "relay-server": "evil.relay"
            }
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "update strategy failed: {raw}");
    let strat_updated_v2 = strat_v2["updated_at"].as_i64().unwrap();
    assert!(
        strat_updated_v2 > strat_updated_v1,
        "updated_at must strictly advance: v1={strat_updated_v1}, v2={strat_updated_v2}"
    );
    assert!(
        strat_v2["config_options"].get("relay-server").is_none(),
        "relay-server must be stripped on update"
    );

    let (status, hb3, text) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "555111222",
            "uuid": "u-strat",
            "ver": 10307,
            "modified_at": strat_updated_v1
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "heartbeat 3 failed: {text}");
    assert_eq!(hb3["modified_at"], strat_updated_v2);
    assert_eq!(hb3["strategy"]["config_options"]["enable-clipboard"], "Y");
    assert_eq!(
        hb3["strategy"]["config_options"]["enable-file-transfer"],
        "N"
    );
    assert!(
        hb3["strategy"]["config_options"]
            .get("relay-server")
            .is_none()
    );

    // 6. Direct device strategy override takes precedence over group strategy
    let (status, direct_strat, raw) = send_json(
        &app,
        Method::POST,
        "/api/console/strategies",
        Some(&admin_token),
        Some(json!({
            "name": "Direct Override Policy",
            "config_options": { "access-mode": "view" }
        })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "create direct strategy failed: {raw}"
    );
    let direct_id = direct_strat["id"].as_i64().unwrap();
    let direct_updated = direct_strat["updated_at"].as_i64().unwrap();

    let (status, updated_dev, raw) = send_json(
        &app,
        Method::PUT,
        "/api/console/devices/555111222",
        Some(&admin_token),
        Some(json!({ "strategy_id": direct_id })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "bind direct strategy failed: {raw}");
    assert_eq!(updated_dev["strategy_id"], direct_id);
    assert_eq!(updated_dev["strategy_name"], "Direct Override Policy");

    let (status, hb4, _) = post_heartbeat(
        &app,
        None,
        json!({
            "id": "555111222",
            "uuid": "u-strat",
            "modified_at": 0
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(hb4["modified_at"], direct_updated);
    assert_eq!(hb4["strategy"]["config_options"]["access-mode"], "view");
}

#[tokio::test]
async fn test_live_connections_and_remote_disconnect_kick() {
    let app = setup_app().await;

    // 1. Device A logs in & reports sysinfo
    let (status, login, raw) = login_like_flutter(
        &app,
        "admin",
        "admin123456",
        Some("111"),
        Some("u-111"),
        Some("Target-Host"),
        Some("windows"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "device A login failed: {raw}");
    let admin_token = login["access_token"].as_str().unwrap().to_string();

    let (status, _) = post_sysinfo(
        &app,
        None,
        json!({
            "id": "111",
            "uuid": "u-111",
            "hostname": "Target-Host",
            "username": "alice",
            "os": "windows / Windows 11",
            "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 2. Device A sends /api/audit/conn for incoming peer 999 (conn_id: 77, ip: 10.0.0.9)
    let (status, _, text) = send_raw(
        &app,
        Method::POST,
        "/api/audit/conn",
        None,
        Some("text/plain"),
        json!({
            "id": "111",
            "peer_id": "999",
            "conn_id": 77,
            "action": "new",
            "ip": "10.0.0.9"
        })
        .to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "audit/conn failed: {text}");

    // 3. Device A sends POST /api/heartbeat with conns: [77]
    let (status, _, text) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "111",
            "uuid": "u-111",
            "ver": 10307,
            "conns": [77]
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "heartbeat with conns failed: {text}"
    );

    // 4. GET /api/console/devices/active-conns returns enriched live connection
    let (status, active_resp, raw) = send_json(
        &app,
        Method::GET,
        "/api/console/devices/active-conns",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "active-conns failed: {raw}");
    let conns = active_resp["data"]
        .as_array()
        .expect("active-conns data array");
    assert_eq!(conns.len(), 1);
    assert_eq!(conns[0]["device_id"], "111");
    assert_eq!(conns[0]["device_hostname"], "Target-Host");
    assert_eq!(conns[0]["conn_id"], 77);
    assert_eq!(conns[0]["peer_id"], "999");
    assert_eq!(conns[0]["peer_ip"], "10.0.0.9");

    // Device list and overview reflect active_conn_count / active_connections
    let (status, devs, _) = send_json(
        &app,
        Method::GET,
        "/api/console/devices",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let dev_111 = devs["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "111")
        .expect("device 111 in list");
    assert_eq!(dev_111["active_conn_count"], 1);

    let (status, overview, _) = send_json(
        &app,
        Method::GET,
        "/api/console/overview",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(overview["stats"]["active_connections"], 1);

    // Unauthorized user cannot see or kick someone else's device
    let (status, _, _) = send_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({ "username": "charlie", "password": "charliepass", "is_admin": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let charlie_token = login_as(&app, "charlie", "charliepass").await;

    let (status, charlie_active, _) = send_json(
        &app,
        Method::GET,
        "/api/console/devices/active-conns",
        Some(&charlie_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(charlie_active["data"].as_array().unwrap().len(), 0);

    let (status, _, _) = send_json(
        &app,
        Method::POST,
        "/api/console/devices/111/disconnect",
        Some(&charlie_token),
        Some(json!({ "conn_id": 77 })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 5. Admin calls POST /api/console/devices/111/disconnect with { conn_id: 77 } -> 200
    let (status, kick_resp, raw) = send_json(
        &app,
        Method::POST,
        "/api/console/devices/111/disconnect",
        Some(&admin_token),
        Some(json!({ "conn_id": 77 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "disconnect kick failed: {raw}");
    assert_eq!(kick_resp["ok"], true);

    // 6. Device A next heartbeat receives "disconnect": [77]
    let (status, hb_kick, text) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "111",
            "uuid": "u-111",
            "ver": 10307,
            "conns": [77]
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "heartbeat kick delivery failed: {text}"
    );
    assert_eq!(hb_kick["disconnect"], json!([77]));

    // 7. Subsequent heartbeat has NO "disconnect" (queue drained) and empty conns clears active-conns
    let (status, hb_after, text) = post_heartbeat(
        &app,
        Some("text/plain"),
        json!({
            "id": "111",
            "uuid": "u-111",
            "ver": 10307,
            "conns": []
        }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "heartbeat after kick failed: {text}"
    );
    assert!(
        hb_after.get("disconnect").is_none(),
        "disconnect queue must be drained: {hb_after}"
    );

    let (status, active_after, _) = send_json(
        &app,
        Method::GET,
        "/api/console/devices/active-conns",
        Some(&admin_token),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(active_after["data"].as_array().unwrap().len(), 0);
}
