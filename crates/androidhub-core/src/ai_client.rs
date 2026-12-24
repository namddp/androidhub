use crate::mcp;
use axum::{
    body::Body,
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures_util::TryStreamExt;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProvider {
    OpenAi,
    Anthropic,
    Gemini,
}

pub fn detect_provider(explicit: &str, base_url: &str) -> AiProvider {
    match explicit.trim().to_ascii_lowercase().as_str() {
        "anthropic" | "claude" => return AiProvider::Anthropic,
        "gemini" | "google" => return AiProvider::Gemini,
        "openai" | "ollama" | "lmstudio" | "openrouter" => return AiProvider::OpenAi,
        _ => {}
    }
    let u = base_url.to_ascii_lowercase();
    if u.contains("anthropic.com") {
        AiProvider::Anthropic
    } else if u.contains("generativelanguage.googleapis.com") || u.contains("aiplatform.googleapis.com") {
        AiProvider::Gemini
    } else {
        AiProvider::OpenAi
    }
}

pub fn provider_name(p: AiProvider) -> &'static str {
    match p {
        AiProvider::OpenAi => "openai",
        AiProvider::Anthropic => "anthropic",
        AiProvider::Gemini => "gemini",
    }
}

fn mcp_tools_for_provider(provider: AiProvider) -> Value {
    let defs = mcp::mcp_tool_definitions();
    let arr = defs.as_array().cloned().unwrap_or_default();
    match provider {
        AiProvider::OpenAi => Value::Array(
            arr.into_iter()
                .map(|t| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": t["name"],
                            "description": t["description"],
                            "parameters": t["inputSchema"]
                        }
                    })
                })
                .collect(),
        ),
        AiProvider::Anthropic => Value::Array(
            arr.into_iter()
                .map(|t| {
                    json!({
                        "name": t["name"],
                        "description": t["description"],
                        "input_schema": t["inputSchema"]
                    })
                })
                .collect(),
        ),
        AiProvider::Gemini => json!([{
            "functionDeclarations": arr.into_iter().map(|t| {
                json!({
                    "name": t["name"],
                    "description": t["description"],
                    "parameters": t["inputSchema"]
                })
            }).collect::<Vec<_>>()
        }]),
    }
}

/// Translates an OpenAI/Anthropic-style request body into Google Gemini `generateContent` JSON.
pub fn build_gemini_payload(body: &Value, inject_mcp_tools: bool) -> Value {
    if body.get("contents").is_some() {
        let mut out = body.clone();
        if inject_mcp_tools && out.get("tools").is_none() {
            out["tools"] = mcp_tools_for_provider(AiProvider::Gemini);
        }
        return out;
    }
    let mut contents = Vec::new();
    let mut system_parts = Vec::new();
    if let Some(sys) = body.get("system").and_then(|v| v.as_str()) {
        system_parts.push(json!({ "text": sys }));
    }
    if let Some(msgs) = body.get("messages").and_then(|v| v.as_array()) {
        for m in msgs {
            let role = m.get("role").and_then(|v| v.as_str()).unwrap_or("user");
            let text = m
                .get("content")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| m.get("content").map(|v| v.to_string()).unwrap_or_default());
            if role == "system" {
                system_parts.push(json!({ "text": text }));
            } else {
                let g_role = if role == "assistant" || role == "model" {
                    "model"
                } else {
                    "user"
                };
                contents.push(json!({ "role": g_role, "parts": [{ "text": text }] }));
            }
        }
    }
    let mut out = json!({ "contents": contents });
    if !system_parts.is_empty() {
        out["systemInstruction"] = json!({ "parts": system_parts });
    }
    if let Some(tools) = body.get("tools") {
        out["tools"] = tools.clone();
    } else if inject_mcp_tools {
        out["tools"] = mcp_tools_for_provider(AiProvider::Gemini);
    }
    out
}

