# Agent Hub 本机可行性验证与交付记录

验证日期：2026-12-28  
机器：Apple Silicon（arm64），macOS 26.6.2（25G83），24 GB 内存

## 1. 上游与许可

- 基线：`changexbc/agent-companion`，提交 `14430ef`，MIT。
- 参考：`Solitudeks/agent-coop` `2b3285d`、`Aisland-SJL/dsh-reminder` `f82392a`、
  `wxtsky/CodeIsland` `cf5b429`，三者均为 MIT。
- 基线技术栈保留：Tauri 2、React 19、TypeScript、Rust、原生命令 Hook、本地 RPC 与非激活面板。
- 未更换技术栈，也没有把现有 UI 场景系统重写成另一套运行时。

## 2. 当前 Mac 的客户端事实

| 客户端 | 安装版本 / Bundle | 本机数据与接口 | 实测结论 |
|---|---|---|---|
| Codex | `26.1218.51550` / `com.openai.codex`（ChatGPT.app） | `~/.codex/hooks.json`、`state_5.sqlite`、`codex://threads/<id>`；另有 `~/.codex-profiles/shanghai/codex-home` | Hook 事件完整；显式指定 ChatGPT.app 后深链可激活并定位线程；用户明确授权后已安装 8 个 Agent Hub handlers，原有 9 个 Orca handlers 全部保留 |
| WorkBuddy | `5.13.2` / `com.tencent.workbuddy.mac` | `~/.workbuddy/settings.json` 的 10 个原生 Hook handlers；`workbuddy://chat/<id>` | 使用原生 Hooks 观察运行、等待、完成、失败与中止；深链实测切到 WorkBuddy |
| DeepSeek Harness | `0.3.0-rc.3` / `com.deepseek.dsh` | `~/.dsh/storages/session_projcache/sessions/*.json`；`session/event` 中的 `turn/*`、`approval/*`、`tool/call`；`dsh://open` | 投影结构实测可读；URL Handler 只做 `dsh://open` 主窗口激活，没有会话级深链 |
| Pi | `1.11.0` / CLI | `~/.pi/agent/sessions/<encoded-cwd>/*.jsonl`，本机 89 个会话文件；`pi --session <id>` | JSONL 实测包含 `session`、`message`、`assistant.stopReason`、`toolCall`、`toolResult`；只读增量解析可还原运行/等待/完成/失败/中止 |
| OpenCode | `1.19.6` / CLI | `~/.local/share/opencode/opencode.db`，本机 23 个会话；`opencode --session <id>` | SQLite 为 WAL 模式，旧表 `session/message/part` 保存实际数据；已兼容 OpenCode 2 `session_v2/session_message` 结构，只读打开不写库 |
| Claude Code | `2.1.355` / CLI | `~/.claude/projects/<project>/<session>.jsonl`；`claude --resume <id>` | 本机实测记录包含 `user`、`assistant`、`tool_use`、`tool_result`、`promptId`、`stop_reason`、`ai-title`；只读增量解析可还原轮次、工具、提问与完成状态 |

### DSH 实测细节

- 投影 JSON 为 `version: 1`，关键路径：
  `record.identity.cwd/createdAt`、`record.rows.title.val`、
  `record.rows.turnBoundary.val.openTurnStartSeq`、
  `record.rows.sessionStats.val.lastTurn`、
  `record.rows.userQuestions.val.questions.active`。
- DSH 0.3.0-rc.3 的 Session 事件类型包含 `turn/start`、`turn/end`、
  `approval/asked`、`approval/decided`、`tool/call`、`tool/result`。
- 随应用附带的插件按这些真实字段规范化事件；安装包已在隔离的
  `DSH_HOME/profiles/agent-hub-test` 中用 `dsh plugin add` 成功安装。
