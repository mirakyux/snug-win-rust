# ToDesk

在「桌面设置 → 通用 → 偏好」开启「启用 ToDesk（实验性）」。选择「连接时显示」，用 [ToDesk](https://www.todesk.com) 进入电脑桌面，再从客户端选择显示器。若客户端在连接前就固定了列表，可改为「始终显示」，等 Snug 屏上线后重连。

## 识别依据

[视频会话检测](../../../crates/snug-win/src/todesk.rs)检查当前 Windows 会话中的专用进程，例如带 `--isVideoSession=true` 的 `ToDesk.exe`。普通主界面、摄像头和 MCP 会话不会触发建屏。

目前 Snug 可根据视频会话控制建屏和撤屏，无法据此确定控制端正在看哪块屏。反馈连断或选屏问题时，请附上两端版本和 [`todesk` 自检结果](../../guide/limitations.md#远控会话记录)。
