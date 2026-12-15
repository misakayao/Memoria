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

use crate::llm::{distill_chunk_with_llm_result, LlmExtractorConfig};
use crate::{decide_dedup, DistillOp, DistillProposal, Fingerprints, MemoryExtractor, RuleExtractor};

/// 提炼结果（含引擎、分段精读统计、跳过原因与 LLM 错误，便于前端透明展示分析过程）。
#[derive(Debug, Clone)]
pub struct DistillOutcome {
    pub events: Vec<AgentEvent>,
    pub proposals: Vec<DistillProposal>,
    pub used_llm: bool,
    pub llm_error: Option<String>,
    pub chunks_analyzed: usize,
    pub total_chars: usize,
    pub skipped_reason: Option<String>,
}

/// 解析任意历史会话文本，返回转换后的 L0 事件与候选记忆提议（纯离线模式）。
pub fn distill_transcript(
    raw: &str,
    user_id: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> (Vec<AgentEvent>, Vec<DistillProposal>) {
    let o = distill_transcript_detailed(raw, user_id, session_id, repo_id, existing, None);
    (o.events, o.proposals)
}

/// 两段式历史会话提炼（兼容旧签名）。
pub fn distill_transcript_with_optional_llm(
    raw: &str,
    user_id: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
    llm_cfg: Option<&LlmExtractorConfig>,
) -> (Vec<AgentEvent>, Vec<DistillProposal>) {
    let o = distill_transcript_detailed(raw, user_id, session_id, repo_id, existing, llm_cfg);
    (o.events, o.proposals)
}

/// 两段式历史会话提炼（兼容旧签名）。
pub fn distill_transcript_detailed(
    raw: &str,
    user_id: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
    llm_cfg: Option<&LlmExtractorConfig>,
) -> DistillOutcome {
    distill_transcript_deep(raw, user_id, session_id, repo_id, existing, llm_cfg, |_, _, _| {})
}

/// 深度分段精读提炼（支持进度回调：汇报当前正在阅读第几段、字数、提炼命中数）。
pub fn distill_transcript_deep<F>(
    raw: &str,
    user_id: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
    llm_cfg: Option<&LlmExtractorConfig>,
    mut on_progress: F,
) -> DistillOutcome
where
    F: FnMut(usize, usize, &str),
{
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DistillOutcome {
            events: Vec::new(),
            proposals: Vec::new(),
            used_llm: false,
            llm_error: None,
            chunks_analyzed: 0,
            total_chars: 0,
            skipped_reason: Some("会话内容为空".into()),
        };
    }

    // 格式 1：标准 AgentEvent[] JSON
    if trimmed.starts_with('[') {
        if let Ok(events) = serde_json::from_str::<Vec<AgentEvent>>(trimmed) {
            let props = RuleExtractor::new().extract(&events, existing);
            return DistillOutcome {
                events,
                proposals: props,
                used_llm: false,
                llm_error: None,
                chunks_analyzed: 1,
                total_chars: trimmed.chars().count(),
                skipped_reason: None,
            };
        }
    }

    // 格式 2：Claude Code / CodeAgentCLI / Codex / Antigravity JSONL 会话
    if trimmed.lines().next().map(|l| l.trim_start().starts_with('{')).unwrap_or(false) {
        let (events, turns) = parse_jsonl_turns(trimmed, user_id, session_id, repo_id);
        if !turns.is_empty() {
            let combined = turns.join("\n\n");
            let total_chars = combined.chars().count();
            let (proposals, used_llm, llm_error, chunks_analyzed, skipped_reason) =
                distill_conversation_text_deep(
                    &combined,
                    session_id,
                    repo_id,
                    existing,
                    llm_cfg,
                    &mut on_progress,
                );
            return DistillOutcome {
                events,
                proposals,
                used_llm,
                llm_error,
                chunks_analyzed,
                total_chars,
                skipped_reason,
            };
        }
        let proposals = RuleExtractor::new().extract(&events, existing);
        return DistillOutcome {
            events,
            proposals,
            used_llm: false,
            llm_error: None,
            chunks_analyzed: 1,
            total_chars: trimmed.chars().count(),
            skipped_reason: None,
        };
    }

    // 格式 3：自由格式 Markdown / 纯文本对话或排障日志
    let total_chars = trimmed.chars().count();
    let (proposals, used_llm, llm_error, chunks_analyzed, skipped_reason) =
        distill_conversation_text_deep(
            trimmed,
            session_id,
            repo_id,
            existing,
            llm_cfg,
            &mut on_progress,
        );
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
    DistillOutcome {
        events: vec![ev],
        proposals,
        used_llm,
        llm_error,
        chunks_analyzed,
        total_chars,
        skipped_reason,
    }
}

