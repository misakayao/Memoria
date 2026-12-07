//! 远程 OpenAI 兼容 Embedding Provider（支持 Ollama / vLLM / SiliconFlow / OpenAI / 本地 BGE 服务）
//! 以及可选 Reranker（BGE-Reranker-v2-m3 兼容 `/rerank` 接口）。

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{l2_normalize, EmbeddingError, EmbeddingProvider, ModelInfo};

#[derive(Debug, Clone)]
pub struct OpenAiEmbedConfig {
    /// 例如 `http://127.0.0.1:11434/v1` (Ollama) 或 `https://api.openai.com/v1`
    pub base_url: String,
    /// 例如 `bge-m3` / `bge-small-zh-v1.5` / `text-embedding-3-small`
    pub model: String,
    pub api_key: Option<String>,
    pub dimension: usize,
    pub timeout_secs: u64,
}

pub struct OpenAiCompatibleEmbedder {
    cfg: OpenAiEmbedConfig,
    info: ModelInfo,
}

#[derive(Deserialize)]
struct EmbedResponse {
    data: Vec<EmbedItem>,
}

#[derive(Deserialize)]
struct EmbedItem {
    index: usize,
    embedding: Vec<f32>,
}

impl OpenAiCompatibleEmbedder {
    pub fn new(cfg: OpenAiEmbedConfig) -> Self {
        let info = ModelInfo {
            model_id: format!("openai:{}", cfg.model),
            model_version: "1".into(),
            model_artifact_hash: "remote".into(),
            dimension: cfg.dimension,
            tokenizer_version: "remote".into(),
            normalization: "l2".into(),
            distance_metric: "cosine".into(),
            preprocessing_version: "1".into(),
        };
        Self { cfg, info }
    }
}

impl EmbeddingProvider for OpenAiCompatibleEmbedder {
    fn info(&self) -> &ModelInfo {
        &self.info
    }

    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let url = format!("{}/embeddings", self.cfg.base_url.trim_end_matches('/'));
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(3))
            .timeout(Duration::from_secs(self.cfg.timeout_secs.max(5)))
            .build();
        let mut req = agent.post(&url).set("Content-Type", "application/json");
        if let Some(key) = self.cfg.api_key.as_deref().filter(|k| !k.is_empty()) {
            req = req.set("Authorization", &format!("Bearer {key}"));
        }
        let body = serde_json::json!({
            "model": self.cfg.model,
            "input": texts,
        });
        let resp = req
            .send_json(body)
            .map_err(|e| EmbeddingError::Unavailable(e.to_string()))?;
        let mut parsed: EmbedResponse = resp
            .into_json()
            .map_err(|e| EmbeddingError::Failed(format!("invalid embedding response: {e}")))?;
        parsed.data.sort_by_key(|d| d.index);
        let mut out = Vec::with_capacity(parsed.data.len());
        for mut item in parsed.data {
            l2_normalize(&mut item.embedding);
            out.push(item.embedding);
        }
        Ok(out)
    }
}

/// 语义精排器抽象（Enhanced 模式，设计文档 8.6）。
pub trait Reranker: Send + Sync {
    /// 返回按相关度降序排列的 `(原始索引, 分数)`。
    fn rerank(&self, query: &str, documents: &[String]) -> Result<Vec<(usize, f64)>, EmbeddingError>;
}

/// 兼容 Cohere / BGE-Reranker / Jina / vLLM `/rerank` 接口的 HTTP 精排器。
pub struct HttpReranker {
    pub url: String,
    pub model: String,
    pub api_key: Option<String>,
}

#[derive(Serialize)]
struct RerankReq<'a> {
    model: &'a str,
    query: &'a str,
    documents: &'a [String],
}

#[derive(Deserialize)]
struct RerankResp {
    results: Vec<RerankItem>,
}

#[derive(Deserialize)]
struct RerankItem {
    index: usize,
    relevance_score: f64,
}

impl Reranker for HttpReranker {
    fn rerank(&self, query: &str, documents: &[String]) -> Result<Vec<(usize, f64)>, EmbeddingError> {
        if documents.is_empty() {
            return Ok(Vec::new());
        }
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(2))
            .timeout(Duration::from_secs(6))
            .build();
        let mut req = agent.post(&self.url).set("Content-Type", "application/json");
        if let Some(key) = self.api_key.as_deref().filter(|k| !k.is_empty()) {
            req = req.set("Authorization", &format!("Bearer {key}"));
        }
        let resp = req
            .send_json(
                serde_json::to_value(RerankReq {
                    model: &self.model,
                    query,
                    documents,
                })
                .map_err(|e| EmbeddingError::Failed(e.to_string()))?,
            )
            .map_err(|e| EmbeddingError::Unavailable(e.to_string()))?;
        let parsed: RerankResp = resp
            .into_json()
            .map_err(|e| EmbeddingError::Failed(e.to_string()))?;
        let mut out: Vec<(usize, f64)> = parsed
            .results
            .into_iter()
            .map(|r| (r.index, r.relevance_score))
            .collect();
        out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        Ok(out)
    }
}

