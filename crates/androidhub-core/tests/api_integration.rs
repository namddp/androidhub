use androidhub_core::{api, db, AppState};
use serde_json::{json, Value};

async fn spawn_test_server() -> (String, String, std::path::PathBuf) {
    let tmp = std::env::temp_dir().join(format!("ah_http_it_{}", uuid::Uuid::new_v4().simple()));
    let state = AppState::init(Some(tmp.clone())).expect("init test state");
    let token = {
        let conn = state.db.lock().unwrap();
        db::get_api_token(&conn).expect("get token")
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind ephemeral port");
    let port = listener.local_addr().unwrap().port();
    *state.api_port.lock().unwrap() = port;

    let app = api::build_router(state);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    (format!("http://127.0.0.1:{port}"), token, tmp)
}

#[tokio::test]
async fn http_security_guards_reject_unauth_bad_host_and_bad_origin() {
    let (base, token, tmp) = spawn_test_server().await;
    let client = reqwest::Client::new();

    // 1. Missing Bearer token -> 401
    let r_unauth = client.get(format!("{base}/v1/status")).send().await.unwrap();
    assert_eq!(r_unauth.status().as_u16(), 401);

    // 2. External Origin -> 403 forbidden_origin
    let r_origin = client
        .get(format!("{base}/v1/status"))
        .header("Authorization", format!("Bearer {token}"))
        .header("Origin", "https://evil.example.com")
        .send()
        .await
        .unwrap();
    assert_eq!(r_origin.status().as_u16(), 403);

    // 3. External Host -> 403 forbidden_host (raw TCP request so Host header isn't overwritten)
    let addr = base.trim_start_matches("http://");
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    stream
        .write_all(
            format!("GET /v1/status HTTP/1.1\r\nHost: evil.com\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await
        .unwrap();
    let mut resp_buf = String::new();
    stream.read_to_string(&mut resp_buf).await.unwrap();
    assert!(resp_buf.starts_with("HTTP/1.1 403"));
    assert!(resp_buf.contains("forbidden_host"));

    let _ = std::fs::remove_dir_all(&tmp);
}

#[tokio::test]
async fn http_v1_crud_and_mcp_streamable_e2e() {
    let (base, token, tmp) = spawn_test_server().await;
    let client = reqwest::Client::new();
    let auth = format!("Bearer {token}");

    // 1. /v1/status & /v1/sim-carriers & /v1/ai/config
    let st: Value = client
        .get(format!("{base}/v1/status"))
        .header("Authorization", &auth)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(st["app"], "Android Hub");
    assert_eq!(st["mcp_ready"], true);

    let carriers: Value = client
        .get(format!("{base}/v1/sim-carriers"))
        .header("Authorization", &auth)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(carriers["carriers"].as_array().unwrap().len(), 12);

    // 2. Full Phone HTTP CRUD + Identity regeneration
    let created_phone: Value = client
        .post(format!("{base}/v1/phones"))
        .header("Authorization", &auth)
        .json(&json!({ "name": "IT-POCO", "preset": "poco-f6", "runtime": "qemu-redroid", "country": "VN" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let phone_id = created_phone["id"].as_str().expect("phone id").to_string();
    assert_eq!(created_phone["carrier"], "Viettel");

    let ident: Value = client
        .post(format!("{base}/v1/phones/{phone_id}/new-identity"))
        .header("Authorization", &auth)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ident["mcc"], "452");
    assert_eq!(ident["imsi"].as_str().unwrap().len(), 15);

    // 3. Full Browser Profile HTTP CRUD
    let created_prof: Value = client
        .post(format!("{base}/v1/profiles"))
        .header("Authorization", &auth)
        .json(&json!({ "name": "IT-Browser", "folder": "it" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let prof_id = created_prof["id"].as_str().expect("profile id").to_string();

    let profs: Value = client
        .get(format!("{base}/v1/profiles"))
        .header("Authorization", &auth)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(profs["profiles"].as_array().unwrap().len(), 1);

    // 4. Real HTTP MCP initialize -> tools/list -> tools/call
    let mcp_init = client
        .post(format!("{base}/mcp"))
        .header("Authorization", &auth)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-06-18" }
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(mcp_init.status().as_u16(), 200);
    let sess_id = mcp_init
        .headers()
        .get("mcp-session-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    assert!(!sess_id.is_empty());

    let tools_resp: Value = client
        .post(format!("{base}/mcp"))
        .header("Authorization", &auth)
        .header("mcp-session-id", &sess_id)
        .json(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(tools_resp["result"]["tools"].as_array().unwrap().len() >= 34);

    let call_resp: Value = client
        .post(format!("{base}/mcp"))
        .header("Authorization", &auth)
        .header("mcp-session-id", &sess_id)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "list_phones", "arguments": {} }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(call_resp["result"]["isError"], false);

    // 5. Delete phone & profile cleanly
    let del_p = client
        .delete(format!("{base}/v1/phones/{phone_id}"))
        .header("Authorization", &auth)
        .send()
        .await
        .unwrap();
    assert_eq!(del_p.status().as_u16(), 200);

    let del_prof = client
        .delete(format!("{base}/v1/profiles/{prof_id}"))
        .header("Authorization", &auth)
        .send()
        .await
        .unwrap();
    assert_eq!(del_prof.status().as_u16(), 200);

    let _ = std::fs::remove_dir_all(&tmp);
}
