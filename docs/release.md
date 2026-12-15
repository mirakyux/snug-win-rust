# Snug 发布指南

## 分支与版本

- `main` 是 GitHub 默认分支，承载可交付代码和发布标签。
- `dev` 用于开发。改动验证后合入 `main`，从合入的提交构建发布资产。

应用版本采用 **年.月.日[+小版本]**，以北京时间的发布日期为准。年用四位，月、日和小版本不补零；每天的小版本从 0 开始，0 省略，同日后续修订依次为 1、2、3，跨日重新从 0 开始。

唯一版本来源是根目录 `Cargo.toml` 的 `[workspace.package] version`。同日修订使用 Cargo 兼容的数值构建元数据写法，公开版本也使用相同的 `+小版本`。

| 场景 | Cargo 版本 | 公开版本 | Git 标签 |
| --- | --- | --- | --- |
| 当天首版，小版本 0 | `2026.12.8` | `2026.12.8` | `v2026.12.8` |
| 当天第 1 次修订 | `2026.12.8+1` | `2026.12.8+1` | `v2026.12.8+1` |
| 当天第 2 次修订 | `2026.12.8+2` | `2026.12.8+2` | `v2026.12.8+2` |
| 次日首版 | `2026.12.9` | `2026.12.9` | `v2026.12.9` |
| 再次跨日首版 | `2026.12.10` | `2026.12.10` | `v2026.12.10` |

界面、日志、EXE 的 `FileVersion` / `ProductVersion` 字符串、更新器和更新包名均使用公开版本。Windows 的数值版本固定四段，例如 `2026.12.8+1` 在数值资源中记录为 `2026.12.8.1`。小版本上限为 65,535，以满足 Windows 版本资源限制。Cargo 中显式的 `+0` 会转换为省略修订后缀的公开版本。

应用更新器按年、月、日、小版本依次比较，省略的小版本按 0 计算，`+10` 大于 `+9`。这里的 `+小版本` 参与应用更新排序，Cargo 的依赖版本比较仍遵循其自身规则。历史 `1.x` 版本继续识别，已发布标签和已有测试包保留原编号。Windows 驱动的内部版本独立记录在 [driver/source.lock.json](../driver/source.lock.json)。

旧 `1.x` 客户端会忽略标签中 `+` 后的内容。它可以通过应用内更新升到不带后缀的日期首版；若直接升级到带 `+小版本` 的发布，请从发布页下载并手动替换 EXE。升级后的更新器支持同日修订。

## 本地构建

在 Windows x64 上准备 PowerShell 7、Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。验证应用代码时，从仓库根目录执行下面两条命令。

```powershell
cargo test --workspace --locked
cargo build --release --locked -p snug-app
```

