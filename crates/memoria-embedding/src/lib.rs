//! # memoria-embedding
//!
//! - [`EmbeddingProvider`]：可插拔向量模型抽象（本地 / 服务端）；
//! - [`HashingEmbedder`]：零依赖的 Feature-Hashing 轻量向量，保证无模型时 Dense 通道可用；
//! - [`EmbeddingWorker`]：懒加载、单并发、空闲卸载、调用统计（个人电脑资源控制）。
//!
//! FastEmbed-rs / ONNX Runtime（BGE-small-zh 等）作为可选 Provider 接入，
//! 不同 `model_id` 的向量处于独立命名空间，禁止混合排序。

pub mod providers;

pub use providers::{onnx_dir_ready, HttpReranker, OpenAiCompatibleEmbedder, OpenAiEmbedConfig, Reranker};
#[cfg(feature = "fastembed")]
pub use providers::FastEmbedLocalProvider;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use memoria_core::text::tokenize_for_index;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EmbeddingError {
    #[error("embedding provider unavailable: {0}")]
    Unavailable(String),
    #[error("embedding failed: {0}")]
    Failed(String),
}

/// 模型版本元数据（设计文档 9.4）。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub model_id: String,
    pub model_version: String,
    pub model_artifact_hash: String,
    pub dimension: usize,
    pub tokenizer_version: String,
    pub normalization: String,
    pub distance_metric: String,
    pub preprocessing_version: String,
}

impl ModelInfo {
    /// 向量索引命名空间：不同模型版本必须隔离。
    pub fn namespace(&self) -> String {
        format!("{}@{}#{}", self.model_id, self.model_version, self.preprocessing_version)
    }
}

pub trait EmbeddingProvider: Send + Sync {
    fn info(&self) -> &ModelInfo;
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbeddingError>;
}

/// Feature-Hashing 向量：对分词结果做带符号哈希投影并 L2 归一化。
pub struct HashingEmbedder {
    info: ModelInfo,
}

impl HashingEmbedder {
    pub fn new(dimension: usize) -> Self {
        Self {
            info: ModelInfo {
                model_id: format!("memoria-hash-{dimension}"),
                model_version: "1".into(),
                model_artifact_hash: "builtin".into(),
                dimension,
                tokenizer_version: "memoria-text-v1".into(),
                normalization: "l2".into(),
                distance_metric: "cosine".into(),
                preprocessing_version: "1".into(),
            },
        }
    }

    fn embed_one(&self, text: &str) -> Vec<f32> {
        let dim = self.info.dimension;
        let mut v = vec![0f32; dim];
        for tok in tokenize_for_index(text) {
            let h = fnv1a(tok.as_bytes());
            let idx = (h % dim as u64) as usize;
            let sign = if (h >> 63) & 1 == 0 { 1.0 } else { -1.0 };
            // 多字符 token 携带更多语义
            let w = if tok.chars().count() >= 2 { 1.0 } else { 0.5 };
            v[idx] += sign * w;
        }
        l2_normalize(&mut v);
        v
    }
}

