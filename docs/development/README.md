# 开发

## 命令行

在 Windows x64 上准备 PowerShell 7、Rust 1.95 或更新的 MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。从仓库根目录运行下列命令。开发用的构建无需准备驱动包。

| 命令 | 用途 |
| --- | --- |
| `cargo test --workspace --locked` | 运行工作区测试。完整 CI 还会检查脚本、Clippy 和 Release 测试，见[代码质量门禁](quality.md) |
| `cargo build --release -p snug-app --locked` | 生成 `target/release/snug.exe`，不含驱动安装包 |
| `.\target\release\snug.exe --preview-desktop-settings` | 预览桌面设置。需要隔离个人配置时，先看[真机联调](real-machine-test.md) |
| `pwsh -File scripts/compile-release.ps1` | 编译带驱动的 EXE。先按[发布指南](release.md#本地构建)校验并准备签名驱动 |
| `pwsh -File scripts/build-release.ps1` | 将默认路径下的发行 EXE 打包到 `dist/`，生成更新包、分块索引和校验和。自签发行先给 EXE 签名 |
| `pwsh -File scripts/preflight.ps1` | 静态检查发行 EXE 和更新包，随后按[端到端验收](end-to-end.md)核对真机行为 |

开发版和带驱动的发行版默认会写入相同的 `target/release/snug.exe`。两份都要保留时，按[本地构建](release.md#本地构建)给发行版指定单独的输出目录。

## 远控兼容自检

以下命令分别输出 UU 的本机检测摘要和最近 72 小时的事件记录。报告使用 Snug 的[界面语言](../guide/usage.md#切换界面语言)。可把 `uu` 换成 `crossdesk`、`asklink`、`sunlogin`、`rustdesk` 或 `todesk`。

```powershell
.\target\release\snug.exe --check-remote uu | Out-String
.\target\release\snug.exe --dump-remote uu | Out-String
```

各客户端的适配范围见 [Windows 功能与兼容范围](macos-feature-gaps.md)。要追溯具体版本和采纳原因，可查[上游版本与取舍](upstream-watch.md)。

## 代码目录与职责

修改功能时，先定位触发操作的界面、决定行为的规则，再查执行操作的 Windows 接口。以建屏为例，[屏幕策略](../../crates/snug-app/src/controller/screen_policy.rs)根据配置和远控会话决定需要哪些屏，[桌面状态机](../../crates/snug-core/src/desk/engine.rs)安排创建和重试，[Windows 显示服务](../../crates/snug-win/src/display.rs)核对设备身份并调用驱动。

### 三个 crate 的边界

| 目录 | 职责 | 典型入口 |
| --- | --- | --- |
| [snug-core](../../crates/snug-core/src) | 配置、屏幕与窗口规则、会话状态机、平台接口、还原记录 | `config`、`desk`、`session`、`screen_plan` |
| [snug-win](../../crates/snug-win/src) | Windows API、驱动通信、显示拓扑、输入、远控信号采样 | `display`、`vdd`、`touch`、`uu` |
| [snug-app](../../crates/snug-app/src) | 启动与退出、线程编排、界面、设置交互、托盘 | `main`、`startup`、`controller`、`ui`、`settings` |

依赖方向为 `snug-app → snug-win → snug-core`，应用也可直接使用核心层。新增平台能力时，在 [desk/services.rs](../../crates/snug-core/src/desk/services.rs) 定义桌面需要的接口，在 `snug-win` 实现，再由应用层[装配服务](../../crates/snug-app/src/controller/platform.rs)。

### 应用层

下表路径相对 [crates/snug-app/src](../../crates/snug-app/src)。

| 要改的功能 | 从哪里看 |
| --- | --- |
| 启动、配置加载、权限与托盘 | `main.rs`、`startup.rs`、`privileged.rs`、`tray.rs` |
| 屏幕选择、工作线程与状态快照 | `controller.rs` 和 `controller/screen_policy.rs` |
| 远控重连与输入连续性 | `controller/remote_session.rs` 协调会话。`host_session.rs` 管向日葵和 ToDesk 的采样，`rustdesk_session.rs` 管 RustDesk，`controller/restart.rs` 协调 CrossDesk 重启 |
| 界面刷新、设置保存与副屏 | `ui.rs` 维护 `PhoneHomeApp`。`ui/` 下的 `heartbeat`、`probes`、`driver`、`updates`、`secondary` 分别处理心跳、探测、驱动诊断、更新和副屏视口 |
| 触摸和桌面设置 | `settings.rs`、`desktop_settings.rs` 和 `settings/`。分辨率草稿见 `settings/resolution.rs`，机型选择见 `settings/models.rs` |
| 应用资源库 | `library.rs` 共用模型和动作，`mobile_library.rs`、`computer_library.rs` 分别呈现触摸与桌面资源库 |
| 字体与图标 | [embedded_fonts.rs](../../crates/snug-app/src/embedded_fonts.rs) 安装字体并维护 [Phosphor 图标清单](size-budget.md#添加-phosphor-图标) |

[设置持久化回归脚本](../../scripts/tests/run-settings-persistence-regressions.ps1)直接从 `ui.rs` 和 `controller/screen_policy.rs` 提取生产方法。移动或重命名保存、应用设置和屏幕选择方法时，同步更新脚本。

### 平台层

下表路径相对 [crates/snug-win/src](../../crates/snug-win/src)。

| 要查的行为 | 对应模块 |
| --- | --- |
| 显示器身份、缩放、主屏与恢复 | `display.rs` 管建屏和撤屏。`display/` 下有 `owned_dpi`、`primary_identity`、`primary`、`recovery` 和 `uu_super` |
| 建屏失败报告 | `display_diagnostics.rs` 汇总各阶段的显示路径与目标变化，`driver_events.rs` 读取驱动事件 |
| 虚拟显示驱动通信 | `vdd.rs` 实现协议客户端，`vdd_broker.rs` 和 `vdd_task.rs` 处理权限代理和提权任务 |
| 应用枚举、窗口跟随与输入 | `apps.rs`、`window.rs`、`placement.rs`、`touch.rs`、`uia.rs` |
| 远控客户端 | `uu.rs` 与 `uu/` 处理 UU 的探测、捕获和编码信号。其他客户端分别在 `asklink.rs`、`crossdesk.rs`、`rustdesk.rs`、`sunlogin.rs` 和 `todesk.rs` |
| 下载与替换更新 | `update.rs` 负责校验、替换和回滚，`update/blocks.rs` 处理分块下载 |

通用进程快照、映像路径和文件描述放在 `process.rs`。向日葵和 ToDesk 共用 `remote_host.rs` 读取当前 Windows 会话的进程信息，各自判断连接状态。公开导出见 [lib.rs](../../crates/snug-win/src/lib.rs)。

### 纯逻辑层

下列路径相对 [crates/snug-core/src](../../crates/snug-core/src)。

| 规则 | 对应模块 |
| --- | --- |
| 界面语言 | [i18n.rs](../../crates/snug-core/src/i18n.rs) 提供 `tr!` 和 `trf!`，按简体中文、英语、日语的顺序传入文案。翻译显示文本时，保留配置值、机型 ID 和历史日志的匹配规则 |
| 屏幕与机型 | `screen_plan.rs` 和 `screen_fit.rs` 处理操作模式与屏幕尺寸，`remote_viewport.rs` 提供分辨率建议。`phone_models.rs` 的 `PhoneCatalog::bundled()` 加载[内嵌机型库](size-budget.md#更新机型库与构建路径) |
| 会话识别 | `session.rs` 处理连接防抖和状态转换，`session/controllers.rs` 解析控制端数据和 UIA 树并判断设备类型 |
| 窗口与多屏 | `desk/engine.rs` 管建撤屏、窗口摆放、归还与持久化恢复，回归在 `desk/engine/tests.rs`。`desk/set.rs` 协调多屏，`desk/lane.rs` 串行执行动作。跨线程修改前先看[桌面的线程与锁](../architecture/desk-threading.md) |

### 仓库外围目录

| 目录 | 用途 |
| --- | --- |
| [assets](../../assets) 与 [snug-app/assets](../../crates/snug-app/assets) | 原始机型数据、应用图标、压缩字体和许可 |
| [driver](../../driver/README.md) 与 [vendor/virtual-display-rs](../../vendor/virtual-display-rs) | 驱动来源锁、安装入口、ABI、回归脚本与独立驱动工作区 |
| [scripts](../../scripts) 与 [scripts/tests](../../scripts/tests) | 构建、版本、发布工具和脚本回归 |
| [tools](../../tools) | 拼音、几何参考值、字体和图标生成工具。几何 TSV 和拼音数据也用于回归测试 |
| `target/` 与 `dist/` | 本地编译产物与打包结果 |

## UI 设计系统

[UI 设计系统基线](ui-design-system.md)记录当前的间距、字体、颜色、圆角、交互状态和图标规范。修改界面前先按这份基线复用令牌，避免重新引入不一致的按钮、Tab、输入框或卡片比例。

## 验证入口

[日常测试和 Clippy](quality.md) · [端到端验收](end-to-end.md) · [显示模块专项验收](display-acceptance.md) · [体积预算](size-budget.md) · [打包与发布](release.md) · [文档目录](../)
