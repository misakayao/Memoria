//! 知微 Memoria CLI 与 Agent Hooks 适配器。

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use clap::{Parser, Subcommand};
use memoria_context::inspect_workspace;
use memoria_core::brand;
use memoria_core::util::new_id;
use memoria_core::{AgentEvent, EventType, MemoryDraft, MemoryType, Pool};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Parser)]
#[command(
    name = "memoria",
    about = "知微（Memoria）– AI Engineering Memory System CLI",
    long_about = "让经验沉淀，让知识流动，让智能进化。一人踩坑，多人免疫；一次积累，持续复用。"
)]
struct Cli {
    /// 数据目录（读取 daemon.json）
    #[arg(long, env = "MEMORIA_DATA_DIR")]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 一键接入向导：支持全选/多选配置主流 CLI（Claude Code / CodeAgentCLI / Gemini CLI / Codex / OpenCode / Cursor）与本地模型
    Init {
        /// 写入全局用户目录（默认：Claude/Gemini 写项目目录，CodeAgentCLI 始终写 ~/.cac/settings.json）
        #[arg(long, default_value_t = false)]
        global: bool,
        /// 指定项目目录（默认当前目录）
        #[arg(long)]
        project: Option<PathBuf>,
        /// 全选所有支持的 CLI 工具（非交互模式）
        #[arg(long, default_value_t = false)]
        all: bool,
        /// 指定要接入的工具（逗号分隔，如 claude-code,codeagent,gemini-cli,codex,opencode,cursor）
        #[arg(long, value_delimiter = ',')]
        tools: Vec<String>,
        /// 跳过自动探测本机 Ollama 模型
        #[arg(long, default_value_t = false)]
        skip_ollama: bool,
    },
    /// 查看 Daemon 状态与 Dashboard 统计
    Status,
    /// 一键体检：检查 Daemon、Embedding 推理、各 CLI Hooks 与本机 Ollama 状态
    Doctor,
    /// 新增一条个人或仓库记忆
    Add {
        #[arg(long, default_value = "l1-personal")]
        pool: String,
        #[arg(long = "type", default_value = "experience")]
        memory_type: String,
        #[arg(long)]
        title: String,
        #[arg(long, default_value = "")]
        problem: String,
        #[arg(long, default_value = "")]
        solution: String,
        #[arg(long)]
        root_cause: Option<String>,
        #[arg(long)]
        anti_pattern: Option<String>,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
        #[arg(long = "error-code")]
        error_codes: Vec<String>,
        #[arg(long = "tech")]
        tech_stack: Vec<String>,
    },
    /// 列出本地 L1 记忆
    List {
        #[arg(long)]
        pool: Option<String>,
        #[arg(long)]
        q: Option<String>,
    },
    /// 检索记忆（支持 --explain 查看各路排名与过滤原因）
    Search {
        query: String,
        #[arg(long)]
        repo: Option<String>,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        explain: bool,
    },
    /// 预览或提交知识晋升（L1 → L2）
    Promote {
        id: String,
        #[arg(long, default_value = "l2-repo")]
        target: String,
        /// 确认授权提交至本地 Outbox
        #[arg(long, default_value_t = false)]
        confirm: bool,
    },
    /// 输出个人记忆中心控制台链接
    Console {
        #[arg(long, default_value_t = false)]
        open: bool,
    },
    /// 将本地记忆固化为可执行 Skill (SKILL.md)
    Skill {
        id: String,
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// 基于历史会话直接提炼并沉淀记忆（支持已有 Session / 对话日志文件 / 扫描 Claude Code 历史）
    Distill {
        /// 已采集的本地 Session ID
        #[arg(long)]
        session: Option<String>,
        /// 历史会话文件（.jsonl / .md / .txt）
        #[arg(long)]
        file: Option<PathBuf>,
        /// 自动扫描 ~/.claude/projects/**/*.jsonl 历史会话
        #[arg(long, default_value_t = false)]
        scan_claude: bool,
        /// 自动扫描 CodeAgentCLI (~/.cac/projects/**/*.jsonl) 历史会话
        #[arg(long, default_value_t = false)]
        scan_codeagent: bool,
        /// 自动扫描本机所有已支持 CLI（Claude Code + CodeAgentCLI）的历史会话
        #[arg(long, default_value_t = false)]
        scan_all: bool,
        /// 关联仓库标识（默认自动识别当前目录）
        #[arg(long)]
        repo: Option<String>,
        /// 确认将提炼结果写入本地 L1 记忆库（不加时仅预览）
        #[arg(long, default_value_t = false)]
        commit: bool,
    },
    /// Agent 生命周期 Hook 适配器（静默降级，始终以 0 退出，绝不阻塞 Agent）
    Hook {
        /// 可选：显式指定事件名（兼容 `memoria hook --event UserPromptSubmit`）
        #[arg(long, global = true)]
        event: Option<String>,
        /// 可选：输入方式（兼容 `--hook-input stdin`）
        #[arg(long = "hook-input", global = true)]
        hook_input: Option<String>,
        /// 可选：指定 Agent 类型（claude-code / codeagentcli / gemini-cli）
        #[arg(long, global = true)]
        agent: Option<String>,
        #[command(subcommand)]
        subagent: Option<HookAgent>,
    },
    /// 启动本地 MCP Server（stdio JSON-RPC，供 OpenCode / Codex / Cursor / Gemini 调用共享记忆）
    Mcp,
}

#[derive(Subcommand)]
enum HookAgent {
    /// 适配 Claude Code Lifecycle Hooks（从 stdin 读取 JSON）
    ClaudeCode,
    /// 适配内部 CodeAgentCLI Hooks（支持 --hook-input stdin）
    Codeagent,
    /// 适配 Gemini CLI Hooks（BeforeAgent / AfterTool / AfterAgent）
    GeminiCli,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DaemonInfo {
    url: String,
    console_url: String,
    token: String,
    user_id: String,
}

fn load_daemon_info(data_dir: Option<PathBuf>) -> Result<DaemonInfo> {
    let dir = data_dir.unwrap_or_else(|| {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("Memoria")
    });
    let p = dir.join("daemon.json");
    let raw = std::fs::read_to_string(&p)
        .with_context(|| format!("无法读取 {}，请先启动 memoria-daemon", p.display()))?;
    Ok(serde_json::from_str(&raw)?)
}

fn client() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(800))
        .timeout(Duration::from_secs(3))
        .build()
}

