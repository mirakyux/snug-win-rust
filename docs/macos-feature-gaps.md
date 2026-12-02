# macOS 原版功能跟进清单

2026 年 12 月 2 日核对了 macOS Snug v2.11.2。该版修复部分手机和平板横屏连接时字号过小的问题，成因与同时登记的两个 HiDPI 档位有关。Windows 版建屏时只向驱动登记当前选择的物理分辨率，已用回归测试核对默认及自定义分辨率的登记结果。下表保留 Windows v1.5.0 的功能与验收记录。[原版发布说明](https://github.com/zephyr4123/snug/releases/tag/v2.11.2) · [Windows 建屏配置](../crates/snug-core/src/screen_plan.rs)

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
