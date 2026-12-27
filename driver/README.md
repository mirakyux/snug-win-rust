# 虚拟显示器驱动

Snug 在仓库内维护 Windows 虚拟显示驱动。正式构建把签名驱动包、校验清单和安装脚本嵌入 Snug EXE。

## 源码与版本

驱动源码位于 [vendor/virtual-display-rs](../vendor/virtual-display-rs/)。来源是上游 [22fcd2e](https://github.com/MolotovCherry/virtual-display-rs/tree/22fcd2e065aac13745cb27dc869848091b9e3a23)，采用 [MIT 许可证](../vendor/virtual-display-rs/LICENSE)。提交、归档哈希和驱动版本见 [source.lock.json](source.lock.json)。

仓库直接维护驱动、IPC、日志和 WDF 绑定，并将它们作为独立的 Cargo 工作区构建，使用固定的 `nightly-2024-07-26`。当前驱动版本为 `0.4.0.15`，日期为 `12/15/2026`。本地签名包的来源和签名者指纹见 `source.lock.json`。用户下载的发布资产使用 Snug 的应用版本。

`sourceTreeSha256` 校验当前完整源码树，`releaseSourceTreeSha256` 记录签名包实际使用的源码树。两个值通常相同。当前仅 `driver-ipc/src/mock.rs` 与签名时不同，这个模块只在 `#[cfg(test)]` 下编译。校验脚本先核对完整源码，再用 `releaseIpcMockSha256` 在内存中还原该文件签名时的摘要，核对原始发布树。其他文件有任何差异都会阻止复用该包。下次从当前源码重新构建并签名时，更新发布归档和源码树摘要，移除 `releaseIpcMockSha256`。

资源管理修复保留 DXGI 设备引用，在完成帧前释放画面表面，管理光标事件与上下文清理，并处理 MMCSS 注册失败时的 swapchain 释放。新增 `SnugUpdate` 原子请求在驱动锁内检查编号、合并并应用指定屏幕，保留其他屏幕；所有修改操作共同串行覆盖 WDF 到达阶段，避免另一客户端提前删除待到达屏幕。旧版 `Notify` 保留全量替换语义。请求、回复和兼容边界见 [原子更新协议](atomic-update.md)。

`0.4.0.4` 修复到达失败后的对象清理与重试、撤离失败时的对象和状态保留，以及竖屏和高分辨率的时序计算。替换物理失败返回 `ApplyFailed`；创建的 `Applied` 表示已接受编号，应用先记录归属再等待桌面上线。应用端对应修复见 [生命周期审计修复记录](../docs/archive/lifecycle-audit-fixes-20261126.md)。

`0.4.0.5` 新增带随机归属凭据的 `SnugReserve`、`SnugCreate`、`SnugReplace`、`SnugRelease`。应用确认预留后保存创建意图，落盘成功才创建；应答丢失后用同一凭据清理，不以编号或相同配置推断归属。空预留 30 秒后失效，已接受创建的归属持续到撤除或外部替换。版本同时修复初始化失败传播与空模式缓冲查询。

`0.4.0.6` 修复交换链持续成功取帧时无法响应停止、清理线程一直等待的问题。每帧完成处理后检查退出信号，保留已有表面释放和交换链删除顺序。

`0.4.0.7` 限制单个管道请求的 JSON 负载为 512 KiB，结束符不计入大小，覆盖当前最大合法监视器配置。多个请求合并读取时逐帧处理，保留未完成的后续帧；超长请求断开该连接，扫描只覆盖新输入。日志初始化后台重试超过五分钟后停止，保留驱动可用，不再将 DriverEntry 的原始驱动对象当作 WDF 设备句柄报告失败；同轮日志成功优先于超时。

`0.4.0.8` 新增只读 `SnugCheck`，在驱动修改锁内确认已接受的显示仍归指定凭据所有。查询不刷新预留、不改变模式或拓扑，也不广播事件。当前应用用它核对 V2 模式调整后的归属，再结合实际桌面模式确认结果。查询不授权后续 Windows 原生写入。分辨率和刷新率由带 owner 的驱动请求修改。

`0.4.0.9` 关闭无凭据旧命令绕过归属保护的入口。`Notify`、`Remove`、`RemoveAll` 和无 owner 的 `SnugUpdate` 在同一修改锁内先检查预留，再调用原生 API。请求触及已拥有或空预留编号时，整批拒绝；拒绝不修改缓存、凭据、租期和 WDF 对象，也不广播事件。全量 `Notify` 不能删除、替换或重试已拥有显示；无凭据 `SnugUpdate` 返回 `NotFound`。旧命令不再事后撤销凭据，也不主动清理过期空预留；过期清理仍由 `SnugReserve` 和 `SnugCreate` 执行。

`0.4.0.10` 和 `0.4.0.11` 是隔离实验候选，未作为生产源码交付。前者单独试验 `IDDCX_ADAPTER_FLAGS_USE_SMALLEST_MODE`，后者仅为 `1280×720@60` 和 `1600×900@60` 生成首选详细时序描述符（DTD）。当前源码不包含该标志，也不采用两模式白名单。实验范围与结果见[权限与硬件验证记录](../docs/archive/permissions-hardware-validation-20261126.md)。

`0.4.0.12` 根据首个请求模式及其首个刷新率生成 EDID 首选 DTD，并检查可表示范围和时钟量化误差。它保留厂商、产品和序列身份，仅调整首选 DTD、必要的最大像素时钟上限和校验和；无法表示时回退到同一序列号的原始 EDID。原有多模式、多刷新率 IPC 校验和模式回调保持不变。

`0.4.0.13` 为带显示路径和模式提交诊断的构建分配了独立版本。实测 Windows 将同版本、同 INF 的新 `0.4.0.12` 包指向此前的 `oem72.inf`。安装器校验了驱动库的 DLL 和 CAT，发现内容不一致后停止绑定。

`0.4.0.14` 将 IPC 请求中的显示器短名写入 EDID 的显示器名称描述符。短名修剪首尾空白后可含 1～13 个可打印 ASCII 字符。名称缺失或无效时，驱动继续使用 `VirtuDisplay+`。

`0.4.0.15` 新增 `SnugBeginDpiScale` 和 `SnugEndDpiScale`。建屏或应用分辨率后，Snug 按 `ScreenFit` 选择缩放比例，手机屏通常为 200%。驱动在当前连接上锁定该屏的归属和 Windows 目标，交互桌面进程只对经过核实的独立显示源设置缩放。屏幕处于复制模式、无法确认身份或 Windows 不提供目标档位时，Snug 跳过写入。只要归属、桌面绑定和分辨率仍然有效，缩放失败不会撤掉屏幕。`0.4.0.9` 至 `0.4.0.14` 继续支持建屏、调整分辨率和撤屏，缩放由 Windows 管理。

未拥有、未预留的旧客户端显示继续支持全量更新、空状态清除与恢复、增量修改和撤屏。已有 owner 时，旧版增量请求仍可独立修改其他未拥有编号。V2 应用通过带 owner 的创建和模式替换发布唯一目标模式，不再依赖查询后按可复用原生标识写入。具体行为和兼容限制见 [原子更新协议](atomic-update.md)。

新建屏幕要求 V2 驱动确认归属预留和创建请求。旧驱动不支持时，Snug 会报错。驱动协议保留 Legacy 的 `Add`，Snug 不会用它或全量 `Notify` 绕过归属检查。创建结果不明时保留原编号和令牌，供后续核实与清理。

应用与权限代理使用 `OwnedReserve`、`OwnedCreate`、`OwnedReplace`、`OwnedRelease`、`VerifyOwner` 和 `OwnedSetDpiScale` 请求名。升级后需重新登记新版权限代理，旧代理在写入驱动前拒绝未知请求。无令牌的旧会话仅能通过 Legacy 修改模式或撤屏，代理分别使用 `LegacyOnlyReplace` 和 `LegacyOnlyRemove`，防止旧代理绕过 V2 保护。Legacy 撤屏后仍待驱动确认的编号归属继续保留，新建跳过这些编号。V2 确认删除或凭据已不再拥有资源后才释放归属。

## 构建与签名

准备 PowerShell 7、Visual Studio C++ x64 工具链、Windows SDK、WDK 和 LLVM。已验证的组合为 SDK `10.0.26100.0`、WDK NuGet `10.0.26100.1` 和 LLVM `18.1.8`，驱动绑定使用 UMDF 2.31 与 IddCx 1.4。可传入 `-WdkRoot` 和 `-LibClang` 指定独立工具目录。

```powershell
pwsh -File scripts/build-driver.ps1 -WdkRoot 'C:\Path\to\WDK' -LibClang 'C:\Path\to\LLVM\bin'
```

脚本在 `target/driver-build/package/` 输出 DLL、INF、CAT 和许可证，并生成 ZIP 与 SHA-256 清单。它验证 DLL 文件和产品版本、INF 日期与版本均符合 `source.lock.json`，并用 WDK 的 C++ 定义与 Rust 绑定对照 14 项布局，记录在 `target/driver-build/abi/verified.txt`。可以用 `-OutDir` 指定构建目录，用 `-Offline` 复用已缓存的 Rust 依赖。

协议与资源回归分别运行：

```powershell
cargo +nightly-2024-07-26 test --offline --manifest-path vendor/virtual-display-rs/Cargo.toml -p driver-ipc --lib
pwsh -File driver/tests/run-atomic-update-tests.ps1 -Offline
pwsh -File driver/tests/run-resource-regressions.ps1
pwsh -File driver/tests/run-lifecycle-regressions.ps1
pwsh -File driver/tests/run-init-regressions.ps1
pwsh -File driver/tests/run-input-regressions.ps1
```

使用已配置且受目标系统信任的代码签名证书时，传入本机证书存储中的 `-SignerThumbprint`。如果证书在计算机存储中，再加 `-MachineSigner`。脚本依次签名 DLL、生成 CAT、签名 CAT，并校验签名以及 CAT 中的 DLL 和 INF 哈希。公开分发需要符合目标系统的 PnP 驱动签名要求。见 [Windows 驱动签名类别](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/signature-categories-and-driver-installation)。

本机沿用项目自签证书时，若证书只出现在受信任的发布者列表，可使用本地工具 `target/snug-driver-toolchain/local-native-signing-reference.ps1` 中的 `Get-SnugNativeTestKeyReference`。它按公开证书匹配 Windows CNG 容器。用 SignTool 的 `/f`、`/csp` 和 `/kc` 签署 DLL，重新生成并签署 CAT。由 `Read-VerifiedDriverPackage` 校验通过后登记归档和源码版本，运行 `scripts/prepare-driver.ps1`，再编译带 `bundled-driver` 的应用并签署 EXE。完整打包流程见[发布说明](../docs/development/release.md)。

## 真机验收

安装入口从 Snug 内嵌包暂存驱动文件，由 Windows 安装。自签发布中，Snug 会在获得管理员授权后先核对并导入固定指纹的公开证书到本机 `Root` 与 `TrustedPublisher`，再调用 Windows 安装驱动。首次安装创建 `Root\VirtualDisplayDriver` 根设备，升级复用已有设备。验收时分别确认证书存储、驱动包入库、设备绑定和实际加载的 DLL。见 [微软驱动安装文档](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/using-the-devcon-tool-to-install-a-driver-package)。

用已签名的包在测试 Windows 上加载驱动。记录实际驱动版本、载入的 DLL 哈希和管道协议。用相同的配置与远控负载对比旧版和补丁版，覆盖竖屏、横屏、分辨率应用、反复建撤屏、睡眠唤醒和 UU 断开。每组记录撤屏后空闲时的资源变化，确认其他显示器保持原有状态。

此前 `0.4.0.8` 的构建记录保留在 `target/owner-check-driver-build-20261126-final/`，离线签名副本保留在 `target/acceptance-complete-20261126/signed-candidate/`。这些旧产物不包含 `0.4.0.9` 的旧协议保护。`0.4.0.10` 和 `0.4.0.11` 仅用于隔离实验。验收时独立核对实际加载版本和签名后 DLL 哈希。

本轮生产生命周期回归在 Debug 和 Release 下各通过 45 项，覆盖无凭据混批拒绝、空预留保护、锁等待后的归属检查，以及未拥有显示的旧协议恢复。测试使用 WDF 替身，不等于真实驱动装载或显示行为验收。此前资源修复的验证记录见[驱动验证记录](../docs/archive/driver-hardening-20261123.md)，此前持续取帧修复见[继续审查记录](../docs/archive/continued-audit-fixes-20261126.md)，归属协议与交互修复见[多轮审查记录](../docs/archive/overnight-audit-fixes-20261126.md)。