fn api_get(info: &DaemonInfo, path: &str) -> Result<Value> {
    let resp = client()
        .get(&format!("{}/local/v1{}", info.url, path))
        .set("Authorization", &format!("Bearer {}", info.token))
        .call()
        .map_err(|e| anyhow!("请求失败: {e}"))?;
    Ok(resp.into_json()?)
}

fn api_post(info: &DaemonInfo, path: &str, body: &Value) -> Result<Value> {
    let resp = client()
        .post(&format!("{}/local/v1{}", info.url, path))
        .set("Authorization", &format!("Bearer {}", info.token))
        .send_json(body)
        .map_err(|e| anyhow!("请求失败: {e}"))?;
    Ok(resp.into_json()?)
}

fn api_patch(info: &DaemonInfo, path: &str, body: &Value) -> Result<Value> {
    let resp = client()
        .request("PATCH", &format!("{}/local/v1{}", info.url, path))
        .set("Authorization", &format!("Bearer {}", info.token))
        .send_json(body)
        .map_err(|e| anyhow!("请求失败: {e}"))?;
    Ok(resp.into_json()?)
}

fn main() {
    let is_hook_invocation = std::env::args().nth(1).as_deref() == Some("hook");
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            // Hook 模式绝对不允许返回非 0 退出码（否则会阻塞 Claude Code / CodeAgentCLI 提交 prompt）
            if is_hook_invocation {
                return;
            }
            e.exit();
        }
    };
    // Hook 模式保证零摩擦降级：任何错误都静默退出 0，不阻塞 Agent
    if let Cmd::Hook {
        event,
        hook_input: _,
        agent,
        subagent,
    } = cli.cmd
    {
        let agent_type = match subagent {
            Some(HookAgent::ClaudeCode) => "claude-code",
            Some(HookAgent::Codeagent) => "codeagentcli",
            Some(HookAgent::GeminiCli) => "gemini-cli",
            None => agent.as_deref().unwrap_or("claude-code"),
        };
        let _ = handle_agent_hook(cli.data_dir, agent_type, event.as_deref());
        return;
    }

    if let Cmd::Mcp = cli.cmd {
        let _ = run_mcp_server(cli.data_dir);
        return;
    }

    if let Err(e) = run(cli) {
        eprintln!("错误: {e}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    if let Cmd::Init {
        global,
        project,
        all,
        tools,
        skip_ollama,
    } = cli.cmd
    {
        return run_init(cli.data_dir, global, project, all, tools, skip_ollama);
    }

    if let Cmd::Doctor = cli.cmd {
        return run_doctor(cli.data_dir);
    }

    let info = load_daemon_info(cli.data_dir)?;
    match cli.cmd {
        Cmd::Init { .. } | Cmd::Doctor | Cmd::Hook { .. } | Cmd::Mcp => unreachable!(),
        Cmd::Status => {
            let d = api_get(&info, "/dashboard")?;
            println!("{} ({}) · {}", brand::PRODUCT_NAME_ZH, brand::PRODUCT_NAME_EN, brand::SLOGAN_ZH);
            println!("Endpoint : {}", info.url);
            println!("User     : {}", info.user_id);
            let s = &d["stats"];
            println!("Personal Memory (L1-Personal): {}", s["l1PersonalCount"]);
            println!("Repository Memory (L1-Repo)  : {}", s["l1RepoCount"]);
            println!("本周新增 / 命中              : {} / {}", s["newThisWeek"], s["hitsThisWeek"]);
            println!("向量索引 / L0 事件           : {} / {}", s["vectorCount"], s["l0EventsCount"]);
            println!("Embedding 模式               : {}", d["embedding"]["mode"]);
        }
        Cmd::Add {
            pool,
            memory_type,
            title,
            problem,
            solution,
            root_cause,
            anti_pattern,
            repo,
            tags,
            error_codes,
            tech_stack,
        } => {
            let pool_val: Pool = pool.parse().map_err(|e: String| anyhow!(e))?;
            let mt_val: MemoryType = memory_type.parse().map_err(|e: String| anyhow!(e))?;
            let cwd = std::env::current_dir().unwrap_or_default();
            let ws = inspect_workspace(&cwd);
            let repo_id = repo.or_else(|| (pool_val == Pool::L1Repo).then_some(ws.repo_id).flatten());
            let stack = if tech_stack.is_empty() { ws.tech_stack } else { tech_stack };

            let draft = MemoryDraft {
                pool: Some(pool_val),
                memory_type: Some(mt_val),
                title,
                problem,
                root_cause,
                solution,
                anti_pattern,
                tags,
                repo_id,
                error_codes,
                tech_stack: stack,
                ..Default::default()
            };
            let saved = api_post(&info, "/memories", &serde_json::to_value(draft)?)?;
            println!("已保存记忆: {} [{}]", saved["id"].as_str().unwrap_or(""), saved["pool"].as_str().unwrap_or(""));
        }
        Cmd::List { pool, q } => {
            let mut qs = Vec::new();
            if let Some(p) = pool {
                qs.push(format!("pool={p}"));
            }
            if let Some(q) = q {
                qs.push(format!("q={q}"));
            }
            let path = if qs.is_empty() {
                "/memories".to_string()
            } else {
                format!("/memories?{}", qs.join("&"))
            };
            let list = api_get(&info, &path)?;
            let arr = list.as_array().cloned().unwrap_or_default();
            if arr.is_empty() {
                println!("暂无记忆");
            } else {
                for m in arr {
                    println!(
                        "{}  [{:<11}] [{}/{}] {}",
                        m["id"].as_str().unwrap_or(""),
                        m["pool"].as_str().unwrap_or(""),
                        m["priority"].as_str().unwrap_or(""),
                        m["trust"].as_str().unwrap_or(""),
                        m["title"].as_str().unwrap_or("")
                    );
                }
            }
        }
        Cmd::Search { query, repo, file, explain } => {
            let cwd = std::env::current_dir().unwrap_or_default();
            let ws = inspect_workspace(&cwd);
            let body = json!({
                "query": query,
                "repoId": repo.or(ws.repo_id),
                "filePath": file,
                "techStack": ws.tech_stack,
            });
            let path = if explain { "/search/explain" } else { "/retrieve" };
            let r = api_post(&info, path, &body)?;
            println!(
                "Trace: {} | 耗时: {:.2}ms | 命中: {} | Tokens: {}/{}",
                r["traceId"].as_str().unwrap_or(""),
                r["latencyMs"].as_f64().unwrap_or(0.0),
                r["items"].as_array().map(|a| a.len()).unwrap_or(0),
                r["tokensUsed"],
                r["tokenBudget"]
            );
            if let Some(inj) = r["injection"].as_str().filter(|s| !s.is_empty()) {
                println!("\n{inj}");
            } else {
                println!("（未召回相关记忆）");
            }
            if explain {
                println!("--- 过滤与冲突 ---");
                if let Some(arr) = r["filtered"].as_array() {
                    for f in arr {
                        println!(
                            "[{}] {}: {}",
                            f["stage"].as_str().unwrap_or(""),
                            f["title"].as_str().unwrap_or(""),
                            f["reason"].as_str().unwrap_or("")
                        );
                    }
                }
            }
        }
        Cmd::Promote { id, target, confirm } => {
            let target_pool: Pool = target.parse().map_err(|e: String| anyhow!(e))?;
            let body = json!({ "memoryId": id, "targetPool": target_pool });
            if !confirm {
                let r = api_post(&info, "/promotions/preview", &body)?;
                println!("{}", serde_json::to_string_pretty(&r)?);
                println!("\n确认无误后加 --confirm 提交至本地 Outbox。");
            } else {
                let r = api_post(&info, "/promotions", &body)?;
                println!("已加入本地 Outbox: {} ({})", r["id"], r["status"]);
            }
        }
        Cmd::Console { open } => {
            println!("{}", info.console_url);
            if open {
                #[cfg(target_os = "windows")]
                {
                    let _ = std::process::Command::new("cmd")
                        .args(["/C", "start", "", &info.console_url])
                        .spawn();
                }
            }
        }
        Cmd::Skill { id, out } => {
            let detail = api_get(&info, &format!("/memories/{id}"))?;
            let mem: memoria_core::MemoryUnit = serde_json::from_value(detail["memory"].clone())?;
            let skill = memoria_distill::skill::synthesize_skill(&mem);
            if let Some(path) = out {
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                std::fs::write(&path, &skill.markdown)?;
                println!("已固化 Skill [{}] → {}", skill.slug, path.display());
            } else {
                println!("{}", skill.markdown);
            }
        }
        Cmd::Distill {
            session,
            file,
            scan_claude,
            scan_codeagent,
            scan_all,
            repo,
            commit,
        } => {
            let cwd = std::env::current_dir().unwrap_or_default();
            let repo_id = repo.or_else(|| inspect_workspace(&cwd).repo_id);
            if let Some(sid) = session {
                let r = api_post(
                    &info,
                    &format!("/sessions/{sid}/distill"),
                    &json!({ "commit": commit }),
                )?;
                println!("{}", serde_json::to_string_pretty(&r)?);
            } else if let Some(path) = file {
                let content = std::fs::read_to_string(&path)
                    .with_context(|| format!("无法读取会话文件 {}", path.display()))?;
                let name = path.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string());
                let r = api_post(
                    &info,
                    "/sessions/import",
                    &json!({
                        "content": content,
                        "repoId": repo_id,
                        "sessionName": name,
                        "commit": commit,
                    }),
                )?;
                println!("{}", serde_json::to_string_pretty(&r)?);
            } else if scan_claude || scan_codeagent || scan_all {
                let home = dirs::home_dir().unwrap_or_default();
                let mut roots = Vec::new();
                if scan_claude || scan_all {
                    roots.push(("Claude Code", home.join(".claude").join("projects")));
                }
                if scan_codeagent || scan_all {
                    roots.push(("CodeAgentCLI", home.join(".cac").join("projects")));
                }
                let mut found = 0usize;
                let mut created_total = 0usize;
                for (label, root) in roots {
                    if !root.is_dir() {
                        continue;
                    }
                    for entry in walk_jsonl(&root, 20) {
                        if let Ok(content) = std::fs::read_to_string(&entry) {
                            found += 1;
                            let name = entry.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string());
                            if let Ok(r) = api_post(
                                &info,
                                "/sessions/import",
                                &json!({
                                    "content": content,
                                    "repoId": repo_id,
                                    "sessionName": name,
                                    "commit": commit,
                                }),
                            ) {
                                let p_cnt = r["proposals"].as_array().map(|a| a.len()).unwrap_or(0);
                                let c_cnt = r["createdMemories"].as_array().map(|a| a.len()).unwrap_or(0);
                                created_total += c_cnt;
                                if p_cnt > 0 {
                                    println!(
                                        "- [{}] {} → 提炼 {} 条候选{}",
                                        label,
                                        entry.display(),
                                        p_cnt,
                                        if commit { format!("（已入库 {c_cnt} 条）") } else { "（预览，加 --commit 入库）".into() }
                                    );
                                }
                            }
                        }
                    }
                }
                println!("共扫描 {found} 个历史会话，累计入库 {created_total} 条记忆。");
            } else {
                // 未指定参数时列出本地已有 L0 会话
                let sessions = api_get(&info, "/sessions")?;
                println!("{}", serde_json::to_string_pretty(&sessions)?);
                println!("\n用法示例：\n  memoria distill --session <SESSION_ID> --commit\n  memoria distill --file ./chat.md --commit\n  memoria distill --scan-claude --commit\n  memoria distill --scan-codeagent --commit\n  memoria distill --scan-all --commit");
            }
        }
    }
    Ok(())
}

