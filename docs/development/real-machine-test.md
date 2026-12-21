# 在 Windows 上联调 Snug

只想看设置或资源库时，运行阶段 A 即可。阶段 B 会创建真实虚拟屏、移动测试窗口。验证登录自启和驱动升级时，另用允许修改系统设置的测试机。

从仓库根目录运行 PowerShell 7。示例使用[发布指南](release.md)生成的 `target\release-check\release\snug.exe`。如果用其他构建目录，下面两次启动都要改为同一个 EXE。全流程的期望结果见[端到端验收](end-to-end.md)。

## 阶段 0 静态门禁（不启动程序）

将 `-DistDir` 指向与该 EXE 配套的发行包目录。核对版本、体积、清单、依赖、驱动和更新包。出现 `SKIP` 时记录缺失的检查和原因。

```powershell
pwsh -File scripts/preflight.ps1 -Exe target/release-check/release/snug.exe -DistDir dist
```

## 阶段 A 只读预览（不碰显示配置）

在普通权限的 PowerShell 窗口运行。每轮使用新目录，首次启动不必改正式配置。

```powershell
$testData = Join-Path $env:TEMP ("snug-preview-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $testData | Out-Null
$env:SNUGWIN_HOME = $testData
$exe = (Resolve-Path -LiteralPath 'target\release-check\release\snug.exe').Path
$preview = Start-Process -FilePath $exe -ArgumentList '--preview-desktop-settings' -PassThru
```

- 托盘提示为「SnugWin - 只读预览」。桌面设置默认进入「通用」。切到「屏幕」「交互」再返回，关窗后双击托盘图标重开，确认仍为只读。
- 展开「通用 → 驱动与日志」和「运行日志」。可以查看组件状态，不能重试连接、修复驱动或采集诊断。
- 在同一终端再次启动相同的预览。第二个进程应退出，日志出现 `已有实例在运行，本次退出`。第一个预览仍可用。
- 从托盘点「退出预览」，确认 `$preview.HasExited` 为 `True`。在 `$testData\logs\snug-YYYYMMDD.log` 核对启动、权限和退出记录。预览不应安装驱动、建屏、恢复旧窗口或写回配置。若使用已有测试数据，对照启动前的配置和还原记录及其修改时间。

退出测试终端即可结束本次环境变量设置。若继续在此终端做正常启动测试，先移除本次设置的变量。

```powershell
Remove-Item Env:\SNUGWIN_HOME
```

## 阶段 B 创建虚拟屏并移入测试窗口

先记录实体屏的主屏标记、布局、分辨率、刷新率和 DPI。通过托盘正常退出其他 Snug 实例，包括已安装的 C# 版。按[驱动安装与升级验收](#驱动自动安装与升级验收)确认驱动可用。

两版可能共用 `%LOCALAPPDATA%\SnugWin`。`SNUGWIN_HOME` 将配置、`snug.lock` 单实例锁、日志、窗口还原记录和 `owned-displays.json` 放在独立目录。它不会隔离系统显示设备和 `\\.\pipe\virtualdisplaydriver` 驱动管道。测试中保留隔离目录，以便异常退出后用同一份归属记录恢复。

在管理员 PowerShell 中运行。隔离实例继承当前权限，启动时跳过登录任务迁移和自动安装驱动。

```powershell
$testData = Join-Path $env:TEMP ("snug-display-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $testData | Out-Null
$env:SNUGWIN_HOME = $testData
$exe = (Resolve-Path -LiteralPath 'target\release-check\release\snug.exe').Path
$app = Start-Process -FilePath $exe -PassThru
$app.Id
$testData
```

1. 确认日志出现 `虚拟屏驱动管道：就绪`。如果连接中断，先核实服务和绑定版本，再点「通用 → 驱动与日志 → 重试连接」。
2. 在「屏幕」启用一块手机屏。要测试远控触发建屏，选「连接时显示」并从手机连入。只测试显示器时可选「始终显示」。
3. 对照 `手机屏 #N 已就绪（W 宽）` 和 `手机屏界面：铺满资源库`。Windows 显示设置应新增一块符合配置的扩展屏，刷新率约 60 Hz。以设备身份和实际模式为准。
4. 记录测试窗口的原位置，再从资源库将它移入手机屏，确认底栏可用。显示模式或 DPI 异常时查看[虚拟屏专项验收](display-acceptance.md)。

### 退出与还原

从托盘点「退出 SnugWin（先还原窗口）」。要验证脚本退出入口，可在启动该隔离实例的终端用下列命令代替托盘操作。

