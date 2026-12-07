# 接入 Claude Code（无感采集 + 自动注入）

知微通过 Claude Code 的 Lifecycle Hooks 实现**零工具 Schema 预算占用**的无感接入：

- `UserPromptSubmit`：自动结合当前仓库、技术栈和 Prompt 检索相关记忆，输出 `<memoria-context>` 注入上下文；
- `PostToolUse`：自动采集文件变更与命令执行结果至本地 L0；
- `Stop`：会话结束时触发确定性规则蒸馏（如 `Fail → Change → Pass` 跃迁），沉淀为 L1 候选记忆。

当 `memoria-daemon` 未启动或超时时，`memoria hook claude-code` 自动静默降级并以状态码 `0` 退出，不影响 Agent 正常工作。

## 配置步骤

1. 构建并安装 `memoria-daemon` 和 `memoria` 到 PATH（或使用绝对路径）。
2. 启动本地守护进程：`memoria-daemon`。
3. 在项目或全局 `.claude/settings.json` 中添加：

```json
{
  "hooks": {
    "UserPromptSubmit": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "memoria hook claude-code"
          }
        ]
      }
    ],
    "PostToolUse": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "memoria hook claude-code"
          }
        ]
      }
    ],
    "Stop": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "memoria hook claude-code"
          }
        ]
      }
    ]
  }
}
```