/// 统一 Agent Lifecycle Hook 适配器（支持 Claude Code / CodeAgentCLI / Gemini CLI）：
/// - `UserPromptSubmit` / `BeforeAgent`: 检索相关记忆并输出 `<memoria-context>`，同时记录 `MemoryInjected`
/// - `PostToolUse` / `AfterTool`: 记录工具执行 / 文件变更事件
/// - `SessionStart`: 记录 `SessionStarted`
/// - `Stop` / `AfterAgent`: 记录 `SessionEnded` 并触发规则蒸馏
fn handle_agent_hook(
    data_dir: Option<PathBuf>,
    agent_type: &str,
    event_override: Option<&str>,
) -> Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let v: Value = if input.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&input).unwrap_or_else(|_| json!({}))
    };
    let info = load_daemon_info(data_dir)?;
    let hook_event = v
        .get("hook_event_name")
        .or_else(|| v.get("hookEventName"))
        .or_else(|| v.get("event"))
        .and_then(|x| x.as_str())
        .filter(|s| !s.trim().is_empty())
        .or(event_override)
        .unwrap_or("");
    if hook_event.is_empty() {
        return Ok(());
    }
    let session_id = v
        .get("session_id")
        .or_else(|| v.get("sessionId"))
        .and_then(|x| x.as_str())
        .unwrap_or("default-session")
        .to_string();
    let cwd = v
        .get("cwd")
        .and_then(|x| x.as_str())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let ws = inspect_workspace(&cwd);

    match hook_event {
        "SessionStart" => {
            let ev = AgentEvent {
                event_id: new_id(),
                user_id: info.user_id.clone(),
                team_id: None,
                repo_id: ws.repo_id,
                session_id,
                task_id: None,
                agent_type: agent_type.into(),
                event_type: EventType::SessionStarted,
                timestamp: Utc::now(),
                payload: v,
            };
            let _ = api_post(&info, "/events", &serde_json::to_value(ev)?);
        }
        "UserPromptSubmit" | "BeforeAgent" => {
            let prompt = v
                .get("prompt")
                .or_else(|| v.get("userPrompt"))
                .and_then(|x| x.as_str())
                .unwrap_or("");
            let ev = AgentEvent {
                event_id: new_id(),
                user_id: info.user_id.clone(),
                team_id: None,
                repo_id: ws.repo_id.clone(),
                session_id: session_id.clone(),
                task_id: None,
                agent_type: agent_type.into(),
                event_type: EventType::PromptSubmitted,
                timestamp: Utc::now(),
                payload: json!({ "prompt": prompt }),
            };
            let _ = api_post(&info, "/events", &serde_json::to_value(ev)?);
            if !prompt.trim().is_empty() {
                let res = api_post(
                    &info,
                    "/retrieve",
                    &json!({
                        "query": prompt,
                        "repoId": ws.repo_id,
                        "techStack": ws.tech_stack,
                        "topK": 5
                    }),
                )?;
                let injected_ids: Vec<String> = res["items"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|i| i["memory"]["id"].as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                if !injected_ids.is_empty() {
                    let inj_ev = AgentEvent {
                        event_id: new_id(),
                        user_id: info.user_id.clone(),
                        team_id: None,
                        repo_id: ws.repo_id.clone(),
                        session_id: session_id.clone(),
                        task_id: None,
                        agent_type: agent_type.into(),
                        event_type: EventType::MemoryInjected,
                        timestamp: Utc::now(),
                        payload: json!({ "memoryIds": injected_ids }),
                    };
                    let _ = api_post(&info, "/events", &serde_json::to_value(inj_ev)?);
                }
                if let Some(inj) = res["injection"].as_str().filter(|s| !s.is_empty()) {
                    print!("{inj}");
                }
            }
        }
        "PostToolUse" | "AfterTool" => {
            let tool = v
                .get("tool_name")
                .or_else(|| v.get("toolName"))
                .and_then(|x| x.as_str())
                .unwrap_or("");
            let event_type = match tool {
                "Edit" | "Write" | "MultiEdit" | "write_file" | "replace" => EventType::FileChanged,
                _ => EventType::ToolCompleted,
            };
            let ev = AgentEvent {
                event_id: new_id(),
                user_id: info.user_id.clone(),
                team_id: None,
                repo_id: ws.repo_id,
                session_id,
                task_id: None,
                agent_type: agent_type.into(),
                event_type,
                timestamp: Utc::now(),
                payload: v,
            };
            let _ = api_post(&info, "/events", &serde_json::to_value(ev)?);
        }
        "Stop" | "AfterAgent" => {
            let ev = AgentEvent {
                event_id: new_id(),
                user_id: info.user_id.clone(),
                team_id: None,
                repo_id: ws.repo_id,
                session_id,
                task_id: None,
                agent_type: agent_type.into(),
                event_type: EventType::SessionEnded,
                timestamp: Utc::now(),
                payload: v,
            };
            let _ = api_post(&info, "/events", &serde_json::to_value(ev)?);
        }
        _ => {}
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolKind {
    ClaudeCode,
    CodeAgent,
    GeminiCli,
    Codex,
    OpenCode,
    Cursor,
}

impl ToolKind {
    const ALL: [ToolKind; 6] = [
        ToolKind::ClaudeCode,
        ToolKind::CodeAgent,
        ToolKind::GeminiCli,
        ToolKind::Codex,
        ToolKind::OpenCode,
        ToolKind::Cursor,
    ];

    fn id(self) -> &'static str {
        match self {
            ToolKind::ClaudeCode => "claude-code",
            ToolKind::CodeAgent => "codeagent",
            ToolKind::GeminiCli => "gemini-cli",
            ToolKind::Codex => "codex",
            ToolKind::OpenCode => "opencode",
            ToolKind::Cursor => "cursor",
        }
    }

    fn label(self) -> &'static str {
        match self {
            ToolKind::ClaudeCode => "Claude Code (Lifecycle Hooks: .claude/settings.json)",
            ToolKind::CodeAgent => "CodeAgentCLI 内部工具 (Lifecycle Hooks: ~/.cac/settings.json)",
            ToolKind::GeminiCli => "Gemini CLI (Lifecycle Hooks: .gemini/settings.json)",
            ToolKind::Codex => "OpenAI Codex CLI (透明 LLM Proxy + AGENTS.md 指引)",
            ToolKind::OpenCode => "OpenCode CLI (透明 LLM Proxy: /proxy/v1)",
            ToolKind::Cursor => "Cursor / Aider / Continue (.cursor/rules/memoria.mdc + Proxy)",
        }
    }

    fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().replace('_', "-").as_str() {
            "claude" | "claude-code" | "1" => Some(ToolKind::ClaudeCode),
            "codeagent" | "codeagentcli" | "cac" | "2" => Some(ToolKind::CodeAgent),
            "gemini" | "gemini-cli" | "3" => Some(ToolKind::GeminiCli),
            "codex" | "codex-cli" | "4" => Some(ToolKind::Codex),
            "opencode" | "5" => Some(ToolKind::OpenCode),
            "cursor" | "aider" | "6" => Some(ToolKind::Cursor),
            _ => None,
        }
    }

    fn detected(self, home: &std::path::Path, cwd: &std::path::Path) -> bool {
        match self {
            ToolKind::ClaudeCode => home.join(".claude").is_dir() || cwd.join(".claude").is_dir(),
            ToolKind::CodeAgent => home.join(".cac").is_dir(),
            ToolKind::GeminiCli => home.join(".gemini").is_dir() || cwd.join(".gemini").is_dir(),
            ToolKind::Codex => home.join(".codex").is_dir(),
            ToolKind::OpenCode => home.join(".config").join("opencode").is_dir() || cwd.join("opencode.json").is_file(),
            ToolKind::Cursor => home.join(".cursor").is_dir() || cwd.join(".cursor").is_dir(),
        }
    }
}

