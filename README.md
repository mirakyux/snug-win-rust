<p align="center"><img src="crates/snug-app/assets/snugwin-logo.png" width="88" height="88" alt="Snug 图标"></p>

<h1 align="center">Snug for Windows</h1>

<p align="center"><strong>让 Windows 窗口适合手机和平板。</strong></p>

<p align="center">
  <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v1.5.0"><img src="https://img.shields.io/badge/Windows_版-v1.5.0-216E57" alt="Windows 版 v1.5.0"></a>
  <a href="#下载与安装"><img src="https://img.shields.io/badge/Windows-x64-245F9C" alt="Windows x64"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/许可-MIT-555B65" alt="MIT 许可证"></a>
</p>

<p align="center">
  <strong><a href="https://github.com/mirakyux/snug-win-rust/releases/download/v1.5.0/snug.exe">下载 v1.5.0 · Windows x64</a></strong> ·
  <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v1.5.0">发布说明</a> ·
  <a href="docs/usage.md">使用手册</a>
</p>

Snug 装在被控 Windows 电脑上，为手机、平板或另一台电脑准备一块符合设备比例的屏幕。比如电脑上已经开着一份清单，手机连入后，在「应用资源库」里点它的窗口标题，就能用竖屏接着读。画面和输入由你使用的远控客户端传输。

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/window-to-phone-mobile.png">
  <img src="docs/images/window-to-phone.png" width="100%" alt="资源库中有一个 Chrome 窗口「周末徒步清单」，右侧展示清单按手机宽度排版的效果。">
</picture>

<sub>操作示意。资源库截自 Snug v1.5.0 的 Windows 预览，清单是同一网页在手机宽度下的 Chrome 画面。</sub>

