<p align="center"><img src="crates/snug-app/assets/snugwin-logo.png" width="112" height="112" alt="Snug for Windows 图标"></p>

<h1 align="center">Snug for Windows</h1>

<p align="center">
  用手机和平板远程操作 Windows 应用。<br>
  手机、平板和电脑虚拟屏 · 触屏手势 · 应用资源库
</p>

<p align="center">
  <a href="https://github.com/mirakyux/snug-win-rust/releases/latest/download/snug.exe"><strong>下载 snug.exe</strong></a>
  · <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v1.5.0">v1.5.0 发布说明与证书</a>
  · <a href="docs/usage.md">使用指南</a>
</p>

Snug 在被控电脑上创建独立的虚拟屏幕。通过 UU 远程切换到这块屏幕，再从 Snug 的应用资源库选择窗口，即可在手机或平板上操作 QQ、浏览器和其他 Windows 应用。控制端使用远控客户端，Snug 安装在被控电脑上。

Snug for Windows 是独立维护的 Rust 版，应用和虚拟显示驱动随单个 EXE 交付。v1.5.0 新增多屏同时在线、按机型配置横竖屏，以及会话中的 Windows 主屏切换。 [macOS 原版](https://github.com/zephyr4123/snug) · [原版功能跟进清单](docs/macos-feature-gaps.md) · [第三方声明](THIRD_PARTY_NOTICES.md)

## 界面预览

<p align="center">
  <img src="docs/images/mobile-library.png" width="260" alt="手机屏的应用资源库，包含搜索和运行中、全部两个页签">
  <img src="docs/images/mobile-settings.png" width="260" alt="手机端的屏幕设置，包含显示模式和分辨率">
  <br>
  手机端的应用资源库和屏幕设置
</p>

## 下载与安装

发布包面向 Windows x64。实际安装和远控验证以 Windows 11 x64 和网易 UU 远程为主。 [发布页](https://github.com/mirakyux/snug-win-rust/releases/latest)

1. 下载 **snug.exe**，放到当前用户有写入权限的固定目录。
2. 首次安装时，按同一版本发布说明核对 EXE 和公开证书的 SHA-256。需要信任项目自签证书的电脑，可按 Windows 测试证书说明配置。驱动能否加载取决于该电脑的签名策略。 [v1.5.0 发布说明](https://github.com/mirakyux/snug-win-rust/releases/tag/v1.5.0) · [Microsoft 测试证书说明](https://learn.microsoft.com/zh-cn/windows-hardware/drivers/install/installing-test-certificates)
3. 双击 **snug.exe**，在 Windows 权限提示中允许以管理员身份运行。Snug 会在后台准备驱动，启动后可从系统托盘打开设置。

升级已有安装时，先从托盘退出旧版，再替换 EXE 并启动新版本。

## 快速上手

1. 在电脑和手机上安装并打开 UU 远程，在电脑上启动 Snug。 [网易 UU 远程](https://uuyc.163.com/)
2. 双击 Snug 托盘图标打开桌面设置。在「屏幕 → 手机屏显示」选择「连接时显示」。
3. 从手机连入电脑，在 UU 的屏幕列表切换到「Snug 手机屏」。
4. 在屏上的应用资源库轻点应用或窗口。轻点底部指示条可以返回列表并切换窗口。
5. 断开连接后，Snug 会还原窗口并按显示模式撤下虚拟屏。需要提前建屏时，可以把显示模式改为「始终显示」。

## 屏幕、手势与字号

| 功能 | 使用方式 |
| --- | --- |
| 手机、平板和电脑屏 | 在「屏幕」中按品牌选型号，或自定义分辨率。手机和平板可添加同一设备的另一方向。勾选「同时显示已启用的屏幕」后，最多可同时使用 4 块 Snug 虚拟屏。 |
| Windows 系统主屏 | 在「屏幕 → Windows 系统主屏」指定已启用的虚拟屏。在托盘选「取消设为主屏」可还原主屏并保留当前屏。 |
| 固定分辨率 | 在屏幕详情页点击「应用分辨率」才会更改已配置的尺寸。打开或切换应用时沿用当前分辨率，升级会保留既有尺寸。 |
| 触屏手势 | 在「交互」中按需开启单指滚动、长按拖选或长按触发右键。窗口铺到触屏后，可在底栏调字号，或横滑返回上一窗口。 |
| 应用资源库 | 可浏览运行中的窗口、搜索或打开应用。电脑虚拟屏可从左边缘打开资源库，切换或移入窗口。 |
| 虚拟屏投影 | 从桌面设置或托盘打开在线虚拟屏的投影。点击画面可在虚拟屏的对应位置单击。 |

要改变虚拟屏上 QQ 或资源管理器等应用的显示大小，可在 Snug 的屏幕设置中查看当前缩放并打开 Windows 显示设置。选中这块 Snug 虚拟屏，再调整系统缩放。桌面设置跟随所在实体屏的缩放，手机界面使用独立缩放。 [画面与字号设置](docs/usage.md#缩放和字号)

<p align="center">
  <img src="docs/images/desktop-display-settings.png" width="640" alt="Snug 桌面设置的屏幕详情，展示虚拟屏缩放、分辨率和应用按钮">
  <br>
  Windows 桌面设置中的虚拟屏详情
</p>

## 登录自启、更新与排障

- **登录自启**。用当前管理员账户打开 Snug，在「桌面设置 → 通用 → 偏好」开启「登录后以管理员身份启动」。该账户下次登录时，Windows 任务计划程序会直接以管理员权限在后台启动 Snug。
- **检查更新**。在「通用 → 更新与关于」手动检查，或开启「启动时自动检查新版本」。更新从本项目的 GitHub Releases 获取，可查看跳过的版本说明。 [更新说明](docs/usage.md#登录自启与更新)
- **虚拟屏未出现**。打开「通用 → 驱动与日志」查看组件状态，选择「重试连接」或「安装或修复驱动」。更改分辨率后，如果 UU 点按位置偏移，在 UU 中切换到另一块屏再切回来。 [排障步骤](docs/usage.md#排查常见问题)

## 兼容性

- UU 中已有一块独立扩展的超级屏时，可以在「屏幕」里选择复用，再重启 Snug。此模式由 UU 管理分辨率和缩放。真实超级屏连接及推流切屏仍待验证。 [多屏与设备](docs/multi-screen.md)
- CrossDesk、连连控和向日葵均提供默认关闭的实验性接入，可在「通用 → 偏好」启用。CrossDesk 手机端使用「绝对鼠标」，连连控使用「触控」。不同客户端的实机验证范围见使用指南。 [使用指南](docs/usage.md#其他远控客户端) · [实机验收](docs/acceptance.md)

## 开发

仓库默认分支 `main` 保留稳定代码，日常开发在 `dev` 进行。开发环境使用 Rust 1.89 或更高版本、MSVC 工具链和 Windows SDK。

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

上述命令构建开发用程序。将驱动嵌入 EXE 前，先准备与源码对应的已签名驱动归档。 [驱动构建](driver/README.md) · [打包与发布](docs/release.md) · [更新记录](CHANGELOG.md)

## 许可

Snug 及仓库维护的虚拟显示驱动采用 MIT 许可证。项目也参考了 Windows 社区的 SnugWin 实现。 [应用许可证](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md) · [SnugWin 社区项目](https://github.com/nicocart/snug-win)