/// P0 一键多工具接入向导：支持全选 / 多选 / 交互式选择，无损合并各 CLI 配置。
fn run_init(
    data_dir: Option<PathBuf>,
    global: bool,
    project: Option<PathBuf>,
    all: bool,
    tools: Vec<String>,
    skip_ollama: bool,
) -> Result<()> {
    println!("=== {} ({}) 多 CLI 一键接入向导 ===", brand::PRODUCT_NAME_ZH, brand::PRODUCT_NAME_EN);
    let cwd = project.unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let home = dirs::home_dir().unwrap_or_else(|| cwd.clone());
    let ws = inspect_workspace(&cwd);
    println!("1. 工作区识别:");
    println!("   - 仓库标识 : {}", ws.repo_id.as_deref().unwrap_or("（非 Git 仓库）"));
    println!("   - 技术栈   : {}", if ws.tech_stack.is_empty() { "未检测到".into() } else { ws.tech_stack.join(", ") });

    // 选择要接入的 CLI 工具
    let selected: Vec<ToolKind> = if all {
        ToolKind::ALL.to_vec()
    } else if !tools.is_empty() {
        let mut list = Vec::new();
        for t in &tools {
            if t.eq_ignore_ascii_case("all") {
                list = ToolKind::ALL.to_vec();
                break;
            }
            if let Some(k) = ToolKind::from_str_loose(t) {
                if !list.contains(&k) {
                    list.push(k);
                }
            } else {
                eprintln!("   [忽略未知工具]: {t}");
            }
        }
        list
    } else {
        let mut defaults = Vec::new();
        let options: Vec<String> = ToolKind::ALL
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let det = k.detected(&home, &cwd);
                if det {
                    defaults.push(i);
                }
                format!(
                    "{:<12} {}{}",
                    k.id(),
                    k.label(),
                    if det { "  ★ 已检测到" } else { "" }
                )
            })
            .collect();
        if defaults.is_empty() {
            defaults.push(0);
            defaults.push(1);
        }
        let chosen = inquire::MultiSelect::new(
            "请选择要接入知微记忆的 Coding CLI 工具（默认已勾选本机检测到的工具）:",
            options.clone(),
        )
        .with_default(&defaults)
        .with_help_message("↑↓ 移动 · Space 勾选/取消 · → 全选 · ← 清空 · Enter 确认")
        .prompt()
        .map_err(|e| anyhow!("已取消选择: {e}"))?;

        chosen
            .into_iter()
            .filter_map(|label| {
                options
                    .iter()
                    .position(|o| o == &label)
                    .map(|idx| ToolKind::ALL[idx])
            })
            .collect()
    };

    let exe_str = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(|s| format!("\"{s}\"")))
        .unwrap_or_else(|| "memoria".into());
    let daemon_info = load_daemon_info(data_dir).ok();
    let proxy_url = daemon_info
        .as_ref()
        .map(|i| format!("{}/proxy/v1", i.url))
        .unwrap_or_else(|| "http://127.0.0.1:3721/proxy/v1".into());

    println!("\n3. 正在写入所选工具配置 ({} 个):", selected.len());
    for tool in &selected {
        match tool {
            ToolKind::ClaudeCode => {
                let p = if global {
                    home.join(".claude").join("settings.json")
                } else {
                    cwd.join(".claude").join("settings.json")
                };
                let cmd = format!("{exe_str} hook claude-code");
                merge_hooks_json(&p, &["UserPromptSubmit", "PostToolUse", "Stop"], &cmd, None, "hook claude-code")?;
                println!("   ✓ [claude-code] 已无损写入 Hooks → {}", p.display());
            }
            ToolKind::CodeAgent => {
                // CodeAgentCLI 全局设置固定在 ~/.cac/settings.json（文档 §1 & §4.1）
                let p = home.join(".cac").join("settings.json");
                let cmd = format!("{exe_str} hook codeagent --hook-input stdin");
                merge_hooks_json(
                    &p,
                    &["UserPromptSubmit", "PostToolUse", "SessionStart"],
                    &cmd,
                    Some("*"),
                    "hook codeagent",
                )?;
                println!("   ✓ [codeagent] 已无损写入 Hooks → {}（保留原有 enterprise.providers/apiKey）", p.display());
            }
            ToolKind::GeminiCli => {
                let p = if global {
                    home.join(".gemini").join("settings.json")
                } else {
                    cwd.join(".gemini").join("settings.json")
                };
                let cmd = format!("{exe_str} hook gemini-cli");
                merge_hooks_json(&p, &["BeforeAgent", "AfterTool", "AfterAgent"], &cmd, Some("*"), "hook gemini-cli")?;
                println!("   ✓ [gemini-cli] 已无损写入 Hooks → {}", p.display());
            }
            ToolKind::Codex => {
                println!("   ✓ [codex] 请设置环境变量启用透明代理共享记忆：OPENAI_BASE_URL={proxy_url}");
            }
            ToolKind::OpenCode => {
                println!("   ✓ [opencode] 请将 Provider Base URL 指向：{proxy_url}");
            }
            ToolKind::Cursor => {
                let rule_path = cwd.join(".cursor").join("rules").join("memoria.mdc");
                if let Some(parent) = rule_path.parent() {
                    std::fs::create_dir_all(parent)?;
                }
                if !rule_path.exists() {
                    std::fs::write(
                        &rule_path,
                        "---\ndescription: 知微 Memoria 工程记忆协同\nalwaysApply: true\n---\n\n当响应上下文中包含 `<memoria-context>` 时，将其作为本仓库/团队已验证的工程经验参考。\n",
                    )?;
                }
                println!("   ✓ [cursor] 已生成 {}，并在 Cursor Override OpenAI Base URL 填：{proxy_url}", rule_path.display());
            }
        }
    }

    // 4. 探测本地模型（离线 ONNX 目录 / 本机 Ollama）
    println!("\n4. 本地模型探测:");
    let onnx_dir = cwd.join("models").join("bge-small-zh-v1.5");
    if onnx_dir.join("model.onnx").is_file() {
        println!("   - 发现离线 ONNX 模型目录: {}", onnx_dir.display());
        if let Some(info) = &daemon_info {
            let _ = api_patch(
                info,
                "/embedding/config",
                &json!({
                    "provider": "onnx",
                    "enabled": true,
                    "model": "bge-small-zh-v1.5",
                    "modelDir": onnx_dir.to_string_lossy(),
                    "dimension": 512
                }),
            );
            println!("   - 已热切换本地 Daemon 为离线 ONNX 模式");
        }
    } else if !skip_ollama {
        if let Some(model) = detect_local_ollama_embed_model() {
            println!("   - 发现本机 Ollama 向量模型: {model}");
            if let Some(info) = &daemon_info {
                let dim = if model.contains("bge-m3") || model.contains("mxbai") { 1024 } else { 768 };
                let _ = api_patch(
                    info,
                    "/embedding/config",
                    &json!({
                        "provider": "local-http",
                        "enabled": true,
                        "baseUrl": "http://127.0.0.1:11434/v1",
                        "model": model,
                        "dimension": dim
                    }),
                );
                println!("   - 已自动配置并热切换本地 Daemon 连接本机 Ollama ({model})");
            }
        } else {
            println!("   - 未检测到 Ollama 向量模型或预装 ONNX，当前使用零依赖内置向量 + FTS5 BM25");
        }
    }

    println!("\n5. 完成！所有已接入 CLI 将共享同一份知微记忆库：");
    if let Some(info) = daemon_info {
        println!("   - 个人记忆中心: {}", info.console_url);
        println!("   - 历史会话一键回溯提炼: memoria distill --scan-all --commit");
    } else {
        println!("   - 请先启动本地守护进程: memoria-daemon");
    }
    Ok(())
}