impl EmbeddingProvider for HashingEmbedder {
    fn info(&self) -> &ModelInfo {
        &self.info
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        Ok(texts.iter().map(|t| self.embed_one(t)).collect())
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub fn l2_normalize(v: &mut [f32]) {
    let n: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        for x in v.iter_mut() {
            *x /= n;
        }
    }
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0f32;
    let mut na = 0f32;
    let mut nb = 0f32;
    for i in 0..a.len() {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

pub fn vec_to_bytes(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

pub fn bytes_to_vec(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// 运行模式（设计文档 9.3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RunMode {
    /// FTS5 + BM25 + Exact，无向量
    Lite,
    /// BM25 + 本地轻量 Embedding（默认）
    Standard,
    /// Embedding + Reranker
    Enhanced,
}

/// 可持久化、可在管理页面热切换的 Embedding 配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingConfig {
    /// `"builtin"`（零依赖哈希）| `"local-http"`（本机 Ollama/llama.cpp/vLLM）| `"onnx"`（预装离线 ONNX 小模型）
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// `local-http` 时的服务地址，例如 `http://127.0.0.1:11434/v1`
    #[serde(default)]
    pub base_url: Option<String>,
    /// 模型名，例如 `bge-small-zh-v1.5` / `bge-m3` / `nomic-embed-text`
    #[serde(default)]
    pub model: Option<String>,
    /// `onnx` 时的本地预装模型目录，例如 `./models/bge-small-zh-v1.5`
    #[serde(default)]
    pub model_dir: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default = "default_dim")]
    pub dimension: usize,
    #[serde(default = "default_idle")]
    pub idle_unload_secs: u64,
}

fn default_provider() -> String {
    "builtin".into()
}
fn default_true() -> bool {
    true
}
fn default_dim() -> usize {
    256
}
fn default_idle() -> u64 {
    600
}

impl Default for EmbeddingConfig {
    fn default() -> Self {
        Self {
            provider: "builtin".into(),
            enabled: true,
            base_url: None,
            model: None,
            model_dir: None,
            api_key: None,
            dimension: 256,
            idle_unload_secs: 600,
        }
    }
}

impl EmbeddingConfig {
    /// 返回脱敏后的配置（供管理页面回显，不回传明文 api_key）。
    pub fn redacted(&self) -> Self {
        let mut c = self.clone();
        if c.api_key.as_deref().map(|k| !k.is_empty()).unwrap_or(false) {
            c.api_key = Some("********".into());
        }
        c
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerStatus {
    pub mode: RunMode,
    pub enabled: bool,
    pub loaded: bool,
    pub onnx_compiled: bool,
    pub model_dir_ready: bool,
    pub config: EmbeddingConfig,
    pub model: Option<ModelInfo>,
    pub namespace: Option<String>,
    pub total_calls: u64,
    pub total_texts: u64,
    pub last_latency_ms: Option<f64>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub idle_unload_secs: u64,
    pub max_threads: usize,
    pub max_concurrency: usize,
    pub last_error: Option<String>,
}

type Factory = Box<dyn Fn() -> Result<Arc<dyn EmbeddingProvider>, EmbeddingError> + Send + Sync>;

struct WorkerState {
    config: EmbeddingConfig,
    info: ModelInfo,
    factory: Factory,
    provider: Option<Arc<dyn EmbeddingProvider>>,
    last_used: Option<Instant>,
    last_used_at: Option<DateTime<Utc>>,
    total_calls: u64,
    total_texts: u64,
    last_latency_ms: Option<f64>,
    last_error: Option<String>,
    idle_unload: Duration,
}

fn build_factory(cfg: &EmbeddingConfig) -> (ModelInfo, Factory) {
    match cfg.provider.to_ascii_lowercase().as_str() {
        "local-http" | "openai" | "ollama" => {
            let ocfg = OpenAiEmbedConfig {
                base_url: cfg
                    .base_url
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "http://127.0.0.1:11434/v1".into()),
                model: cfg
                    .model
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| "bge-m3".into()),
                api_key: cfg.api_key.clone(),
                dimension: cfg.dimension.max(64),
                timeout_secs: 15,
            };
            let info = OpenAiCompatibleEmbedder::new(ocfg.clone()).info().clone();
            let f: Factory = Box::new(move || {
                Ok(Arc::new(OpenAiCompatibleEmbedder::new(ocfg.clone())) as Arc<dyn EmbeddingProvider>)
            });
            (info, f)
        }
        "onnx" | "fastembed" => {
            let model_name = cfg
                .model
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "bge-small-zh-v1.5".into());
            let dim = if cfg.dimension == 256 { 512 } else { cfg.dimension.max(64) };
            let dir = cfg
                .model_dir
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "./models/bge-small-zh-v1.5".into());
            let info = ModelInfo {
                model_id: format!("onnx:{model_name}"),
                model_version: "local".into(),
                model_artifact_hash: "offline-onnx".into(),
                dimension: dim,
                tokenizer_version: "hf-tokenizer".into(),
                normalization: "l2".into(),
                distance_metric: "cosine".into(),
                preprocessing_version: "1".into(),
            };
            #[cfg(feature = "fastembed")]
            let f: Factory = Box::new(move || {
                let p = std::path::Path::new(&dir);
                if onnx_dir_ready(p) {
                    Ok(Arc::new(FastEmbedLocalProvider::from_local_dir(p, &model_name, dim)?)
                        as Arc<dyn EmbeddingProvider>)
                } else {
                    Err(EmbeddingError::Unavailable(format!(
                        "离线模型目录 {} 未就绪（缺少 model.onnx 或 tokenizer.json），请先运行 scripts/fetch-local-model.ps1",
                        p.display()
                    )))
                }
            });
            #[cfg(not(feature = "fastembed"))]
            let f: Factory = Box::new(move || {
                let _ = (&dir, &model_name, dim);
                Err(EmbeddingError::Unavailable(
                    "当前二进制未开启 fastembed 特性。请使用 `cargo build --features memoria-embedding/fastembed` 编译，或在页面切换到本机 Ollama (local-http) / 内置向量 (builtin)。".into(),
                ))
            });
            (info, f)
        }
        _ => {
            let dim = cfg.dimension.clamp(64, 1024);
            let info = HashingEmbedder::new(dim).info().clone();
            let f: Factory = Box::new(move || {
                Ok(Arc::new(HashingEmbedder::new(dim)) as Arc<dyn EmbeddingProvider>)
            });
            (info, f)
        }
    }
}

