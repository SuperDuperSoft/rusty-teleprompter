use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use rusty_companion::*;
use serde_json::{json, Value};
use std::{net::SocketAddr, sync::Arc};
use tower::ServiceExt;

fn setup() -> (tempfile::TempDir, Arc<AppState>) {
    let dir = tempfile::tempdir().unwrap();
    let web = dir.path().join("web");
    std::fs::create_dir_all(web.join("assets/nested")).unwrap();
    std::fs::write(web.join("index.html"), "<html>RustyPrompter</html>").unwrap();
    std::fs::write(web.join("assets/app.wasm"), b"test-wasm").unwrap();
    std::fs::write(web.join("assets/nested/app.js"), b"test-js").unwrap();
    // A private file outside web/assets that no request may reach.
    std::fs::write(dir.path().join("secret.txt"), b"private").unwrap();
    let app = AppState::new(dir.path(), web, 8766).unwrap();
    (dir, app)
}

/// Sends one request and returns its status and body.
async fn send(
    state: Arc<AppState>,
    method: &str,
    path: &str,
    host: Option<&str>,
    peer: &str,
    headers: &[(&str, String)],
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(host) = host {
        builder = builder.header("Host", host);
    }
    for (name, value) in headers {
        builder = builder.header(*name, value);
    }
    let mut req = builder.body(Body::from(body)).unwrap();
    req.extensions_mut().insert(ConnectInfo(peer.parse::<SocketAddr>().unwrap()));
    let response = router(state).oneshot(req).await.unwrap();
    let status = response.status();
    (status, response.into_body().collect().await.unwrap().to_bytes().to_vec())
}
const LOCAL: &str = "127.0.0.1:1234";
const HOST: Option<&str> = Some("127.0.0.1:8766");

#[tokio::test]
async fn assets_are_served_only_from_the_assets_folder() {
    let (dir, s) = setup();
    for path in ["/assets/app.wasm", "/assets/nested/app.js"] {
        assert_eq!(send(s.clone(), "GET", path, HOST, LOCAL, &[], vec![]).await.0, 200, "{path}");
    }
    // The private file's full path, as "C:/..." on Windows or "/..." elsewhere.
    let secret = dir.path().join("secret.txt").to_string_lossy().replace('\\', "/").replace(' ', "%20");
    let rooted = secret.split_once(':').map(|(_, rest)| rest).unwrap_or(&secret);
    let mut paths = vec![
        format!("/assets/{secret}"),
        format!("/assets/{}", secret.replace('/', "%2F")),
        format!("/assets/%2F{}", rooted.trim_start_matches('/')),
        format!("/assets/{rooted}"),
        "/assets/..%2F..%2Fsecret.txt".to_string(),
        "/assets/nested/..%2F..%2F..%2Fsecret.txt".to_string(),
        "/assets/..%5C..%5Csecret.txt".to_string(),
        "/assets/%2F%2Fserver/share/file".to_string(),
        "/assets/app.wasm:stream".to_string(),
        "/assets/C:app.wasm".to_string(),
    ];
    paths.dedup();
    for path in paths {
        let (status, body) = send(s.clone(), "GET", &path, HOST, LOCAL, &[], vec![]).await;
        assert_ne!(status, 200, "{path}");
        assert_ne!(body, b"private", "{path}");
    }
    // The plainly absolute forms are refused outright, not looked up.
    for path in [format!("/assets/{}", secret.replace('/', "%2F")), "/assets/..%2F..%2Fsecret.txt".into()] {
        assert_eq!(send(s.clone(), "GET", &path, HOST, LOCAL, &[], vec![]).await.0, 400, "{path}");
    }
}

#[test]
fn only_addresses_and_local_names_are_accepted_as_host() {
    for host in [
        "127.0.0.1:8766",
        "127.0.0.1",
        "localhost:8766",
        "LOCALHOST",
        "192.168.1.5:8766",
        "10.0.0.7",
        "[::1]:8766",
        "[fe80::1]",
        "MYPC:8766",
        "my-pc.local:8766",
    ] {
        assert!(host_allowed(host), "{host}");
    }
    for host in [
        "",
        "evil.example:8766",
        "evil.example",
        "127.0.0.1.evil.example:8766",
        "localhost.evil.example",
        "evil.example.local.",
        "a.b.local",
        "127.0.0.1:8766@evil.example",
        "evil.example:8766:8766",
        "[::1]evil.example",
        "[evil.example]:8766",
        "127.0.0.1:",
        "127.0.0.1:port",
        ".local",
    ] {
        assert!(!host_allowed(host), "{host}");
    }
}

