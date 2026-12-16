//! 知微 Memoria Local Memory Daemon
//!
//! - 仅监听 127.0.0.1
//! - 随机访问令牌 + Host/Origin 校验 + CSP
//! - 本地 SQLite + FTS5 + Embedding Worker + Outbox 后台指数退避重试
//! - 透明 LLM Proxy (/proxy/v1/chat/completions, /proxy/v1/messages) + Prometheus /metrics

mod proxy;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use chrono::Utc;
use clap::Parser;
use memoria_context::{extract_error_codes, parse_file_ast};
use memoria_core::brand;
use memoria_core::evidence::{contributor_hash, independence_key};
use memoria_core::util::{content_hash, new_id};
use memoria_core::{
    AgentEvent, EventType, EvidenceRecord, EvidenceSource, MemoryDraft, MemoryPatch, MemoryType,
    MemoryUnit, Pool, VerificationStatus,
};
use memoria_distill::conflict::detect_near_conflicts;
use memoria_distill::llm::{
    refine_memory_with_llm, test_llm_connection, ActiveExtractor, LlmExtractor, LlmExtractorConfig,
};
use memoria_distill::skill::synthesize_skill;
use memoria_distill::transcript::{
    distill_transcript_deep, distill_transcript_with_optional_llm,
};
use memoria_distill::{DistillOp, MemoryExtractor, RuleExtractor};
use memoria_embedding::{EmbeddingConfig, EmbeddingWorker, HttpReranker, Reranker};
use memoria_governance::{evaluate_promotion, PromotionPolicy, PromotionStage};
use memoria_retrieval::{RetrievalContext, RetrievalEngine};
use memoria_security::sanitize;
use memoria_storage::{
    LocalStore, MemoryFilter, PromotionRecord, ScanCheckpoint, ScanCheckpointStats,
};
use memoria_sync::{
    cluster_fingerprint, PromotionPackage, RemoteClient, RemoteRetrieveRequest, SanitizedEvidence,
};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tower_http::services::ServeDir;
use tower_http::set_header::SetResponseHeaderLayer;

const FALLBACK_CONSOLE_HTML: &str = include_str!("console_fallback.html");

#[derive(Parser, Debug)]
#[command(name = "memoria-daemon", about = "知微 Memoria Local Memory Daemon")]
struct Args {
    /// Loopback 端口（默认 3721）
    #[arg(long, env = "MEMORIA_PORT", default_value_t = 3721)]
    port: u16,
    /// 数据目录（默认 %LOCALAPPDATA%/Memoria）
    #[arg(long, env = "MEMORIA_DATA_DIR")]
    data_dir: Option<PathBuf>,
    /// 当前本地用户标识
    #[arg(long, env = "MEMORIA_USER_ID")]
    user_id: Option<String>,
    /// 固定访问令牌（不指定时自动生成随机令牌）
    #[arg(long, env = "MEMORIA_TOKEN")]
    token: Option<String>,
    /// 禁用 Embedding（轻量模式）
    #[arg(long, env = "MEMORIA_LITE", default_value_t = false)]
    lite: bool,
    /// React 构建产物目录（frontend/apps/local-console/dist）
    #[arg(long, env = "MEMORIA_CONSOLE_DIR")]
    console_dir: Option<PathBuf>,
    /// 企业服务端地址（可选，配置后启用 L2/L3 联合检索与晋升同步）
    #[arg(long, env = "MEMORIA_SERVER_URL")]
    server_url: Option<String>,
    /// 企业服务端 JWT
    #[arg(long, env = "MEMORIA_SERVER_TOKEN")]
    server_token: Option<String>,
    /// 默认所属组织 ID
    #[arg(long, env = "MEMORIA_ORG_ID")]
    org_id: Option<String>,
    /// 默认所属团队 ID
    #[arg(long, env = "MEMORIA_TEAM_ID")]
    team_id: Option<String>,
    /// Embedding Provider：builtin（内置哈希）/ local-http（本机 Ollama/llama.cpp）/ onnx（预装离线小模型）
    #[arg(long, env = "MEMORIA_EMBEDDING_PROVIDER")]
    embedding_provider: Option<String>,
    /// 可选：OpenAI 兼容 Embedding 服务地址（如 Ollama http://127.0.0.1:11434/v1）
    #[arg(long, env = "MEMORIA_EMBEDDING_URL")]
    embedding_url: Option<String>,
    #[arg(long, env = "MEMORIA_EMBEDDING_MODEL")]
    embedding_model: Option<String>,
    /// 离线 ONNX 预装模型目录（默认 ./models/bge-small-zh-v1.5）
    #[arg(long, env = "MEMORIA_EMBEDDING_MODEL_DIR")]
    embedding_model_dir: Option<String>,
    #[arg(long, env = "MEMORIA_EMBEDDING_API_KEY")]
    embedding_api_key: Option<String>,
    #[arg(long, env = "MEMORIA_EMBEDDING_DIM")]
    embedding_dim: Option<usize>,
    /// 可选：语义精排服务地址（BGE-Reranker / vLLM / Cohere 兼容 /rerank，启用 Enhanced 模式）
    #[arg(long, env = "MEMORIA_RERANKER_URL")]
    reranker_url: Option<String>,
    #[arg(long, env = "MEMORIA_RERANKER_MODEL", default_value = "bge-reranker-v2-m3")]
    reranker_model: String,
    #[arg(long, env = "MEMORIA_RERANKER_API_KEY")]
    reranker_api_key: Option<String>,
    /// 可选：LLM 记忆提取器地址（OpenAI 兼容 /v1）
    #[arg(long, env = "MEMORIA_LLM_URL")]
    llm_url: Option<String>,
    #[arg(long, env = "MEMORIA_LLM_MODEL", default_value = "gpt-4o-mini")]
    llm_model: String,
    #[arg(long, env = "MEMORIA_LLM_API_KEY")]
    llm_api_key: Option<String>,
    /// 可选：透明 LLM Proxy 上游地址（Cursor / OpenCode / Aider 无感接入）
    #[arg(long, env = "MEMORIA_UPSTREAM_LLM_URL")]
    upstream_llm_url: Option<String>,
    #[arg(long, env = "MEMORIA_UPSTREAM_LLM_KEY")]
    upstream_llm_key: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScanLogEntry {
    pub ts: String,
    /// `"info" | "hit" | "skip" | "warn"`
    pub level: String,
    pub session: String,
    pub detail: String,
}

#[derive(Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScanJobState {
    pub running: bool,
    pub cancelled: bool,
    pub engine: String,
    pub total: usize,
    pub processed: usize,
    pub skipped_cached: usize,
    pub chunk_current: usize,
    pub chunk_total: usize,
    pub current_label: String,
    pub llm_hits: usize,
    pub rule_hits: usize,
    pub llm_errors: usize,
    pub last_llm_error: Option<String>,
    pub logs: Vec<ScanLogEntry>,
    pub checkpoint_stats: ScanCheckpointStats,
    pub proposals: Vec<serde_json::Value>,
}

fn push_scan_log(g: &mut ScanJobState, level: &str, session: &str, detail: impl Into<String>) {
    let ts = chrono::Local::now().format("%H:%M:%S").to_string();
    g.logs.push(ScanLogEntry {
        ts,
        level: level.to_string(),
        session: session.to_string(),
        detail: detail.into(),
    });
    if g.logs.len() > 150 {
        let excess = g.logs.len() - 150;
        g.logs.drain(0..excess);
    }
}

pub(crate) struct AppState {
    pub(crate) store: LocalStore,
    pub(crate) embedder: Arc<EmbeddingWorker>,
    pub(crate) reranker: Option<Arc<dyn Reranker>>,
    pub(crate) extractor: ActiveExtractor,
    pub(crate) remote: Option<RemoteClient>,
    pub(crate) org_id: Option<String>,
    pub(crate) team_id: Option<String>,
    pub(crate) upstream_llm_url: Option<String>,
    pub(crate) upstream_llm_key: Option<String>,
    pub(crate) user_id: String,
    pub(crate) token: String,
    pub(crate) port: u16,
    pub(crate) started_at: chrono::DateTime<Utc>,
    pub(crate) scan_job: Arc<std::sync::Mutex<ScanJobState>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DaemonInfoFile {
    pid: u32,
    port: u16,
    url: String,
    console_url: String,
    token: String,
    user_id: String,
    started_at: chrono::DateTime<Utc>,
}

struct ApiError(StatusCode, String);

impl ApiError {
    fn bad(msg: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, msg.into())
    }
    fn not_found(msg: impl Into<String>) -> Self {
        Self(StatusCode::NOT_FOUND, msg.into())
    }
    fn internal(e: impl std::fmt::Display) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

fn default_data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Memoria")
}

fn default_user_id() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "local-dev".into())
}

fn random_token() -> String {
    let mut bytes = [0u8; 24];
    rand::thread_rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "memoria_daemon=info".into()),
        )
        .init();

    let args = Args::parse();
    let data_dir = args.data_dir.unwrap_or_else(default_data_dir);
    std::fs::create_dir_all(&data_dir)?;
    let db_path = data_dir.join("local-memory.db");
    let store = LocalStore::open(&db_path)?;
    // 优先读取本地页面保存的持久化配置，再应用命令行覆盖
    let mut emb_cfg: EmbeddingConfig = store
        .get_meta("embedding_config")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if args.lite {
        emb_cfg.enabled = false;
    }
    if let Some(p) = args.embedding_provider {
        emb_cfg.provider = p;
    } else if args.embedding_url.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false) {
        emb_cfg.provider = "local-http".into();
    } else if args.embedding_model_dir.is_some() {
        emb_cfg.provider = "onnx".into();
    }
    if let Some(u) = args.embedding_url {
        emb_cfg.base_url = Some(u);
    }
    if let Some(m) = args.embedding_model {
        emb_cfg.model = Some(m);
    }
    if let Some(d) = args.embedding_model_dir {
        emb_cfg.model_dir = Some(d);
    }
    if let Some(k) = args.embedding_api_key {
        emb_cfg.api_key = Some(k);
    }
    if let Some(dim) = args.embedding_dim {
        emb_cfg.dimension = dim;
    }
    let embedder = Arc::new(EmbeddingWorker::from_config(emb_cfg));
    let extractor = if let Some(url) = args.llm_url.filter(|s| !s.trim().is_empty()) {
        tracing::info!(url = %url, model = %args.llm_model, "using LLM memory extractor (with RuleExtractor fallback)");
        ActiveExtractor::Llm(LlmExtractor::new(LlmExtractorConfig {
            base_url: url,
            model: args.llm_model,
            api_key: args.llm_api_key,
            timeout_secs: 20,
        }))
    } else {
        ActiveExtractor::Rule(RuleExtractor::new())
    };
    let user_id = args.user_id.unwrap_or_else(default_user_id);
    let token = args.token.unwrap_or_else(random_token);

    let remote = match (args.server_url, args.server_token) {
        (Some(url), Some(tok)) if !url.trim().is_empty() && !tok.trim().is_empty() => {
            Some(RemoteClient::new(url, tok))
        }
        _ => None,
    };

    let reranker: Option<Arc<dyn Reranker>> = args
        .reranker_url
        .filter(|s| !s.trim().is_empty())
        .map(|url| {
            tracing::info!(url = %url, model = %args.reranker_model, "Enhanced mode: HTTP Reranker enabled");
            Arc::new(HttpReranker {
                url,
                model: args.reranker_model,
                api_key: args.reranker_api_key,
            }) as Arc<dyn Reranker>
        });

    let state = Arc::new(AppState {
        store,
        embedder: embedder.clone(),
        reranker,
        extractor,
        remote,
        org_id: args.org_id,
        team_id: args.team_id,
        upstream_llm_url: args.upstream_llm_url,
        upstream_llm_key: args.upstream_llm_key,
        user_id: user_id.clone(),
        token: token.clone(),
        port: args.port,
        started_at: Utc::now(),
        scan_job: Arc::new(std::sync::Mutex::new(ScanJobState::default())),
    });

    // 后台任务 1：定时空闲卸载 Embedding 模型（资源控制）
    let emb_bg = embedder.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            if emb_bg.maybe_unload() {
                tracing::info!("embedding model unloaded after idle timeout");
            }
        }
    });

    // 后台任务 2：Outbox 指数退避重试 Worker（设计文档 12.5）
    let outbox_state = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(15));
        loop {
            tick.tick().await;
            let Some(remote) = outbox_state.remote.clone() else { continue };
            let st_clone = outbox_state.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(due) = st_clone.store.due_outbox() {
                    for item in due {
                        if item.kind == "PROMOTION_SUBMIT" {
                            if let Ok(pkg) = serde_json::from_value::<PromotionPackage>(item.payload) {
                                match remote.submit_promotion(&pkg) {
                                    Ok(_) => {
                                        let _ = st_clone.store.mark_outbox_sent(&item.id);
                                        tracing::info!(outbox_id = %item.id, "outbox promotion flushed to server");
                                    }
                                    Err(e) => {
                                        let _ = st_clone.store.mark_outbox_retry(
                                            &item.id,
                                            item.attempts + 1,
                                            &e.to_string(),
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            })
            .await;
        }
    });

    // 写入 daemon.json 供 CLI 与本地控制台发现
    let info = DaemonInfoFile {
        pid: std::process::id(),
        port: args.port,
        url: format!("http://127.0.0.1:{}", args.port),
        console_url: format!("http://127.0.0.1:{}/memory/#token={}", args.port, token),
        token: token.clone(),
        user_id,
        started_at: state.started_at,
    };
    let info_path = data_dir.join("daemon.json");
    std::fs::write(&info_path, serde_json::to_string_pretty(&info)?)?;

    // 受保护的 Local API
    let protected_api = Router::new()
        .route("/dashboard", get(get_dashboard))
        .route("/memories", get(list_memories).post(create_memory))
        .route(
            "/memories/{id}",
            get(get_memory).patch(patch_memory).delete(delete_memory),
        )
        .route("/memories/{id}/evidence", post(add_evidence))
        .route("/memories/{id}/feedback", post(feedback_memory))
        .route("/memories/{id}/synthesize-skill", post(synthesize_local_skill))
        .route("/memories/{id}/refine", post(refine_local_memory))
        .route("/retrieve", post(retrieve_memories))
        .route("/search/explain", post(explain_search))
        .route("/events", post(ingest_event))
        .route("/sessions", get(list_sessions))
        .route("/sessions/import", post(import_session_transcript))
        .route(
            "/sessions/import-export",
            post(import_export_file).layer(DefaultBodyLimit::max(64 * 1024 * 1024)),
        )
        .route("/sessions/scan-local", post(scan_local_cli_sessions))
        .route("/sessions/scan-job", get(get_scan_job).post(start_scan_job))
        .route("/sessions/scan-job/cancel", post(cancel_scan_job))
        .route("/sessions/checkpoints", get(get_scan_checkpoints))
        .route("/sessions/checkpoints/reset", post(reset_scan_checkpoints))
        .route("/sessions/{session_id}/distill", post(distill_existing_session))
        .route("/demo/seed", post(seed_demo_memories))
        .route("/embedding/status", get(embedding_status))
        .route("/embedding/config", patch(update_embedding_config).post(update_embedding_config))
        .route("/embedding/test", post(test_embedding))
        .route("/index/rebuild", post(rebuild_index))
        .route("/tools/status", get(get_tools_status))
        .route("/tools/connect", post(connect_tool))
        .route("/activity", get(get_recent_activity))
        .route("/export/agents-md", post(export_agents_md))
        .route("/llm/config", get(get_llm_config).post(save_llm_config))
        .route("/llm/test", post(test_llm_endpoint))
        .route("/promotions", get(list_promotions).post(create_promotion))
        .route("/promotions/preview", post(preview_promotion))
        .route("/sync/status", get(sync_status))
        .route("/privacy/export", get(export_privacy))
        .route("/privacy/purge-events", post(purge_events))
        .route_layer(middleware::from_fn_with_state(state.clone(), auth_guard));

    let console_dist = args
        .console_dir
        .or_else(|| {
            // 优先在可执行文件同级目录查找（Release 解压后从任意目录启动都能加载新版 AntD 前端）
            std::env::current_exe().ok().and_then(|exe| {
                let exe_dir = exe.parent()?;
                for rel in ["frontend/apps/local-console/dist", "console", "web"] {
                    let cand = exe_dir.join(rel);
                    if cand.join("index.html").is_file() {
                        return Some(cand);
                    }
                }
                None
            })
        })
        .or_else(|| {
            let p = PathBuf::from("frontend/apps/local-console/dist");
            p.join("index.html").is_file().then_some(p)
        });

    let mut app = Router::new()
        .route("/local/v1/daemon/health", get(health))
        .route("/metrics", get(prometheus_metrics))
        .route("/proxy/v1/chat/completions", post(proxy::proxy_chat_completions))
        .route("/proxy/v1/messages", post(proxy::proxy_anthropic_messages))
        .nest("/local/v1", protected_api)
        .with_state(state);

    if let Some(dir) = console_dist {
        tracing::info!(path = %dir.display(), "serving built React console at /memory");
        app = app.nest_service("/memory", ServeDir::new(dir));
    } else {
        tracing::warn!("built frontend dist not found; serving minimal fallback HTML at /memory");
        app = app.route("/memory", get(|| async { Html(FALLBACK_CONSOLE_HTML) }));
    }

    let csp = HeaderValue::from_static(
        "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'",
    );
    let app = app
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            csp,
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ));

    // 仅监听 127.0.0.1（禁止暴露局域网）
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), args.port);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!(
        "{} ({}) Local Daemon started on http://127.0.0.1:{}",
        brand::PRODUCT_NAME_ZH,
        brand::PRODUCT_NAME_EN,
        args.port
    );
    tracing::info!("Personal Memory Console: http://127.0.0.1:{}/memory/#token={}", args.port, token);
    tracing::info!("Data dir: {}", data_dir.display());

    axum::serve(listener, app).await?;
    Ok(())
}