/// 懒加载、单并发、支持热切换的 Embedding Worker。
pub struct EmbeddingWorker {
    state: Mutex<WorkerState>,
}

impl EmbeddingWorker {
    pub fn from_config(cfg: EmbeddingConfig) -> Self {
        let idle = Duration::from_secs(cfg.idle_unload_secs.max(30));
        let (info, factory) = build_factory(&cfg);
        Self {
            state: Mutex::new(WorkerState {
                config: cfg,
                info,
                factory,
                provider: None,
                last_used: None,
                last_used_at: None,
                total_calls: 0,
                total_texts: 0,
                last_latency_ms: None,
                last_error: None,
                idle_unload: idle,
            }),
        }
    }

    /// 默认：内置 Hashing Embedder（256 维）。
    pub fn builtin(enabled: bool) -> Self {
        Self::from_config(EmbeddingConfig {
            enabled,
            ..Default::default()
        })
    }

    /// 使用 OpenAI 兼容远程/本机 Embedding 服务（Ollama / llama.cpp / vLLM / OpenAI）。
    pub fn openai_compatible(cfg: OpenAiEmbedConfig, enabled: bool) -> Self {
        Self::from_config(EmbeddingConfig {
            provider: "local-http".into(),
            enabled,
            base_url: Some(cfg.base_url),
            model: Some(cfg.model),
            model_dir: None,
            api_key: cfg.api_key,
            dimension: cfg.dimension,
            idle_unload_secs: 600,
        })
    }

    /// 运行时热切换配置（管理页面保存后立即生效，无需重启 Daemon）。
    pub fn reconfigure(&self, mut cfg: EmbeddingConfig) -> WorkerStatus {
        let mut s = self.state.lock().expect("worker state");
        // 若前端回传脱敏占位符，保留原有密钥
        if cfg.api_key.as_deref() == Some("********") {
            cfg.api_key = s.config.api_key.clone();
        }
        let (info, factory) = build_factory(&cfg);
        s.idle_unload = Duration::from_secs(cfg.idle_unload_secs.max(30));
        s.config = cfg;
        s.info = info;
        s.factory = factory;
        s.provider = None;
        s.last_error = None;
        drop(s);
        self.status()
    }

    pub fn info(&self) -> ModelInfo {
        self.state.lock().expect("worker state").info.clone()
    }

    pub fn is_enabled(&self) -> bool {
        self.state.lock().map(|s| s.config.enabled).unwrap_or(false)
    }