#[tokio::test]
async fn a_website_name_pointed_at_this_pc_is_refused() {
    let (_d, s) = setup();
    let cookie = [("Cookie", format!("rusty_editor={}", s.editor_key))];
    let code = s.pairing.lock().unwrap().code.clone();
    let pair = json!({"code": code}).to_string().into_bytes();
    let json_type = [("Content-Type", "application/json".to_string())];
    // DNS rebinding: the browser on this PC connects from loopback, but still
    // names the attacker's site in Host (and Origin).
    let evil = Some("evil.example:8766");
    assert_eq!(send(s.clone(), "GET", "/assets/app.wasm", evil, LOCAL, &[], vec![]).await.0, 403);
    assert_eq!(send(s.clone(), "POST", "/api/pair", evil, LOCAL, &json_type, pair.clone()).await.0, 403);
    assert_eq!(send(s.clone(), "GET", "/api/state", evil, LOCAL, &cookie, vec![]).await.0, 403);
    let key = format!("/?key={}", s.editor_key);
    assert_eq!(send(s.clone(), "GET", &key, evil, LOCAL, &[], vec![]).await.0, 403);
    // The refused pairing attempt did not reach the pairing code at all.
    assert_eq!(s.pairing.lock().unwrap().code, code);

    // The editor on this PC and a tablet using the PC's LAN address still work.
    for host in ["127.0.0.1:8766", "localhost:8766"] {
        assert_eq!(send(s.clone(), "GET", "/assets/app.wasm", Some(host), LOCAL, &[], vec![]).await.0, 200, "{host}");
        assert_eq!(send(s.clone(), "GET", "/api/state", Some(host), LOCAL, &cookie, vec![]).await.0, 200, "{host}");
    }
    let tablet = "192.168.1.8:40000";
    let (status, body) = send(s.clone(), "POST", "/api/pair", Some("192.168.1.5:8766"), tablet, &json_type, pair).await;
    assert_eq!(status, 200);
    let token = serde_json::from_slice::<Value>(&body).unwrap()["token"].as_str().unwrap().to_string();
    let bearer = [("Authorization", format!("Bearer {token}"))];
    assert_eq!(send(s.clone(), "GET", "/api/library", Some("192.168.1.5:8766"), tablet, &bearer, vec![]).await.0, 200);
    assert_eq!(send(s.clone(), "GET", "/api/library", Some("MYPC:8766"), tablet, &bearer, vec![]).await.0, 200);
    // A tablet paired by the router's name for this PC keeps working.
    assert_eq!(send(s.clone(), "GET", "/api/library", Some("mypc.lan:8766"), tablet, &bearer, vec![]).await.0, 200);
    // Malformed names are refused from the network too.
    assert_eq!(send(s.clone(), "GET", "/api/library", Some("127.0.0.1:8766@evil.example"), tablet, &bearer, vec![]).await.0, 403);
    // From the network, a website name still gets nothing without a token.
    assert_eq!(send(s, "GET", "/api/library", evil, tablet, &[], vec![]).await.0, 401);
}

#[test]
fn network_peers_may_use_dns_names() {
    for host in ["mypc.lan:8766", "mypc.home.arpa", "MyPC.fritz.box:8766", "192.168.1.5:8766"] {
        assert!(network_host_allowed(host), "{host}");
    }
    for host in ["", "evil..example", "-bad.lan", "127.0.0.1:8766@evil.example", "a.b:port", "a.b:", "[::1]evil"] {
        assert!(!network_host_allowed(host), "{host}");
    }
}

#[tokio::test]
async fn wrong_codes_from_many_devices_replace_the_pairing_code() {
    let (_d, s) = setup();
    let code = s.pairing.lock().unwrap().code.clone();
    let json_type = [("Content-Type", "application/json".to_string())];
    let wrong = json!({"code": "wrong"}).to_string().into_bytes();
    // Each device stays under its own limit of six tries a minute.
    for n in 0..PAIRING_FAILURES_BEFORE_NEW_CODE - 1 {
        let peer = format!("192.168.1.{}:5000", 20 + n);
        assert_eq!(send(s.clone(), "POST", "/api/pair", HOST, &peer, &json_type, wrong.clone()).await.0, 403);
        assert_eq!(s.pairing.lock().unwrap().code, code, "the code changed after only {} wrong tries", n + 1);
    }
    assert_eq!(send(s.clone(), "POST", "/api/pair", HOST, "192.168.1.99:5000", &json_type, wrong).await.0, 403);
    // One-in-a-million: a fresh random code equal to the old one. Guessing
    // must have restarted either way, so the old code is tried only if it differs.
    let replaced = s.pairing.lock().unwrap().code.clone();
    let old = json!({"code": code}).to_string().into_bytes();
    let new = json!({"code": replaced}).to_string().into_bytes();
    // Pairing now pauses for every address, even with the right code, so
    // more addresses do not mean more guesses.
    assert_eq!(send(s.clone(), "POST", "/api/pair", HOST, "192.168.1.100:5000", &json_type, old.clone()).await.0, 429);
    assert_eq!(send(s.clone(), "POST", "/api/pair", HOST, "192.168.1.101:5000", &json_type, new.clone()).await.0, 429);
    assert_eq!(s.pairing.lock().unwrap().code, replaced, "refused tries must not change the code");
    // Once the pause is over the old code is dead and the new one pairs.
    s.pairing.lock().unwrap().locked_until = None;
    if replaced != code {
        assert_eq!(send(s.clone(), "POST", "/api/pair", HOST, "192.168.1.100:5000", &json_type, old).await.0, 403);
    }
    assert_eq!(send(s, "POST", "/api/pair", HOST, "192.168.1.101:5000", &json_type, new).await.0, 200);
}

