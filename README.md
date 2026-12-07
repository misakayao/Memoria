# 知微 · Memoria

> **Memoria – AI Engineering Memory System**
> 面向 AI Coding 的自进化记忆与知识协同系统

**让经验沉淀，让知识流动，让智能进化。**

*一人踩坑，多人免疫；一次积累，持续复用。*

🌐 **在线演示主页（GitHub Pages）**：https://misakayao.github.io/Memoria/

---

## 四域五池（The Memoria Spectrum）

知微把“三层五池”记忆模型映射为四个品牌知识域，知识沿着证据链从个人逐级流向组织：

| 品牌域 | 中文 | 记忆池 | 存储 | 可见范围 |
|---|---|---|---|---|
| **Personal Memory** | 个人记忆 | `L1-Personal` | 本地 SQLite | 仅本人 |
| **Repository Memory** | 仓库记忆 | `L1-Repo`（个人仓库笔记）· `L2-Repo`（共享仓库知识） | 本地 / 服务端 | 本人+仓库 / 授权仓库成员 |
| **Team Knowledge** | 团队知识 | `L2-Team` | 服务端 PostgreSQL | 授权团队成员 |
| **Organization Wisdom** | 组织智慧 | `L3-Org` | 服务端 PostgreSQL | 授权组织成员 |

```text
L0 工程轨迹 ──▶ Personal Memory ──▶ Repository Memory ──▶ Team Knowledge ──▶ Organization Wisdom
 (本地原始)        (L1-Personal)     (L1-Repo → L2-Repo)        (L2-Team)              (L3-Org)
```

晋升必须同时满足：问题相似 ∧ 解法一致 ∧ 独立证据 ∧ 工程验证 ∧ 适用范围明确 ∧ 冲突检查通过 ∧ 安全检查通过。

## 当前进度：Phase 1 + Phase 2 + Phase 3（全链路闭环已就绪）

| 模块 | 状态 | 说明 |
|---|---|---|
| `memoria-core` | ✅ | MemoryUnit、五池、可信度、生命周期状态机、约束优先级、AgentEvent |
| `memoria-security` | ✅ | DLP 敏感信息检测与脱敏 |
| `memoria-context` | ✅ | Tree-sitter 多语言 AST（Rust/TS/TSX/Python/Go/Java）、错误码、技术栈、Git 仓库识别 |
| `memoria-embedding` | ✅ | OpenAI 兼容远程向量（Ollama/vLLM/BGE-M3）、可选 `--features fastembed` ONNX、`HttpReranker` |
| `memoria-retrieval` | ✅ | 中英文/代码标识符分词、Exact、BM25、Dense、RRF、冲突裁决、Token Budget |
| `memoria-storage` | ✅ | 本地 SQLite+FTS5+Outbox 重试 与 生产级 PostgreSQL + pgvector + RLS 驱动 |
| `memoria-governance` | ✅ | 状态转换校验、晋升门禁、证据独立性、记忆价值、L3 跨团队泛化、派生级联回滚 |
| `memoria-distill` | ✅ | 确定性规则提取 + 可插拔 `LlmExtractor`（自动降级回退）+ Knowledge→Skill 固化 |
| `memoria-organization` | ✅ | Platform → Org → Team → Repo 模型、9 角色 RBAC+ABAC、策略继承、审计 |
| `memoria-sync` | ✅ | `PromotionPackage` 协议、问题+解法双重聚类指纹、远程联合检索客户端 |
| `memoria-daemon` | ✅ | Axum Local API + Outbox 指数退避 Worker + 透明 LLM Proxy (`/proxy/v1/*`) + `/metrics` |
| `memoria-server` | ✅ | Enterprise Server（OIDC RS256 JWKS + HS256、PostgreSQL+pgvector、Canary、L3、Skills、`/metrics`） |
| `memoria-cli` | ✅ | `memoria` 命令行（含 `skill` 固化）+ Claude Code Hooks 适配器 |
| `frontend/apps/local-console` | ✅ | React 个人记忆中心（`/memory`） |
| `frontend/apps/enterprise-console` | ✅ | React 企业知识治理平台（`/console`，含 L3 泛化与 Skills 能力库） |
| `eval/benchmark/run_eval.py` | ✅ | Golden Benchmark 量化评测（Recall@5 / Precision@5 / 拒答率 / 隔离率 / P95 延迟） |

## 快速开始

```powershell
# 1. 构建
cargo build --release

# 2. 启动本地守护进程（仅监听 127.0.0.1）
./target/release/memoria-daemon

# 3. 使用 CLI
./target/release/memoria status
./target/release/memoria add --pool l1-repo --type troubleshooting `
    --title "连接池耗尽" --problem "HikariPool 连接获取超时" `
    --solution "在 finally 中关闭连接" --tag spring-boot
./target/release/memoria search "连接池 超时"
./target/release/memoria console     # 打开个人记忆中心
# 4. 启动企业服务端（Phase 2 团队共享与治理平台）
./target/release/memoria-server --bind 127.0.0.1:8080
# 打开 http://127.0.0.1:8080/console 进入企业知识治理平台

# 5. 让本地 Daemon 接入企业服务端（启用 L1 + L2/L3 联合检索与晋升同步）
./target/release/memoria-daemon `
    --server-url http://127.0.0.1:8080 `
    --server-token <JWT> `
    --org-id <ORG_ID> --team-id <TEAM_ID>
```

### 接入 Claude Code（无感采集 + 自动注入）

在 `.claude/settings.json` 中配置 hooks，参见 [docs/integration/claude-code.md](docs/integration/claude-code.md)。

### 本地管理端

```powershell
cd frontend
npm install
npm run build        # 产物 frontend/apps/local-console/dist 由 daemon 在 /memory 下托管
```

## 目录结构

```text
crates/      Rust 领域与能力 crate
apps/        memoria-daemon / memoria-cli
frontend/    React + TypeScript 管理端
migrations/  SQLite / PostgreSQL 迁移脚本
eval/        Golden Benchmark 数据集
docs/        品牌、架构、ADR、接入文档
```

## 设计文档

完整设计见 [系统设计文档.md](系统设计文档.md)，品牌规范见 [docs/brand.md](docs/brand.md)，架构决策见 [docs/adr](docs/adr/README.md)。

## License

Apache-2.0
