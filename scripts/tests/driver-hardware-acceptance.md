# Owner 协议驱动真机验收

本工具用于候选驱动的真实管道及桌面验收。默认 `Prepare` 仅构建独立测试程序、运行纯逻辑测试和显示帮助。这些结果不能作为硬件通过证据。工具不会安装驱动、请求提权、启动 Snug 或发送按键。显式 Smoke 会调整测试虚拟屏的缩放并发送旧协议写入请求，核对所有既有显示器及其他 CCD 路径保持原样。Smoke 只允许在原驱动 State 为空时执行，清理始终使用带 owner 的 Release。

## 1. 远控风险与装载前准备

驱动更新、设备重启、卸载或系统重启都可能撤离已有虚拟屏，并清空驱动内存中的 owner。若 UU 等远控依赖该屏，当前连接可能中断。即使 smoke 只增删自己的测试屏，Windows 的拓扑重算仍可能影响远控。应先具备本地控制台或经过验证的独立恢复路径，再由操作者统一执行系统操作。

更新前记录实际 `Root\VirtualDisplayDriver` 实例 ID、当前 OEM INF、版本、活跃桌面、观察到的 WUDFHost 加载模块路径及其磁盘文件 SHA256。保留已有驱动的完整可信安装包，并使用 `pnputil /export-driver <实际 OEM INF> <独立备份目录>` 导出当前包。磁盘文件哈希不等于进程内存哈希；记录必须说明证据口径。

正式的 Snug EXE 使用已验证的自维护驱动包。独立硬件验收要核对待装候选包的签名、证书信任、系统策略和源码身份。`0.4.0.10` 和 `0.4.0.11` 是隔离实验版本。

对于已经存在的根设备，受控的本地候选装载通常包括 `pnputil /add-driver <可信候选 INF> /install`，然后根据实际枚举结果决定是否重启该实例。导入 DriverStore 不等于已加载目标 DLL，也不保证创建缺失的 `Root\VirtualDisplayDriver` 根设备。设备不存在时，应先使用可信安装器或已核验的根枚举安装工具；本脚本不创建设备。

回滚应使用导出的原包及原实例记录：先重新安装可信原 INF，重新枚举并核验实际版本/模块文件；若 Windows 排名仍选中候选，只有在独立控制路径下才处理明确记录的候选 OEM INF，再安装原包。不要批量删除显示驱动，不要将其他虚拟显示设备误认成目标设备。原虚拟屏和 owner 状态不会因 INF 回滚自动恢复，需要单独验收原业务恢复。

## 2. 准备测试程序

在仓库根目录执行：

```powershell
./scripts/tests/run-driver-hardware-acceptance.ps1 -Mode Prepare
```

默认输出位于 `target/driver-hardware-acceptance/`。构建只使用本地 `snug-win`、`snug-core` 和仓库原有的 serde_json 依赖，采用 offline 模式；不更改生产 Cargo.toml。`prepared.json` 记录程序及参与准备的源码哈希。源码在构建期间或准备后发生变化时，Preflight/Smoke 会拒绝运行，需要重新 Prepare。Cleanup 保留使用先前已校验程序的能力。

本地纯逻辑测试覆盖：避开应用的 0..3 连接器；同时检查 State 和桌面中的空闲 ID；枚举顺序不敏感；原屏变化或无关新增屏失败；必须收到可信的错误 owner 拒绝；仅驱动 State 或 target timing 一致不能冒充 desktop/CCD source 收敛；拒绝 inactive/unavailable、重复路径及错误 source/target 索引或 identity；保留原生 CCD 错误且不伪造 snapshot；恢复 owner 格式校验。

wrapper 回归默认包含真实但无害的子进程检查。受命名管道沙箱限制时，可显式执行 `./scripts/tests/test-driver-hardware-acceptance.ps1 -SkipNativeProcessChecks`，仅运行进程内签名/归属/进程生命周期模拟及 profile 参数检查；该命令输出明确标识原生部分跳过，不能当作完整 wrapper 或 Prepare 通过。

