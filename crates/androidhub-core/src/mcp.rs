use serde_json::{json, Value};

pub fn build_mcp_config(port: u16, token: &str) -> Value {
    json!({
        "mcpServers": {
            "androidhub": {
                "url": format!("http://127.0.0.1:{port}/mcp"),
                "headers": {
                    "Authorization": format!("Bearer {token}")
                }
            }
        }
    })
}