- 初次自动验证没有写入用户配置；后续用户明确要求接入 DSH 后，已备份 profile，通过本地
  `link:` 依赖把 `agent-hub-dsh-observer` 加入 `dsh.profile.bundles`，并由 DSH 官方
  `loadProfileDirectory` 确认 bundle 与 `cordis.patch.yml` 均已加载。

### WorkBuddy 实测细节

- 用户明确点击“安装 Hooks”后才写入 `settings.json`；最终联调时另一会话已开启
  WorkBuddy Hooks，10 个生命周期 handlers 已接入，并在备份文件中保留原始配置。
- 当前版本已按要求移除 `workbuddy.db` / WAL 只读观察和运行日志扫描；WorkBuddy 状态只来自
  原生 Hooks。本机真实 Hook 事件已覆盖任务开始、工具调用、权限确认、完成和失败/中止分类。

## 3. 本轮实现

1. 按 Codex 迷你窗口方向重做极简悬浮界面：收起时只保留一个可选的小动物伙伴头像，
   左上角显示进行中数量、右上角显示已完成数量；新完成令数量增加时执行一次呼吸放大与光晕扩散。点击后才展开
   单行标题与简洁任务行，无品牌头、筛选栏、页脚或嵌套卡片；任务行用蓝紫/翠绿/紫罗兰
   分别表达 Codex、WorkBuddy、DSH，并通过图标角标表达状态，不再堆叠多段小字。
   已完成任务点击后先唤起对应会话，成功则立即结束该轮监听并移出列表；新轮次可重新出现。
2. 增加 DSH Adapter：投影文件增量读取 + 可选事件 spool；支持运行、完成、定时提问、
   审批与恢复事件。
3. WorkBuddy 仅使用原生 Hooks；不再读取 SQLite/WAL 或运行日志。
4. 增加 Codex 多 `CODEX_HOME` 列表、校验、去重、Hook 安装范围与设置界面。
5. 接入策略改为显式同意：缺少 `integrations.json` 时绝不安装 Hooks；已有 Hook 仍可上报。
6. 通知保留持久化事件去重，增加跨午夜免打扰时段和设置界面。
7. 去除上游更新端点，避免本地应用默认访问原项目云端更新服务。
8. 生成新的 Agent Hub 图标、菜单栏名称、Bundle ID 与独立应用包。
9. Codex 适配层过滤应用自动生成的“suggested next user message”内部请求，隐藏其完整
   Hook 生命周期与旧快照，不触发完成卡片或通知；普通用户任务不受影响。
10. 任务标题旁增加可配置的 Agent 快速切换按钮，默认 Codex / WorkBuddy / DSH；通过
    allowlist 原生命令打开对应 bundle，设置页可逐项开启或隐藏。
11. 增加 Pi 与 OpenCode Adapter：前者增量读取 JSONL 会话日志，后者只读 SQLite 主库与 WAL；
    两者都映射到同一任务状态机，支持并行会话、完成/失败/中止与可验证的等待状态。
12. 设置、发现与接入状态把 Pi/OpenCode 标记为“已适配/只读监听”，旧设置文件缺少这两个
    source 时自动补默认项，不重置 Codex/WorkBuddy 等既有选择。
13. CLI 会话点击恢复：Pi/OpenCode 日志没有原终端标签页信息，因此在新 Terminal 窗口中执行
    `pi --session <id>` 或 `opencode --session <id>`，并切回原会话工作目录，不再误跳桌面端。

## 4. 自动化验证

已通过：

```text
npm run typecheck
npm run lint
npm test
cargo test -p agent-studio-core -p agent-studio-runtime --lib --bins
npm run desktop:build
```

覆盖点包括：

- 原项目的 Codex/WorkBuddy Hook、Codeg、自定义接入、通知去重、会话跳转与设置回归；
- DSH 真实投影字段解析、开启到关闭只产生一次完成事件；
- DSH 插件对官方事件字段的规范化、子 Agent 过滤；
- WorkBuddy `Notification.idle_prompt` 不产生“等待回复”；真实 `permission_prompt` 与
  `PermissionRequest` 仍进入等待态；