带驱动的构建需要在 `driver/source.lock.json` 登记签名归档的 `releaseArchiveSha256` 和构建时的 `releaseSourceTreeSha256`，并按下节选择签名策略。只更新 IPC 测试用的 `mock.rs` 时，按[驱动源码校验规则](../driver/README.md#源码与版本)同时核对当前源码和签名时的源码。

标准流程的 `driver/release/virtual-desktop-driver-installer-x64.zip` 需要维护者自行准备，仓库不提供这份输入。自签发行可从对应 Release 下载独立驱动归档，核对公开 CER 后，在构建测试机建立证书信任，再运行 `prepare-driver.ps1`。准备好驱动后，执行构建、签名、打包和预检。 [驱动构建说明](../driver/README.md)

```powershell
pwsh -File scripts/prepare-driver.ps1 -ArchivePath driver/release/virtual-desktop-driver-installer-x64.zip
cargo build --release --locked -p snug-app --features bundled-driver --target-dir target/release-check
# 自签发行在此使用项目证书为 EXE 签名，再执行打包。
pwsh -File scripts/build-release.ps1 -Exe target/release-check/release/snug.exe -ReleasesRepo mirakyux/snug-win-rust
pwsh -File scripts/preflight.ps1 -Exe target/release-check/release/snug.exe -ReleasesRepo mirakyux/snug-win-rust
```

生成的 EXE 内嵌虚拟屏驱动、完整性清单和安装脚本。启动时，Snug 按 Windows 实际绑定的驱动判断是否需要安装或升级。

## 驱动签名策略

`driver/source.lock.json` 未设置 `releaseSignaturePolicy` 时，默认使用 `kernel`。该策略通过 `signtool verify /kp` 检查 CAT 签名，并以该 CAT 显式检查 INF、DLL 的目录成员关系。

自签发行必须显式设置 `releaseSignaturePolicy: "self-signed"`，同时将 `releaseSignerThumbprint` 固定为证书的 40 位指纹。该策略要求 CAT 与 DLL 的 Authenticode 状态均为 `Valid`，且签名者与登记指纹一致；随后使用 `/pa` 检查 CAT 签名和 INF、DLL 的目录成员关系。归档、源码、文件哈希和版本仍须全部一致。验证失败不会自动换用另一种策略。

v2026.12.9 沿用 v1.5.0 的项目自签证书，指纹为 `BCCCC3AE6F561ED813B9BAE387CB50C5A5890B31`。自签策略证明归档完整性和签名者身份，**不代表通过 Windows 内核签名策略**；该证书的 `/kp` 校验因不受内核信任而失败。驱动能否安装和加载取决于目标电脑的证书信任及驱动签名策略。

## 发布资产

GitHub Releases 保留正式发布历史，便于用户回滚、核对版本与下载旧版；不要只为缩短列表而删除历史 tag 或资产。`dist/` 则是被 `.gitignore` 忽略的本地构建目录，里面可能积累预览、候选包和旧构建。可按需清理已确认无用的本地测试目录，但不要把它们与公开 Release 混为一谈。

| 文件 | 用途 |
| --- | --- |
| `snug.exe` | 用户直接下载运行的 Windows x64 单文件 |
| `Snug-v<版本>-win-x64-selfcontained.zip` | 应用内更新包，根目录只含同一份 `snug.exe` |
| `checksums.txt` | EXE 和 ZIP 的 SHA-256 |
| `snug.blocks.json` | 最终 EXE 的分块索引，供更新器复用本地内容 |
| `Snug-Self-Signed.cer` | 自签发行使用的公开证书，不含私钥 |
| `snug-virtual-display-<驱动版本>-x64-self-signed.zip` | 自签驱动归档，供重建或独立核验；普通使用只需下载 EXE |

自签发行版需公开说明 EXE 和内嵌驱动所用证书、证书的 SHA-256 和已验证的 Windows 环境，并附上公开 `.cer`。给 EXE 签名后再生成 ZIP 和校验和。Windows 根据证书信任和驱动签名策略决定能否安装驱动。 [Microsoft 测试证书说明](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/installing-test-certificates)

## 发布与核验

维护者先提供 `driver/release/virtual-desktop-driver-installer-x64.zip`，并准备符合所选策略的受信任签名验证环境，再从 `main` 运行 GitHub Actions 的 **Release**。工作流按选定提交检查签名驱动、运行测试、打包并创建草稿。当前仓库未随源码提供归档，托管 runner 也不会自动信任项目自签证书。留空 `tag` 时，工作流使用 `Cargo.toml` 中省略 `+0` 后的公开版本；例如 `2026.12.8+1` 对应 `v2026.12.8+1`。

下载草稿中的 `snug.exe`，验收首次安装、旧驱动升级、实际加载的驱动和 UU 建屏与撤屏。记录测过的 EXE 的 SHA-256，再运行 **Publish verified draft**，提交相同的标签和 EXE 哈希。工作流核对附件与 ZIP 内的文件后公开同一份资产。 [真机验收单](acceptance.md)

自签发行在能验证项目证书、并能调用对应私钥的 Windows 环境中构建和签名。现有 GitHub Actions 工作流不为 EXE 签名，自签发行应在本地完成签名、打包与预检后手动上传。发布说明写明实际测试环境、签名策略和未完成的真机项目；应用回归不能代替首次安装、驱动升级、建屏和撤屏验收。

手动发布也使用上表中的文件名。公开后重新下载 EXE 和更新包并核对哈希。应用内更新会查询最新正式版、检查 ZIP 哈希，然后由普通权限进程替换 EXE。受保护安装目录需要管理员手动更新。 [GitHub Releases](https://github.com/mirakyux/snug-win-rust/releases/latest)