fn merge_hooks_json(
    path: &std::path::Path,
    events: &[&str],
    command: &str,
    matcher: Option<&str>,
    dedup_marker: &str,
) -> Result<()> {
    let mut root: Value = if path.is_file() {
        let raw = std::fs::read_to_string(path)?;
        serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    };
    if !root.is_object() {
        root = json!({});
    }
    let hooks = root
        .as_object_mut()
        .unwrap()
        .entry("hooks")
        .or_insert_with(|| json!({}));
    if !hooks.is_object() {
        *hooks = json!({});
    }
    let hooks_obj = hooks.as_object_mut().unwrap();
    for &event_name in events {
        let arr = hooks_obj
            .entry(event_name)
            .or_insert_with(|| json!([]))
            .as_array_mut();
        if let Some(list) = arr {
            let already = list.iter().any(|entry| entry.to_string().contains(dedup_marker));
            if !already {
                let mut entry = json!({
                    "hooks": [{
                        "type": "command",
                        "command": command
                    }]
                });
                if let Some(m) = matcher {
                    entry.as_object_mut().unwrap().insert("matcher".into(), json!(m));
                }
                list.push(entry);
            }
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(&root)?)?;
    Ok(())
}

fn walk_jsonl(dir: &std::path::Path, max_files: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        if out.len() >= max_files {
            break;
        }
        if let Ok(rd) = std::fs::read_dir(cur) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().and_then(|s| s.to_str()) == Some("jsonl") {
                    // 跳过 CodeAgentCLI 的 *.feedback.jsonl 侧车文件（文档 §5.2）
                    let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    if fname.ends_with(".feedback.jsonl") {
                        continue;
                    }
                    out.push(p);
                    if out.len() >= max_files {
                        break;
                    }
                }
            }
        }
    }
    out
}

