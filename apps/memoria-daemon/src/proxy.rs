//! 透明 LLM Proxy 适配器（设计文档 5.1）：
//!
//! 任意支持自定义 `OPENAI_BASE_URL` / `ANTHROPIC_BASE_URL` 的 Coding Agent（Cursor / OpenCode / Aider / 自研 Agent）
//! 只需将 Base URL 指向 `http://127.0.0.1:3721/proxy/v1`，即可实现：
//! 1. 自动提取最新用户意图并执行 L1 + 远程 L2/L3 联合检索；
//! 2. 将 `<memoria-context>` 作为参考上下文注入请求；
//! 3. 转发至上游真实 LLM 服务并记录 L0 工程事件；
//! 4. 检索或记录异常时自动降级直通，不阻塞主研发链路。

use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::Utc;
use memoria_core::util::new_id;
use memoria_core::{AgentEvent, EventType};
use memoria_retrieval::{RetrievalContext, RetrievalEngine};
use serde_json::{json, Value};

use crate::{enrich_context, AppState};

/// OpenAI 兼容透明代理：`POST /proxy/v1/chat/completions`
pub async fn proxy_chat_completions(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(mut payload): Json<Value>,
) -> Response {
    let Some(upstream) = st.upstream_llm_url.clone() else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": "MEMORIA_UPSTREAM_LLM_URL is not configured" })),
        )
            .into_response();
    };

    // 1. 提取最新 user message 并执行检索注入（失败自动静默直通）
    let user_prompt = extract_last_openai_user_prompt(&payload).unwrap_or_default();
    if !user_prompt.trim().is_empty() {
        let st2 = st.clone();
        let prompt_clone = user_prompt.clone();
        let injected = tokio::task::spawn_blocking(move || -> Option<(String, Vec<String>)> {
            let mut ctx = RetrievalContext {
                query: prompt_clone,
                top_k: Some(5),
                ..Default::default()
            };
            enrich_context(&mut ctx);
            let engine = RetrievalEngine::new(&st2.store, Some(st2.embedder.as_ref()));
            let res = engine.retrieve(&st2.user_id, &ctx).ok()?;
            if res.injection.is_empty() {
                return None;
            }
            let ids: Vec<String> = res.items.iter().map(|i| i.memory.id.clone()).collect();
            let _ = st2.store.record_hits(&st2.user_id, &ids);
            Some((res.injection, ids))
        })
        .await
        .ok()
        .flatten();

        if let Some((injection, hit_ids)) = injected {
            inject_openai_context(&mut payload, &injection);
            let st3 = st.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = st3.store.insert_event(&AgentEvent {
                    event_id: new_id(),
                    user_id: st3.user_id.clone(),
                    team_id: st3.team_id.clone(),
                    repo_id: None,
                    session_id: "llm-proxy".into(),
                    task_id: None,
                    agent_type: "llm-proxy-openai".into(),
                    event_type: EventType::MemoryInjected,
                    timestamp: Utc::now(),
                    payload: json!({ "memoryIds": hit_ids }),
                });
            })
            .await;
        }
    }

    // 2. 透传请求至上游 LLM
    let target_url = format!("{}/chat/completions", upstream.trim_end_matches('/'));
    let auth_header = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .or_else(|| {
            st.upstream_llm_key
                .as_deref()
                .map(|k| format!("Bearer {k}"))
        });

    forward_json(&target_url, auth_header.as_deref(), None, payload).await
}

/// Anthropic 兼容透明代理：`POST /proxy/v1/messages`
pub async fn proxy_anthropic_messages(
    State(st): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(mut payload): Json<Value>,
) -> Response {
    let Some(upstream) = st.upstream_llm_url.clone() else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "error": "MEMORIA_UPSTREAM_LLM_URL is not configured" })),
        )
            .into_response();
    };

    let user_prompt = extract_last_openai_user_prompt(&payload).unwrap_or_default();
    if !user_prompt.trim().is_empty() {
        let st2 = st.clone();
        let prompt_clone = user_prompt.clone();
        if let Ok(Some(injection)) = tokio::task::spawn_blocking(move || -> Option<String> {
            let mut ctx = RetrievalContext {
                query: prompt_clone,
                top_k: Some(5),
                ..Default::default()
            };
            enrich_context(&mut ctx);
            let engine = RetrievalEngine::new(&st2.store, Some(st2.embedder.as_ref()));
            let res = engine.retrieve(&st2.user_id, &ctx).ok()?;
            (!res.injection.is_empty()).then_some(res.injection)
        })
        .await
        {
            inject_anthropic_context(&mut payload, &injection);
        }
    }

    let target_url = format!("{}/messages", upstream.trim_end_matches('/'));
    let api_key = headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
        .or_else(|| st.upstream_llm_key.clone());

    forward_json(&target_url, None, api_key.as_deref(), payload).await
}

