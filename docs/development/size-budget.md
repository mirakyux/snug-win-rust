# 体积预算

Windows x64 版交付一个内嵌驱动的 `snug.exe`，无需另装运行库。更新 ZIP 只包含同一个 EXE。

## 发布预算和当前实测

[preflight.ps1](../../scripts/preflight.ps1) 按整个 EXE 的字节数检查，包含驱动、清单和签名。超过 **10 MiB** 提醒检查新增依赖和资源，默认上限仍为 **12 MiB**（12,582,912 B）。预检还会检查是否嵌入了完整未压缩的机型 JSON 或本机 Cargo、Snug 源码盘符路径。

| Windows x64 构建 | 含驱动 EXE | 更新 ZIP |
| --- | ---: | ---: |
| v2026.12.15 已签名发布版 | 10,648,840 B（10.16 MiB） | 5,373,170 B（5.12 MiB） |
| 2026-12-15 本地 dev 候选，EXE 未签名 | 10,091,008 B（9.62 MiB） | 5,169,400 B（4.93 MiB） |
| 2026-12-16 本地 dev 候选，EXE 未签名 | 10,128,384 B（9.66 MiB） | 5,183,511 B（4.94 MiB） |

表中构建来自不同代码版本，发布版与本地候选还存在签名差异。以 v2026.12.15 源码单独对照，保持 `opt-level = "s"`，只裁剪图标就使未签名 EXE 从 10,647,040 B 降到 10,163,712 B，减少 472 KiB。

## 添加 Phosphor 图标

1. 在 [embedded_fonts.rs](../../crates/snug-app/src/embedded_fonts.rs) 的 `phosphor_icons!` 清单加上 Regular 图标名，例如 `HOUSE`。
2. 在界面里通过 `crate::embedded_fonts::icons::HOUSE` 引用。清单同时生成图标常量和字体子集，漏加会导致编译报错。直接引用上游常量会绕过这项检查。
3. 运行 `cargo test --locked -p snug-app embedded_fonts`，检查清单中的字形是否全部来自 Phosphor。

当前 16 个图标共用一份 5,336 B 的子集，原 Regular 字体为 488,636 B。若引入 Fill、Bold 等不同风格，需单独注册字体子集并显式选择字体族，避免相同码位显示为 Regular。

## 更新机型库与构建路径

直接维护 [phone-models.json](../../assets/phone-models.json)。[snug-core/build.rs](../../crates/snug-core/build.rs) 在构建时压缩并逐字节检查解压结果。当前 853 个机型的 JSON 从 63,206 B 压至 11,068 B。首次读取内置机型库时解压一次，和外部文件共用原有 JSON 解析与校验逻辑。

本地发版和 GitHub Release 使用 [compile-release.ps1](../../scripts/compile-release.ps1)。它将工作区和 Cargo 源码路径映射为短前缀，保留 crate、文件名和行号供排错。若产物中仍出现源码绝对路径，检查环境变量 `RUSTFLAGS` 或 `CARGO_ENCODED_RUSTFLAGS` 是否覆盖了项目配置。

## 2026 年 11 月的测量记录

| 项 | 大小 | 时间 |
| --- | --- | --- |
| `dist/snug.exe`（字体 XPRESS_HUFF、预生成托盘 RGBA，`opt-level = "s"`） | 8,862,720 B（8.45 MiB） | 2026-11-21 |
| 基线 `dist/snug.exe`（字体原样、ICO 运行时解码，`opt-level = "s"`） | 9,377,280 B（8.94 MiB） | 2026-11-20 |
| `dist/Snug-v1.3.0-win-x64-selfcontained.zip` | 6,193,339 B（5.91 MiB） | 2026-11-21 |

当时的 EXE 内嵌 3,267,304 B 的驱动安装包和安装脚本，安装完成后会清理临时文件。

<details>
<summary>查看 11 月各次构建的体积变化</summary>

