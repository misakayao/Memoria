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
    /// 一键接入向导：自动配置 Claude Code Hooks、探测本机 Ollama/ONNX 模型并检查工作区
    Init {
        /// 写入全局 ~/.claude/settings.json（默认写入当前项目 .claude/settings.json）
        #[arg(long, default_value_t = false)]
        global: bool,
        /// 指定项目目录（默认当前目录）
        #[arg(long)]
        project: Option<PathBuf>,
        /// 跳过自动探测本机 Ollama 模型
        #[arg(long, default_value_t = false)]
        skip_ollama: bool,
    },
    /// 查看 Daemon 状态与 Dashboard 统计
    Status,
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
        /// 关联仓库标识（默认自动识别当前目录）
        #[arg(long)]
        repo: Option<String>,
        /// 确认将提炼结果写入本地 L1 记忆库（不加时仅预览）
        #[arg(long, default_value_t = false)]
        commit: bool,
    },
    /// Agent 生命周期 Hook 适配器（静默降级，始终以 0 退出）
    Hook {
        #[command(subcommand)]
        agent: HookAgent,
    },
}

#[derive(Subcommand)]
enum HookAgent {
    /// 适配 Claude Code Lifecycle Hooks（从 stdin 读取 JSON）
    ClaudeCode,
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
    let cli = Cli::parse();
    // Hook 模式保证零摩擦降级：任何错误都静默退出 0，不阻塞 Agent
    if let Cmd::Hook { agent } = cli.cmd {
        match agent {
            HookAgent::ClaudeCode => {
                let _ = handle_claude_code_hook(cli.data_dir);
            }
        }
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
        skip_ollama,
    } = cli.cmd
    {
        return run_init(cli.data_dir, global, project, skip_ollama);
    }

    let info = load_daemon_info(cli.data_dir)?;
    match cli.cmd {
        Cmd::Init { .. } => unreachable!(),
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
            } else if scan_claude {
                let claude_root = dirs::home_dir()
                    .unwrap_or_default()
                    .join(".claude")
                    .join("projects");
                let mut found = 0usize;
                let mut created_total = 0usize;
                if claude_root.is_dir() {
                    for entry in walk_jsonl(&claude_root, 20) {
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
                                        "- {} → 提炼 {} 条候选{}",
                                        entry.display(),
                                        p_cnt,
                                        if commit { format!("（已入库 {c_cnt} 条）") } else { "（预览，加 --commit 入库）".into() }
                                    );
                                }
                            }
                        }
                    }
                }
                println!("共扫描 {found} 个 Claude Code 历史会话，累计入库 {created_total} 条记忆。");
            } else {
                // 未指定参数时列出本地已有 L0 会话
                let sessions = api_get(&info, "/sessions")?;
                println!("{}", serde_json::to_string_pretty(&sessions)?);
                println!("\n用法示例：\n  memoria distill --session <SESSION_ID> --commit\n  memoria distill --file ./chat.md --commit\n  memoria distill --scan-claude --commit");
            }
        }
        Cmd::Hook { .. } => unreachable!(),
    }
    Ok(())
}