- WorkBuddy `PermissionRequest` 与 `Notification(permission_prompt)` 合并为一个等待项，
  `Stop.stop_reason`、晚到 `Stop`/`SessionEnd` 与成功/失败/中止状态覆盖回归；
- 设置中心提供 10 种小动物头像选择并实时同步到收起悬浮按钮；左上角显示执行中数量，
  右上角显示已完成数量，头像状态随任务生命周期变化。
- 已完成任务显示独立绿色渐变“已完成”Tag，含勾选图标、高光描边与扫光动效；其余状态不显示。
- Codex 附加目录校验与去重；
- 显式安装 Hooks 才写入配置的策略。
- 原生拖动事件区分为 4pt 手势：未移动仍是单击，越过阈值先对齐首帧再进入 AppKit
  模态拖动；标题区、展开面板和头像共用同一路径，停止移动后位置文件原子更新；
- 菜单栏模板图标、计数显隐、跨午夜时间计算与紧凑单行标题；
- 发现逻辑只接受真实应用包、CLI 或数据证据，并拒绝仅凭同名 `ChatGPT.app` 误判 Codex；
- Codex rollout 首条 `session_meta` 来源、终端环境白名单、恢复后宿主字段保留；
- 终端/桌面/T3/Orca 的会话动作分流与原生聚焦输入校验。
- Pi JSONL 的 `user -> toolUse(running) -> stop(done)` 生命周期、等待问题与错误路径；
- OpenCode SQLite 的 `running -> tool-calls 继续运行 -> stop(done)`、WAL 变化和错误/中止分类；
- 旧设置文件缺少 Pi/OpenCode source 时的迁移，以及 Pi/OpenCode 只读接入状态；
- CLI 恢复脚本对 session id、cwd、单引号与控制字符的严格校验和 shell 转义。

## 5. 实机 UI 与跳转

- 全新启动为右下角绿色完成气泡，只显示完成数量。
- 点击气泡展开；WorkBuddy 原生 Hooks 联调中真实呈现“执行中/已完成”状态。
- 点击折叠按钮回到绿色气泡，完成计数保留。
- 展开后标题右侧真实显示 Codex、WorkBuddy、DSH 三个主题色快捷入口；设置 →“快速切换”
  中三项默认开启，并可独立关闭。
- `workbuddy://chat/<id>` 实测将 WorkBuddy 切到前台。
- `dsh://open`（定向 bundle `com.deepseek.dsh`）实测将 DeepSeek Harness 切到前台。
- `codex://threads/<id>` 定向 `/Applications/ChatGPT.app` 实测将 ChatGPT/Codex 切到前台。
- 未授权阶段，`~/.codex/hooks.json`、`~/.workbuddy/settings.json`、
  `~/.dsh/profiles/desktop/cordis.patch.yml` 在多次启动前后 SHA-256 完全一致。
- 用户随后明确同意接入 Codex：Agent Hub 先备份至
  `~/.codex/hooks.agent-studio-before-rust.json`，原有 9 个 Orca handlers 仍为 9 个，
  Agent Hub 新增 8 个生命周期 handlers；`integrations_get` 返回 `installed`。

## 6. 资源占用与本地性

窗口静止后的连续 `top` 采样：

- UI 主进程：约 0.1–2.1% CPU；
- 本地采集运行时：约 0.3–0.7% CPU；
- `ps` RSS：主进程约 86 MB（WebKit 共享页计入），运行时约 21 MB；合计约 107 MB；
- 网络：运行时只监听 `127.0.0.1` 的认证 RPC；未发现外部连接；
- 解析策略：只在输入文件长度或 mtime 变化时读取；DSH spool 每次最多读取 1 MiB，
  其余来源按各自文件变化增量读取。

## 7. 边界与剩余手工验收

