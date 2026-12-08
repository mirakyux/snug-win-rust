<p align="center"><img src="crates/snug-app/assets/snugwin-logo.png" width="88" height="88" alt="Snug 图标"></p>

<h1 align="center">Snug for Windows</h1>

<p align="center"><strong>让 Windows 窗口适合手机和平板。</strong></p>

<p align="center">
  <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.8"><img src="https://img.shields.io/badge/Windows_版-v2026.12.8-216E57" alt="Windows 版 v2026.12.8"></a>
  <a href="#下载与安装"><img src="https://img.shields.io/badge/Windows-x64-245F9C" alt="Windows x64"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/许可-MIT-555B65" alt="MIT 许可证"></a>
</p>

<p align="center">
  <strong><a href="https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.8/snug.exe">下载 v2026.12.8 · Windows x64</a></strong> ·
  <a href="https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.8">发布说明</a> ·
  <a href="docs/usage.md">使用手册</a>
</p>

Snug 装在被控 Windows 电脑上，为手机、平板或另一台电脑准备一块符合设备比例的屏幕。比如电脑上已经开着一份清单，手机连入后，在「应用资源库」里点它的窗口标题，就能用竖屏接着读。画面和输入由你使用的远控客户端传输。

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/window-to-phone-mobile.png">
  <img src="docs/images/window-to-phone.png" width="100%" alt="资源库中有一个 Chrome 窗口「周末徒步清单」，右侧展示清单按手机宽度排版的效果。">
</picture>

<sub>操作示意。资源库截自 Snug v1.5.0 的 Windows 预览，清单是同一网页在手机宽度下的 Chrome 画面。</sub>