fn run_doctor(data_dir: Option<PathBuf>) -> Result<()> {
    println!("=== {} ({}) 本地健康体检 (Doctor) ===", brand::PRODUCT_NAME_ZH, brand::PRODUCT_NAME_EN);
    let cwd = std::env::current_dir().unwrap_or_default();
    let home = dirs::home_dir().unwrap_or_else(|| cwd.clone());

    // 1. Daemon
    match load_daemon_info(data_dir) {
        Ok(info) => match api_get(&info, "/dashboard") {
            Ok(d) => {
                println!("  [✓] Local Daemon 在线: {} (用户: {})", info.url, info.user_id);
                let s = &d["stats"];
                println!(
                    "  [✓] 本地 SQLite 正常: L1-Personal={} / L1-Repo={} / 向量={}",
                    s["l1PersonalCount"], s["l1RepoCount"], s["vectorCount"]
                );
                // 2. Embedding test
                match api_post(&info, "/embedding/test", &json!({})) {
                    Ok(r) if r["ok"].as_bool() == Some(true) => {
                        println!(
                            "  [✓] Embedding 推理正常: {} (dim={}, {:.2}ms)",
                            r["namespace"].as_str().unwrap_or("-"),
                            r["dimension"],
                            r["latencyMs"].as_f64().unwrap_or(0.0)
                        );
                    }
                    Ok(r) => {
                        println!("  [!] Embedding 不可用（已自动回退 BM25）: {}", r["error"].as_str().unwrap_or("-"));
                    }
                    Err(e) => println!("  [!] Embedding 测试失败: {e}"),
                }
            }
            Err(e) => println!("  [✕] Local Daemon 无响应 ({}): {e}", info.url),
        },
        Err(_) => println!("  [✕] 未找到 daemon.json，请先启动 `memoria-daemon`"),
    }

    // 3. CLI Hooks
    let check_hook = |name: &str, path: PathBuf, marker: &str| {
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if raw.contains(marker) {
                println!("  [✓] {name} Hooks 已挂载 ({})", path.display());
                return;
            }
        }
        println!("  [ ] {name} 未挂载（可运行 `memoria init` 一键配置）");
    };
    check_hook("Claude Code (项目)", cwd.join(".claude").join("settings.json"), "hook claude-code");
    check_hook("Claude Code (全局)", home.join(".claude").join("settings.json"), "hook claude-code");
    check_hook("CodeAgentCLI (~/.cac)", home.join(".cac").join("settings.json"), "hook codeagent");
    check_hook("Gemini CLI", cwd.join(".gemini").join("settings.json"), "hook gemini-cli");

    // 4. Local Ollama / ONNX
    if let Some(m) = detect_local_ollama_embed_model() {
        println!("  [✓] 本机 Ollama 在线，可用向量模型: {m}");
    } else {
        println!("  [-] 未检测到本机 Ollama 向量模型（可选）");
    }
    let onnx = cwd.join("models").join("bge-small-zh-v1.5").join("model.onnx");
    if onnx.is_file() {
        println!("  [✓] 离线 ONNX 模型已就绪: {}", onnx.display());
    } else {
        println!("  [-] 未检测到离线 ONNX 模型（可运行 scripts/fetch-local-model.ps1）");
    }
    Ok(())
}

