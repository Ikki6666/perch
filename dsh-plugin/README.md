# Perch DSH Observer

DeepSeek Harness 的可选只读观察插件。它监听官方 `session/event`，把轮次、
审批与 `ask_user_question` 生命周期写入 `~/.agent-hub/dsh-events.jsonl`，
供 Perch 增量读取。插件不上传数据、不修改会话，也不提供审批或控制能力。
每条事件只附带当前进程的终端身份白名单字段（如 `TERM_PROGRAM`、iTerm/tmux/kitty
标识），用于点击任务时区分 DSH Desktop 与终端 CLI；不会读取命令行、环境变量全集或会话正文。

Perch 不自动安装此插件。确认需要更精确的等待态后，再对目标 profile 执行：

```sh
dsh plugin --profile desktop add /path/to/agent-hub/dsh-plugin
```

重启 DeepSeek Harness 后生效。卸载：

```sh
dsh plugin --profile desktop remove agent-hub-dsh-observer
```

`--profile desktop` 由 DSH Desktop 管理，终端里安装的其他 `dsh` 版本会拒绝该 profile。
请先在 DSH 菜单「管理 dsh 命令…」安装/修复 Desktop 命令；如菜单提示它被另一版本遮蔽，
请使用菜单中显示的完整命令路径替换上面的 `dsh`，不要移除用户已有的 CLI。

即使不安装插件，Perch 仍可只读 DSH 会话投影，识别运行、完成和
`ask_user_question`；审批提示需要该插件。