- DSH 桌面会话只能用 `dsh://open` 激活应用，不伪造不存在的会话 deep link；更新后的
  只读插件会把 CLI/桌面宿主随事件写入本机 spool，终端会话可返回原终端。
- DSH 插件已安装到当前 Mac 的 `desktop` profile 并成功由 DSH loader 加载；真实审批的
  最终端到端结果会在下一次 DSH 审批事件产生后写入本地 spool。
- Codex 主目录已完成显式安装；若还使用附加 `CODEX_HOME`，需要在设置中保存目录后再次安装。
- WorkBuddy 仅信任原生 Hooks：未安装 Hooks 时不显示任务；Agent Hub 在长任务中途重启时，
  需要等下一个 Hook 事件才能恢复该任务，标题来自用户 prompt。
- 系统通知权限只能由用户在点击铃铛/开关时授予；去重、过滤和免打扰判定已由自动化覆盖。
- 本构建为 ad-hoc 签名，未做 Developer ID 与 Apple 公证，不能作为面向公网分发的正式签名版本。

## 8. 本轮四项追加与实机结果

- **拖动与固定**：初始实现依赖异步 IPC 调用 `start_dragging`，实机确认 macOS 在
  `LeftMouseDragged` 阶段会忽略该调用。最终把区域手势交给 AppKit 本地事件监听：按下不移动时
  完整保留点击；移动达到 4pt 后先同步位移首帧，再交给 `performWindowDragWithEvent` 模态循环。
  自动化已实际移动折叠头像 `(1368,405) -> (1318,355)`，再移动展开面板
  `(1318,355) -> (1343,380)`；约 1 秒内位置文件已更新为相同坐标，退出重开后窗口仍在
  `(1343,380)`。头像单击仍能展开。
- **菜单栏**：设置页新增 5 种原创模板图标与两个数量开关。任务快照每秒更新
  `↗` 进行中（含等待确认）与 `✓` 最近 30 分钟完成数量。实机确认 `NSStatusItem` 的纯文本
  换行会裁掉第一行，因此最终采用原生单行紧凑格式，不保留残缺的两行标题。
- **自动发现**：桌面插件读取应用包 Info.plist（二进制 plist 由 `plutil` 兜底）、PATH、
  Homebrew、Volta、Bun、NVM/FNM/asdf/mise 下的 CLI 与真实数据目录。当前 Mac 可发现
  Codex、WorkBuddy、DSH、CodeBuddy、Claude Code、OpenCode、Qwen Code；未适配工具明确标记，
  不生成虚假的监听开关。任务面板快捷项和接入列表按发现结果过滤。
- **会话宿主**：Codex 首条 rollout 元数据区分 `Codex Desktop`、`codex-tui`、
  `codex_exec`、`T3 Code`、`orca_desktop`；Hook 运行时只采集终端身份白名单环境。
  WorkBuddy 桌面 Hook/数据库标记为 desktop；DSH 观察插件在事件进程内记录同一白名单。
  宿主字段随 Codex 恢复文件持久化。点击逻辑据此选择桌面深链、原终端或 T3/Orca 应用，
  不再把终端 CLI 会话一律交给桌面端。
- **聚焦精度边界**：iTerm2 按 session GUID，tmux 按 pane，kitty 按 window ID 与用户拥有的
  socket，WezTerm 按 pane ID；其余终端无通用会话级接口时只激活原终端应用。所有子进程参数
  都使用固定程序与参数数组，不拼接 shell；socket 必须属于当前用户。

最终自动化记录：Node 共 195 项（191 通过、4 项平台跳过），类型检查、ESLint、
Rust workspace、桌面主程序 18 项、Rust/Node 快照对拍及 release `.app` 构建均通过。

## 9. 自动发现、两行菜单栏与侧栏设置页的追加验证

