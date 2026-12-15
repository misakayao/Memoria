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
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
}

/// 统一调用 OpenAI 兼容 `/chat/completions`：
/// - 兼容思考型模型（`glm-5.3`、`deepseek-reasoner` 等 `reasoning_content` + `content` 响应）；
/// - 若网关不支持 `response_format: json_object`（返回 400/422），自动去掉该字段重试一次；
/// - 捕获服务端真实错误体，避免只看到模糊状态码。
fn post_chat_completion(
    cfg: &LlmExtractorConfig,
    sys_prompt: Option<&str>,
    user_prompt: &str,
    want_json: bool,
    max_tokens: Option<u32>,
    timeout_secs: u64,
) -> Result<(String, Option<String>), String> {
    let url = format!("{}/chat/completions", cfg.base_url.trim_end_matches('/'));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout_secs))
        .build();

    let send_once = |use_json_format: bool| -> Result<(String, Option<String>), (Option<u16>, String)> {
        let mut req = agent.post(&url).set("Content-Type", "application/json");
        if let Some(k) = cfg.api_key.as_deref().filter(|s| !s.trim().is_empty()) {
            req = req.set("Authorization", &format!("Bearer {}", k.trim()));
        }
        let mut messages = Vec::new();
        if let Some(sp) = sys_prompt {
            messages.push(serde_json::json!({ "role": "system", "content": sp }));
        }
        messages.push(serde_json::json!({ "role": "user", "content": user_prompt }));

        let mut body = serde_json::json!({
            "model": cfg.model,
            "temperature": 0.1,
            "messages": messages,
        });
        if use_json_format {
            body["response_format"] = serde_json::json!({ "type": "json_object" });
        }
        if let Some(mt) = max_tokens {
            body["max_tokens"] = serde_json::json!(mt);
        }

        match req.send_json(body) {
            Ok(resp) => {
                let parsed: ChatResp = resp
                    .into_json()
                    .map_err(|e| (None, format!("LLM HTTP JSON 解析失败: {e}")))?;
                let msg = parsed
                    .choices
                    .into_iter()
                    .next()
                    .map(|c| c.message)
                    .ok_or_else(|| (None, "LLM 返回 choices 为空".to_string()))?;
                Ok((msg.content.unwrap_or_default(), msg.reasoning_content))
            }
            Err(ureq::Error::Status(code, resp)) => {
                let detail = resp.into_string().unwrap_or_default();
                let short: String = detail.trim().chars().take(240).collect();
                Err((
                    Some(code),
                    if short.is_empty() {
                        format!("LLM HTTP {code}")
                    } else {
                        format!("LLM HTTP {code}: {short}")
                    },
                ))
            }
            Err(e) => Err((None, format!("LLM 请求失败: {e}"))),
        }
    };

    match send_once(want_json) {
        Ok(ok) => Ok(ok),
        Err((Some(400 | 422), _)) if want_json => send_once(false).map_err(|(_, msg)| msg),
        Err((_, msg)) => Err(msg),
    }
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

        let (raw, _) = post_chat_completion(
            &self.cfg,
            Some(sys_prompt),
            &user_prompt,
            true,
            None,
            self.cfg.timeout_secs.max(45),
        )
        .ok()?;
        parse_json_proposal(&raw)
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

