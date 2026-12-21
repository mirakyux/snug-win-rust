# 向日葵

在「桌面设置 → 通用 → 偏好」开启「启用向日葵（实验性）」。选「连接时显示」后，从控制端进入被控电脑的桌面。若需要提前准备显示器，改选「始终显示」。

## 识别依据

[Windows 探测器](../../../crates/snug-win/src/sunlogin.rs)检查当前交互会话中的 `SunloginClient.exe` 或 `AweSun.exe`，用 `--mod=desktopagent` 判断是否存在被控桌面会话。进程路径或参数不可读时，返回未知。

[Snug 向日葵版](https://github.com/skyvense/snug-sunlogin) 是另一个适配项目。排查本项目时，请提供向日葵 Windows 客户端的实际版本以及 [`sunlogin` 自检结果](../../guide/limitations.md#远控会话记录)。
