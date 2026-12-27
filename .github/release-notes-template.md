## Snug v{{VERSION}}

Snug 是配合网易 UU 远程使用的 Windows 工具。它在电脑上创建虚拟手机屏，把选中的窗口放到屏上，方便在手机上操作。

### 下载与运行

下载 `snug.exe`，将它放在当前用户可写的目录，双击运行。程序内嵌虚拟显示器驱动和安装脚本，无需单独安装 .NET 或 Visual C++ 运行库。

| 资产 | 说明 |
| --- | --- |
| `snug.exe` | 可直接运行的单文件 |
| `Snug-v{{VERSION}}-win-x64-selfcontained.zip` | 应用内更新包，包含同一个 `snug.exe` |
| `checksums.txt` | EXE 和 ZIP 的 SHA-256 校验和 |
| `Snug-Self-Signed.cer` | 驱动公开证书；首次安装时由 Snug 在管理员授权后自动导入本机 `Root` 与 `TrustedPublisher` |
| `snug-virtual-display-<版本>-x64-self-signed.zip` | 独立驱动包，供诊断和手动验收使用 |

手动启动时，Windows 会先请求管理员权限。自签驱动首次安装时，Snug 会核对固定证书指纹，将公开证书导入本机「受信任的根证书颁发机构」和「受信任的发布者」，再安装或升级虚拟显示组件。需要查看组件状态或进行修复时，打开「通用 → 驱动与日志」。

需要登录后自动运行时，在「桌面设置 → 通用 → 偏好」开启「登录后以管理员身份启动」。之后登录同一 Windows 管理员账户，Snug 会在后台启动，无需再次确认 UAC。

### 更新

在「通用 → 更新与关于」点击「检查更新」，也可开启「启动时自动检查新版本」。Snug 会从本仓库的 GitHub Releases 检查正式版本，更新包含内嵌的虚拟显示组件。

点击「下载并更新重启」后，Snug 会通过资源管理器打开更新窗口。应用内更新需要 EXE 所在目录可写。从登录自启进入 Snug 时，请先退出后台实例，再打开平时使用的 Snug 程序进行更新。

### 本版变化

{{COMMITS}}

完整差异：{{COMPARE}}

### 已知限制

- 实机验证以 Windows 11 x64 和网易 UU 远程为主。Windows 10 2004 及更高版本尚未完成验证。
- 最多配置 4 块屏（手机、平板或电脑），同一时刻只创建选中的一块。
- 更改分辨率后，在 UU 远程中重新选择屏幕，让点按位置与画面匹配。
- Rust 版与 C# 版共用默认数据目录。升级前请先退出旧版。手动打开新版时，Snug 会迁移同一账户已启用的旧登录自启任务。

### 致谢与许可

- 上游 macOS 原版：[zephyr4123/snug](https://github.com/zephyr4123/snug)
- 上游 Windows C# 版：[nicocart/snug-win](https://github.com/nicocart/snug-win)
- 虚拟显示器驱动：[MolotovCherry/virtual-display-rs](https://github.com/MolotovCherry/virtual-display-rs)
- 本项目采用 MIT 许可，详见 [第三方声明](https://github.com/mirakyux/snug-win-rust/blob/{{TAG}}/THIRD_PARTY_NOTICES.md)。