fn detect_local_ollama_embed_model() -> Option<String> {
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(400))
        .timeout(Duration::from_millis(800))
        .build();
    let resp = agent.get("http://127.0.0.1:11434/api/tags").call().ok()?;
    let val: Value = resp.into_json().ok()?;
    let models = val.get("models")?.as_array()?;
    let preferred = ["bge-m3", "bge-small", "bge-large", "nomic-embed", "mxbai-embed", "embed"];
    for kw in preferred {
        for m in models {
            if let Some(name) = m.get("name").and_then(|n| n.as_str()) {
                if name.to_ascii_lowercase().contains(kw) {
                    return Some(name.to_string());
                }
            }
        }
    }
    None
}

/// 本地 MCP Server（JSON-RPC 2.0 over stdio），供 OpenCode / Codex / Cursor / Gemini 调用知微共享记忆。
fn run_mcp_server(data_dir: Option<PathBuf>) -> Result<()> {
    use std::io::{BufRead, Write};
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = std::io::BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // 兼容 Content-Length LSP 帧与换行分隔 JSON-RPC
        let payload = if let Some(len_str) = trimmed.strip_prefix("Content-Length:") {
            let content_len: usize = len_str.trim().parse().unwrap_or(0);
            // 读取直到空行
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
                    break;
                }
            }
            if content_len == 0 {
                continue;
            }
            let mut buf = vec![0u8; content_len];
            if reader.read_exact(&mut buf).is_err() {
                break;
            }
            String::from_utf8_lossy(&buf).to_string()
        } else {
            trimmed.to_string()
        };

        let Ok(req) = serde_json::from_str::<Value>(&payload) else {
            continue;
        };
        if let Some(resp) = handle_mcp_request(&req, data_dir.clone()) {
            let out = serde_json::to_string(&resp)?;
            writeln!(writer, "{out}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

fn handle_mcp_request(req: &Value, data_dir: Option<PathBuf>) -> Option<Value> {
    let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let id = req.get("id").cloned();
    // Notification 没有 id，不返回响应
    if method.starts_with("notifications/") || id.is_none() {
        return None;
    }
    let id = id.unwrap();

    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "memoria",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "ping" => Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "tools": [
                    {
                        "name": "memoria_search",
                        "description": "检索知微(Memoria)本地及团队工程记忆，返回最相关的历史避坑、架构决策与排障经验。",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "query": { "type": "string", "description": "当前任务描述、报错信息或关键词" },
                                "repoId": { "type": "string", "description": "可选：项目或仓库名" },
                                "topK": { "type": "integer", "description": "返回条数，默认 5" }
                            },
                            "required": ["query"]
                        }
                    },
                    {
                        "name": "memoria_add",
                        "description": "将一条经过验证的工程经验、避坑方案或规范沉淀到知微(Memoria)本地记忆库。",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "title": { "type": "string", "description": "简洁标题" },
                                "problem": { "type": "string", "description": "问题现象或触发场景" },
                                "rootCause": { "type": "string", "description": "可选：根本原因" },
                                "solution": { "type": "string", "description": "具体可执行的解决方案" },
                                "antiPattern": { "type": "string", "description": "可选：反模式提醒" },
                                "repoId": { "type": "string", "description": "可选：所属项目名（留空存入个人通用库）" },
                                "memoryType": { "type": "string", "enum": ["TROUBLESHOOTING", "EXPERIENCE", "CONSTRAINT", "CONVENTION", "PREFERENCE"] }
                            },
                            "required": ["title", "problem", "solution"]
                        }
                    },
                    {
                        "name": "memoria_list",
                        "description": "列出知微(Memoria)本地记忆库中的工程经验。",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "q": { "type": "string", "description": "可选：筛选关键词" }
                            }
                        }
                    }
                ]
            }
        })),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
            let tool_name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let text = execute_mcp_tool(tool_name, &args, data_dir);
            Some(json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "content": [{ "type": "text", "text": text }]
                }
            }))
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": format!("Method not found: {method}") }
        })),
    }
}