- **Magpie 深度核对**：Magpie 不是扫描一份固定名单，而是维护内置注册表并叠加插件 Agent；
  每项可同时通过 CLI、配置目录、桌面 Bundle ID、`Info.plist`、应用目录下一层子目录和
  `mdfind` Spotlight 结果判定，之后由 `Detected()` 合并证据。它还区分“配置仍在但 App 已卸载”
  以及 WorkBuddy 在 macOS 上“只认 App bundle、不把残留目录当安装”等误报场景。
- **Agent Hub 实现**：内置 37 条规则，扫描 `/Applications`、`~/Applications` 及下一层目录；
  收集全部规则 Bundle ID 后只调用一次 `mdfind -attr kMDItemCFBundleIdentifier`；CLI 覆盖
  PATH、Homebrew、Volta、Bun、NVM/FNM/asdf/mise、pnpm、Cargo 和 OpenCode 自带目录；
  同时读取配置/数据目录与 `CODEX_HOME`、`CLAUDE_CONFIG_DIR`、`DSH_HOME`、
  `PI_CODING_AGENT_DIR`、`QODER_CONFIG_DIR`、`QODERCN_CONFIG_DIR` 等显式路径。
- **Magpie 补全**：检测到本机 Magpie 时，在后台线程中执行一次只读 `magpie agents`
  （1.5 秒超时），只解析 Agent 名称和是否检测到，不保留模型、密钥或配置行；它补出了
  Open Code Review、DBX 等 Magpie 内置或插件条目。发现只在打开悬浮窗/设置时触发，不进入周期采集。
- **当前 Mac 实测结果**：共发现 21 项，其中包括可监听的 CodeBuddy、Codex、DeepSeek Harness、
  WorkBuddy，以及 Alma、Cherry Studio、Claude Code、Cline、DBX、Hermes Agent、
  Open Code Review、OpenClaw、OpenCode、Paseo、Pi、Qoder、Qoder CN、Qoder IDE、T3 Code、
  VS Code、千问办公。此前漏掉的 Pi、VS Code、OpenClaw、Qoder 双版本、Paseo、T3 Code、
  Open Code Review、Alma、Cherry Studio、DBX 均已进入界面数据。
- **两行状态栏**：不再把计数交给 `NSStatusItem.title`。应用直接合成透明模板图：左侧为所选图标，
  右侧上行为 `↗ 进行中`、下行为 `✓ 已完成`。实机菜单栏截图确认两行完整显示且宽度小于横向
  文本方案；计数或设置未变化时不会重绘状态栏图标。
- **设置页侧栏**：窗口调整为 1040×760，采用左侧 216px 分组导航和右侧白色内容区，视觉结构参考
  系统偏好设置。导航拆为“外观 / Agent / 通知 / 高级”，仍使用 ARIA `tablist/tab/tabpanel`
  并支持方向键；侧栏固定，内容区独立滚动，保存状态固定在底部。Agent 页的已发现列表在宽屏下
  使用双列卡片。实机截图确认外观页与 Agent 页无横向溢出；当前 Agent 页显示 4 个可监听项和
  17 个发现但尚未适配项。

## 10. 多显示器拖动跳变修复

- **根因一：坐标空间混用**。旧的位置保存和纠正把 Tauri `outer_position` 的物理像素按窗口当前
  `scale_factor` 转成逻辑坐标，再用另一套 Monitor 工作区计算越界；在副屏的负 AppKit Y 坐标或
  混合缩放场景下，同一窗口会得到不同坐标，触发错误纠正。
- **根因二：合成拖动事件使用了全局坐标**。越过 4pt 阈值后调用
  `performWindowDragWithEvent` 时，`mouseEventWithType` 的 location 需要窗口局部坐标，旧实现
  传入 `NSEvent.mouseLocation` 的全局屏幕坐标。因此主屏上偏移不明显，副屏负 Y 坐标会把窗口
  突然吸附到无关位置。
