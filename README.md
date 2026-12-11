<p align="center"><img src="crates/snug-app/assets/snugwin-logo.png" width="88" height="88" alt="Snug 图标"></p>

<h1 align="center">Snug for Windows</h1>

<p align="center"><strong>让 Windows 窗口适合手机和平板。</strong></p>

<p align="center">
  <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.9"><img src="https://img.shields.io/badge/Windows_版-v2026.12.9-216E57" alt="Windows 版 v2026.12.9"></a>
  <a href="#下载与安装"><img src="https://img.shields.io/badge/Windows-x64-245F9C" alt="Windows x64"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/许可-MIT-555B65" alt="MIT 许可证"></a>
</p>

<p align="center">
  <strong><a href="https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.9/snug.exe">下载 v2026.12.9 · Windows x64</a></strong> ·
  <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.9">发布说明</a> ·
  <a href="docs/usage.md">使用手册</a>
</p>

Snug 装在被控 Windows 电脑上，为手机、平板或另一台电脑准备一块符合设备比例的屏幕。连入后，在「应用资源库」选择已打开的窗口，就能在这块屏上接着用；常用应用可以置顶。画面和输入由你使用的远控客户端传输。

| 全部页：App 图标网格 | 运行中：卡片内的常用操作图标 |
| --- | --- |
| <img src="docs/images/library-dev-2026.12.12-all.jpg" width="340" alt="dev 分支资源库：全部页以紧凑网格浏览已安装的 App。"> | <img src="docs/images/library-dev-2026.12.12-running-card.jpg" width="340" alt="dev 分支运行中 App 卡片：名称和窗口数同行，置顶、新建窗口、退出使用统一图标按钮。"> |

<sub>dev 分支实际界面预览（2026-12-12）：资源库主流程对齐 Snug v2.16.0，并统一字号层级、常用图标按钮和控件间距；屏幕选择和 Windows 显示控制仍按本平台方式呈现。当前公开版仍为 v2026.12.9。</sub>