fn execute_mcp_tool(tool_name: &str, args: &Value, data_dir: Option<PathBuf>) -> String {
    let info = match load_daemon_info(data_dir) {
        Ok(i) => i,
        Err(e) => return format!("知微本地服务未启动：{e}"),
    };
    match tool_name {
        "memoria_search" => {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let cwd = std::env::current_dir().unwrap_or_default();
            let ws = inspect_workspace(&cwd);
            let repo_id = args
                .get("repoId")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string())
                .or(ws.repo_id);
            let top_k = args.get("topK").and_then(|v| v.as_u64()).unwrap_or(5);
            match api_post(
                &info,
                "/retrieve",
                &json!({
                    "query": query,
                    "repoId": repo_id,
                    "techStack": ws.tech_stack,
                    "topK": top_k
                }),
            ) {
                Ok(res) => {
                    if let Some(inj) = res["injection"].as_str().filter(|s| !s.trim().is_empty()) {
                        inj.to_string()
                    } else {
                        "未检索到匹配的工程记忆。".into()
                    }
                }
                Err(e) => format!("检索失败：{e}"),
            }
        }
        "memoria_add" => {
            let title = args.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
            let problem = args.get("problem").and_then(|v| v.as_str()).unwrap_or("").trim();
            let solution = args.get("solution").and_then(|v| v.as_str()).unwrap_or("").trim();
            let repo_id = args
                .get("repoId")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_string());
            let pool = if repo_id.is_some() { Pool::L1Repo } else { Pool::L1Personal };
            let mtype: MemoryType = args
                .get("memoryType")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse().ok())
                .unwrap_or(MemoryType::Experience);
            let draft = MemoryDraft {
                pool: Some(pool),
                memory_type: Some(mtype),
                title: title.into(),
                problem: problem.into(),
                root_cause: args.get("rootCause").and_then(|v| v.as_str()).map(|s| s.to_string()),
                solution: solution.into(),
                anti_pattern: args.get("antiPattern").and_then(|v| v.as_str()).map(|s| s.to_string()),
                repo_id,
                ..Default::default()
            };
            match serde_json::to_value(draft).and_then(|v| Ok(v)) {
                Ok(body) => match api_post(&info, "/memories", &body) {
                    Ok(saved) => format!(
                        "已保存记忆：{} (id={})",
                        saved["title"].as_str().unwrap_or(title),
                        saved["id"].as_str().unwrap_or("")
                    ),
                    Err(e) => format!("保存记忆失败：{e}"),
                },
                Err(e) => format!("序列化失败：{e}"),
            }
        }
        "memoria_list" => {
            let q = args.get("q").and_then(|v| v.as_str()).unwrap_or("").trim();
            let path = if q.is_empty() {
                "/memories".to_string()
            } else {
                format!("/memories?q={q}")
            };
            match api_get(&info, &path) {
                Ok(val) => {
                    let arr = val.as_array().cloned().unwrap_or_default();
                    if arr.is_empty() {
                        return "当前暂无已保存的工程记忆。".into();
                    }
                    arr.iter()
                        .take(20)
                        .map(|m| {
                            format!(
                                "- [{}] {} — {}",
                                m["memoryType"].as_str().unwrap_or("EXPERIENCE"),
                                m["title"].as_str().unwrap_or(""),
                                m["solution"].as_str().unwrap_or("")
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                }
                Err(e) => format!("列表查询失败：{e}"),
            }
        }
        _ => format!("未知工具：{tool_name}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_hook_cli_forms() {
        // 兼容 Web UI 写入的 `memoria hook --event UserPromptSubmit`
        let c1 = Cli::try_parse_from(["memoria", "hook", "--event", "UserPromptSubmit"]).unwrap();
        assert!(matches!(c1.cmd, Cmd::Hook { event: Some(ref e), subagent: None, .. } if e == "UserPromptSubmit"));

        // 兼容 `memoria hook codeagent --hook-input stdin --event UserPromptSubmit`
        let c2 = Cli::try_parse_from([
            "memoria",
            "hook",
            "codeagent",
            "--hook-input",
            "stdin",
            "--event",
            "UserPromptSubmit",
        ])
        .unwrap();
        assert!(matches!(
            c2.cmd,
            Cmd::Hook { event: Some(ref e), subagent: Some(HookAgent::Codeagent), .. } if e == "UserPromptSubmit"
        ));

        // 兼容 `memoria hook claude-code`
        let c3 = Cli::try_parse_from(["memoria", "hook", "claude-code"]).unwrap();
        assert!(matches!(c3.cmd, Cmd::Hook { subagent: Some(HookAgent::ClaudeCode), .. }));

        // 兼容 `memoria mcp`
        let c4 = Cli::try_parse_from(["memoria", "mcp"]).unwrap();
        assert!(matches!(c4.cmd, Cmd::Mcp));
    }

    #[test]
    fn mcp_initialize_and_tools_list_work() {
        let init = handle_mcp_request(
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            None,
        )
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "memoria");

        let list = handle_mcp_request(
            &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
            None,
        )
        .unwrap();
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn merges_codeagent_and_claude_hooks_idempotently() {
        let dir = std::env::temp_dir().join(format!("memoria-init-test-{}", new_id()));
        let cac = dir.join(".cac").join("settings.json");
        std::fs::create_dir_all(cac.parent().unwrap()).unwrap();
        std::fs::write(
            &cac,
            r#"{"model":"Glm-5.3","enterprise":{"activeProvider":"panshi"},"hooks":{"PreToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"existing"}]}]}}"#,
        )
        .unwrap();

        merge_hooks_json(
            &cac,
            &["UserPromptSubmit", "PostToolUse", "SessionStart"],
            "memoria hook codeagent --hook-input stdin",
            Some("*"),
            "hook codeagent",
        )
        .unwrap();
        merge_hooks_json(
            &cac,
            &["UserPromptSubmit", "PostToolUse", "SessionStart"],
            "memoria hook codeagent --hook-input stdin",
            Some("*"),
            "hook codeagent",
        )
        .unwrap();

        let v: Value = serde_json::from_str(&std::fs::read_to_string(&cac).unwrap()).unwrap();
        assert_eq!(v["model"], "Glm-5.3");
        assert_eq!(v["enterprise"]["activeProvider"], "panshi");
        assert_eq!(v["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
        assert_eq!(v["hooks"]["UserPromptSubmit"].as_array().unwrap().len(), 1);
        assert_eq!(v["hooks"]["UserPromptSubmit"][0]["matcher"], "*");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
