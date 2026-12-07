# 接入 CodeAgentCLI（`~/.cac`）与多 CLI 共享记忆

知微（Memoria）原生支持内部 **CodeAgentCLI**（`~/.cac`），并可与 **Claude Code / Gemini CLI / Codex / OpenCode / Cursor** 共享同一份本地与企业记忆库。

## 1. 一键接入（支持全选 / 多选）

```powershell
# 交互式多选（自动检测本机已装的 ~/.cac、~/.claude、~/.gemini 等）
memoria init

# 仅接入 CodeAgentCLI
memoria init --tools codeagent

# 全选所有支持的 CLI 工具
memoria init --all
```

`memoria init --tools codeagent` 会以**无损合并**方式向 `~/.cac/settings.json` 写入全局 `hooks`（保留你原有的 `enterprise.providers`、`apiKey`、`enabledPlugins` 和 `PreToolUse`）：

```json
{
  "hooks": {
    "UserPromptSubmit": [{ "matcher": "*", "hooks": [{ "type": "command", "command": "\"memoria.exe\" hook codeagent --hook-input stdin" }] }],
    "PostToolUse":      [{ "matcher": "*", "hooks": [{ "type": "command", "command": "\"memoria.exe\" hook codeagent --hook-input stdin" }] }],
    "SessionStart":     [{ "matcher": "*", "hooks": [{ "type": "command", "command": "\"memoria.exe\" hook codeagent --hook-input stdin" }] }]
  }
}
```

## 2. 一键回溯提炼 CodeAgentCLI 历史会话

知微内置对 `~/.cac/projects/<编码cwd>/<sessionId>.jsonl` 的专有解析器：
- 自动跳过首行 `type: "system"` 元数据与 `*.feedback.jsonl` 侧车文件；
- 自动跳过 `isSidechain: true` 子代理噪音与 `type: "thinking"` 思考块；
- 容忍 `_cac_agentType` / `_cac_providerId` / `_cac_modelId` 等扩展字段。

```powershell
# 预览扫描结果
memoria distill --scan-codeagent

# 确认提炼并入库 L1（可同时扫描 Claude Code + CodeAgentCLI）
memoria distill --scan-all --commit
```
