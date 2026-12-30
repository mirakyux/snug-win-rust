# 上游版本与取舍

[Windows 功能与兼容范围](macos-feature-gaps.md)列出当前版本支持的操作和限制。这里记录 Windows 实现采用的上游版本、代码依据和平台差异。[旧版跟进记录](../archive/upstream-history.md)保留早期版本对照和实测结果。

## 参考版本

截至 2026-12-30，macOS 主库已核对至 v2.17.3，四个社区分支沿用各自最近核对的版本。表中的版本号属于各自仓库，远控软件本身的版本另行标明。

| 仓库 | 核对版本与提交 | 对 Windows 实现的影响 |
| --- | --- | --- |
| [zephyr4123/snug](https://github.com/zephyr4123/snug) | [v2.17.3](https://github.com/zephyr4123/snug/releases/tag/v2.17.3)（2026-12-30），主线 `bbb43cc7e9` | v2.17.1 先收起 Snug 自己的面板再撤屏，v2.17.2 修复远控旋转后恢复屏幕方向，v2.17.3 收口跨屏换窗归属与取消询问后的关闭按钮状态。方向恢复和面板生命周期依赖 macOS；Windows 沿用现有撤屏前归还窗口、触控屏手势边界和跨屏归属实现，不直接移植 Swift 专属代码。 |
| [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | v0.2.52 · `4d133ac340` | Windows 逐屏模式切换、设置窗口重开、应用字号跟随与窗口归还。 |
| [nicocart/snug-win](https://github.com/nicocart/snug-win) | v1.10.0 · `562102b0a0` | 显示器身份核验、CrossDesk 1.7.8 重新枚举屏幕、断线时重置输入和 ToDesk 视频会话识别。 |
| [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | v2.7.5 · `be7d7c1e9c` | 向日葵实验选项按被控桌面会话建屏和撤屏。单凭日志增长无法确认新连接。 |
| [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | v2.13.1 · `cb98202617` | 普通 RustDesk 提供只读会话检测，扩展版还可提供视口。该版本主要调整 macOS CI、合盖撤屏和文件面板。 |

[2026-12-08 的五库整合记录](../archive/upstream-integration-20261208.md)保留了此前 v2.15.0 基线、各分支当时的提交和分项测试结果。

## v2.17.3：最新上游收口（Windows 的取舍）

上游已从 v2.17.0 发布到 [v2.17.3](https://github.com/zephyr4123/snug/releases/tag/v2.17.3)，对应主线提交 `bbb43cc7e93717cd641b94c32627101d78daf36c`。逐项核对 `v2.17.0..v2.17.3` 后，Windows 需要保持的边界如下：

- **v2.17.1（#74）**：macOS 在撤屏前先收起 Snug 自己的面板，避免资源库残留到主屏。Windows 的 `Desk::remove_screen` 已先归还窗口、再撤显示器并把状态切回资源库；关闭进程时由 `PhoneHomeApp::finish` 统一收控制器。Windows 不直接照搬 macOS 的 `WindowService`，面板在撤屏瞬间的可见性仍由 Windows UI 路径负责。
- **v2.17.2（#97）**：远控把 macOS 屏幕转向后，撤屏时恢复原方向。Windows 的虚拟显示驱动方向由 Windows 显示配置管理，当前无同一运行路径；不移植 macOS 的旋转恢复逻辑。
- **v2.17.3（PR #76）**：把换窗跟随的跨屏归属检查集中到 `DeskSet`，并在询问弹窗取消或停止监视后恢复关闭按钮拦截。Windows 已在 `snug-core::desk::DeskSet` 统一执行跨屏转移，并由关闭按钮状态代数使过期查询失效；本次核对没有新的 Windows 专属改动。

因此本项目的「跟进上游」基线更新为 v2.17.3；后续若出现 Windows 端对应报告，应在现有 `DeskSet` / `Desk` 入口修复，而不是引入 Swift 平台层。

## v2.17.0：Mac 自己的屏幕手势（Windows 不移植）

[v2.17.0](https://github.com/zephyr4123/snug/releases/tag/v2.17.0) 的唯一运行功能是 [Issue #96](https://github.com/zephyr4123/snug/issues/96)：在不启用 Snug 虚拟屏时，也可以让远控输入在 Mac 自己的内建或外接显示器上翻译为单指滚动、长按拖动和长按松开右键。功能默认关闭，只有总手势开关、Mac 屏手势开关、辅助功能权限和远控在线四项同时满足时才接管实体屏；断连、重排或关闭监听时会补齐滚动结束并清理管线状态。

Windows 端不直接移植这项功能。当前 `Controller::sync_touch` 只为已确认上线的 Snug 触控屏建立 `TouchPane` 区域，实体屏不会进入手势接管范围；这条边界保护本机鼠标、触控板和实体显示器布局。Windows 仍支持在 Snug 虚拟屏上使用现有触控手势，v2026.12.30 的远控比例与分辨率行为不变。上游其余提交只是原型、说明、测试和远控能力文案，没有新的 Windows 可复用运行逻辑。

## v2.16.5：手机竖屏铺满整屏

[v2.16.5](https://github.com/zephyr4123/snug/releases/tag/v2.16.5) 新增「铺满整屏」适配项：按机型原生比例建议分辨率，不为远控工具栏留边；使用前应先隐藏会遮住画面的工具栏。竖屏比例上限从 2:1 放宽到 3:1，更长的手机可以减少上下黑边。

Windows 端已接入同一编辑器行为。选择「铺满整屏」或具体远控后只更新当前分辨率草稿，仍需点击「应用分辨率」才写入配置和显示器。CrossDesk、RustDesk、连连控和 ToDesk 的竖屏建议会在超过 2:1 的部分扣除最多 62 点传感器区域；UU 远程继续使用原有工具栏占位。已保存的显式分辨率不会因上游版本变化自动改写。

## v2.16.4：外接屏在线，鼠标却移不过去

[从上次核对的 `ee144779f1` 到 `afafa18af3` 的 6 个提交](https://github.com/zephyr4123/snug/compare/ee144779f142861ff6f9da0a12435627512dfb9b...afafa18af3194334f79b394e36cf2a64a8913f40)中，唯一影响运行行为的是 yupeng 的 [PR #94](https://github.com/zephyr4123/snug/pull/94)。在报告的三屏 Mac 上，新手机屏占了右屏的位置，右屏被挤到只与左屏碰角的位置。撤屏后系统已接通右屏，旧逻辑却把它移回了角落。

Windows v2026.12.30 沿用[共用边判定和新屏让位](../../crates/snug-win/src/display/primary/arrangement.rs)，但只在能接回本次加撤屏失去通路的实体屏时自动调整。已经能从实体主屏一路移入的布局，即使坐标变了也会保留。Windows 逐块建撤屏，每次只有刚建好的那块 Snug 屏可以让位。[提交条件](../architecture/display-parity.md#加撤屏后恢复鼠标通路) · [三屏验收](display-acceptance.md#三屏之间移动鼠标)

## 2026-12-16 的 PR 与 Issue

检索范围覆盖主库的 26 个 PR 和 60 个 Issue，包含已关闭条目。以下三项由 [Windows 提交 `9275942`](https://github.com/mirakyux/snug-win-rust/commit/9275942a60d22c1ae797a134bf6853d5a08770e5)引入，随 v2026.12.21 发布。真机验证场景见[验收清单](end-to-end.md)。

| 来源 | 采用的做法与限制 |
| --- | --- |
| [PR #76](https://github.com/zephyr4123/snug/pull/76) 新窗口跟随 | [窗口枚举](../../crates/snug-win/src/window.rs)记录同进程已有的顶层窗口，包括隐藏窗口。[窗口跟随](../../crates/snug-core/src/desk/engine.rs)要求前台直接切到新窗口，核对进程启动时间和其他屏幕的归属记录，仅保留一层返回目标。 |
| [PR #36](https://github.com/zephyr4123/snug/pull/36) 与 [Issue #29](https://github.com/zephyr4123/snug/issues/29) 断连后找不到指针 | [会话控制器](../../crates/snug-app/src/controller.rs)利用现有的重连等待状态持续检查指针。仅在能确认源屏归属、唯一实体主屏和指针位置时移动。 |
| [PR #43](https://github.com/zephyr4123/snug/pull/43) 与 [Issue #13](https://github.com/zephyr4123/snug/issues/13) 镜像与刷新率 | Windows 复制组共用一个显示源。[模式恢复](../../crates/snug-win/src/display.rs)跳过整个复制组，写入独立屏之前核对原设备路径与显示源。 |

[本库 Issue #3](https://github.com/mirakyux/snug-win-rust/issues/3) 来自 C# 版用户，提供了显示源重新编号和重复路径的排查线索。Windows 版按同一适配器上的唯一实体目标复核屏幕身份。[建屏诊断](../../crates/snug-win/src/display_diagnostics.rs)按适配器与目标编号合并多条可选路径。疑似残留仅供诊断，清理仍需确认归属。

[PR #91](https://github.com/zephyr4123/snug/pull/91) 的台前调度和 [Issue #92](https://github.com/zephyr4123/snug/issues/92) 的内建屏问题依赖 macOS。Windows 继续读取实际窗口尺寸，并遵循系统电源策略。

## Windows 与 macOS 的实现差异

### 撤屏和窗口位置

核对了 [v2.16.1 至主线 `ee144779f1` 的 24 个提交](https://github.com/zephyr4123/snug/compare/v2.16.1...ee144779f142861ff6f9da0a12435627512dfb9b)。v2.16.3 发布后至该提交只有 Homebrew、公告和项目记录等变化。

- [v2.16.2](https://github.com/zephyr4123/snug/releases/tag/v2.16.2) 修复了 macOS 台前调度把缩略图尺寸当作窗口尺寸的问题。Windows 在移动窗口前重新读取大小和位置，优先使用 DWM 可见边框。跳过已移走、隐藏或最小化的窗口，尺寸过大时限制在主屏工作区内。[多屏回归](../../crates/snug-core/src/desk/set.rs)中的 `computer_evacuation_rechecks_size_screen_and_minimization_before_moving` 覆盖枚举后窗口状态的变化。
- [v2.16.3](https://github.com/zephyr4123/snug/releases/tag/v2.16.3) 恢复合盖时被 macOS 关闭的内建屏，并保护多屏撤除时的窗口位置。Windows 在[恢复窗口快照](../../crates/snug-win/src/window.rs)前检查目标中心点仍在活动显示器上。`delayed_restore_keeps_windows_off_a_retired_screen` 同时覆盖已下线和仍有效的屏幕。

### 远控会话识别

**UU 远程** 的历史误判来自本地游戏也会写入推流日志。2026-11-18 曾观察到无控制端时反复建撤屏，次日又在没有手机连接时复现日志增长。[Windows 观测](../../crates/snug-win/src/uu.rs)优先读取「本机被控中」的控制端列表。列表不可读时，可核对同一服务进程的持续硬件编码或完整捕获监视。SLOG 只能在最近一次有效证据后的 15 秒内维持已有会话。参考[切屏修复 PR #57](https://github.com/zephyr4123/snug/pull/57)，[会话状态机](../../crates/snug-core/src/session.rs)给同一进程重建抓屏留出最多 3 秒。

**CrossDesk** 从 Windows 1.7.7 开始提供被控端日志。参考 [C# 实现](https://github.com/nicocart/snug-win/commit/5651fa9c86df60e36382ff32f605582203d6b4f8)，被控端隐私启用、系统音频采集和末位控制端断开记录可补充会话探测。两端都可能输出屏幕枚举记录，因此这些记录只用于诊断。1.7.8 的 `slot 0` 标识新一轮屏幕枚举。

**ToDesk** 的 [macOS v2.16.0](https://github.com/zephyr4123/snug/releases/tag/v2.16.0) 使用 `ToDesk_Session` 和 ScreenCaptureKit，上游报告的测试设备包括 iPhone 和 Android 模拟器。Windows 参考 [C# v1.10.0 的进程检测](https://github.com/nicocart/snug-win/commit/4f1a8a7d5a)。ToDesk 5.2.3.0 的视频会话使用 `ToDesk.exe --isVideoSession=true`，旧 4.x 可能使用 `ToDesk_Session.exe`。[Windows 探测](../../crates/snug-win/src/todesk.rs)限于当前登录会话，排除普通界面、服务、摄像头和 MCP 辅助进程。推流采样只能帮助识别投射屏幕，未解析二进制 `.xlog`。

**RustDesk** 从 1.5.4 开始限制 macOS/Linux 上的第三方进程通过本机 IPC 读取 `VideoConnCount`。[macOS v2.16.1](https://github.com/zephyr4123/snug/releases/tag/v2.16.1) 改为读取日志，上游验证过 1.5.3 和 1.5.5。Windows 保留[命名管道校验](../../crates/snug-win/src/rustdesk/pipe.rs)，核对服务端进程映像、PID 代次和 Windows 会话。Windows 双端兼容性仍需单独验证。

### 屏幕分辨率

[macOS v2.15.0 的逐屏远控适配](https://github.com/zephyr4123/snug/commit/75f5d5dfbcec)在选择比例后直接更新屏幕。Windows 将建议写入草稿，由用户点击「应用分辨率」确认。C# v1.10.0 按附属对话框尺寸自动切换触摸屏宽度的行为也会覆盖用户选择，因此未采用。

[Issue #95](https://github.com/zephyr4123/snug/issues/95) 提出的原生比例开关仍是建议。Windows 已支持逐屏[自定义分辨率](../guide/usage.md#调整已有屏幕的分辨率)。以 1320 × 2868 为例，保存并重读配置后，[建屏计划](../../crates/snug-core/src/screen_plan.rs)保留原始像素、660 × 1434 的逻辑尺寸和触摸模式。报告者的无黑边结果来自 macOS 独立虚拟屏，Windows 上的 UU 实际画面仍需双端验证。
