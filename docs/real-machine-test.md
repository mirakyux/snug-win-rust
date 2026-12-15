# 真机联调步骤（Rust 版 vs 已装的 C# 正式版）

这台机器上同时装着 C# 正式版 `C:\Program Files\SnugWin` 和 Rust 版重写（现在两边都是 1.3 功能面）。
两边是**同一个产品**，会抢同几样东西：

- 数据目录 `%LOCALAPPDATA%\SnugWin`（`config.json`、`phone-screen.json` / `screen-<id>.json`、
  `zoom.json`、`left-behind.json`、`owned-displays.json`、`logs\`）
- 单实例锁 `%LOCALAPPDATA%\SnugWin\snug.lock`
- 虚拟显示器驱动管道 `\\.\pipe\virtualdisplaydriver` 和"虚拟屏"这块显示设备

所以联调时**必须**做两件事：先退掉 C# 版，再给 Rust 版一个独立数据目录。

> 1.3 起两边同机不再互拆屏幕：各自只清理 `owned-displays.json` 里自己登记的虚拟屏
> （`docs/upstream-watch.md` 的"归属记录"一条）。但配置文件和单实例锁仍然共用，
> 所以独立数据目录这件事没变。

## 阶段 0：静态门禁（不启动程序）

```powershell
pwsh -File scripts\preflight.ps1 -Exe target\release-check\release\snug.exe
```

版本、体积、清单、依赖、发行包一次查完。全 PASS 再往下；行为验收照 `docs/acceptance.md` 八组。

## 阶段 A：安全启动（不碰显示配置）

用独立数据目录启动命令行预览，检查托盘、设置窗、单实例与日志。预览不会准备驱动、建屏或恢复上次会话中的窗口。

```powershell
# 1. 独立数据目录，配一份 phone_screen=false 的初始配置
$testData = "$env:USERPROFILE\snug-rs-test"
New-Item -ItemType Directory -Force "$testData\logs" | Out-Null
'{"phoneScreen":false}' | Set-Content "$testData\config.json" -Encoding utf8

# 2. 从普通权限终端启动隔离预览
$env:SNUGWIN_HOME = $testData
.\target\release\snug.exe --preview-desktop-settings
```

要看到的：

- 托盘出现 `snugwin-idle.ico`，提示文字 `SnugWin - 只读预览`
- 桌面设置默认进入「通用」，可以切换「屏幕」「交互」「通用」。关闭再双击托盘图标重开，仍显示只读预览
- 在「通用 → 驱动与日志」能查看虚拟显示组件状态，展开「运行日志」。重试连接、修复驱动和采集诊断均不可用
- `$testData\logs\snug-YYYYMMDD.log` 里有启动行、数据目录行、托盘就绪行
- 关闭设置窗后从托盘点「退出预览」，进程结束，托盘图标消失

退出后核对 `$testData\config.json` 的内容和修改时间，与启动前一致。正式目录 `%LOCALAPPDATA%\SnugWin` 下的配置文件也应保持原状。

## 阶段 B：真接管手机屏（会建虚拟屏，动显示配置）

先从托盘退出 C# 正式版，再在管理员 PowerShell 中运行以下命令。隔离实例继承终端权限。驱动恢复可用后，可在「通用 → 驱动与日志」点「重试连接」。从资源管理器手动启动与 UAC 的验收使用默认数据目录，并按 [验收单](acceptance.md) 执行。

```powershell
$env:SNUGWIN_HOME = "$env:USERPROFILE\snug-rs-test"
# 把 phone_screen 改回 true，或直接在设置窗里开"手机屏"
.\target\release\snug.exe
```

要看到的（按日志顺序）：

1. `desk:` 行出现建屏请求，`虚拟屏驱动管道：就绪`
2. 手机屏阶段 `Preparing` → `Ready`，日志 `手机屏 #N 已就绪（W 宽）`，`display_id` 有值
3. `手机屏界面：铺满资源库，搬到 (x, y) W×H` —— 我们自己的 egui 窗口被 `SetWindowPos` 搬到了虚拟屏上
   （收成底部条时是 `收成底部指示条`，预览窗是 `预览窗：预览（只读），搬到 …`）
4. Windows 显示设置里多出 `Virtual Display` 一块，分辨率符合屏幕设置，刷新率为 60 Hz
5. App 资源库里能列出真实运行中的窗口

退出时检查归位：被搬到手机屏上的窗口回到原屏幕原位，虚拟屏撤掉，`phone-screen.json` 记下状态。

### 退出验收（必须逐项过）

放一个退出请求，让它自己走完收尾（撤托盘、撤屏、归位窗口、存配置）：

```powershell
Set-Content "$env:SNUGWIN_HOME\quit.request" -Value quit -Encoding ascii
```

判 PASS 的四条：

1. **30 秒内进程退出，退出码 0**。卡住不动的，看下面「已知陷阱」第一条。
2. 日志按顺序走完：`收到退出请求文件，开始收尾` → `收尾：开始（撤托盘 + 撤屏 + 归位窗口 + 存配置）`
   → `已撤掉手机屏 #N` 与铺上去的窗口 `… 已放回原位` → `收尾：完成`。
3. `Get-CimInstance -Namespace root\wmi -ClassName WmiMonitorBasicDisplayParams` 的条数
   **回到建屏之前的数量**——虚拟屏真的撤掉了，没留孤儿屏。