- **根因三：透明窗口被要求 100% 落在单个工作区**。主副屏之间存在菜单栏/Dock 对应的几何空隙；
  拖过两块屏幕时，500ms 后的纠正会因整块透明窗口没有完全被工作区并集覆盖而强行拉回屏幕边缘。
- **修复**：macOS 上保存、恢复、重置、动画移动与越界判断全部改用 `NSScreen.frame/visibleFrame`
  和 `NSWindow.frame` 的统一 AppKit 点坐标；合成拖动事件在窗口首个位移后重新计算窗口局部坐标；
  任一显示器仍能看到至少 64pt × 64pt 的窗口区域时不再自动纠正，只有几乎完全移出所有显示器
  或显示器被拔掉时才拉回。
- **实机结果**：窗口从主屏 `(0,244)` 拖到两块屏幕交界 `(1059,1224)`，等待 3.4 秒保持不变；
  继续在副屏内拖到 `(1026,1779)`，等待 3.4 秒保持不变；退出重启后恢复到 `(1026,1779)`。
  每一步的位置文件均与 CGWindow 实际边界一致。

## 11. 悬浮窗透明度

- 外观页增加 55%–100% 的范围滑杆，步进 5%，默认 100%；旧配置缺少字段时按 100% 兼容。
- 值写入 `rail-settings.json`，通过 AppKit `NSWindow.alphaValue` 应用于真实悬浮窗，不是只改
  WebView 的 CSS 透明度。启动恢复与设置保存使用同一个应用函数。
- 实机将 `windowOpacity` 设为 70% 后重启，`CGWindowListCopyWindowInfo` 返回
  `kCGWindowAlpha = 0.699999988`；恢复 100% 后返回 `1.0`。

## 12. Pi / OpenCode 真实接入追加验证

- **Pi 真实格式**：逐行读取 `type=session`、`type=message`；用户消息生成新轮次并进入
  `running`，assistant 的 `toolCall` 生成步骤，`stopReason=toolUse` 保持运行，
  `stopReason=stop` 结束，`error`/`errorMessage` 记为失败，`aborted/cancelled` 记为中止。
  `toolResult` 会解除对应等待；首次启动只导入 45 分钟内仍活跃的会话，历史完成会话不会重新弹出。
- **OpenCode 真实格式**：只读打开 `opencode.db`，同时指纹化主库和 `opencode.db-wal`。
  旧版按最新 `message.data.role`、`time.completed`、`finish` 与最新 assistant 的 `part` 状态
  推断生命周期；`finish=tool-calls` 时继续保持运行，避免工具调用间隙短暂误报完成，
  `MessageAbortedError` 归为中止。查询限制最近 200 个根会话并剔除已移除状态，避免长期运行无界增长。
- **只读与迁移**：打开数据库使用 `SQLITE_OPEN_READ_ONLY`，不执行写操作，不修改 Pi/OpenCode
  配置。旧版 `~/.agent-studio/settings.json` 只包含 5 个来源时，Rust 与前端校验器都会为
  `pi`、`opencode` 补默认值，同时保留原来源开关。
- **本机实机结果**：安装新 `.app` 后通过认证 RPC 读取真实运行时，`settings.sources` 已包含
  7 个来源；`pi` 与 `opencode` 的健康状态均为 `ok`，详情分别为
  “已连接 Pi 会话日志（只读）”与“已连接 OpenCode 本地会话库（只读）”；
  `integrations_get` 返回 `kind=local`、`status=installed`，位置为 `~/.pi/agent` 与
  `~/.local/share/opencode`。启动前后 Pi `settings.json` 与 OpenCode `opencode.db` 的
  SHA-256 完全一致，确认没有写入原 Agent 数据。
- **点击恢复**：Pi/OpenCode 的本地日志没有记录原始终端 bundle、tab 或 tmux pane，因此
  不伪造“返回原终端”。点击任务时由原生命令验证 source/sessionId/cwd 白名单，生成仅当前
  用户可读的临时 `.command` 脚本并交给 Terminal 执行，恢复同一条会话；拒绝相对路径、
  控制字符和 shell 元字符。
