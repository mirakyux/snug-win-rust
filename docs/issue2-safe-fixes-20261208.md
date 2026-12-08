# Issue #2 安全修补与验收记录

## 范围与结论

本轮落实应用侧可确认的修补，改善共享显示源的错误反馈、就绪校验和安全清理。Windows 为何分配共享显示源仍未证实，不能据此宣布 Issue #2 已彻底修复。

代码基于 `main` 的 `6a5c80ec8de101fe6ea1db07709f1d03b87a56e6`。本轮选择性移植相关安全逻辑，没有合并整个 `dev` 分支。已有的自动建屏重试预算逻辑保持不变，并扩展共享源回归。

本文的 `target/issue2-code-fix-20261208/` 和 `E:/virtual-machines/` 链接指向本机验收存档，未随 Git 提交；在 GitHub 上阅读时无法直接打开。

## 已有调查证据

报告机的 24 个双目标样本全部共用 `(adapter LUID, source_id)`。这些样本分属三段，不能描述为连续 24 秒。Snug 会拒绝把共享源目标作为独立手机屏接管。

Hyper-V 的 Win10 21H2 实验机使用原版 v1.5.0，成功建屏后采样 180 次。约 180 秒内 source 独立，未复现报告机故障。该实验不证明渲染、推流、长期稳定性或新代码已通过实机验收。

完整对照见[虚拟机调查报告](E:/virtual-machines/snug-issue2-win10-21h2/evidence/vm-issue2-investigation-20261207.md)。报告保留原始附件、快照、事件和二进制身份边界。

## 行为变更

| 场景 | 修补后的行为 |
| --- | --- |
| 虚拟目标与其他目标共享活动显示源 | 返回专用 `SharedSource` 错误；设置页区分自动重试和预算耗尽，保留“重试建屏”入口 |
| 共享源建屏失败 | 沿用自动诊断采集；同一失败过程只自动采集一次；清理前保留 timeout 证据 |
| 驱动 ID 重复但部分路径使用旧 GDI 名 | 先在完整快照内判定 ID 唯一，再排除旧名称，避免名称过滤掩盖重复身份 |
| 设置模式后拓扑再次改变 | 在同一显示快照中复核原实体屏基线、独立非主目标、目标尺寸和 60 Hz，再报告就绪 |
| 虚拟屏刷新率读回缺失 | 按未知的 `0.0` 处理，避免默认 60 Hz 造成误判 |
| 可能承载主桌面的连接器待撤屏 | 直接检查活动 CCD；身份不明或查询失败时保留目标，避免依赖可能折叠克隆目标的 GDI 枚举 |
| 启动残留目标暂时无法安全清理 | 保留原 owner，条件满足后每 5 秒重试；编号复用时不接管新凭据 |
| 预留阶段撞上隐藏的其他所有者 ID | 仅在本次尚未发送 Create 时，用本次新 token 释放空预留；收到 `Confirmed` 或 `NotOwned` 才销账并允许换号 |

共享源分类要求唯一、可用且身份已验证的活动虚拟目标，并确认另一个原生 target 共用显示源。不同 adapter 上相同的 source ID、inactive 替代路径、重复 ID 或同一 target 的重复路径均不构成该判定。

诊断 JSON 新增 `candidate_topology`。其中的路径索引指向同一次保存的 ALL 快照，包含候选路径、活动候选和共享源对端，便于追溯判定依据。

## 改动文件

| 文件 | 目的 |
| --- | --- |
| [display.rs](../crates/snug-win/src/display.rs) | 身份唯一性、最终拓扑校验、错误分类、撤屏保护调用和启动清理重试 |
| [display/primary.rs](../crates/snug-win/src/display/primary.rs) | 基于活动 CCD 的主桌面撤屏保护 |
| [display_diagnostics.rs](../crates/snug-win/src/display_diagnostics.rs) | 共享源纯判定与同快照诊断证据 |
| [controller.rs](../crates/snug-app/src/controller.rs) | 授权与主屏恢复条件满足后的启动清理调度 |
| [settings.rs](../crates/snug-app/src/settings.rs) | 共享源提示和手动重试入口的界面回归 |
| [ui.rs](../crates/snug-app/src/ui.rs) | 共享源错误触发现有自动诊断 |
| [services.rs](../crates/snug-core/src/desk/services.rs) | 新增错误类型和默认说明 |
| [test_support.rs](../crates/snug-core/src/desk/test_support.rs) | 允许测试注入具体上线后错误 |
| [engine.rs](../crates/snug-core/src/desk/engine.rs) | 扩展共享源错误的重试预算与手动恢复回归，生产逻辑未改 |

## 验证结果

| 检查 | 结果与证据 |
| --- | --- |
| 最新显示模块定向测试 | 132 项通过；[display-tests.log](../target/issue2-code-fix-20261208/display-tests.log) |
| 最新代码完整 Debug 测试 | 1,042 项通过、4 项忽略，rustc 零警告；[debug-tests-final.log](../target/issue2-code-fix-20261208/debug-tests-final.log) |
| 完整 Release 测试 | 1,042 项通过、4 项忽略，rustc 零警告；[release-tests.log](../target/issue2-code-fix-20261208/release-tests.log) |
| 驱动包一致性测试 | 9 项通过；[driver-package-tests.log](../target/issue2-code-fix-20261208/driver-package-tests.log) |
| Clippy 正确性与可疑用法门禁 | 通过；仍有非阻断的风格建议；[clippy.log](../target/issue2-code-fix-20261208/clippy.log) |
| Release 应用构建 | 通过，rustc 零警告；[release-build.log](../target/issue2-code-fix-20261208/release-build.log) |
| 格式与 diff 检查 | 9 个源码文件均可由 rustfmt 解析，`git diff --check` 通过；8 个文件与 HEAD 均有整文件格式差异，未整仓重排；[格式对照](../target/issue2-code-fix-20261208/format/summary.json) |