/// 检查离线 ONNX 模型目录是否已就绪（包含 model.onnx 与 tokenizer.json）。
pub fn onnx_dir_ready(dir: &std::path::Path) -> bool {
    dir.join("model.onnx").is_file() && dir.join("tokenizer.json").is_file()
}

/// 可选本地 ONNX FastEmbed Provider（编译开启 `--features fastembed` 时可用，支持离线目录加载）。
#[cfg(feature = "fastembed")]
pub struct FastEmbedLocalProvider {
    model: std::sync::Mutex<fastembed::TextEmbedding>,
    info: ModelInfo,
}

#[cfg(feature = "fastembed")]
impl FastEmbedLocalProvider {
    /// 从预装的本地目录完全离线加载 ONNX 小模型（绝不联网下载）。
    pub fn from_local_dir(dir: &std::path::Path, model_name: &str, dim: usize) -> Result<Self, EmbeddingError> {
        let onnx_file = std::fs::read(dir.join("model.onnx"))
            .map_err(|e| EmbeddingError::Unavailable(format!("missing model.onnx in {}: {e}", dir.display())))?;
        let tokenizer_file = std::fs::read(dir.join("tokenizer.json"))
            .map_err(|e| EmbeddingError::Unavailable(format!("missing tokenizer.json in {}: {e}", dir.display())))?;
        let config_file = std::fs::read(dir.join("config.json")).unwrap_or_default();
        let special_tokens_map_file = std::fs::read(dir.join("special_tokens_map.json")).unwrap_or_default();
        let tokenizer_config_file = std::fs::read(dir.join("tokenizer_config.json")).unwrap_or_default();

        let user_model = fastembed::UserDefinedEmbeddingModel::new(
            onnx_file,
            fastembed::TokenizerFiles {
                tokenizer_file,
                config_file,
                special_tokens_map_file,
                tokenizer_config_file,
            },
        );
        let model = fastembed::TextEmbedding::try_new_from_user_defined(
            user_model,
            fastembed::InitOptionsUserDefined::new(),
        )
        .map_err(|e| EmbeddingError::Unavailable(format!("onnx init failed: {e}")))?;

        Ok(Self {
            model: std::sync::Mutex::new(model),
            info: ModelInfo {
                model_id: format!("onnx:{model_name}"),
                model_version: "local".into(),
                model_artifact_hash: "offline-onnx".into(),
                dimension: dim,
                tokenizer_version: "hf-tokenizer".into(),
                normalization: "l2".into(),
                distance_metric: "cosine".into(),
                preprocessing_version: "1".into(),
            },
        })
    }

    pub fn bge_small_zh() -> Result<Self, EmbeddingError> {
        let opts = fastembed::InitOptions::new(fastembed::EmbeddingModel::BGESmallZHV15)
            .with_show_download_progress(false);
        let model = fastembed::TextEmbedding::try_new(opts)
            .map_err(|e| EmbeddingError::Unavailable(e.to_string()))?;
        Ok(Self {
            model: std::sync::Mutex::new(model),
            info: ModelInfo {
                model_id: "fastembed:BGE-small-zh-v1.5".into(),
                model_version: "1.5".into(),
                model_artifact_hash: "onnx".into(),
                dimension: 512,
                tokenizer_version: "bge-zh".into(),
                normalization: "l2".into(),
                distance_metric: "cosine".into(),
                preprocessing_version: "1".into(),
            },
        })
    }
}

#[cfg(feature = "fastembed")]
impl EmbeddingProvider for FastEmbedLocalProvider {
    fn info(&self) -> &ModelInfo {
        &self.info
    }
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, EmbeddingError> {
        let mut m = self.model.lock().map_err(|_| EmbeddingError::Failed("poisoned".into()))?;
        let mut vecs = m
            .embed(texts.to_vec(), None)
            .map_err(|e| EmbeddingError::Failed(e.to_string()))?;
        for v in &mut vecs {
            l2_normalize(v);
        }
        Ok(vecs)
    }
}
