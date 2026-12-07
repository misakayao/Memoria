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

/// 从对话/排障日志中提炼结构化问题、根因、解法与错误码。
fn extract_from_conversation(
    text: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> Vec<DistillProposal> {
    let error_codes = extract_error_codes(text);
    let symbols = extract_symbols(text);

    let mut problem_lines = Vec::new();
    let mut root_cause_lines = Vec::new();
    let mut solution_lines = Vec::new();

    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.len() < 4 {
            continue;
        }
        let lower = line.to_lowercase();
        let is_problem = lower.starts_with("user:")
            || line.starts_with("问题")
            || lower.starts_with("problem:")
            || lower.contains("error")
            || lower.contains("exception")
            || line.contains("报错")
            || line.contains("超时")
            || line.contains("失败")
            || line.contains("异常");
        let is_root = line.starts_with("根因")
            || line.contains("原因")
            || lower.starts_with("root cause")
            || lower.contains("because");
        let is_solution = lower.starts_with("assistant:")
            || line.starts_with("解法")
            || line.starts_with("解决")
            || line.starts_with("修复")
            || line.starts_with("方案")
            || lower.starts_with("solution:")
            || lower.starts_with("fix:")
            || line.contains("改为")
            || line.contains("通过")
            || line.contains("配置")
            || line.contains("确保");

        if is_root && root_cause_lines.len() < 2 {
            root_cause_lines.push(strip_prefix_label(line));
        } else if is_solution && solution_lines.len() < 3 {
            solution_lines.push(strip_prefix_label(line));
        } else if is_problem && problem_lines.len() < 3 {
            problem_lines.push(strip_prefix_label(line));
        }
    }

    if problem_lines.is_empty() && solution_lines.is_empty() {
        // 兜底：取首尾有效行
        let non_empty: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| l.len() >= 6)
            .collect();
        if non_empty.len() < 2 {
            return Vec::new();
        }
        problem_lines.push(strip_prefix_label(non_empty[0]));
        solution_lines.push(strip_prefix_label(non_empty[non_empty.len() - 1]));
    }
    // 跳过仅含子代理交接套话、无真实用户问题的低信息量会话
    if problem_lines.is_empty()
        && solution_lines
            .iter()
            .all(|s| s.contains("reported to the caller") || s.len() < 12)
    {
        return Vec::new();
    }

    let problem = if problem_lines.is_empty() {
        "历史会话工程经验沉淀".into()
    } else {
        problem_lines.join("；")
    };
    let solution = if solution_lines.is_empty() {
        "参见历史会话上下文与修改记录".into()
    } else {
        solution_lines.join("；")
    };
    let root_cause = (!root_cause_lines.is_empty()).then(|| root_cause_lines.join("；"));

    let title = if !error_codes.is_empty() {
        format!("会话提炼：{}（{}）", error_codes[0], truncate(&problem, 32))
    } else {
        format!("会话提炼：{}", truncate(&problem, 44))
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
        problem: truncate(&problem, 300),
        root_cause: root_cause.map(|r| truncate(&r, 240)),
        solution: truncate(&solution, 400),
        anti_pattern: None,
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
        confidence: 0.78,
        reason,
    }]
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