/// 鉴权 + Host/Origin 校验（防 CSRF 与 DNS Rebinding）。
async fn auth_guard(
    State(st): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if let Some(host) = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()) {
        let allowed = [
            format!("127.0.0.1:{}", st.port),
            format!("localhost:{}", st.port),
            format!("[::1]:{}", st.port),
        ];
        if !allowed.iter().any(|a| a.eq_ignore_ascii_case(host)) {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    if let Some(origin) = req.headers().get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let allowed = [
            format!("http://127.0.0.1:{}", st.port),
            format!("http://localhost:{}", st.port),
            format!("http://[::1]:{}", st.port),
        ];
        if !allowed.iter().any(|a| a.eq_ignore_ascii_case(origin)) {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    let auth = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if auth != Some(st.token.as_str()) {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(next.run(req).await)
}

async fn health(State(st): State<Arc<AppState>>) -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "product": brand::PRODUCT_NAME_ZH,
        "name": brand::PRODUCT_NAME_EN,
        "fullName": brand::PRODUCT_FULL_NAME,
        "slogan": brand::SLOGAN_ZH,
        "version": brand::VERSION,
        "startedAt": st.started_at,
    }))
}

async fn get_dashboard(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let stats = tokio::task::spawn_blocking(move || st2.store.dashboard_stats(&st2.user_id))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    let server_connected = st
        .remote
        .as_ref()
        .map(|r| r.health().unwrap_or(false))
        .unwrap_or(false);
    Ok(Json(json!({
        "brand": {
            "nameZh": brand::PRODUCT_NAME_ZH,
            "nameEn": brand::PRODUCT_NAME_EN,
            "slogan": brand::SLOGAN_ZH,
            "philosophy": brand::PHILOSOPHY_ZH,
        },
        "stats": stats,
        "embedding": st.embedder.status(),
        "serverConnected": server_connected,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListParams {
    pool: Option<String>,
    repo_id: Option<String>,
    #[serde(rename = "type")]
    memory_type: Option<String>,
    state: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

async fn list_memories(
    State(st): State<Arc<AppState>>,
    Query(q): Query<ListParams>,
) -> Result<impl IntoResponse, ApiError> {
    let filter = MemoryFilter {
        pool: q.pool.filter(|s| !s.is_empty()).and_then(|s| s.parse().ok()),
        repo_id: q.repo_id.filter(|s| !s.is_empty()),
        memory_type: q.memory_type.filter(|s| !s.is_empty()).and_then(|s| s.parse().ok()),
        state: q.state.filter(|s| !s.is_empty()).and_then(|s| s.parse().ok()),
        query: q.q,
        limit: q.limit,
        offset: q.offset,
    };
    let st2 = st.clone();
    let list = tokio::task::spawn_blocking(move || st2.store.list_memories(&st2.user_id, &filter))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(list))
}

async fn create_memory(
    State(st): State<Arc<AppState>>,
    Json(draft): Json<MemoryDraft>,
) -> Result<impl IntoResponse, ApiError> {
    let unit = draft
        .into_unit(&st.user_id)
        .map_err(|e| ApiError::bad(e.to_string()))?;
    let st2 = st.clone();
    let saved = tokio::task::spawn_blocking(move || -> anyhow::Result<MemoryUnit> {
        let existing = st2.store.list_memories(&st2.user_id, &MemoryFilter::default())?;
        st2.store.upsert_memory(&unit)?;
        st2.store.log_lifecycle(&unit.id, None, unit.state, "created")?;
        for rel in detect_near_conflicts(&unit, &existing) {
            let _ = st2.store.add_relation(&rel);
        }
        maybe_index_vector(&st2, &unit);
        Ok(unit)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn get_memory(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let id2 = id.clone();
    let res = tokio::task::spawn_blocking(move || {
        let m = st2.store.get_memory(&st2.user_id, &id2)?;
        let versions = st2.store.list_versions(&id2)?;
        let evidence = st2.store.list_evidence(&id2)?;
        Ok::<_, memoria_storage::StorageError>((m, versions, evidence))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    let Some(memory) = res.0 else {
        return Err(ApiError::not_found(format!("memory {id} not found")));
    };
    Ok(Json(json!({
        "memory": memory,
        "versions": res.1,
        "evidence": res.2,
    })))
}

async fn patch_memory(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(patch): Json<MemoryPatch>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let updated = tokio::task::spawn_blocking(move || -> Result<MemoryUnit, ApiError> {
        let Some(mut m) = st2
            .store
            .get_memory(&st2.user_id, &id)
            .map_err(ApiError::internal)?
        else {
            return Err(ApiError::not_found(format!("memory {id} not found")));
        };
        let old_state = m.state;
        let changed = m.apply_patch(patch).map_err(|e| ApiError::bad(e.to_string()))?;
        st2.store.upsert_memory(&m).map_err(ApiError::internal)?;
        if m.state != old_state {
            let _ = st2
                .store
                .log_lifecycle(&m.id, Some(old_state), m.state, "patched");
        }
        if changed {
            maybe_index_vector(&st2, &m);
        }
        Ok(m)
    })
    .await
    .map_err(ApiError::internal)??;
    Ok(Json(updated))
}

async fn delete_memory(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let ok = tokio::task::spawn_blocking(move || st2.store.delete_memory(&st2.user_id, &id))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    if !ok {
        return Err(ApiError::not_found("memory not found"));
    }
    Ok(Json(json!({ "deleted": true })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddEvidenceReq {
    source_type: EvidenceSource,
    source_id: String,
    task_id: Option<String>,
    verification_status: Option<VerificationStatus>,
    summary: Option<String>,
}

async fn add_evidence(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<AddEvidenceReq>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let ev = tokio::task::spawn_blocking(move || -> Result<EvidenceRecord, ApiError> {
        let Some(mut m) = st2
            .store
            .get_memory(&st2.user_id, &id)
            .map_err(ApiError::internal)?
        else {
            return Err(ApiError::not_found("memory not found"));
        };
        let c_hash = contributor_hash(&st2.user_id, "local");
        let task_id = req.task_id.unwrap_or_else(new_id);
        let ik = independence_key(&c_hash, &task_id, req.source_type, &req.source_id);
        let status = req.verification_status.unwrap_or(VerificationStatus::Pass);
        let ev = EvidenceRecord {
            id: new_id(),
            memory_id: m.id.clone(),
            organization_id: None,
            team_id: None,
            repo_id: m.scope.repo_id.clone(),
            contributor_hash: c_hash,
            task_id,
            source_type: req.source_type,
            source_id: req.source_id,
            source_version: None,
            independence_key: ik,
            verification_status: status,
            summary: req.summary,
            verified_at: (status == VerificationStatus::Pass).then(Utc::now),
            created_at: Utc::now(),
        };
        st2.store.add_evidence(&ev).map_err(ApiError::internal)?;
        if !m.evidence_refs.contains(&ev.id) {
            m.evidence_refs.push(ev.id.clone());
        }
        if status == VerificationStatus::Pass && m.trust < memoria_core::TrustLevel::Observed {
            m.trust = memoria_core::TrustLevel::Observed;
        }
        st2.store.upsert_memory(&m).map_err(ApiError::internal)?;
        Ok(ev)
    })
    .await
    .map_err(ApiError::internal)??;
    Ok((StatusCode::CREATED, Json(ev)))
}

#[derive(Deserialize)]
struct FeedbackReq {
    positive: bool,
    reason: Option<String>,
}

async fn feedback_memory(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    Json(req): Json<FeedbackReq>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let reason = req.reason.unwrap_or_else(|| "manual console feedback".into());
    let res = tokio::task::spawn_blocking(move || {
        st2.store.record_feedback(&st2.user_id, &id, req.positive, &reason)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    let Some((memory, auto_quarantined)) = res else {
        return Err(ApiError::not_found("memory not found"));
    };
    Ok(Json(json!({
        "memory": memory,
        "autoQuarantined": auto_quarantined,
    })))
}

async fn synthesize_local_skill(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let skill = tokio::task::spawn_blocking(move || -> Result<_, ApiError> {
        let Some(m) = st2
            .store
            .get_memory(&st2.user_id, &id)
            .map_err(ApiError::internal)?
        else {
            return Err(ApiError::not_found("memory not found"));
        };
        Ok(synthesize_skill(&m))
    })
    .await
    .map_err(ApiError::internal)??;
    Ok(Json(skill))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ScanLocalReq {
    /// `"all"` | `"claude"` | `"codeagent"`
    source: Option<String>,
    repo_id: Option<String>,
    #[serde(default)]
    commit: bool,
}

async fn scan_local_cli_sessions(
    State(st): State<Arc<AppState>>,
    Json(req): Json<ScanLocalReq>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let source = req.source.unwrap_or_else(|| "all".into());
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let home = dirs::home_dir().unwrap_or_default();
        let mut roots = Vec::new();
        if source == "all" || source == "claude" {
            roots.push(("Claude Code", home.join(".claude").join("projects"), false));
        }
        if source == "all" || source == "codeagent" {
            roots.push(("CodeAgentCLI", home.join(".cac").join("projects"), false));
        }
        if source == "all" || source == "codex" || source == "chatgpt" {
            // 若存在 state_5.sqlite + thread_history_1.sqlite，优先走完整 SQLite 扫描（覆盖全部 .jsonl.zst 与桌面端 ChatGPT/Codex 对话）
            let codex_dir = home.join(".codex");
            if !codex_dir.join("state_5.sqlite").is_file() {
                roots.push(("Codex CLI", codex_dir.join("sessions"), false));
            }
        }
        if source == "all" || source == "antigravity" {
            roots.push(("Antigravity", home.join(".gemini").join("antigravity").join("brain"), true));
        }
        let existing = st2.store.list_memories(&st2.user_id, &MemoryFilter::default())?;
        let active_llm = load_active_llm_config(&st2.store);
        let mut scanned_files = 0usize;
        let mut proposals_all = Vec::new();
        let mut created_all = Vec::new();

        for (label, root, only_transcript_name) in roots {
            if !root.is_dir() {
                continue;
            }
            for path in walk_local_jsonl(&root, 20, only_transcript_name) {
                let content = read_jsonl_capped(&path, 2 * 1024 * 1024, 64 * 1024);
                if content.trim().is_empty() {
                    continue;
                }
                scanned_files += 1;
                let sid = if only_transcript_name {
                    // ~/.gemini/antigravity/brain/<conv-id>/.system_generated/logs/transcript.jsonl
                    path.ancestors()
                        .nth(3)
                        .and_then(|p| p.file_name())
                        .and_then(|s| s.to_str())
                        .map(|s| format!("ag-{}", &s[..s.len().min(12)]))
                        .unwrap_or_else(|| format!("scan-{}", &new_id()[..8]))
                } else {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("scan-{}", &new_id()[..8]))
                };
                let (events, mut proposals) = distill_transcript_with_optional_llm(
                    &content,
                    &st2.user_id,
                    &sid,
                    req.repo_id.as_deref(),
                    &existing,
                    active_llm.as_ref(),
                );
                for p in &mut proposals {
                    sanitize_draft(&mut p.draft);
                }
                if req.commit {
                    for ev in &events {
                        let _ = st2.store.insert_event(ev);
                    }
                    for p in &proposals {
                        if p.operation == DistillOp::Add {
                            if let Ok(unit) = p.draft.clone().into_unit(&st2.user_id) {
                                if st2.store.find_by_content_hash(&st2.user_id, &unit.content_hash)?.is_none() {
                                    st2.store.upsert_memory(&unit)?;
                                    for rel in detect_near_conflicts(&unit, &existing) {
                                        let _ = st2.store.add_relation(&rel);
                                    }
                                    maybe_index_vector(&st2, &unit);
                                    created_all.push(unit);
                                }
                            }
                        }
                    }
                    let _ = st2.store.mark_session_distilled(&sid);
                }
                for p in proposals {
                    proposals_all.push(json!({
                        "source": label,
                        "file": path.display().to_string(),
                        "sessionId": sid,
                        "proposal": p,
                    }));
                }
            }
        }
        // 5) OpenCode SQLite (~/.local/share/opencode/opencode.db)
        if source == "all" || source == "opencode" {
            let oc_db = home
                .join(".local")
                .join("share")
                .join("opencode")
                .join("opencode.db");
            if oc_db.is_file() {
                let oc_sessions = read_opencode_sessions(&oc_db, 15);
                for (sid, title, dir, transcript) in oc_sessions {
                    scanned_files += 1;
                    let inferred_repo = req.repo_id.clone().or_else(|| {
                        std::path::Path::new(&dir)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .filter(|s| !s.is_empty())
                            .map(|s| s.to_string())
                    });
                    let (events, mut proposals) = distill_transcript_with_optional_llm(
                        &transcript,
                        &st2.user_id,
                        &sid,
                        inferred_repo.as_deref(),
                        &existing,
                        active_llm.as_ref(),
                    );
                    let single_non_atomic = proposals.len() == 1
                        && !proposals[0]
                            .draft
                            .tags
                            .iter()
                            .any(|t| t == "atomic" || t == "llm-distilled");
                    for p in &mut proposals {
                        sanitize_draft(&mut p.draft);
                        if single_non_atomic && !title.is_empty() && !title.starts_with("测试") {
                            p.draft.title = format!("OpenCode · {}", title);
                        }
                        if !p.draft.tags.iter().any(|t| t == "opencode") {
                            p.draft.tags.push("opencode".into());
                        }
                    }
                    if req.commit {
                        for ev in &events {
                            let _ = st2.store.insert_event(ev);
                        }
                        for p in &proposals {
                            if p.operation == DistillOp::Add {
                                if let Ok(unit) = p.draft.clone().into_unit(&st2.user_id) {
                                    if st2.store.find_by_content_hash(&st2.user_id, &unit.content_hash)?.is_none() {
                                        st2.store.upsert_memory(&unit)?;
                                        for rel in detect_near_conflicts(&unit, &existing) {
                                            let _ = st2.store.add_relation(&rel);
                                        }
                                        maybe_index_vector(&st2, &unit);
                                        created_all.push(unit);
                                    }
                                }
                            }
                        }
                        let _ = st2.store.mark_session_distilled(&sid);
                    }
                    for p in proposals {
                        proposals_all.push(json!({
                            "source": "OpenCode",
                            "file": format!("opencode.db#{}", sid),
                            "sessionId": sid,
                            "title": title,
                            "directory": dir,
                            "proposal": p,
                        }));
                    }
                }
            }
        }
        // 6) ChatGPT / Codex 桌面端统一 SQLite (~/.codex/state_5.sqlite + thread_history_1.sqlite)
        if source == "all" || source == "codex" || source == "chatgpt" {
            let codex_dir = home.join(".codex");
            if codex_dir.join("state_5.sqlite").is_file()
                && codex_dir.join("thread_history_1.sqlite").is_file()
            {
                let codex_threads = read_codex_sqlite_threads(&codex_dir, 40);
                for (tid, title, cwd, transcript) in codex_threads {
                    scanned_files += 1;
                    let inferred_repo = req.repo_id.clone().or_else(|| infer_repo_from_cwd(&cwd));
                    let (events, mut proposals) = distill_transcript_with_optional_llm(
                        &transcript,
                        &st2.user_id,
                        &tid,
                        inferred_repo.as_deref(),
                        &existing,
                        active_llm.as_ref(),
                    );
                    let single_non_atomic = proposals.len() == 1
                        && !proposals[0]
                            .draft
                            .tags
                            .iter()
                            .any(|t| t == "atomic" || t == "llm-distilled");
                    let clean_title = title.lines().next().unwrap_or("").trim();
                    for p in &mut proposals {
                        sanitize_draft(&mut p.draft);
                        if single_non_atomic && clean_title.chars().count() >= 6 {
                            let short: String = clean_title.chars().take(42).collect();
                            let (san_t, _) = sanitize(&short);
                            p.draft.title = format!("ChatGPT/Codex · {san_t}");
                        }
                        if !p.draft.tags.iter().any(|t| t == "codex") {
                            p.draft.tags.push("codex".into());
                        }
                    }
                    if req.commit {
                        for ev in &events {
                            let _ = st2.store.insert_event(ev);
                        }
                        for p in &proposals {
                            if p.operation == DistillOp::Add {
                                if let Ok(unit) = p.draft.clone().into_unit(&st2.user_id) {
                                    if st2.store.find_by_content_hash(&st2.user_id, &unit.content_hash)?.is_none() {
                                        st2.store.upsert_memory(&unit)?;
                                        for rel in detect_near_conflicts(&unit, &existing) {
                                            let _ = st2.store.add_relation(&rel);
                                        }
                                        maybe_index_vector(&st2, &unit);
                                        created_all.push(unit);
                                    }
                                }
                            }
                        }
                        let _ = st2.store.mark_session_distilled(&tid);
                    }
                    for p in proposals {
                        proposals_all.push(json!({
                            "source": "ChatGPT / Codex",
                            "file": format!("codex/state_5.sqlite#{}", &tid[..tid.len().min(8)]),
                            "sessionId": tid,
                            "title": clean_title,
                            "directory": cwd,
                            "proposal": p,
                        }));
                    }
                }
            }
        }
        Ok(json!({
            "scannedFiles": scanned_files,
            "proposalCount": proposals_all.len(),
            "createdCount": created_all.len(),
            "proposals": proposals_all,
            "createdMemories": created_all,
        }))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(out))
}

fn walk_local_jsonl(dir: &std::path::Path, max_files: usize, only_transcript_name: bool) -> Vec<PathBuf> {
    let mut found: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(cur) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if only_transcript_name
                        && p.file_name().and_then(|s| s.to_str()) == Some("chunks")
                    {
                        continue;
                    }
                    stack.push(p);
                } else if p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
                    let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if fname.ends_with(".feedback.jsonl") {
                        continue;
                    }
                    if only_transcript_name && fname != "transcript.jsonl" {
                        continue;
                    }
                    let mtime = p
                        .metadata()
                        .and_then(|m| m.modified())
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    found.push((mtime, p));
                }
            }
        }
    }
    // 按最近修改时间倒序排列，确保最新会话优先被扫描
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().take(max_files).map(|(_, p)| p).collect()
}

/// 只读扫描 OpenCode 的 SQLite 数据库 (`~/.local/share/opencode/opencode.db`)，
/// 按时间顺序完整读取每个会话的全部对话文本与报错工具输出（不再掐头去尾丢中间）。
fn read_opencode_sessions(
    db_path: &std::path::Path,
    limit: usize,
) -> Vec<(String, String, String, String)> {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(conn) = rusqlite::Connection::open_with_flags(db_path, flags) else {
        return Vec::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, title, directory FROM session
         WHERE parent_id IS NULL
           AND length(trim(title)) >= 4
           AND title NOT IN ('测试消息', '测试对话', 'test', 'New session')
         ORDER BY time_updated DESC
         LIMIT ?1",
    ) else {
        return Vec::new();
    };
    let rows: Vec<(String, String, String)> = stmt
        .query_map([limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .ok()
        .map(|it| it.flatten().collect())
        .unwrap_or_default();

    let mut out = Vec::new();
    // 按时间顺序完整读取最多 300 条文本/工具报错分片，保证长会话中段排障细节完整保留
    let Ok(mut msg_stmt) = conn.prepare(
        "SELECT m.data, p.data
         FROM message m
         JOIN part p ON p.message_id = m.id
         WHERE m.session_id = ?1
         ORDER BY m.time_created ASC, p.time_created ASC
         LIMIT 300",
    ) else {
        return out;
    };

    let extract_turn = |m_json: &str, p_json: &str| -> Option<String> {
        let m_val = serde_json::from_str::<serde_json::Value>(m_json).ok()?;
        let p_val = serde_json::from_str::<serde_json::Value>(p_json).ok()?;
        let role = m_val.get("role").and_then(|v| v.as_str()).unwrap_or("");
        let ptype = p_val.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if ptype == "text" {
            let t = p_val.get("text").and_then(|v| v.as_str())?.trim();
            if t.chars().count() < 6 {
                return None;
            }
            let snippet: String = t.chars().take(2400).collect();
            if role == "user" {
                Some(format!("User: {snippet}"))
            } else if role == "assistant" {
                Some(format!("Assistant: {snippet}"))
            } else {
                None
            }
        } else if ptype == "tool" {
            // 保留失败的工具报错片段，帮助 LLM 抓到真实的错误码与根因
            let status = p_val.pointer("/state/status").and_then(|v| v.as_str()).unwrap_or("");
            let err = p_val
                .pointer("/state/error")
                .and_then(|v| v.as_str())
                .or_else(|| p_val.pointer("/state/output").and_then(|v| v.as_str()))
                .unwrap_or("")
                .trim();
            let low = err.to_lowercase();
            if (status == "error" || low.contains("error[") || low.contains("failed") || low.contains("exception"))
                && err.chars().count() >= 12
            {
                let snippet: String = err.chars().take(600).collect();
                Some(format!("[ToolError]: {snippet}"))
            } else {
                None
            }
        } else {
            None
        }
    };

    for (sid, title, dir) in rows {
        let mut turns = Vec::new();
        if let Ok(pairs) = msg_stmt.query_map([&sid], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (m, p) in pairs.flatten() {
                if let Some(t) = extract_turn(&m, &p) {
                    if turns.last() != Some(&t) {
                        turns.push(t);
                    }
                }
            }
        }
        if turns.len() >= 2 {
            out.push((sid, title, dir, turns.join("\n")));
        }
    }
    out
}

/// 流式按行读取 JSONL，跳过超长二进制/图片/源码倾倒行，限制总读取体积防止大文件 OOM。
fn read_jsonl_capped(path: &std::path::Path, max_total_bytes: usize, max_line_bytes: usize) -> String {
    use std::io::{BufRead, BufReader};
    let Ok(f) = std::fs::File::open(path) else { return String::new() };
    let mut reader = BufReader::with_capacity(64 * 1024, f);
    let mut out = String::new();
    let mut line = String::new();
    while out.len() < max_total_bytes {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(n) => {
                if n <= max_line_bytes {
                    out.push_str(&line);
                }
            }
            Err(_) => break,
        }
    }
    out
}

async fn seed_demo_memories(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let created = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<MemoryUnit>> {
        let drafts = vec![
            MemoryDraft {
                pool: Some(Pool::L1Repo),
                memory_type: Some(MemoryType::Troubleshooting),
                title: "HikariPool 连接池耗尽排查".into(),
                problem: "高并发下 HikariPool 获取数据库连接超时 (SQLTransientConnectionException)".into(),
                root_cause: Some("业务分支提前 return 未关闭手动获取的 Connection".into()),
                solution: "使用 try-with-resources 确保连接关闭，并开启 leakDetectionThreshold=5000".into(),
                anti_pattern: Some("盲目调大 maximumPoolSize 掩盖连接泄漏".into()),
                applicability: vec!["后端订单服务".into()],
                repo_id: Some("github.com/acme/order-service".into()),
                error_codes: vec!["SQLTransientConnectionException".into()],
                tech_stack: vec!["spring-boot@3".into()],
                trust: Some(memoria_core::TrustLevel::Observed),
                ..Default::default()
            },
            MemoryDraft {
                pool: Some(Pool::L1Personal),
                memory_type: Some(MemoryType::Troubleshooting),
                title: "Rust E0382 借用冲突快速修复".into(),
                problem: "borrow of moved value 编译报错 E0382".into(),
                root_cause: Some("String/Vec 所有权被提前 move 进结构体或闭包".into()),
                solution: "优先改为借用引用 &str/&[T]，跨异步任务或多次构造时显式 .clone()".into(),
                error_codes: vec!["E0382".into()],
                tech_stack: vec!["rust".into()],
                trust: Some(memoria_core::TrustLevel::Observed),
                ..Default::default()
            },
            MemoryDraft {
                pool: Some(Pool::L1Repo),
                memory_type: Some(MemoryType::Constraint),
                title: "数据库迁移禁止直接 DROP COLUMN".into(),
                problem: "灰度发布期间直接删列导致旧版本实例 SQL 报错".into(),
                solution: "先发版停止读写该列，待全部旧实例下线后再于下一窗口执行 DROP COLUMN".into(),
                repo_id: Some("github.com/acme/order-service".into()),
                path_globs: vec!["migrations/**".into()],
                tech_stack: vec!["postgres".into()],
                trust: Some(memoria_core::TrustLevel::Verified),
                ..Default::default()
            },
        ];
        let c_hash = contributor_hash(&st2.user_id, "local");
        let mut out = Vec::new();
        for d in drafts {
            if let Ok(mut unit) = d.into_unit(&st2.user_id) {
                if st2.store.find_by_content_hash(&st2.user_id, &unit.content_hash)?.is_none() {
                    let ev = EvidenceRecord {
                        id: new_id(),
                        memory_id: unit.id.clone(),
                        organization_id: None,
                        team_id: None,
                        repo_id: unit.scope.repo_id.clone(),
                        contributor_hash: c_hash.clone(),
                        task_id: "demo-seed".into(),
                        source_type: EvidenceSource::Ci,
                        source_id: "ci-demo-pass".into(),
                        source_version: None,
                        independence_key: independence_key(&c_hash, "demo-seed", EvidenceSource::Ci, "ci-demo-pass"),
                        verification_status: VerificationStatus::Pass,
                        summary: Some("示例工程 CI 验证通过".into()),
                        verified_at: Some(Utc::now()),
                        created_at: Utc::now(),
                    };
                    unit.evidence_refs.push(ev.id.clone());
                    st2.store.upsert_memory(&unit)?;
                    st2.store.add_evidence(&ev)?;
                    maybe_index_vector(&st2, &unit);
                    out.push(unit);
                }
            }
        }
        Ok(out)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "created": created.len(), "memories": created })))
}

async fn retrieve_memories(
    State(st): State<Arc<AppState>>,
    Json(mut ctx): Json<RetrievalContext>,
) -> Result<impl IntoResponse, ApiError> {
    enrich_context(&mut ctx);
    let st2 = st.clone();
    let result = tokio::task::spawn_blocking(move || {
        let engine = RetrievalEngine::new(&st2.store, Some(st2.embedder.as_ref()))
            .with_reranker(st2.reranker.as_deref());
        let mut res = engine.retrieve(&st2.user_id, &ctx)?;
        // 联合远程 L2/L3 检索（超时或不可用时自动降级为仅 L1）
        if let (Some(remote), Some(org_id)) = (&st2.remote, &st2.org_id) {
            let rreq = RemoteRetrieveRequest {
                organization_id: org_id.clone(),
                team_id: st2.team_id.clone(),
                context: ctx.clone(),
            };
            match remote.retrieve(&rreq) {
                Ok(remote_res) => {
                    for h in remote_res.hits {
                        let block = memoria_retrieval::assemble::render_memory(&h.memory);
                        let t = memoria_core::util::estimate_tokens(&block) + 1;
                        if res.tokens_used + t <= res.token_budget {
                            res.tokens_used += t;
                            res.items.push(memoria_retrieval::PackedMemory {
                                zone: memoria_retrieval::Zone::of(&h.memory),
                                memory: h.memory,
                                score: h.score,
                                tokens: t,
                                reasons: h.reasons,
                            });
                        }
                    }
                    let blocks: Vec<String> = res
                        .items
                        .iter()
                        .map(|p| memoria_retrieval::assemble::render_memory(&p.memory))
                        .collect();
                    res.injection = memoria_retrieval::render_injection(&blocks);
                }
                Err(e) => {
                    res.degraded.push(format!("企业服务端不可达，已降级为本地 L1 检索：{e}"));
                }
            }
        }
        let hit_ids: Vec<String> = res
            .items
            .iter()
            .filter(|i| i.memory.pool.is_local())
            .map(|i| i.memory.id.clone())
            .collect();
        let _ = st2.store.record_hits(&st2.user_id, &hit_ids);
        let _ = st2.store.log_retrieval(
            &res.trace_id,
            &st2.user_id,
            ctx.repo_id.as_deref(),
            &ctx.query,
            &hit_ids,
            res.tokens_used,
            res.latency_ms,
            "retrieve",
        );
        Ok::<_, memoria_retrieval::CorpusError>(res)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(result))
}

async fn explain_search(
    State(st): State<Arc<AppState>>,
    Json(mut ctx): Json<RetrievalContext>,
) -> Result<impl IntoResponse, ApiError> {
    enrich_context(&mut ctx);
    let st2 = st.clone();
    let result = tokio::task::spawn_blocking(move || {
        let engine = RetrievalEngine::new(&st2.store, Some(st2.embedder.as_ref()))
            .with_reranker(st2.reranker.as_deref());
        engine.retrieve(&st2.user_id, &ctx)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(result))
}

pub(crate) fn enrich_context(ctx: &mut RetrievalContext) {
    if ctx.error_codes.is_empty() {
        let mut combined = ctx.query.clone();
        if let Some(e) = &ctx.error_message {
            combined.push('\n');
            combined.push_str(e);
        }
        ctx.error_codes = extract_error_codes(&combined);
    }
    if ctx.symbols.is_empty() {
        if let Some(fp) = ctx.file_path.as_deref() {
            let p = std::path::Path::new(fp);
            if p.is_file() {
                if let Some(ast) = parse_file_ast(p) {
                    ctx.symbols = ast.symbols;
                }
            }
        }
    }
}

async fn prometheus_metrics(State(st): State<Arc<AppState>>) -> impl IntoResponse {
    let st2 = st.clone();
    let body = tokio::task::spawn_blocking(move || {
        let stats = st2.store.dashboard_stats(&st2.user_id).ok();
        let outbox = st2.store.pending_outbox().map(|v| v.len()).unwrap_or(0);
        let emb = st2.embedder.status();
        let (p, r, l0, vecs) = stats
            .map(|s| (s.l1_personal_count, s.l1_repo_count, s.l0_events_count, s.vector_count))
            .unwrap_or((0, 0, 0, 0));
        format!(
            "# HELP memoria_l1_memories_total Local L1 memories by pool\n\
             # TYPE memoria_l1_memories_total gauge\n\
             memoria_l1_memories_total{{pool=\"L1-Personal\"}} {p}\n\
             memoria_l1_memories_total{{pool=\"L1-Repo\"}} {r}\n\
             # HELP memoria_l0_events_total Local L0 engineering events\n\
             # TYPE memoria_l0_events_total gauge\n\
             memoria_l0_events_total {l0}\n\
             # HELP memoria_vectors_total Indexed embedding vectors\n\
             # TYPE memoria_vectors_total gauge\n\
             memoria_vectors_total {vecs}\n\
             # HELP memoria_outbox_pending Pending outbox promotion items\n\
             # TYPE memoria_outbox_pending gauge\n\
             memoria_outbox_pending {outbox}\n\
             # HELP memoria_embedding_calls_total Total embedding inference calls\n\
             # TYPE memoria_embedding_calls_total counter\n\
             memoria_embedding_calls_total {}\n",
            emb.total_calls
        )
    })
    .await
    .unwrap_or_default();
    (
        [(header::CONTENT_TYPE, "text/plain; version=0.0.4; charset=utf-8")],
        body,
    )
}

async fn ingest_event(
    State(st): State<Arc<AppState>>,
    Json(mut ev): Json<AgentEvent>,
) -> Result<impl IntoResponse, ApiError> {
    if ev.user_id.trim().is_empty() {
        ev.user_id = st.user_id.clone();
    }
    let trigger_distill = matches!(ev.event_type, EventType::SessionEnded | EventType::DTSResolved)
        || (ev.event_type == EventType::TestCompleted && ev.outcome_passed() == Some(true));
    let session_id = ev.session_id.clone();

    let st2 = st.clone();
    let distilled_ids = tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<String>> {
        st2.store.insert_event(&ev)?;
        // P1 隐式效果归因：将测试通过 / 代码采纳 / 代码回退关联到本会话注入的记忆
        let implicit_signal = match ev.event_type {
            EventType::CodeAccepted => Some((true, "implicit CodeAccepted")),
            EventType::CodeReverted => Some((false, "implicit CodeReverted")),
            EventType::TestCompleted if ev.outcome_passed() == Some(true) => {
                Some((true, "implicit TestCompleted PASS"))
            }
            _ => None,
        };
        if let Some((positive, reason)) = implicit_signal {
            if let Ok(injected_ids) = st2.store.session_injected_memory_ids(&session_id) {
                for mid in injected_ids {
                    let _ = st2.store.record_feedback(&st2.user_id, &mid, positive, reason);
                }
            }
        }
        let mut created = Vec::new();
        if trigger_distill {
            let events = st2.store.list_session_events(&session_id)?;
            let existing = st2.store.list_memories(&st2.user_id, &MemoryFilter::default())?;
            let proposals = st2.extractor.extract(&events, &existing);
            for p in proposals {
                if p.operation == DistillOp::Add {
                    if let Ok(unit) = p.draft.into_unit(&st2.user_id) {
                        if st2.store.find_by_content_hash(&st2.user_id, &unit.content_hash)?.is_none() {
                            st2.store.upsert_memory(&unit)?;
                            for rel in detect_near_conflicts(&unit, &existing) {
                                let _ = st2.store.add_relation(&rel);
                            }
                            let c_hash = contributor_hash(&st2.user_id, "local");
                            let ev_rec = EvidenceRecord {
                                id: new_id(),
                                memory_id: unit.id.clone(),
                                organization_id: None,
                                team_id: None,
                                repo_id: unit.scope.repo_id.clone(),
                                contributor_hash: c_hash.clone(),
                                task_id: session_id.clone(),
                                source_type: EvidenceSource::Trace,
                                source_id: session_id.clone(),
                                source_version: None,
                                independence_key: independence_key(
                                    &c_hash,
                                    &session_id,
                                    EvidenceSource::Trace,
                                    &session_id,
                                ),
                                verification_status: VerificationStatus::Pass,
                                summary: Some(p.reason),
                                verified_at: Some(Utc::now()),
                                created_at: Utc::now(),
                            };
                            let _ = st2.store.add_evidence(&ev_rec);
                            maybe_index_vector(&st2, &unit);
                            created.push(unit.id);
                        }
                    }
                }
            }
            if ev.event_type == EventType::SessionEnded {
                let _ = st2.store.mark_session_distilled(&session_id);
            }
        }
        Ok(created)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;

    Ok((
        StatusCode::ACCEPTED,
        Json(json!({ "accepted": true, "distilledMemories": distilled_ids })),
    ))
}

async fn list_sessions(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let list = tokio::task::spawn_blocking(move || st2.store.list_sessions(&st2.user_id, 100))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(list))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SessionDistillReq {
    #[serde(default)]
    commit: bool,
}

async fn distill_existing_session(
    State(st): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    Json(req): Json<SessionDistillReq>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let events = st2.store.list_session_events(&session_id)?;
        let existing = st2.store.list_memories(&st2.user_id, &MemoryFilter::default())?;
        let proposals = st2.extractor.extract(&events, &existing);
        let mut created = Vec::new();
        if req.commit {
            for p in &proposals {
                if p.operation == DistillOp::Add {
                    if let Ok(unit) = p.draft.clone().into_unit(&st2.user_id) {
                        if st2.store.find_by_content_hash(&st2.user_id, &unit.content_hash)?.is_none() {
                            st2.store.upsert_memory(&unit)?;
                            for rel in detect_near_conflicts(&unit, &existing) {
                                let _ = st2.store.add_relation(&rel);
                            }
                            maybe_index_vector(&st2, &unit);
                            created.push(unit);
                        }
                    }
                }
            }
            let _ = st2.store.mark_session_distilled(&session_id);
        }
        Ok(json!({
            "sessionId": session_id,
            "eventCount": events.len(),
            "proposals": proposals,
            "createdMemories": created,
        }))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(out))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportSessionReq {
    content: String,
    repo_id: Option<String>,
    session_name: Option<String>,
    #[serde(default)]
    commit: bool,
}

async fn import_session_transcript(
    State(st): State<Arc<AppState>>,
    Json(req): Json<ImportSessionReq>,
) -> Result<impl IntoResponse, ApiError> {
    if req.content.trim().is_empty() {
        return Err(ApiError::bad("session content must not be empty"));
    }
    let st2 = st.clone();
    let session_id = req
        .session_name
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("retro-{}", &new_id()[..8]));
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let existing = st2.store.list_memories(&st2.user_id, &MemoryFilter::default())?;
        let active_llm = load_active_llm_config(&st2.store);
        let (events, proposals) = distill_transcript_with_optional_llm(
            &req.content,
            &st2.user_id,
            &session_id,
            req.repo_id.as_deref(),
            &existing,
            active_llm.as_ref(),
        );
        let mut created = Vec::new();
        if req.commit {
            for ev in &events {
                let _ = st2.store.insert_event(ev);
            }
            for p in &proposals {
                if p.operation == DistillOp::Add {
                    if let Ok(unit) = p.draft.clone().into_unit(&st2.user_id) {
                        if st2.store.find_by_content_hash(&st2.user_id, &unit.content_hash)?.is_none() {
                            st2.store.upsert_memory(&unit)?;
                            for rel in detect_near_conflicts(&unit, &existing) {
                                let _ = st2.store.add_relation(&rel);
                            }
                            maybe_index_vector(&st2, &unit);
                            created.push(unit);
                        }
                    }
                }
            }
            let _ = st2.store.mark_session_distilled(&session_id);
        }
        Ok(json!({
            "sessionId": session_id,
            "parsedEvents": events.len(),
            "proposals": proposals,
            "createdMemories": created,
        }))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(out))
}

async fn embedding_status(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let ns = st.embedder.info().namespace();
    let vecs = tokio::task::spawn_blocking(move || st2.store.vector_count(&st2.user_id, Some(&ns)))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "worker": st.embedder.status(),
        "indexedVectors": vecs,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EmbeddingConfigPatch {
    provider: Option<String>,
    enabled: Option<bool>,
    base_url: Option<String>,
    model: Option<String>,
    model_dir: Option<String>,
    api_key: Option<String>,
    dimension: Option<usize>,
    idle_unload_secs: Option<u64>,
}

async fn update_embedding_config(
    State(st): State<Arc<AppState>>,
    Json(req): Json<EmbeddingConfigPatch>,
) -> Result<impl IntoResponse, ApiError> {
    let mut cfg = st.embedder.status().config;
    if let Some(v) = req.provider {
        cfg.provider = v;
    }
    if let Some(v) = req.enabled {
        cfg.enabled = v;
    }
    if let Some(v) = req.base_url {
        cfg.base_url = Some(v).filter(|s| !s.trim().is_empty());
    }
    if let Some(v) = req.model {
        cfg.model = Some(v).filter(|s| !s.trim().is_empty());
    }
    if let Some(v) = req.model_dir {
        cfg.model_dir = Some(v).filter(|s| !s.trim().is_empty());
    }
    if let Some(v) = req.api_key {
        cfg.api_key = Some(v).filter(|s| !s.trim().is_empty());
    }
    if let Some(v) = req.dimension {
        cfg.dimension = v.clamp(64, 4096);
    }
    if let Some(v) = req.idle_unload_secs {
        cfg.idle_unload_secs = v.max(30);
    }
    let status = st.embedder.reconfigure(cfg.clone());
    // 持久化到本地 SQLite，重启后自动生效
    let st2 = st.clone();
    let serialized = serde_json::to_string(&cfg).map_err(ApiError::internal)?;
    let _ = tokio::task::spawn_blocking(move || st2.store.set_meta("embedding_config", &serialized)).await;
    Ok(Json(status))
}

#[derive(Deserialize, Default)]
struct TestEmbedReq {
    text: Option<String>,
}

async fn test_embedding(
    State(st): State<Arc<AppState>>,
    Json(req): Json<TestEmbedReq>,
) -> impl IntoResponse {
    let text = req
        .text
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "HikariPool 数据库连接池超时排障测试".into());
    let emb = st.embedder.clone();
    let started = std::time::Instant::now();
    let res = tokio::task::spawn_blocking(move || emb.embed_one(&text)).await;
    match res {
        Ok(Ok(vec)) => (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "dimension": vec.len(),
                "latencyMs": started.elapsed().as_secs_f64() * 1000.0,
                "namespace": st.embedder.info().namespace(),
            })),
        ),
        Ok(Err(e)) => (
            StatusCode::OK,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

async fn rebuild_index(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let rebuilt = tokio::task::spawn_blocking(move || -> anyhow::Result<usize> {
        let all = st2.store.export_all(&st2.user_id)?;
        let ns = st2.embedder.info().namespace();
        let mut n = 0;
        for m in all {
            if let Ok(v) = st2.embedder.embed_one(&m.canonical_text()) {
                st2.store
                    .upsert_vector(&st2.user_id, &m.id, &ns, &m.content_hash, &v)?;
                n += 1;
            }
        }
        Ok(n)
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "rebuilt": rebuilt })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PromotionReq {
    memory_id: String,
    target_pool: Pool,
    organization_id: Option<String>,
    team_id: Option<String>,
}

fn build_promotion(
    st: &AppState,
    req: &PromotionReq,
) -> Result<(memoria_governance::PromotionReport, serde_json::Value, memoria_security::DlpReport), ApiError> {
    let Some(m) = st
        .store
        .get_memory(&st.user_id, &req.memory_id)
        .map_err(ApiError::internal)?
    else {
        return Err(ApiError::not_found("memory not found"));
    };
    if m.memory_type == MemoryType::Preference {
        return Err(ApiError::bad("个人偏好（PREFERENCE）永不晋升"));
    }
    let evidences = st.store.list_evidence(&m.id).map_err(ApiError::internal)?;
    let has_conflict = st
        .store
        .has_unresolved_conflict(&m.id)
        .map_err(ApiError::internal)?;
    let (san_title, mut dlp) = sanitize(&m.title);
    let (san_problem, r2) = sanitize(&m.problem);
    let (san_solution, r3) = sanitize(&m.solution);
    let san_rc = m.root_cause.as_deref().map(|s| sanitize(s).0);
    let san_ap = m.anti_pattern.as_deref().map(|s| sanitize(s).0);
    dlp.findings.extend(r2.findings);
    dlp.findings.extend(r3.findings);

    let report = evaluate_promotion(
        &m,
        &evidences,
        req.target_pool,
        &dlp,
        has_conflict,
        PromotionStage::LocalSubmission,
        &PromotionPolicy::default(),
    );

    let rec_id = new_id();
    let pkg = PromotionPackage {
        idempotency_key: rec_id,
        source_memory_id: m.id.clone(),
        source_pool: m.pool,
        target_pool: req.target_pool,
        organization_id: req
            .organization_id
            .clone()
            .or_else(|| st.org_id.clone())
            .unwrap_or_else(|| "default-org".into()),
        team_id: req.team_id.clone().or_else(|| st.team_id.clone()),
        repo_id: m.scope.repo_id.clone(),
        memory_type: m.memory_type,
        title: san_title,
        problem: san_problem.clone(),
        root_cause: san_rc,
        solution: san_solution.clone(),
        anti_pattern: san_ap,
        applicability: m.applicability.clone(),
        limitations: m.limitations.clone(),
        tags: m.tags.clone(),
        path_globs: m.scope.path_globs.clone(),
        symbols: m.scope.symbols.clone(),
        error_codes: m.scope.error_codes.clone(),
        tech_stack: m.scope.tech_stack.clone(),
        content_hash: m.content_hash.clone(),
        version: m.version,
        problem_fingerprint: cluster_fingerprint(&san_problem),
        solution_fingerprint: cluster_fingerprint(&san_solution),
        contributor_hash: contributor_hash(&st.user_id, "shared"),
        evidences: evidences
            .into_iter()
            .map(|e| SanitizedEvidence {
                source_type: e.source_type,
                source_id: e.source_id,
                task_id: e.task_id,
                independence_key: e.independence_key,
                verification_status: e.verification_status,
                summary: e.summary.map(|s| sanitize(&s).0),
            })
            .collect(),
        submitted_at: Utc::now(),
    };
    Ok((
        report,
        serde_json::to_value(&pkg).map_err(ApiError::internal)?,
        dlp,
    ))
}

async fn preview_promotion(
    State(st): State<Arc<AppState>>,
    Json(req): Json<PromotionReq>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let (report, pkg, dlp) = tokio::task::spawn_blocking(move || build_promotion(&st2, &req))
        .await
        .map_err(ApiError::internal)??;
    Ok(Json(json!({
        "report": report,
        "dlp": dlp,
        "sanitizedPackage": pkg,
    })))
}

async fn create_promotion(
    State(st): State<Arc<AppState>>,
    Json(req): Json<PromotionReq>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let rec = tokio::task::spawn_blocking(move || -> Result<PromotionRecord, ApiError> {
        let (report, pkg, _dlp) = build_promotion(&st2, &req)?;
        if !report.eligible {
            return Err(ApiError::bad("晋升门禁未通过，请先在预览中查看失败项"));
        }
        let mut status = "QUEUED".to_string();
        if let Some(remote) = &st2.remote {
            if let Ok(typed_pkg) = serde_json::from_value::<PromotionPackage>(pkg.clone()) {
                if remote.submit_promotion(&typed_pkg).is_ok() {
                    status = "SUBMITTED".to_string();
                }
            }
        }
        let now = Utc::now();
        let rec = PromotionRecord {
            id: new_id(),
            memory_id: req.memory_id,
            user_id: st2.user_id.clone(),
            target_pool: req.target_pool,
            status,
            report: serde_json::to_value(&report).map_err(ApiError::internal)?,
            package: pkg,
            created_at: now,
            updated_at: now,
        };
        st2.store.save_promotion(&rec).map_err(ApiError::internal)?;
        Ok(rec)
    })
    .await
    .map_err(ApiError::internal)??;
    Ok((StatusCode::CREATED, Json(rec)))
}

async fn list_promotions(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let list = tokio::task::spawn_blocking(move || st2.store.list_promotions(&st2.user_id))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(list))
}

async fn sync_status(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let outbox = tokio::task::spawn_blocking(move || st2.store.pending_outbox())
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "serverConfigured": st.remote.is_some(),
        "serverUrl": st.remote.as_ref().map(|r| r.base_url()),
        "orgId": st.org_id,
        "teamId": st.team_id,
        "pendingOutbox": outbox.len(),
        "items": outbox,
    })))
}

async fn export_privacy(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let list = tokio::task::spawn_blocking(move || st2.store.export_all(&st2.user_id))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "exportedAt": Utc::now(),
        "count": list.len(),
        "memories": list,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PurgeReq {
    older_than_days: Option<i64>,
}

async fn purge_events(
    State(st): State<Arc<AppState>>,
    Json(req): Json<PurgeReq>,
) -> Result<impl IntoResponse, ApiError> {
    let days = req.older_than_days.unwrap_or(30);
    let st2 = st.clone();
    let deleted = tokio::task::spawn_blocking(move || st2.store.purge_old_events(days))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(json!({ "deleted": deleted })))
}

fn maybe_index_vector(st: &AppState, m: &MemoryUnit) {
    if !st.embedder.is_enabled() {
        return;
    }
    if let Ok(v) = st.embedder.embed_one(&m.canonical_text()) {
        let ns = st.embedder.info().namespace();
        let _ = st
            .store
            .upsert_vector(&st.user_id, &m.id, &ns, &m.content_hash, &v);
    }
}

// ============================================================================
// 用户视角核心能力 API：本机工具检测与一键接入 / 实时动态 / 导出 AGENTS.md / LLM 精炼配置
// ============================================================================

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct SavedLlmConfig {
    enabled: bool,
    base_url: String,
    model: String,
    api_key: String,
}

fn load_active_llm_config(store: &LocalStore) -> Option<LlmExtractorConfig> {
    let saved: SavedLlmConfig = store
        .get_meta("llm_config")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())?;
    if !saved.enabled || saved.base_url.trim().is_empty() || saved.model.trim().is_empty() {
        return None;
    }
    Some(LlmExtractorConfig {
        base_url: saved.base_url.trim().to_string(),
        model: saved.model.trim().to_string(),
        api_key: (!saved.api_key.trim().is_empty()).then(|| saved.api_key.trim().to_string()),
        timeout_secs: 120,
    })
}

async fn test_llm_endpoint(
    State(st): State<Arc<AppState>>,
    Json(req): Json<SavedLlmConfig>,
) -> impl IntoResponse {
    let st2 = st.clone();
    let res = tokio::task::spawn_blocking(move || -> Result<(String, f64), String> {
        let mut api_key = req.api_key.trim().to_string();
        if api_key.is_empty() {
            if let Some(prev) = st2
                .store
                .get_meta("llm_config")
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str::<SavedLlmConfig>(&s).ok())
            {
                api_key = prev.api_key;
            }
        }
        let cfg = LlmExtractorConfig {
            base_url: req.base_url.trim().to_string(),
            model: req.model.trim().to_string(),
            api_key: (!api_key.is_empty()).then_some(api_key),
            timeout_secs: 15,
        };
        test_llm_connection(&cfg)
    })
    .await;
    match res {
        Ok(Ok((reply, ms))) => Json(json!({ "ok": true, "reply": reply, "latencyMs": ms })),
        Ok(Err(e)) => Json(json!({ "ok": false, "error": e })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn get_llm_config(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let cfg: SavedLlmConfig = tokio::task::spawn_blocking(move || {
        st2.store
            .get_meta("llm_config")
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    })
    .await
    .map_err(ApiError::internal)?;
    Ok(Json(json!({
        "enabled": cfg.enabled,
        "baseUrl": cfg.base_url,
        "model": cfg.model,
        "hasApiKey": !cfg.api_key.trim().is_empty(),
    })))
}

async fn save_llm_config(
    State(st): State<Arc<AppState>>,
    Json(mut req): Json<SavedLlmConfig>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        if req.api_key.trim().is_empty() {
            // 保留已保存的 apiKey（避免前端空值覆盖）
            if let Some(prev) = st2
                .store
                .get_meta("llm_config")
                .ok()
                .flatten()
                .and_then(|s| serde_json::from_str::<SavedLlmConfig>(&s).ok())
            {
                req.api_key = prev.api_key;
            }
        }
        let s = serde_json::to_string(&req)?;
        st2.store.set_meta("llm_config", &s)?;
        Ok(())
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "saved": true })))
}

fn file_contains_memoria(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path)
        .map(|s| s.contains("memoria") || s.contains("127.0.0.1:3721"))
        .unwrap_or(false)
}