async fn forward_json(
    url: &str,
    auth: Option<&str>,
    x_api_key: Option<&str>,
    payload: Value,
) -> Response {
    let url = url.to_string();
    let auth = auth.map(|s| s.to_string());
    let x_api_key = x_api_key.map(|s| s.to_string());
    let res = tokio::task::spawn_blocking(move || {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(5))
            .timeout(Duration::from_secs(120))
            .build();
        let mut req = agent.post(&url).set("Content-Type", "application/json");
        if let Some(a) = auth {
            req = req.set("Authorization", &a);
        }
        if let Some(k) = x_api_key {
            req = req.set("x-api-key", &k);
        }
        match req.send_json(payload) {
            Ok(resp) => {
                let code = resp.status();
                let val: Value = resp.into_json().unwrap_or_else(|_| json!({}));
                (code, val)
            }
            Err(ureq::Error::Status(code, resp)) => {
                let val: Value = resp.into_json().unwrap_or_else(|_| json!({ "error": "upstream error" }));
                (code, val)
            }
            Err(e) => (502, json!({ "error": format!("upstream proxy failed: {e}") })),
        }
    })
    .await;

    match res {
        Ok((code, val)) => (
            StatusCode::from_u16(code).unwrap_or(StatusCode::BAD_GATEWAY),
            Json(val),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

fn extract_last_openai_user_prompt(payload: &Value) -> Option<String> {
    let msgs = payload.get("messages")?.as_array()?;
    for msg in msgs.iter().rev() {
        if msg.get("role").and_then(|r| r.as_str()) == Some("user") {
            if let Some(s) = msg.get("content").and_then(|c| c.as_str()) {
                return Some(s.to_string());
            }
            if let Some(arr) = msg.get("content").and_then(|c| c.as_array()) {
                let joined = arr
                    .iter()
                    .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                    .collect::<Vec<_>>()
                    .join("\n");
                if !joined.is_empty() {
                    return Some(joined);
                }
            }
        }
    }
    None
}

/// 将 `<memoria-context>` 作为参考消息插入消息列表（不覆盖原 system 指令）。
pub fn inject_openai_context(payload: &mut Value, injection: &str) {
    if let Some(msgs) = payload.get_mut("messages").and_then(|m| m.as_array_mut()) {
        let insert_idx = msgs
            .iter()
            .position(|m| m.get("role").and_then(|r| r.as_str()) != Some("system"))
            .unwrap_or(msgs.len());
        msgs.insert(
            insert_idx,
            json!({
                "role": "user",
                "content": injection
            }),
        );
    }
}

pub fn inject_anthropic_context(payload: &mut Value, injection: &str) {
    let cur = payload
        .get("system")
        .and_then(|s| s.as_str())
        .unwrap_or("")
        .to_string();
    let merged = if cur.is_empty() {
        injection.to_string()
    } else {
        format!("{cur}\n\n{injection}")
    };
    if let Some(obj) = payload.as_object_mut() {
        obj.insert("system".into(), Value::String(merged));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn injects_after_system_message() {
        let mut body = json!({
            "model": "gpt-4o",
            "messages": [
                { "role": "system", "content": "You are a coding assistant." },
                { "role": "user", "content": "Fix HikariPool timeout" }
            ]
        });
        assert_eq!(
            extract_last_openai_user_prompt(&body).as_deref(),
            Some("Fix HikariPool timeout")
        );
        inject_openai_context(&mut body, "<memoria-context>tip</memoria-context>");
        let msgs = body["messages"].as_array().unwrap();
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0]["role"], "system");
        assert_eq!(msgs[1]["content"], "<memoria-context>tip</memoria-context>");
    }
}