## 3. 只读预检

从已经以管理员身份运行的终端执行：

```powershell
./scripts/tests/run-driver-hardware-acceptance.ps1 -Mode Preflight
```

该步骤记录设备与加载模块文件，查询 V2 State 和随机 owner 的只读 SnugCheck，并比较前后桌面。旧协议、不支持 SnugCheck、无唯一主屏、重复虚拟 ID、无法读取原屏 DPI 或桌面不稳定均会导致预检失败。预检不预留连接器、不创建屏幕、不启动权限 broker。只有 Smoke 会验证带归属保护的缩放操作。

## 4. 显式执行真实 smoke

仅在独立控制路径和签名候选装载均已核验后执行。`ExpectedDriverSha256` 必须来自独立核验的已安装候选 DLL；若做了 Authenticode 签名，应使用签名后的文件哈希，而非原未签名 ZIP 内 DLL 哈希。

```powershell
./scripts/tests/run-driver-hardware-acceptance.ps1 `
  -Mode Smoke -Execute `
  -ExpectedDriverVersion '0.4.0.15' `
  -ExpectedDriverSha256 '<签名后候选 DLL 的实际 64 位十六进制 SHA256>'
```

运行前必须恰有一台健康的目标根设备，版本匹配，且所有已观察到的 VirtualDisplayDriver.dll 加载模块文件均匹配指定哈希并报告 Authenticode `Valid`；缺失或非 Valid 的签名状态均拒绝。默认使用新的 run 目录；可用 `-RunDirectory` 指定不存在的新目录。

测试过程：

1. 只选 State、活跃桌面与 CCD 路径均未使用的单个高位 ID（4..15），不会占用应用常用的 0..3；CCD 读取失败时拒绝选 ID。
2. 将随机 owner、错误 owner、ID、初始 State 和所有活跃屏幕快照写入 `owner-journal.json`，并同步文件后才发送 Reserve。
3. Reserve 必须确认，且不得改变拓扑。空预留的 SnugCheck 必须返回 NotFound。Create 后再要求 SnugCheck 确认所有权，并等待竖屏 `1080×1920@60` 在驱动 State、真实桌面、CCD source 尺寸和 target active/刷新率连续两次同时匹配。
4. 读取测试屏当前 DPI，用错误 owner 请求与当前值不同的缩放比例。驱动必须明确返回 `NotFound`。随后两次采样均须确认原 owner 有效，所有屏幕的 DPI、模式和路径与请求前一致。
5. 用正确 owner 将测试屏改为 200%。如果初始已是 200%，先调至 100% 再调回 200%。每次都要在独占同一 CCD source 的测试屏上连续两次读回目标值，且竖屏模式不变。读取失败时不会用默认的 100% 代替实测值。
6. 在仅有本轮测试屏的条件下，依次发送旧 Notify（替换、遗漏、相同配置）、Remove、RemoveAll 及无 owner 的 SnugUpdate。每次通过同一连接上的 State 回复确认请求已处理，检查原模式、凭据与所有原屏不变。SnugUpdate 还必须明确返回 NotFound。原 State 非空时提前拒绝，不发送 Reserve。
7. 错误 owner 的 Check、Replace、Release 必须被明确拒绝，原 owner 和竖屏 `1080×1920` 模式必须保持。超时、结果未知或其他错误均不能证明驱动拒绝了请求。
8. 正确 owner Replace 只发布横屏 `1920×1080@60`，等待驱动、真实桌面与 CCD source/target 连续两次收敛。
9. 始终按同一 owner Release，确认归属已失效、测试屏在 State、桌面和 CCD 路径中均消失。CCD 不可用不能判清理成功。每次观测都核对原有显示器、模式、刷新率、DPI、位置、主屏、工作区，以及其他 CCD 路径、模式、旋转和缩放不变，也拒绝额外的无 ID CCD 残影。

验收程序通过 `SnugBeginDpiScale` 让驱动锁定归属和目标，在交互桌面进程中核对独立 source，写入并读回 DPI，最后用 `SnugEndDpiScale` 解除锁定。不会用 GDI、SetDisplayConfig 或按键推动模式收敛。发现其他屏变化后停止后续测试，只尝试按 owner 清理测试屏。未知的 Create/Replace/DPI 结果不会自动重放。Release 是单 owner 的幂等恢复操作。

每次模式等待最多 15 秒；整个 smoke 子进程最多 180 秒。正常失败会清理，wrapper 还会在非零退出或超时且 journal 存在时运行一次独立 Cleanup。cleanup 子进程最多 60 秒。系统卡死、断电、整个终端被杀或进程创建失败时仍可能需要人工按 journal 恢复。

### 4.1 竖屏到横屏专项（需真实签名候选）

在上述装载/独立控制条件满足后，另开一轮全新目录执行：

```powershell
./scripts/tests/run-driver-hardware-acceptance.ps1 `
  -Mode Smoke -Execute -PortraitLandscape `
  -ExpectedDriverVersion '0.4.0.15' `
  -ExpectedDriverSha256 '<独立核验的签名后候选 DLL SHA256>'
```