pub fn build_upstream_endpoint(
    provider: AiProvider,
    base_url: &str,
    model: &str,
    stream: bool,
) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    match provider {
        AiProvider::OpenAi => {
            if trimmed.ends_with("/chat/completions") || trimmed.ends_with("/responses") {
                trimmed.to_string()
            } else if trimmed.ends_with("/v1") {
                format!("{trimmed}/chat/completions")
            } else {
                trimmed.to_string()
            }
        }
        AiProvider::Anthropic => {
            if trimmed.ends_with("/messages") {
                trimmed.to_string()
            } else if trimmed.ends_with("/v1") {
                format!("{trimmed}/messages")
            } else {
                format!("{trimmed}/v1/messages")
            }
        }
        AiProvider::Gemini => {
            if trimmed.contains(":generateContent") || trimmed.contains(":streamGenerateContent") {
                trimmed.to_string()
            } else if stream {
                format!("{trimmed}/models/{model}:streamGenerateContent?alt=sse")
            } else {
                format!("{trimmed}/models/{model}:generateContent")
            }
        }
    }
}

/// Forwards `/v1/messages` over real HTTP/HTTPS to OpenAI-compatible, Anthropic, or Gemini providers
/// with full SSE streaming and tool-calling support.
pub async fn forward_ai_message(
    provider_hint: &str,
    base_url: &str,
    default_model: &str,
    api_key: &str,
    mut body: Value,
) -> Response {
    let provider = detect_provider(provider_hint, base_url);
    let stream = body.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
    let inject_mcp = body
        .get("use_mcp_tools")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if let Some(obj) = body.as_object_mut() {
        obj.remove("use_mcp_tools");
    }

    let model = body
        .get("model")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(default_model)
        .to_string();

    let payload = match provider {
        AiProvider::Gemini => build_gemini_payload(&body, inject_mcp),
        AiProvider::Anthropic => {
            if body.get("model").is_none() {
                body["model"] = json!(model);
            }
            if body.get("max_tokens").is_none() {
                body["max_tokens"] = json!(2048);
            }
            if inject_mcp && body.get("tools").is_none() {
                body["tools"] = mcp_tools_for_provider(AiProvider::Anthropic);
            }
            body
        }
        AiProvider::OpenAi => {
            if body.get("model").is_none() {
                body["model"] = json!(model);
            }
            if inject_mcp && body.get("tools").is_none() {
                body["tools"] = mcp_tools_for_provider(AiProvider::OpenAi);
            }
            body
        }
    };

    let endpoint = build_upstream_endpoint(provider, base_url, &model, stream);
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(if stream { 180 } else { 60 }))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "ai_client_init_error", "detail": e.to_string() })),
            )
                .into_response();
        }
    };

    let mut req = client.post(&endpoint).json(&payload);
    match provider {
        AiProvider::OpenAi => {
            if !api_key.is_empty() {
                req = req.bearer_auth(api_key);
            }
        }
        AiProvider::Anthropic => {
            if !api_key.is_empty() {
                req = req.header("x-api-key", api_key);
            }
            req = req.header("anthropic-version", "2023-06-01");
        }
        AiProvider::Gemini => {
            if !api_key.is_empty() {
                req = req.header("x-goog-api-key", api_key);
            }
        }
    }

    let upstream = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(json!({
                    "error": "ai_upstream_error",
                    "provider": provider_name(provider),
                    "endpoint": endpoint,
                    "detail": e.to_string()
                })),
            )
                .into_response();
        }
    };

    let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
    let is_sse = stream
        || upstream
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|ct| ct.contains("text/event-stream"))
            .unwrap_or(false);

    if is_sse && status.is_success() {
        let byte_stream = upstream
            .bytes_stream()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e));
        let mut resp = Response::new(Body::from_stream(byte_stream));
        *resp.status_mut() = status;
        resp.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream; charset=utf-8"),
        );
        resp.headers_mut().insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-cache"),
        );
        return resp;
    }

    let raw_text = upstream.text().await.unwrap_or_default();
    match serde_json::from_str::<Value>(&raw_text) {
        Ok(v) => (status, Json(v)).into_response(),
        Err(_) => (
            status,
            Json(json!({
                "provider": provider_name(provider),
                "raw": raw_text
            })),
        )
            .into_response(),
    }
}
