<div align="center">

<img src="crates/snug-app/assets/snugwin-logo.png" width="112" alt="Snug 图标">

# Snug for Windows

**简体中文** · [English](README.en.md) · [日本語](README.ja.md)

**用手机接着操作电脑上已经打开的窗口**

手机、平板、电脑各有一块专属屏幕<br>
触摸与桌面模式 · 应用资源库 · 窗口归还

[**UU 远程**](docs/remotes/uu/README.md)　·　实验性接入　[CrossDesk](docs/remotes/crossdesk/README.md)　[连连控](docs/remotes/asklink/README.md)　[RustDesk](docs/remotes/rustdesk/README.md)　[ToDesk](docs/remotes/todesk/README.md)　[向日葵](docs/remotes/sunlogin/README.md)

[![最新版本](https://img.shields.io/github/v/release/mirakyux/snug-win-rust?label=Release&color=blue)](https://github.com/mirakyux/snug-win-rust/releases/latest)
[![Windows x64](https://img.shields.io/badge/Windows-x64-245F9C)](#download)
[![MIT](https://img.shields.io/badge/License-MIT-238636)](LICENSE)

[**下载 snug.exe**](https://github.com/mirakyux/snug-win-rust/releases/latest/download/snug.exe) · [快速上手](#quick-start) · [使用指南](docs/guide/usage.md)

[屏幕](#screens) · [模式](#modes) · [触摸](#touch) · [桌面](#desktop) · [还原](#isolation) · [限制](#limits) · [开发](#development)

<picture>
  <source media="(max-width: 560px)" srcset="docs/images/window-to-phone-mobile.png">
  <img src="docs/images/window-to-phone.png" width="92%" alt="在 Snug 的「运行中」点选 Chrome 窗口「周末徒步清单」，在手机上继续查看清单。">
</picture>

</div>

Snug 装在**被控的 Windows 电脑**上，按设备比例创建虚拟屏，把选中的窗口移过去。远控客户端负责传输画面和输入。

| 日期 | 公告 |
| :--- | :--- |
| **2026‑12‑30** | UI 设计系统统一：按钮、Tab、输入框和卡片采用同一间距与层级，搜索文字对齐，精简重复说明，并加入 `Ctrl/Cmd+K` 命令面板。 |
| **2026‑12‑25** | 跟进上游 v2.16.5：隐藏远控工具栏后可选择[铺满整屏](docs/guide/usage.md#设置屏幕)，并加入 ToDesk 适配；手机竖屏建议最长支持 3:1。 |
| **2026‑12‑21** | 支持[切换界面语言](#language)。加撤虚拟屏后，若鼠标无法移到原先可达的实体屏，Snug 会核对布局并尝试[恢复鼠标通路](docs/guide/multi-screen.md#多屏之间移动鼠标)。 |
| **2026‑12‑15** | 新增[手机屏缩放](docs/guide/usage.md#缩放和字号)和托盘[重建设置窗口](docs/guide/limitations.md#排查桌面设置白屏)功能。 |
| **2026‑12‑10** | 给虚拟屏[设置短名](docs/guide/multi-screen.md#配置屏幕)，在远控列表里区分手机和平板。 |

[全部公告](docs/guide/announcements.md) · [更新记录](CHANGELOG.md) · [功能与兼容范围](docs/development/macos-feature-gaps.md)

<a id="download"></a>

## 📥 下载

| Windows x64 | 用途 |
| :--- | :--- |
| [**snug.exe**](https://github.com/mirakyux/snug-win-rust/releases/latest/download/snug.exe) | 推荐。单文件运行，内嵌虚拟显示驱动。 |
| [自包含 ZIP](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.30/Snug-v2026.12.30-win-x64-selfcontained.zip) | v2026.12.30 的完整更新包，解压后得到同一份 EXE。 |
| [发布说明和校验文件](https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.30) | 包含 SHA-256 校验文件、公开证书与驱动包。 |

将 `snug.exe` 放在当前账户可写的固定目录，例如 `%LOCALAPPDATA%\Programs\Snug`。手动升级时，先从托盘退出旧版，再替换文件。

**驱动与证书。** v2026.12.30 内嵌驱动 `0.4.0.15` 和项目公开证书。运行前请用 `checksums.txt` 核对下载文件。首次需要安装驱动时，Snug 会在你确认管理员授权后核对固定证书指纹，并将证书导入本机的「受信任的根证书颁发机构」和「受信任的发布者」，然后再安装驱动；这会影响整台电脑的证书信任。发布页仍提供证书，供手动修复或独立核验。

双击运行并确认管理员授权，Snug 会按需安装驱动。[首次安装与证书核对](docs/guide/usage.md#下载与启动) · [旧版升级](docs/guide/usage.md#登录自启与更新)

<a id="quick-start"></a>

## 🚀 快速上手

1. **准备远控。** 在电脑和控制端安装同一款远控软件。使用 [UU 远程](https://uuyc.163.com/) 时，先确认账号支持选择虚拟屏。
2. **启用屏幕。** 双击电脑托盘里的 Snug 图标，打开「屏幕」。启用手机屏，选「连接时显示」。第一次可直接用 1080 × 1920 竖屏。
3. **选屏，再选窗口。** 从手机连入电脑，在**远控客户端的屏幕列表**选 Snug 屏（通常是 `snug1`）。看到应用资源库后，点「运行中」里的窗口标题。

<a id="language"></a>

### 切换界面语言

在电脑上打开「桌面设置 → 通用 → 偏好 → 语言」，或在手机屏打开「设置 → 通用 → 外观 → 语言」。可选 **简体中文、English、日本語**。选择后立即生效，重启后保留。

默认跟随 Windows 显示语言。中文系统显示简体中文，日文系统显示日语，其他系统显示英语。只读预览中无法修改语言，请回到桌面设置。[语言设置说明](docs/guide/usage.md#切换界面语言)

<a id="remotes"></a>

### 远控客户端与兼容范围

UU 默认启用。其他客户端需先在「桌面设置 → 通用 → 偏好」开启对应实验功能。

| 客户端 | 连接前后要做什么 |
| :--- | :--- |
| [UU 远程](docs/remotes/uu/README.md) | 连入后选 Snug 屏。已有独立的 UU 超级屏时，也可直接复用。 |
| [CrossDesk](docs/remotes/crossdesk/README.md) | 手机选「绝对鼠标」。若找不到新增的屏，先切到「始终显示」再连接。 |
| [连连控](docs/remotes/asklink/README.md) | 手机选「触控」。若首次连接未列出新屏，重连后再选。 |
| [RustDesk](docs/remotes/rustdesk/README.md) | 普通版可检测会话。读取控制端画布需要支持 Snug 视口协议的版本。 |
| [ToDesk](docs/remotes/todesk/README.md) · [向日葵](docs/remotes/sunlogin/README.md) | 从控制端进入远程桌面，Snug 根据 Windows 被控会话决定何时建屏。 |

<a id="screens"></a>

## 📐 每台设备，专属屏幕

电脑横屏缩到竖屏手机上，往往只占中间一小块。给手机单独加一块竖屏，原来的显示器可以继续用自己的分辨率。

| 设备 | 建议从这里开始 | 默认模式 |
| :--- | :--- | :--- |
| 手机 | 竖屏 1080 × 1920 或横屏 1920 × 1080 | 触摸 |
| 平板 | 选接近平板比例的预设，或填入自定义宽高 | 触摸 |
| 电脑 | 选与控制端匹配的横屏分辨率 | 桌面 |

### 添加屏幕

在「桌面设置 → 屏幕」点「＋」，选择设备和分辨率，点「确认添加」。机型可选。需要多块屏同时在线时，展开「Windows 专属显示行为」，勾选「同时显示已启用的屏幕」。最多 4 块。

<p align="center">
  <img src="docs/images/screens-zh.png" width="330" alt="屏幕设置中的手机屏和平板屏，显示器短名分别为 Travel 和 Pad。"><br>
  <sub>在 Windows 和远控端用短名区分屏幕</sub>
</p>

### 分辨率

在屏幕详情中选预设、输入宽高，或点「按远控比例填入」；远控工具栏已隐藏时也可选「铺满整屏」。核对「待应用」的尺寸，再点**「应用分辨率」**。横竖屏分别保留设置。切换应用时分辨率保持不变。[按机型或远控比例调整](docs/guide/usage.md#设置屏幕)

### 设为主屏

想让新窗口和系统提示优先出现在远端，可把一块已启用的 Snug 屏设为「Windows 系统主屏」。这块屏将常驻。回到电脑前，可在托盘点「取消设为主屏」。[多屏与主屏还原](docs/guide/multi-screen.md#主屏与断开连接)

<a id="modes"></a>

## 🔀 两种模式

| | 触摸模式 | 桌面模式 |
| :--- | :--- | :--- |
| 适合 | 手指操作 | 键盘、鼠标、触控板 |
| 窗口 | 一次铺满一个窗口 | 多个窗口自由排布 |
| 资源库 | 轻点底栏返回 | 从屏幕左缘打开 |
| 常用操作 | 长按划选、调字号、截图 | 搜索、切换、移入、批量还原 |

在屏幕详情中选「按设备」「触摸」或「桌面」。例如，平板接上键盘后可改用桌面模式。Snug 会先归还这块屏上的窗口，再切换模式。

<a id="touch"></a>

## ✋ 触摸模式

<p align="center">
  <img src="docs/images/library-running-zh.png" width="330" alt="「运行中」的 Chrome 卡片列出「周末徒步清单」窗口和置顶、新窗口、退出操作。" valign="top">
  <img src="docs/images/library-all-zh.png" width="330" alt="「全部」顶部显示已置顶的 Excel、PowerPoint、Word 和 Access。" valign="top">
</p>

- **找窗口。** 在「运行中」点窗口标题，或用应用名、窗口标题、拼音和首字母搜索。点「置顶」后，在「全部」顶部就能找到它。
- **来回切换。** 轻点底栏回到资源库，横滑底栏返回上一个窗口。点资源库左上角可回到当前窗口。
- **调大小。** QQ 整个界面偏小时，检查手机屏的 Windows 缩放。只想放大终端或编辑器里的字，点底栏「字号」。[缩放和字号](docs/guide/usage.md#缩放和字号)
- **划选和截图。** 在「交互」中开启触控手势或显示截图按钮。截图会复制到 Windows 剪贴板，也可在预览中裁剪。[操作说明](docs/guide/usage.md#触控手势)

<a id="desktop"></a>

## 🖥️ 桌面模式

从屏幕左缘打开应用资源库。想把电脑上的浏览器和编辑器一起带过来，在「运行中 → 其他位置」依次点两个窗口，再按需要排布。

| 分组 | 点选后的操作 |
| :--- | :--- |
| 此屏幕 | 切换到该窗口，或点「还原」送回原处 |
| 其他位置 | 将窗口移到当前屏幕 |
| 无窗口 | 请求应用打开窗口 |

搜索时用 ↑ 和 ↓ 选择，按 Enter 执行。按 Esc 清空搜索，再按一次收起资源库。用完可点「全部还原」。

<a id="compare"></a>

## 🆚 选择显示方式

| 你想做什么 | 建议 |
| :--- | :--- |
| 直接查看电脑原有桌面 | 在远控客户端选实体屏。 |
| 在手机竖屏上继续用一个窗口 | 新建 Snug 手机屏，用触摸模式铺满窗口。 |
| 使用已经建好的 UU 超级屏 | 选「复用现有 UU 超级屏」并重启 Snug，分辨率与缩放由 UU 管理。 |

<a id="isolation"></a>

## 🔒 隔离与还原

「连接时显示」会在断开后等待重连。会话结束时，Snug 归还窗口并撤下临时屏。想立即收回窗口，可在电脑托盘点「立即结束本次远程」。

要保留窗口供下次连接，改选「始终显示」，勾选「远控断开后，将窗口留在当前虚拟屏」。[切屏、退出与还原](docs/guide/multi-screen.md)

<a id="limits"></a>

## 🚧 已知限制

驱动升级、多屏缩放隔离、Windows 10 兼容性和实验性客户端的实际操作仍需在对应设备上验证。遇到问题可先按现象排查。

[看不到虚拟屏](docs/guide/limitations.md#看不到虚拟屏) · [设置白屏](docs/guide/limitations.md#排查桌面设置白屏) · [建屏失败](docs/guide/limitations.md#建屏失败) · [提交问题](https://github.com/mirakyux/snug-win-rust/issues)

<a id="development"></a>

## 🔧 开发

在 Windows x64 上准备 Rust 1.95 或更新版本、MSVC 和 Windows SDK。在仓库根目录运行以下命令。

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

默认产物 `target/release/snug.exe` 不含驱动。构建发布用单文件 EXE 还需要与源码匹配的签名驱动归档。开发分支为 `dev`，发布分支为 `main`。

[文档目录](docs/README.md) · [工作原理](docs/architecture/how-it-works.md) · [开发文档](docs/development/README.md) · [UI 设计系统](docs/development/ui-design-system.md) · [接入新的远控](docs/remotes/README.md) · [打包与发布](docs/development/release.md)

<a id="uninstall"></a>

## 🧹 卸载

关闭登录自启，从托盘退出 Snug，等窗口归位后删除 EXE。配置、日志与虚拟显示驱动可按需保留。[停用和移除](docs/guide/usage.md#停用和移除)

<a id="ports"></a>

## 🌐 社区移植

本项目参考 [Snug for macOS](https://github.com/zephyr4123/snug) 与 [nicocart/snug-win](https://github.com/nicocart/snug-win)，使用 Rust 和 egui 实现 Windows 版。各项目独立发布和维护。

| 项目 | 平台与方向 |
| :--- | :--- |
| [nicocart/snug-win](https://github.com/nicocart/snug-win) · [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | Windows · C# / WPF |
| [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | macOS / Windows · 向日葵适配 |
| [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | macOS / Windows 开发版 · RustDesk 适配 |

<a id="license"></a>

## 📄 致谢与许可

感谢 [UUyc-companion](https://github.com/aoyamashou/UUyc-companion)、[Snug](https://github.com/zephyr4123/snug) 和社区移植项目的贡献者。Windows 虚拟显示驱动基于 [virtual-display-rs](https://github.com/MolotovCherry/virtual-display-rs)。

[MIT 许可证](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md)