[v1.5.0 功能](#v150-功能) · [下载安装](#下载与安装) · [第一次连接](#第一次连接) · [窗口操作](#在手机上使用电脑窗口) · [多设备](#为不同设备设置屏幕) · [远控兼容性](#远控客户端与实测版本) · [常见问题](#常见问题)

## v1.5.0 功能

**当前正式版 v1.5.0 · 2026-12-01 发布 · Windows x64 · Rust 实现。**

| 功能 | 可以怎么用 |
| --- | --- |
| **设备专属屏幕** | 手机、平板、电脑分别配置比例和分辨率。按品牌选机型，同一设备可分别保存横屏与竖屏。 |
| **最多 4 屏同时在线** | 各屏有自己的资源库和窗口，控制端从远控客户端的屏幕列表切换。 |
| **应用与窗口资源库** | 启动应用、选择已打开的窗口，支持标题、拼音搜索。电脑屏可移入多个窗口、逐个归还。 |
| **触控与字号** | 可选单指滚动、长按右键和划选操作条。支持的终端与编辑器可在底栏调字号。 |
| **主屏与会话还原** | 可指定常驻 Windows 主屏。默认会话结束后归还窗口和撤屏，断线等待期间也能立即结束。 |
| **更新与诊断** | 从 GitHub 检查更新、查看跨版本说明。建屏首次失败自动收集诊断，也可手动采集显示事件和拓扑。 |

本版以 **macOS Snug v2.11.1** 为功能参照，实现情况、原版功能引入版本与 Windows 验收进度见功能清单。[macOS 原版功能跟进清单](docs/macos-feature-gaps.md)

## 下载与安装

**首次使用请下载 `snug.exe`（7.30 MiB）**，保存在当前账户可写的固定目录，例如 `%LOCALAPPDATA%\Programs\Snug`。双击后允许管理员权限，Snug 会检查并按需安装内嵌的虚拟显示驱动 **0.4.0.13**。手机或平板只需安装远控客户端。

| v1.5.0 发布文件 | 用途 |
| --- | --- |
| [snug.exe](https://github.com/mirakyux/snug-win-rust/releases/download/v1.5.0/snug.exe) | Windows x64 单文件程序，可直接运行。 |
| [自包含 ZIP](https://github.com/mirakyux/snug-win-rust/releases/download/v1.5.0/Snug-v1.5.0-win-x64-selfcontained.zip) | 解压可得到同一份 EXE，也是应用内更新使用的完整包。 |
| [SHA-256 校验文件](https://github.com/mirakyux/snug-win-rust/releases/download/v1.5.0/checksums.txt) · [公开证书](https://github.com/mirakyux/snug-win-rust/releases/download/v1.5.0/Snug-Self-Signed.cer) | 核对下载文件和签名。EXE 与驱动均使用项目自签证书，证书指纹见本版发布说明。 |

**系统与签名。** 本版在 Windows 11 x64 验证了签名、发布包和设置窗口。首次装驱动时，Windows 会按本机证书信任和驱动签名策略决定能否加载。Windows 10 的完整兼容性仍待实测。[证书核对与安装](docs/usage.md#下载与启动)

**从旧版升级。** 打开「通用 → 更新与关于 → 检查更新」。更新来自本项目的 GitHub Releases。手动升级时，先从托盘退出 Snug，再用下载的 EXE 替换旧文件。[更新与登录自启](docs/usage.md#登录自启与更新)

## 第一次连接

以 UU 远程为例。先在两端安装 UU，确认当前账号可切换虚拟屏。[UU 远程](https://uuyc.163.com/)

1. **在电脑上准备屏幕。** 运行 Snug 后，双击托盘图标，打开「屏幕」。启用手机屏，将「手机屏显示」设为「连接时显示」。可以先用默认的 1080 × 1920 竖屏。
2. **在手机上选屏、打开窗口。** 用 UU 连入这台电脑，在 **UU 的屏幕列表**选择「Snug 手机屏」。进入「应用资源库 → 运行中」，点要继续使用的窗口标题。这个 Windows 窗口会铺到手机屏上。
3. **用完把窗口还给电脑。** 轻点底部箭头回到资源库，点当前窗口旁的「还原」。也可以直接断开远控，Snug 会等候重连，等本次会话结束再归还窗口并撤屏。等待期间，电脑托盘里的「立即结束本次远程」可提前完成还原。

## 在手机上使用电脑窗口

| 从「运行中」选窗口 | 按标题搜索 |
| --- | --- |
| ![资源库按应用列出已打开的窗口](docs/images/library-running-v1.5.0.png) | ![输入徒步后，搜索结果中列出周末徒步清单窗口](docs/images/library-search-v1.5.0.png) |

<sub>v1.5.0 的 Windows 界面预览。搜索图在实际输入「徒步」后截取，两图裁去了下方空白。</sub>

- **找窗口。** 「运行中」按应用列出已打开的窗口，例如 Chrome 的两个独立窗口可以分别选择。「全部」可以启动应用，搜索框支持应用名、窗口标题、中文全拼和拼音首字母。
- **在两个窗口间来回。** 轻点底栏回资源库，横滑底栏返回上一窗口。在 Windows Terminal、VS Code 或 Cursor 等支持的应用里，底栏还有「字号」滑块，点「原级」可恢复移入时的字号。
- **用手指选文字。** 在「交互」开启「翻译手机屏手势」后，长按再拖动可划选。单指滚动、长按松手右键和划选后的操作条可分别开启。[触控手势](docs/usage.md#触控手势)

## 为不同设备设置屏幕

打开「屏幕 → 添加屏幕」，选择设备类别和机型，再点「确认添加」。默认只用当前选中的配置，勾选「同时显示已启用的屏幕」后，最多 4 块 Snug 虚拟屏可以同时在线。

| 设备 | 实际用法 |
| --- | --- |
| **手机** | 竖屏读文档，横屏看宽内容。在屏幕列表展开设备，选「添加同设备横屏」或「添加同设备竖屏」，两种方向可分别保存分辨率。 |
| **平板** | 按平板的宽高比设置横屏，用「调整清晰度」改变分辨率。更改已有配置后点「应用分辨率」，再从远控客户端选这块屏。 |
| **另一台电脑** | 从虚拟屏左缘打开「应用资源库」。在「其他位置」点「移至此屏」，可把多个窗口放在一起，结束时逐个点「还原」或点「全部还原」。 |

<p align="center">
  <img src="docs/images/devices-v1.5.0.png" width="360" alt="v1.5.0 屏幕设置，已为 iPhone 与 iPad 分别配置尺寸，并勾选同时显示已启用的屏幕。">
</p>

<p align="center"><sub>v1.5.0 手机布局的设置预览，可分别启用手机和平板配置。截图展示配置界面。</sub></p>

需要让 Windows 把任务栏和新窗口放到远端，可在「Windows 系统主屏」选一块已启用的屏。用完从托盘点「取消设为主屏」可恢复原主屏，当前虚拟屏仍可继续使用。[多屏与主屏还原](docs/multi-screen.md)

## 远控客户端与实测版本

UU 是默认接入方式。使用其他客户端前，先在「通用 → 偏好」打开相应的实验功能。

| 客户端 | 怎么连 | v1.5.0 的验证范围 |
| --- | --- | --- |
| **UU 远程** | 连接后从 UU 的屏幕列表选 Snug。若 UU 已创建一块独立扩展的超级屏，可在「屏幕」勾选「复用现有 UU 超级屏」后重启 Snug。 | 在 Windows 被控端 **4.48.4.6020** 核查了进程与日志读取。超级屏复用和真实手机推流切屏待验。 |
| **CrossDesk**（实验性） | 手机选「绝对鼠标」。找不到新增的屏时，可先结束所有会话，从 Snug 重启 CrossDesk 被控端后再连接。 | 已适配 Windows 被控端 **1.7.7** 的共享、切屏日志格式。手机选屏和软键盘避让待验。 |
| **连连控**（实验性） | 手机选「触控」。首次连入后新增的屏未列出时，重新连接再选。 | 已接入会话浮窗识别和建撤屏，真实连入、断开与手机手势待验。 |
| **向日葵**（实验性） | 启用后按被控桌面会话和「手机屏显示」设置建屏、收屏。 | 尚无 Windows 被控端参考版本，连接行为待双端实测。 |

要核对自己的客户端版本或上次连接记录，可运行 `.\snug.exe --check-remote uu | Out-String`，也可将 `uu` 换成 `crossdesk`、`asklink` 或 `sunlogin`。[各客户端设置](docs/usage.md#其他远控客户端) · [功能验收记录](docs/macos-feature-gaps.md)

## 常见问题

<details>
<summary><strong>手机连上了，屏幕列表里只有电脑原来的显示器？</strong></summary>

先在电脑托盘打开 Snug，确认要用的屏幕已启用。若远控客户端在连接时就固定了可选屏幕，把「手机屏显示」改成「始终显示」，等虚拟屏上线后重新连接。若驱动尚未就绪，在「通用 → 驱动与日志」点「重试连接」。[选屏与驱动排障](docs/usage.md#排查常见问题)

</details>

<details>
<summary><strong>建屏失败，怎样留下可供排查的日志？</strong></summary>

首次失败会自动开始本地采集，同一轮重试共用一份报告。要记录第一次超时撤屏前的显示路径，请在复现前到「通用 → 驱动与日志」点「采集显示诊断」，复现后点「停止并保存」，或等满 120 秒自动保存。从「打开日志目录」取出 `snug-display-*.json`，反馈时附上同一时段的日志、Windows 和远控客户端版本。[排障步骤](docs/usage.md#排查常见问题) · [提交问题](https://github.com/mirakyux/snug-win-rust/issues)

</details>

<details>
<summary><strong>如何保留窗口，下次连接时接着用？</strong></summary>

将「手机屏显示」设为「始终显示」，并勾选「远控断开后，将窗口留在当前虚拟屏」。平时只想暂时返回电脑时，可以单独还原窗口。[会话结束与还原](docs/multi-screen.md#主屏与断开连接)

</details>

## 开发与许可

在 Windows x64 上使用 Rust 1.89 或更新版本、MSVC 工具链和 Windows SDK。开发分支为 `dev`，发布分支为 `main`。

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

发布用的单文件 EXE 还需要与源码匹配的签名驱动归档。[驱动构建](driver/README.md) · [打包与发布](docs/release.md) · [停用和移除](docs/usage.md#停用和移除)

Snug for Windows 是独立维护的 Rust 实现，产品设计源自 macOS Snug，也参考了社区 SnugWin。应用和仓库维护的虚拟显示驱动采用 MIT 许可。[macOS Snug](https://github.com/zephyr4123/snug) · [SnugWin](https://github.com/nicocart/snug-win) · [许可证](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md)
