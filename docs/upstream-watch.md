# 上游功能跟进清单

本清单记录 macOS 主库和四个社区分支的功能来源、采纳情况与验收边界。每轮检查后更新提交基线，并保留历史记录供追溯。

## 五个跟踪源

| 项目 | 地址 | 参考用途 |
| --- | --- | --- |
| macOS 主库 | [zephyr4123/snug](https://github.com/zephyr4123/snug) | 功能设计与交互基线。 |
| Windows 社区分支 | [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | Windows 设置、逐屏模式及窗口归还。 |
| C# / .NET / WPF 社区分支 | [nicocart/snug-win](https://github.com/nicocart/snug-win) | Windows 显示生命周期与远控客户端适配。 |
| Sunlogin 社区分支 | [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | 向日葵会话集成。 |
| RustDesk 社区分支 | [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | RustDesk 会话和扩展画布协议。 |

新功能以 macOS 主库为基线，Windows 实现同时参考社区分支。这里的五库是功能跟踪源；本地 Git 当前只配置了 `origin`，仓库内没有随附 `references/` 源码快照。

## 2026-12-16 主库 PR 与 Issue 跟进

本轮检查了 GitHub 检索到的 26 个 PR 和 60 个 Issue，包含已关闭条目。以下改动已进入 Windows 候选版，真机复核步骤见[验收清单](acceptance.md)。

| 来源 | Windows 上的处理 |
| --- | --- |
| [PR #76](https://github.com/zephyr4123/snug/pull/76) 新窗口跟随 | 远控手机或平板触摸屏时，从原窗口直接切到同一进程新开的标准前台窗口，可跟到当前屏。关闭或收起后只返回上一层。跳过已有隐藏窗口、其他屏接管的窗口和进程身份无法核实的窗口。用户切到其他应用时保留焦点。 |
| [PR #36](https://github.com/zephyr4123/snug/pull/36) 与 [Issue #29](https://github.com/zephyr4123/snug/issues/29) 断连后找不到指针 | 选择「连接时显示」且所有远控均断开时，在等待重连期间持续检查。指针落入归属已确认的 Snug 屏时将其移回唯一实体主屏。恢复连接即停止。复用 UU 超级屏或指定常驻 Windows 主屏时跳过。 |
| [PR #43](https://github.com/zephyr4123/snug/pull/43) 与 [Issue #13](https://github.com/zephyr4123/snug/issues/13) 镜像与刷新率 | Windows 复制组共享一个显示源，整组跳过模式保存和恢复。独立实体屏在恢复分辨率、刷新率和缩放前复核原设备路径和显示源，防止换屏后沿用旧屏设置。 |

[本库 Issue #3](https://github.com/mirakyux/snug-win-rust/issues/3) 描述的是 C# 版建屏失败。Windows 候选版现在区分原实体屏离线、主屏改变和身份无法确认。同一适配器上唯一可核实的实体目标在 Windows 重新分配显示源后仍可认出。建屏诊断按适配器和目标编号合并候选路径，区分未枚举、未激活和共享源等情形。只有驱动确认创建并核实独立桌面后才能继续使用该屏。诊断记录不触发全局强制挂载或删除其他设备。

[PR #91](https://github.com/zephyr4123/snug/pull/91) 的台前调度和 [Issue #92](https://github.com/zephyr4123/snug/issues/92) 的内建屏问题依赖 macOS 行为。Windows 保留现有的窗口尺寸回读和系统电源策略。分辨率仍由用户显式应用。

## 五个上游的当前对齐矩阵

截至 **2026-12-14**，macOS 主库以官方发布的 **v2.16.3** 为最新功能基线。社区分支保留各自已核对的版本。

| 仓库 | 对照版本 | 本轮已吸收或保留 | 仍需对齐或验收 |
| --- | --- | --- | --- |
| [zephyr4123/snug](https://github.com/zephyr4123/snug) | v2.16.3（2026-12-12），主线 `ee144779f1` | 逐屏操作模式、窗口归还、字号分档、资源库置顶和排序、远控比例建议。撤屏时复核窗口和目标位置 | 多屏下线与合盖唤醒待硬件验收。ToDesk Windows 仅有社区实现参考，RustDesk 1.5.4+ 待双端实测 |
| [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | `4d133ac340`，v0.2.52 | Windows 设置、窗口归还和桌面/触摸模式接线的参考；当前候选源码已吸收逐屏模式、设置重开修复和字号跟随 | 远控中的模式切换、焦点和输入仍需真实客户端验证 |
| [nicocart/snug-win](https://github.com/nicocart/snug-win) | v1.10.0，`562102b0a0`（Windows ToDesk 提交 `4f1a8a7d5a`） | CrossDesk 1.7.8 的 slot 0 新轮次重枚举、会话断线输入复位、显示身份保护；新增 ToDesk Windows 视频会话进程标记参考 | ToDesk Rust 接入为默认关闭实验项，真实连断、切屏和触摸待验；附属对话框自动改屏幕宽度不采纳；严格的进程、输入标记和拓扑身份校验继续保留 |
| [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | `be7d7c1e9c`，v2.7.5 | 向日葵作为独立实验客户端接入；保留按被控桌面会话建屏/收屏和诊断信息的边界 | 不把日志增长单独当成新连接证据；向日葵真实连接、断开和触控仍未完成双端验收 |
| [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | v2.13.1，`cb98202617` | 普通 RustDesk 只读会话检测；TangSY 扩展的真实画布可用于显式填写 RustDesk 视口 | v2.13.1 主要更新 macOS CI、合盖撤屏和文件面板行为；普通 RustDesk 没有画布协议，画布身份不明时显示 Unknown；分辨率只填草稿，必须由用户显式应用 |

四个社区分支的整合记录见[2026-12-08 整合记录](upstream-integration-20261208.md)。

### v2.16.2 与 v2.16.3 撤屏保护

本轮核对了 [v2.16.1 至主线 ee144779f1 的 24 个提交](https://github.com/zephyr4123/snug/compare/v2.16.1...ee144779f142861ff6f9da0a12435627512dfb9b)。v2.16.3 发布后只有 Homebrew、公告和项目记录等文档变化。

- [v2.16.2](https://github.com/zephyr4123/snug/releases/tag/v2.16.2) 修复 macOS 台前调度把缩略图尺寸当作窗口尺寸的问题。Windows 的[电脑副屏撤屏逻辑](../crates/snug-core/src/desk/engine.rs)在逐个搬移前重新读取实际窗口，跳过已移走或最小化的窗口。回归测试 `computer_evacuation_rechecks_size_screen_and_minimization_before_moving` 模拟枚举后窗口状态发生变化。
- [v2.16.3](https://github.com/zephyr4123/snug/releases/tag/v2.16.3) 恢复合盖时被 macOS 关闭的内建屏，并保护多屏撤除时的窗口位置。Windows 沿用系统电源策略。[窗口快照恢复](../crates/snug-win/src/window.rs)会先确认目标中心点仍有活动显示器。回归测试 `delayed_restore_keeps_windows_off_a_retired_screen` 同时覆盖已下线的屏和仍有效的屏。

### v2.16.0 ToDesk 与 v2.16.1 RustDesk 更新评估

原版 [v2.16.0 发布说明](https://github.com/zephyr4123/snug/releases/tag/v2.16.0)将 ToDesk 支持列为新增功能，并报告 iPhone 真机与 Android 模拟器全流程测试。原版 macOS 适配用 `ToDesk_Session` 和 ScreenCaptureKit 信号，这些不能直接假定适用于 Windows。独立 Windows C# 参考在 [`nicocart/snug-win` v1.10.0 commit `4f1a8a7d5a`](https://github.com/nicocart/snug-win/commit/4f1a8a7d5a)记录了 ToDesk 5.2.3.0 的 `ToDesk.exe --isVideoSession=true`，旧 4.x 可能使用 `ToDesk_Session.exe`；普通 GUI、service、摄像头和 MCP 子进程不应建立桌面会话。推流只供当前屏幕识别，`.xlog` 未解析。参考仓库明确仍需真实 Windows 客户端验证生命周期。

Rust 候选现以默认关闭的实验项接入专用 Windows 会话进程信号：按当前交互 Windows session 检测，精确解析会话参数，读取失败为 Unknown；不以 ToDesk 安装、普通 GUI 或捕获日志猜测连接，不做自动屏幕分辨率切换。该接入只验证了代码与自动化状态机，不等于真实 ToDesk 连断、当前投射屏幕、输入注入、建撤屏和触摸验收。得到用户授权后需接入真实 Windows 客户端与手机，验证连接、断开、重连、切屏和手势。

v1.10.0 的触摸对话框功能还会按附属模态框尺寸自动改手机屏宽度；它违反“分辨率由用户明确应用”的项目约定，因此不移植自动切档。未来可单独评估不改分辨率的保留可见方案。

v2.16.1 修复 RustDesk 1.5.4+ 拒绝第三方进程访问 macOS/Linux 本机 IPC 后的会话识别，改为从 RustDesk 日志判断推流；官方记录验证了 1.5.3 与 1.5.5。Windows 实现走不同边界：`crates/snug-win/src/rustdesk/pipe.rs` 连接 RustDesk 命名管道，并核对服务端进程镜像、PID 代次和 Windows 会话身份，因此不应照搬 Unix IPC 的日志迁移。RustDesk Windows 1.5.4+ 是否仍可正常建立连接、建撤屏和接收输入尚无双端实测，标记为待验证。[v2.16.1 发布说明](https://github.com/zephyr4123/snug/releases/tag/v2.16.1) · [本地管道校验](../crates/snug-win/src/rustdesk/pipe.rs)

### 历史下载方法

2026-11-22 检查时，本机 `git fetch` 经 schannel 出现 `SSL/TLS connection failed`，当时使用下列 ZIP 下载方式。这是历史排障记录，当前网络和代理地址需另行核验。

```powershell
$ProgressPreference='SilentlyContinue'
Invoke-WebRequest -Uri "https://codeload.github.com/nicocart/snug-win/zip/refs/heads/main" `
  -OutFile "$env:TEMP\snug-win-main.zip" -Proxy "http://127.0.0.1:7890" -UseBasicParsing
Expand-Archive "$env:TEMP\snug-win-main.zip" -DestinationPath "$env:TEMP\snugwin"
```

也可使用 GitHub API（`api.github.com`）查询提交列表。

## 历史检查记录

以下结论只描述对应日期的代码；当前状态以顶部五库矩阵和本轮整合记录为准。

**2026-11-22**：核对 Windows C# v1.3.2 和 macOS v2.7.4。吸收了建屏时的 EDID 身份绑定、窗口跨屏搬移中转重试及旧机型名兼容。

- C# 版：最新 `8cc51835`（v1.3.2），包含社区 PR、macOS v2.7.4 同步、EDID 归属、
  UIA/会话与离线恢复调整。Rust 已按 VDD 的 EDID connector ID 精确认屏，身份缺失时不会猜选新显示器。
  尚未上线的屏通过 `EnumDisplayDevicesW` 的 monitor interface 查回 PnP 父适配器和 EDID，
  不将顶层硬件 ID 或子设备的注册表路径误当作 PnP 实例 ID。
- 窗口首次移动后仍落在目标屏外时，先经主屏中转，再重试一次；仍失败则沿用现有原位恢复流程。
  回归覆盖实际中转顺序、成功摆放和重复误放后的有限退出与原位恢复。
- macOS 版：最新 `5b411227`，最新功能 release 为 v2.7.4。
  v2.7.4 修复镜像屏的分辨率恢复；macOS 把镜像从属屏单独设模式/位置会破坏镜像布局。
  Windows 当前通过 CCD source/GDI 模式管理；尚无证据证明有同样的 target 级副作用，因此不照搬过滤规则。
- C# 的 `legacyNames` 兼容已为 Apple iPad 旧英文型号名登记，避免重载配置后机型名及设备类型过期。
- C# 的离线恢复依赖目标身份、远端独占判断与有界重建。Rust 目前没有等价生命周期与独占能力，
  仅复制重试循环可能改动错误的显示拓扑，暂不移植。
- 常驻主屏、远端设备分类建屏、固定原生像素和“立即结束”属于产品行为改动，本次没有纳入。
- 身份绑定保护针对建屏认领。已认领屏运行中被用户改成克隆拓扑时，现有按 GDI 名查屏的生命周期
  仍缺少持续身份校验；不把本次改动视为完整的克隆屏保护。在线建屏、热插拔和 Windows 克隆拓扑仍需真机验收。

**2026-11-18**：C# 版到 **v1.3.0**（`c223cd4`），macOS 版到 **2.6.1**（`c0ceccd`）。

### 本轮修改与验证（2026-11-22）

修改文件：`crates/snug-win/src/display.rs`、`crates/snug-win/Cargo.toml`、
`crates/snug-core/src/desk/engine.rs`、`crates/snug-core/src/desk/test_support.rs`、
`crates/snug-core/src/phone_models.rs`、`assets/phone-models.json`、
`docs/display-parity.md`、`docs/upstream-watch.md`。
删除了按显示名称、分辨率或“第一个新屏”猜测归属的兜底；窗口摆放失败复用既有原位恢复流程。
没有引入新 crate，Windows 绑定只增加现有 `windows` crate 的设备安装 API feature。

- Debug 和 Release 全仓测试各通过 557 项，跳过 1 项需管理员令牌的 staging ACL 测试。
- 两种 profile 的 Clippy correctness / suspicious 硬门禁通过；仍有风格建议，不宣称 Clippy 零警告。
- Release 构建无 rustc 警告；本地打包、Rust / PowerShell SHA-256 交叉校验及静态发布门禁通过（18 项，无跳过）。
- `git diff --check` 通过。四个触及的 Rust 文件仍有 rustfmt 格式差异，本轮未整文件或全仓格式化。
- 本地候选包：`dist/upstream-20261122/snug.exe`，8,883,712 B（8.47 MiB），资源版本仍为 1.0.0；未发布。
  SHA-256：`e6b7428a6e1475a817ba75ca9f4fb15f0e172829fe70b6b821610a8fb0603a7a`。
- 只读检查确认历史 Cherry EDID 和父适配器硬件 ID 符合校验链；当时无虚拟屏在线，不能据此证明在线认领、
  未上线屏扩展或真实窗口搬移已验收。未执行建屏、撤屏、驱动重启或真实远控操作。

## 功能对照

状态说明：✅ 已移植 / 🚧 进行中 / ⬜ 未开始 / ➖ 我们不需要

| 功能 | 来源 | 状态 | 备注 |
| --- | --- | --- | --- |
| 归属记录 `OwnedDisplayBook`（启动清理只拆自己建的屏） | C# 1.3.0 | ✅ `366b5fa` | 不做的后果是同机两版互拆 |
| 建屏超时不再误删未知设备 | C# 1.3.0 `6f548dd` | ✅ `056b501` | |
| 候选 display id 按已有虚拟屏数轮转 | C# 1.3.0 `6f548dd` | ✅ `056b501` | |
| 建屏按 `RegistrationOrder` 从宽到窄注册 | C# 1.3.0 | ✅ `5faa528` | |
| 多屏多机型（一块屏对一台设备，最多 4 块） | 上游 2.6.0 / C# 1.3.0 | ✅ 状态层 + 切换 UI | `DeskSet` `19dee61`，UI `652e02d`；与原版「一块屏一个窗口」的差别见 `docs/multi-screen.md` |
| 机型库扩充（853 款：手机/平板/电脑 + 横竖屏） | 上游 2.6.0 | ✅ `a0a2a4a` | |
| 横屏 6 列网格 | 上游 2.6.0 | ✅ `b155e4c` | 原版 `UpdateResponsiveLayout`：横屏 6 列、竖屏 4 列 |
| 主题 Light/Dark/Auto | C# 1.3.0 `2146d19` | ✅ `608e80c` | 调色板 + `Visuals`，`Auto` 读系统注册表 |
| 重入 pill（手机屏收起后同一会话里点一下重进） | C# 1.3.0 `6491a65` | ✅ `b155e4c` | 托盘项 + 主屏右下角胶囊（复用同一窗口，不新开视口） |
| 托盘「预览手机界面…」 | C# 1.3.0 | ✅ `6ede168` | |
| 桌面手机预览（没装驱动也能看界面） | C# 1.3.0 `f1d64e8` | ✅ `6ede168` | 只读预览窗，缩放走 `ScreenFit::compute_preview_layout` |
| 设置窗改成「控制中心」卡片式首页 | C# 1.3.0 `5e141b9` | ✅ `608e80c` | 五页签索引照 `SelectTab`；首页四张卡 + 多屏页 |
| 机型选择器里的**自定义分辨率** | C# 1.3.0 `PhoneModelWindow` / `CustomModelSection` | ✅ | 没在搜索或搜不到时才露出来；宽高都要填，横向填的自动摆成竖屏 |
| 添加屏时**自定名字** | C# 1.3.0 `AddScreenNameBox` | ✅ | 留空按机型与方向自动取名 |
| 设置/关于窗摆到"从哪块屏点开的"那块屏 | macOS 2.6.1 / C# 1.3.0 | ➖ | 我们的设置窗画在手机屏窗口内，天然就在那块屏上 |
| 应用内打包驱动 + 异步安装 | C# 1.3.0 `db9635d` | ✅ | `settings.rs` + `driver/` 脚本 |
| 关于窗口先定尺寸再居中 | macOS 2.6.1 `5bca1f6` | ➖ | 同上，没有独立关于窗 |
| 两块主屏互换算位置 | macOS 2.6.1 `22a4f65` | ➖ | 只适用于"C# 那样每块屏一个窗口"的形态；我们是单窗口 + 切换，没有两块窗互相换位这回事 |

## 坑（原版踩过 / 我们踩过）

**这一节的每一条都是真机上出过问题的**，改相关代码前先读一遍。

### 原版修过、我们也会遇到的

| 坑 | 症状 | 出处 |
| --- | --- | --- |
| 建屏超时 `Remove(候选 id)` | 把**别人的**虚拟屏拆掉；我们和 C# 版同机时必现 | C# `6f548dd`，我们 `056b501` |
| 候选 id 固定从 0 开始 | 已有虚拟屏时撞号，`wait_for_online` 认错屏或白等超时 | C# `6f548dd`，我们 `056b501` |
| 启动清理 `RemoveAll` | 同机两版互相拆屏 | C# `OwnedDisplayStore` |
| 重复的 DWM 标题栏按钮 | 自绘标题栏上又叠了系统的 最小化/最大化/关闭 | C# `2146d19`（去掉 `WS_SYSMENU`/`WS_MINIMIZEBOX`/`WS_MAXIMIZEBOX`） |

### 我们自己踩过、原版没有的

| 坑 | 症状 | 修法 | 提交 |
| --- | --- | --- | --- |
| `GetWindowTextW` 对同进程窗口同步发 `WM_GETTEXT` | 退出时 UI 线程等 desk 线程撤屏、desk 线程等 UI 线程回消息 → 互等，进程退不出去、虚拟屏残留 | 改 `SendMessageTimeoutW(WM_GETTEXT, 150ms)`，且跳过自己进程的窗口 | `dee0c10` |
| `SetWanted` 只在启动时设一次 | 退出远控后虚拟屏一直挂着，只有杀进程才消失 | 每拍按 `会话 InEpisode && 控制端` 重算，照 C# `OnTick` | `8d6197c` |
| 虚拟屏管道句柄缓存到进程结束 | `pnputil /restart-device` 之后写的是死管道，四个候选全失败且无日志 | 每次操作前 `PeekNamedPipe` 探测，写/读失败即丢弃重连 | `99770bb` |
| UU 推流日志增长单独判新会话 | 本地 GameViewer/游戏时 SLOG 也会增长，造成手机屏重复弹出 | 新会话由覆盖层/控制端准入；已确认会话仍用 SLOG 维持空闲与重连 | 2026-11-20 |
| `ViewportCommand::InnerSize` 与 `SetWindowPos` 抢尺寸 | 窗口 926×1629 比屏小一圈，右边留黑边 | 只用 `SetWindowPos`（物理像素），每帧用 `frame_of` 核对 | `115beb8` |
| 设置窗画在 1080×56 的指示条里 | 设置窗被裁成一条灰边，什么都点不到 | 打开设置时窗口恢复整屏 | `82268b5` |
| 判断"有没有铺窗口"只看 `placed.is_some()` | 点了「‹ 资源库」也永远停在指示条上，回不到列表 | 条件改成 `placed.is_some() && !list_visible` | `37ad208` |
| `Start-Process` 走 ShellExecute 起 exe | 弹「打开文件 - 安全警告」，或干脆不起进程 | 改 `ProcessStartInfo(UseShellExecute=$false)` | `5944a92` |
| 退出时正撞上加屏重试阶梯 | 收尾卡 3 分钟以上、进程 `Responding=False`，用户以为死机 | `Desk::shutdown` 先在队列外取消重试，再带 20 秒上限等撤屏；超时留日志、屏由归属记录兜底 | 2026-11-19 |

### 仍未知 / 未验证

- 托盘右键菜单与双击行为：UIA 能读到图标（`SnugWin - 手机屏：关`），`SendInput` 模拟点击
  始终没命中（DPI 虚拟化导致坐标偏差，`SetProcessDpiAwarenessContext` 无效）；
  2026-11-19 又试了 **UIA 的 `InvokePattern`**，日志没有任何反应（`tray-icon` 的按钮不响应
  UIA 调用）。结论：托盘/设置窗只能手点。用户实际点过是好的。
- 托盘 tooltip 在 UIA 里两段粘在一起（`SnugWin - UU远程手机竖屏伴侣 SnugWin - 手机屏：在线`）：
  **已确认不是 bug**。`tray-icon` 把初始 tooltip 同时用作隐藏窗口的窗口标题，之后
  `set_tooltip` 只改 `NOTIFYICONDATA.szTip`、不改标题，于是 UIA 的 Name = 标题 + szTip；
  鼠标悬停看到的是 szTip（干净的一行）。crate 没有改窗口标题的接口，保留现状（`tray.rs` 有注释）。

## C# 1.3.0 里其它小改动（逐文件数过）

这些不是新功能，是**多屏化必须的前置**或顺手修的问题：

| 改动 | 内容 | 对我们的影响 |
| --- | --- | --- |
| `SerialLane` 抽成独立文件 | 由 `DeskSet` 建**一条共享 lane** 传给所有 desk | 多屏时必须串行化，否则两块屏同时建屏会抢显示配置 |
| `PhoneDesk.ReenterScreen()` | `if (!_wanted \|\| !State.Dismissed) return;` → 清 `Dismissed` 与 `Notice` 再 reconcile | 我们托盘"重新进入"要实现同样的语义 |
| `PhoneDesk.UpdateWish(name, fit, behavior)` | 每拍按 `ScreenPlan.Wish` 更新屏名/比例/行为 | 多屏的驱动力在这里 |
| `EvacuateComputerScreenWindowsAsync` | 电脑屏（非触控）建好后，把落在它范围内的窗口搬到主屏居中 | 否则建一块"电脑屏"会把用户的窗口吞进去 |
| `DetachPlacementForTransfer` + `transferFromOtherScreen` | 把手机屏 A 上的窗口直接转到屏 B，沿用**原始还原坐标** | 多屏之间搬窗口不能丢还原位置 |
| `RecordFileForScreen(id)` | 每块屏一份 `screen-<id>.json` 还原记录 | 现在只有一份 `phone-record.json` |
| `IScreenService.CreateAsync(fit, displayName)` | 建虚拟屏时带名字 | 多块屏在系统里能区分开（现在没有名字参数） |
| `TouchHookService.SetRegions(...)` | 一份区域列表 + `_activeRegion` 按按下点选 | 多屏时钩子要同时管多块屏 |
| `UUSensor` 的会话判定 | UIA 控制端列表优先。列表不可读时使用可核验的捕获状态或 UU 服务进程的持续硬件编码活动 | 见下 |

### 关于 UU 在场判定：我们和原版 1.3.0 不一样，是有意的

历史问题：`.slog` 本地刷新曾直接作为新会话证据，2026-11-18 日志显示无覆盖窗、控制端不可读时，
capture 心跳每几秒翻转，引发反复加屏/撤屏。2026-11-19 的只读采样也确认无手机连接时，
本地 GameViewerServer 仍会周期性增长 streamer 日志。TCP 不能简单补作唯一证据，因为真远程传输
可能走 UDP，空闲时 peer 会消失。

新连接和重连优先使用 UIA 读取的「本机被控中」控制端列表。列表不可读时，用同一 UU 服务进程的持续硬件视频编码活动或可选捕获监视判定。SLOG 心跳只用于短暂维持已有会话。服务端可见窗与 TCP 对端信息仍用于诊断。

macOS 原版 v2.8.2 开始按抓屏流区分切屏和断开。Windows 采用捕获监视提供的进程和捕获状态。同一进程短暂重建抓屏时，已建立的会话最多保留 3 秒的捕获宽限。普通推流日志仍按原规则处理。 [macOS 切屏修复](https://github.com/zephyr4123/snug/pull/57)

CrossDesk Windows v1.7.7 增加了被控端日志。Rust 采用明确的隐私启用、系统音频采集和末位控制端断开记录补充现有探测。控制端和被控端都会输出本地屏幕枚举，枚举只提供诊断信息。 [C# Windows 实现](https://github.com/nicocart/snug-win/commit/5651fa9c86df60e36382ff32f605582203d6b4f8)
`ADVANCE_PAIR_MAX_GAP = ACTIVE_HOLD_WINDOW = 15 秒` 只解决已有连接的短暂空闲续期，不能充当
开始或恢复连接的证据。
