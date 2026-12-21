# CrossDesk

在「桌面设置 → 通用 → 偏好」开启「启用 CrossDesk（实验性）」。Windows 适配参考 [CrossDesk](https://github.com/kunkundi/crossdesk) 被控端 1.7.8。

## 手机选屏

1. 先选「始终显示」，等 Snug 屏上线。在屏幕详情的「适配远控」选 CrossDesk，按需填入建议尺寸并点「应用分辨率」。
2. 用手机连入，输入模式选「绝对鼠标」。在客户端的显示器列表选择 Snug 屏。
3. 若找不到新屏，结束所有远控会话。在本机确认被控端空闲后，点「重启 CrossDesk 被控端」，再重新连接。可选空闲自动重启。由后台服务承载的无人值守主机请在 CrossDesk 中管理服务。

会话中确认「退出此屏幕」会归还窗口，并保留显示器供本次连接再次选择。

## 识别依据

[被控端检测](../../../crates/snug-win/src/crossdesk.rs)区分进程代次，从当前日志判断会话和显示器列表。新屏没有出现在该列表时，Windows 仍可能已经建屏成功。[重启条件](../../../crates/snug-win/src/crossdesk/restart.rs) · [会话自检](../../guide/limitations.md#远控会话记录)