/// Claude Code Lifecycle Hook 适配器：
/// - `UserPromptSubmit`: 检索相关记忆并输出 `<memoria-context>` 到 stdout；同时记录 L0 事件
/// - `PostToolUse`: 记录工具执行 / 文件变更 / 测试结果事件
/// - `Stop`: 记录 `SessionEnded`，触发规则蒸馏
fn handle_claude_code_hook(data_dir: Option<PathBuf>) -> Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    if input.trim().is_empty() {
        return Ok(());
    }
    let v: Value = serde_json::from_str(&input)?;
    let info = load_daemon_info(data_dir)?;
    let hook_event = v
        .get("hook_event_name")
        .or_else(|| v.get("hookEventName"))
        .and_then(|x| x.as_str())
        .unwrap_or("");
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
        "UserPromptSubmit" => {
            let prompt = v.get("prompt").and_then(|x| x.as_str()).unwrap_or("");
            let ev = AgentEvent {
                event_id: new_id(),
                user_id: info.user_id.clone(),
                team_id: None,
                repo_id: ws.repo_id.clone(),
                session_id: session_id.clone(),
                task_id: None,
                agent_type: "claude-code".into(),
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
                        agent_type: "claude-code".into(),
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
        "PostToolUse" => {
            let tool = v.get("tool_name").and_then(|x| x.as_str()).unwrap_or("");
            let event_type = match tool {
                "Edit" | "Write" | "MultiEdit" => EventType::FileChanged,
                "Bash" => EventType::ToolCompleted,
                _ => EventType::ToolCompleted,
            };
            let ev = AgentEvent {
                event_id: new_id(),
                user_id: info.user_id.clone(),
                team_id: None,
                repo_id: ws.repo_id,
                session_id,
                task_id: None,
                agent_type: "claude-code".into(),
                event_type,
                timestamp: Utc::now(),
                payload: v,
            };
            let _ = api_post(&info, "/events", &serde_json::to_value(ev)?);
        }
        "Stop" => {
            let ev = AgentEvent {
                event_id: new_id(),
                user_id: info.user_id.clone(),
                team_id: None,
                repo_id: ws.repo_id,
                session_id,
                task_id: None,
                agent_type: "claude-code".into(),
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

/// P0 一键接入向导：无损合并 Claude Code Hooks + 探测本机 Ollama / 离线 ONNX 模型。
fn run_init(
    data_dir: Option<PathBuf>,
    global: bool,
    project: Option<PathBuf>,
    skip_ollama: bool,
) -> Result<()> {
    println!("=== {} ({}) 一键接入向导 ===", brand::PRODUCT_NAME_ZH, brand::PRODUCT_NAME_EN);
    let cwd = project.unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let ws = inspect_workspace(&cwd);
    println!("1. 工作区识别:");
    println!("   - 仓库标识 : {}", ws.repo_id.as_deref().unwrap_or("（非 Git 仓库）"));
    println!("   - 技术栈   : {}", if ws.tech_stack.is_empty() { "未检测到".into() } else { ws.tech_stack.join(", ") });

    // 2. 写入 Claude Code settings.json（无损合并）
    let settings_path = if global {
        dirs::home_dir()
            .unwrap_or_else(|| cwd.clone())
            .join(".claude")
            .join("settings.json")
    } else {
        cwd.join(".claude").join("settings.json")
    };
    let hook_cmd = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(|s| format!("\"{s}\" hook claude-code")))
        .unwrap_or_else(|| "memoria hook claude-code".into());
    merge_claude_hooks(&settings_path, &hook_cmd)?;
    println!("2. Claude Code Hooks 已自动配置:");
    println!("   - 文件路径 : {}", settings_path.display());
    println!("   - 挂载事件 : UserPromptSubmit, PostToolUse, Stop");

    // 3. 探测本地模型（离线 ONNX 目录 / 本机 Ollama）
    println!("3. 本地模型探测:");
    let daemon_info = load_daemon_info(data_dir).ok();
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
            println!("   - 如需真语义向量，可在个人记忆中心「Embedding 与索引」一键切换，或运行 scripts/fetch-local-model.ps1");
        }
    }

    println!("\n4. 下一步:");
    if let Some(info) = daemon_info {
        println!("   - 个人记忆中心已就绪: {}", info.console_url);
        println!("   - Cursor / OpenCode / Aider 透明代理地址: {}/proxy/v1", info.url);
    } else {
        println!("   - 请先启动本地守护进程: memoria-daemon");
        println!("   - 启动后运行 `memoria console --open` 打开个人记忆中心");
    }
    Ok(())
}

fn merge_claude_hooks(path: &std::path::Path, command: &str) -> Result<()> {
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
    for event_name in ["UserPromptSubmit", "PostToolUse", "Stop"] {
        let arr = hooks_obj
            .entry(event_name)
            .or_insert_with(|| json!([]))
            .as_array_mut();
        if let Some(list) = arr {
            let already = list.iter().any(|entry| entry.to_string().contains("hook claude-code"));
            if !already {
                list.push(json!({
                    "hooks": [{
                        "type": "command",
                        "command": command
                    }]
                }));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_claude_hooks_idempotently() {
        let dir = std::env::temp_dir().join(format!("memoria-init-test-{}", new_id()));
        let p = dir.join(".claude").join("settings.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, r#"{"theme":"dark","hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo hi"}]}]}}"#).unwrap();

        merge_claude_hooks(&p, "memoria hook claude-code").unwrap();
        merge_claude_hooks(&p, "memoria hook claude-code").unwrap();

        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2);
        assert_eq!(v["hooks"]["UserPromptSubmit"].as_array().unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