```powershell
Set-Content -LiteralPath (Join-Path $testData 'quit.request') -Value quit -Encoding ascii
if ($app.WaitForExit(30000)) { $app.ExitCode } else { Write-Warning '30 秒内未退出，保留日志与现场' }
```

- 本次进程树应在 30 秒内退出，主进程退出码为 0。
- 使用文件退出时，先出现 `收到退出请求文件，开始收尾`。两种路径都应看到 `收尾：开始` 和 `收尾：完成`。有移入窗口和已建手机屏时，核对 `已放回原位` 和 `已撤掉手机屏`。
- 测试窗口归还原位，本次虚拟屏消失，原有显示器的身份、主屏、布局和模式与测试前一致。WMI 计数只供辅助核对。
- 若超时，记录最后一行日志和仍存活的进程。先保留现场，再按[端到端验收](end-to-end.md)单独测试恢复。

## 登录自启验收

使用允许测试登录任务的管理员账户，先记录原自启状态。退出隔离实例。在不设置 `SNUGWIN_HOME` 的环境下从资源管理器打开 Snug，批准 UAC，在「桌面设置 → 通用 → 偏好」开启「登录后以管理员身份启动」。从托盘退出 Snug，再在管理员 PowerShell 中核对任务。

```powershell
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$task = "SnugWinAutoStart-$sid"
schtasks /Query /TN $task /XML |
    Select-String '<UserId>|<LogonType>|<RunLevel>|<Delay>|<Command>|<Arguments>|<WorkingDirectory>'
```

确认当前账户、交互式登录令牌、`HighestAvailable` 和 `PT20S`。任务应运行 `%WINDIR%\System32\SnugWinAutoStart-<SID>\snug.exe --minimized`，工作目录为副本所在目录。核实命令和账户后可用 `schtasks /Run /TN $task` 试运行。

1. 在任务管理器「详细信息」中核对「已提升」为「是」。若日志显示已有实例，先正常退出旧实例再试。
2. 保存工作后注销并重新登录。约 20 秒后 Snug 应在后台启动并连接现有驱动，不再弹出 UAC。
3. 关闭自启、退出 Snug，再检查任务已移除，重新登录后也不会自动运行。最后恢复测试前的自启设置。
4. 升级场景另测同账户的旧任务。旧任务按普通权限传入 `--minimized` 时，新版应静默退出。手动启动并批准 UAC 后，再核对已启用的任务是否迁移为管理员自启。

## 驱动自动安装与升级验收

使用内嵌驱动的 EXE，从资源管理器正常启动并批准 UAC。分开测试未安装、已绑定旧版且管道可用、已绑定更高版本三种环境。前两种应安装或升级，更高版本应保留。检查日志、设备状态和实际绑定版本，再按阶段 B 核实建屏。完整的安装、回滚和缩放隔离检查见[真机驱动测试](../../scripts/tests/driver-hardware-acceptance.md)。

## 出问题看哪里

| 现象 | 优先检查 |
| --- | --- |
| 退出时停在 `撤屏前别的屏` | 历史问题 `dee0c10` 涉及 UI 线程和桌面线程互等。[窗口枚举](../../crates/snug-win/src/window.rs)会跳过本进程的标题读取，跨进程使用 `GetWindowTextW` 读取缓存。排查时先定位等待线程。 |
| 启动脚本报语法错误、找不到模块或输出乱码 | [安装脚本](../../driver/Install-SnugDriver.ps1)须为带 BOM 的 UTF-8。Windows PowerShell 5.1 应使用系统模块目录、受保护的暂存目录及 UTF-8 输出，检查是否继承了 PowerShell 7 的 `PSModulePath`。 |
| 驱动显示名相似 | 按硬件 ID `virtualdisplaydriver` 核实。UU 的 `GameViewer Virtual Display Adapter` 也包含 Virtual Display。 |
| 建屏重复或停止 | 常规建屏失败按 5、15、30 秒最多自动重试三次。实体屏保护触发时直接停止，核对后手动重试。建屏的最短存活时间为 2.5 秒。 |
| 断开后短暂留屏 | UU 断开防抖为 1.5 秒，Snug 主动改变 UU 界面后有 5 秒静默期，通常等待重连 15 秒。按日志区分各阶段。 |

[冒烟脚本](../../scripts/smoke-test.ps1)使用 `--minimized` 启动并改写测试目录的 `phoneScreen` 字段。它会继承 PowerShell 的权限。使用独立数据目录，核对日志中的实际显示策略。
