# macOS 原版功能跟进清单

## 2026-12-14 上游基线更新

macOS 主库 `zephyr4123/snug` 已核对至 v2.16.3 和后续主线提交 `ee144779f1`。两个补丁版主要改进撤屏时的窗口归还和合盖恢复，资源库交互沿用 v2.16.0。四个社区分支沿用[上次整合](upstream-integration-20261208.md)的参考版本。

| 来源 | 已进入当前源码 | 明确保留的边界 |
| --- | --- | --- |
| macOS v2.15.0 | 逐屏触摸/桌面模式、字号分档、桌面窗口位置分组、资源库置顶区、最近使用和稳定列表、逐屏远控比例选择 | 不自动改用户已保存分辨率；远控比例和画布适配只生成草稿；macOS Dock 处理不适用于 Windows |
| macOS v2.16.0 | 已按共通流程对齐「App」标题、运行中/全部、置顶分组、独立搜索和运行中卡片操作；全部页采用 72 pt 图标与单行省略。为适应窄屏，列数按宽度在 1–4 列变化；标题与搜索随内容滚动，仅分段控件吸顶。当前尚无 ToDesk 适配 | ToDesk 上游依赖 `ToDesk_Session` 会话进程和 macOS 推流日志；Windows 端的会话、推流屏幕和输入信号待确认，暂不宣称支持 |
| macOS v2.16.1 | 不迁移 Unix IPC 日志回退；Windows 保留具名管道和身份校验 | RustDesk Windows 1.5.4+ 的会话/建撤屏/输入仍需双端实测；不能由 Mac/Linux 的 IPC 修复推断 Windows 已验证 |
| macOS v2.16.2 | 电脑副屏撤屏前重新读取窗口位置和大小，跳过已经移走、隐藏或最小化的窗口 | 优先使用 Windows DWM 可见边框。大窗口按主屏工作区限制尺寸 |
| macOS v2.16.3 | 多屏延迟下线后，恢复窗口前确认旧位置的中心点仍在活动屏上 | 不强制点亮内屏。合盖、唤醒和多屏实际下线顺序仍需硬件验收 |
| Windows v0.2.52 分支 | 逐屏模式、设置重开修复、字号跟随的 Windows 接线 | 远控中的模式切换、焦点和输入仍需真实客户端验证 |
| Windows v1.9.0 分支 | CrossDesk 1.7.8 重枚举和断线输入复位 | 保留共享 CCD 安全保护；手机端真实切屏和键鼠尚未验收 |
| Sunlogin v2.7.5 | 向日葵实验会话接入和会话诊断边界 | 不把推流日志增长单独作为新会话证据 |
| RustDesk v2.13.0 分支 | 普通版只读会话；TangSY 版本的真实画布读取 | 普通版无画布，身份未知时不自动套用比例 |

显示诊断、CrossDesk 和 RustDesk 的源码与测试证据见[整合记录](upstream-integration-20261208.md)。真实客户端与多屏硬件的验收范围见下表。

### ToDesk：等待 Windows 会话信号证据

