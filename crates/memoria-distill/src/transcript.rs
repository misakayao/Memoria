//! 历史会话解析与回溯提炼（Session Retro-Distillation）：
//! 支持 3 种历史会话输入格式：
//! 1. Claude Code `.jsonl` 会话记录（`~/.claude/projects/*/*.jsonl`）；
//! 2. 标准 `AgentEvent[]` JSON 数组；
//! 3. 自由格式 Markdown / 纯文本对话与排障日志（直接从 Cursor / Claude / 终端复制粘贴）。

use chrono::Utc;
use memoria_context::{extract_error_codes, extract_symbols};
use memoria_core::util::{content_hash, new_id};
use memoria_core::{
    AgentEvent, EventType, LifecycleState, MemoryDraft, MemoryType, MemoryUnit, Pool, SourceKind,
    TrustLevel,
};
use serde_json::{json, Value};

use crate::{decide_dedup, DistillProposal, Fingerprints, MemoryExtractor, RuleExtractor};

/// 解析任意历史会话文本，返回转换后的 L0 事件与候选记忆提议。
pub fn distill_transcript(
    raw: &str,
    user_id: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> (Vec<AgentEvent>, Vec<DistillProposal>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // 格式 1：标准 AgentEvent[] JSON
    if trimmed.starts_with('[') {
        if let Ok(events) = serde_json::from_str::<Vec<AgentEvent>>(trimmed) {
            let props = RuleExtractor::new().extract(&events, existing);
            return (events, props);
        }
    }

    // 格式 2：Claude Code / 通用 JSONL 会话
    if trimmed.lines().next().map(|l| l.trim_start().starts_with('{')).unwrap_or(false) {
        let (events, turns) = parse_jsonl_turns(trimmed, user_id, session_id, repo_id);
        let mut props = RuleExtractor::new().extract(&events, existing);
        if props.is_empty() && !turns.is_empty() {
            let combined = turns.join("\n\n");
            props = extract_from_conversation(&combined, session_id, repo_id, existing);
        }
        return (events, props);
    }

    // 格式 3：自由格式 Markdown / 纯文本对话或排障日志
    let props = extract_from_conversation(trimmed, session_id, repo_id, existing);
    let ev = AgentEvent {
        event_id: new_id(),
        user_id: user_id.to_string(),
        team_id: None,
        repo_id: repo_id.map(|s| s.to_string()),
        session_id: session_id.to_string(),
        task_id: None,
        agent_type: "retro-import".into(),
        event_type: EventType::SessionEnded,
        timestamp: Utc::now(),
        payload: json!({ "source": "transcript-import", "chars": trimmed.len() }),
    };
    (vec![ev], props)
}

fn parse_jsonl_turns(
    raw: &str,
    user_id: &str,
    session_id: &str,
    repo_id: Option<&str>,
) -> (Vec<AgentEvent>, Vec<String>) {
    let mut events = Vec::new();
    let mut turns = Vec::new();

    for line in raw.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let top_type = v.get("type").and_then(|x| x.as_str()).unwrap_or("");

        // 1) Antigravity transcript.jsonl 格式（USER_INPUT / PLANNER_RESPONSE / GENERIC）
        if top_type == "USER_INPUT" {
            if let Some(raw_c) = v.get("content").and_then(|x| x.as_str()) {
                let text = clean_antigravity_user_input(raw_c);
                if !text.is_empty() {
                    turns.push(format!("User: {text}"));
                    events.push(AgentEvent {
                        event_id: new_id(),
                        user_id: user_id.to_string(),
                        team_id: None,
                        repo_id: repo_id.map(|s| s.to_string()),
                        session_id: session_id.to_string(),
                        task_id: None,
                        agent_type: "antigravity".into(),
                        event_type: EventType::PromptSubmitted,
                        timestamp: Utc::now(),
                        payload: json!({ "prompt": text }),
                    });
                }
            }
            continue;
        }
        if top_type == "PLANNER_RESPONSE" {
            if let Some(text) = v.get("content").and_then(|x| x.as_str()) {
                let t = text.trim();
                if !t.is_empty() {
                    turns.push(format!("Assistant: {}", truncate(t, 800)));
                }
            }
            continue;
        }
        if top_type == "GENERIC" {
            if let Some(text) = v.get("content").and_then(|x| x.as_str()) {
                if text.contains("Command exited with code") {
                    let failed = !text.contains("Command exited with code 0");
                    let cleaned = clean_antigravity_cmd_output(text);
                    if !cleaned.is_empty() {
                        events.push(AgentEvent {
                            event_id: new_id(),
                            user_id: user_id.to_string(),
                            team_id: None,
                            repo_id: repo_id.map(|s| s.to_string()),
                            session_id: session_id.to_string(),
                            task_id: None,
                            agent_type: "antigravity".into(),
                            event_type: EventType::TestCompleted,
                            timestamp: Utc::now(),
                            payload: json!({
                                "status": if failed { "FAIL" } else { "PASS" },
                                "output": cleaned.chars().take(500).collect::<String>(),
                            }),
                        });
                    }
                }
            }
            continue;
        }

        // 2) Codex CLI rollout-*.jsonl 格式（response_item -> payload.type == message / tool_output）
        if top_type == "response_item" {
            let ptype = v.pointer("/payload/type").and_then(|x| x.as_str()).unwrap_or("");
            if ptype == "message" {
                let prole = v.pointer("/payload/role").and_then(|x| x.as_str()).unwrap_or("");
                if prole == "user" || prole == "assistant" {
                    let text = v
                        .pointer("/payload/content")
                        .and_then(|c| c.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|item| item.get("text").and_then(|t| t.as_str()))
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default();
                    let t = strip_codex_xml_blocks(text.trim());
                    if t.is_empty()
                        || t.starts_with("<environment_context>")
                        || t.starts_with("<app-context>")
                        || t.starts_with("<multi_agent_")
                        || t.starts_with("<codex_internal_context")
                        || t.starts_with("<external_codex_")
                        || t.starts_with("[MODE:")
                        || t.starts_with("# AGENTS.md")
                    {
                        continue;
                    }
                    if prole == "user" {
                        turns.push(format!("User: {}", truncate(&t, 600)));
                        events.push(AgentEvent {
                            event_id: new_id(),
                            user_id: user_id.to_string(),
                            team_id: None,
                            repo_id: repo_id.map(|s| s.to_string()),
                            session_id: session_id.to_string(),
                            task_id: None,
                            agent_type: "codex".into(),
                            event_type: EventType::PromptSubmitted,
                            timestamp: Utc::now(),
                            payload: json!({ "prompt": truncate(&t, 600) }),
                        });
                    } else {
                        turns.push(format!("Assistant: {}", truncate(&t, 800)));
                    }
                }
            } else if ptype == "custom_tool_call_output" || ptype == "function_call_output" {
                if let Some(out) = v.pointer("/payload/output").and_then(|x| x.as_str()) {
                    let low = out.to_lowercase();
                    if low.contains("error") || low.contains("exit code") || low.contains("failed") {
                        let failed = low.contains("error") || low.contains("failed");
                        events.push(AgentEvent {
                            event_id: new_id(),
                            user_id: user_id.to_string(),
                            team_id: None,
                            repo_id: repo_id.map(|s| s.to_string()),
                            session_id: session_id.to_string(),
                            task_id: None,
                            agent_type: "codex".into(),
                            event_type: EventType::TestCompleted,
                            timestamp: Utc::now(),
                            payload: json!({
                                "status": if failed { "FAIL" } else { "PASS" },
                                "output": out.chars().take(500).collect::<String>(),
                            }),
                        });
                    }
                }
            }
            continue;
        }
        if matches!(top_type, "session_meta" | "event_msg" | "token_usage_record" | "SYSTEM_MESSAGE") {
            continue;
        }

        // 3) Claude Code / CodeAgentCLI JSONL 格式
        // 跳过 CodeAgentCLI 首行 system/init 元数据与子代理 sidechain 分支
        if top_type == "system" {
            continue;
        }
        if v.get("isSidechain").and_then(|x| x.as_bool()) == Some(true) {
            continue;
        }
        let is_cac = v.get("_cac_agentType").is_some() || v.get("_cac_providerId").is_some();
        let agent_label = if is_cac { "codeagentcli" } else { "claude-jsonl" };
        let role = v
            .get("type")
            .or_else(|| v.get("role"))
            .or_else(|| v.pointer("/message/role"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let text = extract_text_from_json_entry(&v);
        if text.trim().is_empty() {
            continue;
        }
        if role.eq_ignore_ascii_case("user") || role.eq_ignore_ascii_case("human") {
            turns.push(format!("User: {text}"));
            events.push(AgentEvent {
                event_id: new_id(),
                user_id: user_id.to_string(),
                team_id: None,
                repo_id: repo_id.map(|s| s.to_string()),
                session_id: session_id.to_string(),
                task_id: None,
                agent_type: agent_label.into(),
                event_type: EventType::PromptSubmitted,
                timestamp: Utc::now(),
                payload: json!({ "prompt": text }),
            });
        } else if role.eq_ignore_ascii_case("assistant") {
            turns.push(format!("Assistant: {text}"));
        } else if role.eq_ignore_ascii_case("tool_result") || text.contains("exitCode") {
            let failed = text.to_lowercase().contains("error") || text.to_lowercase().contains("failed");
            events.push(AgentEvent {
                event_id: new_id(),
                user_id: user_id.to_string(),
                team_id: None,
                repo_id: repo_id.map(|s| s.to_string()),
                session_id: session_id.to_string(),
                task_id: None,
                agent_type: agent_label.into(),
                event_type: EventType::TestCompleted,
                timestamp: Utc::now(),
                payload: json!({
                    "status": if failed { "FAIL" } else { "PASS" },
                    "output": text.chars().take(500).collect::<String>(),
                }),
            });
        }
    }
    (events, turns)
}

fn extract_text_from_json_entry(v: &Value) -> String {
    if let Some(s) = v.get("content").and_then(|c| c.as_str()) {
        return s.to_string();
    }
    if let Some(s) = v.pointer("/message/content").and_then(|c| c.as_str()) {
        return s.to_string();
    }
    if let Some(arr) = v
        .pointer("/message/content")
        .or_else(|| v.get("content"))
        .and_then(|c| c.as_array())
    {
        return arr
            .iter()
            .filter(|item| item.get("type").and_then(|t| t.as_str()) != Some("thinking"))
            .filter_map(|item| item.get("text").and_then(|t| t.as_str()))
            .collect::<Vec<_>>()
            .join("\n");
    }
    if let Some(s) = v.get("text").and_then(|t| t.as_str()) {
        return s.to_string();
    }
    String::new()
}

/// 从对话/排障日志中提炼结构化问题、根因、解法、反模式与错误码。
/// 核心策略：
/// 1. 过滤过程性废话（"我先查看..." / "Let me check..." / 寒暄 / 斜杠命令模板）；
/// 2. Problem 取前部高信号用户诉求；RootCause / Solution / AntiPattern 按工程信号密度+尾优先打分；
/// 3. 价值门禁（Value Gate）：若会话无明确工程结论/修复/方案，宁缺毋滥返回空，绝不强行凑数。
fn extract_from_conversation(
    text: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> Vec<DistillProposal> {
    let error_codes = extract_error_codes(text);
    let symbols = extract_symbols(text);

    // 拆分为带角色和位置索引的语义片段
    let mut user_segments: Vec<(usize, String)> = Vec::new();
    let mut assistant_segments: Vec<(usize, String)> = Vec::new();
    let mut plain_segments: Vec<(usize, String)> = Vec::new();

    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.len() < 8 {
            continue;
        }
        let lower = line.to_lowercase();
        if lower.starts_with("user:") {
            let clean = strip_prefix_label(line);
            if !is_noise_or_chatter(&clean) {
                user_segments.push((idx, clean));
            }
        } else if lower.starts_with("assistant:") {
            let clean = strip_prefix_label(line);
            // Assistant 回复常包含多条要点，按句/markdown 小节拆分以便精准评分
            for sub in split_meaningful_chunks(&clean) {
                if !is_noise_or_chatter(&sub) {
                    assistant_segments.push((idx, sub));
                }
            }
        } else if !is_noise_or_chatter(line) {
            plain_segments.push((idx, line.to_string()));
        }
    }

    let total_lines = text.lines().count().max(1);

    // 1) 提取 Problem：优先从用户首条真实诉求或带问题关键词的句子提取
    let mut problem_candidates: Vec<(i32, String)> = Vec::new();
    for (i, (pos, seg)) in user_segments.iter().enumerate() {
        let mut score = 2;
        if i == 0 {
            score += 3;
        }
        if has_problem_signal(seg) {
            score += 4;
        }
        if seg.contains('`') || seg.contains(".py") || seg.contains(".rs") || seg.contains(".ts") {
            score += 2;
        }
        if *pos < total_lines / 2 {
            score += 1;
        }
        problem_candidates.push((score, seg.clone()));
    }
    for (_, seg) in &plain_segments {
        if has_problem_signal(seg) {
            problem_candidates.push((5, seg.clone()));
        }
    }
    problem_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let problem_lines: Vec<String> = dedup_take(&problem_candidates, 2);

    // 2) 提取 Solution：尾优先 + 工程信息密度打分（跳过纯过程叙述）
    let mut solution_candidates: Vec<(i32, String)> = Vec::new();
    let pool_for_sol: Vec<(usize, String)> = if !assistant_segments.is_empty() {
        assistant_segments.clone()
    } else {
        plain_segments.clone()
    };
    for (pos, seg) in &pool_for_sol {
        let sig = score_solution_signal(seg, *pos, total_lines);
        if sig >= 4 {
            solution_candidates.push((sig, seg.clone()));
        }
    }
    solution_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let solution_lines: Vec<String> = dedup_take(&solution_candidates, 3);

    // 3) 提取 RootCause & AntiPattern（同时扫描 assistant 与 plain 段落，保留显式“根因：”标签）
    let mut root_candidates: Vec<(i32, String)> = Vec::new();
    let mut anti_candidates: Vec<(i32, String)> = Vec::new();
    for (pos, seg) in pool_for_sol
        .iter()
        .chain(plain_segments.iter())
        .chain(user_segments.iter())
    {
        if has_root_cause_signal(seg) {
            let tail_bonus = if *pos >= total_lines / 2 { 2 } else { 0 };
            root_candidates.push((5 + tail_bonus, strip_prefix_label(seg)));
        }
        if has_anti_pattern_signal(seg) {
            anti_candidates.push((5, strip_prefix_label(seg)));
        }
    }
    root_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    anti_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let root_cause_lines = dedup_take(&root_candidates, 2);
    let anti_lines = dedup_take(&anti_candidates, 1);

    // 4) 价值门禁（Value Gate）：必须有至少 1 条高信号 Solution，且存在明确问题或错误码
    let top_sol_score = solution_candidates.first().map(|(s, _)| *s).unwrap_or(0);
    if solution_lines.is_empty() || top_sol_score < 5 {
        return Vec::new();
    }
    if problem_lines.is_empty() && error_codes.is_empty() && root_cause_lines.is_empty() {
        return Vec::new();
    }

    let problem = if problem_lines.is_empty() {
        root_cause_lines
            .first()
            .cloned()
            .unwrap_or_else(|| "工程问题排查与优化".into())
    } else {
        problem_lines.join("；")
    };
    let solution = solution_lines
        .iter()
        .map(|s| strip_prefix_label(s))
        .collect::<Vec<_>>()
        .join("；");
    let root_cause = (!root_cause_lines.is_empty()).then(|| root_cause_lines.join("；"));
    let anti_pattern = anti_lines.into_iter().next().map(|s| truncate(&s, 220));

    let title = if !error_codes.is_empty() {
        format!("排障经验：{}（{}）", error_codes[0], truncate(&problem, 32))
    } else {
        format!("工程经验：{}", truncate(&problem, 44))
    };

    let pool = if repo_id.is_some() {
        Pool::L1Repo
    } else {
        Pool::L1Personal
    };
    let draft = MemoryDraft {
        pool: Some(pool),
        memory_type: Some(if !error_codes.is_empty() {
            MemoryType::Troubleshooting
        } else {
            MemoryType::Experience
        }),
        title,
        problem: truncate(&problem, 320),
        root_cause: root_cause.map(|r| truncate(&r, 280)),
        solution: truncate(&solution, 520),
        anti_pattern,
        applicability: Vec::new(),
        limitations: Vec::new(),
        tags: vec!["session-distilled".into()],
        repo_id: repo_id.map(|s| s.to_string()),
        path_globs: Vec::new(),
        symbols,
        error_codes,
        tech_stack: Vec::new(),
        trust: Some(TrustLevel::Observed),
        priority: None,
        source_kind: Some(SourceKind::Case),
        evidence_refs: vec![format!("session:{session_id}")],
        state: Some(LifecycleState::Candidate),
    };

    let fingerprints = Fingerprints {
        problem: content_hash(&draft.problem)[..16].to_string(),
        root_cause: content_hash(draft.root_cause.as_deref().unwrap_or(""))[..16].to_string(),
        solution: content_hash(&draft.solution)[..16].to_string(),
    };
    let (op, target, reason) = decide_dedup(&draft, existing);
    vec![DistillProposal {
        operation: op,
        target_memory_id: target,
        draft,
        fingerprints,
        confidence: (0.65 + (top_sol_score.min(12) as f64) * 0.025).min(0.95),
        reason,
    }]
}

fn split_meaningful_chunks(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in s.split('\n') {
        let t = part.trim().trim_start_matches(['-', '*', '•', '#']).trim();
        if t.chars().count() >= 8 {
            out.push(t.to_string());
        }
    }
    if out.is_empty() && s.chars().count() >= 8 {
        out.push(s.trim().to_string());
    }
    out
}

fn is_noise_or_chatter(s: &str) -> bool {
    let t = s.trim();
    if t.chars().count() < 8 {
        return true;
    }
    let low = t.to_lowercase();
    // 1. 寒暄、探活、图片识别、斜杠命令模板、过程性过渡语
    let noise_prefixes = [
        "你好", "您好", "收到", "好的", "明白", "理解", "当然", "我先", "让我", "现在让我",
        "接下来我", "先看", "先查", "测试", "图片里有什么", "/[image", "[image ",
        "let me ", "i'll ", "i will ", "now i have ", "now i'll ", "sorry, the current model",
        "this model does not support", "propose a new change", "archive a completed change",
        "implement tasks from", "reply with exactly", "repeat back the number",
        "write exactly the text", "all artifacts done", "all artifacts created",
        "task completed and reported", "specs synced", "delta spec",
    ];
    for p in noise_prefixes {
        if low.starts_with(p) {
            return true;
        }
    }
    // 2. 纯表格分隔行或 Markdown 标题壳子
    if t.starts_with("|---") || t.starts_with("| ---") {
        return true;
    }
    // 3. 过程叙述占比高（只说"我去查/我先看/准备做"，没有实际结论）
    if (low.contains("我先查看")
        || low.contains("我先了解")
        || low.contains("我先看")
        || low.contains("let me first check")
        || low.contains("i'll first check")
        || low.contains("does not support image input")
        || low.contains("reported to the caller"))
        && !low.contains("修复")
        && !low.contains("改用")
        && !low.contains("改为")
        && !low.contains("根因")
    {
        return true;
    }
    false
}

fn has_problem_signal(s: &str) -> bool {
    let low = s.to_lowercase();
    [
        "问题", "报错", "失败", "超时", "异常", "优化", "修复", "排查", "为什么", "如何",
        "迁移", "验证", "调优", "性能", "bug", "error", "exception", "failed", "crash",
        "timeout", "not found", "泄漏", "冲突", "超限", "限制",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn has_root_cause_signal(s: &str) -> bool {
    let low = s.to_lowercase();
    [
        "根因", "原因在于", "原因是", "因为", "由于", "导致", "会超", "会报", "方向相反",
        "root cause", "because", "due to", "caused by", "shim", "上限", "限制",
    ]
    .iter()
    .any(|k| low.contains(k))
}

fn has_anti_pattern_signal(s: &str) -> bool {
    let low = s.to_lowercase();
    [
        "必败", "避免", "禁止", "不要", "不可", "切忌", "假通过", "不要直接",
        "anti-pattern", "avoid ", "never ", "do not ",
    ]
    .iter()
    .any(|k| low.contains(k))
}

/// 评估一条候选结论的工程信息密度（越高越有沉淀价值，尾段加权）。
fn score_solution_signal(s: &str, pos: usize, total_lines: usize) -> i32 {
    let low = s.to_lowercase();
    let mut score = 0i32;

    // 明确工程动作与结论词（强信号）
    for k in [
        "已修", "修复", "改用", "改为", "替换为", "新方案", "方案：", "解决方案", "解决：", "解法",
        "通过", "确保", "释放", "门控", "自适应", "回退", "隔离", "自愈", "验证结果", "实测发现",
        "完整验证", "优化后", "降幅", "导出为", "增益图", "fixed", "fix:", "solution:",
        "switched to", "use `", "replace ", "avoid ",
    ] {
        if low.contains(k) {
            score += 3;
        }
    }
    // 技术实体信号（反引号代码、函数/文件名、数字指标）
    if s.contains('`') {
        score += 2;
    }
    if s.chars().any(|c| c.is_ascii_digit())
        && (low.contains("ms")
            || low.contains("kb")
            || low.contains('%')
            || low.contains("mse")
            || low.contains("分")
            || low.contains("处")
            || low.contains("张")
            || low.contains("s/"))
    {
        score += 2;
    }
    if has_root_cause_signal(s) {
        score += 2;
    }
    // 尾段加权：真实结论大概率在会话后半段
    if pos * 3 >= total_lines * 2 {
        score += 3;
    } else if pos * 2 >= total_lines {
        score += 1;
    }
    // 长度适中加分，过短扣分
    let len = s.chars().count();
    if (30..=500).contains(&len) {
        score += 1;
    } else if len < 18 {
        score -= 3;
    }
    score
}

fn dedup_take(sorted: &[(i32, String)], limit: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, item) in sorted {
        let norm = item.trim();
        if out.iter().any(|existing| existing == norm || existing.contains(norm) || norm.contains(existing.as_str())) {
            continue;
        }
        out.push(norm.to_string());
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn clean_antigravity_user_input(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(start) = s.find("<USER_REQUEST>") {
        let rest = &s[start + "<USER_REQUEST>".len()..];
        if let Some(end) = rest.find("</USER_REQUEST>") {
            s = rest[..end].trim();
        } else {
            s = rest.trim();
        }
    }
    if let Some(meta) = s.find("<ADDITIONAL_METADATA>") {
        s = s[..meta].trim();
    }
    truncate(s, 600)
}

/// 剥离 Antigravity 工具输出头部的 Created At / Completed At / Command exited 行，保留真实报错核心行。
fn clean_antigravity_cmd_output(raw: &str) -> String {
    let body = raw
        .split_once("Command output:")
        .map(|(_, after)| after)
        .unwrap_or(raw);
    let mut best_lines = Vec::new();
    for line in body.lines() {
        let l = line.trim();
        if l.is_empty()
            || l.starts_with("Created At:")
            || l.starts_with("Completed At:")
            || l.starts_with("Command exited with code")
            || l.starts_with("****")
            || l.starts_with("** Visual Studio")
            || l.starts_with("** Copyright")
            || l.starts_with("[vcvarsall.bat]")
        {
            continue;
        }
        let low = l.to_lowercase();
        if low.contains("error")
            || low.contains("failed")
            || low.contains("exception")
            || low.contains("not found")
            || low.contains("cannot")
            || low.contains("denied")
            || best_lines.is_empty()
        {
            best_lines.push(l);
            if best_lines.len() >= 4 {
                break;
            }
        }
    }
    best_lines.join("\n")
}

/// 剥离 Codex 内部 XML 注入块（如 `<codex_internal_context>...</codex_internal_context>`）。
fn strip_codex_xml_blocks(raw: &str) -> String {
    let mut out = raw.to_string();
    for tag in [
        "codex_internal_context",
        "external_codex_apps_open_page",
        "environment_context",
        "app-context",
    ] {
        loop {
            let open = format!("<{tag}");
            let close = format!("</{tag}>");
            let Some(start) = out.find(&open) else { break };
            if let Some(end_rel) = out[start..].find(&close) {
                let end = start + end_rel + close.len();
                out.replace_range(start..end, "");
            } else {
                // 未闭合标签：截断到行尾或结尾
                out.truncate(start);
                break;
            }
        }
    }
    out.trim().to_string()
}

fn strip_prefix_label(s: &str) -> String {
    for p in [
        "User:", "user:", "Assistant:", "assistant:", "问题：", "问题:", "解法：", "解法:",
        "解决：", "解决:", "根因：", "根因:", "方案：", "方案:", "Problem:", "Solution:", "Fix:",
    ] {
        if let Some(rest) = s.strip_prefix(p) {
            return rest.trim().to_string();
        }
    }
    s.trim().to_string()
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        let mut t: String = s.chars().take(max).collect();
        t.push('…');
        t
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DistillOp;

    #[test]
    fn distills_pasted_markdown_session() {
        let log = r#"
User: 运行 cargo test 报错 error[E0382]: borrow of moved value session_id
根因：在构造 AgentEvent 时把 session_id move 了，后面又借用了它
Assistant: 解决方案：在第一次使用时改为 session_id.clone() 即可通过编译
"#;
        let (_, props) = distill_transcript(log, "u1", "s-retro-1", Some("repo-1"), &[]);
        assert_eq!(props.len(), 1);
        assert_eq!(props[0].operation, DistillOp::Add);
        assert!(props[0].draft.error_codes.contains(&"E0382".to_string()));
        assert!(props[0].draft.root_cause.is_some());
    }

    #[test]
    fn distills_claude_jsonl_session() {
        let jsonl = r#"{"type":"user","message":{"role":"user","content":"HikariPool 获取数据库连接超时 ORA-01017"}}
{"type":"assistant","message":{"role":"assistant","content":"解法：检查连接池泄漏并在 try-with-resources 中确保释放连接"}}"#;
        let (evs, props) = distill_transcript(jsonl, "u1", "s-jsonl", None, &[]);
        assert_eq!(evs.len(), 1);
        assert_eq!(props.len(), 1);
        assert!(props[0].draft.error_codes.contains(&"ORA-01017".to_string()));
    }

    #[test]
    fn distills_codeagent_jsonl_skipping_sidechain_and_thinking() {
        let jsonl = r#"{"type":"system","subtype":"init","sessionId":"cac-1","cwd":"C:\\repo","version":"1.2615.01.01.alpha"}
{"type":"user","isSidechain":false,"_cac_agentType":"default","message":{"role":"user","content":"编译报错 E0382 borrow of moved value"}}
{"type":"user","isSidechain":true,"_cac_agentType":"subagent","message":{"role":"user","content":"子代理噪音不应混入"}}
{"type":"assistant","isSidechain":false,"_cac_providerId":"w3","message":{"role":"assistant","content":[{"type":"thinking","thinking":"internal thought"},{"type":"text","text":"解法：改为引用传递或 clone"}]}}"#;
        let (evs, props) = distill_transcript(jsonl, "u1", "cac-1", Some("repo-1"), &[]);
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].agent_type, "codeagentcli");
        assert_eq!(props.len(), 1);
        assert!(props[0].draft.error_codes.contains(&"E0382".to_string()));
        assert!(!props[0].draft.problem.contains("子代理噪音"));
        assert!(!props[0].draft.solution.contains("internal thought"));
    }
}