#[tokio::test]
async fn disconnecting_all_tablets_ends_the_pairing_pause() {
    let (_d, s) = setup();
    let json_type = [("Content-Type", "application/json".to_string())];
    let wrong = json!({"code": "wrong"}).to_string().into_bytes();
    for n in 0..PAIRING_FAILURES_BEFORE_NEW_CODE {
        let peer = format!("192.168.1.{}:5000", 20 + n);
        assert_eq!(send(s.clone(), "POST", "/api/pair", HOST, &peer, &json_type, wrong.clone()).await.0, 403);
    }
    assert!(s.pairing.lock().unwrap().locked_until.is_some());
    let cookie = [("Cookie", format!("rusty_editor={}", s.editor_key))];
    assert_eq!(send(s.clone(), "POST", "/api/unpair", HOST, LOCAL, &cookie, vec![]).await.0, 200);
    let new = json!({"code": s.pairing.lock().unwrap().code.clone()}).to_string().into_bytes();
    assert_eq!(send(s, "POST", "/api/pair", HOST, "192.168.1.101:5000", &json_type, new).await.0, 200);
}

#[tokio::test]
async fn one_device_is_still_limited_before_the_code_changes() {
    let (_d, s) = setup();
    let code = s.pairing.lock().unwrap().code.clone();
    let json_type = [("Content-Type", "application/json".to_string())];
    let wrong = json!({"code": "wrong"}).to_string().into_bytes();
    for _ in 0..6 {
        assert_eq!(send(s.clone(), "POST", "/api/pair", HOST, "192.168.1.8:5000", &json_type, wrong.clone()).await.0, 403);
    }
    // Refused tries are not counted as wrong codes: one device alone cannot
    // keep changing the code faster than its own limit allows.
    for _ in 0..10 {
        assert_eq!(send(s.clone(), "POST", "/api/pair", HOST, "192.168.1.8:5000", &json_type, wrong.clone()).await.0, 429);
    }
    assert_eq!(s.pairing.lock().unwrap().code, code);
}

#[tokio::test]
async fn strangers_are_refused_before_their_upload_is_read() {
    let (_d, s) = setup();
    let json_type = [("Content-Type", "application/json".to_string())];
    // Bigger than each route accepts: reading it first would answer 413.
    let script = vec![b' '; 3_000_000];
    let (status, _) = send(s.clone(), "PUT", "/api/scripts/x", HOST, LOCAL, &json_type, script.clone()).await;
    assert_eq!(status, 403);
    let (status, _) = send(s.clone(), "PUT", "/api/device/scripts/x", HOST, "192.168.1.8:5000", &json_type, script.clone()).await;
    assert_eq!(status, 401);
    let video = vec![7u8; RECORDING_CHUNK_LIMIT + 1];
    let path = "/api/recordings/Take?ext=mp4&part=0";
    assert_eq!(send(s.clone(), "POST", path, HOST, "192.168.1.8:5000", &[], video.clone()).await.0, 403);
    assert_eq!(send(s.clone(), "POST", path, HOST, LOCAL, &[], video.clone()).await.0, 403);
    // The signed-in editor still gets the size answer.
    let cookie = [("Cookie", format!("rusty_editor={}", s.editor_key))];
    assert_eq!(send(s.clone(), "POST", path, HOST, LOCAL, &cookie, video).await.0, 413);
    let both = [cookie[0].clone(), json_type[0].clone()];
    assert_eq!(send(s, "PUT", "/api/scripts/x", HOST, LOCAL, &both, script).await.0, 413);
}

#[tokio::test]
async fn state_skips_the_scripts_an_editor_already_has() {
    let (_d, s) = setup();
    let cookie = [("Cookie", format!("rusty_editor={}", s.editor_key))];
    let mut script = rusty_core::demo();
    script.revision = 0;
    s.store.save(script).unwrap();
    let state = |query: String| {
        let (s, cookie) = (s.clone(), cookie.clone());
        async move {
            let (status, body) = send(s, "GET", &format!("/api/state{query}"), HOST, LOCAL, &cookie, vec![]).await;
            assert_eq!(status, 200);
            serde_json::from_slice::<Value>(&body).unwrap()
        }
    };
    let full = state(String::new()).await;
    assert_eq!(full["scripts"].as_array().unwrap().len(), 1);
    let generation = full["generation"].as_u64().unwrap();
    let same = state(format!("?generation={generation}")).await;
    assert!(same.get("scripts").is_none());
    assert_eq!(same["generation"], generation);
    assert!(same["pairingCode"].is_string() && same["addresses"].is_array() && same["tablets"].is_array());
    let stale = state(format!("?generation={}", generation + 7)).await;
    assert_eq!(stale["scripts"].as_array().unwrap().len(), 1);
}

#[test]
fn deleting_a_missing_script_changes_nothing() {
    let (_d, s) = setup();
    let before = s.store.generation();
    s.store.delete("never-saved", 0).unwrap();
    assert_eq!(s.store.generation(), before);
    assert_eq!(s.store.library().unwrap().generation, before);
}
