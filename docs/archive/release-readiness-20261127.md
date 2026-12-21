# 当前合入门禁（2026-11-27）

状态：**BLOCKED（不可合入主分支或发版）**

本次诊断续作在 C 盘可写快照中完成，基于原候选 HEAD `722fb09` 及其既有未提交改动；本轮对 E 盘原候选的写入被沙箱拒绝，未回写、未合并、未安装驱动。随后只读比对发现 E 盘的两份验收文档与 harness 模板已有后续变更；续作保留其 CCD-only ID 排除、非 owned CCD 保护和组合采样时间记录，并在 C 盘修正实际 cleanup 的 CCD 门槛及时间戳比较。下列分支背景、进程状态及“历史验证”保留此前记录，不表示在本轮快照重新查询或通过。

当前候选分支为 `codex/snug-rust-main-integration`，基于 `origin/main` 的
`c223cd4`。Rust 本地 HEAD `7706d1e` 是候选合并提交 `e9454e8` 的第二父提交，
`git merge-base --is-ancestor rust HEAD` 通过；候选相对主线包含 346 个文件的 Rust 产品迁移。
Rust 与候选中的 `settings.rs`、`desktop.rs`、`desktop/screens.rs` 文件哈希一致。面板保留
屏幕、交互、通用、分辨率、自启、驱动、更新和日志入口；分辨率预设、自定义宽高及显式点击
“应用分辨率”后才生效的实现仍在候选中。

本机 `C:\Program Files\SnugWin\SnugWin.App.exe` 是旧安装版 `1.2.0.0`；当前 Snug 进程
映像则为候选 `target/release/snug.exe`，FileVersion/ProductVersion 均为 `1.4.0`。
当前 Windows 窗口清单没有返回 Snug 窗口，UU 远程画面显示的是 IDE，因此无法确认用户此前看到的
设置界面由哪个窗口呈现；旧安装版仍存在，可能造成从旧快捷方式启动时看到不同界面。

## 历史验证（原候选此前记录）

- `cargo metadata --offline --no-deps --format-version 1`：三个 crate 均为 `1.4.0`。
- `cargo test --offline --workspace --locked` 与 `cargo test --offline --workspace --release --locked`：此前各 925 项通过、1 项忽略；15 项 CCD 回归均包含在 Debug/Release 全套通过中。
- `cargo clippy --offline --workspace --all-targets --locked -- -D clippy::correctness -D clippy::suspicious`：通过；仍有非阻断风格告警。
- `cargo build --offline --release -p snug-app --locked`：通过；EXE 的 FileVersion 与 ProductVersion 均为 `1.4.0`。
- 本机候选工作树外的 ignored 资源采样记录包含 31 个约每分钟样本，覆盖 30.05 分钟；候选进程一直响应，Private Bytes 约 641.85→641.66 MiB、Working Set 约 272.50→272.48 MiB。这只是资源采样，不包含手机画面、点击或滚动验收。
- `.github/workflows/ci.yml` 配置了 PR、`main` 推送及手动触发的 Windows CI；当前候选尚无 PR，也没有对应的远端 runner 结果。分支推送本身不触发该 workflow。
- Rust 代码中的 owner 隔离、无原生写入回退及失败后保留原 owner/账本已有离线回归；另有 portrait→landscape 模式不收敛时的专项回归。
- 设置持久化回归：5 项通过；驱动包一致性离线回归：8 项通过。
- CCD 只读快照通过一次 `QueryDisplayConfig` 保留 PATH/MODE 原始记录及 source/target mode 索引、rotation/scaling；按索引分别解码 source 桌面尺寸与 target active/total timing、刷新率，并保留 malformed 索引供诊断报告。快照指纹包含这些字段，但仅是快照标识，不是 OS 级 CAS，也不证明拓扑完整、原子或新鲜。转换回归覆盖竖屏 source `1080×1920` 与横屏 target timing `1920×1080` 的差异、有效及 sentinel/out-of-range 索引、物理路径和原始记录保留；示例对 source/target 均报告 identity，且区分 sentinel、越界及错误记录类型。最新 `cargo check --offline --locked -p snug-win --tests --examples` 通过；Debug/Release 的全 workspace 回归（含 15 项 CCD 回归）均通过。Windows SDK x64 UM/UCRT 库路径与 PowerShell 路径通过显式环境配置提供。`ccd-snapshot` 在开发主机此前读到 2 条活动路径、4 条 mode record，均为物理屏，source 分别为 2560×1440 与 3840×2160；这不是失败状态复现，示例尚未在横屏实机运行。只读规划器仍不执行 CCD 写入，故尚无根因结论或收敛证据。

