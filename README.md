<p align="center"><img src="crates/snug-app/assets/snugwin-logo.png" width="88" height="88" alt="Snug 图标"></p>

<h1 align="center">Snug for Windows</h1>

<p align="center"><strong>让 Windows 窗口适合手机和平板。</strong></p>

<p align="center">
  <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.15"><img src="https://img.shields.io/badge/Windows_版-v2026.12.15-216E57" alt="Windows 版 v2026.12.15"></a>
  <a href="#下载与安装"><img src="https://img.shields.io/badge/Windows-x64-245F9C" alt="Windows x64"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/许可-MIT-555B65" alt="MIT 许可证"></a>
</p>

<p align="center">
  <strong><a href="https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.15/snug.exe">下载 v2026.12.15 · Windows x64</a></strong> ·
  <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.15">发布说明</a> ·
  <a href="docs/usage.md">使用手册</a>
</p>

Snug 装在被控 Windows 电脑上，为手机、平板或另一台电脑准备一块符合设备比例的屏幕。连入后，在「应用资源库」选择已打开的窗口，就能在这块屏上接着用；常用应用可以置顶。画面和输入由你使用的远控客户端传输。

<table>
  <tr><th>全部 · 按图标找应用</th><th>运行中 · 选择窗口</th></tr>
  <tr>
    <td valign="top"><img src="docs/images/library-dev-2026.12.13-all.png" width="340" alt="全部页的置顶应用排在上方，其他 App 按图标排列。"></td>
    <td valign="top"><img src="docs/images/library-dev-2026.12.13-running-card.png" width="340" alt="运行中卡片在应用名下显示窗口数，操作按钮下方列出可切换的窗口。"></td>
  </tr>
</table>

<sub>截图来自 2026-12-13 的 dev 分支只读预览。正常使用时可直接在「运行中」卡片上置顶应用。</sub>

