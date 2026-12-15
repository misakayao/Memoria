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
    let json_str = strip_code_fences(trimmed);
    serde_json::from_str(json_str).ok()
}

fn strip_code_fences(raw: &str) -> &str {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        return rest.trim_end_matches("```").trim();
    }
    if let Some(rest) = t.strip_prefix("```") {
        return rest.trim_end_matches("```").trim();
    }
    t
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AtomicMemoryItemJson {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub memory_type: String,
    #[serde(default)]
    pub problem: String,
    #[serde(default)]
    pub root_cause: Option<String>,
    #[serde(default)]
    pub solution: String,
    #[serde(default)]
    pub anti_pattern: Option<String>,
    #[serde(default)]
    pub error_codes: Vec<String>,
    #[serde(default)]
    pub tech_stack: Vec<String>,
}

#[derive(Deserialize, Default)]
struct AtomicMemoriesRespJson {
    #[serde(default)]
    memories: Vec<AtomicMemoryItemJson>,
}

pub fn parse_atomic_memories_json(raw: &str) -> Option<Vec<AtomicMemoryItemJson>> {
    let cleaned = strip_code_fences(raw);
    if let Ok(wrap) = serde_json::from_str::<AtomicMemoriesRespJson>(cleaned) {
        return Some(wrap.memories);
    }
    // 兼容模型直接返回顶层 JSON 数组
    if let Ok(arr) = serde_json::from_str::<Vec<AtomicMemoryItemJson>>(cleaned) {
        return Some(arr);
    }
    // 尝试截取第一个 `{` 到最后一个 `}`
    if let (Some(s), Some(e)) = (cleaned.find('{'), cleaned.rfind('}')) {
        if s < e {
            if let Ok(wrap) = serde_json::from_str::<AtomicMemoriesRespJson>(&cleaned[s..=e]) {
                return Some(wrap.memories);
            }
        }
    }
    None
}