默认 Smoke 已执行 portrait→landscape；`-PortraitLandscape` 额外启用严格的至少 5 秒采样保持，且只允许与 `-Mode Smoke` 一起使用，其余模式在任何准备/设备查询前拒绝。profile 先 Create `1080×1920@60`，仍执行旧协议与错误 owner 隔离检查，再以同一 owner Replace 为 `1920×1080@60`。必须在 15 秒内连续两个间隔约 500ms 的观察点同时满足 driver State、desktop bounds、CCD source 为 `1920×1080`，target active 为 `1920×1080` 且刷新率约 60Hz、identity rotation、单条 active/available 虚拟路径和有效 mode identity。之后至少 5 秒内每约 500ms 重新核对 owner、原有屏幕、desktop 与 CCD source/target；任一点失配即失败。此为采样保持，不能证明两个观察点之间完全没有瞬变。

`mode-hold-planned`、逐次 `mode-hold` 和 `mode-hold-passed`（包含实测 elapsedMs）记录保持过程；owner 或 normalized snapshot 读取失败另记 `mode-hold-owner-failed` / `mode-hold-snapshot-failed`。CCD 查询失败保留 native error 和 null snapshot，并使收敛/保持判定失败。最终仍走原 owner Release，失败不执行 GDI/CCD native 回退。

### 4.2 两侧证据关联

每条 `events.jsonl` 事件包含 processId、进程内 eventSequence；观测事件另有独立的 `ccd` envelope（`snug-ccd-read-v1`）及 `observation.driverStateReadAtMs/desktopCapturedAtMs`，同一次 CCD 采集用于证据、归属外路径保护和收敛判定。注记事件的 observation 为 null。CCD envelope 包含：query flags、读取起止 Unix 毫秒、耗时微秒、win32Error、完整 snapshot 与 V4 fingerprint。snapshot 包含 raw PATH/MODE bytes、mode 索引与 source/target timing、path/source/target flags/status、availability 和每条 target 元数据查询返回码。CCD/元数据/driver/desktop 先后读取，均不能证明原子性、持续新鲜或可用作写入授权。时间戳与 raw CCD 输出不加入原屏 normalized baseline 比较；baseline 保留被引用 mode 的记录指纹、描述与路径语义信息，忽略有效 mode 索引重排。Preflight 与 Reserve 均用不含采样时间的 same_topology 比较，避免把时间变化误判为拓扑变化。

