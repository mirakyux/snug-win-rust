# 上游跟进历史

以下记录按当时的版本和测试环境整理，表中列出的限制可能已随版本更新。当前方案见[上游版本与取舍](../development/upstream-watch.md)，使用范围见[Windows 功能与兼容范围](../development/macos-feature-gaps.md)。

## 2026-12-13 的触摸与桌面资源库

Windows 开发版按 macOS v2.16.0 调整了资源库和设置，随后在 Windows v2026.12.15 发布。

- 触摸模式把同一应用的窗口合到一张卡片，可直接置顶。搜索结果按 App 和窗口分组。标题和搜索框随内容滚动，「运行中」「全部」切换控件吸顶。「全部」页图标为 72 pt，按可用宽度排成 1 到 4 列，长标题单行省略。
- 在在线屏幕的齿轮菜单打开「交互」可调整手势和字号，返回时保留当前屏幕。
- 桌面模式按窗口位置分组，也可按图标浏览所有应用。点击窗口行执行该行操作，右键菜单或图钉可切换置顶。搜索覆盖未打开的应用，支持方向键和回车确认。
- Windows 保留驱动诊断、UU 超级屏复用、系统主屏和多屏控制。修改已有屏幕的机型时保留原尺寸，机型和远控比例建议先填入草稿。

## Windows v2026.12.9

与该版本对应的[五库整合记录](upstream-integration-20261208.md)以 macOS v2.15.0 为基线。当时对照的 RustDesk 社区分支是 v2.13.0。

