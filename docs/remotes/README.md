# 接入新的远控

各客户端独立检测 Windows 被控会话，共用屏幕策略和窗口管理。需要配置已有客户端时，直接打开对应说明。

| 远控 | 自检参数 | 识别依据 |
| :--- | :--- | :--- |
| [UU 远程](uu/README.md) | `uu` | 控制端表、捕获或编码信号，辅以日志与网络状态 |
| [CrossDesk](crossdesk/README.md) | `crossdesk` | 当前被控端进程的会话日志和显示器列表 |
| [连连控](asklink/README.md) | `asklink` | 被控端可见的会话浮窗 |
| [RustDesk](rustdesk/README.md) | `rustdesk` | 本地会话接口，可选画布协议 |
| [ToDesk](todesk/README.md) | `todesk` | 视频会话进程与参数 |
| [向日葵](sunlogin/README.md) | `sunlogin` | 当前 Windows 会话中的桌面代理 |

## 从信号到屏幕

1. 在 [snug-win](../../crates/snug-win/src/) 读取本机客户端信号。区分已连接、已断开和无法判断，核对进程身份、启动时间和所在会话。普通主界面或后台服务的存在不足以确认正被远控。
2. 在 [snug-app](../../crates/snug-app/src/controller.rs) 接入采样、重连和结束逻辑。向日葵和 ToDesk 共用[进程采样器](../../crates/snug-app/src/host_session.rs)。需要独立协议时可参考 [RustDesk](../../crates/snug-app/src/rustdesk_session.rs)。
3. 将会话状态交给[屏幕策略](../../crates/snug-core/src/screen_plan.rs)，让它结合用户选择决定建屏或撤屏。控制端尺寸只能用于填写草稿。
4. 同步[配置](../../crates/snug-core/src/config.rs)、[设置入口](../../crates/snug-app/src/settings/desktop/general.rs)、[自检命令](../../crates/snug-app/src/remote_check.rs)和[历史记录](../../crates/snug-app/src/remote_check/history.rs)。记录客户端版本、接入条件和已验证的平台。

## 验证

分别检查空闲、首次连入、短暂中断、切屏、重新连接、退出和证据读取失败。两种客户端同时连接时，断开其中一个，确认另一会话仍可继续。把真实双端结果和模拟测试分开记录。

[远控会话记录](../guide/limitations.md#远控会话记录) · [端到端验收](../development/end-to-end.md) · [工作原理](../architecture/how-it-works.md)
