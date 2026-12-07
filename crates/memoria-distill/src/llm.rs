//! 可插拔 LLM 记忆提取器（设计文档 6.4）：
//! - 借鉴 Mem0：结合已有记忆摘要输出结构化 `ADD / UPDATE / DELETE / NOOP / CONFLICT` JSON 提议；
//! - 确定性安全：模型输出仅作提议，任何超时或格式异常自动回退到 [`RuleExtractor`]。

use std::time::Duration;

use memoria_core::util::content_hash;
use memoria_core::{
    AgentEvent, LifecycleState, MemoryDraft, MemoryType, MemoryUnit, Pool, SourceKind, TrustLevel,
};
use serde::Deserialize;

use crate::{DistillOp, DistillProposal, Fingerprints, MemoryExtractor, RuleExtractor};

#[derive(Debug, Clone)]
pub struct LlmExtractorConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    pub timeout_secs: u64,
}

pub struct LlmExtractor {
    cfg: LlmExtractorConfig,
    fallback: RuleExtractor,
}

#[derive(Deserialize)]
struct ChatResp {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatMsg,
}

#[derive(Deserialize)]
struct ChatMsg {
    content: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmProposalJson {
    operation: String,
    #[serde(default)]
    target_memory_id: Option<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    problem: String,
    #[serde(default)]
    root_cause: Option<String>,
    #[serde(default)]
    solution: String,
    #[serde(default)]
    anti_pattern: Option<String>,
    #[serde(default)]
    applicability: Vec<String>,
    #[serde(default)]
    limitations: Vec<String>,
    #[serde(default)]
    confidence: f64,
}

impl LlmExtractor {
    pub fn new(cfg: LlmExtractorConfig) -> Self {
        Self {
            cfg,
            fallback: RuleExtractor::new(),
        }
    }

    fn call_llm(&self, events: &[AgentEvent], existing: &[MemoryUnit]) -> Option<LlmProposalJson> {
        let ev_summary: Vec<String> = events
            .iter()
            .take(20)
            .map(|e| format!("[{}] {}", e.event_type.as_str(), e.payload))
            .collect();
        let mem_summary: Vec<String> = existing
            .iter()
            .take(8)
            .map(|m| format!("- id={} title={} problem={}", m.id, m.title, m.problem))
            .collect();

        let sys_prompt = "你是知微(Memoria)工程记忆提取器。根据研发事件轨迹与已有记忆，输出严格 JSON 对象：\
{\"operation\":\"ADD|UPDATE|DELETE|NOOP|CONFLICT\",\"targetMemoryId\":null,\"title\":\"...\",\"problem\":\"...\",\
\"rootCause\":\"...\",\"solution\":\"...\",\"antiPattern\":\"...\",\"applicability\":[],\"limitations\":[],\"confidence\":0.8}。\
仅提取经过工程验证的经验；若无有价值知识返回 operation=NOOP。不要输出 Markdown 代码块以外的解释。";

        let user_prompt = format!(
            "## 已有相关记忆\n{}\n\n## 当前会话工程事件\n{}",
            if mem_summary.is_empty() { "（无）".into() } else { mem_summary.join("\n") },
            ev_summary.join("\n")
        );

        let url = format!("{}/chat/completions", self.cfg.base_url.trim_end_matches('/'));
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(3))
            .timeout(Duration::from_secs(self.cfg.timeout_secs.max(10)))
            .build();
        let mut req = agent.post(&url).set("Content-Type", "application/json");
        if let Some(k) = self.cfg.api_key.as_deref().filter(|s| !s.is_empty()) {
            req = req.set("Authorization", &format!("Bearer {k}"));
        }
        let body = serde_json::json!({
            "model": self.cfg.model,
            "temperature": 0.1,
            "response_format": { "type": "json_object" },
            "messages": [
                { "role": "system", "content": sys_prompt },
                { "role": "user", "content": user_prompt }
            ]
        });
        let resp = req.send_json(body).ok()?;
        let parsed: ChatResp = resp.into_json().ok()?;
        let raw = &parsed.choices.first()?.message.content;
        parse_json_proposal(raw)
    }
}

