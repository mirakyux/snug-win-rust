# 代码结构清理计划

## 目标与边界

将同一职责的代码集中到对应模块，删除已经退出生产路径的实现和占位代码。沿用 `snug-core`、`snug-win`、`snug-app` 三层依赖关系，保留配置、存储、驱动协议及现有功能行为。

## 清理前的证据

- 工作区基于 `main` 的 `e7ef42a`，开始检查时没有未提交改动。
- `Controller.paths` 只有初始化，没有读取。
- `Desk::detach_placement_for_transfer` 无调用；实际跨屏转移使用 `DeskCore` 的同名方法。
- `main.rs` 的 `load_catalog_from` 只被自身的三个测试调用；生产使用 `PhoneCatalog::bundled()`。
- `snug-win::implemented_modules()` 没有仓库内调用，是旧移植进度占位入口。
- AskLink 借用 `uu::process_infos()` 枚举进程，通用平台能力归属错误。
- 设置持久化脚本直接从 `ui.rs` 抽取生产方法，迁移时必须保留有效来源。

## 实施顺序

1. 运行当前工作区测试，建立行为基线。保留已有回归覆盖，必要的新断言针对真实生产入口。
2. 应用层：删除未使用字段与旧机型库加载器；启动辅助函数归入 `startup.rs`，字体安装归入 `embedded_fonts.rs`；将控制器的屏幕策略、会话规则和 UI 的心跳、驱动探测、更新任务归入各自子模块。
3. Windows 层：入口只做模块声明与导出；日志和主题各归独立模块；UU 捕获、编码、探测归入 `uu/`；通用进程快照独立，UU 与 AskLink 共同调用。删除无用的移植进度入口，其余公开调用路径保持有效。
4. 纯逻辑层：删除无调用包装，移除已失效的死代码抑制；控制端分类与解析归入 `session/controllers.rs`；会话规则仍由原状态机拥有。大型 desk 测试归入相邻测试文件。
5. 添加目录与职责说明，更新开发文档入口。保持测试、源码提取脚本和调用者与新结构一致。

## 验证与验收

- 修改前后执行 `cargo test --workspace --locked --offline`，核对测试数量变化与删除原因。
- 执行 Release 测试与 Release 应用构建。
- 执行 CI 的 Clippy 正确性和可疑用法门禁，检查 rustc 警告。
- 执行设置持久化、驱动包一致性、版本规则和驱动归档测试。
- 检查新模块格式、差异与失效引用。避免整仓格式化产生无关变更。
- 整理不修改界面布局与硬件行为；真实远控、建撤屏和输入仍需对应真机验收。

## 完成结果

应用层已分离启动辅助、字体安装、屏幕策略、会话连续性、界面心跳、驱动探测与更新任务。Windows 层已分离日志、主题和通用进程快照，UU 专用实现集中在 `uu/`。纯逻辑层已分离控制端解析和 desk 回归测试。当前目录与归属见[代码目录与职责](../development/README.md)。

已删除未读取的控制器字段、无调用的 desk 包装和旧移植进度入口。旧机型库加载器只存在于测试构建，连同其夹具和三个测试一并删除；生产 `PhoneCatalog::bundled()` 的测试直接覆盖 853 个机型及三种设备类别。移除的 `snug_win::implemented_modules()` 原为公开占位函数，仓库内没有调用者。

## 验证结果

| 检查 | 结果 |
| --- | --- |
| 修改前 Debug 工作区测试 | 1,119 通过，4 忽略 |
| 修改后 Debug 工作区测试 | 1,117 通过，4 忽略 |
| 修改后 Release 工作区测试 | 1,117 通过，4 忽略 |
| Release 应用构建 | 通过，rustc 零警告 |
| Clippy 正确性与可疑用法门禁 | 通过；现有风格建议仍有警告 |
| 设置持久化隔离回归 | Debug、Release 各 5 通过 |
| 驱动包一致性、应用版本规则、驱动安装归档 | 全部通过 |
| 新增及迁移的 16 个 Rust 模块格式检查 | 通过 |
| `git diff --check` | 通过 |
| 隔离 Release 预览 | 字体、123 个应用的资源库和托盘成功加载，截图已检查，退出码 0 |

测试清单核对仅有预期变化：删除旧加载器的三个测试，将磁盘机型库测试替换为生产内嵌入口测试，其余测试名称与数量保留。测试内部用于文件锁验收的子进程结果不重复计入总数。

全仓 `cargo fmt --all -- --check` 仍因原有格式差异失败。按 `docs/development/quality.md` 的约定，本轮检查新模块并保留旧文件周围格式，避免用整仓格式化扩大差异。

隔离预览使用屏幕关闭配置，不进行建撤屏。预览时 ETW 捕获监视返回访问拒绝、UU 控制表不可读；这次启动与退出验证未覆盖相应权限能力和真实远控链路。真机验收仍按现有硬件验收流程执行。

## 后续抽象与适配器计划（2026-12-10）

上一轮整理确认 `snug-core::desk::services` 已经是稳定的端口，`snug-win` 的显示、窗口、应用和 UU 探测也已有适配器。本轮只修复应用层组合根的职责耦合：

1. 在 `snug-app` 增加 `PlatformServices` 组合根，由 `from_windows` 统一创建 Windows 具体实现；`Controller` 通过它接收显示、窗口、应用、输入钩子和选区动作依赖。控制器的聚焦操作也复用 `DeskSet` 使用的同一窗口适配器，不再在动作闭包中临时创建第二个实例。
2. 保留原有 `Controller::start` 默认入口，让现有启动路径继续使用真实 Windows 适配器；传感器采用 typed 工厂保留了未来替换和测试的窄接缝，没有把所有平台对象粗暴改成 `dyn`。
3. 不把 UU、CrossDesk、AskLink、向日葵和 RustDesk 统一成 `bool`。保留各自 typed reading、证据等级、代次和 `Unknown` 语义。
4. 检查后台采样循环的重复逻辑；本轮没有抽取统一调度壳。UU、CrossDesk、向日葵和 RustDesk 的 Unknown、freshness、generation、退出和会话 reducer 条件不同，强行合并会隐藏语义差异；继续保持各自的 typed 采样和会话状态机。
5. 暂不改变 `snug-core` 端口、`DisplayLayout`/`PrimarySession` 的 concrete 语义，也不增加巨型 Win32 接口或 facade。

验收重点：现有 Debug/Release 工作区测试保持通过；组合根的 typed 传感器工厂可构造并调用；隔离预览继续能启动、截图和正常退出；检查真实传感器权限/Unknown 路径没有被适配器吞掉。

## 本轮实际结果（2026-12-10）

- `PlatformServices::from_windows` 已接入 `Controller::start`，统一创建显示、窗口、应用、触摸钩子、选区动作和 UU/CrossDesk typed 传感器工厂。
- `Controller::focus_window` 改为复用组合根中的窗口适配器；`DeskSet`、主屏恢复和控制器动作不再各自创建同类窗口服务。
- 采样循环未做表面统一，保留各远控来源的 `Unknown`、新鲜度、代次和证据等级语义。
- Debug 工作区测试：`203 + 387 + 523` 单元测试通过，另有 3 个几何集成测试和 1 个哈希交叉测试通过，4 个测试按既有条件忽略。
- Release 工作区测试同样通过；`cargo check --workspace --locked --offline` 与 `cargo build --release -p snug-app --locked --offline` 通过。
- 设置持久化回归 Debug/Release 各 5 项通过。真实驱动、显示拓扑、输入和远控链路仍需按硬件验收流程确认。