- [macOS v2.12.0](https://github.com/zephyr4123/snug/releases/tag/v2.12.0) 加入逐屏触摸或桌面模式。Windows 版在桌面设置、触摸屏设置和桌面资源库都可切换。同屏切换、归还失败后重试和保留虚拟屏编号已有回归测试，远控中的手势、键鼠和焦点待双端验证。
- 手机和平板的默认字号及应用记忆分开保存。旧版字号和应用记忆归入手机档，电脑触摸模式使用平板档。桌面资源库按窗口位置分组，显示屏幕名称和最小化状态。当时的「管理置顶」入口已被后续的卡片操作替代。
- [macOS v2.11.2](https://github.com/zephyr4123/snug/releases/tag/v2.11.2) 修复的横屏字号问题与同时登记两个 HiDPI 档位有关。[Windows 建屏配置](../../crates/snug-core/src/screen_plan.rs)只登记所选物理分辨率，当时已回归核对默认及自定义分辨率。

## Windows v1.5.0

| macOS 版本 | 操作 | Windows v1.5.0 的实现与验收 |
| --- | --- | --- |
| [v2.11.1](https://github.com/zephyr4123/snug/releases/tag/v2.11.1) | 用 iPhone Duo 内屏按原生比例显示 | 已按内屏原生比例生成分辨率。「最清晰」横屏为 2670 × 1878。旧配置识别原版默认尺寸后迁移，用户自己选的分辨率继续保留。 |
| [v2.4.0](https://github.com/zephyr4123/snug/releases/tag/v2.4.0) / [v2.7.3](https://github.com/zephyr4123/snug/releases/tag/v2.7.3) | 选机型、为同一设备添加另一方向 | 桌面与手机端的屏幕设置均可按品牌选型号，也可为已有机型添加另一方向。已通过桌面与 320 点宽布局的点击回归，覆盖新建、换型与横竖屏配置。 |
| [v2.8.0](https://github.com/zephyr4123/snug/releases/tag/v2.8.0) | 在 CrossDesk 连接中退出一块屏，再切回来 | 连接期间退出单屏会归还窗口并保留显示器。被控端有完整登记记录时，按登记的显示槽位和当前屏幕判断是否提示重连或重启。控制端重新选屏仍需真实连接验收。 |
| [v2.8.2](https://github.com/zephyr4123/snug/releases/tag/v2.8.2) | 跟随 UU 客户端实际观看的屏幕 | 已接入 Windows 桌面复制事件。完整观察到 UU 服务的采集过程、仅有一块可能的显示适配器且显示源和拓扑持续匹配时，主面板跟随已在线的目标屏。多适配器、监视启动较晚或采集方式不提供目标时显示未知。本机普通权限启动事件采集返回拒绝访问，已授权代理读取真实手机推流仍待验收。 |
| [v2.7.0](https://github.com/zephyr4123/snug/releases/tag/v2.7.0) | 会话中设定或取消主屏 | 托盘和手机资源库可取消系统主屏指定并保留当前屏。铺设、借入窗口的归还记录保存来源屏幕与原点，切换前核对记录，归还时按新原点换算。已覆盖记录兼容和坐标平移。 |
| [v2.7.1](https://github.com/zephyr4123/snug/releases/tag/v2.7.1) | 在断线重连等待期间找回鼠标 | 进入断线宽限期时检查指针，指针位于即将收回的非主屏虚拟屏上时移回主屏。指针已在其他屏时保留原位。 |
| [v2.7.4](https://github.com/zephyr4123/snug/releases/tag/v2.7.4) | 保留已有复制显示关系并切换主屏 | 活动路径能唯一确认、虚拟目标独立时保留物理屏的复制组，只平移桌面原点。复制组的平移与还原已通过构造拓扑测试。此前本机扩展布局通过 Windows 配置校验。真实复制屏切换与还原仍待验收。 |
| [v2.0.0](https://github.com/zephyr4123/snug/releases/tag/v2.0.0) | 从资源库找到其他系统桌面上的窗口 | 资源库通过 Windows 虚拟桌面接口确认其他桌面上的普通窗口，继续过滤系统、工具和应用自行隐藏的窗口。窗口筛选已覆盖回归。实际跨桌面的完整交互仍待验收。 |
| [v2.1.0](https://github.com/zephyr4123/snug/releases/tag/v2.1.0) | 启动时查更新、选择下载源、跨版本升级 | Windows 使用本项目的 GitHub Releases。启用自动检查后，普通启动会查询新版本。跳过多个稳定版本时可查看其发行说明。发布包提供分块索引时可复用旧 EXE，索引无效或重组校验失败会回退到完整 ZIP，并核验 SHA-256。已实测 GitHub 发布附件支持分段下载。 |
| [v2.11.0](https://github.com/zephyr4123/snug/releases/tag/v2.11.0) | 连连控自动建撤屏、新屏重连提示与手势 | 在远控设置中手动启用实验性连连控支持。通过被控端可见的会话浮窗识别连接，接入建撤屏、断线宽限、新屏提示与触控手势。本机没有连连控被控端，真实连入、断开及手机手势待验收。 |
| [v2.11.1 自检实现](https://github.com/zephyr4123/snug/blob/v2.11.1/Sources/Remotes/UU/Logic/UUCheck.swift) | 排查一次已经结束的远控会话 | 远控自检按客户端回看最近 72 小时。能读到的连接、推流目标与 Snug 记录配对，证据不足时显示未知。已验证范围与本机检测到的版本分别列出。 |

### 其他功能与当时的验收范围

| 对照版本 | 功能 | Windows 实现与验收边界 |
| --- | --- | --- |
| [v2.6.0](https://github.com/zephyr4123/snug/releases/tag/v2.6.0) | 多块虚拟屏同时在线 | 在「屏幕」勾选「同时显示已启用的屏幕」，最多 4 块，每块有自己的窗口、资源库和操作目标。已在 Windows 创建 4 个原生窗口，关闭其中一个后其余 3 个保持原位。远控客户端能否列出并切换全部 4 块虚拟屏，仍待实测。 |
| [v2.7.0](https://github.com/zephyr4123/snug/releases/tag/v2.7.0) | 在断线宽限期立即结束会话 | 等待重连期间可从托盘结束本次会话。客户端已重连或另一路远控仍在使用时，先前的点击会失效。 |
| [v2.7.0](https://github.com/zephyr4123/snug/releases/tag/v2.7.0) | 常驻主屏与跨会话保留窗口 | 在「屏幕 → Windows 系统主屏」中选择一块已启用的屏幕，它会常驻。Snug 核对屏幕身份和活动显示路径后切换主屏。选回「不指定」或正常退出时还原原布局，异常退出则在下次启动时核对恢复记录。用户自行调整过布局时保留现状。「始终显示」还可选择在断开后保留窗口。真实远控环境下的主屏切换及还原仍待验收。 |
| [v2.8.0](https://github.com/zephyr4123/snug/releases/tag/v2.8.0) / [v2.8.1](https://github.com/zephyr4123/snug/releases/tag/v2.8.1) | 提前准备虚拟屏与新屏提示 | 可用「始终显示」提前建屏。Snug 观察到新屏晚于当前 CrossDesk 被控端上线时，会提示重启被控端。提示覆盖等待连接和共享中的情况。重启后客户端能否列出新屏仍待实测。 |
| [v2.9.0](https://github.com/zephyr4123/snug/releases/tag/v2.9.0) | 电脑屏资源库与窗口归还 | 可将多个应用窗口移入同一电脑屏，逐个归还，并在退出时按各自的记录恢复。跨屏转移保留最初的位置。 |
| [v2.9.1](https://github.com/zephyr4123/snug/releases/tag/v2.9.1) | 隐藏、最小化与全屏过渡 | 短暂隐藏会再次确认。收进托盘的窗口保留归还记录，最小化窗口按正常矩形恢复。第三方应用自管的独占全屏仍需逐个验收。 |
| [v2.10.0](https://github.com/zephyr4123/snug/releases/tag/v2.10.0) | 调整手机、平板屏清晰度 | 在桌面或手机屏设置的「调整清晰度」中可锁定比例、预览并应用，横竖屏分别记忆。可核实机型原生像素时显示「最清晰」档。已验证窄屏与桌面设置交互，手机串流画质待实测。 |
| [v2.11.0](https://github.com/zephyr4123/snug/releases/tag/v2.11.0) | 逐客户端兼容自检 | 可查看安装版本、进程及当前能否读取会话信号。该版本可在 PowerShell 里用 `snug.exe --check-remote` 检查 `uu`、`crossdesk` 或 `asklink`。 |

## 2026-11-22 的显示器身份与窗口归还

对照 C# v1.3.2（`8cc51835`）和 macOS v2.7.4（`5b411227`），吸收了 EDID 身份绑定、窗口搬移中转重试和 iPad 旧英文机型名兼容。

- 建屏时按 VDD 的 EDID connector ID 认领设备，身份不明时停止认领。未上线屏幕通过 `EnumDisplayDevicesW` 的 monitor interface 查回 PnP 父适配器和 EDID。移除了按显示名称、分辨率或首个新屏猜测归属的逻辑。
- 窗口首次移动后若仍在目标屏外，先经主屏中转再重试一次。仍失败时恢复原位。回归覆盖搬移顺序和重复误放后的退出。
- macOS 对镜像从属屏单独设置模式会破坏镜像布局。当时 Windows 尚未采用镜像过滤规则。已认领的屏改成克隆拓扑后，按 GDI 名查找仍缺少持续身份校验。
- C# 的离线恢复依赖目标身份、远端独占判断与有界重建。Rust 当时不具备相同条件，未移植重试循环。常驻主屏、远端设备分类建屏、固定原生像素和立即结束会话也未进入这次改动。

### 验证记录

当时改动涉及 `crates/snug-win/src/display.rs`、`crates/snug-win/Cargo.toml`、`crates/snug-core/src/desk/engine.rs`、`crates/snug-core/src/desk/test_support.rs`、`crates/snug-core/src/phone_models.rs`、`assets/phone-models.json`、[显示模块对照](../architecture/display-parity.md)和[上游跟进记录](../development/upstream-watch.md)。Windows 绑定仅启用现有 `windows` crate 的设备安装 API 功能。

- Debug 和 Release 各通过 557 项测试，均跳过 1 项需管理员令牌的 staging ACL 测试。两者的 Clippy correctness 和 suspicious 检查通过，仍有风格建议。
- Release 构建无 rustc 警告。本地打包、Rust 与 PowerShell 的 SHA-256 交叉校验和 18 项发布预检通过。`git diff --check` 通过，四份 Rust 文件仍有 rustfmt 格式差异。
- 当时的本地候选包 `dist/upstream-20261122/snug.exe` 为 8,883,712 B（8.47 MiB），资源版本 1.0.0，未发布。SHA-256 为 `e6b7428a6e1475a817ba75ca9f4fb15f0e172829fe70b6b821610a8fb0603a7a`。
- 只读检查确认历史 Cherry EDID 和父适配器硬件 ID 符合校验规则。当时无虚拟屏在线，未验证建撤屏、热插拔、克隆拓扑、驱动重启、窗口搬移或真实远控。

### 当时的下载方法

2026-11-22 检查时，本机 `git fetch` 经 schannel 出现 `SSL/TLS connection failed`，当时使用下列 ZIP 下载方式。这是历史排障记录，当前网络和代理地址需另行核验。

```powershell
$ProgressPreference='SilentlyContinue'
Invoke-WebRequest -Uri "https://codeload.github.com/nicocart/snug-win/zip/refs/heads/main" `
  -OutFile "$env:TEMP\snug-win-main.zip" -Proxy "http://127.0.0.1:7890" -UseBasicParsing
Expand-Archive "$env:TEMP\snug-win-main.zip" -DestinationPath "$env:TEMP\snugwin"
```

也可使用 GitHub API（`api.github.com`）查询提交列表。

## 2026-11-18 起的早期对照

当时的基线为 C# v1.3.0（`c223cd4`）和 macOS v2.6.1（`c0ceccd`）。以下提交说明早期实现，部分界面和显示策略已改版。

| 功能 | 当时的实现或取舍 |
| --- | --- |
| 显示器归属 | 参考 `OwnedDisplayBook`，启动清理只移除自己创建的显示器（`366b5fa`）。参考 C# `6f548dd`，候选编号按已有虚拟屏数量轮转，超时不删除未知编号（`056b501`）。旧版从宽到窄注册分辨率（`5faa528`）。 |
| 多屏与机型 | 最多 4 块屏幕的状态管理和切换界面分别见 `19dee61` 和 `652e02d`。当时为单窗口切换。机型库扩展到 853 款，含手机、平板、电脑与横竖屏（`a0a2a4a`）。 |
| 设置与外观 | 参考 C# `2146d19` 与 `5e141b9`，`608e80c` 加入浅色、深色、跟随系统和五页签控制中心。设置和关于页嵌在手机屏窗口，未采用 macOS `5bca1f6` 的独立居中窗口或 `22a4f65` 的双窗换位。 |
| 机型选择 | 旧版自定义宽高入口仅在未搜索或无结果时显示，自动将横向输入排成竖屏。新增屏幕可命名，留空按机型与方向取名。 |
| 布局与重入 | 当时横屏 6 列、竖屏 4 列。参考 C# `6491a65`，`b155e4c` 使用托盘项和主屏右下角胶囊重新进入同一会话，复用原窗口。 |
| 预览与驱动 | 参考 C# `f1d64e8`，`6ede168` 提供托盘中的只读手机预览，按 `ScreenFit::compute_preview_layout` 缩放。参照 C# `db9635d` 内嵌驱动并异步安装。 |

### 当时遇到的问题

| 现象 | 原因及当时的修复 |
| --- | --- |
| 两个版本同机运行时互相撤屏 | 启动时调用 `RemoveAll`、超时后删除未知候选编号或总从 0 开始试，都会造成误删或认错屏。采用归属记录和候选轮转。 |
| 自绘标题栏叠加系统窗口按钮 | C# `2146d19` 去掉 `WS_SYSMENU`、`WS_MINIMIZEBOX` 和 `WS_MAXIMIZEBOX`。 |
| 退出时进程卡住、虚拟屏残留 | `GetWindowTextW` 对本进程窗口同步发送 `WM_GETTEXT`，桌面与界面线程互等。`dee0c10` 跳过本进程窗口并使用 150 毫秒的 `SendMessageTimeoutW`。 |
| 退出远控后虚拟屏常驻 | `SetWanted` 只在启动时设置。`8d6197c` 改为每次轮询重新计算会话和控制端状态。 |
| 驱动重启后四个候选都失败 | 缓存的管道句柄已失效。`99770bb` 在操作前使用 `PeekNamedPipe` 探测，读写失败后丢弃并重连。 |
| 本机运行游戏时反复建撤屏 | 2026-11-18 至 20 日发现没有远控时 SLOG 也会增长。TCP 对端可能因使用 UDP 或空闲而消失，也不足以单独证明连接。现行判定见[远控会话识别](../development/upstream-watch.md#远控会话识别)。 |
| 926 × 1629 窗口一侧出现黑边 | `ViewportCommand::InnerSize` 与 `SetWindowPos` 同时调整尺寸。`115beb8` 只按物理像素设置尺寸，每帧用 `frame_of` 核对。 |
| 设置窗口只剩一条灰边 | 设置画在 1080 × 56 指示条里。`82268b5` 在打开设置时恢复整屏。 |
| 返回资源库后仍停在指示条 | `37ad208` 同时检查 `placed.is_some() && !list_visible`。 |
| 启动 EXE 时弹出安全警告或未启动 | `5944a92` 使用 `ProcessStartInfo(UseShellExecute=$false)`。 |
| 正在重试加屏时退出要等三分钟以上 | 2026-11-19 改为在队列外取消重试，`Desk::shutdown` 最多等 20 秒。超时后记录日志并保留归属记录。 |

当时 UIA 可读取托盘图标，但 `SendInput` 模拟点击受 DPI 坐标偏差影响，设置 `SetProcessDpiAwarenessContext` 后仍未命中。2026-11-19 试用 UIA `InvokePattern` 也无响应，用户手动点击正常。`tray-icon` 的隐藏窗口标题保留初始提示，`set_tooltip` 只更新 `NOTIFYICONDATA.szTip`。UIA 将两段文字连在一起，鼠标悬停实际只显示一行。

### C# v1.3.0 的多屏实现参考

- `DeskSet` 为多块屏幕共用一条 `SerialLane`，避免同时写入显示配置。`PhoneDesk.UpdateWish` 按 `ScreenPlan.Wish` 更新屏名、比例和行为。`PhoneDesk.ReenterScreen` 在需要屏幕且用户收起后清除收起状态与提示，再核对当前需求。
- `EvacuateComputerScreenWindowsAsync` 将电脑屏范围内的窗口移到主屏。`DetachPlacementForTransfer` 和 `transferFromOtherScreen` 在跨屏搬移时保留最初的还原坐标。
- `RecordFileForScreen(id)` 给每块屏幕保存 `screen-<id>.json`，Rust 早期只有 `phone-record.json`。`IScreenService.CreateAsync(fit, displayName)` 创建时传入屏名，便于在系统中区分各屏。
- `TouchHookService.SetRegions(...)` 按手指按下的位置选择活动区域。`UUSensor` 优先读控制端列表，列表不可读时采用可核实的捕获状态或同一服务进程的持续硬件视频编码。
