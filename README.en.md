<div align="center">

<img src="crates/snug-app/assets/snugwin-logo.png" width="112" alt="Snug icon">

# Snug for Windows

[简体中文](README.md) · **English** · [日本語](README.ja.md)

**Use the windows already open on your PC, right from your phone.**

A dedicated screen for each phone, tablet or computer<br>
Touch and Desktop modes · App library · Window restoration

[**UU Remote**](docs/remotes/uu/README.md) · Experimental: [CrossDesk](docs/remotes/crossdesk/README.md) · [AskLink](docs/remotes/asklink/README.md) · [RustDesk](docs/remotes/rustdesk/README.md) · [ToDesk](docs/remotes/todesk/README.md) · [Sunlogin](docs/remotes/sunlogin/README.md)

[![Latest release](https://img.shields.io/github/v/release/mirakyux/snug-win-rust?label=Release&color=blue)](https://github.com/mirakyux/snug-win-rust/releases/latest)
[![Windows x64](https://img.shields.io/badge/Windows-x64-245F9C)](#download)
[![MIT](https://img.shields.io/badge/License-MIT-238636)](LICENSE)

[**Download snug.exe**](https://github.com/mirakyux/snug-win-rust/releases/latest/download/snug.exe) · [Quick start](#quick-start) · [User guide (Chinese)](docs/guide/usage.md)

[Screens](#screens) · [Modes](#modes) · [Touch](#touch) · [Desktop](#desktop) · [Restore windows](#isolation) · [Limitations](#limits) · [Development](#development)

<picture>
  <source media="(max-width: 560px)" srcset="docs/images/window-to-phone-mobile-en.png">
  <img src="docs/images/window-to-phone-en.png" width="92%" alt="Tap the Chrome window titled “Weekend hike checklist” under Running in Snug to continue reading it on your phone.">
</picture>

</div>

Install Snug on the **Windows PC you want to control**. It creates a virtual display shaped to fit your device and moves the windows you select onto it. Your remote desktop app streams the picture and sends your input back to the PC.

| Date | What's new |
| :--- | :--- |
| **2026‑12‑30** | Unified the UI design system: buttons, tabs, fields and cards now share one spacing and hierarchy scale; search text is aligned; redundant helper copy is removed; `Ctrl/Cmd+K` opens the command palette. |
| **2026‑12‑25** | Follow upstream v2.16.5: choose [Full screen](docs/guide/usage.md#设置屏幕) after hiding the remote toolbar, use ToDesk adaptation, and get portrait suggestions up to 3:1. |
| **2026‑12‑21** | [Choose English, Japanese or Simplified Chinese](#language). If adding or removing a Snug screen leaves a physical monitor out of reach of the mouse, Snug can [reconnect it](docs/architecture/display-parity.md#加撤屏后恢复鼠标通路) after verifying the layout and checking that other monitors will stay reachable. |
| **2026‑12‑15** | [Scale the phone display](docs/guide/usage.md#缩放和字号) independently. If Settings opens blank, use [Recreate settings window](docs/guide/limitations.md#排查桌面设置白屏) in the tray menu. |
| **2026‑12‑10** | Give each screen a [display alias](docs/guide/multi-screen.md#配置屏幕) so you can tell your phone and tablet apart in the remote app. |

[Announcements](docs/guide/announcements.md) · [Changelog](CHANGELOG.md) · [Feature support and compatibility](docs/development/macos-feature-gaps.md) (Chinese)

<a id="download"></a>

## 📥 Download

| Windows x64 | What to download |
| :--- | :--- |
| [**snug.exe**](https://github.com/mirakyux/snug-win-rust/releases/latest/download/snug.exe) | Recommended. A single executable with the virtual display driver built in. |
| [Self-contained ZIP](https://github.com/mirakyux/snug-win-rust/releases/download/v2026.12.30/Snug-v2026.12.30-win-x64-selfcontained.zip) | The full v2026.12.30 update package. Extract it to get the same executable. |
| [Release notes and checksums](https://github.com/mirakyux/snug-win-rust/releases/tag/v2026.12.30) | SHA-256 checksums, the public certificate and the standalone driver package. |

Save `snug.exe` in a permanent folder you can write to, such as `%LOCALAPPDATA%\Programs\Snug`. For a manual upgrade, quit Snug from the system tray before replacing the file.

**Driver trust.** v2026.12.30 bundles driver `0.4.0.15` and the project's public certificate. Check the download against `checksums.txt`. On the first driver install, after you approve the administrator prompt, Snug verifies the pinned certificate thumbprint and imports that certificate into the local machine's **Trusted Root Certification Authorities** and **Trusted Publishers** stores before installing the driver. This changes trust for the whole PC. The release page still provides the certificate for manual repair or independent verification.

Double-click `snug.exe` and approve the administrator prompt. Snug installs the driver if needed. [First run](docs/guide/usage.md#下载与启动) · [Upgrading](docs/guide/usage.md#登录自启与更新)

<a id="quick-start"></a>

## 🚀 Quick start

1. **Set up remote access.** Install the same remote desktop app on both devices. For [UU Remote](https://uuyc.163.com/), check that your account lets you select a virtual display.
2. **Enable the phone screen.** Double-click Snug in the Windows system tray and open **Screens**. Enable **Snug Phone** and select **Connected** under **When to show screens**. Start with 1080 × 1920 in portrait.
3. **Choose a display, then a window.** Connect from your phone. In **your remote app's display list**, select the Snug screen (usually `snug1`). In Snug's app library, tap a window title under **Running**.

<a id="language"></a>

### Change the interface language

On the PC, open **Desktop settings → General → Preferences → Language**. On the phone screen, open **Settings → General → Appearance → Language**. Choose **English**, **日本語** or **简体中文**. The change takes effect immediately and persists across restarts.

**System default** follows the Windows display language. Snug uses Simplified Chinese on Chinese systems, Japanese on Japanese systems and English everywhere else. If you opened a read-only preview, return to Desktop settings to make changes. [Language settings guide (Chinese)](docs/guide/usage.md#切换界面语言)

<a id="remotes"></a>

### Remote desktop apps

UU Remote detection is on by default. For the other apps, enable the corresponding experimental option under **Desktop settings → General → Preferences** before connecting.

| Client | Connection tips |
| :--- | :--- |
| [UU Remote](docs/remotes/uu/README.md) | Select the Snug screen after connecting. You can also use an existing UU Super Screen if it's a separate extended display. |
| [CrossDesk](docs/remotes/crossdesk/README.md) | Use absolute mouse mode on your phone. If the new screen is missing, set Snug to **Always** before connecting. |
| [AskLink](docs/remotes/asklink/README.md) | Use touch mode on your phone. If the new screen isn't listed on the first connection, reconnect and select it. |
| [RustDesk](docs/remotes/rustdesk/README.md) | Snug detects sessions with the standard client. Reading the remote viewport size requires a build that supports Snug's viewport protocol. |
| [ToDesk](docs/remotes/todesk/README.md) · [Sunlogin](docs/remotes/sunlogin/README.md) | Start a remote desktop session. Snug uses the incoming Windows session to decide when to create the display. |

<a id="screens"></a>

## 📐 A screen for each device

Shrinking a widescreen desktop to fit a phone in portrait leaves most of the screen unused. A portrait virtual display gives the window room to fill your phone while your physical monitor keeps its own resolution.

| Device | Starting point | Default mode |
| :--- | :--- | :--- |
| Phone | 1080 × 1920 portrait or 1920 × 1080 landscape | Touch |
| Tablet | Choose a preset close to your tablet's aspect ratio, or enter custom dimensions | Touch |
| Computer | Choose a landscape resolution that matches the computer you're connecting from | Desktop |

### Add a screen

In **Desktop settings → Screens**, select **＋**, choose a device type and resolution, then select **Add**. The device model is optional. To use up to four screens together, expand **Windows display options** and select **Show all enabled screens at once**.

<p align="center">
  <img src="docs/images/screens-en.png" width="330" alt="A phone and a tablet in the screen list with the display aliases Travel and Pad."><br>
  <sub>Display aliases help you identify screens in Windows and your remote app.</sub>
</p>

### Set the resolution

Open the screen's details. Pick a preset, enter a width and height, or select **Use remote aspect ratio**. When the remote toolbar is hidden, you can also choose **Full screen**. Review the **Pending** dimensions and select **Apply**. Snug remembers portrait and landscape settings separately. Switching apps doesn't change the resolution. [Resolution options](docs/guide/usage.md#设置屏幕)

### Make a virtual screen the main display

To have new windows and system prompts open on the remote screen by default, choose an enabled Snug screen under **Windows main display**. It stays on between sessions. When you're back at the PC, select **Restore primary display** in the tray menu. [Multiple displays and restoration](docs/guide/multi-screen.md#主屏与断开连接)

<a id="modes"></a>

## 🔀 Choose a mode

| | Touch | Desktop |
| :--- | :--- | :--- |
| Best for | Touchscreens | Keyboard, mouse or trackpad |
| Windows | One window fills the screen | Arrange multiple windows freely |
| App library | Tap the bottom bar | Open from the left edge |
| Common actions | Select text, adjust text size, take screenshots | Search, switch, move or restore windows |

In the screen's details, set **Screen mode** to **Auto**, **Touch** or **Desktop**. For example, switch a tablet to Desktop when you attach a keyboard. Snug returns windows to their original positions before changing modes.

<a id="touch"></a>

## ✋ Touch mode

<p align="center">
  <img src="docs/images/library-running-en.png" width="330" alt="The Chrome card under Running shows the Weekend hike checklist window and the Pin, New window and Quit buttons." valign="top">
  <img src="docs/images/library-all-en.png" width="330" alt="Excel, PowerPoint, Word and Access pinned at the top of the All tab." valign="top">
</p>

- **Find a window.** Tap a title in **Running** or search by app name, window title, pinyin or initials. Tap **Pin** to keep an app at the top of **All**.
- **Switch windows.** Tap the bottom bar to return to the app library. Swipe across the bar to go back to the previous window. Tap the top left of the library to return to the current window.
- **Make text easier to read.** If everything in an app such as QQ is too small, check Windows scaling for the phone display. To enlarge just the text in a supported terminal or editor, tap **Text** on the bottom bar. [Scaling and text size](docs/guide/usage.md#缩放和字号)
- **Select text and take screenshots.** Under **Input**, enable touch gestures or turn on **Show screenshot button**. Screenshots go to the Windows clipboard. You can crop them in the preview. [Gesture controls](docs/guide/usage.md#触控手势)

<a id="desktop"></a>

## 🖥️ Desktop mode

Open the app library from the left edge of the screen. To work with a browser and an editor side by side, select both windows in turn under **Running → Elsewhere**, then arrange them on the screen.

| Group | What happens when you select a window or app |
| :--- | :--- |
| On this display | Switch to the window, or choose **Restore window** to send it back. |
| Elsewhere | Move the window to this display. |
| No windows | Ask the app to open a window. |

In search results, use ↑ and ↓ to select an item and Enter to open it. Press Esc to clear the search and again to collapse the library. Choose **Restore all** to return all the windows at once.

<a id="compare"></a>

## 🆚 Which display should I use?

| Goal | What to choose |
| :--- | :--- |
| See the PC's existing desktop | Select a physical monitor in the remote app. |
| Fill a phone in portrait with one window | Create a Snug phone screen and use Touch mode. |
| Use a UU Super Screen you've already set up | Under **Windows display options**, select **Use an existing UU Super Screen** and restart Snug. UU manages its resolution and scaling. |

<a id="isolation"></a>

## 🔒 What happens when you disconnect

With **Connected** selected, Snug waits briefly for you to reconnect. When the session ends, it restores your windows and removes the temporary display. To skip the wait, choose **End remote session now** in the PC's tray menu.

To keep your windows in place for the next session, select **Always** and enable **Keep windows on the virtual screen after disconnecting**. [Switching screens and restoring windows](docs/guide/multi-screen.md)

<a id="limits"></a>

## 🚧 Known limitations

Driver upgrades, per-display scaling on multi-monitor setups, Windows 10 compatibility and experimental remote clients still need testing on more devices.

[Missing virtual display](docs/guide/limitations.md#看不到虚拟屏) · [Blank settings window](docs/guide/limitations.md#排查桌面设置白屏) · [Display creation failed](docs/guide/limitations.md#建屏失败) · [Report an issue](https://github.com/mirakyux/snug-win-rust/issues)

<a id="development"></a>

## 🔧 Development

On Windows x64, install Rust 1.95 or later, MSVC and the Windows SDK. From the repository root, run:

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

The default build produces `target/release/snug.exe` without a driver. To build the single-file distribution, you'll need the signed driver archive matching the source. Development happens on `dev`; releases are built from `main`.

[Documentation](docs/README.md) · [How it works](docs/architecture/how-it-works.md) · [Developer guide](docs/development/README.md) · [Add a remote client](docs/remotes/README.md) · [Build and release](docs/development/release.md)

<a id="uninstall"></a>

## 🧹 Uninstall

Turn off **Start as administrator at sign-in**, quit Snug from the tray and wait for your windows to return. Delete `snug.exe`. You can keep the configuration, logs and virtual display driver for later use. [Removal instructions](docs/guide/usage.md#停用和移除)

<a id="ports"></a>

## 🌐 Community ports

This Rust and egui implementation draws on [Snug for macOS](https://github.com/zephyr4123/snug) and [nicocart/snug-win](https://github.com/nicocart/snug-win). Each project maintains its own releases.

| Project | Platform and focus |
| :--- | :--- |
| [nicocart/snug-win](https://github.com/nicocart/snug-win) · [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | Windows · C# / WPF |
| [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | macOS / Windows · Sunlogin integration |
| [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | macOS / Windows development builds · RustDesk integration |

<a id="license"></a>

## 📄 Credits and license

Thanks to the contributors to [UUyc-companion](https://github.com/aoyamashou/UUyc-companion), [Snug](https://github.com/zephyr4123/snug) and the community ports. The Windows virtual display driver is based on [virtual-display-rs](https://github.com/MolotovCherry/virtual-display-rs).

[MIT license](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md)
