# macOS 原版功能跟进清单

本清单以 macOS Snug v2.11.0 为基准。Windows v1.4.2 正式版默认只显示选中的一块屏幕。下表记录此版本之后在 `dev` 上完成的改动和仍待验证的场景。[macOS v2.11.0](https://github.com/zephyr4123/snug/releases/tag/v2.11.0)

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
| [v2.11.0](https://github.com/zephyr4123/snug/releases/tag/v2.11.0) | 连连控自动建撤屏和原生手势 | Windows 自检已接入安装记录与进程检查。自动跟随连断建撤屏、新屏提示与手势映射尚未实现，需用同一次真实连接和断开的被控端记录确认判断依据。 |

```powershell
.\snug.exe --check-remote uu | Out-String
```