[本次更新](#v2026128-更新) · [原版对齐](#与-snug-原项目的对齐) · [下载安装](#下载与安装) · [第一次连接](#第一次连接) · [远控兼容性](#远控客户端与兼容范围) · [常见问题](#常见问题)

## 主要功能

**当前版本：v2026.12.8（2026-12-08）。** 本版沿用以下基础功能，并加入常用应用置顶、逐屏操作模式和远控适配。

| 功能 | 可以怎么用 |
| --- | --- |
| **设备专属屏幕** | 手机、平板、电脑分别配置比例和分辨率。按品牌选机型，同一设备可分别保存横屏与竖屏。 |
| **最多 4 屏同时在线** | 各屏有自己的资源库和窗口，控制端从远控客户端的屏幕列表切换。 |
| **应用与窗口资源库** | 启动应用、选择已打开的窗口，支持标题、拼音搜索。电脑屏可移入多个窗口、逐个归还。 |
| **触控与字号** | 可选单指滚动、长按右键和划选操作条。支持的终端与编辑器可在底栏调字号。 |
| **主屏与会话还原** | 可指定常驻 Windows 主屏。默认会话结束后归还窗口和撤屏，断线等待期间也能立即结束。 |
| **更新与诊断** | 从 GitHub 检查更新、查看跨版本说明。建屏首次失败自动收集诊断，也可手动采集显示事件和拓扑。 |

## v2026.12.8 更新

本版以 **macOS Snug v2.15.0** 为功能参照，并吸收四个社区分支的 Windows 与远控适配。应用改用日期版本，首版为 **v2026.12.8**，同日修订使用 `+1`、`+2` 等后缀。

- **集中管理常用应用。** 竖屏触摸资源库和未搜索的桌面资源库新增顶部置顶区。点「管理置顶」搜索、勾选应用，点「完成」返回；触摸横屏也有管理入口。置顶项按添加顺序保存。
- **每块屏幕独立选择操作方式。** 在「屏幕设置」选择「按设备」「触摸」或「桌面」。例如，平板接上键鼠后可切到桌面模式，排布多个窗口。切换前先归还这块屏上的窗口，完成后沿用当前虚拟屏。
- **手机和平板分别记住字号。** 支持的终端、编辑器按设备类别保存字号；手机默认放大 2 级，平板默认原级，电脑触摸模式沿用平板档。
- **按远控客户端调整画面比例。** 手机和平板的分辨率设置新增「适配远控」，可为 UU、CrossDesk、RustDesk 和连连控预留工具栏空间。点「按远控比例填入」后确认宽高，再点「应用分辨率」生效。[操作说明](docs/usage.md#设置屏幕)
- **扩展远控兼容。** CrossDesk 适配到被控端 1.7.8，补齐屏幕列表更新和断线后的输入状态复位。新增实验性 RustDesk 会话检测，支持 Snug 视口协议的版本还可读取控制端画布。[各客户端条件](#远控客户端与兼容范围)
- **修复设置重开与快速重连。** 设置留在发起操作的屏幕，修复不同缩放下再次打开设置可能闪退的问题。远控快速重连后，上一段连接的清理操作不会再把正在使用的窗口送回电脑。

| 常用应用置顶区 | 集中管理置顶 |
| --- | --- |
| ![v1.5.1 竖屏资源库的置顶区与管理入口](docs/images/library-pinned-v1.5.1.png) | ![v1.5.1 管理置顶列表，可查看已勾选的应用](docs/images/library-pin-management-v1.5.1.png) |

<sub>本轮功能的 Windows 实际界面预览，截图来自改用日期版本前的 v1.5.1 测试构建。预览模式可查看、搜索置顶列表，勾选操作不可用；正常使用时可在管理页修改。</sub>

v2026.12.8 的 Debug、Release 应用测试各 **1,119 项通过、4 项忽略**，版本规则与发布脚本回归 **78 项通过**。资源库功能已完成界面预览检查。真实手机推流、多屏切换和远控双端输入仍需实测，具体范围见下方兼容表。[完整更新记录](CHANGELOG.md) · [整合与验收记录](docs/upstream-integration-20261208.md)

## 下载与安装

**首次使用请下载 `snug.exe`（7.54 MiB）**，保存在当前账户可写的固定目录，例如 `%LOCALAPPDATA%\Programs\Snug`。双击后允许管理员权限，Snug 会检查并按需安装内嵌的虚拟显示驱动 **0.4.0.13**。手机或平板只需安装远控客户端。

| v2026.12.8 发布文件 | 用途 |
| --- | --- |
| [snug.exe](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.8/snug.exe) | Windows x64 单文件程序，可直接运行。 |
| [自包含 ZIP](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.8/Snug-v2026.12.8-win-x64-selfcontained.zip) | 解压可得到同一份 EXE，也是应用内更新使用的完整包。 |
| [SHA-256 校验文件](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.8/checksums.txt) · [公开证书](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.8/Snug-Self-Signed.cer) | 核对下载文件和签名。EXE 与驱动均使用项目自签证书，证书指纹见本版发布说明。 |

**系统与签名。** 本版使用与 v1.5.0 相同的项目自签证书，已在 Windows 11 x64 运行应用回归。自签证书不具备 Windows 内核签名信任；首次安装驱动时，能否加载取决于本机证书信任和驱动签名策略。Windows 10 的完整兼容性仍待实测。[证书核对与安装](docs/usage.md#下载与启动)

**从旧版升级。** 打开「通用 → 更新与关于 → 检查更新」。更新来自本项目的 GitHub Releases。手动升级时，先从托盘退出 Snug，再用下载的 EXE 替换旧文件。[更新与登录自启](docs/usage.md#登录自启与更新)

旧 `1.x` 客户端直接升级到带 `+小版本` 的日期版时，需要从发布页下载 EXE 并手动替换；升级后即可识别同日修订。不带后缀的日期首版可通过旧版的应用内更新安装。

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

## 远控客户端与兼容范围

UU 是默认接入方式。使用其他客户端前，先在「通用 → 偏好」打开相应的实验功能。

| 客户端 | 怎么连 | 当前实现与验证范围 |
| --- | --- | --- |
| **UU 远程** | 连接后从 UU 的屏幕列表选 Snug。若 UU 已创建一块独立扩展的超级屏，可在「屏幕」勾选「复用现有 UU 超级屏」后重启 Snug。 | 在 Windows 被控端 **4.48.4.6020** 核查了进程与日志读取。超级屏复用和真实手机推流切屏待验。 |
| **CrossDesk**（实验性） | 手机选「绝对鼠标」。找不到新增的屏时，可先结束所有会话，从 Snug 重启 CrossDesk 被控端后再连接。 | v2026.12.8 适配 **1.7.8** 的屏幕重新枚举和输入复位。已做源码、日志与输入回放回归；手机选屏、键鼠和软键盘避让仍待双端实测。 |
| **连连控**（实验性） | 手机选「触控」。首次连入后新增的屏未列出时，重新连接再选。 | 已接入会话浮窗识别和建撤屏，真实连入、断开与手机手势待验。 |
| **向日葵**（实验性） | 启用后按被控桌面会话和「手机屏显示」设置建屏、收屏。 | 尚无 Windows 被控端参考版本，连接行为待双端实测。 |
| **RustDesk**（实验性） | 在「通用 → 偏好」启用 RustDesk。普通版提供会话检测；支持 Snug 视口协议的 TangSY 版本可提供画布，在分辨率设置中手动填入并应用。 | 普通版以 **1.5.3** 的只读会话协议为参考；普通版不提供画布。真实连接、切屏、输入与扩展画布传输仍待双端实测。 |

要核对自己的客户端版本或上次连接记录，可运行 `.\snug.exe --check-remote uu | Out-String`，也可将 `uu` 换成 `crossdesk`、`asklink`、`sunlogin` 或 `rustdesk`。将 `--check-remote` 换成 `--dump-remote` 可查看最近 72 小时的事件时间线。[各客户端设置](docs/usage.md#其他远控客户端)

## 与 Snug 原项目的对齐

本项目是独立维护的 Windows Rust 实现，产品设计来自 [macOS Snug](https://github.com/zephyr4123/snug)。v1.5.0 对照 macOS v2.11.1；**v2026.12.8 的对照基线为 v2.15.0、提交 `31a6d1dbfe`**，核对日期为 2026-12-08。

| 原项目的功能方向 | Windows 当前实现 |
| --- | --- |
| 设备屏幕与窗口接续 | 手机、平板、电脑独立配置，最多 4 屏同时在线；会话结束归还窗口，支持常驻主屏。v1.5.0 已提供。 |
| 每屏触摸或桌面模式 | v2026.12.8 可逐屏切换，先归还窗口，再沿用当前虚拟屏；手机、平板分别记忆字号。 |
| 资源库与常用应用 | 已有应用、窗口和拼音搜索；本版补齐置顶管理、最近激活排序、打开期间稳定列表，以及桌面窗口位置分组。最近使用记录保留在本次运行中。 |
| 按远控画面比例适配 | 本版为手机和平板提供逐屏远控比例建议。原版选择比例后直接更新屏幕；Windows 版先填草稿，点击「应用分辨率」后生效。 |
| 平台专属能力 | Windows 使用自己的虚拟显示驱动、托盘和显示拓扑校验；macOS Dock 等系统功能不适用。 |

四个社区分支补充了 Windows 和客户端兼容经验。本轮采用范围如下，表中的版本号均属于对应的 Snug 分支：

| 社区来源 | 对照版本与提交 | 本轮采用范围 |
| --- | --- | --- |
| [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | v0.2.52 · `4d133ac340` | Windows 设置重开、逐屏模式和字号跟随。 |
| [nicocart/snug-win](https://github.com/nicocart/snug-win) | v1.9.0 · `6d5b6f899c` | CrossDesk 1.7.8 屏幕重新枚举、手机输入适配和断线状态复位。 |
| [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | v2.7.5 · `be7d7c1e9c` | 保留已有的向日葵实验性会话检测。 |
| [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | v2.13.0 · `f06b3b69a2` | RustDesk 只读会话检测与扩展画布读取。 |

Windows 显示方面，本版加强了虚拟屏身份核对、主桌面撤屏保护和有限重试。若虚拟屏仍与实体屏共用同一个桌面，会报告建屏失败；[Issue #2](https://github.com/mirakyux/snug-win-rust/issues/2) 中无法独立扩展的问题仍待报告机验证，尚不能认定根因已修复。[原版功能与验收清单](docs/macos-feature-gaps.md) · [五库跟踪记录](docs/upstream-watch.md)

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

应用版本采用 **年.月.日[+小版本]**，按北京时间确定日期。当天首版为 `2026.12.8`，后续为 `2026.12.8+1`、`2026.12.8+2`；跨日从 0 重新计数，0 省略，月日不补零。版本只在根 `Cargo.toml` 设置，界面、EXE、发布标签和更新包沿用同一格式。[版本规则](docs/release.md#分支与版本)

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

上述构建生成 `target/release/snug.exe`，默认不内嵌驱动。发布用的单文件 EXE 还需要与源码匹配的签名驱动归档。[驱动构建](driver/README.md) · [打包与发布](docs/release.md) · [停用和移除](docs/usage.md#停用和移除)

应用和仓库维护的虚拟显示驱动采用 MIT 许可。感谢 Snug 原项目及上述社区分支提供的设计与实现参考。[许可证](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md)