另保留该时间窗口实际加载候选的驱动日志：`ipc_received/ipc_monitor/ipc_result/ipc_reply`、`monitor_create_*`、`monitor_departure_*`、`monitor_arrival_*`、`commit_begin/commit_path/commit_target_signal`。字段包含驱动进程/epoch/sequence/时钟、connector 与 monitor generation；Arrival 的 `os_adapter_luid_high/low`、`os_target_id` 用于连接 CCD adapter/target identity。驱动 request seq 不等于 harness eventSequence；结合阶段、模式、connector/generation、OS identity 和时间窗关联，不能只凭相同数字认定同一请求。`configured_by_request` 仅说明创建来源，同步线程 request scope 不能证明异步 commit 的因果关系。驱动 commit 的 path active flag 是 IddCx 的 2，与 CCD 的 1 不同。

`IDDCX_PATH` 不含 desktop source 尺寸/rotation/scaling；commit 只记录有界的最多 16 条路径和 active target signal，不能用 target timing 代替 source 成功。未拿到驱动日志时应记录“未知”，不能认定未触发回调；诊断日志也不能替代已装载 DLL 的签名/版本/哈希核验。日志不增加 monitor mutation 锁、不改变回调结果，不记录 owner token 或完整 IPC payload。需要单独保存驱动日志，wrapper 不自动采集它。

独立只读工具可在不连接驱动管道时执行 `cargo run --locked --offline -p snug-win --example ccd-snapshot -- --json`；失败仍输出 numeric Win32 error 并非零退出。它是单次顺序观测，不能代替 profile 的实机完整结果。

## 5. 独立清理与证据标准

保留失败 run 目录；不要手工换 token 或删除 journal。若需要恢复：

```powershell
./scripts/tests/run-driver-hardware-acceptance.ps1 `
  -Mode Cleanup -RunDirectory '<原 run 目录的实际绝对路径>'
```

也可直接运行准备后的独立程序（路径有空格时使用 PowerShell 调用运算符 `&`）：

```powershell
& './target/driver-hardware-acceptance/cargo/debug/snug-driver-hardware-acceptance.exe' `
  cleanup '<原 run 目录的实际绝对路径>'
```

Cleanup 只读取原 journal 的 owner/ID，不会 RemoveAll，也不会清理其他 owner 的屏。如果 owner 已被外部修改而同 ID 被他人复用，原 owner 的 Release 无权删除它；工具将保留失败证据，不扩大清理范围。

完整通过必须同时保留：

- Prepare 的构建/单测记录和 `prepared.json`；
- `inventory-before.json` / `inventory-after.json`，包含实际 PnP 版本、OEM INF、加载模块文件路径/哈希及签名状态；
- 原始 `owner-journal.json`、逐阶段 `events.jsonl`、stdout/stderr，以及同时间窗的候选驱动日志；
- `events.jsonl` 中的 `wrong-owner-dpi-rejected`、两次 `wrong-owner-dpi-no-effect`、每一档的 `owned-dpi-sample` 及 `owned-dpi-converged`。最后一次读回必须为 200%。Smoke 允许对测试屏执行 Windows DPI 写入，结果中记录 `noNativeDisplayWrites: false` 和 `ownerScopedDpiTargetPercent: 200`。
- `result.json` 中 `passed: true` 且 `cleanupPassed: true`，包括成功的新建、两种模式 desktop/CCD source/target 实际收敛、错误 owner 拒绝及最终释放；journal/result 的 `modeSequence` 为 `portrait-to-landscape`；`portraitLandscape` 表示是否选择专项 flag（默认 false 并不表示默认几何未转换），result 的 `sampledHoldRequired` 同步表示是否要求保持。专项还要求 `portraitLandscape: true`、`sampledHoldRequired: true`、`ccdSourceAndTargetRequired: true`、`modeHoldSeconds: 5` 与实测 hold 事件；
- 原有屏幕在所有观察点均未改变，并且操作后实际远控链路仍可用的独立观察。

这是一轮有界 smoke。它不能替代长时资源、睡眠唤醒、重启、并发多客户端、真实 UU 操作及复杂显卡组合测试，也不能证明读取快照之间没有短暂显示扰动。