4. `Get-Process -Name snug` 为空。

第 2 步停在半路、进程还活着，说明是**收尾阻塞**，不是"慢"，别等，按陷阱清单查。

## 已知陷阱

### 收尾时读窗口标题会自己等自己（已修，`dee0c10`）

`GetWindowTextW` 对**同进程**窗口是同步投递 `WM_GETTEXT` 给对方窗口所属的线程。收尾时
UI 线程阻塞等 desk 线程撤屏，而 desk 线程正在做窗口快照（`EnumWindows` → 逐个读标题），
筛出来的正是我们自己的 egui 窗口 —— 两个线程互等，进程永远退不出去，虚拟屏留在桌面上。
日志现象是停在 `desk: 撤屏前别的屏：…` 之后一行都没有。

现在 `window_title` 改用 `SendMessageTimeoutW(WM_GETTEXT, 150ms)`，读不到返回空串，并且
`probe_window` 直接跳过本进程的窗口。**以后再加"枚举窗口顺便读标题"的代码，不要回头用
`GetWindowTextW` / `GetWindowTextLengthW`。**

### 冒烟测试使用隔离数据目录

应用清单使用 `asInvoker`。从资源管理器手动打开时，程序入口先请求管理员权限。`scripts/smoke-test.ps1` 设置 `SNUGWIN_HOME`，并使用 `ProcessStartInfo(UseShellExecute=$false)` 让隔离实例继承测试脚本的权限。

## 登录自启验收

用当前 Windows 管理员账户手动打开 Snug 并批准 UAC。在「桌面设置 → 通用 → 偏好」开启「登录后以管理员身份启动」。先从托盘退出 Snug，再在管理员 PowerShell 中核对任务并试运行。

```powershell
$sid = [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$task = "SnugWinAutoStart-$sid"
schtasks /Query /TN $task /XML |
    Select-String '<UserId>|<LogonType>|<RunLevel>|<Delay>|<Command>|<Arguments>|<WorkingDirectory>'
schtasks /Run /TN $task
```

核对任务以当前账户的交互式令牌运行，权限为 `HighestAvailable`，登录延迟为 `PT20S`。任务执行 `%WINDIR%\System32\SnugWinAutoStart-<SID>\snug.exe --minimized`，工作目录为副本目录。试运行后，在任务管理器的「详细信息」页确认 Snug 已提升。若日志出现 `已有实例在运行，本次退出`，先退出旧实例再试。

注销并重新登录同一账户，验证登录触发和 20 秒延迟。核对 Snug 在托盘常驻、进程已提升，并记录登录时是否出现 UAC 请求。历史运行记录使用旧任务配置。

## 驱动自动安装与升级验收

使用内嵌驱动的 Snug EXE。在无驱动的测试环境中手动打开 Snug 并批准 UAC，观察启动日志中的驱动安装结果。另在保留旧版驱动且管道已就绪的测试环境中重复执行，确认启动后自动升级。通过设备属性核对绑定版本与内嵌版本，再验证实际建屏。驱动已经是更高版本时，确认启动后版本保持原样。 [真机驱动测试](../scripts/tests/driver-hardware-acceptance.md)

**四个坑（都已在代码里修掉；改脚本或改调用方式前先读一遍）：**

1. `driver\Install-SnugDriver.ps1` 必须 **UTF-8 with BOM**。程序用 `powershell.exe`（5.1）
   拉它，5.1 对没有 BOM 的文件按系统 ANSI 代码页读，中文注释会把语法读崩
   （`ParserError: switch 语句缺少代码块`）。`build-release.ps1` / `preflight.ps1` 都加了
   检查，缺 BOM 直接失败——**用编辑工具改完这个脚本后要重新存成带 BOM 的 UTF-8**。
2. 拉起 `powershell.exe` 时**不要**把父进程的 `PSModulePath` 传下去。父进程若是 PS7，
   5.1 会去 PS7 的模块目录找 `Microsoft.PowerShell.Utility` 并失败，`Get-FileHash` 之类
   cmdlet 全部"不存在"。驱动入口现在把模块路径固定到系统 PowerShell，启动后再用
   `$PSHOME\Modules` 收紧，同时使用受保护暂存目录作为管理员子进程的工作目录。
3. 子进程输出是控制台代码页（简中 936），按 UTF-8 读进日志全是替换符。
   现在用 `-Command` 先把 `[Console]::OutputEncoding` 钉成 UTF-8 再跑脚本。
4. 判断"驱动已装"必须按 HardwareID `virtualdisplaydriver`，不能按显示名——
   UU 的 `GameViewer Virtual Display Adapter` 名字里也有 "Virtual Display"，会被误认成自己。

## 出问题看哪里
- 平台层告警走 `snug_win::set_warn_sink` → 应用日志的 `[Warn]`，不再只进 stderr。
- 建屏/撤屏失败会按 `5 / 15 / 30` 秒重试三次（C# 同）；日志里能看到每次尝试。
- 手机屏最短存活 2.5 秒、断开防抖 1.5 秒 + 静默期 5 秒、重连窗口 15 秒——这些是照抄 C# 的时序，
  联调时如果看到"刚撤又建""建了马上撤"，先对照这几个数，不要先怀疑代码写错。