[原版 v2.16.0](https://github.com/zephyr4123/snug/releases/tag/v2.16.0)新增 ToDesk，并报告 iPhone 真机与 Android 模拟器的完整流程测试。其 macOS 适配使用 `ToDesk_Session` 的进程生命周期作为远控会话证据，用推流日志判断当前投射屏幕；推流日志本身不作为会话依据。上游的进程与日志机制属于 macOS，不能直接移植到 Windows。

Windows 端目前没有已验证的 ToDesk 会话进程名、推流屏幕日志格式或输入注入信号。本项目在确认这些来源前不新增 ToDesk 开关或会话适配。评估进入实现阶段前，需采集 Windows ToDesk 与手机连接时的进程树和开始/结束规律、会话/推流信号、当前观看屏幕、输入来源，并验证切屏、断开/后台和主屏进入行为；只有这些信号稳定后，才决定复用现有适配架构的具体接线。[上游 ToDesk 实测记录](https://github.com/zephyr4123/snug/blob/main/docs/remotes/todesk/README.md) · [信号实现](https://github.com/zephyr4123/snug/blob/main/Sources/Remotes/ToDesk/Logic/ToDeskSignals.swift)

### RustDesk 1.5.4+：不照搬 Unix IPC 回退

Snug v2.16.1 的 RustDesk 修复应对的是 macOS/Linux 上 RustDesk 1.5.4+ 改变 Unix 本机 IPC 访问控制，因而第三方 Snug 无法再读取 `VideoConnCount`；上游改用 RustDesk 日志判定会话。Windows 版的 `crates/snug-win/src/rustdesk/pipe.rs` 使用 Windows 命名管道，并核对服务进程镜像、PID 代次和 Windows 会话；这条实现路径不在上游改动范围内，也不需要替换成日志解析。

仍需在 Windows RustDesk 1.5.4+ 上实测连接/断开、重连、屏幕选择和输入；在该证据完成前，将兼容性标为待实测，不把 Mac/Linux 的修复作为 Windows 通过证据。[v2.16.1 发布说明](https://github.com/zephyr4123/snug/releases/tag/v2.16.1) · [Windows 命名管道校验](../crates/snug-win/src/rustdesk/pipe.rs)

主库 v2.15.0 在选择远控比例后直接更新屏幕。Windows 版按既有产品约定，先填入分辨率草稿，由用户点击「应用分辨率」后生效。该差异是保留的交互行为。[主库逐屏远控适配](https://github.com/zephyr4123/snug/commit/75f5d5dfbcec)

## Windows v2026.12.9

- macOS v2.12.0 加入了逐屏选择触摸或桌面模式。Windows 版支持在桌面设置、触摸屏设置和桌面模式资源库中切换。同屏切换、归还失败后的重试和保留虚拟屏编号已有回归测试。真实远控连接中的手势、键鼠和焦点仍待双端验证。[原版发布说明](https://github.com/zephyr4123/snug/releases/tag/v2.12.0)
- 手机和平板的默认字号及应用记忆分开保存。旧的默认字号和应用记忆会用于手机，电脑的触摸模式使用平板档。桌面资源库按窗口位置分组，显示屏幕名称和最小化状态。
- 此处记录的是 2026-12-08 旧版置顶管理界面；后续 v2.16.0 对齐调整见下节。
- macOS v2.11.2 修复的横屏字号问题与同时登记的两个 HiDPI 档位有关。Windows 版建屏时只向驱动登记当前选择的物理分辨率，已用回归测试核对默认及自定义分辨率的登记结果。[原版发布说明](https://github.com/zephyr4123/snug/releases/tag/v2.11.2) · [Windows 建屏配置](../crates/snug-core/src/screen_plan.rs)

## 2026-12-13 dev 分支 UI 对齐

按原版 v2.16.0 的主要操作流程调整了资源库和设置。

- 触摸模式下，同一应用的窗口合并到一张卡片，可直接置顶。搜索页分开列出 App 与窗口。从在线屏幕的齿轮进入「交互」可调整手势和字号，返回时保留当前屏幕。
- 桌面模式下，「运行中」按窗口位置分组，「全部」按图标排列。点击窗口行执行该行操作，右键菜单或图钉可切换置顶。搜索覆盖未打开的应用，支持方向键选择和回车确认。
- Windows 保留驱动诊断、UU 超级屏复用、系统主屏与多屏控制。修改已有屏幕的机型会保留原尺寸。机型和远控比例建议先填入草稿，点「应用分辨率」后生效。

## Windows v1.5.0 功能跟进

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

## 其他功能与验收情况

| 对照版本 | 功能 | Windows 实现与验收边界 |
| --- | --- | --- |
| [v2.6.0](https://github.com/zephyr4123/snug/releases/tag/v2.6.0) | 多块虚拟屏同时在线 | 在「屏幕」勾选「同时显示已启用的屏幕」，最多 4 块，每块有自己的窗口、资源库和操作目标。已在 Windows 创建 4 个原生窗口，关闭其中一个后其余 3 个保持原位。远控客户端能否列出并切换全部 4 块虚拟屏，仍待实测。 |
| [v2.7.0](https://github.com/zephyr4123/snug/releases/tag/v2.7.0) | 在断线宽限期立即结束会话 | 等待重连期间可从托盘结束本次会话。客户端已重连或另一路远控仍在使用时，先前的点击会失效。 |
| [v2.7.0](https://github.com/zephyr4123/snug/releases/tag/v2.7.0) | 常驻主屏与跨会话保留窗口 | 在「屏幕 → Windows 系统主屏」中选择一块已启用的屏幕，它会常驻。Snug 核对屏幕身份和活动显示路径后切换主屏。选回「不指定」或正常退出时还原原布局，异常退出则在下次启动时核对恢复记录。用户自行调整过布局时保留现状。「始终显示」还可选择在断开后保留窗口。真实远控环境下的主屏切换及还原仍待验收。 |
| [v2.8.0](https://github.com/zephyr4123/snug/releases/tag/v2.8.0) / [v2.8.1](https://github.com/zephyr4123/snug/releases/tag/v2.8.1) | 提前准备虚拟屏与新屏提示 | 可用「始终显示」提前建屏。Snug 观察到新屏晚于当前 CrossDesk 被控端上线时，会提示重启被控端。提示覆盖等待连接和共享中的情况。重启后客户端能否列出新屏仍待实测。 |
| [v2.9.0](https://github.com/zephyr4123/snug/releases/tag/v2.9.0) | 电脑屏资源库与窗口归还 | 可将多个应用窗口移入同一电脑屏，逐个归还，并在退出时按各自的记录恢复。跨屏转移保留最初的位置。 |
| [v2.9.1](https://github.com/zephyr4123/snug/releases/tag/v2.9.1) | 隐藏、最小化与全屏过渡 | 短暂隐藏会再次确认。收进托盘的窗口保留归还记录，最小化窗口按正常矩形恢复。第三方应用自管的独占全屏仍需逐个验收。 |
| [v2.10.0](https://github.com/zephyr4123/snug/releases/tag/v2.10.0) | 调整手机、平板屏清晰度 | 在桌面或手机屏设置的「调整清晰度」中可锁定比例、预览并应用，横竖屏分别记忆。可核实机型原生像素时显示「最清晰」档。已验证窄屏与桌面设置交互，手机串流画质待实测。 |
| [v2.11.0](https://github.com/zephyr4123/snug/releases/tag/v2.11.0) | 逐客户端兼容自检 | 可查看安装版本、进程及当前能否读取会话信号。运行下方 PowerShell 命令可检查 UU，也可将参数换成 `crossdesk` 或 `asklink`。 |

```powershell
.\snug.exe --check-remote uu | Out-String
```