两种 profile 的 4 项忽略测试相同，分别要求交互桌面、管理员令牌、ETW 会话权限或本地独立 Snug 副屏。本轮未运行这些环境测试。内部子进程单测的输出未重复计入总数。

主要命令均使用当前锁文件和离线依赖：

```powershell
cargo test --workspace --locked --offline
cargo test --workspace --release --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D clippy::correctness -D clippy::suspicious
pwsh -NoProfile -File scripts/tests/driver-package-consistency.tests.ps1
cargo build --release -p snug-app --locked --offline
```

已保留[本地测试版 EXE](../target/issue2-code-fix-20261208/snug-issue2-test.exe)和[SHA-256 校验和](../target/issue2-code-fix-20261208/checksums.txt)。EXE 大小为 7,239,680 字节，资源版本仍为 `1.5.0`，应使用文件哈希区分官方原版与本候选。文件仅完成构建，尚未启动或安装。

完整命令结果、源码哈希与测试版身份见[机器可读验收记录](../target/issue2-code-fix-20261208/verification.json)。[源码补丁](../target/issue2-code-fix-20261208/source-changes.patch)便于独立审查，包含上述 9 个源码文件的改动。

回归覆盖目标丢失、共享源、尺寸改变、30 Hz 或未知刷新率、原主屏改变和短暂枚举缺口。清理回归覆盖隐藏的 foreign ID、主屏阻断、原 owner 重试和编号复用。错误流程回归覆盖自动诊断去重、预算耗尽后延迟清理不得重启建屏，以及手动重试清除错误。

## 保留的限制

主桌面检查与驱动释放之间不是原子操作，设备并发变化仍可能形成竞争。单元测试和源码审查只能验证相应逻辑，不能替代报告机上的受控复测。

本轮未改驱动 ABI，未忽略 `Size=0` 诊断，未恢复无 token 的 attach 或全局 Extend，也未直接应用 inactive 或 unavailable 的 ALL_PATHS 候选。

新代码尚未安装到报告机或虚拟机。原版实验应用和驱动保持原样；本轮未操作实际显示器或虚拟机，未发布安装包。

## 共享源主动恢复评估

用户继续询问能否处理“Windows 沿用复制拓扑”的猜测。本轮重新核对报告机的原始 `first_never_online` ALL 快照，并对照微软 CCD 文档；没有新增自动拆分代码。

该快照的 4 条 available 路径分别为：

| ALL 路径索引 | 目标 | source ID | 活动状态 |
| --- | --- | --- | --- |
| 0 | BOE0900 内屏，target 265988 | 0 | active |
| 1 | CHY0000 虚拟屏，target 872415488 | 0 | active |
| 481 | 同一 BOE0900 内屏 | 1 | inactive |
| 482 | 同一 BOE0900 内屏 | 2 | inactive |

这 4 条路径的 adapter 均为 `(high=0, low=80370)`。额外两条可用路径属于内屏，不能当成虚拟屏的独立候选。原生虚拟 adapter 上的 source 1–15 路径则全部 unavailable。该快照没有提供虚拟目标可用的独立 source 路径；这不等于证明系统永远不能建立扩展拓扑。

微软将 [`sourceInfo.id`](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-displayconfig_path_source_info) 定义为 adapter 上的 source 标识，没有定义用 INVALID 请求自动分配 source 的语义。无效的 mode index 表示未提供模式；不能把它解释为要求创建独立显示源，也不能通过复制 source mode record 获得新的 source。

[`SetDisplayConfig`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setdisplayconfig) 的 `SDC_TOPOLOGY_SUPPLIED` 使用所给路径查询持久数据库模式；`SDC_ALLOW_CHANGES` 允许系统改变指定的 source 和 mode 细节。这些标志不能保证只拆分虚拟屏并精确保留现有实体屏布局。同一共享 source 中省略 source mode 还可能让整个共享 source 进入模式选择逻辑。`SDC_VALIDATE` 仅验证当时配置可设置，不锁住后续 APPLY。

因此，本轮没有采用伪造 source ID、把内屏替代路径移给虚拟目标、应用 unavailable 候选或全局 Extend 的方式。若后续快照提供身份明确、可用的独立虚拟路径，才有依据实现保留其他屏幕配置的定向恢复，并记录验证、应用及读回结果。若 Windows 或显卡驱动持续只提供共享源，则还需报告机上的受控模式和驱动对照，现有日志不足以决定具体兼容修复。

这次评估只追加文档；上述测试和测试版对应的 9 个源码文件未再改变，测试版仍未安装或启动。既有修补能改善错误反馈、就绪检查与清理，不能据此认定共享源成因已解决。

## dev 提交范围

按用户要求，以远端 `dev` 的 `6a5c80ec8de101fe6ea1db07709f1d03b87a56e6` 为基线单独提交上述 9 个源码文件和本文。提交前复核全部源码哈希及测试版哈希，与已完成验收的记录一致。构建产物、原始诊断、虚拟机和本机验收日志均保留在本地。

本地另一个 `dev` 工作树中的 `f91d738`、`c5822ec` 两条提交包含其他功能，本次不合并或推送，保留其原状态。