/// 两段式 Stage-2：将压缩后的高信号会话摘要发给任意 OpenAI 兼容 LLM，提炼 0~5 条原子级高纯度工程记忆。
/// 若网络/格式失败返回 Err(原因)，调用方可记录错误并决定是否回退离线规则引擎。
pub fn distill_transcript_with_llm_result(
    cfg: &LlmExtractorConfig,
    compressed_digest: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> Result<Vec<DistillProposal>, String> {
    if cfg.base_url.trim().is_empty() || cfg.model.trim().is_empty() {
        return Err("未配置 LLM baseUrl 或 model".into());
    }
    if compressed_digest.trim().len() < 40 {
        return Ok(Vec::new());
    }

    let existing_titles: Vec<String> = existing
        .iter()
        .take(15)
        .map(|m| format!("- {}", m.title))
        .collect();

    let sys_prompt = r#"你是「知微(Memoria)」高级工程记忆精炼专家。请从历史研发对话摘要中，提炼真正值得长期复用的「原子级工程记忆」。

严格规则：
1. 每条记忆必须只聚焦 1 个具体问题/避坑/工程方案（若一个会话解决了 3 个独立 bug，请拆成 3 条记忆；最多 5 条）。
2. 宁缺毋滥！遇到以下情况必须返回 {"memories":[]}：
   - 项目进度汇报/周报/迭代上线播报（如“第38次迭代已上线”）
   - 一次性任务/分工/修图/闲聊/图片识别/探活测试
   - 人为植入假错误测试修复流程
   - 只有报错但没有具体修复方案
3. 去语境重写：用精炼中文工程师口吻（每字段 1~2 句话），保留精准的文件名、函数名、报错码、参数值；严禁在不同字段重复粘贴同一句话。
4. 仅输出严格 JSON：
{"memories":[{"title":"15~32字精炼标题","memoryType":"TROUBLESHOOTING|EXPERIENCE|CONSTRAINT|CONVENTION","problem":"具体触发场景或报错现象","rootCause":"根本原因（无则null）","solution":"具体可执行的修复或工程做法","antiPattern":"反模式/绝对不要怎么做（无则null）","errorCodes":["可选错误码"],"techStack":["可选技术栈"]}]}"#;

    let user_prompt = format!(
        "## 所属项目\n{}\n\n## 已有记忆标题（避免重复提取）\n{}\n\n## 历史会话高信号摘要\n{}",
        repo_id.unwrap_or("通用/未指定"),
        if existing_titles.is_empty() {
            "（无）".to_string()
        } else {
            existing_titles.join("\n")
        },
        compressed_digest
    );

    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout(Duration::from_secs(cfg.timeout_secs.max(45)))
        .build();
    let mut req = agent.post(&url).set("Content-Type", "application/json");
    if let Some(k) = cfg.api_key.as_deref().filter(|s| !s.trim().is_empty()) {
        req = req.set("Authorization", &format!("Bearer {}", k.trim()));
    }
    let body = serde_json::json!({
        "model": cfg.model,
        "temperature": 0.1,
        "response_format": { "type": "json_object" },
        "messages": [
            { "role": "system", "content": sys_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });
    let resp = req.send_json(body).map_err(|e| format!("LLM 请求失败: {e}"))?;
    let parsed: ChatResp = resp.into_json().map_err(|e| format!("LLM HTTP JSON 解析失败: {e}"))?;
    let raw = parsed
        .choices
        .first()
        .map(|c| c.message.content.as_str())
        .ok_or_else(|| "LLM 返回 choices 为空".to_string())?;
    let items = parse_atomic_memories_json(raw)
        .ok_or_else(|| format!("LLM 未返回合法 JSON 结构: {}", raw.chars().take(120).collect::<String>()))?;

    let pool = if repo_id.is_some() { Pool::L1Repo } else { Pool::L1Personal };
    let mut out = Vec::new();
    for item in items.into_iter().take(5) {
        let title = item.title.trim().to_string();
        let problem = item.problem.trim().to_string();
        let solution = item.solution.trim().to_string();
        if title.chars().count() < 6 || problem.chars().count() < 8 || solution.chars().count() < 10 {
            continue;
        }
        let mtype = match item.memory_type.to_ascii_uppercase().as_str() {
            "TROUBLESHOOTING" => MemoryType::Troubleshooting,
            "CONSTRAINT" => MemoryType::Constraint,
            "CONVENTION" => MemoryType::Convention,
            _ => MemoryType::Experience,
        };
        let root_cause = item
            .root_cause
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != &solution && s != &problem);
        let anti_pattern = item
            .anti_pattern
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s != &solution && s != &problem);
        let draft = MemoryDraft {
            pool: Some(pool),
            memory_type: Some(mtype),
            title,
            problem,
            root_cause,
            solution,
            anti_pattern,
            tags: vec!["llm-distilled".into()],
            repo_id: repo_id.map(|s| s.to_string()),
            error_codes: item.error_codes,
            tech_stack: item.tech_stack,
            trust: Some(TrustLevel::Unverified),
            source_kind: Some(SourceKind::Experience),
            evidence_refs: vec![format!("session:{session_id}")],
            state: Some(LifecycleState::Candidate),
            ..Default::default()
        };
        let fingerprints = Fingerprints {
            problem: content_hash(&draft.problem)[..16].to_string(),
            root_cause: content_hash(draft.root_cause.as_deref().unwrap_or(""))[..16].to_string(),
            solution: content_hash(&draft.solution)[..16].to_string(),
        };
        let (op, target, reason) = crate::decide_dedup(&draft, existing);
        out.push(DistillProposal {
            operation: op,
            target_memory_id: target,
            draft,
            fingerprints,
            confidence: 0.9,
            reason,
        });
    }
    Ok(out)
}

pub fn distill_transcript_with_llm(
    cfg: &LlmExtractorConfig,
    compressed_digest: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> Option<Vec<DistillProposal>> {
    distill_transcript_with_llm_result(cfg, compressed_digest, session_id, repo_id, existing).ok()
}

/// 用配置的 LLM 将一条已有记忆（例如粗糙的规则摘录）重写精炼成高质量、无重复的工程卡片。
pub fn refine_memory_with_llm(
    cfg: &LlmExtractorConfig,
    m: &MemoryUnit,
) -> Result<AtomicMemoryItemJson, String> {
    if cfg.base_url.trim().is_empty() || cfg.model.trim().is_empty() {
        return Err("请先在「系统设置 → 精炼大模型」配置并开启大模型".into());
    }
    let sys_prompt = r#"你是「知微(Memoria)」工程记忆编辑专家。请将下面一条原始工程记忆去噪、去重、精炼改写为高密度工程知识卡片。
要求：
1. 保留所有关键文件名、函数名、报错码、参数和量化指标，删除口语废话和重复句子；
2. problem / rootCause / solution / antiPattern 四个字段语义严格区分、互不重复，每个字段 1~2 句精炼中文；
3. 仅输出严格 JSON 对象：
{"title":"12~30字精准标题","memoryType":"TROUBLESHOOTING|EXPERIENCE|CONSTRAINT|CONVENTION","problem":"...","rootCause":"...或null","solution":"...","antiPattern":"...或null","errorCodes":[],"techStack":[]}"#;

    let user_prompt = format!(
        "原标题：{}\n项目：{}\n原问题：{}\n原根因：{}\n原解法：{}\n原避坑：{}",
        m.title,
        m.scope.repo_id.as_deref().unwrap_or("通用"),
        m.problem,
        m.root_cause.as_deref().unwrap_or("无"),
        m.solution,
        m.anti_pattern.as_deref().unwrap_or("无")
    );
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout(Duration::from_secs(cfg.timeout_secs.max(40)))
        .build();
    let mut req = agent.post(&url).set("Content-Type", "application/json");
    if let Some(k) = cfg.api_key.as_deref().filter(|s| !s.trim().is_empty()) {
        req = req.set("Authorization", &format!("Bearer {}", k.trim()));
    }
    let body = serde_json::json!({
        "model": cfg.model,
        "temperature": 0.1,
        "response_format": { "type": "json_object" },
        "messages": [
            { "role": "system", "content": sys_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });
    let resp = req.send_json(body).map_err(|e| format!("LLM 请求失败: {e}"))?;
    let parsed: ChatResp = resp.into_json().map_err(|e| format!("响应解析失败: {e}"))?;
    let raw = parsed
        .choices
        .first()
        .map(|c| c.message.content.as_str())
        .ok_or_else(|| "LLM 返回为空".to_string())?;
    let cleaned = strip_code_fences(raw);
    serde_json::from_str::<AtomicMemoryItemJson>(cleaned)
        .or_else(|_| {
            if let (Some(s), Some(e)) = (cleaned.find('{'), cleaned.rfind('}')) {
                serde_json::from_str::<AtomicMemoryItemJson>(&cleaned[s..=e])
            } else {
                Err(serde_json::from_str::<AtomicMemoryItemJson>("").unwrap_err())
            }
        })
        .map_err(|e| format!("LLM 输出 JSON 解析失败: {e}"))
}

/// 测试 OpenAI 兼容 LLM 连通性与响应延迟。
pub fn test_llm_connection(cfg: &LlmExtractorConfig) -> Result<(String, f64), String> {
    if cfg.base_url.trim().is_empty() || cfg.model.trim().is_empty() {
        return Err("请先填写接口地址与模型名称".into());
    }
    let started = std::time::Instant::now();
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build();
    let mut req = agent.post(&url).set("Content-Type", "application/json");
    if let Some(k) = cfg.api_key.as_deref().filter(|s| !s.trim().is_empty()) {
        req = req.set("Authorization", &format!("Bearer {}", k.trim()));
    }
    let body = serde_json::json!({
        "model": cfg.model,
        "max_tokens": 16,
        "temperature": 0,
        "messages": [{ "role": "user", "content": "Reply OK" }]
    });
    let resp = req.send_json(body).map_err(|e| format!("请求失败: {e}"))?;
    let parsed: ChatResp = resp.into_json().map_err(|e| format!("响应解析失败: {e}"))?;
    let reply = parsed
        .choices
        .first()
        .map(|c| c.message.content.trim().to_string())
        .unwrap_or_default();
    Ok((reply, started.elapsed().as_secs_f64() * 1000.0))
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