| 改动 | EXE 大小（MiB） |
| --- | ---: |
| 初始基线 | 5.09 |
| 增加托盘、截图、UU 探测和应用资源库 | 6.13 |
| 错误修复 | 6.26 |
| 加入多屏 `DeskSet`、主题、控制中心设置页和重入胶囊 | 6.56 |
| 增加退出手机屏确认条 | 6.59 |
| v1.3.0 加入自定义分辨率与自定屏名 | 6.59 |
| 调整会话判定、退出上限、窗口枚举、连点去重和搜索过滤 | 6.64 |
| 修复开机自启 `--minimized`、管道探测和驱动自动安装 | 6.67 |
| 改用 `opt-level = "s"`，尚未内嵌驱动 | 5.55 |
| 内嵌原版驱动包、安装脚本与完整机型库 | 8.74 |
| 无损压缩字体、预生成托盘 RGBA | 8.45 |

</details>

### 编译配置

项目沿用根 [Cargo.toml](../../Cargo.toml) 的以下发行配置。

```toml
opt-level = "s"     # 面向体积优化，保留循环向量化
lto = "fat"          # 全程序 LTO，跨 crate 内联 + 去重
codegen-units = 1    # 单 CGU，最大化死代码消除
strip = "symbols"    # 符号不进二进制
```

eframe 和 egui 的部分路径依赖栈展开，因此保留默认的 panic 行为。

内嵌驱动前，同一份代码只改优化等级，实测 `3` 为 6,999,552 B、`s` 为 5,817,856 B、
`z` 为 5,319,680 B。默认 `s` 较 `3` 缩小约 17%，字体、图标、功能和静态 CRT 均保留。
`z` 会关闭循环向量化，实验中的无窗口 egui 微基准约慢 7%。
微基准不能替代真实交互验收，测量方法和边界见
[`optimization-20261119.md`](../archive/optimization-20261119.md)。

依赖也会影响最终体积。

- `windows` crate 按需开 feature，没有整包
- HTTP 走系统 `curl.exe` 子进程，不链 libcurl
- 截图 PNG 用自写的 stored deflate，不引压缩库
- COM/UIA/管道都是 `windows` crate 直接调，没有额外封装库

### 资源优化与测量边界

四份字体的完整字节与 SHA-256 固定。生成时用 Windows Compression API XPRESS_HUFF 无损压缩，
运行时校验原哈希后恢复到 epaint，原字形、face index、tweaks 和 fallback 顺序均保持。
压缩缓冲共 **860,970 B**，相对原始 **1,407,752 B** 少 **546,782 B**。本机单轮恢复约 4.2 ms。
字体许可证文本保留在 EXE About 页可查看。

在同一份代码上，PE 文件从基线的 9,377,280 B 减至 8,862,720 B，减少 **514,560 B（5.49%）**。
减少量主要来自字体压缩和移除 ICO 解码路径。驱动 ZIP、机型库和业务功能仍保留。

托盘 ICO 已转为原 Rust `image 0.25.10` 解码与 Lanczos3 缩放结果的两份 32×32 RGBA。
生成脚本逐像素校验一致。RGBA 合计 8,192 B，原 ICO 合计 12,492 B，移除运行时解码。
app 不再直接依赖 `image`，但 eframe 的 PNG 剪贴板路径仍会经传递依赖使用 image。

`opt-level = "z"` 的同代码对照为 **8,341,504 B**，比 `s` 再少 521,216 B（5.88%）。
交替运行 6 轮的字体/中文/emoji egui 卡片布局与 tessellation 探针中，`s` 各轮中位数的中位数
为 260.14 μs/帧，`z` 为 279.75 μs/帧，约慢 7.5%。探针只覆盖局部布局和绘制开销，未反映整机交互表现。因此默认仍保留 `s`，`z` 仅用于体积实验。

## 本地验证

按[本地构建](release.md#本地构建)准备驱动、编译、签名并打包后，检查同一输出目录下的 EXE 和 ZIP。若修改了 `-OutDir`，把下面的 `dist` 换成实际目录。

```powershell
Get-ChildItem -LiteralPath dist -File | Select-Object Name, Length
```

比较两次构建时，记录代码版本、驱动版本、优化等级和 EXE 的签名状态，确保差异可以解释。最终以[静态预检](../../scripts/preflight.ps1)的完整 EXE 体积为准。

[开发指南](README.md) · [发布指南](release.md)