pub fn parse_json_proposal(raw: &str) -> Option<LlmProposalJson> {
    let trimmed = raw.trim();
    let json_str = trimmed
        .strip_prefix("```json")
        .or_else(|| trimmed.strip_prefix("```"))
        .map(|s| s.trim_end_matches("```").trim())
        .unwrap_or(trimmed);
    serde_json::from_str(json_str).ok()
}

impl MemoryExtractor for LlmExtractor {
    fn extract(&self, events: &[AgentEvent], existing: &[MemoryUnit]) -> Vec<DistillProposal> {
        let Some(p) = self.call_llm(events, existing) else {
            return self.fallback.extract(events, existing);
        };
        let op = match p.operation.to_ascii_uppercase().as_str() {
            "ADD" => DistillOp::Add,
            "UPDATE" => DistillOp::Update,
            "DELETE" => DistillOp::Delete,
            "CONFLICT" => DistillOp::Conflict,
            _ => DistillOp::Noop,
        };
        if op == DistillOp::Noop || (p.problem.trim().is_empty() && p.solution.trim().is_empty()) {
            return Vec::new();
        }
        let repo_id = events.iter().find_map(|e| e.repo_id.clone());
        let pool = if repo_id.is_some() { Pool::L1Repo } else { Pool::L1Personal };
        let draft = MemoryDraft {
            pool: Some(pool),
            memory_type: Some(MemoryType::Experience),
            title: if p.title.trim().is_empty() {
                p.problem.chars().take(48).collect()
            } else {
                p.title
            },
            problem: p.problem.clone(),
            root_cause: p.root_cause.clone(),
            solution: p.solution.clone(),
            anti_pattern: p.anti_pattern,
            applicability: p.applicability,
            limitations: p.limitations,
            tags: vec!["llm-distilled".into()],
            repo_id,
            // 模型提取永远只能是 UNVERIFIED，需由工程证据升级
            trust: Some(TrustLevel::Unverified),
            source_kind: Some(SourceKind::Experience),
            evidence_refs: events.iter().map(|e| e.event_id.clone()).take(10).collect(),
            state: Some(LifecycleState::Candidate),
            ..Default::default()
        };
        let fingerprints = Fingerprints {
            problem: content_hash(&draft.problem)[..16].to_string(),
            root_cause: content_hash(draft.root_cause.as_deref().unwrap_or(""))[..16].to_string(),
            solution: content_hash(&draft.solution)[..16].to_string(),
        };
        vec![DistillProposal {
            operation: op,
            target_memory_id: p.target_memory_id,
            draft,
            fingerprints,
            confidence: p.confidence.clamp(0.0, 1.0),
            reason: "LLM Extractor 结构化提取（需治理层校验）".into(),
        }]
    }
}

/// 组合提取器：配置了 LLM 时优先使用 LLM（失败回退规则提取），否则使用确定性规则提取。
pub enum ActiveExtractor {
    Rule(RuleExtractor),
    Llm(LlmExtractor),
}

impl MemoryExtractor for ActiveExtractor {
    fn extract(&self, events: &[AgentEvent], existing: &[MemoryUnit]) -> Vec<DistillProposal> {
        match self {
            ActiveExtractor::Rule(r) => r.extract(events, existing),
            ActiveExtractor::Llm(l) => l.extract(events, existing),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fenced_json_proposal() {
        let raw = "```json\n{\"operation\":\"ADD\",\"title\":\"连接池\",\"problem\":\"超时\",\"solution\":\"关闭连接\",\"confidence\":0.88}\n```";
        let p = parse_json_proposal(raw).unwrap();
        assert_eq!(p.operation, "ADD");
        assert_eq!(p.title, "连接池");
    }
}