async fn get_tools_status(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let port = st.port;
    let tools = tokio::task::spawn_blocking(move || {
        let home = dirs::home_dir().unwrap_or_default();

        let oc_dir = home.join(".local").join("share").join("opencode");
        let oc_cfg = home.join(".config").join("opencode").join("opencode.json");
        let oc_installed = oc_dir.is_dir() || oc_cfg.parent().map(|p| p.is_dir()).unwrap_or(false);
        let oc_connected = file_contains_memoria(&oc_cfg);
        let oc_count = count_sqlite_rows(&oc_dir.join("opencode.db"), "SELECT COUNT(*) FROM session WHERE parent_id IS NULL");

        let codex_dir = home.join(".codex");
        let codex_cfg = codex_dir.join("config.toml");
        let codex_installed = codex_dir.is_dir();
        let codex_connected = file_contains_memoria(&codex_cfg);
        let codex_count = count_sqlite_rows(
            &codex_dir.join("state_5.sqlite"),
            "SELECT COUNT(*) FROM threads WHERE id NOT IN (SELECT child_thread_id FROM thread_spawn_edges)",
        );

        let claude_dir = home.join(".claude");
        let claude_cfg = claude_dir.join("settings.json");
        let claude_installed = claude_dir.is_dir();
        let claude_connected = file_contains_memoria(&claude_cfg);

        let cac_dir = home.join(".cac");
        let cac_cfg = cac_dir.join("settings.json");
        let cac_installed = cac_dir.is_dir();
        let cac_connected = file_contains_memoria(&cac_cfg);

        let gemini_dir = home.join(".gemini");
        let gemini_cfg = gemini_dir.join("settings.json");
        let gemini_installed = gemini_dir.is_dir();
        let gemini_connected = file_contains_memoria(&gemini_cfg);

        let cursor_dir = home.join(".cursor");
        let cursor_cfg = cursor_dir.join("mcp.json");
        let cursor_installed = cursor_dir.is_dir();
        let cursor_connected = file_contains_memoria(&cursor_cfg);

        vec![
            json!({
                "id": "opencode",
                "name": "OpenCode",
                "installed": oc_installed,
                "connected": oc_connected,
                "configPath": oc_cfg.display().to_string(),
                "mode": if oc_count > 0 { format!("MCP 共享记忆 · 已发现 {oc_count} 个本地会话") } else { "MCP 共享记忆 + SQLite 历史扫描".into() },
                "canAutoConnect": true,
            }),
            json!({
                "id": "codex",
                "name": "ChatGPT / Codex 桌面端",
                "installed": codex_installed,
                "connected": codex_connected,
                "configPath": codex_cfg.display().to_string(),
                "mode": if codex_count > 0 { format!("MCP 共享记忆 · 已发现 {codex_count} 个本地对话") } else { "MCP 共享记忆 + SQLite 历史扫描".into() },
                "canAutoConnect": true,
            }),
            json!({
                "id": "claude",
                "name": "Claude Code",
                "installed": claude_installed,
                "connected": claude_connected,
                "configPath": claude_cfg.display().to_string(),
                "mode": "原生 Hook 自动注入 & 自动沉淀",
                "canAutoConnect": true,
            }),
            json!({
                "id": "codeagent",
                "name": "CodeAgentCLI (~/.cac)",
                "installed": cac_installed,
                "connected": cac_connected,
                "configPath": cac_cfg.display().to_string(),
                "mode": "原生 Hook 自动注入 & 自动沉淀",
                "canAutoConnect": true,
            }),
            json!({
                "id": "gemini",
                "name": "Gemini CLI",
                "installed": gemini_installed,
                "connected": gemini_connected,
                "configPath": gemini_cfg.display().to_string(),
                "mode": "原生 Hook + MCP 共享记忆",
                "canAutoConnect": true,
            }),
            json!({
                "id": "cursor",
                "name": "Cursor",
                "installed": cursor_installed,
                "connected": cursor_connected,
                "configPath": cursor_cfg.display().to_string(),
                "mode": "MCP Server + 透明 Proxy",
                "canAutoConnect": true,
            }),
        ]
    })
    .await
    .map_err(ApiError::internal)?;

    Ok(Json(json!({
        "proxyUrl": format!("http://127.0.0.1:{port}/proxy/v1"),
        "tools": tools,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectToolReq {
    tool_id: String,
}

async fn connect_tool(
    State(_st): State<Arc<AppState>>,
    Json(req): Json<ConnectToolReq>,
) -> Result<impl IntoResponse, ApiError> {
    let tool_id = req.tool_id.clone();
    let msg = tokio::task::spawn_blocking(move || -> anyhow::Result<String> {
        let home = dirs::home_dir().ok_or_else(|| anyhow::anyhow!("无法定位用户主目录"))?;
        let memoria_bin = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join(if cfg!(windows) { "memoria.exe" } else { "memoria" })))
            .filter(|p| p.is_file())
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "memoria".into());

        match tool_id.as_str() {
            "opencode" => {
                let path = home.join(".config").join("opencode").join("opencode.json");
                if let Some(p) = path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut val: serde_json::Value = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({}));
                let obj = val.as_object_mut().ok_or_else(|| anyhow::anyhow!("opencode.json 不是合法 JSON 对象"))?;
                let mcp = obj.entry("mcp").or_insert_with(|| json!({}));
                if let Some(m) = mcp.as_object_mut() {
                    m.insert(
                        "memoria".into(),
                        json!({
                            "type": "local",
                            "command": [memoria_bin, "mcp"],
                            "enabled": true
                        }),
                    );
                }
                std::fs::write(&path, serde_json::to_string_pretty(&val)?)?;
                Ok(format!("已将知微 MCP 写入 {}", path.display()))
            }
            "codex" => {
                let path = home.join(".codex").join("config.toml");
                if let Some(p) = path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let existing = std::fs::read_to_string(&path).unwrap_or_default();
                if !existing.contains("[mcp_servers.memoria]") {
                    let escaped = memoria_bin.replace('\\', "\\\\");
                    let block = format!(
                        "\n[mcp_servers.memoria]\ncommand = \"{escaped}\"\nargs = [\"mcp\"]\n"
                    );
                    std::fs::write(&path, format!("{existing}{block}"))?;
                }
                Ok(format!("已将知微 MCP 写入 {}", path.display()))
            }
            "claude" | "codeagent" => {
                let dir_name = if tool_id == "codeagent" { ".cac" } else { ".claude" };
                let path = home.join(dir_name).join("settings.json");
                if let Some(p) = path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut val: serde_json::Value = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({}));
                let obj = val.as_object_mut().ok_or_else(|| anyhow::anyhow!("settings.json 不是合法 JSON 对象"))?;
                let hooks = obj.entry("hooks").or_insert_with(|| json!({}));
                if let Some(h) = hooks.as_object_mut() {
                    let hook_cmd = if tool_id == "codeagent" {
                        format!("\"{memoria_bin}\" hook codeagent --hook-input stdin")
                    } else {
                        format!("\"{memoria_bin}\" hook claude-code")
                    };
                    for ev in ["UserPromptSubmit", "PostToolUse", "SessionStart"] {
                        let arr = h.entry(ev).or_insert_with(|| json!([]));
                        if let Some(list) = arr.as_array_mut() {
                            let target_cmd = format!("{hook_cmd} --event {ev}");
                            // 若之前写过旧版 `memoria hook --event ...`，原地刷新为规范子命令形式
                            let mut updated = false;
                            for entry in list.iter_mut() {
                                if entry.to_string().contains("memoria") {
                                    *entry = json!({
                                        "matcher": "*",
                                        "hooks": [{ "type": "command", "command": target_cmd }]
                                    });
                                    updated = true;
                                    break;
                                }
                            }
                            if !updated {
                                list.push(json!({
                                    "matcher": "*",
                                    "hooks": [{ "type": "command", "command": target_cmd }]
                                }));
                            }
                        }
                    }
                }
                std::fs::write(&path, serde_json::to_string_pretty(&val)?)?;
                Ok(format!("已写入知微原生 Hook 到 {}", path.display()))
            }
            "gemini" | "cursor" => {
                let path = if tool_id == "gemini" {
                    home.join(".gemini").join("settings.json")
                } else {
                    home.join(".cursor").join("mcp.json")
                };
                if let Some(p) = path.parent() {
                    std::fs::create_dir_all(p)?;
                }
                let mut val: serde_json::Value = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(|| json!({}));
                let obj = val.as_object_mut().ok_or_else(|| anyhow::anyhow!("配置文件不是合法 JSON 对象"))?;
                let servers = obj.entry("mcpServers").or_insert_with(|| json!({}));
                if let Some(m) = servers.as_object_mut() {
                    m.insert(
                        "memoria".into(),
                        json!({ "command": memoria_bin, "args": ["mcp"] }),
                    );
                }
                std::fs::write(&path, serde_json::to_string_pretty(&val)?)?;
                Ok(format!("已将知微 MCP 写入 {}", path.display()))
            }
            _ => anyhow::bail!("不支持的工具标识: {tool_id}"),
        }
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;

    Ok(Json(json!({ "connected": true, "message": msg })))
}

async fn get_recent_activity(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let mut mems = st2.store.list_memories(&st2.user_id, &MemoryFilter::default())?;
        mems.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let recent_memories: Vec<serde_json::Value> = mems
            .into_iter()
            .take(10)
            .map(|m| {
                json!({
                    "kind": if m.hit_count > 0 { "reused" } else { "saved" },
                    "id": m.id,
                    "title": m.title,
                    "repoId": m.scope.repo_id,
                    "memoryType": m.memory_type,
                    "hitCount": m.hit_count,
                    "updatedAt": m.updated_at,
                })
            })
            .collect();
        let sessions = st2.store.list_sessions(&st2.user_id, 10)?;
        Ok(json!({
            "recentMemories": recent_memories,
            "recentSessions": sessions,
        }))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(out))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ExportAgentsMdReq {
    repo_id: Option<String>,
}

async fn export_agents_md(
    State(st): State<Arc<AppState>>,
    Json(req): Json<ExportAgentsMdReq>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let mems = st2.store.list_memories(&st2.user_id, &MemoryFilter::default())?;
        let filtered: Vec<MemoryUnit> = mems
            .into_iter()
            .filter(|m| m.state != memoria_core::LifecycleState::Quarantined)
            .filter(|m| match req.repo_id.as_deref() {
                Some("PERSONAL") => m.scope.repo_id.is_none(),
                Some(r) if !r.is_empty() && r != "ALL" => {
                    m.scope.repo_id.as_deref() == Some(r) || m.scope.repo_id.is_none()
                }
                _ => true,
            })
            .collect();

        let scope_name = req
            .repo_id
            .as_deref()
            .filter(|s| !s.is_empty() && *s != "ALL")
            .unwrap_or("全局");
        let mut md = format!(
            "# Engineering Memory Rules（由 知微 · Memoria 自动生成）\n\n> 适用范围：{scope_name} · 共 {} 条有效经验\n\n",
            filtered.len()
        );
        for (i, m) in filtered.iter().enumerate() {
            md.push_str(&format!("## {}. {}\n", i + 1, m.title));
            if let Some(r) = &m.scope.repo_id {
                md.push_str(&format!("- **项目**：`{r}`\n"));
            }
            if !m.problem.trim().is_empty() {
                md.push_str(&format!("- **场景/问题**：{}\n", m.problem.trim()));
            }
            if let Some(rc) = &m.root_cause {
                if !rc.trim().is_empty() {
                    md.push_str(&format!("- **根因**：{}\n", rc.trim()));
                }
            }
            if !m.solution.trim().is_empty() {
                md.push_str(&format!("- **解法/规范**：{}\n", m.solution.trim()));
            }
            if let Some(ap) = &m.anti_pattern {
                if !ap.trim().is_empty() {
                    md.push_str(&format!("- **避坑提醒**：{}\n", ap.trim()));
                }
            }
            md.push('\n');
        }
        Ok(json!({
            "count": filtered.len(),
            "filename": "AGENTS.md",
            "markdown": md,
        }))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(out))
}

/// 强制对提取出的候选记忆执行本地 DLP 脱敏，防止对话中的明文密码/API Key/私钥落库。
fn sanitize_draft(draft: &mut MemoryDraft) {
    draft.title = sanitize(&draft.title).0;
    draft.problem = sanitize(&draft.problem).0;
    draft.solution = sanitize(&draft.solution).0;
    if let Some(rc) = draft.root_cause.take() {
        draft.root_cause = Some(sanitize(&rc).0);
    }
    if let Some(ap) = draft.anti_pattern.take() {
        draft.anti_pattern = Some(sanitize(&ap).0);
    }
}

/// 从本地路径提取规范的项目名（剥离 Windows `\\?\` 前缀，忽略 `Documents\Codex\...\new-chat` 等临时目录）。
fn infer_repo_from_cwd(raw_cwd: &str) -> Option<String> {
    let clean = raw_cwd
        .trim()
        .trim_start_matches(r"\\?\")
        .trim_end_matches(['\\', '/']);
    let low = clean.to_lowercase();
    if clean.is_empty()
        || low.contains(r"\documents\codex\")
        || low.contains(r"\documents\chatgpt\")
        || low.contains(r"\downloads\")
    {
        return None;
    }
    let name = std::path::Path::new(clean)
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "new-chat")?;
    Some(name.to_string())
}

fn count_sqlite_rows(db_path: &std::path::Path, sql: &str) -> i64 {
    if !db_path.is_file() {
        return 0;
    }
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    rusqlite::Connection::open_with_flags(db_path, flags)
        .ok()
        .and_then(|c| c.query_row(sql, [], |r| r.get::<_, i64>(0)).ok())
        .unwrap_or(0)
}

/// 只读扫描 ChatGPT / Codex 桌面端统一 SQLite 数据库：
/// `~/.codex/state_5.sqlite`（顶层线程元数据） + `~/.codex/thread_history_1.sqlite`（消息内容）。
fn read_codex_sqlite_threads(
    codex_dir: &std::path::Path,
    limit: usize,
) -> Vec<(String, String, String, String)> {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(st_conn) = rusqlite::Connection::open_with_flags(codex_dir.join("state_5.sqlite"), flags)
    else {
        return Vec::new();
    };
    let Ok(th_conn) =
        rusqlite::Connection::open_with_flags(codex_dir.join("thread_history_1.sqlite"), flags)
    else {
        return Vec::new();
    };

    let Ok(mut t_stmt) = st_conn.prepare(
        "SELECT id, title, cwd FROM threads
         WHERE id NOT IN (SELECT child_thread_id FROM thread_spawn_edges)
         ORDER BY updated_at DESC
         LIMIT ?1",
    ) else {
        return Vec::new();
    };
    let threads: Vec<(String, String, String)> = t_stmt
        .query_map([limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1).unwrap_or_default(),
                r.get::<_, String>(2).unwrap_or_default(),
            ))
        })
        .ok()
        .map(|it| it.flatten().collect())
        .unwrap_or_default();

    // 按时间顺序完整读取最多 250 条消息（含失败命令报错），保留长会话中段排障细节
    let Ok(mut all_stmt) = th_conn.prepare(
        "SELECT item_type, item_json FROM thread_items
         WHERE thread_id = ?1 AND item_type IN ('userMessage', 'agentMessage', 'commandExecution')
         ORDER BY created_at_ms ASC
         LIMIT 250",
    ) else {
        return Vec::new();
    };

    let parse_item = |itype: &str, ijson: &str| -> Option<String> {
        let v = serde_json::from_str::<serde_json::Value>(ijson).ok()?;
        if itype == "userMessage" {
            let txt = v
                .get("content")
                .and_then(|c| c.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.get("text").and_then(|t| t.as_str()))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .or_else(|| v.get("text").and_then(|t| t.as_str()).map(|s| s.to_string()))
                .unwrap_or_default();
            let t = txt.trim();
            if t.chars().count() < 6 {
                return None;
            }
            let snippet: String = t.chars().take(2000).collect();
            Some(format!("User: {snippet}"))
        } else if itype == "agentMessage" {
            let t = v.get("text").and_then(|t| t.as_str())?.trim();
            if t.chars().count() < 12 {
                return None;
            }
            let snippet: String = t.chars().take(2400).collect();
            Some(format!("Assistant: {snippet}"))
        } else if itype == "commandExecution" {
            let exit_code = v.get("exitCode").and_then(|c| c.as_i64()).unwrap_or(0);
            if exit_code == 0 {
                return None;
            }
            let out = v
                .get("aggregatedOutput")
                .or_else(|| v.get("output"))
                .and_then(|o| o.as_str())
                .unwrap_or("")
                .trim();
            if out.chars().count() < 12 {
                return None;
            }
            let snippet: String = out.chars().take(600).collect();
            Some(format!("[ToolError]: {snippet}"))
        } else {
            None
        }
    };

    let mut out = Vec::new();
    for (tid, title, cwd) in threads {
        let mut turns = Vec::new();
        if let Ok(rows) = all_stmt.query_map([&tid], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (it, ij) in rows.flatten() {
                if let Some(t) = parse_item(&it, &ij) {
                    if turns.last() != Some(&t) {
                        turns.push(t);
                    }
                }
            }
        }
        if turns.len() >= 2 {
            out.push((tid, title, cwd, turns.join("\n")));
        }
    }
    out
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ImportExportReq {
    filename: Option<String>,
    content: String,
    #[serde(default)]
    commit: bool,
    #[serde(default = "default_export_limit")]
    max_conversations: usize,
}

fn default_export_limit() -> usize {
    40
}

/// 批量导入云端导出文件：支持 ChatGPT `conversations.json`、Claude.ai `conversations.json`、
/// Google Takeout Gemini `MyActivity.json` 以及任意 `.jsonl` / `.md`。
async fn import_export_file(
    State(st): State<Arc<AppState>>,
    Json(req): Json<ImportExportReq>,
) -> Result<impl IntoResponse, ApiError> {
    if req.content.trim().is_empty() {
        return Err(ApiError::bad("导入文件内容不能为空"));
    }
    let st2 = st.clone();
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<serde_json::Value> {
        let existing = st2.store.list_memories(&st2.user_id, &MemoryFilter::default())?;
        let active_llm = load_active_llm_config(&st2.store);
        let limit = req.max_conversations.clamp(1, 100);
        let conversations = parse_cloud_export(&req.content, limit);
        let source_label = req
            .filename
            .as_deref()
            .map(|f| {
                let low = f.to_lowercase();
                if low.contains("gemini") || low.contains("myactivity") {
                    "Gemini 导出"
                } else if low.contains("claude") {
                    "Claude 导出"
                } else {
                    "ChatGPT / 云端导出"
                }
            })
            .unwrap_or("云端导出");

        let mut proposals_all = Vec::new();
        let mut created_all = Vec::new();
        let scanned = conversations.len();

        for (sid, title, transcript) in conversations {
            let (events, mut proposals) = distill_transcript_with_optional_llm(
                &transcript,
                &st2.user_id,
                &sid,
                None,
                &existing,
                active_llm.as_ref(),
            );
            let is_single = proposals.len() == 1;
            for p in &mut proposals {
                sanitize_draft(&mut p.draft);
                if is_single
                    && !title.is_empty()
                    && !p.draft.tags.iter().any(|t| t == "atomic" || t == "llm-distilled")
                {
                    let (stitle, _) = sanitize(&title);
                    p.draft.title = format!("{source_label} · {}", stitle.chars().take(42).collect::<String>());
                }
            }
            if req.commit {
                for ev in &events {
                    let _ = st2.store.insert_event(ev);
                }
                for p in &proposals {
                    if p.operation == DistillOp::Add {
                        if let Ok(unit) = p.draft.clone().into_unit(&st2.user_id) {
                            if st2.store.find_by_content_hash(&st2.user_id, &unit.content_hash)?.is_none() {
                                st2.store.upsert_memory(&unit)?;
                                maybe_index_vector(&st2, &unit);
                                created_all.push(unit);
                            }
                        }
                    }
                }
            }
            for p in proposals {
                proposals_all.push(json!({
                    "source": source_label,
                    "sessionId": sid,
                    "title": title,
                    "proposal": p,
                }));
            }
        }
        Ok(json!({
            "scannedConversations": scanned,
            "proposalCount": proposals_all.len(),
            "createdCount": created_all.len(),
            "proposals": proposals_all,
            "createdMemories": created_all,
        }))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(out))
}

/// 解析 ChatGPT `conversations.json` / Claude.ai `conversations.json` / Google Takeout Gemini `MyActivity.json`。
fn parse_cloud_export(raw: &str, limit: usize) -> Vec<(String, String, String)> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        // 非 JSON 数组，按单段文本/JSONL 处理
        return vec![(
            format!("export-{}", &new_id()[..8]),
            String::new(),
            raw.to_string(),
        )];
    };
    let Some(arr) = val.as_array() else {
        return vec![(
            format!("export-{}", &new_id()[..8]),
            String::new(),
            raw.to_string(),
        )];
    };

    let mut out = Vec::new();
    for (idx, item) in arr.iter().enumerate() {
        if out.len() >= limit {
            break;
        }
        // 1) ChatGPT conversations.json: { title, mapping: { id: { message: { author: {role}, content: {parts: [...]} } } } }
        if let Some(mapping) = item.get("mapping").and_then(|m| m.as_object()) {
            let title = item.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string();
            let sid = item
                .get("id")
                .and_then(|t| t.as_str())
                .map(|s| format!("cgpt-{}", &s[..s.len().min(10)]))
                .unwrap_or_else(|| format!("cgpt-{idx}"));
            let mut msgs: Vec<(f64, String, String)> = Vec::new();
            for node in mapping.values() {
                let Some(msg) = node.get("message") else { continue };
                let role = msg.pointer("/author/role").and_then(|r| r.as_str()).unwrap_or("");
                if role != "user" && role != "assistant" {
                    continue;
                }
                let text = msg
                    .pointer("/content/parts")
                    .and_then(|p| p.as_array())
                    .map(|parts| {
                        parts
                            .iter()
                            .filter_map(|x| x.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default();
                let t = text.trim();
                if t.chars().count() < 6 {
                    continue;
                }
                let ts = msg.get("create_time").and_then(|c| c.as_f64()).unwrap_or(0.0);
                msgs.push((ts, role.to_string(), t.chars().take(1500).collect()));
            }
            msgs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            if msgs.len() >= 2 {
                let turns: Vec<String> = msgs
                    .into_iter()
                    .map(|(_, role, txt)| {
                        if role == "user" {
                            format!("User: {txt}")
                        } else {
                            format!("Assistant: {txt}")
                        }
                    })
                    .collect();
                out.push((sid, title, turns.join("\n")));
            }
            continue;
        }

        // 2) Claude.ai conversations.json: { uuid, name, chat_messages: [{ sender, text }] }
        if let Some(chat_msgs) = item.get("chat_messages").and_then(|m| m.as_array()) {
            let title = item.get("name").and_then(|t| t.as_str()).unwrap_or("").to_string();
            let sid = item
                .get("uuid")
                .and_then(|t| t.as_str())
                .map(|s| format!("claude-{}", &s[..s.len().min(10)]))
                .unwrap_or_else(|| format!("claude-{idx}"));
            let mut turns = Vec::new();
            for m in chat_msgs {
                let sender = m.get("sender").and_then(|s| s.as_str()).unwrap_or("");
                let txt = m.get("text").and_then(|t| t.as_str()).unwrap_or("").trim();
                if txt.chars().count() < 6 {
                    continue;
                }
                let sn: String = txt.chars().take(1500).collect();
                if sender == "human" {
                    turns.push(format!("User: {sn}"));
                } else if sender == "assistant" {
                    turns.push(format!("Assistant: {sn}"));
                }
            }
            if turns.len() >= 2 {
                out.push((sid, title, turns.join("\n")));
            }
            continue;
        }

        // 3) Google Takeout Gemini MyActivity.json: { title: "Prompted ...", safeHtmlItem: [{html: "..."}] }
        if let Some(title) = item.get("title").and_then(|t| t.as_str()) {
            if let Some(prompt) = title.strip_prefix("Prompted ") {
                let ans = item
                    .get("safeHtmlItem")
                    .and_then(|a| a.as_array())
                    .and_then(|a| a.first())
                    .and_then(|x| x.get("html"))
                    .and_then(|h| h.as_str())
                    .unwrap_or("");
                if !ans.is_empty() {
                    let plain_ans = strip_simple_html(ans);
                    let sid = format!("gemini-{idx}");
                    let short_t: String = prompt.chars().take(40).collect();
                    out.push((
                        sid,
                        short_t,
                        format!("User: {}\nAssistant: {}", prompt.chars().take(1000).collect::<String>(), plain_ans.chars().take(1800).collect::<String>()),
                    ));
                }
            }
        }
    }
    out
}

fn strip_simple_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

// ============================================================================
// 后台流式扫描任务（支持首次安装慢扫 + LLM 实时进度 + 随时停止）& 单条 AI 精炼重写
// ============================================================================

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct StartScanJobReq {
    source: Option<String>,
    /// `0` 表示全量历史（单次最高 2000 个会话），正数表示扫描最近 N 个会话
    max_sessions: Option<usize>,
    /// 默认 `true`：跳过内容未变且已由同等/更强引擎深扫过的会话；开启 LLM 后会自动补扫之前仅用规则扫过的会话
    incremental: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ResetCheckpointsReq {
    #[serde(default)]
    only_rule: bool,
}

async fn get_scan_checkpoints(State(st): State<Arc<AppState>>) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let stats = tokio::task::spawn_blocking(move || st2.store.scan_checkpoint_stats())
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok(Json(stats))
}

async fn reset_scan_checkpoints(
    State(st): State<Arc<AppState>>,
    Json(req): Json<ResetCheckpointsReq>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let (cleared, stats) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let n = st2.store.clear_scan_checkpoints(req.only_rule)?;
        let stats = st2.store.scan_checkpoint_stats()?;
        Ok((n, stats))
    })
    .await
    .map_err(ApiError::internal)?
    .map_err(ApiError::internal)?;
    Ok(Json(json!({ "cleared": cleared, "stats": stats })))
}

async fn get_scan_job(State(st): State<Arc<AppState>>) -> impl IntoResponse {
    let snap = st.scan_job.lock().map(|g| g.clone()).unwrap_or_default();
    Json(snap)
}

async fn cancel_scan_job(State(st): State<Arc<AppState>>) -> impl IntoResponse {
    if let Ok(mut g) = st.scan_job.lock() {
        g.cancelled = true;
        push_scan_log(&mut g, "warn", "系统", "收到中止指令，正在安全结束当前会话...");
    }
    Json(json!({ "cancelled": true }))
}

async fn start_scan_job(
    State(st): State<Arc<AppState>>,
    Json(req): Json<StartScanJobReq>,
) -> Result<impl IntoResponse, ApiError> {
    {
        let g = st
            .scan_job
            .lock()
            .map_err(|_| ApiError::internal(anyhow::anyhow!("lock")))?;
        if g.running {
            return Ok((StatusCode::ACCEPTED, Json(g.clone())));
        }
    }
    let source = req.source.unwrap_or_else(|| "all".into());
    let raw_max = req.max_sessions.unwrap_or(60);
    let max_sessions = if raw_max == 0 {
        2000
    } else {
        raw_max.clamp(1, 2000)
    };
    let incremental = req.incremental.unwrap_or(true);
    let st2 = st.clone();

    let (active_llm_preview, cp_stats_init) = {
        let st_c = st.clone();
        tokio::task::spawn_blocking(move || {
            (
                load_active_llm_config(&st_c.store),
                st_c.store.scan_checkpoint_stats().unwrap_or_default(),
            )
        })
        .await
        .unwrap_or((None, ScanCheckpointStats::default()))
    };
    let engine_label = active_llm_preview
        .as_ref()
        .map(|c| format!("LLM 深度精读 ({})", c.model))
        .unwrap_or_else(|| "离线原子规则引擎".into());

    if let Ok(mut g) = st.scan_job.lock() {
        *g = ScanJobState {
            running: true,
            cancelled: false,
            engine: engine_label.clone(),
            total: 0,
            processed: 0,
            skipped_cached: 0,
            chunk_current: 0,
            chunk_total: 0,
            current_label: "正在收集本机会话列表...".into(),
            llm_hits: 0,
            rule_hits: 0,
            llm_errors: 0,
            last_llm_error: None,
            logs: Vec::new(),
            checkpoint_stats: cp_stats_init,
            proposals: Vec::new(),
        };
        push_scan_log(
            &mut g,
            "info",
            "系统",
            format!(
                "启动扫描（引擎：{}，上限：{}，增量续扫：{}）",
                engine_label,
                if raw_max == 0 { "全部历史".to_string() } else { format!("{max_sessions} 会话") },
                if incremental { "开启" } else { "关闭/全重扫" }
            ),
        );
    }

    tokio::task::spawn_blocking(move || {
        let home = dirs::home_dir().unwrap_or_default();
        let existing = st2
            .store
            .list_memories(&st2.user_id, &MemoryFilter::default())
            .unwrap_or_default();
        let active_llm = load_active_llm_config(&st2.store);

        let mut queue: Vec<(String, String, String, Option<String>, String)> = Vec::new();
        let per_jsonl_limit = if source == "all" {
            (max_sessions / 3).clamp(15, 200)
        } else {
            max_sessions.min(500)
        };

        let mut roots = Vec::new();
        if source == "all" || source == "claude" {
            roots.push(("Claude Code", home.join(".claude").join("projects"), false));
        }
        if source == "all" || source == "codeagent" {
            roots.push(("CodeAgentCLI", home.join(".cac").join("projects"), false));
        }
        if (source == "all" || source == "codex" || source == "chatgpt")
            && !home.join(".codex").join("state_5.sqlite").is_file()
        {
            roots.push(("Codex CLI", home.join(".codex").join("sessions"), false));
        }
        if source == "all" || source == "antigravity" {
            roots.push(("Antigravity", home.join(".gemini").join("antigravity").join("brain"), true));
        }
        for (label, root, only_tr) in roots {
            if !root.is_dir() {
                continue;
            }
            for path in walk_local_jsonl(&root, per_jsonl_limit, only_tr) {
                let content = read_jsonl_capped(&path, 6 * 1024 * 1024, 128 * 1024);
                if content.trim().is_empty() {
                    continue;
                }
                let sid = if only_tr {
                    path.ancestors()
                        .nth(3)
                        .and_then(|p| p.file_name())
                        .and_then(|s| s.to_str())
                        .map(|s| format!("ag-{}", &s[..s.len().min(12)]))
                        .unwrap_or_else(|| format!("scan-{}", &new_id()[..8]))
                } else {
                    path.file_stem()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| format!("scan-{}", &new_id()[..8]))
                };
                queue.push((label.into(), sid.clone(), sid, None, content));
            }
        }

        if source == "all" || source == "opencode" {
            let oc_db = home.join(".local").join("share").join("opencode").join("opencode.db");
            if oc_db.is_file() {
                let lim = if source == "opencode" { max_sessions } else { (max_sessions / 2).max(20) };
                for (sid, title, dir, transcript) in read_opencode_sessions(&oc_db, lim) {
                    let repo = std::path::Path::new(&dir)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .filter(|s| !s.is_empty())
                        .map(|s| s.to_string());
                    queue.push(("OpenCode".into(), sid, title, repo, transcript));
                }
            }
        }

        if source == "all" || source == "codex" || source == "chatgpt" {
            let codex_dir = home.join(".codex");
            if codex_dir.join("state_5.sqlite").is_file()
                && codex_dir.join("thread_history_1.sqlite").is_file()
            {
                let lim = if source == "codex" || source == "chatgpt" {
                    max_sessions
                } else {
                    (max_sessions / 2).max(20)
                };
                for (tid, title, cwd, transcript) in read_codex_sqlite_threads(&codex_dir, lim) {
                    let repo = infer_repo_from_cwd(&cwd);
                    queue.push(("ChatGPT / Codex".into(), tid, title, repo, transcript));
                }
            }
        }

        queue.truncate(max_sessions);
        let total = queue.len();
        if let Ok(mut g) = st2.scan_job.lock() {
            g.total = total;
            push_scan_log(&mut g, "info", "系统", format!("共收集到 {total} 个候选会话，开始逐一深度分析"));
        }

        for (idx, (src_label, sid, title, repo_opt, raw)) in queue.into_iter().enumerate() {
            if st2.scan_job.lock().map(|g| g.cancelled).unwrap_or(true) {
                break;
            }
            let display_title = title.lines().next().unwrap_or(&sid).trim();
            let short_disp: String = display_title.chars().take(34).collect();
            let sess_tag = format!("[{src_label}] {short_disp}");
            let raw_hash = content_hash(&raw)[..16].to_string();

            // 增量断点续扫：内容未变且已由同等或更强引擎（LLM）深扫过则直接跳过
            if incremental {
                if let Ok(Some(cp)) = st2.store.get_scan_checkpoint(&src_label, &sid) {
                    let engine_ok = active_llm.is_none() || cp.engine == "llm";
                    if cp.content_hash == raw_hash && engine_ok {
                        if let Ok(mut g) = st2.scan_job.lock() {
                            g.skipped_cached += 1;
                            g.processed = idx + 1;
                            g.current_label = format!("跳过已深扫：{sess_tag}");
                            push_scan_log(
                                &mut g,
                                "skip",
                                &sess_tag,
                                format!("内容未变且已由 {} 深扫过（历史产出 {} 条），跳过", cp.engine, cp.proposal_count),
                            );
                        }
                        continue;
                    }
                }
            }

            let raw_chars = raw.chars().count();
            if let Ok(mut g) = st2.scan_job.lock() {
                g.current_label = format!("{sess_tag}（{raw_chars} 字）");
                g.chunk_current = 0;
                g.chunk_total = 0;
                push_scan_log(&mut g, "info", &sess_tag, format!("开始精读（原始 {raw_chars} 字）"));
            }

            let st_cb = st2.clone();
            let sess_tag_cb = sess_tag.clone();
            let mut outcome = distill_transcript_deep(
                &raw,
                &st2.user_id,
                &sid,
                repo_opt.as_deref(),
                &existing,
                active_llm.as_ref(),
                |c_idx, c_tot, msg| {
                    if let Ok(mut g) = st_cb.scan_job.lock() {
                        g.chunk_current = c_idx;
                        g.chunk_total = c_tot;
                        g.current_label = format!("{sess_tag_cb} · {msg}");
                        push_scan_log(&mut g, "info", &sess_tag_cb, msg.to_string());
                    }
                },
            );

            let is_single_non_atomic = outcome.proposals.len() == 1
                && !outcome.proposals[0]
                    .draft
                    .tags
                    .iter()
                    .any(|t| t == "atomic" || t == "llm-distilled");
            for p in &mut outcome.proposals {
                sanitize_draft(&mut p.draft);
                if is_single_non_atomic
                    && display_title.chars().count() >= 6
                    && !display_title.starts_with("测试")
                {
                    let (san_t, _) = sanitize(&short_disp);
                    p.draft.title = format!("{src_label} · {san_t}");
                }
            }

            let valid_count = outcome
                .proposals
                .iter()
                .filter(|p| p.operation != DistillOp::Noop)
                .count();

            // 仅在未发生全段 LLM 失败时记录断点（避免网络波动误标为已深扫）
            let llm_all_failed = active_llm.is_some() && !outcome.used_llm && outcome.llm_error.is_some();
            if !llm_all_failed {
                let _ = st2.store.upsert_scan_checkpoint(&ScanCheckpoint {
                    source: src_label.clone(),
                    session_id: sid.clone(),
                    content_hash: raw_hash,
                    engine: if outcome.used_llm { "llm".into() } else { "rule".into() },
                    proposal_count: valid_count as i64,
                    scanned_at: Utc::now().to_rfc3339(),
                });
            }
            let fresh_cp_stats = st2.store.scan_checkpoint_stats().unwrap_or_default();

            if let Ok(mut g) = st2.scan_job.lock() {
                g.processed = idx + 1;
                g.checkpoint_stats = fresh_cp_stats;
                if let Some(err) = outcome.llm_error.clone() {
                    g.llm_errors += 1;
                    g.last_llm_error = Some(err.clone());
                    push_scan_log(&mut g, "warn", &sess_tag, format!("LLM 调用异常：{err}"));
                }
                let mut titles_here = Vec::new();
                for p in outcome.proposals {
                    if p.operation == DistillOp::Noop {
                        continue;
                    }
                    titles_here.push(p.draft.title.clone());
                    if outcome.used_llm {
                        g.llm_hits += 1;
                    } else {
                        g.rule_hits += 1;
                    }
                    g.proposals.push(json!({
                        "source": src_label,
                        "sessionId": sid,
                        "usedLlm": outcome.used_llm,
                        "proposal": p,
                    }));
                }
                if !titles_here.is_empty() {
                    push_scan_log(
                        &mut g,
                        "hit",
                        &sess_tag,
                        format!(
                            "{} 提炼 {} 条（共精读 {} 段）：{}",
                            if outcome.used_llm { "✨ LLM" } else { "规则" },
                            titles_here.len(),
                            outcome.chunks_analyzed,
                            titles_here.join(" / ")
                        ),
                    );
                } else if let Some(reason) = outcome.skipped_reason {
                    push_scan_log(&mut g, "skip", &sess_tag, format!("跳过：{reason}"));
                } else {
                    push_scan_log(
                        &mut g,
                        "info",
                        &sess_tag,
                        format!("精读 {} 段（{} 字）完毕，无新增高复用记忆", outcome.chunks_analyzed, outcome.total_chars),
                    );
                }
            }
        }

        if let Ok(mut g) = st2.scan_job.lock() {
            g.running = false;
            g.chunk_current = 0;
            g.chunk_total = 0;
            g.current_label = if g.cancelled {
                "已手动停止扫描".into()
            } else {
                format!(
                    "扫描完成（检查 {}/{} 个会话，跳过已深扫 {} 个，提炼 {} 条）",
                    g.processed,
                    g.total,
                    g.skipped_cached,
                    g.proposals.len()
                )
            };
            let summary = g.current_label.clone();
            push_scan_log(&mut g, "info", "系统", summary);
        }
    });

    let snap = st.scan_job.lock().map(|g| g.clone()).unwrap_or_default();
    Ok((StatusCode::ACCEPTED, Json(snap)))
}