/// 两段式 Stage-2：将清洗后的会话分段（可高达 10,000 字）送给 OpenAI 兼容 LLM，
/// 深度提炼 0~6 条原子级高纯度工程记忆；支持思考型模型与非 `response_format` 网关。
pub fn distill_transcript_with_llm_result(
    cfg: &LlmExtractorConfig,
    compressed_digest: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> Result<Vec<DistillProposal>, String> {
    distill_chunk_with_llm_result(cfg, compressed_digest, session_id, repo_id, existing, &[], None)
}

pub fn distill_chunk_with_llm_result(
    cfg: &LlmExtractorConfig,
    chunk_text: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
    extra_seen_titles: &[String],
    chunk_meta: Option<(usize, usize)>,
) -> Result<Vec<DistillProposal>, String> {
    if cfg.base_url.trim().is_empty() || cfg.model.trim().is_empty() {
        return Err("未配置 LLM baseUrl 或 model".into());
    }
    if chunk_text.trim().chars().count() < 40 {
        return Ok(Vec::new());
    }

    let mut existing_titles: Vec<String> = existing
        .iter()
        .take(20)
        .map(|m| format!("- {}", m.title))
        .collect();
    for t in extra_seen_titles.iter().take(15) {
        existing_titles.push(format!("- {t}"));
    }

    let chunk_hint = chunk_meta
        .map(|(i, n)| format!("（当前为长会话的第 {i}/{n} 分段，请仔细深读本段中的每个技术细节）"))
        .unwrap_or_default();

    let sys_prompt = r#"你是「知微(Memoria)」首席工程师级记忆精炼专家。你的任务是认真精读历史研发对话片段，挖掘所有值得在未来跨会话长期复用的「原子级工程记忆」。

请重点挖掘这 4 类高价值知识：
1. TROUBLESHOOTING（排障经验）：具体报错/异常现象、根因分析、实测有效的修复手段、工具链/构建/环境踩坑（如 Windows PowerShell 差异、VS Build Tools、SQLite 锁、路径编码、网关 400 等）。
2. EXPERIENCE（架构与工程实战）：关键技术选型与权衡、性能优化、第三方 SDK/API/CLI 的真实内部机制或隐蔽差异、算法或提示词改进经验。
3. CONSTRAINT（红线与约束）：不可违反的架构边界、兼容性约束、安全/脱敏规范、数据迁移注意事项。
4. CONVENTION（工程规范与用户偏好）：用户明确表达的代码风格、交互要求、命名约定、构建/发布流程规范。

严格质量要求：
- 原子拆分：每条记忆严格聚焦 1 个独立知识点；若本段包含 3 个不同技术要点，必须拆成 3 条（最多 6 条）。
- 保留硬核证据：尽量保留精准的文件名、函数/符号名、错误码、配置路径、命令参数、实测数值，不要泛泛而谈。
- 去语境精炼：用专业中文工程师口吻，每个字段 1~3 句说清本质；problem / rootCause / solution / antiPattern 四个字段严格区分、禁止互相复制粘贴。
- 宁缺毋滥：若本段纯粹是进度播报、闲聊、修图、无结果的单轮问候、或只有报错却无任何排查结论，请返回 {"memories":[]}。
- 仅输出严格 JSON 对象，不要输出任何额外说明；若你是思考型模型，请保持思考简洁快速收敛，直接输出最终 JSON：
{"memories":[{"title":"14~34字精准标题","memoryType":"TROUBLESHOOTING|EXPERIENCE|CONSTRAINT|CONVENTION","problem":"具体触发场景、需求背景或报错现象","rootCause":"根本原因或底层机制（无则null）","solution":"具体可执行的解决方案、配置做法或规范","antiPattern":"反模式/绝对不要怎么做（无则null）","errorCodes":["可选错误码"],"techStack":["可选技术栈"]}]}"#;

    let user_prompt = format!(
        "## 所属项目\n{}\n{}\n\n## 已有或前序分段已提取的记忆标题（避免重复提取）\n{}\n\n## 历史会话内容\n{}",
        repo_id.unwrap_or("通用/未指定"),
        chunk_hint,
        if existing_titles.is_empty() {
            "（无）".to_string()
        } else {
            existing_titles.join("\n")
        },
        chunk_text
    );

    let (raw_content, reasoning) = post_chat_completion(
        cfg,
        Some(sys_prompt),
        &user_prompt,
        true,
        None,
        cfg.timeout_secs.max(180),
    )?;
    let items = if !raw_content.trim().is_empty() {
        parse_atomic_memories_json(&raw_content).ok_or_else(|| {
            format!(
                "LLM 未返回合法 JSON 结构: {}",
                raw_content.trim().chars().take(160).collect::<String>()
            )
        })?
    } else if let Some(rc) = reasoning.as_deref().filter(|s| !s.trim().is_empty()) {
        parse_atomic_memories_json(rc).ok_or_else(|| {
            "模型仅返回思考过程(reasoning_content)而未输出正文 JSON（建议提高 max_tokens 或更换非思考模型）"
                .to_string()
        })?
    } else {
        return Err("LLM 返回内容为空".to_string());
    };

    let pool = if repo_id.is_some() { Pool::L1Repo } else { Pool::L1Personal };
    let mut out = Vec::new();
    for item in items.into_iter().take(6) {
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
    let (raw_content, reasoning) = post_chat_completion(
        cfg,
        Some(sys_prompt),
        &user_prompt,
        true,
        None,
        cfg.timeout_secs.max(120),
    )?;
    let raw = if !raw_content.trim().is_empty() {
        raw_content
    } else if let Some(rc) = reasoning.filter(|s| !s.trim().is_empty()) {
        rc
    } else {
        return Err("LLM 返回为空".to_string());
    };
    let cleaned = strip_code_fences(&raw);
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

/// 测试 OpenAI 兼容 LLM 连通性与响应延迟（兼容思考型模型）。
pub fn test_llm_connection(cfg: &LlmExtractorConfig) -> Result<(String, f64), String> {
    if cfg.base_url.trim().is_empty() || cfg.model.trim().is_empty() {
        return Err("请先填写接口地址与模型名称".into());
    }
    let started = std::time::Instant::now();
    let (content, reasoning) = post_chat_completion(
        cfg,
        None,
        "Reply with the single word OK.",
        false,
        Some(512),
        30,
    )?;
    let reply = if !content.trim().is_empty() {
        content.trim().chars().take(60).collect()
    } else if reasoning.as_deref().map(|s| !s.trim().is_empty()).unwrap_or(false) {
        "OK（已识别思考型模型）".to_string()
    } else {
        "OK".to_string()
    };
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