[主要功能](#主要功能) · [原项目功能跟进](#与-snug-原项目的功能跟进) · [下载安装](#下载与安装) · [第一次连接](#第一次连接) · [远控兼容性](#远控客户端与兼容范围) · [常见问题](#常见问题) · [更多同源项目](#更多同源项目)

## 主要功能

**当前公开版本：v2026.12.9（2026-12-09）。** 下一版候选 `v2026.12.10` 正等待多屏 UU 真机验收；候选变更见[更新记录](CHANGELOG.md)。

dev 分支按原项目 v2.16.0 的通用交互重做资源库和屏幕设置；v2.16.1 的 RustDesk 更新另按 Windows 证据评估。上方带版本号的截图仍是当前公开版界面，不代表 dev 外观。

| 功能 | 可以怎么用 |
| --- | --- |
| **设备专属屏幕** | 手机、平板、电脑分别配置比例和分辨率。按品牌选机型，同一设备可分别保存横屏与竖屏。 |
| **最多 4 屏同时在线** | 各屏有自己的资源库和窗口，控制端从远控客户端的屏幕列表切换。 |
| **多屏可识别** | 下一版候选加入可自定义的 Windows/UU 屏幕短名，设置和切屏入口可与远控端对应；当前公开版尚无此功能。 |
| **应用与窗口资源库** | 启动应用、选择已打开的窗口，支持标题、拼音搜索和常用应用置顶。电脑屏按窗口位置分组，可移入多个窗口、逐个归还。 |
| **逐屏操作模式** | 每块屏幕独立选择「按设备」「触摸」或「桌面」。平板接上键鼠后，也可切到桌面模式排布多个窗口。 |
| **触控与字号** | 可选单指滚动、长按右键和划选操作条。手机、平板分别记忆支持应用的字号，也可在底栏随时调整。 |
| **远控画面比例** | 按机型和远控客户端生成分辨率建议，确认后点击「应用分辨率」生效。 |
| **主屏与会话还原** | 可指定常驻 Windows 主屏。默认会话结束后归还窗口和撤屏，断线等待期间也能立即结束。 |
| **更新与诊断** | 从 GitHub 检查更新、查看跨版本说明。建屏首次失败自动收集诊断，也可手动采集显示事件和拓扑。 |

## 与 Snug 原项目的功能跟进

本项目是 [Snug 原项目](https://github.com/zephyr4123/snug) 的 Windows Rust 实现。功能跟进基线已更新至原项目 **v2.16.1**（2026-12-10）。资源库置顶、逐屏操作模式、窗口归还和远控比例建议等共通能力已接入；Windows 的显式应用分辨率、UU 超级屏复用和系统主屏控制按本平台行为保留。

| Snug 原项目功能 | Windows 当前实现 |
| --- | --- |
| 常用应用与资源库排序 | 运行中卡片可直接置顶；置顶应用有独立分组，全部页按「置顶」「其他 App」分组。最近激活排序在列表打开期间保持稳定。 |
| 逐屏操作模式 | 每块屏幕可选「按设备」「触摸」或「桌面」；切换前归还该屏窗口，再沿用当前虚拟屏。 |
| 按设备保存字号 | 手机和平板分别保存默认字号及应用记忆；手机默认放大 2 级，平板默认原级，电脑触摸模式沿用平板档。 |
| 桌面窗口位置分组 | 电脑屏资源库按「此屏幕」「其他位置」「无窗口」分组，可将窗口移入当前屏并逐个归还。 |
| 按远控画面比例适配 | 为 UU、CrossDesk、RustDesk 和连连控提供比例建议；Windows 先填入分辨率草稿，点击「应用分辨率」后生效。 |
| v2.16.0 ToDesk 接入 | Windows 版尚未接入。上游依赖 macOS 专属的会话进程和推流信号；Windows ToDesk 的可靠会话、屏幕识别与输入信号仍待确认，当前不宣称支持。 |
| v2.16.1 RustDesk 1.5.4+ | 上游为 macOS/Linux 改用日志识别会话；Windows 继续使用自身具名管道与进程、会话身份校验。RustDesk 1.5.4+ 的 Windows 双端兼容仍待实测。 |

Windows 使用自己的虚拟显示驱动和托盘；macOS Dock 等平台专属功能不适用。ToDesk 的上游实现与 Windows 评估边界见[功能跟进记录](docs/macos-feature-gaps.md)和[上游清单](docs/upstream-watch.md)。[完整更新记录](CHANGELOG.md)

## 下载与安装

**首次使用请下载当前公开版的 `snug.exe`（7.54 MiB）**，保存在当前账户可写的固定目录，例如 `%LOCALAPPDATA%\Programs\Snug`。双击后允许管理员权限，Snug 会检查并按需安装内嵌的虚拟显示驱动。手机或平板只需安装远控客户端。

| 当前公开版 v2026.12.9 文件 | 用途 |
| --- | --- |
| [snug.exe](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.9/snug.exe) | Windows x64 单文件程序，可直接运行。 |
| [自包含 ZIP](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.9/Snug-v2026.12.9-win-x64-selfcontained.zip) | 解压可得到同一份 EXE，也是应用内更新使用的完整包。 |
| [SHA-256 校验文件](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.9/checksums.txt) · [公开证书](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.9/Snug-Self-Signed.cer) | 核对下载文件和签名。EXE 与驱动均使用项目自签证书，证书指纹见本版发布说明。 |

**系统与签名。** 本版使用项目自签证书。首次安装驱动时，能否加载取决于本机证书信任和驱动签名策略。Windows 10 的完整兼容性仍待实测。[证书核对与安装](docs/usage.md#下载与启动)

**从旧版升级。** 打开「通用 → 更新与关于 → 检查更新」。更新来自本项目的 GitHub Releases。手动升级时，先从托盘退出 Snug，再用下载的 EXE 替换旧文件。[更新与登录自启](docs/usage.md#登录自启与更新)

旧 `1.x` 客户端直接升级到带 `+小版本` 的日期版时，需要从发布页下载 EXE 并手动替换；升级后即可识别同日修订。不带后缀的日期首版可通过旧版的应用内更新安装。

## 第一次连接

以 UU 远程为例。先在两端安装 UU，确认当前账号可切换虚拟屏。[UU 远程](https://uuyc.163.com/)

1. **在电脑上准备屏幕。** 运行 Snug 后，双击托盘图标，打开「屏幕」。启用手机屏，将「手机屏显示」设为「连接时显示」。可以先用默认的 1080 × 1920 竖屏。
2. **在手机上选屏、打开窗口。** 用 UU 连入这台电脑，在 **UU 的屏幕列表**选择 Snug 创建的手机屏。进入「应用资源库 → 运行中」，点要继续使用的窗口标题。这个 Windows 窗口会铺到手机屏上。
3. **用完把窗口还给电脑。** 轻点底部箭头回到资源库，点当前窗口旁的「还原」。也可以直接断开远控，Snug 会等候重连，等本次会话结束再归还窗口并撤屏。等待期间，电脑托盘里的「立即结束本次远程」可提前完成还原。

<p align="center"><img src="docs/images/window-to-phone.png" width="88%" alt="从 Windows 应用资源库选择一个已打开的窗口，它会铺到手机屏上。"></p>
<p align="center"><sub>从应用资源库选中窗口，即可在手机屏继续使用。</sub></p>

## 在手机上使用电脑窗口

- **找窗口。** 「运行中」按应用列出已打开的窗口，例如 Chrome 的两个独立窗口可以分别选择。「全部」可以启动应用，搜索框支持应用名、窗口标题、中文全拼和拼音首字母。
- **置顶常用应用。** 在「运行中」的 App 卡片里点「置顶」；置顶后会移到「置顶」组，在「全部」页仍可从置顶分组快速打开。电脑屏资源库可在 App 行或置顶快捷项上右键，选择「置顶」或「取消置顶」。
- **搜索应用或窗口。** 点资源库顶部搜索进入独立搜索页；结果分为 App 和窗口。空搜索词时按字母浏览应用；中文、英文和拼音都可匹配。点清除只清掉搜索词，点「取消」返回搜索前的页面。
- **在两个窗口间来回。** 轻点底栏回资源库，横滑底栏返回上一窗口。在 Windows Terminal、VS Code 或 Cursor 等支持的应用里，底栏还有「字号」滑块，点「原级」可恢复移入时的字号。
- **用手指选文字。** 在「交互」开启「翻译手机屏手势」后，长按再拖动可划选。单指滚动、长按松手右键和划选后的操作条可分别开启。[触控手势](docs/usage.md#触控手势)

## 为不同设备设置屏幕

**dev 分支预览。**「屏幕」先列出已配置的屏幕，显示名称、Windows/UU 标识、设备类别和分辨率；可以直接启用屏幕或进入「详情」。详情页可修改名称、短名、设备型号、操作模式与分辨率；新增屏幕则走独立表单，选择设备类别，机型可选。手机屏可从详情添加同设备的另一方向，横竖屏分别保存分辨率。选择预设或自定义值后，点击「应用分辨率」才会生效。

默认使用当前选中的屏幕。在 Windows 专属显示选项中勾选「同时显示已启用的屏幕」，最多 4 块 Snug 虚拟屏可同时在线；UU 超级屏复用和 Windows 系统主屏也保留在该区域。屏幕详情可设置显示器短名，例如 `iPad`、`Work-PC`；留空时按配置分配 `snug1`、`snug2` 等稳定编号。短名和多屏 UU 真机验收仍待完成。

| 设备 | 实际用法 |
| --- | --- |
| **手机** | 竖屏读文档，横屏看宽内容。打开已有屏幕的「详情」，添加同设备的另一方向；两种方向可分别保存分辨率。 |
| **平板** | 按平板宽高比选择机型或直接设分辨率。预设和自定义值先作为草稿，点「应用分辨率」后再从远控客户端选这块屏。 |
| **另一台电脑** | 从虚拟屏左缘打开「应用资源库」。在「其他位置」点「移至此屏」，可把多个窗口放在一起，结束时逐个点「还原」或点「全部还原」。 |

<p align="center"><img src="docs/images/screen-settings-dev-2026.12.12.jpg" width="360" alt="dev 分支屏幕设置：屏幕列表、显示模式和单屏详情入口。"></p>
<p align="center"><sub>dev 分支屏幕设置预览（2026-12-12）：从屏幕列表进入详情；修改分辨率后仍需显式点击「应用分辨率」。截图使用隔离设置，图中的屏幕、自启和更新状态不代表本机默认值。</sub></p>

<p align="center">
  <img src="docs/images/screens-v2026.12.9.png" width="360" alt="v2026.12.9 屏幕设置，可选择屏幕显示方式、管理设备和添加屏幕。">
</p>

<p align="center"><sub>仅代表当前公开版 v2026.12.9；其屏幕设置仍按机型详情组织。dev 分支采用上方所述的屏幕列表 → 详情 / 新增流程。</sub></p>

需要让 Windows 把任务栏和新窗口放到远端，可在「Windows 系统主屏」选一块已启用的屏。用完从托盘点「取消设为主屏」可恢复原主屏，当前虚拟屏仍可继续使用。[多屏与主屏还原](docs/multi-screen.md)

## 远控客户端与兼容范围

UU 是默认接入方式。使用其他客户端前，先在「通用 → 偏好」打开相应的实验功能。

| 客户端 | 怎么连 | 使用条件 |
| --- | --- | --- |
| **UU 远程** | 连接后从 UU 的屏幕列表选 Snug。若 UU 已创建一块独立扩展的超级屏，可在「屏幕」勾选「复用现有 UU 超级屏」后重启 Snug。 | 需要 UU 支持虚拟屏选择；超级屏复用和真实手机推流切屏仍待实测。 |
| **ToDesk** | 当前 Windows 版尚未接入。 | 上游 v2.16.0 的实现针对 macOS；Windows 会话识别、当前观看屏幕和触摸输入信号尚未完成评估。 |
| **CrossDesk**（实验性） | 手机选「绝对鼠标」。找不到新增的屏时，可先结束所有会话，从 Snug 重启 CrossDesk 被控端后再连接。 | 适配被控端 **1.7.8**；手机选屏、键鼠和软键盘避让仍待双端实测。 |
| **连连控**（实验性） | 手机选「触控」。首次连入后新增的屏未列出时，重新连接再选。 | 已接入会话浮窗识别和建撤屏，真实连入、断开与手机手势待验。 |
| **向日葵**（实验性） | 启用后按被控桌面会话和「手机屏显示」设置建屏、收屏。 | 尚无 Windows 被控端参考版本，连接行为待双端实测。 |
| **RustDesk**（实验性） | 在「通用 → 偏好」启用 RustDesk。普通版提供会话检测；支持 Snug 视口协议的 TangSY 版本可提供画布，在分辨率设置中手动填入并应用。 | 普通版不提供画布；真实连接、切屏、输入与扩展画布传输仍待双端实测。原版 v2.16.1 的 Unix IPC 修复不适用于 Windows；1.5.4+ 兼容仍待双端实测。 |

要核对自己的客户端版本或上次连接记录，可运行 `.\snug.exe --check-remote uu | Out-String`，也可将 `uu` 换成 `crossdesk`、`asklink`、`sunlogin` 或 `rustdesk`。将 `--check-remote` 换成 `--dump-remote` 可查看最近 72 小时的事件时间线。[各客户端设置](docs/usage.md#其他远控客户端)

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

## 更多同源项目

以下项目也基于 Snug 的设计，面向不同平台和远控客户端。

| 项目 | 平台与实现方向 | 主要特点 |
| --- | --- | --- |
| [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | Windows · C# / .NET / WPF | 面向 UU 远程，提供手机竖屏、触控、应用资源库和窗口适配。 |
| [nicocart/snug-win](https://github.com/nicocart/snug-win) | Windows · C# / .NET / WPF | 支持 UU、CrossDesk 等远控客户端，提供逐屏触摸或桌面模式与应用资源库。 |
| [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | macOS / Windows · 向日葵适配 | 随向日葵连接创建手机比例虚拟屏，提供窗口适配与应用资源库。 |
| [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | macOS；Windows 开发版 · RustDesk 适配 | 为 RustDesk 提供虚拟屏与应用资源库；Windows 开发版需要支持 Snug 视口协议的 RustDesk。 |

## 开发与许可

在 Windows x64 上使用 Rust 1.89 或更新版本、MSVC 工具链和 Windows SDK。开发分支为 `dev`，发布分支为 `main`。

应用版本采用 **年.月.日[+小版本]**，按北京时间确定日期。当天首版为 `2026.12.8`，后续为 `2026.12.8+1`、`2026.12.8+2`；跨日从 0 重新计数，0 省略，月日不补零。版本只在根 `Cargo.toml` 设置，界面、EXE、发布标签和更新包沿用同一格式。[版本规则](docs/release.md#分支与版本)

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

上述构建生成 `target/release/snug.exe`，默认不内嵌驱动。发布用的单文件 EXE 还需要与源码匹配的签名驱动归档。[代码目录与职责](docs/code-structure.md) · [驱动构建](driver/README.md) · [打包与发布](docs/release.md) · [停用和移除](docs/usage.md#停用和移除)

应用和仓库维护的虚拟显示驱动采用 MIT 许可。感谢 [Snug 原项目](https://github.com/zephyr4123/snug) 提供的设计与实现参考。[许可证](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md)