/// 一键用已配置的精炼大模型重写一条已有记忆（去噪、去重、提纯）并递增版本重算向量。
async fn refine_local_memory(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let st2 = st.clone();
    let updated = tokio::task::spawn_blocking(move || -> Result<MemoryUnit, ApiError> {
        let cfg = load_active_llm_config(&st2.store).ok_or_else(|| {
            ApiError::bad("尚未开启精炼大模型：请先到「系统设置 → 精炼大模型」配置并打开开关")
        })?;
        let Some(mut orig) = st2
            .store
            .get_memory(&st2.user_id, &id)
            .map_err(ApiError::internal)?
        else {
            return Err(ApiError::not_found("记忆不存在"));
        };
        let refined = refine_memory_with_llm(&cfg, &orig).map_err(ApiError::bad)?;
        let mut tags = orig.tags.clone();
        if !tags.iter().any(|t| t == "llm-distilled") {
            tags.push("llm-distilled".into());
        }
        let patch = MemoryPatch {
            title: (!refined.title.trim().is_empty()).then(|| sanitize(refined.title.trim()).0),
            problem: (!refined.problem.trim().is_empty()).then(|| sanitize(refined.problem.trim()).0),
            root_cause: refined
                .root_cause
                .map(|s| sanitize(s.trim()).0)
                .filter(|s| !s.is_empty()),
            solution: (!refined.solution.trim().is_empty())
                .then(|| sanitize(refined.solution.trim()).0),
            anti_pattern: refined
                .anti_pattern
                .map(|s| sanitize(s.trim()).0)
                .filter(|s| !s.is_empty()),
            tags: Some(tags),
            ..Default::default()
        };
        orig.apply_patch(patch).map_err(|e| ApiError::bad(e.to_string()))?;
        st2.store.upsert_memory(&orig).map_err(ApiError::internal)?;
        maybe_index_vector(&st2, &orig);
        Ok(orig)
    })
    .await
    .map_err(ApiError::internal)??;
    Ok(Json(updated))
}
