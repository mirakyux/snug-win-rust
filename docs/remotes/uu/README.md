# UU 远程

Snug 默认启用 UU 远程检测。在被控电脑和控制端安装 [UU 远程](https://uuyc.163.com/)，确认账号支持虚拟屏选择。[首次连接步骤](../../guide/usage.md#用-uu-远程连接)

## 使用 Snug 创建的屏幕

选「连接时显示」，连入后从 UU 的屏幕列表选择 Snug 屏。若已连接却只看到实体屏，检查 Windows 是否已列出新屏。若已有新屏，刷新 UU 列表，必要时先选「始终显示」再重连。

## 复用 UU 超级屏

在 UU 中准备一块独立扩展的超级屏。在「桌面设置 → 屏幕 → Windows 专属显示行为」勾选「复用现有 UU 超级屏」，重启 Snug。首次启动也可用 `snug.exe --uu-super-screen`。

Snug 使用这一块现有屏显示面板。名称、分辨率和缩放由 UU 管理。若要同时使用多块 Snug 虚拟屏，请改用 Snug 驱动。

## 连接判定

[UU 探测器](../../../crates/snug-win/src/uu.rs)读取被控列表、捕获与编码证据，并观察网络和推流日志。单凭 GameViewer 进程或日志增长不会启动新会话。短暂失去证据时，旧会话可以等待重连。托盘的「立即结束本次远程」可提前结束等待。

检查当前状态可运行 `.\snug.exe --check-remote uu | Out-String`。[查看此前的连接记录](../../guide/limitations.md#远控会话记录)
