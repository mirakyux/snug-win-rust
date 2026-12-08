# 五库功能整合记录（2026-12-08）

本轮将 `dev` 的逐屏模式和设置修复整合到 Issue #2 安全修复分支，并补齐主库资源库交互和社区远控兼容功能。目标版本为 **v1.5.1 候选版**。提交到 `dev` 与发布正式版分开进行；本轮不创建正式 Release。

## 对照基线

| 来源 | 提交 | 版本 | 本轮采用 |
| --- | --- | --- | --- |
| [zephyr4123/snug](https://github.com/zephyr4123/snug) | `31a6d1dbfe` | v2.15.0 | 逐屏模式、字号档、窗口归还、资源库置顶/最近激活/稳定顺序、远控比例 |
| [rizetngan/snug-for-windows](https://github.com/rizetngan/snug-for-windows) | `4d133ac340` | v0.2.52 | Windows 设置重开、逐屏行为与字号跟随 |
| [nicocart/snug-win](https://github.com/nicocart/snug-win) | `6d5b6f899c` | v1.9.0 | CrossDesk 1.7.8 显示重枚举和手机输入适配 |
| [skyvense/snug-sunlogin](https://github.com/skyvense/snug-sunlogin) | `be7d7c1e9c` | v2.7.5 | 保留已有向日葵实验会话检测与严格归因 |
| [TangSY/rustdesk-snug](https://github.com/TangSY/rustdesk-snug) | `f06b3b69a2` | v2.13.0 | RustDesk 只读会话和扩展画布协议 |

五个地址是功能跟踪源。本地 Git 配置只有 `origin`，不把跟踪源的代码直接整仓合并。

## 用户可见行为

### 主库功能

- 每块屏幕可切换按设备、触摸或桌面模式；切换先归还该屏窗口，成功后沿用当前虚拟屏。手机和平板分别保存默认字号与应用字号，电脑触摸模式使用平板档。
- 竖屏触摸资源库和未搜索的桌面资源库显示顶部置顶区，通过「管理置顶」集中搜索和勾选应用。触摸横屏保留左侧管理入口。日常应用网格只绘制置顶状态角标，角标不提供点击操作；桌面的日常窗口行不提供逐项置顶按钮。
- 置顶顺序保存到 `PinnedApps`，忽略大小写去重。暂时不可用的置顶项只保留在管理列表中，重新可用后按原顺序显示在置顶区。管理列表的行顺序不随勾选改变。
- 最近使用来自实际前台窗口激活，启动/聚焦请求本身不计入。最近记录只驻留内存。
- 各个打开的资源库独立保留应用和窗口顺序。扫描更新标题、追加新项目并移除已退出项目；重新打开或显式置顶时重新排序。只读预览可打开和搜索置顶管理列表，勾选操作禁用；动作处理也拒绝保存预览中的置顶修改。
- 屏幕分辨率提供 UU、CrossDesk、RustDesk、连连控比例建议，按机型预留远控工具栏并保留当前短边清晰度。

### 社区远控功能

- CrossDesk 1.7.8 新一轮显示枚举从 slot 0 开始时清理旧槽位；单个 DXGI slot 0 更新继续保留其他已知槽位。GUI 连接早于 host 就绪时回滚未归属的显示记录。
- CrossDesk 输入识别 Android 按钮落点、iOS 无按下的手指移动、虚拟鼠标及长按/滑动截止时间；真实本地输入、非目标屏输入和 Snug 自己回放的输入保持直通。
- 远控断线、中断、更换 host 或输入 provider 时复位手势、惯性和按住的按钮，使旧队列失效。CrossDesk 独占路由要求当前明确活动的采样，不使用断线宽限维持输入。
- 新增默认关闭的 RustDesk 检测：普通 RustDesk 1.5.3 使用只读 `VideoConnCount`；无法查询时仅接受唯一、同 Windows 会话并可归属进程周期的 server 日志。
- TangSY 扩展 `SnugViewport` 可读取真实控制端画布，核验管道服务进程及请求前后身份，限制超时并取消未完成 I/O。普通 RustDesk 不生成虚假画布。
- RustDesk 后台采样避免阻塞显示/输入循环；未知状态有新鲜度上限，明确空闲立即中断输入，切换开关会拒收旧采样。
- `snug.exe --check-remote rustdesk` 和 `--dump-remote rustdesk` 提供版本、会话和画布诊断；历史诊断只提取允许的 Snug 事件，不输出原始外部日志。

## 保留的产品与安全边界

1. **分辨率必须显式应用。** 比例选择和「使用当前 RustDesk 画布」仅填写草稿。原有明确像素不会因升级、远控采样或页面导航自动改变。主库选择比例后立即更新屏幕的行为不照搬。
2. Sunlogin 维持实验功能；日志增长单独不足以证明新连接。macOS Dock 等系统特有功能不映射到 Windows。
3. Issue #2 的共享 CCD source 拒收、主桌面撤屏保护、owner token 与有限重试继续保留。不借实体屏路径、不伪造显示 source，也不全局修改用户实体屏布局来绕过失败。
4. 本轮功能回归不证明 Issue #2 的 Windows 拓扑根因已解决，也不代替真实手机、RustDesk/CrossDesk 双端和多屏硬件验收。

## 源码位置

| 范围 | 主要文件 |
| --- | --- |
| 逐屏模式、窗口归还与会话 | `crates/snug-core/src/desk/`、`crates/snug-app/src/controller.rs` |
| 资源库状态与手机/桌面入口 | `crates/snug-app/src/library.rs`、`mobile_library.rs`、`computer_library.rs`、`ui.rs`、`ui/secondary.rs` |
| 配置、比例草稿与应用 | `crates/snug-core/src/config.rs`、`remote_viewport.rs`、`crates/snug-app/src/settings/` |
| CrossDesk 枚举与输入 | `crates/snug-win/src/crossdesk.rs`、`touch.rs`、`touch/crossdesk.rs`、`crates/snug-core/src/touch.rs` |
| RustDesk 身份、采样与诊断 | `crates/snug-win/src/rustdesk/`、`rustdesk.rs`、`crates/snug-app/src/rustdesk_session.rs`、`remote_check.rs` |

## 验证和测试包

### 自动检查

- `cargo test --workspace --locked` 与 Release 测试分别 **1114 项通过、4 项忽略**。合计为 app 205、core 384、win 521、geometry 3、sha256 1；core 子进程输出不重复计数。忽略项需要交互桌面、虚拟副屏或管理员/ETW 权限。
- `cargo clippy --workspace --all-targets --locked -- -D clippy::correctness -D clippy::suspicious` 通过，仍有包括本轮代码在内的风格建议。`cargo build -p snug-app --release --locked` 通过，无 rustc 警告。
- 驱动包一致性 9 项、Windows PowerShell 5.1 解包、配置持久化 Debug/Release 各 5 项、硬件验收包装器 62 项通过。包装器未连接驱动、未写显示拓扑，不作为真实硬件验收证据。
- 最终 EXE 以隔离配置生成浅色、深色、横屏、搜索、运行中与置顶管理共 7 张实际帧缓冲截图；预览进程均正常退出，置顶与显式屏幕模式未改变，未发现错误、panic 或建屏操作。截图逐张核对，无控件重叠或文字截断；操作回归覆盖管理进出、预览只读、日常点击及横竖屏确认状态隔离。
- `git diff --check`、索引空白检查与未解决冲突检查通过。

本地证据保留在 `target/pin-management-final-{debug,release,clippy,build}.log`、`target/upstream-driver-{consistency,archive}.log`、`target/upstream-settings-persistence.log`、`target/upstream-hardware-harness.log` 和 `target/pin-management-preview-final.log`。截图交付副本位于 `dist/pin-management-preview-20261208/`。

### 开发测试产物

| 项目 | 结果 |
| --- | --- |
| ZIP | `dist/Snug-v1.5.1-dev-test-20261208-windows-x64.zip` |
| ZIP 大小 | 3,728,976 字节 |
| ZIP SHA-256 | `7B761E979C0FC19B6B3CF37F7268FB6FBC2B4F3722B383D16F90E265BBCF908B` |
| EXE 版本 | FileVersion / ProductVersion 均为 `1.5.1` |
| EXE 大小 | 7,467,008 字节 |
| EXE SHA-256 | `E75E3211FCD520D7B15FD8A3A20BE722D5942F45B0FD3DCB5D3841C881334B26` |
| EXE 签名 | `NotSigned` |

包内包含 EXE、中文测试说明、LICENSE、CHANGELOG 和 SHA-256 清单。已检查 ZIP 条目，并逐文件比较解压流和原文件哈希。ZIP 校验文件另存为同名 `.zip.sha256`。产物和本地日志不提交到源码仓库。

此包未启用 `bundled-driver`，**不含驱动**，只供已安装兼容 Snug 归属协议驱动的环境测试。`driver/source.lock.json` 的正式 release archive/tree hash 仍为空，且缺少已登记的 `driver/driver-package.json`；正式发布脚本正确拒绝打包，没有绕过该门禁或创建正式 Release。真实手机端、RustDesk/CrossDesk 双端输入和多屏硬件仍待验收，Issue #2 的 Windows 拓扑根因也未由本轮测试证实根治。
