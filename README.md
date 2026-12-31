# Perch · 栖伴

Perch 栖伴是面向 macOS 的本地多 Agent 桌面任务中心。它在右下角以一枚可选择的伙伴头像常驻
（内置十种小动物，也支持上传自定义图片），
展开后用极简列表展示 Codex、WorkBuddy、DeepSeek Harness（DSH）、Pi、OpenCode 和 Claude Code 的任务状态，
点击即可回到对应客户端或恢复 CLI 会话。项目基于 MIT 许可的
[agent-companion](https://github.com/changexbc/agent-companion) 二次开发，保留其成熟的
Tauri 2、React、Rust 本地采集器、非激活悬浮面板与可扩展接入层。

<p>
  <img src="docs/images/agent-hub-capsule.jpg" alt="Perch 栖伴右下角伙伴头像与双侧数量角标" width="120">
  <img src="docs/images/agent-hub-expanded.jpg" alt="Perch 栖伴任务列表与 Agent 快速切换" width="360">
</p>

## 已实现

- 默认只显示右下角伙伴头像，左上角是进行中数量、右上角是已完成数量；点击才展开纵向任务列表。
  头像、展开面板和标题区都可拖动，越过手势阈值后使用 AppKit 原生移动，并在停止拖动后原子保存位置；
  支持折叠、浅色/深色外观、
  全局置顶、跨 Space、多显示器原生点坐标保存与避免跨屏误吸附、点击穿透。
- “外观 → 显示”提供 55%–100% 的悬浮窗透明度滑杆，按 5% 步进并实时作用于原生窗口
  `alphaValue`，设置保存在本机，重启后恢复。
- 用颜色和轻量动效区分执行中、等待审批、等待回复、已完成、执行失败和未连接。
- 点击任务会按真实宿主跳转：桌面端会话走原会话深链，终端 CLI 会话返回原终端，并尽可能使用
  iTerm、tmux、kitty、WezTerm 的精确标识；T3 Code / Orca 宿主回到对应应用。点击“已完成”
  任务并成功跳转后会结束该轮监听；同一会话产生新轮次时仍会重新出现。Pi / OpenCode 不记录
  原终端标签页，点击后会在新 Terminal 窗口恢复同一条会话，不会误跳桌面端。
- 完成数量增加时，伙伴头像会做一次呼吸放大与光晕扩散，提示新的完成事件。
- 菜单栏可独立选择栖伴、小猫、星芒或爪印图标，并分别开关 `↗` 进行中与 `✓`
  已完成数量。数量渲染为图标右侧上下两行的紧凑模板图，不依赖会被 `NSStatusItem` 裁切的纯文本换行，
  并随设置和任务快照实时更新。
- 设置中心按本机证据自动发现 Agent：扫描 `/Applications` 与 `~/Applications` 及下一层子目录，
  按 Bundle ID 做合并的 Spotlight 兜底，再检查 PATH、Homebrew、NVM/FNM/asdf/mise 等 CLI、
  配置/数据目录和环境变量指定路径。只展示已适配的 Agent，每个 Agent 一行集中列出它的
  监听开关、快速切换开关（仅支持的客户端）和接入状态/操作；本机有 Magpie 时还会执行一次
  只读 `magpie agents` 合并其内置与插件 Agent 结果。
- 设置窗口采用类似原生 macOS 偏好设置的侧栏布局：左侧分组导航“外观 / Agent / 通知 / 高级”，
  右侧为白色内容区；每个入口只显示相关设置，导航与保存状态固定，设置窗口尺寸为 1040×760。
- 每个任务只用标题和一句上下文，不再堆叠来源、项目、状态等多段小字；Codex、WorkBuddy、
  DSH、Pi、OpenCode、Claude Code 分别使用蓝紫、翠绿、紫罗兰、暖橙、石墨灰、琥珀主题的图标底与状态点。
- 同一状态组内按当前轮次开始时间（用户提交内容）倒序排列；模型步骤、工具调用等后续活动只刷新
  “刚刚”和最后活跃时间，不会让任务顺序反复跳动。等待、运行、完成等状态分组仍按状态优先级排列。
- 任务标题旁提供可配置的 Agent 快捷按钮：默认 Codex、WorkBuddy、DeepSeek Harness，
  点击直接唤起对应桌面客户端；可在设置 → Agent 中为每个客户端单独开关快速切换并调整顺序。
- WorkBuddy 仅使用原生 Hooks，不读取 `workbuddy.db`、SQLite WAL 或运行日志；状态、等待请求与
  通知全部从 10 个生命周期 Hook 事件产生。
- WorkBuddy 在任务完成约 60 秒后补发的 `Notification(idle_prompt)` / `auth_success`
  不属于新任务或等待确认，会被直接忽略，不会重新唤醒已点击移除的任务。
- WorkBuddy 对同一次权限确认会同时发出 `PermissionRequest` 与
  `Notification(permission_prompt)`；Perch 会合并为一个等待项，并在工具继续执行时清除，
  避免批准后仍停留在“等待回复”。`Stop` 会按 `stop_reason` 区分完成、失败与中止，
  延迟的 `SessionEnd` 不会覆盖已经完成的成功/失败/中止状态。
- DSH 可在不改配置时只读观察 `~/.dsh/storages/session_projcache`，识别运行、完成和
  `ask_user_question`；随应用附带一个可选只读插件，用官方 `session/event` 补充审批识别。
- Pi 以只读方式增量读取 `~/.pi/agent/sessions/**/*.jsonl`，根据消息、Tool Call、
  `stopReason` 识别执行、提问、完成、失败与中止；不会写入 Pi 配置或会话文件。
- OpenCode 以只读方式打开 `~/.local/share/opencode/opencode.db`，同时观察 WAL 变化，
  兼容旧版 `session/message/part` 与 OpenCode 2 的 `session_v2/session_message` 表结构。
- Claude Code 以只读方式增量读取 `~/.claude/projects/**/<session>.jsonl`，识别用户轮次、
  assistant 工具调用、AskUserQuestion、完成与失败，不修改 `~/.claude/settings.json`。
- Codex 与 WorkBuddy 的生命周期继续使用成熟的原生 Hooks；**首次启动不会自动写入
  任何 Agent 配置**，只有用户在设置中明确点击“安装 Hooks”才会合并写入，并保留第三方 Hook。
- Codex 支持附加多个 `CODEX_HOME`；目标目录必须显式保存，之后才会纳入读取与可选 Hook 接入。
- 统一系统通知、按轮次持久化去重、完成/等待/失败分类开关、声音开关和跨午夜免打扰时段。
- 菜单栏入口、登录项自启动、无 Dock 图标、独立本地运行时；无云端服务与会话上传。

## 接入方式

| 客户端 | 零配置能力 | 精确能力与显式操作 | 跳转 |
|---|---|---|---|
| Codex | 检测安装与已跟踪会话 | 设置 → Agent 集成 → “安装 Hooks” | 桌面会话：`codex://threads/<id>`；终端会话：返回原终端 |
| WorkBuddy | 无（仅使用原生 Hooks） | 设置 → “安装 Hooks”后识别运行、提问、权限、工具、完成、失败与中止；沙箱审批使用 WorkBuddy 的 `PermissionRequest` Hook | 桌面会话：`workbuddy://chat/<id>`；终端会话：返回原终端 |
| DeepSeek Harness | 只读会话投影，显示运行、完成和定时提问 | 手动安装附带插件后精确识别审批弹窗与宿主 | 桌面会话：`dsh://open`；终端会话：返回原终端 |
| Pi | 只读 Pi JSONL 会话日志，识别运行、工具调用、提问、完成、失败与中止 | 无需安装 Hooks，不修改配置 | 新 Terminal 窗口执行 `pi --session <id>` 恢复同一会话 |
| OpenCode | 只读 SQLite 会话库及 WAL，识别运行、完成、失败与中止 | 无需安装 Hooks，不修改配置 | 新 Terminal 窗口执行 `opencode --session <id>` 恢复同一会话 |
| Claude Code | 只读 `~/.claude/projects/**/<session>.jsonl`，识别用户轮次、工具调用、提问、完成与失败 | 无需安装 Hooks，不修改 Claude Code 配置 | 新 Terminal 窗口执行 `claude --resume <id>` 恢复同一会话 |

Perch 不会安装、替换或卸载其他客户端。Hooks 安装前会备份原文件；卸载只移除自己
写入的命令。DSH 插件同样需要用户手动执行安装命令，不会在应用启动时写入 DSH profile。
当前这台 Mac 已在用户明确授权后完成安装，DSH loader 已确认加载该 bundle。

### DSH 可选观察插件

应用包内位于 `Perch.app/Contents/Resources/dsh-plugin`。用户确认需要后执行：

```sh
dsh plugin --profile desktop add "/Applications/Perch.app/Contents/Resources/dsh-plugin"
```

重启 DSH 生效。插件只向 `~/.agent-hub/dsh-events.jsonl` 追加规范化事件，无网络请求、无
会话内容全文、无审批控制。详见 [dsh-plugin/README.md](dsh-plugin/README.md)。

当前 Mac 的 `desktop` profile 是通过 `~/.dsh/plugins/agent-hub-dsh-observer` 的本地
`link:` 依赖加入 `dsh.profile.bundles` 完成接入的；DSH 的 profile loader 已解析出其
`cordis.patch.yml` 与插件条目。

`desktop` profile 由 DSH Desktop 独占管理。请先在 DSH 菜单「管理 dsh 命令…」安装 Desktop
命令；若菜单提示它被终端中其他 `dsh` 版本遮蔽，请使用菜单给出的完整命令路径执行。

## 从源码构建

要求 macOS 12+、Node.js 22.13+、Rust stable 与 Xcode Command Line Tools。

```sh
npm ci
npm run desktop:build
```

产物位于 `src-tauri/target/release/bundle/macos/Perch.app`。本地构建未做 Developer ID
签名与 Apple 公证，交付时会做 ad-hoc 签名以保证本机可验证启动。

验证：

```sh
npm run typecheck
npm run lint
npm test
npm run test:rust
npm run desktop:build
```

## 架构

```text
Codex / WorkBuddy Hooks ─┐
DSH 会话投影（只读）    ├─→ Rust Collector + Hub → Snapshot → Tauri 悬浮窗 / 通知
Pi JSONL（只读）         │
OpenCode SQLite（只读）  │
Claude Code JSONL（只读）│
DSH 可选事件 Spool ─────┘
```

- `crates/agent-studio-core`：状态机、Codex/WorkBuddy/DSH/Pi/OpenCode/Claude Code 适配器、设置校验、
  通知事件与恢复。
- `crates/agent-studio-runtime`：本机认证 RPC、Hook 运行文件、按需安装 Hooks、通知去重。
- `crates/agent-studio-desktop`：无边框 `NSPanel`、点击穿透、置顶、跨 Space、位置保存与跳转。
- `src/desktop/components/HubApp.tsx`：新任务中心界面；`rail.css` 为独立设计语言。
- `dsh-plugin`：DeepSeek Harness 0.3.0-rc.3 的只读事件观察插件。

## 已知边界

- DSH 0.3.0-rc.3 的 URL Handler 只接受 `dsh://open`，桌面会话只能唤起主窗口；CLI 会话由
  更新后的只读插件携带宿主信息，点击时返回原终端。
- DSH 审批精确识别需要可选插件。未安装时仍可读取投影中的运行、完成与 `ask_user_question`。
- Pi 与 OpenCode 的本地数据不保存原始终端标签页或 tmux pane，因此只能在新 Terminal 中恢复
  同一会话，无法精确定位到最初那个标签页。
- Claude Code 的 JSONL 转写可读出轮次、工具调用、提问与结束状态，但不会记录权限弹窗的
  等待瞬间；点击后在 Terminal 执行 `claude --resume <id>` 恢复同一会话。
- OpenCode 的本地数据库没有持久化权限弹窗事件；数据库观察器不会猜测此类等待审批状态，
  只根据可验证的会话与消息状态变化更新任务。
- WorkBuddy 只信任原生 Hooks，不读取 SQLite、WAL 和运行日志。未安装 Hooks 时不会显示
  WorkBuddy 任务；Perch 在长任务运行中途重启时，需等下一个 Hook 事件才能恢复该任务，
  任务标题取自用户 prompt，而不是 WorkBuddy 自动生成的标题。
- iTerm、tmux、kitty、WezTerm 提供 pane/tab 级定位；Warp、Ghostty 等没有通用外部会话定位
  接口的终端只能激活到应用窗口，这是 macOS 客户端能力边界，不会错误切回桌面 Agent。
- Codex 以 Hooks 为唯一主数据源；普通会话（包括正常结束、等待回复和近期活跃的 `running`
  会话）完全不扫 rollout。自动化线程中的手动追问走正常 `UserPromptSubmit` 开新轮（只忽略
  空 prompt 与 `<...>` 系统信封对轮次/标题的覆盖）。仅对 `automation` 自动化会话（5 秒节流）
  和静默 ≥10 分钟疑似丢失 `Stop` 的运行中会话（60 秒节流）做最小范围尾部只读对账（≤256KB，
  精确匹配当前 `turnId` 的 `task_complete`/`turn_aborted`；自动化标题仅在缺失时读一次头部）。
- 本交付为本机 ad-hoc 签名构建，不是 Apple Developer ID 公证发行包。
- 当前自动化仅覆盖 Node/Rust 单元与集成测试；系统通知权限、锁屏和真实 Space 切换仍需人工确认。

更完整的本机验证记录见 [docs/agent-hub-validation.md](docs/agent-hub-validation.md)。

## 许可与致谢

本项目沿用上游 [MIT License](LICENSE)。第三方许可与参考项目说明见
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

参考并核对了以下 MIT 项目的事件模型与采集实现：

- [Solitudeks/agent-coop](https://github.com/Solitudeks/agent-coop)
- [Aisland-SJL/dsh-reminder](https://github.com/Aisland-SJL/dsh-reminder)
- [wxtsky/CodeIsland](https://github.com/wxtsky/CodeIsland)
- [changexbc/agent-companion](https://github.com/changexbc/agent-companion)
