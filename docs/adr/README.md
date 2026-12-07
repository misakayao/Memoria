# 架构决策记录（ADR）

ADR-001 ~ ADR-021 见《系统设计文档》第 20 章。本目录记录开发启动后新增或细化的决策。

| 编号 | 决策 | 结论 |
|---|---|---|
| ADR-022 | 品牌与命名 | 产品名“知微 Memoria”，crate 统一使用 `memoria-*` 前缀替代设计文档中的 `memory-*` |
| ADR-023 | 本地 L1 表结构 | L1-Personal 与 L1-Repo 合并为单表 `l1_memories`，以 `pool` 列 + CHECK 约束区分，简化检索与迁移；隔离由查询层强制 `user_id`/`repo_id` 过滤 |
| ADR-024 | 中文 BM25 | 写入 FTS5 前在应用层预分词（CJK 单字 + 双字 gram、代码标识符 camel/snake 拆分），FTS5 使用 `unicode61` 仅做空白切分 |
| ADR-025 | Phase 1 Embedding | 默认提供无模型依赖的 Feature-Hashing Embedder（`hash-256-v1`）保证 Dense 通道可用；FastEmbed-rs/BGE 作为可选 Provider 接入，向量按 `model_id` 隔离命名空间 |
| ADR-026 | Agent 接入 | Phase 1 优先 Claude Code Lifecycle Hooks：`memoria hook claude-code` 读取 stdin 事件 → Daemon；`UserPromptSubmit` 阶段输出 `<memoria-context>` 实现无感注入；任何错误均静默降级并以 0 退出 |
| ADR-027 | Local API 鉴权 | 启动时生成随机 Token 写入 `daemon.json`（仅当前用户可读）；API 需 `Authorization: Bearer`；校验 Host 与 Origin 防 DNS Rebinding/CSRF；控制台通过 URL fragment 传递 Token |
| ADR-028 | 规则提取优先 | Phase 1 默认使用确定性规则提取器（Fail→Pass 状态跃迁），LLM 提取器通过 `MemoryExtractor` trait 可插拔，模型输出仅作提议，由治理引擎裁决 |