- **边界**：OpenCode 的数据库不持久化权限弹窗事件，因此无法仅凭 SQLite 证明“等待审批”时
  不会猜测；可验证的问答工具状态仍可显示等待。Pi/OpenCode 也不支持像 iTerm/tmux 那样
  精确定位到原标签页，新 Terminal 恢复是两者本机数据能力内的准确方案。
- **最终自动化**：Node 共 200 项（196 通过、4 项平台跳过）；Rust 全量 168 项通过；
  TypeScript 类型检查、ESLint、打包检查、Rust/Node 快照对拍与 release `.app` 构建均通过。

## 13. WorkBuddy 延迟空闲通知产生幽灵任务的修复

- **本机现场**：`2026-12-29-14-08-35` 对应的 WorkBuddy 会话
  `57d6f843-df81-4d06-b5c9-6deea86fb279` 在 14:08:41 已执行完 `Stop` 并写入数据库
  `status=completed`、标题 `用户打招呼`；14:08:44 用户点击该已完成任务后，Agent Hub 按设计
  移除了该轮。14:09:41（恰好 60 秒后）WorkBuddy 又触发了一次
  `Notification(idle_prompt)` Hook。
- **根因**：旧逻辑只把 `idle_prompt` 判为“不是等待确认”，但仍继续发出 `activity`；
  并且在点击移除后 `workbuddy_live` 状态已清空，`Notification` 触发了
  `previous.is_none()` 分支，又发出 `start`。Hub 因此用空标题和 cwd 的时间戳目录名
  重新创建了一条 `running` 任务，表现为“莫名其妙出现的通知/任务”。
- **修复**：WorkBuddy 的 `Notification` 在进入状态机前先判断是否为真实的确认/权限请求；
  `idle_prompt`、`auth_success` 以及没有确认语义的通知直接忽略，不发出 `start`、
  `activity` 或 `wait`，也不重置已关闭任务状态。真实 `permission_prompt` 或带确认文本的
  通知仍正常进入等待态。Rust 与 Node 两套采集逻辑同步修复。
- **回归覆盖**：
  - 已点击移除的已完成 WorkBuddy 任务收到延迟 `idle_prompt` 后，不得重新出现在快照中；
  - 没有历史 Hook 状态时收到 `idle_prompt`，不得凭空创建会话；
  - 已存在的运行中会话收到 `idle_prompt`，状态保持原样且不产生 pending；
  - 真实权限通知仍创建等待卡片，`auth_success` 不改变等待状态。

## 14. WorkBuddy 通知链路重新审查

- **实际 Hook 配置**：本机 `~/.workbuddy/settings.json` 安装 10 个 Agent Hub handlers：
  `SessionStart`、`SessionEnd`、`UserPromptSubmit`、`PreToolUse`、`PostToolUse`、
  `PostToolUseFailure`、`PermissionRequest`、`Stop`、`Notification`、`PreCompact`；
  `SessionEnd` 同步执行，其余异步执行，命令指向与应用包哈希一致的本地 runtime。
- **WorkBuddy 5.13.2 源码核对**：通知枚举包含 `permission_prompt`、`idle_prompt`、
  `auth_success`、`elicitation_dialog`、`agent_needs_input`、`agent_completed`。
  `idle_prompt` 是轮次完成 60 秒后定时发出的“等待用户输入”提醒；`permission_prompt`
  在展示审批对话框时发出，没有 `tool_use_id`。`PermissionRequest` Hook 则带
  `tool_name`、`call_id`、`tool_use_id`，并与前者可能在同一轮同时出现。