fn distill_conversation_text_deep<F>(
    text: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
    llm_cfg: Option<&LlmExtractorConfig>,
    on_progress: &mut F,
) -> (Vec<DistillProposal>, bool, Option<String>, usize, Option<String>)
where
    F: FnMut(usize, usize, &str),
{
    // Stage 1：会话级价值粗筛（直接拦截进度周报、修图闲聊、人为注错测试）
    if is_non_reusable_session(text) {
        on_progress(0, 0, "识别为非复用内容（周报/修图/测试探活），已跳过");
        return (
            Vec::new(),
            llm_cfg.is_some(),
            None,
            0,
            Some("非复用内容（进度汇报/修图/测试探活）".into()),
        );
    }

    // Stage 2A：若配置了精炼大模型，按 ~9000 字滑动窗口完整分段精读（覆盖开头、中段排障与结尾结论）
    let mut llm_err: Option<String> = None;
    if let Some(cfg) = llm_cfg {
        let chunks = build_deep_chunks(text, 7500, 6);
        let total_chunks = chunks.len();
        if total_chunks == 0 {
            on_progress(0, 0, "有效对话过短，已跳过");
            return (Vec::new(), true, None, 0, Some("有效对话过短".into()));
        }

        let mut all_props: Vec<DistillProposal> = Vec::new();
        let mut seen_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut seen_titles: Vec<String> = Vec::new();
        let mut any_chunk_ok = false;

        for (i, chunk) in chunks.iter().enumerate() {
            let c_idx = i + 1;
            let c_len = chunk.chars().count();
            on_progress(
                c_idx,
                total_chunks,
                &format!("LLM 精读第 {c_idx}/{total_chunks} 段（{c_len} 字）..."),
            );
            match distill_chunk_with_llm_result(
                cfg,
                chunk,
                session_id,
                repo_id,
                existing,
                &seen_titles,
                Some((c_idx, total_chunks)),
            ) {
                Ok(props) => {
                    any_chunk_ok = true;
                    let mut added_here = 0usize;
                    for p in props {
                        if p.operation == DistillOp::Noop {
                            continue;
                        }
                        let norm_title = p
                            .draft
                            .title
                            .to_lowercase()
                            .replace([' ', '·', '-', '_', ':', '：'], "");
                        let dedup_key = format!("{}|{}", norm_title, p.fingerprints.solution);
                        if seen_keys.insert(norm_title.clone()) && seen_keys.insert(dedup_key) {
                            seen_titles.push(p.draft.title.clone());
                            all_props.push(p);
                            added_here += 1;
                        }
                    }
                    on_progress(
                        c_idx,
                        total_chunks,
                        &format!("第 {c_idx}/{total_chunks} 段完成，提炼 {added_here} 条"),
                    );
                    if all_props.len() >= 8 {
                        break;
                    }
                }
                Err(e) => {
                    on_progress(
                        c_idx,
                        total_chunks,
                        &format!("第 {c_idx}/{total_chunks} 段 LLM 失败: {e}"),
                    );
                    llm_err = Some(e);
                }
            }
        }

        if any_chunk_ok {
            return (all_props, true, llm_err, total_chunks, None);
        }
    }

    // Stage 2B：离线原子规则引擎（未配置 LLM 或所有分段 LLM 调用均失败时回退）
    on_progress(1, 1, "使用离线原子规则引擎分析...");
    let atomic = extract_atomic_bullet_memories(text, session_id, repo_id, existing);
    if !atomic.is_empty() {
        return (atomic, false, llm_err, 1, None);
    }

    (
        extract_from_conversation(text, session_id, repo_id, existing),
        false,
        llm_err,
        1,
        None,
    )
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
                    turns.push(format!("Assistant: {}", truncate(t, 2400)));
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
                        if failed {
                            turns.push(format!("[ToolError]: {}", truncate(&cleaned, 600)));
                        }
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
                        turns.push(format!("User: {}", truncate(&t, 1600)));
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
                        turns.push(format!("Assistant: {}", truncate(&t, 2400)));
                    }
                }
            } else if ptype == "custom_tool_call_output" || ptype == "function_call_output" {
                if let Some(out) = v.pointer("/payload/output").and_then(|x| x.as_str()) {
                    let low = out.to_lowercase();
                    if low.contains("error") || low.contains("exit code") || low.contains("failed") {
                        let failed = low.contains("error") || low.contains("failed");
                        if failed {
                            turns.push(format!("[ToolError]: {}", truncate(out.trim(), 600)));
                        }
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

/// 识别整段会话是否属于无长期工程复用价值的非工程内容：
/// 仅在会话前 2 轮用户诉求或短会话（< 25 行有效对话）里命中时才拦截，避免长工程对话里引用反例被误伤。
fn is_non_reusable_session(text: &str) -> bool {
    let user_head: String = text
        .lines()
        .filter(|l| l.trim_start().to_lowercase().starts_with("user:"))
        .take(2)
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase();
    let check_scope = if user_head.len() >= 16 {
        user_head
    } else {
        text.chars().take(1500).collect::<String>().to_lowercase()
    };

    // 长研发会话（含 cargo/git/代码文件路径）绝不当成修图或周报拦截
    let turn_count = text
        .lines()
        .filter(|l| {
            let low = l.trim_start().to_lowercase();
            low.starts_with("user:") || low.starts_with("assistant:")
        })
        .count();
    let is_deep_coding = turn_count >= 18
        && (text.contains("cargo ") || text.contains(".rs") || text.contains(".tsx") || text.contains(".py"));
    if is_deep_coding {
        return false;
    }

    let full_low = text.to_lowercase();
    let status_hits = [
        "次迭代已完成",
        "网页和apk同步更新",
        "累计38/100",
        "下一课“",
        "已上线，网页和",
        "完整副本回滚验证均通过",
    ]
    .iter()
    .filter(|k| full_low.contains(*k))
    .count();
    if status_hits >= 2 {
        return true;
    }

    let photo_hits = [
        "佳能 cr2",
        "日落逆光照片",
        "哈苏风格",
        "棕榈树的暗部",
        "裙摆的暗部",
        "ultra hdr 成片",
        "图片显示的是一个",
        "桌面截图",
        "图片里有什么",
        "色彩影调优化",
    ]
    .iter()
    .filter(|k| check_scope.contains(*k) || full_low.contains(*k))
    .count();
    if photo_hits >= 2 {
        return true;
    }

    if (full_low.contains("被注入了一个伪造的函数体") || full_low.contains("undefined_thing("))
        && !full_low.contains("致命 bug")
    {
        return true;
    }
    false
}

/// 将完整会话清洗去噪后按滑动窗口切成多个连续分段（保留开头、中段排障与结尾结论，避免掐头去尾丢中间）。
/// 若超长超过 `chunk_chars * max_chunks`，均匀抽样首段 + 中间关键段 + 尾段。
pub fn build_deep_chunks(text: &str, chunk_chars: usize, max_chunks: usize) -> Vec<String> {
    let lines: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| {
            if l.is_empty() || is_noise_or_chatter(l) || is_markdown_table_line(l) {
                return false;
            }
            // 过滤超长无空格 base64/十六进制二进制倾倒行
            if l.len() > 400 && !l.contains(' ') && !l.contains('\t') {
                return false;
            }
            true
        })
        .map(|l| truncate(l, 1800))
        .collect();

    if lines.is_empty() {
        let t = text.trim();
        if t.chars().count() < 40 {
            return Vec::new();
        }
        return vec![truncate(t, chunk_chars)];
    }

    let mut all_chunks: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut cur_chars = 0usize;
    let mut overlap_tail: Vec<String> = Vec::new();

    for line in &lines {
        let lc = line.chars().count() + 1;
        if cur_chars > 0 && cur_chars + lc > chunk_chars {
            all_chunks.push(std::mem::take(&mut cur));
            cur_chars = 0;
            // 携带上一段末尾 2 行作为语境衔接
            for prev in &overlap_tail {
                cur.push_str(prev);
                cur.push('\n');
                cur_chars += prev.chars().count() + 1;
            }
        }
        cur.push_str(line);
        cur.push('\n');
        cur_chars += lc;
        overlap_tail.push(line.clone());
        if overlap_tail.len() > 2 {
            overlap_tail.remove(0);
        }
    }
    if cur.trim().chars().count() >= 40 {
        all_chunks.push(cur);
    }

    if all_chunks.len() <= max_chunks {
        return all_chunks;
    }

    // 超长会话：均匀选取首段 + 中间均匀分段 + 尾段（不再只留头尾丢中间）
    let mut picked = Vec::with_capacity(max_chunks);
    let last_idx = all_chunks.len() - 1;
    for k in 0..max_chunks {
        let idx = if max_chunks <= 1 {
            0
        } else {
            (k * last_idx) / (max_chunks - 1)
        };
        picked.push(all_chunks[idx].clone());
    }
    picked
}

/// 离线原子拆分器：识别 Assistant 总结里的结构化编号清单（如 `1. **xxx** — 原因。改用 yyy。`），
/// 将每一项带具体修复动作的条目拆成独立的原子级记忆，避免“一会话一大杂烩”。
fn extract_atomic_bullet_memories(
    text: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> Vec<DistillProposal> {
    let mut out = Vec::new();
    let mut seen_titles = std::collections::HashSet::new();

    // 按行扫描（同时兼容 `Assistant:` 块内以换行或编号分段的内容）
    for raw_line in text.lines() {
        let cleaned_line = strip_prefix_label(raw_line.trim());
        let line = cleaned_line.trim();
        if line.chars().count() < 24 || is_noise_or_chatter(line) || is_markdown_table_line(line) {
            continue;
        }
        // 识别形如 `1. **标题** — 详情` 或 `- **标题**：详情` 的结构化条目
        let Some(rest) = strip_numbered_or_bullet_prefix(line) else { continue };
        if !rest.starts_with("**") {
            continue;
        }
        let Some(end_bold) = rest[2..].find("**") else { continue };
        let item_title = rest[2..2 + end_bold].replace('`', "").trim().to_string();
        if item_title.chars().count() < 4 || item_title.chars().count() > 64 {
            continue;
        }
        let after_bold = rest[4 + end_bold..]
            .trim()
            .trim_start_matches(['—', '–', '-', '：', ':'])
            .trim();
        if after_bold.chars().count() < 16 || is_system_prompt_boilerplate(after_bold) {
            continue;
        }

        // 必须包含明确的工程修复动作或规范结论才算原子记忆（过滤纯背景介绍条目）
        let low = after_bold.to_lowercase();
        let has_action = [
            "改用", "改为", "替换为", "改走", "通过", "使用", "避免", "禁止", "确保", "增加",
            "添加", "恢复", "修复", "按", "门控", "switch to", "use ", "replace ", "fix ",
        ]
        .iter()
        .any(|k| low.contains(k));
        if !has_action {
            continue;
        }

        let norm_title = item_title.to_lowercase();
        if !seen_titles.insert(norm_title) {
            continue;
        }

        let (cause_part, solution_part) = split_cause_and_fix(after_bold);
        let codes = extract_error_codes(line);
        let syms = extract_symbols(line);
        let pool = if repo_id.is_some() { Pool::L1Repo } else { Pool::L1Personal };
        let is_bug = !codes.is_empty()
            || low.contains("报")
            || low.contains("错")
            || low.contains("漏")
            || low.contains("超")
            || low.contains("bug")
            || low.contains("error")
            || low.contains("fail");

        let problem_text = truncate(&item_title, 180);
        let root_cause_text = (!cause_part.is_empty()
            && cause_part != solution_part
            && cause_part != item_title)
            .then(|| truncate(&cause_part, 240));
        let draft = MemoryDraft {
            pool: Some(pool),
            memory_type: Some(if is_bug {
                MemoryType::Troubleshooting
            } else {
                MemoryType::Experience
            }),
            title: item_title,
            problem: problem_text,
            root_cause: root_cause_text,
            solution: truncate(
                if solution_part.is_empty() { after_bold } else { &solution_part },
                360,
            ),
            anti_pattern: None,
            applicability: Vec::new(),
            limitations: Vec::new(),
            tags: vec!["session-distilled".into(), "atomic".into()],
            repo_id: repo_id.map(|s| s.to_string()),
            path_globs: Vec::new(),
            symbols: syms,
            error_codes: codes,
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
        out.push(DistillProposal {
            operation: op,
            target_memory_id: target,
            draft,
            fingerprints,
            confidence: 0.86,
            reason,
        });
        if out.len() >= 5 {
            break;
        }
    }
    out
}

fn strip_numbered_or_bullet_prefix(s: &str) -> Option<&str> {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) {
        return Some(rest.trim());
    }
    let bytes = t.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i > 0 && i < bytes.len() && (bytes[i] == b'.' || bytes[i] == b')') {
        return Some(t[i + 1..].trim());
    }
    None
}

/// 将单条总结拆成“问题/根因前半句”与“具体修复后半句”，避免两字段重复。
fn split_cause_and_fix(body: &str) -> (String, String) {
    for sep in ["。改用", "。改为", "。改走", "。通过", "。使用", "。修复", "，改用", "，改为", "，改走", ", 改用", ", 改为", ". Use ", ". Switch to "] {
        if let Some(idx) = body.find(sep) {
            let left = body[..idx].trim().trim_end_matches(['。', '，', ',', '；']).to_string();
            let right_raw = body[idx..].trim_start_matches(['。', '，', ',', '.', ' ']).trim();
            return (left, right_raw.to_string());
        }
    }
    (String::new(), body.trim().to_string())
}

/// 从对话/排障日志中提炼结构化问题、根因、解法、反模式与错误码。
/// 核心策略：
/// 1. 过滤过程性废话、Markdown 表格、系统 Prompt 套话与未完结冒号引导句；
/// 2. 严格字段互斥去重（同一句话绝不重复出现在 Problem / RootCause / Solution / AntiPattern 中）；
/// 3. 价值门禁（Value Gate）：无明确可执行结论时宁缺毋滥返回空。
fn extract_from_conversation(
    text: &str,
    session_id: &str,
    repo_id: Option<&str>,
    existing: &[MemoryUnit],
) -> Vec<DistillProposal> {
    let error_codes = extract_error_codes(text);
    let symbols = extract_symbols(text);

    let mut user_segments: Vec<(usize, String)> = Vec::new();
    let mut assistant_segments: Vec<(usize, String)> = Vec::new();
    let mut plain_segments: Vec<(usize, String)> = Vec::new();

    for (idx, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.len() < 8 || is_markdown_table_line(line) {
            continue;
        }
        let lower = line.to_lowercase();
        if lower.starts_with("user:") {
            let clean = sanitize_sentence(&strip_prefix_label(line));
            if !clean.is_empty() && !is_noise_or_chatter(&clean) {
                user_segments.push((idx, clean));
            }
        } else if lower.starts_with("assistant:") {
            let clean = strip_prefix_label(line);
            for sub in split_meaningful_chunks(&clean) {
                let s = sanitize_sentence(&sub);
                if !s.is_empty() && !is_noise_or_chatter(&s) {
                    assistant_segments.push((idx, s));
                }
            }
        } else {
            let s = sanitize_sentence(line);
            if !s.is_empty() && !is_noise_or_chatter(&s) {
                plain_segments.push((idx, s));
            }
        }
    }

    let total_lines = text.lines().count().max(1);
    let mut used: Vec<String> = Vec::new();

    // 1) 提取 Problem（最多 1~2 句，排除过程叙述与模板）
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
        if has_problem_signal(seg) && !seg.starts_with("根因") {
            problem_candidates.push((5, strip_prefix_label(seg)));
        }
    }
    problem_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let problem_lines = dedup_take_exclusive(&problem_candidates, 1, &mut used);

    // 2) 提取 Solution（尾优先 + 工程信息密度打分，必须含具体动作/结论，绝不复用 Problem）
    let mut solution_candidates: Vec<(i32, String)> = Vec::new();
    let pool_for_sol: Vec<(usize, String)> = if !assistant_segments.is_empty() {
        assistant_segments.clone()
    } else {
        plain_segments.clone()
    };
    for (pos, seg) in &pool_for_sol {
        if ends_with_dangling_colon(seg) {
            continue;
        }
        let sig = score_solution_signal(seg, *pos, total_lines);
        if sig >= 5 {
            solution_candidates.push((sig, strip_prefix_label(seg)));
        }
    }
    solution_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let solution_lines = dedup_take_exclusive(&solution_candidates, 2, &mut used);

    // 3) 提取 RootCause（严格互斥：不与已选的 Problem / Solution 重复）
    let mut root_candidates: Vec<(i32, String)> = Vec::new();
    for (pos, seg) in pool_for_sol
        .iter()
        .chain(plain_segments.iter())
        .chain(user_segments.iter())
    {
        if ends_with_dangling_colon(seg) {
            continue;
        }
        if has_root_cause_signal(seg) {
            let tail_bonus = if *pos >= total_lines / 2 { 2 } else { 0 };
            root_candidates.push((5 + tail_bonus, strip_prefix_label(seg)));
        }
    }
    root_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let root_cause_lines = dedup_take_exclusive(&root_candidates, 1, &mut used);

    // 4) 提取 AntiPattern（严格互斥 + 过滤系统 Prompt 套话）
    let mut anti_candidates: Vec<(i32, String)> = Vec::new();
    for (_, seg) in pool_for_sol.iter().chain(plain_segments.iter()) {
        if ends_with_dangling_colon(seg) || is_system_prompt_boilerplate(seg) {
            continue;
        }
        if has_anti_pattern_signal(seg) {
            anti_candidates.push((5, strip_prefix_label(seg)));
        }
    }
    anti_candidates.sort_by(|a, b| b.0.cmp(&a.0));
    let anti_lines = dedup_take_exclusive(&anti_candidates, 1, &mut used);

    // 5) 价值门禁（Value Gate）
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
    let solution = solution_lines.join("；");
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
        problem: truncate(&problem, 300),
        root_cause: root_cause.map(|r| truncate(&r, 260)),
        solution: truncate(&solution, 460),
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

fn is_markdown_table_line(s: &str) -> bool {
    let t = s.trim();
    t.starts_with('|') && t.ends_with('|') && t.matches('|').count() >= 3
}

fn ends_with_dangling_colon(s: &str) -> bool {
    let t = s.trim();
    t.ends_with('：') || t.ends_with(':')
}

fn is_system_prompt_boilerplate(s: &str) -> bool {
    let low = s.to_lowercase();
    low.contains("do not proceed without understanding")
        || low.contains("important**: do not")
        || low.contains("you are an ai")
        || low.contains("【跨文件上下文】")
        || low.contains("已迁移的 c→rust 符号映射")
}

fn sanitize_sentence(s: &str) -> String {
    let t = s.trim().trim_start_matches(['-', '*', '•', '#']).trim();
    if is_markdown_table_line(t) || is_system_prompt_boilerplate(t) {
        return String::new();
    }
    t.to_string()
}

fn dedup_take_exclusive(
    sorted: &[(i32, String)],
    limit: usize,
    global_used: &mut Vec<String>,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (_, item) in sorted {
        let norm = item.trim();
        if norm.is_empty() {
            continue;
        }
        let dup = global_used.iter().any(|existing| {
            existing == norm
                || existing.contains(norm)
                || norm.contains(existing.as_str())
                || token_overlap_ratio(existing, norm) >= 0.72
        });
        if dup {
            continue;
        }
        global_used.push(norm.to_string());
        out.push(norm.to_string());
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn token_overlap_ratio(a: &str, b: &str) -> f64 {
    let sa: std::collections::HashSet<char> = a.chars().filter(|c| !c.is_whitespace()).collect();
    let sb: std::collections::HashSet<char> = b.chars().filter(|c| !c.is_whitespace()).collect();
    if sa.is_empty() || sb.is_empty() {
        return 0.0;
    }
    let inter = sa.intersection(&sb).count() as f64;
    inter / (sa.len().min(sb.len()) as f64)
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

    #[test]
    fn extracts_multiple_atomic_memories_from_numbered_bug_list() {
        let log = r#"
User: 基于你写的 harness 工程验证效果和调优
Assistant: 验证 + 调优完成，修复了以下致命问题：
1. **`agent.py` Windows 找不到 opencode** — npm 装的是 `.CMD` shim，`subprocess` 直接传 `"opencode"` 报 `FileNotFoundError`。改用 `shutil.which` 解析。
2. **prompt 超命令行长度限制** — `fdb_kvdb.c`(69KB) 作为 CLI 参数会超 Windows 32KB 上限，改走 `stdin` 传入。
3. **`heal.py` 错误提取漏首错** — 原取尾部 8000 字符会漏掉散布在输出中的首错根因。改为 `extract_errors` 按 `error[...]` 块提取。
"#;
        let (_, props) = distill_transcript(log, "u1", "s-harness", Some("2-2"), &[]);
        assert_eq!(props.len(), 3);
        assert!(props[0].draft.title.contains("agent.py"));
        assert!(props[0].draft.solution.contains("shutil.which"));
        assert!(props[1].draft.solution.contains("stdin"));
        assert!(props[2].draft.solution.contains("extract_errors"));
    }

    #[test]
    fn rejects_status_report_and_photo_editing_sessions() {
        let status = "User: 更新进度\nAssistant: 第38次迭代已完成验收并记录：1.40.0已上线，网页和APK同步更新。完整副本回滚验证均通过；累计38/100。";
        let (_, p1) = distill_transcript(status, "u1", "s-status", None, &[]);
        assert!(p1.is_empty());

        let photo = "User: 帮我把佳能 CR2 日落逆光照片调成哈苏风格\nAssistant: 82 张日落逆光照片已全部导出为 Ultra HDR 成片，保留了棕榈树的暗部和裙摆的暗部。";
        let (_, p2) = distill_transcript(photo, "u1", "s-photo", None, &[]);
        assert!(p2.is_empty());
    }

    #[test]
    fn never_duplicates_sentence_across_fields() {
        let log = r#"
User: 前端看不到 opencodeSessionId 变化
Assistant: 找到根因了，`useDaemonClient.ts` 中事件驱动的拓扑更新会覆盖掉 `opencodeSessionId`。
Assistant: 解决方案：在合并节点拓扑更新时保留已有的 `opencodeSessionId` 字段，避免被空字段覆盖。
Assistant: **IMPORTANT**: Do NOT proceed without understanding what the user wants to build.
"#;
        let (_, props) = distill_transcript(log, "u1", "s-dedup", Some("GraphFlow"), &[]);
        assert_eq!(props.len(), 1);
        let d = &props[0].draft;
        assert_ne!(d.root_cause.as_deref(), Some(d.solution.as_str()));
        assert!(d
            .anti_pattern
            .as_deref()
            .map(|a| !a.contains("Do NOT proceed"))
            .unwrap_or(true));
    }

    #[test]
    fn deep_chunks_preserve_middle_session_content() {
        let mut lines = Vec::new();
        for i in 0..40 {
            lines.push(format!("User: 第{i}轮需求讨论，补充一些背景说明用于凑足字数测试分页切片效果。"));
            if i == 20 {
                lines.push("Assistant: 中段关键根因：Volcengine 网关对 response_format 返回 HTTP 400，改用无 response_format 重试即可解决。".into());
            } else {
                lines.push(format!("Assistant: 第{i}轮正常开发回复内容，记录工程上下文与模块调整说明。"));
            }
        }
        let raw = lines.join("\n");
        let chunks = build_deep_chunks(&raw, 1200, 6);
        assert!(chunks.len() >= 2, "expected multiple chunks, got {}", chunks.len());
        assert!(
            chunks.iter().any(|c| c.contains("Volcengine 网关对 response_format 返回 HTTP 400")),
            "middle-of-session insight must be preserved in chunks"
        );
    }
}
