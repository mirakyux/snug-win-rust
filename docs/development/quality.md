# 代码质量门禁

按[开发指南](README.md#命令行)配置 Windows 构建环境，确认已安装 Clippy。以下命令在仓库根目录运行。依赖缓存齐全时，可给 Cargo 命令加 `--offline`。

## 日常开发与合入检查

[CI](../../.github/workflows/ci.yml) 在推送到 `main`、向 `main` 提交拉取请求或手动触发时运行。日常验证无需准备驱动归档，最后一步生成的 `target/release/snug.exe` 不含驱动安装包。

```powershell
pwsh -File scripts/tests/driver-package-consistency.tests.ps1
pwsh -File scripts/tests/application-version.tests.ps1
pwsh -File scripts/tests/test-driver-install-archive.ps1
pwsh -File scripts/tests/run-settings-persistence-regressions.ps1

cargo test --workspace --locked
cargo clippy --workspace --all-targets --locked -- -D clippy::correctness -D clippy::suspicious
cargo test --workspace --release --locked
cargo build --release -p snug-app --locked
```

四个脚本分别检查驱动包一致性、版本规则、Windows PowerShell 5.1 解包兼容性和设置保存。设置回归会从应用源码提取生产方法，在隔离目录分别编译 Debug 和 Release 测试。

- Debug 和 Release 测试都应通过。编译与测试要求 `rustc` 零警告。仅供测试使用的代码放到 `#[cfg(test)]` 下，避免用 `allow` 掩盖错误调用。
- Clippy 的 `correctness` 和 `suspicious` 两类警告会使检查失败。风格建议按实际可读性处理，例如 Win32 结构的逐字段初始化可保留。
- 仓库部分旧文件存在格式差异。对改动文件运行 `rustfmt --check --edition 2024 <文件路径>`，避免把无关的整仓格式化混入功能改动。

GUI 清单使用 `asInvoker`。若旧测试缓存仍报 Windows 错误 740，可像 CI 一样在测试进程临时设置 `__COMPAT_LAYER=RunAsInvoker`。这项兼容设置不会提升权限。

## 带驱动的发行检查

先按[发布指南](release.md#本地构建)准备并验证驱动归档。[Release 工作流](../../.github/workflows/release.yml)对启用 `snug-app/bundled-driver` 的应用执行以下检查。

```powershell
pwsh -File scripts/tests/application-version.tests.ps1
cargo test --workspace --locked --features snug-app/bundled-driver
cargo clippy --workspace --all-targets --locked --features snug-app/bundled-driver -- -D clippy::correctness -D clippy::suspicious
cargo test --workspace --release --locked --features snug-app/bundled-driver
```

工作流还会在管理员令牌下单独运行暂存目录 ACL 测试。构建和打包后，按[发布与核验](release.md#发布与核验)检查实际交付文件，并用同一份 EXE 做[真机验收](end-to-end.md)。

## 权限边界与更新事务测试

普通权限测试使用隔离的命名管道和临时目录，不会安装驱动或替换当前程序。

| 测试 | 核对内容 |
| --- | --- |
| 命名管道 | 对端身份、帧大小限制、超时与往返通信 |
| 暂存目录权限 | 应用生产 DACL，读取继承结果，验证普通令牌无法创建、覆盖文件或重设权限 |
| 更新事务 | 在独占目录中执行实际 PowerShell 模板，覆盖替换成功、哈希不符、文件锁定、启动失败回滚和父进程超时。启动目标为系统 `where.exe` 的副本 |

应用内更新由普通权限进程执行。受保护安装目录需手动替换 EXE。管理员驱动安装单独使用 System32 中的受限目录。

### 默认跳过的测试

Release 工作流要求在**管理员终端**执行以下测试。它只在 System32 创建并清理本次独占的子目录，检查原子创建和新文件的 ACL 继承。

```powershell
cargo test --locked -p snug-win --lib system_paths::tests::elevated_atomic_staging_inherits_production_acl -- --ignored --exact
```

其他默认跳过的测试各有环境要求。资源管理器自动化需要普通权限的交互桌面，虚拟主屏验证需要已扩展的 Snug 副屏，UU 捕获跟踪需要 ETW 实时会话权限。

### 只读能力探测

在普通权限终端运行以下示例可验证当前显示配置，并测试能否直接打开驱动管道。它使用 `SDC_VALIDATE`，不会应用显示配置或发送驱动命令。

```powershell
cargo run --locked -p snug-win --example standard-capabilities
```

2026-11-20 的测试机上，CCD 配置验证返回 0，直接打开管道返回错误 5（拒绝访问）。这解释了项目保留受限管理员 VDD 代理的原因。其他机器的权限以本机探测结果为准。

[代码目录与职责](README.md#代码目录与职责) · [驱动真机验收](../../scripts/tests/driver-hardware-acceptance.md) · [开发指南](README.md)
