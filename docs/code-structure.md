# 代码目录与职责

修改功能时，先确定规则、平台副作用和应用编排分别属于哪一层。依赖方向为 `snug-app → snug-win → snug-core`，应用也可直接使用纯逻辑层。

## 三个 crate 的边界

| 目录 | 拥有的职责 | 典型入口 |
| --- | --- | --- |
| `crates/snug-core` | 配置模型、屏幕与窗口规则、会话状态机、平台接口、还原记录 | `config`、`desk`、`session`、`screen_plan` |
| `crates/snug-win` | Windows API、虚拟屏驱动通信、显示拓扑、输入、远控信号采样 | `display`、`vdd`、`touch`、`uu` |
| `crates/snug-app` | 启动与退出、线程编排、界面、设置交互、托盘 | `main`、`startup`、`controller`、`ui`、`settings` |

`snug-core` 通过 `desk/services.rs` 中的接口使用平台能力。新增 Windows 操作在 `snug-win` 实现；是否执行、何时恢复由状态机与控制器决定。

## 应用层按启动、控制与呈现组织

```text
crates/snug-app/src/
├── main.rs                  启动流程与应用生命周期
├── startup.rs               配置加载、单实例锁、启动权限规则
├── embedded_fonts.rs        内嵌字体、系统中文字体与图集同步
├── controller.rs            平台装配、工作线程、动作队列与状态快照
├── controller/
│   ├── screen_policy.rs     屏幕选择与屏幕愿望计算
│   ├── remote_session.rs    重连票据、会话衔接与输入连续性
│   └── restart.rs           CrossDesk 重启协调
├── ui.rs                    PhoneHomeApp 状态、每帧更新与设置保存
├── ui/
│   ├── heartbeat.rs         界面心跳及线程释放
│   ├── probes.rs            后台驱动探测与结果通道
│   ├── driver.rs            驱动重试与显示诊断任务
│   ├── updates.rs           更新检查、下载与安装任务
│   └── secondary.rs         副屏视口
├── settings.rs              手机设置界面与交互
├── settings/                分辨率、设备和桌面设置子页面
├── library.rs               资源库共用模型与动作
├── mobile_library.rs        手机资源库呈现
├── computer_library.rs      电脑资源库呈现
└── tray.rs                  托盘命令与菜单
```

`controller.rs` 持有线程和平台对象；子模块集中放置决策规则。`ui` 子模块通过同一个 `PhoneHomeApp` 的实现块处理后台结果，避免为每类任务再复制一份应用状态。

设置保存方法保留在 `ui.rs`。`scripts/tests/run-settings-persistence-regressions.ps1` 会从这里提取生产方法运行隔离回归，移动这些方法时需要同时更新脚本。

## 平台层区分通用能力与远控专用实现

```text
crates/snug-win/src/
├── lib.rs                   模块声明与公开导出
├── logging.rs               信息与告警接收端
├── theme.rs                 Windows 应用主题读取
├── process.rs               通用进程快照
├── display.rs               显示配置与虚拟屏生命周期
├── display/                 主屏身份、主屏切换、恢复与 UU 超级屏
├── vdd.rs                   虚拟显示驱动协议客户端
├── vdd_broker.rs            驱动操作的权限代理
├── vdd_task.rs              提权任务入口
├── uu.rs                    UU 信号模型、探测接口与采样协调
├── uu/
│   ├── probe.rs             Windows 探测实现
│   ├── capture_feed.rs      外部捕获证据读取
│   ├── capture_trace.rs     捕获跟踪与目标归属
│   └── gpu_encoding.rs      视频编码活动采样
├── asklink.rs               连连控信号采样
├── crossdesk.rs             CrossDesk 信号采样
├── rustdesk.rs              RustDesk 信号采样
├── sunlogin.rs              向日葵信号采样
├── window.rs                Windows 窗口操作
├── touch.rs                 输入钩子与手势执行
└── update.rs                更新下载、校验与替换事务
```

UU 和连连控共用 `process::snapshot`。各远控模块拥有自己的信号解释与错误语义；通用平台操作不再借用其他远控模块的入口。

日志与系统主题的公开函数仍从 `snug_win` 根路径导出。UU 的公开探测类型仍从 `snug_win::uu` 使用。

## 纯逻辑层集中维护规则和状态机

`session.rs` 负责连接防抖、会话片段与连接状态推进。`session/controllers.rs` 负责设备分类、控制端数据和 UIA 树解析；原有 `snug_core::session` 导入路径继续可用。

`desk/engine.rs` 拥有建撤屏、窗口摆放、归还与持久化恢复的状态，相关回归位于 `desk/engine/tests.rs`。`desk/set.rs` 协调多屏。`desk/lane.rs` 串行执行动作，`desk/services.rs` 定义平台契约。线程与锁的约束见[桌面的线程与锁](desk-threading.md)。

机型库由 `phone_models.rs` 的 `PhoneCatalog::bundled()` 加载内嵌资源；界面直接使用这个生产入口。

## 仓库外围目录

| 目录 | 用途 |
| --- | --- |
| `assets` | 应用共用的原始机型数据 |
| `crates/snug-app/assets` | 图标、压缩字体和许可 |
| `driver` | 驱动来源锁、安装入口、ABI 与驱动回归脚本 |
| `vendor/virtual-display-rs` | 固定来源的独立驱动工作区 |
| `scripts` | 构建、安装、版本与发布工具 |
| `scripts/tests` | 脚本回归和隔离权限、设置验收 |
| `tools` | 拼音、几何参考值、字体与图标生成工具 |
| `docs` | 使用手册、开发说明和历史排障记录 |
| `target`、`dist` | 构建与发布产物 |

几何参考 TSV 和拼音生成工具有实际回归使用。清理工具或参考数据时，应先检查测试与生成脚本的调用关系。

## 验证入口

```powershell
cargo test --workspace --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D clippy::correctness -D clippy::suspicious
cargo test --workspace --release --locked --offline
cargo build --release -p snug-app --locked --offline
pwsh -File scripts/tests/run-settings-persistence-regressions.ps1
```

发布脚本和驱动归档的检查见[代码质量门禁](quality.md)。硬件与远控交互按[真机测试](real-machine-test.md)验收。
