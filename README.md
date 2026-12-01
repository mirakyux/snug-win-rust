<p align="center"><img src="crates/snug-app/assets/snugwin-logo.png" width="80" height="80" alt="Snug 图标"></p>

<h1 align="center">Snug for Windows</h1>

<p align="center"><strong>把电脑上打开的窗口，放到适合手机或平板的屏幕上。</strong></p>

<p align="center">
  <a href="https://github.com/mirakyux/snug-win-rust/releases/latest/download/snug.exe"><strong>下载 Windows x64 版</strong></a>
  · <a href="https://github.com/mirakyux/snug-win-rust/releases/latest">版本说明与自签证书</a>
  · <a href="docs/usage.md">使用指南</a>
</p>

手机连回电脑时，Snug 会在 Windows 上准备一块适合手机比例的虚拟屏。在远控客户端切到这块屏，从资源库点选电脑上已经打开的文档或浏览器窗口，就能竖着继续读。默认模式下，远控会话结束后，窗口会回到原来的位置。

<picture>
  <source media="(max-width: 600px)" srcset="docs/images/window-to-phone-mobile.png">
  <img src="docs/images/window-to-phone.png" width="100%" alt="在资源库点选 Chrome 的「周末徒步清单」，在手机宽度下阅读同一页清单。">
</picture>

<sub>操作示意。资源库截自 Windows v1.5.0 的预览窗口，清单是同一示例网页在手机宽度下的 Chrome 画面。</sub>

## 第一次连接

| 在哪一端 | 做什么 |
| --- | --- |
| **Windows 电脑** | 把 `snug.exe` 保存到固定位置，双击并允许管理员权限，Snug 会准备内嵌的显示驱动。v1.5.0 使用项目自签证书，首次安装请核对证书和校验值。[签名与安装说明](docs/usage.md#下载与启动) |
| **电脑和手机** | 两端都打开 UU 远程，确认账号支持切换虚拟屏。在电脑上双击 Snug 托盘图标，打开「屏幕」，选择「连接时显示」。[UU 远程](https://uuyc.163.com/) |
| **手机** | 连入电脑，在 UU 的屏幕列表里选「Snug 手机屏」。点资源库中的应用，或直接点某个已打开的窗口。轻点底栏回到资源库，横滑底栏回到上一个窗口。 |

断开后，Snug 会留出重连时间。想立即把窗口还给电脑，可在托盘选「立即结束本次远程」。

## 手机、平板和电脑屏

- 在**手机上读文档**时，可按机型选择竖屏比例，从底栏调整支持缩放的应用字号。开启触控手势后，可用单指滚动或长按右键。[触控和字号](docs/usage.md#缩放和字号)
- 习惯用**平板横屏办公**，可以给同一设备添加另一方向的配置，分别保存横屏和竖屏的分辨率。勾选「同时显示已启用的屏幕」，最多可让 4 块 Snug 虚拟屏同时在线。[屏幕设置截图](docs/images/mobile-settings.png) · [多屏设置](docs/multi-screen.md)
- 用**另一台电脑连入**时，可以从电脑虚拟屏左缘打开资源库，把多个窗口移到同一块屏，用完逐个归还。需要让 Windows 任务栏出现在远端时，还可以指定常驻主屏。[窗口和主屏还原](docs/multi-screen.md#主屏与断开连接)

## 远控客户端

Snug 装在被控 Windows 电脑上，手机或平板只需运行远控客户端。

| 客户端 | 如何使用 |
| --- | --- |
| UU 远程 | 按上面的步骤从屏幕列表选屏。如果 UU 已经创建了独立扩展的超级屏，也可在 Snug 中选「复用现有 UU 超级屏」后重启。[超级屏设置](docs/usage.md#设置屏幕) |
| CrossDesk（实验性） | 在 Snug「通用 → 偏好」启用，手机选「绝对鼠标」。 |
| 连连控（实验性） | 在同一设置页启用，手机选「触控」。若连接后新建的屏未列出，重新连接后再选屏。 |
| 向日葵（实验性） | 在同一设置页启用，Snug 会根据被控桌面会话和屏幕设置建屏、收屏。 |

真实手机选屏、键盘避让和手势的验证进度见[客户端使用说明](docs/usage.md#其他远控客户端)和[功能验收记录](docs/macos-feature-gaps.md)。

<details>
<summary><strong>手机端找不到 Snug 屏幕？</strong></summary>

先在电脑托盘打开 Snug，确认目标屏幕已启用。需要在远控连接前准备好屏幕时，把「手机屏显示」改为「始终显示」，再从手机重新选屏。若显示驱动未就绪，可在「通用 → 驱动与日志」重试连接或采集诊断。[排障步骤](docs/usage.md#排查常见问题) · [提交问题](https://github.com/mirakyux/snug-win-rust/issues)

</details>

<details>
<summary><strong>从源码构建</strong></summary>

使用 Windows x64、Rust 1.89 或更新版本、MSVC 工具链和 Windows SDK。

```powershell
cargo test --workspace --locked
cargo build --release -p snug-app --locked
```

开发分支为 `dev`，发布代码在 `main`。构建带驱动的单文件版本时，需先准备与源码对应的已签名驱动归档。[驱动构建](driver/README.md) · [打包与发布](docs/release.md)

</details>

## 项目与许可

Snug for Windows 是独立维护的 Rust 实现，产品设计源自 macOS Snug，也参考了社区 SnugWin。应用和仓库维护的显示驱动采用 MIT 许可。[macOS 原版](https://github.com/zephyr4123/snug) · [SnugWin](https://github.com/nicocart/snug-win) · [更新记录](CHANGELOG.md) · [许可证](LICENSE) · [第三方声明](THIRD_PARTY_NOTICES.md)