[主要功能](#主要功能) · [原项目功能跟进](#与-snug-原项目的功能跟进) · [下载安装](#下载与安装) · [第一次连接](#第一次连接) · [远控兼容性](#远控客户端与兼容范围) · [常见问题](#常见问题) · [更多同源项目](#更多同源项目)

## 主要功能

| 功能 | 可以怎么用 |
| --- | --- |
| **设备专属屏幕** | 手机、平板、电脑分别配置比例和分辨率。按品牌选机型，同一设备可分别保存横屏与竖屏。 |
| **最多 4 屏同时在线** | 各屏有自己的资源库和窗口，控制端从远控客户端的屏幕列表切换。 |
| **多屏可识别** | 从 v2026.12.10 起，可给每块虚拟屏设置 Windows/UU 短名，方便在远控端选屏。 |
| **应用与窗口资源库** | 启动应用、选择已打开的窗口，支持标题、拼音搜索和常用应用置顶。电脑屏按窗口位置分组，可移入多个窗口、逐个归还。 |
| **逐屏操作模式** | 每块屏幕独立选择「按设备」「触摸」或「桌面」。平板接上键鼠后，也可切到桌面模式排布多个窗口。 |
| **触控与字号** | 可选单指滚动、长按右键和划选操作条。手机、平板分别记忆支持应用的字号，也可在底栏随时调整。 |
| **远控画面比例** | 按机型和远控客户端生成分辨率建议，确认后点击「应用分辨率」生效。 |
| **主屏与会话还原** | 可指定常驻 Windows 主屏。默认会话结束后归还窗口和撤屏，断线等待期间也能立即结束。 |
| **更新与诊断** | 从 GitHub 检查更新、查看跨版本说明。建屏首次失败自动收集诊断，也可手动采集显示事件和拓扑。 |

## 与 Snug 原项目的功能跟进

本项目是 [Snug 原项目](https://github.com/zephyr4123/snug) 的 Windows Rust 实现，已跟进至原项目 **v2.16.3**（2026-12-12）。Windows 版保留显式应用分辨率、UU 超级屏复用和系统主屏控制。

| Snug 原项目功能 | Windows 版 v2026.12.15 |
| --- | --- |
| 常用应用与资源库排序 | 运行中卡片可直接置顶；置顶应用有独立分组，全部页按「置顶」「其他 App」分组。最近激活排序在列表打开期间保持稳定。 |
| 逐屏操作模式 | 每块屏幕可选「按设备」「触摸」或「桌面」；切换前归还该屏窗口，再沿用当前虚拟屏。 |
| 按设备保存字号 | 手机和平板分别保存默认字号及应用记忆；手机默认放大 2 级，平板默认原级，电脑触摸模式沿用平板档。 |
| 桌面资源库 | 「运行中」按「此屏幕」「其他位置」「无窗口」分组。「全部」用图标网格展示应用。搜索还能找到未打开的应用。 |
| 按远控画面比例适配 | 为 UU、CrossDesk、RustDesk 和连连控提供比例建议；Windows 先填入分辨率草稿，点击「应用分辨率」后生效。 |
| v2.16.0 ToDesk 接入 | 已增加默认关闭的 Windows 视频会话进程识别实验项。参考 C# Windows v1.10.0 的 `--isVideoSession` 进程标记；真实连断、切屏、手势和屏幕适配尚未验收，不代表完整支持。 |
| v2.16.1 RustDesk 1.5.4+ | 上游为 macOS/Linux 改用日志识别会话；Windows 继续使用自身具名管道与进程、会话身份校验。RustDesk 1.5.4+ 的 Windows 双端兼容仍待实测。 |
| v2.16.2–v2.16.3 撤屏时保护窗口 | 撤掉电脑副屏前，按窗口当前大小搬回主屏，跳过已移走或最小化的窗口。多屏先后下线时，跳过已不在活动屏上的旧位置。合盖行为由 Windows 电源设置决定。 |

Windows 使用自己的虚拟显示驱动和托盘；macOS Dock 等平台专属功能不适用。ToDesk 的上游实现与 Windows 评估边界见[功能跟进记录](docs/macos-feature-gaps.md)和[上游清单](docs/upstream-watch.md)。[完整更新记录](CHANGELOG.md)

## 下载与安装

**下载 [snug.exe](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.15/snug.exe) 即可运行。** v2026.12.15 内嵌虚拟显示驱动 `0.4.0.15`。驱动升级、多屏缩放隔离和 UU 多屏远控仍待真机验收。

把 EXE 保存在当前账户可写的固定目录，例如 `%LOCALAPPDATA%\Programs\Snug`。双击后允许管理员权限，Snug 会检查并按需安装内嵌的虚拟显示驱动。手机或平板只需安装远控客户端。

| v2026.12.15 文件 | 用途 |
| --- | --- |
| [snug.exe](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.15/snug.exe) | Windows x64 单文件程序，可直接运行。 |
| [自包含 ZIP](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.15/Snug-v2026.12.15-win-x64-selfcontained.zip) | 解压可得到同一份 EXE，也是应用内更新使用的完整包。 |
| [SHA-256 校验文件](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.15/checksums.txt) · [公开证书](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.15/Snug-Self-Signed.cer) | 核对下载文件和签名。EXE 与驱动均使用项目自签证书，证书指纹见本版发布说明。 |

**系统与签名。** 本版使用项目自签证书。首次安装驱动时，能否加载取决于本机证书信任和驱动签名策略。Windows 10 的完整兼容性仍待实测。[证书核对与安装](docs/usage.md#下载与启动)

**从旧版升级。** 打开「通用 → 更新与关于 → 检查更新」。更新来自本项目的 GitHub Releases。手动升级时，先从托盘退出 Snug，再用下载的 EXE 替换旧文件。[更新与登录自启](docs/usage.md#登录自启与更新)

旧 `1.x` 客户端直接升级到带 `+小版本` 的日期版时，需要从发布页下载 EXE 并手动替换；升级后即可识别同日修订。不带后缀的日期首版可通过旧版的应用内更新安装。

## 第一次连接

以 UU 远程为例。先在两端安装 UU，确认当前账号可切换虚拟屏。[UU 远程](https://uuyc.163.com/)

1. **在电脑上准备屏幕。** 运行 Snug 后，双击托盘图标，打开「屏幕」。启用手机屏，将「屏幕显示策略」设为「连接时显示」。可以先用默认的 1080 × 1920 竖屏。
2. **在手机上选屏、打开窗口。** 用 UU 连入这台电脑，在 **UU 的屏幕列表**选择 Snug 创建的手机屏。进入「应用资源库 → 运行中」，点要继续使用的窗口标题。这个 Windows 窗口会铺到手机屏上。
3. **用完把窗口还给电脑。** 轻点底部箭头回到资源库，点当前窗口旁的「还原」。也可以直接断开远控，Snug 会等候重连，等本次会话结束再归还窗口并撤屏。等待期间，电脑托盘里的「立即结束本次远程」可提前完成还原。

<p align="center"><img src="docs/images/window-to-phone.png" width="88%" alt="从 Windows 应用资源库选择一个已打开的窗口，它会铺到手机屏上。"></p>
<p align="center"><sub>从应用资源库选中窗口，即可在手机屏继续使用。</sub></p>

## 在手机上使用电脑窗口

- **找窗口。** 在「运行中」点窗口标题，例如 Chrome 的两个窗口可以分别选择。同一应用的多个进程会合到一张卡片。点「新窗口」时，Snug 会向卡片上排在第一位的窗口发出请求。要关单个窗口，点该行的 ×。点卡片上的「退出」时，多进程应用会先显示目标窗口和进程号。
- **置顶常用应用。** 在「运行中」卡片点「置顶」，再点「已置顶」可取消。打开「全部」可在顶部找到置顶应用。未列入已安装列表的便携应用退出后暂时隐藏，再次运行时会回到原来的置顶位置。
- **搜索应用或窗口。** 可输入应用名、窗口标题、中文全拼或拼音首字母。结果按 App 和窗口分组。点框内的 × 只清空搜索词，点右侧「取消」返回原页面。
- **在两个窗口间来回。** 轻点底栏回资源库，横滑底栏返回上一窗口。在 Windows Terminal、VS Code 或 Cursor 等支持的应用里，底栏还有「字号」滑块，点「原级」可恢复移入时的字号。
- **打开图片等新窗口。** 远控手机或平板的触摸屏时，如果当前应用在同一进程中新开一个标准窗口并切到前台，Snug 会把它带到这块屏。关闭后可回到原窗口。已切到其他应用时，Snug 会保留当前焦点。
- **用手指选文字。** 点资源库的齿轮，进入「交互」，打开「开启触控手势」。长按再拖动即可划选。展开「Windows 专属手势选项」可分别设置单指滚动、长按右键和划选操作条。[触控手势设置](docs/usage.md#触控手势)
- **设置默认字号。** 在屏幕内的「交互 → 字号放大」分别调整手机和平板。点左上角返回键回到当前屏幕的详情，再点一次回到资源库。在电脑上也可从「桌面设置 → 通用 → 偏好」调整。

## 为不同设备设置屏幕

在「屏幕」页，每块屏幕的名称下方会列出 Windows/UU 短名、设备类别和分辨率。勾选「启用」后就能选择这块屏。若「屏幕显示策略」选了「连接时显示」，未连接时会看到「屏幕已关闭」。

- **新增屏幕。** 点列表上方的「＋」，选择设备类别和分辨率，再点「确认添加」。机型可选。新增或编辑屏幕时，换机型会保留已填尺寸。想用机型推荐的尺寸，点「填入机型建议」。
- **调整分辨率。** 点屏幕名称进入详情，选预设或输入自定义宽高。手机和平板可在「调整清晰度」里切换横竖屏，两个方向分别保留草稿。核对「待应用」的尺寸，再点「应用分辨率」。另一方向的草稿会保留。若 Windows 未确认目标分辨率，可在对应屏幕的详情里点「重新应用」。
- **区分多块屏幕。** 修改「显示器短名」后点「保存短名」，下次建屏时生效。留空则使用 `snug1`、`snug2` 等稳定编号。
- **只读预览。** 在「已配置屏幕」旁点眼睛图标，或在托盘菜单选择「预览手机界面」。拖动顶栏的六点手柄可以移动预览窗口。预览中可以搜索、浏览设置和查看运行日志。要改配置，请正常启动 Snug，从托盘打开「桌面设置」。如果在这里停用正在预览的屏幕，预览会切到另一块已启用的屏幕。
- **切屏和退出。** 触摸模式轻点顶栏屏幕名，桌面模式点「切换屏幕」。点列表中的目标才会切换。点「取消」或按 Esc 会留在原屏。要退出当前触摸屏，点齿轮，选择「退出此屏幕」并确认。

默认使用当前选中的屏幕。展开「Windows 专属显示行为」，勾选「同时显示已启用的屏幕」，最多可让 4 块 Snug 虚拟屏同时在线。复用 UU 超级屏和指定 Windows 系统主屏的选项也在这里。

| 设备 | 实际用法 |
| --- | --- |
| **手机** | 竖屏读文档，横屏看宽内容。打开已有屏幕的「详情」，添加同设备的另一方向；两种方向可分别保存分辨率。 |
| **平板** | 按平板宽高比选择机型或直接设分辨率。预设和自定义值先作为草稿，点「应用分辨率」后再从远控客户端选这块屏。 |
| **另一台电脑** | 从虚拟屏左缘打开「应用资源库」。在「运行中 → 其他位置」点窗口行移入此屏，用完逐个点「还原」或点「全部还原」。 |

桌面模式下，移入窗口失败时，资源库会自动展开并显示原因。「全部」按图标排列应用。点图钉或右键菜单可设置置顶。在搜索框输入关键词后，用 ↑ 和 ↓ 选中一项，按 Enter 执行该行操作。按 Esc 清空搜索，再按一次收起资源库。

<p align="center"><img src="docs/images/screen-settings-dev-2026.12.13.png" width="360" alt="dev 分支屏幕列表中的手机屏和 iPad 已启用，短名分别为 Travel 和 Pad，显示方式为连接时显示。"></p>
<p align="center"><sub>2026-12-13 的 dev 分支预览 · 用 Travel 和 Pad 区分手机屏与平板屏。</sub></p>

<p align="center">
  <img src="docs/images/screens-v2026.12.9.png" width="360" alt="v2026.12.9 屏幕设置，可选择屏幕显示方式、管理设备和添加屏幕。">
</p>

<p align="center"><sub>v2026.12.9 · 屏幕设置按机型详情组织。</sub></p>

需要让 Windows 把任务栏和新窗口放到远端，可在「Windows 系统主屏」选一块已启用的屏。用完从托盘点「取消设为主屏」可恢复原主屏，当前虚拟屏仍可继续使用。[多屏与主屏还原](docs/multi-screen.md)

## 远控客户端与兼容范围

UU 是默认接入方式。使用其他客户端前，先在「通用 → 偏好」打开相应的实验功能。

| 客户端 | 怎么连 | 使用条件 |
| --- | --- | --- |
| **UU 远程** | 连接后从 UU 的屏幕列表选 Snug。若 UU 已创建一块独立扩展的超级屏，可在「屏幕」勾选「复用现有 UU 超级屏」后重启 Snug。 | 需要 UU 支持虚拟屏选择；超级屏复用和真实手机推流切屏仍待实测。 |
| **ToDesk**（实验性） | 在「通用 → 偏好」启用；使用 `--check-remote todesk` 查看当前进程信号。 | 仅按当前 Windows 会话中的视频会话进程识别连接，不读取推流日志或普通客户端进程来猜测；真实连接/断开、切屏、触摸输入和屏幕适配仍待双端验证。 |
| **CrossDesk**（实验性） | 手机选「绝对鼠标」。找不到新增的屏时，可先结束所有会话，从 Snug 重启 CrossDesk 被控端后再连接。 | 适配被控端 **1.7.8**；手机选屏、键鼠和软键盘避让仍待双端实测。 |
| **连连控**（实验性） | 手机选「触控」。首次连入后新增的屏未列出时，重新连接再选。 | 已接入会话浮窗识别和建撤屏，真实连入、断开与手机手势待验。 |
| **向日葵**（实验性） | 启用后按被控桌面会话和「屏幕显示策略」设置建屏、收屏。 | 尚无 Windows 被控端参考版本，连接行为待双端实测。 |
| **RustDesk**（实验性） | 在「通用 → 偏好」启用 RustDesk。普通版提供会话检测；支持 Snug 视口协议的 TangSY 版本可提供画布，在分辨率设置中手动填入并应用。 | 普通版不提供画布；真实连接、切屏、输入与扩展画布传输仍待双端实测。原版 v2.16.1 的 Unix IPC 修复不适用于 Windows；1.5.4+ 兼容仍待双端实测。 |

要核对自己的客户端版本或上次连接记录，可运行 `.\snug.exe --check-remote uu | Out-String`，也可将 `uu` 换成 `crossdesk`、`asklink`、`sunlogin`、`rustdesk` 或 `todesk`。将 `--check-remote` 换成 `--dump-remote` 可查看最近 72 小时的事件时间线。[各客户端设置](docs/usage.md#其他远控客户端)

## 常见问题

<details>
<summary><strong>手机屏里的 QQ 字太小，怎么放大？</strong></summary>

屏幕上线后，在「桌面设置 → 屏幕」查看当前缩放。新版驱动在建屏或应用分辨率时尝试为 Snug 独立屏设置缩放。若仍提示建议设为 200%，点「打开 Windows 显示设置」，确认选中 Snug 手机屏后调整「缩放」。[缩放和字号](docs/usage.md#缩放和字号)

</details>

<details>
<summary><strong>桌面设置打开后只有标题栏，怎么办？</strong></summary>

右键单击 Snug 托盘图标，选择「重建设置窗口」。当前页面和编辑草稿会保留，手机屏可继续使用。[排查桌面设置白屏](docs/usage.md#排查桌面设置白屏)

</details>

<details>
<summary><strong>手机连上了，屏幕列表里只有电脑原来的显示器？</strong></summary>

先在电脑托盘打开 Snug，确认要用的屏幕已启用。若远控客户端在连接时就固定了可选屏幕，把「屏幕显示策略」改成「始终显示」，等虚拟屏上线后重新连接。若驱动尚未就绪，在「通用 → 驱动与日志」点「重试连接」。[选屏与驱动排障](docs/usage.md#排查常见问题)

</details>

<details>
<summary><strong>建屏失败，怎样留下可供排查的日志？</strong></summary>

首次失败后会自动开始本地采集，同一轮重试共用一份报告。要比较第一次建屏前后 Windows 识别到的显示器，请在复现前到「通用 → 驱动与日志」点「采集显示诊断」。复现后点「停止并保存」，或等满 120 秒自动保存。从「打开日志目录」取出 `snug-display-*.json`，反馈时附上同一时段的日志、Windows 和远控客户端版本。[排障步骤](docs/usage.md#排查常见问题) · [提交问题](https://github.com/mirakyux/snug-win-rust/issues)

</details>

<details>
<summary><strong>如何保留窗口，下次连接时接着用？</strong></summary>

将「屏幕显示策略」设为「始终显示」，并勾选「远控断开后，将窗口留在当前虚拟屏」。平时只想暂时返回电脑时，可以单独还原窗口。[会话结束与还原](docs/multi-screen.md#主屏与断开连接)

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

在 Windows x64 上使用 Rust 1.95 或更新版本、MSVC 工具链和 Windows SDK。开发分支为 `dev`，发布分支为 `main`。

应用版本采用 **年.月.日[+小版本]**，按北京时间确定日期。当天首版为 `2026.12.8`，后续为 `2026.12.8+1`、`2026.12.8+2`；跨日从 0 重新计数，0 省略，月日不补零。版本只在根 `Cargo.toml` 设置，界面、EXE、发布标签和更新包沿用同一格式。[版本规则](docs/release.md#分支与版本)

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

上述构建生成 `target/release/snug.exe`，默认不内嵌驱动。发布用的单文件 EXE 还需要与源码匹配的签名驱动归档。[代码目录与职责](docs/code-structure.md) · [驱动构建](driver/README.md) · [打包与发布](docs/release.md) · [停用和移除](docs/usage.md#停用和移除)

应用和仓库维护的虚拟显示驱动采用 MIT 许可。感谢 [Snug 原项目](https://github.com/zephyr4123/snug) 提供的设计与实现参考。[许可证](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md)
