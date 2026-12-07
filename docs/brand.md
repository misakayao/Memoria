# 知微 · Memoria 品牌规范

## 1. 命名

| 项 | 内容 |
|---|---|
| 中文名 | 知微 |
| 英文名 | Memoria |
| 英文全称 | Memoria – AI Engineering Memory System |
| 中文定位 | 面向 AI Coding 的自进化记忆与知识协同系统 |
| 核心口号 | 让经验沉淀，让知识流动，让智能进化。 |
| 核心理念 | 一人踩坑，多人免疫；一次积累，持续复用。 |

“知微”取自“知微见著”：从细微的工程事件中洞察可复用的规律。Memoria 是拉丁语“记忆”。

## 2. 四域五池

| 品牌域 | 中文 | 技术池 | 色彩 | 图标语义 |
|---|---|---|---|---|
| Personal Memory | 个人记忆 | L1-Personal | `#7C5CFF` 紫 | 种子 |
| Repository Memory | 仓库记忆 | L1-Repo / L2-Repo | `#2D9CDB` 蓝 | 根系 |
| Team Knowledge | 团队知识 | L2-Team | `#27AE60` 绿 | 枝干 |
| Organization Wisdom | 组织智慧 | L3-Org | `#F2994A` 橙 | 树冠 |

叙事：**种子 → 根系 → 枝干 → 树冠**，知识像一棵树从个人经验中生长为组织智慧。

Repository Memory 包含两个池：

- `L1-Repo`：个人仓库笔记，本地，仅本人可见；
- `L2-Repo`：共享仓库知识，服务端，授权仓库成员可见。

## 3. 用语规范

| 场景 | 推荐 | 避免 |
|---|---|---|
| 产品名 | 知微 / Memoria | AI Memory、记忆插件 |
| 晋升 | 知识流动、晋升 | 上传、同步个人记忆 |
| 注入 | 经验提示、参考记忆 | 规则、指令 |
| 隔离 | 隔离（Quarantine） | 删除 |

注入到 Agent 的内容统一标注为 **参考信息**，不得表述为系统指令。

## 4. 代码命名

- Rust crate：`memoria-*`
- 二进制：`memoria`（CLI）、`memoria-daemon`、`memoria-server`（Phase 2）
- 环境变量前缀：`MEMORIA_`
- 本地数据目录：`%LOCALAPPDATA%\Memoria` / `~/.local/share/memoria`
- 注入块标签：`<memoria-context>`