    pub fn set_enabled(&self, enabled: bool) {
        if let Ok(mut s) = self.state.lock() {
            s.config.enabled = enabled;
            if !enabled {
                s.provider = None;
            }
        }
    }

    /// 生成向量；禁用或失败时返回错误，调用方回退 BM25。
    pub fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        let mut s = self
            .state
            .lock()
            .map_err(|_| EmbeddingError::Unavailable("worker poisoned".into()))?;
        if !s.config.enabled {
            return Err(EmbeddingError::Unavailable("embedding disabled (lite mode)".into()));
        }
        if s.provider.is_none() {
            match (s.factory)() {
                Ok(p) => {
                    s.provider = Some(p);
                    s.last_error = None;
                }
                Err(e) => {
                    s.last_error = Some(e.to_string());
                    return Err(e);
                }
            }
        }
        let provider = s.provider.clone().expect("provider loaded");
        let start = Instant::now();
        let out = provider.embed(texts);
        s.last_latency_ms = Some(start.elapsed().as_secs_f64() * 1000.0);
        s.last_used = Some(Instant::now());
        s.last_used_at = Some(Utc::now());
        s.total_calls += 1;
        s.total_texts += texts.len() as u64;
        if let Err(e) = &out {
            s.last_error = Some(e.to_string());
        } else {
            s.last_error = None;
        }
        out
    }

    pub fn embed_one(&self, text: &str) -> Result<Vec<f32>, EmbeddingError> {
        self.embed(&[text.to_string()])?
            .pop()
            .ok_or_else(|| EmbeddingError::Failed("empty result".into()))
    }

    /// 空闲卸载模型，由 Daemon 定时调用。
    pub fn maybe_unload(&self) -> bool {
        if let Ok(mut s) = self.state.lock() {
            if let (Some(_), Some(last)) = (&s.provider, s.last_used) {
                if last.elapsed() >= s.idle_unload {
                    s.provider = None;
                    return true;
                }
            }
        }
        false
    }

    pub fn status(&self) -> WorkerStatus {
        let s = self.state.lock().expect("worker state");
        let dir_ready = s
            .config
            .model_dir
            .as_deref()
            .map(|d| onnx_dir_ready(std::path::Path::new(d)))
            .unwrap_or_else(|| onnx_dir_ready(std::path::Path::new("./models/bge-small-zh-v1.5")));
        WorkerStatus {
            mode: if s.config.enabled { RunMode::Standard } else { RunMode::Lite },
            enabled: s.config.enabled,
            loaded: s.provider.is_some(),
            onnx_compiled: cfg!(feature = "fastembed"),
            model_dir_ready: dir_ready,
            config: s.config.redacted(),
            model: Some(s.info.clone()),
            namespace: Some(s.info.namespace()),
            total_calls: s.total_calls,
            total_texts: s.total_texts,
            last_latency_ms: s.last_latency_ms,
            last_used_at: s.last_used_at,
            idle_unload_secs: s.idle_unload.as_secs(),
            max_threads: 1,
            max_concurrency: 1,
            last_error: s.last_error.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similar_texts_closer() {
        let e = HashingEmbedder::new(256);
        let v = e
            .embed(&[
                "数据库连接池耗尽 HikariPool timeout".into(),
                "HikariPool 连接池 获取连接超时".into(),
                "React 组件渲染性能优化 useMemo".into(),
            ])
            .unwrap();
        assert!(cosine(&v[0], &v[1]) > cosine(&v[0], &v[2]));
    }

    #[test]
    fn worker_lazy_and_disable() {
        let w = EmbeddingWorker::builtin(true);
        assert!(!w.status().loaded);
        w.embed_one("hello world").unwrap();
        assert!(w.status().loaded);
        w.set_enabled(false);
        assert!(w.embed_one("x").is_err());
    }

    #[test]
    fn bytes_roundtrip() {
        let v = vec![0.5f32, -1.25, 3.0];
        assert_eq!(bytes_to_vec(&vec_to_bytes(&v)), v);
    }
}