- 当前 E 盘文档另有 Prepare offline unit/build/help “23 passed、1 ignored”的记录，并说明未执行 Smoke/Preflight。本轮仅通过只读比对保留该记录，未在 C 盘复现完整 wrapper Prepare，不将它作为当前快照的构建或实机通过证明。

## 本轮快照的离线验证与限制

- CCD 专项最终重跑 16 项通过，包含原有的 error 122 重取缓冲区/有界重试及不重试其他错误三项回归，另新增状态/可用性序列化和指纹绑定回归。此前一次重跑在链接时 LNK1104，未执行测试；随后发现已取消全套测试遗留的 snug-win 测试进程。CIM 查询失败，改用 Get-Process 核对其精确映像路径与启动时间后，仅终止该遗留测试进程并确认退出，最终重跑通过；未操作驱动或设备进程。
- 合并 E 盘后续保护后的独立验收 harness：28 项通过、1 项真实驱动探测忽略；`cargo check --locked --offline -p snug-win --tests --examples` 通过。均未连接真实驱动。
- wrapper 的 `-SkipNativeProcessChecks` 路径：54 项进程内检查通过，含 profile 限制与 owner/flag 转发；原生子进程部分未通过此命令覆盖。完整 wrapper 回归和 Prepare 在原生输出捕获处遇到沙箱命名管道拒绝；一次扩大权限的重试超时，未获得已启动或通过的结果。直接 Cargo 构建/单测成功不能替代 `prepared.json` 或 Prepare 通过。
- 最新完整 snug-win 测试因 IPC/broker 管道用例失败、长时间等待而终止；没有新的完整工作区/Release 全套通过结果。固定 nightly 调用 rustc 的 OS error 5 原因未证实；另以 stable 与已缓存 log 0.4.35 对实际 diagnostics.rs 运行独立纯辅助测试，4 项通过（路径数组计数、信号位、request scope 恢复、connector generation），不代表驱动所锁依赖/工具链通过。MonitorContextStorage 的两项驱动内测试仍未执行；无新的驱动全量编译、ABI、签名或装载证明。
- 只读快照新增 native flags/status/availability、目标元数据查询返回码和 JSON 证据；fingerprint 使用 V4。CCD 与元数据、桌面、驱动日志均为顺序观测，既不原子，也不构成 owner/path 安全的 native mutation 授权。继续禁止 owned 路径的 CCD/GDI 回退。
- 新增 profile `-Mode Smoke -PortraitLandscape -Execute`：仅在签名候选独立核验并装载后执行。要求 portrait→landscape 后驱动、desktop、CCD source/target 均为 `1920×1080@60`，并完成至少 5 秒、每约 500ms 的 owner/原屏/模式观测；本轮未在实机执行。具体命令与证据字段见 `scripts/tests/driver-hardware-acceptance.md`。

## 当前阻断

