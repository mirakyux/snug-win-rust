# macOS 原版功能跟进清单

2026 年 12 月 1 日核对 macOS Snug v2.11.1 与 Windows `dev` 的 `c1d8457`。macOS 的 `main` 在该版本之后有 4 个维护记录提交，产品代码与发布版一致。Windows v1.4.2 正式版默认只显示选中的一块屏幕。[原版发布说明](https://github.com/zephyr4123/snug/releases/tag/v2.11.1) · [发布后的改动](https://github.com/zephyr4123/snug/compare/v2.11.1...662b606d)

## 尚有差距的功能

| macOS 版本 | 操作 | Windows 当前表现 |
| --- | --- | --- |
| [v2.11.1](https://github.com/zephyr4123/snug/releases/tag/v2.11.1) | 用 iPhone Duo 内屏按原生比例显示 | 机型库已有内屏像素，但建屏时横竖方向都会扣除工具栏空间。已有该型号配置也沿用旧比例。原版横屏的「最清晰」为 2670 × 1878。 |
| [v2.4.0](https://github.com/zephyr4123/snug/releases/tag/v2.4.0) / [v2.7.3](https://github.com/zephyr4123/snug/releases/tag/v2.7.3) | 选机型、为同一设备添加另一方向 | 新增屏幕可选设备类别和分辨率。虽然内置机型库，桌面和手机设置都缺少按品牌选换型号的入口。要同时保留横竖两块屏，目前需手动添加第二块。 |
| [v2.8.0](https://github.com/zephyr4123/snug/releases/tag/v2.8.0) | 在 CrossDesk 连接中退出一块屏，再切回来 | Windows 归还窗口后会撤屏。原版保留显示器，使同一次连接仍可选回该屏。Windows 的新屏提示按被控端启动时观察到的屏幕判断，尚未识别旧显示器编号重新映射后哪些屏仍可选。[原版显示器映射](https://github.com/zephyr4123/snug/blob/v2.11.1/Sources/Remotes/CrossDesk/Logic/CrossDeskSlots.swift) |
| [v2.8.2](https://github.com/zephyr4123/snug/releases/tag/v2.8.2) | 跟随 UU 客户端实际观看的屏幕 | Windows 可识别推流活动，并按控制端名称匹配屏幕配置。用户在 UU 内切屏后，Snug 仍缺少当前推流目标的显示器编号。 |
| [v2.7.0](https://github.com/zephyr4123/snug/releases/tag/v2.7.0) | 会话中设定或取消主屏 | 设置页可选「不指定」。托盘和手机资源库缺少只取消主屏并保留当前屏的快捷项。切换桌面原点前，Snug 会先归还已铺设或借入的窗口，无法让这些窗口原样留在远端屏上。 |
| [v2.7.1](https://github.com/zephyr4123/snug/releases/tag/v2.7.1) | 在断线重连等待期间找回鼠标 | 原版在断线时即将停在非主屏虚拟屏上的指针移回主屏。Windows 等到撤屏后才检查指针是否滞留。 |
| [v2.7.4](https://github.com/zephyr4123/snug/releases/tag/v2.7.4) | 保留已有复制显示关系并切换主屏 | Windows 目前只在扩展桌面上切换。发现复制显示时会保留现有布局。 |
| [v2.0.0](https://github.com/zephyr4123/snug/releases/tag/v2.0.0) | 从资源库找到其他系统桌面上的窗口 | Windows 枚举时会过滤桌面窗口管理器隐藏的普通窗口。通过 Win + Tab 切到另一虚拟桌面后，被系统隐藏的窗口不会出现在资源库。 |
| [v2.1.0](https://github.com/zephyr4123/snug/releases/tag/v2.1.0) | 启动时查更新、选择下载源、跨版本升级 | 「启动时自动检查新版本」能保存，但普通启动流程没有发起检查。手动检查从 GitHub 获取最新一版的说明和完整包。原版还能选择国内源、查看错过的各版说明，并只下载变化的部分。 |
| [v2.11.0](https://github.com/zephyr4123/snug/releases/tag/v2.11.0) | 连连控自动建撤屏、新屏重连提示与手势 | Windows 能查安装记录和进程。跟随连接建屏、断开后撤屏、提示重连选新屏，以及按住拖动滚动和长按右键，仍待实现。需要同一次真实连入和断开的 Windows 被控端记录。 |
| [v2.11.1 自检实现](https://github.com/zephyr4123/snug/blob/v2.11.1/Sources/Remotes/UU/Logic/UUCheck.swift) | 排查一次已经结束的远控会话 | Windows 自检报告当前安装版本、进程和部分会话信号。尚不能像原版一样回看远控与 Snug 两边的记录，逐项指出漏识别的会话或推流目标，并对照已验证的客户端版本。 |

## 已实现的功能与验收情况

| 对照版本 | 功能 | Windows 实现与验收边界 |
| --- | --- | --- |
| [v2.6.0](https://github.com/zephyr4123/snug/releases/tag/v2.6.0) | 多块虚拟屏同时在线 | 在「屏幕」勾选「同时显示已启用的屏幕」，最多 4 块，每块有自己的窗口、资源库和操作目标。已在 Windows 创建 4 个原生窗口，关闭其中一个后其余 3 个保持原位。远控客户端能否列出并切换全部 4 块虚拟屏，仍待实测。 |
| [v2.7.0](https://github.com/zephyr4123/snug/releases/tag/v2.7.0) | 在断线宽限期立即结束会话 | 等待重连期间可从托盘结束本次会话。客户端已重连或另一路远控仍在使用时，先前的点击会失效。 |
| [v2.7.0](https://github.com/zephyr4123/snug/releases/tag/v2.7.0) | 常驻主屏与跨会话保留窗口 | 在「屏幕 → Windows 系统主屏」中选择一块已启用的屏幕，它会常驻。Snug 核对屏幕身份和扩展桌面布局后切换主屏。选回「不指定」或正常退出时还原原布局，异常退出则在下次启动时核对恢复记录。用户自行调整过布局时保留现状。「始终显示」还可选择在断开后保留窗口。真实远控环境下的主屏切换及还原仍待验收。 |
| [v2.8.0](https://github.com/zephyr4123/snug/releases/tag/v2.8.0) / [v2.8.1](https://github.com/zephyr4123/snug/releases/tag/v2.8.1) | 提前准备虚拟屏与新屏提示 | 可用「始终显示」提前建屏。Snug 观察到新屏晚于当前 CrossDesk 被控端上线时，会提示重启被控端。提示覆盖等待连接和共享中的情况。重启后客户端能否列出新屏仍待实测。 |
| [v2.9.0](https://github.com/zephyr4123/snug/releases/tag/v2.9.0) | 电脑屏资源库与窗口归还 | 可将多个应用窗口移入同一电脑屏，逐个归还，并在退出时按各自的记录恢复。跨屏转移保留最初的位置。 |
| [v2.9.1](https://github.com/zephyr4123/snug/releases/tag/v2.9.1) | 隐藏、最小化与全屏过渡 | 短暂隐藏会再次确认。收进托盘的窗口保留归还记录，最小化窗口按正常矩形恢复。第三方应用自管的独占全屏仍需逐个验收。 |
| [v2.10.0](https://github.com/zephyr4123/snug/releases/tag/v2.10.0) | 调整手机、平板屏清晰度 | 在桌面或手机屏设置的「调整清晰度」中可锁定比例、预览并应用，横竖屏分别记忆。可核实机型原生像素时显示「最清晰」档。已验证窄屏与桌面设置交互，手机串流画质待实测。 |
| [v2.11.0](https://github.com/zephyr4123/snug/releases/tag/v2.11.0) | 逐客户端兼容自检 | 可查看安装版本、进程及当前能否读取会话信号。运行下方 PowerShell 命令可检查 UU，也可将参数换成 `crossdesk` 或 `asklink`。 |

```powershell
.\snug.exe --check-remote uu | Out-String
```
