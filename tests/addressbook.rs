mod common;

use axum::http::{Method, StatusCode};
use common::{
    expect_ok_empty_json, expect_ok_json, login_as, login_like_flutter, post_json, post_sysinfo,
    setup_app,
};
use serde_json::{Value, json};

async fn fetch_ab_peers(app: &axum::Router, token: &str, guid: &str) -> Value {
    expect_ok_json(
        app,
        Method::POST,
        &format!("/api/ab/peers?current=1&pageSize=100&ab={guid}"),
        Some(token),
        None,
    )
    .await
}

async fn fetch_ab_tags(app: &axum::Router, token: &str, guid: &str) -> Vec<Value> {
    expect_ok_json(
        app,
        Method::POST,
        &format!("/api/ab/tags/{guid}"),
        Some(token),
        None,
    )
    .await
    .as_array()
    .expect("/api/ab/tags/{guid} MUST return JSON array directly")
    .clone()
}

fn find_peer<'a>(ab_peers: &'a Value, id: &str) -> &'a Value {
    ab_peers["data"]
        .as_array()
        .expect("ab peers data array")
        .iter()
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| panic!("peer {id} not found in {ab_peers}"))
}

#[tokio::test]
async fn test_address_book_v2_full_lifecycle_and_empty_mutation_bodies() {
    let app = setup_app().await;

    // Machine A & B report sysinfo & login
    let (status, _) = post_sysinfo(
        &app,
        None,
        json!({
            "id": "111222333", "uuid": "u-a", "hostname": "Home-PC",
            "username": "alice", "os": "windows / Windows 11", "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _) = post_sysinfo(
        &app,
        None,
        json!({
            "id": "222333444", "uuid": "u-b", "hostname": "Ubuntu-Box",
            "username": "bob", "os": "ubuntu / Ubuntu 24.04", "version": "1.3.7"
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = login_like_flutter(
        &app,
        "admin",
        "admin123456",
        Some("111222333"),
        Some("u-a"),
        Some("Home-PC"),
        Some("windows"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, login_b, _) = login_like_flutter(
        &app,
        "admin",
        "admin123456",
        Some("222333444"),
        Some("u-b"),
        Some("Ubuntu-Box"),
        Some("linux"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = login_b["access_token"].as_str().unwrap();

    // 1. POST /api/ab/personal -> {guid} & POST /api/ab/settings -> {max_peer_one_ab: 0}
    let personal = expect_ok_json(&app, Method::POST, "/api/ab/personal", Some(token), None).await;
    let guid = personal["guid"]
        .as_str()
        .expect("personal ab guid")
        .to_string();
    assert!(!guid.is_empty());

    let settings = expect_ok_json(&app, Method::POST, "/api/ab/settings", Some(token), None).await;
    assert_eq!(settings["max_peer_one_ab"], 0);

    // 2. POST /api/ab/peers -> ALREADY contains Machine A & B with same_server: true and live sysinfo
    let ab_peers = fetch_ab_peers(&app, token, &guid).await;
    assert_eq!(ab_peers["total"], 2);
    let p_a = find_peer(&ab_peers, "111222333");
    assert_eq!(p_a["same_server"], true);
    assert_eq!(p_a["hostname"], "Home-PC");
    assert_eq!(p_a["username"], "alice");
    assert_eq!(p_a["platform"], "Windows");
    let p_b = find_peer(&ab_peers, "222333444");
    assert_eq!(p_b["same_server"], true);
    assert_eq!(p_b["hostname"], "Ubuntu-Box");
    assert_eq!(p_b["username"], "bob");
    assert_eq!(p_b["platform"], "Linux");

    // 3. POST /api/ab/tag/add/{guid} -> MUST return 200 AND EMPTY BODY ""
    let tag_add_url = format!("/api/ab/tag/add/{guid}");
    expect_ok_empty_json(
        &app,
        Method::POST,
        &tag_add_url,
        Some(token),
        Some(json!({"name": "prod", "color": 4282073846_i64})),
    )
    .await;
    expect_ok_empty_json(
        &app,
        Method::POST,
        &tag_add_url,
        Some(token),
        Some(json!({"name": "home", "color": 4279355265_i64})),
    )
    .await;

    // 4. POST /api/ab/tags/{guid} -> returns JSON ARRAY directly
    let tags = fetch_ab_tags(&app, token, &guid).await;
    assert_eq!(tags.len(), 2);
    assert!(
        tags.iter()
            .any(|t| t["name"] == "prod" && t["color"] == 4282073846_i64)
    );
    assert!(
        tags.iter()
            .any(|t| t["name"] == "home" && t["color"] == 4279355265_i64)
    );

    // 5. POST /api/ab/peer/add/{guid} -> 200 EMPTY BODY ""
    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{guid}"),
        Some(token),
        Some(json!({
            "id": "333 444 555",
            "alias": "MacBook",
            "username": "luo",
            "hostname": "MacBook-Pro",
            "platform": "Mac OS",
            "tags": ["prod", "home"],
            "note": "work laptop",
            "hash": "hash-v1"
        })),
    )
    .await;

    // 6. PUT /api/ab/peer/update/{guid} with ONLY {id, alias} -> preserves tags/note/hash
    let peer_upd_url = format!("/api/ab/peer/update/{guid}");
    expect_ok_empty_json(
        &app,
        Method::PUT,
        &peer_upd_url,
        Some(token),
        Some(json!({"id": "333444555", "alias": "MacBook-M3"})),
    )
    .await;

    let ab_peers = fetch_ab_peers(&app, token, &guid).await;
    let p_mac = find_peer(&ab_peers, "333444555");
    assert_eq!(p_mac["alias"], "MacBook-M3");
    assert_eq!(
        p_mac["note"], "work laptop",
        "partial update must not wipe note"
    );
    assert_eq!(
        p_mac["hash"], "hash-v1",
        "partial update must not wipe hash"
    );
    assert_eq!(
        p_mac["tags"],
        json!(["prod", "home"]),
        "partial update must not wipe tags"
    );
    assert_eq!(p_mac["same_server"], false);

    // 7. PUT /api/ab/peer/update/{guid} with ONLY {id, hash} -> preserves alias & note
    expect_ok_empty_json(
        &app,
        Method::PUT,
        &peer_upd_url,
        Some(token),
        Some(json!({"id": "333444555", "hash": "hash-v2"})),
    )
    .await;

    let ab_peers = fetch_ab_peers(&app, token, &guid).await;
    let p_mac = find_peer(&ab_peers, "333444555");
    assert_eq!(p_mac["hash"], "hash-v2");
    assert_eq!(
        p_mac["alias"], "MacBook-M3",
        "hash update must preserve alias"
    );
    assert_eq!(
        p_mac["note"], "work laptop",
        "hash update must preserve note"
    );

    // 8. PUT /api/ab/tag/rename/{guid} -> 200 EMPTY BODY "", renames tag on peers too
    expect_ok_empty_json(
        &app,
        Method::PUT,
        &format!("/api/ab/tag/rename/{guid}"),
        Some(token),
        Some(json!({"old": "prod", "new": "production"})),
    )
    .await;

    let ab_peers = fetch_ab_peers(&app, token, &guid).await;
    let mac_tags: Vec<&str> = find_peer(&ab_peers, "333444555")["tags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        mac_tags.contains(&"production"),
        "renamed tag should update peer tags: {mac_tags:?}"
    );
    assert!(
        !mac_tags.contains(&"prod"),
        "old tag should be replaced on peer: {mac_tags:?}"
    );
    assert!(mac_tags.contains(&"home"));

    // 9. PUT /api/ab/tag/update/{guid} -> 200 EMPTY BODY "", updates color
    expect_ok_empty_json(
        &app,
        Method::PUT,
        &format!("/api/ab/tag/update/{guid}"),
        Some(token),
        Some(json!({"name": "production", "color": 4293866052_i64})),
    )
    .await;
    let tags = fetch_ab_tags(&app, token, &guid).await;
    assert!(
        tags.iter()
            .any(|t| t["name"] == "production" && t["color"] == 4293866052_i64)
    );

    // 10. DELETE /api/ab/tag/{guid} -> 200 EMPTY BODY "", removes tag from peers
    expect_ok_empty_json(
        &app,
        Method::DELETE,
        &format!("/api/ab/tag/{guid}"),
        Some(token),
        Some(json!(["production"])),
    )
    .await;
    let tags = fetch_ab_tags(&app, token, &guid).await;
    assert!(!tags.iter().any(|t| t["name"] == "production"));
    assert!(tags.iter().any(|t| t["name"] == "home"));
    let ab_peers = fetch_ab_peers(&app, token, &guid).await;
    assert_eq!(find_peer(&ab_peers, "333444555")["tags"], json!(["home"]));

    // 11. DELETE /api/ab/peer/{guid} -> 200 EMPTY BODY ""
    expect_ok_empty_json(
        &app,
        Method::DELETE,
        &format!("/api/ab/peer/{guid}"),
        Some(token),
        Some(json!(["333444555"])),
    )
    .await;
    let ab_peers = fetch_ab_peers(&app, token, &guid).await;
    assert_eq!(ab_peers["total"], 2);
    assert!(
        !ab_peers["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "333444555")
    );
}

#[tokio::test]
async fn test_legacy_address_book_v1_round_trip() {
    let app = setup_app().await;
    let token = login_as(&app, "admin", "admin123456").await;

    let inner = json!({
        "tags": ["lab", "gpu"],
        "peers": [{
            "id": "444555666",
            "username": "ml",
            "hostname": "GPU-Node",
            "platform": "Linux",
            "alias": "RTX4090",
            "tags": ["lab", "gpu"],
            "hash": "legacy-hash-123"
        }],
        "tag_colors": json!({"lab": 4280391411_i64, "gpu": 4294198070_i64}).to_string()
    });

    expect_ok_empty_json(
        &app,
        Method::POST,
        "/api/ab",
        Some(&token),
        Some(json!({"data": inner.to_string()})),
    )
    .await;

    for invalid in [
        json!({}),
        json!([{"peers": [], "tags": []}]),
        json!({"data":null}),
        json!({"data":""}),
        json!({"data":"  "}),
        json!({"data":"{"}),
        json!({"data":"[]"}),
        json!({"data":{}}),
        json!({"data":{"tags":[]}}),
        json!({"data":{"tags":[],"peers":[{"id":"123456"},{"id":""}]}}),
    ] {
        let (status, _, text) = post_json(&app, "/api/ab", Some(&token), Some(invalid)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{text}");
    }
    let resp = expect_ok_json(&app, Method::GET, "/api/ab", Some(&token), None).await;
    assert_eq!(resp["licensed_devices"], 0);
    let data_str = resp["data"].as_str().expect("legacy ab data string");
    let decoded: Value = serde_json::from_str(data_str).expect("inner legacy ab json");

    let tags: Vec<&str> = decoded["tags"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(tags.contains(&"lab"));
    assert!(tags.contains(&"gpu"));

    let peers = decoded["peers"].as_array().unwrap();
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0]["id"], "444555666");
    assert_eq!(peers[0]["alias"], "RTX4090");
    assert_eq!(peers[0]["hash"], "legacy-hash-123");

    let tag_colors_str = decoded["tag_colors"]
        .as_str()
        .expect("tag_colors json string");
    let tag_colors: Value = serde_json::from_str(tag_colors_str).expect("tag_colors map");
    assert_eq!(tag_colors["lab"], 4280391411_i64);
    assert_eq!(tag_colors["gpu"], 4294198070_i64);
    // Legacy clients that omit `tags` while providing an explicit `peers` array are supported.
    expect_ok_empty_json(
        &app,
        Method::POST,
        "/api/ab",
        Some(&token),
        Some(json!({"data":{"peers": []}})),
    )
    .await;
    let after = expect_ok_json(&app, Method::GET, "/api/ab", Some(&token), None).await;
    let data: Value = serde_json::from_str(after["data"].as_str().unwrap()).unwrap();
    assert_eq!(data["peers"], json!([]));
    assert_eq!(data["tags"], json!([]));
}

#[tokio::test]
async fn test_shared_ab_and_device_group_permissions_across_users() {
    let app = setup_app().await;
    let admin_token = login_as(&app, "admin", "admin123456").await;

    // Admin creates regular user `bob`
    let bob_user = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/users",
        Some(&admin_token),
        Some(json!({
            "username": "bob", "password": "bobpassword", "display_name": "Bob Ops",
            "email": "bob@example.com", "note": "team member", "is_admin": false
        })),
    )
    .await;
    let bob_id = bob_user["id"].as_i64().expect("bob id");
    assert_eq!(bob_user["name"], "bob");
    assert_eq!(bob_user["is_admin"], false);

    let bob_token = login_as(&app, "bob", "bobpassword").await;

    // Bob cannot call admin-only endpoints
    let (status, _, _) = post_json(
        &app,
        "/api/console/groups",
        Some(&bob_token),
        Some(json!({"name": "Illegal Group", "note": "", "user_ids": []})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // --- Part 1: Shared Address Book permissions ---
    let shared_ab = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/address-books",
        Some(&admin_token),
        Some(json!({
            "name": "Ops Shared AB", "note": "Production servers",
            "password": "shared-secret-pw", "shares": [{"user_id": bob_id, "rule": 1}]
        })),
    )
    .await;
    let shared_guid = shared_ab["guid"]
        .as_str()
        .expect("shared ab guid")
        .to_string();

    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/tag/add/{shared_guid}"),
        Some(&admin_token),
        Some(json!({"name": "ops", "color": 4282073846_i64})),
    )
    .await;
    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{shared_guid}"),
        Some(&admin_token),
        Some(json!({
            "id": "555666777", "alias": "DB-Primary", "hostname": "db-01",
            "platform": "Linux", "tags": ["ops"], "note": "primary db"
        })),
    )
    .await;

    // Bob sees the Shared AB via POST /api/ab/shared/profiles with rule=1
    let profiles = expect_ok_json(
        &app,
        Method::POST,
        "/api/ab/shared/profiles?current=1&pageSize=100",
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(profiles["total"], 1);
    assert_eq!(profiles["data"][0]["guid"], shared_guid);
    assert_eq!(profiles["data"][0]["rule"], 1);
    assert_eq!(profiles["data"][0]["owner"], "admin");

    // Bob can read peers & tags, but gets 403 mutating a Read-only Shared AB
    let shared_peers = fetch_ab_peers(&app, &bob_token, &shared_guid).await;
    assert_eq!(shared_peers["total"], 1);
    assert_eq!(shared_peers["data"][0]["id"], "555666777");
    assert_eq!(fetch_ab_tags(&app, &bob_token, &shared_guid).await.len(), 1);

    let (status, _, _) = post_json(
        &app,
        &format!("/api/ab/peer/add/{shared_guid}"),
        Some(&bob_token),
        Some(json!({"id": "888999000", "alias": "ShouldFail"})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = post_json(
        &app,
        &format!("/api/ab/tag/add/{shared_guid}"),
        Some(&bob_token),
        Some(json!({"name": "forbidden-tag", "color": 4282073846_i64})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Admin upgrades Bob's share permission to Read/Write (rule = 2) -> Bob can add peers
    expect_ok_json(
        &app,
        Method::PUT,
        &format!("/api/console/address-books/{shared_guid}"),
        Some(&admin_token),
        Some(json!({
            "name": "Ops Shared AB", "note": "Production servers RW",
            "password": "shared-secret-pw", "shares": [{"user_id": bob_id, "rule": 2}]
        })),
    )
    .await;
    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{shared_guid}"),
        Some(&bob_token),
        Some(json!({"id": "888999000", "alias": "Bob-Added-Server", "platform": "Linux"})),
    )
    .await;

    let shared_peers = fetch_ab_peers(&app, &bob_token, &shared_guid).await;
    assert_eq!(shared_peers["total"], 2);
    assert!(
        shared_peers["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "888999000")
    );

    // --- Part 2: Device Group access permissions ---
    expect_ok_json(
        &app,
        Method::POST,
        "/api/console/devices",
        Some(&admin_token),
        Some(json!({
            "id": "777888999", "hostname": "Prod-Gateway", "platform": "Linux",
            "note": "core gateway", "add_to_ab": false
        })),
    )
    .await;

    let bob_peers_before = expect_ok_json(
        &app,
        Method::GET,
        "/api/peers?current=1&pageSize=100&accessible=&status=1",
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(bob_peers_before["total"], 0);

    let group = expect_ok_json(
        &app,
        Method::POST,
        "/api/console/groups",
        Some(&admin_token),
        Some(json!({"name": "Ops Servers", "note": "Shared ops devices", "user_ids": [bob_id]})),
    )
    .await;
    let group_id = group["id"].as_i64().expect("group id");

    let updated_dev = expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/777888999",
        Some(&admin_token),
        Some(json!({"device_group_id": group_id})),
    )
    .await;
    assert_eq!(updated_dev["device_group_id"], group_id);

    let bob_groups = expect_ok_json(
        &app,
        Method::GET,
        "/api/device-group/accessible?current=1&pageSize=100",
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(bob_groups["total"], 1);
    assert_eq!(bob_groups["data"][0]["name"], "Ops Servers");

    let bob_peers_after = expect_ok_json(
        &app,
        Method::GET,
        "/api/peers?current=1&pageSize=100&accessible=&status=1",
        Some(&bob_token),
        None,
    )
    .await;
    assert_eq!(bob_peers_after["total"], 1);
    assert_eq!(bob_peers_after["data"][0]["id"], "777888999");
    assert_eq!(
        bob_peers_after["data"][0]["device_group_name"],
        "Ops Servers"
    );

    // Verify omitted vs explicit null on PUT /api/console/devices/{id}
    let kept_dev = expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/777888999",
        Some(&admin_token),
        Some(json!({"note": "updated note only"})),
    )
    .await;
    assert_eq!(kept_dev["note"], "updated note only");
    assert_eq!(
        kept_dev["device_group_id"], group_id,
        "omitted device_group_id must keep existing group"
    );

    let cleared_dev = expect_ok_json(
        &app,
        Method::PUT,
        "/api/console/devices/777888999",
        Some(&admin_token),
        Some(json!({"device_group_id": null})),
    )
    .await;
    assert!(
        cleared_dev["device_group_id"].is_null(),
        "explicit null device_group_id must clear group"
    );
}

#[tokio::test]
async fn full_control_cannot_delegate_managed_peers_or_edit_shares() {
    let (app, store) = common::setup_app_with_config(common::test_config()).await;
    let admin = store.get_user_by_username("admin").await.unwrap().unwrap();
    let editor = store
        .create_user("editor", "password", "", "", "", false)
        .await
        .unwrap();
    let token = login_as(&app, "editor", "password").await;
    let shared = store
        .create_shared_address_book(
            admin.id,
            "Fleet",
            "",
            "",
            &[rustdeck::store::AddressBookShare {
                user_id: editor.id,
                username: editor.username.clone(),
                rule: rustdeck::store::SHARE_RULE_FULL_CONTROL,
            }],
        )
        .await
        .unwrap();
    let guid = &shared.guid;
    let id = "987654321";
    store
        .create_manual_device(
            id,
            "private-host",
            "Linux",
            "",
            Some(admin.id),
            None,
            std::time::Duration::from_secs(90),
        )
        .await
        .unwrap();
    for (method, action) in [(Method::POST, "add"), (Method::PUT, "update")] {
        let (status, _, _) = common::send_json(
            &app,
            method,
            &format!("/api/ab/peer/{action}/{guid}"),
            Some(&token),
            Some(json!({"id":id})),
        )
        .await;
        assert_eq!(status, StatusCode::FORBIDDEN);
    }
    let url = format!("/api/console/address-books/{guid}");
    let (status, _, _) = common::put_json(
        &app,
        &url,
        Some(&token),
        Some(json!({"name":"Fleet", "shares":[]})),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    expect_ok_json(
        &app,
        Method::PUT,
        &url,
        Some(&token),
        Some(json!({"name":"Renamed"})),
    )
    .await;
    assert!(
        store
            .resolve_web_remote_access(&editor, id)
            .await
            .unwrap()
            .is_none()
    );

    let personal = store.ensure_personal_ab(editor.id).await.unwrap();
    let path = format!("/api/ab/peer/add/{}", personal.guid);
    expect_ok_empty_json(
        &app,
        Method::POST,
        &path,
        Some(&token),
        Some(json!({"id":id,"hostname":"local-alias"})),
    )
    .await;
    let peers = fetch_ab_peers(&app, &token, &personal.guid).await;
    let peer = find_peer(&peers, id);
    assert_eq!(peer["same_server"], false);
    assert_eq!(peer["hostname"], "local-alias");
    assert_eq!(peer["platform"], "");

    let admin_token = login_as(&app, "admin", "admin123456").await;
    expect_ok_empty_json(
        &app,
        Method::POST,
        &format!("/api/ab/peer/add/{guid}"),
        Some(&admin_token),
        Some(json!({"id":id})),
    )
    .await;
    let visible = fetch_ab_peers(&app, &token, &personal.guid).await;
    assert_eq!(find_peer(&visible, id)["hostname"], "private-host");
    assert_eq!(find_peer(&visible, id)["same_server"], true);
}