1. **横屏 owner 隔离尚未完成实机通过，根因仍未知。** `docs/development/end-to-end.md` 所记录的失配是驱动目标 `1920×1080`、桌面/source 仍为 `1080×1920`、identity rotation；runner 原始产物当前缺失，不能重核正式 CCD hold。静态审查确认 owned 模式路径只做 owner 保护的 VDD 更新和 Windows 模式读回，没有 source-mode 原生写入；模拟器测试只能证明“驱动目标接受但桌面不收敛”时会失败关闭。记录称应用未启动，因此不能归因于应用内方向逻辑；独立 runner 的路径也无法核实。新增只读 PATH/MODE 快照尚未在该实机运行，不能证明真实 CCD/驱动收敛。

   补充静态路径检查：owned `SnugReplace` 的 mode-list 变化会令驱动执行 monitor Departure/Arrival；Arrival 重新生成以请求 mode list 第一项为 preferred timing 的 EDID，`monitor_query_modes` 又枚举当前 mode list。结合实机已观察到 landscape target timing，可排除“候选代码没有发布 landscape target mode”这一简单解释，但不能推出 Windows 应同步改写 desktop source mode。此前 `adapter_commit_modes` 只返回成功且不记录路径信息；单凭这一点不能定因。本轮快照增加了只读 IPC request/result、monitor generation/Departure/Arrival、Arrival 的 OS LUID/target ID 以及有界 commit path/target timing 日志，保留原回调成功返回与锁边界；驱动尚未编译、签名、装载验证。`IDDCX_PATH` 不提供 source desktop、rotation 或 scaling，这些必须与 harness 同时段 CCD/desktop 事件关联。`configured_by_request` 只标识 monitor 创建请求，不证明后续异步 commit 的请求因果。下一次实机在 replacement 前、重到达后和至少 5 秒 hold 中采集两侧日志，才能区分未 commit、仅 target 更新、source 更新后回退等情形；未采到日志不能单独证明没有回调。
2. **手机稳定性和异常恢复没有足够证据。** 30.05 分钟资源采样虽通过，但没有手机画面和每 5 分钟点击/滚动观察。UU 同进程导航、面板跳页/虚拟屏意外消失现场、受控故障恢复、正常退出和重启、强杀残留恢复，以及手机交互长稳均未完成。
3. **正式签名与安装验收待完成。** 11 月 29 日，本机安装诊断版 0.4.0.12 时，Windows 从驱动存储返回同 INF 的历史 oem72.inf。旧包的 DLL、CAT 与内嵌包哈希不同，安装器在设备绑定前停止，实际运行的仍是 0.4.0.1。为诊断版分配新的内部版本 0.4.0.13 后，已从锁定源码编译、用本机已有测试证书签名，14 项 ABI 对照和本机签名及目录成员校验通过。0.4.0.13 尚待以管理员权限安装并核对实际加载 DLL，正式签名归档仍待登记。首次安装、升级、横屏和手机实机验收待完成。

此前严格 `cargo fmt --all -- --check` 报告仓库既有的整体格式基线差异。本轮对 `ccd_plan.rs`、`ccd-snapshot.rs`、harness 模板及五个变动的驱动源文件执行了 focused rustfmt；驱动采用固定 nightly，均通过，`display.rs` 未全文件重排。此前严格 `clippy -D warnings` 有既有非正确性 lint，正确性/可疑性门槛曾通过；本轮未重跑 Clippy，不以该历史结果充当续作通过。

历史验收报告中的通过记录只描述当时封存的阶段产物；对应 `target` 证据目录当前不在工作树中，不能把它们当作本轮可复验的合入证据。用户提供的横屏对照截图显示 `landscape-create-control-r1/start-matrix.ps1` 在第 32 行报告子 runner 退出码 1。截图引用的脚本、manifest、bootstrap JSON 及原始 `result.json`/`events.jsonl` 均不存在；历史文档只能将失败定位在模式收敛/target-hold 前，不能区分子进程退出还是超时，也不能确认底层根因。

在以上三项清除前，只保留主线集成候选提交和离线验证结果，不推进到主分支，不发布安装包。