- **事件状态机**：
  - `SessionStart` / `UserPromptSubmit`：建立新轮次，后者用 prompt 生成标题；
  - `PreToolUse`：普通工具记为 step，提问工具进入 wait；
  - `PermissionRequest`：按 tool_use_id 进入 wait；
  - `Notification(permission_prompt)`：若已有同一工具的 PermissionRequest wait，不再重复添加；
    若通知先到则作为临时等待，后续 PermissionRequest/PreToolUse/PostToolUse 会收敛它；
  - `PostToolUse` / `PostToolUseFailure`：按调用 ID 解除等待，并清理同工具的通知型等待；
  - `Stop`：依据 WorkBuddy 的 `stop_reason` 映射 `completed/end_turn -> done`、
    `failed/error/max_tokens/refusal -> error`、`interrupted/cancelled -> aborted`；
  - `SessionEnd`：只在会话仍未结束时标记中止；已处于 done/error/aborted 的轮次不会被晚到事件覆盖；
  - `Notification(idle_prompt/auth_success/agent_completed)`：直接忽略；
    `agent_needs_input/elicitation_dialog` 视为真实等待；
  - 沙箱审批使用 WorkBuddy 5.13.2 的 `PermissionRequest` Hook；本版本不再扫描运行日志。
- **又发现并修复的问题**：
  1. 同一次权限确认同时产生 `PermissionRequest` 与 `Notification(permission_prompt)`，旧逻辑
     会建立两个 pending；批准后通常只解除带 tool_use_id 的一个，另一个会让任务一直停在
     “等待回复”。现按工具合并为一个等待项。
  2. WorkBuddy `Stop` 实际带 `stop_reason`，旧逻辑全部记为 done，导致失败/取消被静默；
     现可产生正确的 error/aborted 状态与通知。
  3. `SessionEnd` 在退出、clear、branch 等场景都会触发，旧逻辑一律写 done，会覆盖先前的
     error/aborted。现只处理尚未结束的会话，并标记中止。
  4. 单独晚到的 `Stop`/`SessionEnd` 在没有任何已观察会话时不再凭空创建完成卡片。
  5. PermissionRequest 没有文本时，等待提示改为“需要你确认使用 <工具名>”。
- **本轮按要求收敛为 Hooks-only**：已移除 Rust 的 `WorkBuddyDbWatcher`（SQLite/WAL 指纹查询）、
  `LogWatch`（运行日志审批扫描）、设置项 `logWatch` 及 UI 开关；Node 侧同样保持 Hooks-only。
- **边界**：WorkBuddy 不发送“用户已批准”Hook；批准后的等待会在下一次 PreToolUse/PostToolUse/
  PostToolUseFailure 信号到达时解除。真实权限弹窗仍以 WorkBuddy 原生 UI 为准，Agent Hub 不拦截
  或替代审批。

## 15. Claude Code 只读适配

- 本机版本 `2.1.355`，会话位于 `~/.claude/projects/<encoded-project>/<session-id>.jsonl`；
  `subagents/` 下的子代理转写不单独计入任务列表。
- Adapter 仅增量读取文件变化：用户 `promptId` 变化建立新轮次并取用户文本作标题；assistant 的
  `tool_use` 生成步骤或提问等待；`tool_result` 解除等待；`stop_reason=end_turn/stop_sequence`
  结束为 done，`refusal/error` 记为 error；`ai-title` 可更新当前轮次标题。
- 首次扫描只读取最近 2 MiB 并只导入仍活跃的最近会话，历史已完成会话不重新弹出；文件偏移、
  长度和 mtime 均用于增量读取，避免 14 MB 级历史转写每轮全量解析。
- 不写入 `~/.claude/settings.json`，不修改 Claude Code 配置。点击任务使用
  `claude --resume <session-id>` 在新 Terminal 中恢复同一会话。
- 边界：JSONL 不记录权限弹窗等待瞬间，因此权限确认中的任务通常显示为运行中；若未来需要
  精确等待审批，可再增加 Claude Code 原生 Hooks Adapter。
