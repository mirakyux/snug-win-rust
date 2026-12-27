# Snug 发布指南

日常开发只需跑[代码质量检查](quality.md)。制作可直接交付的 Windows 单文件程序时，先准备签名驱动，再编译应用。自签发行还要在打包前签署 EXE，以便更新包、校验和与用户下载的文件一致。

## 分支与版本

开发在 `dev` 上进行，验证后合入默认分支 `main`。从合入的提交构建正式资产并打标签。

应用版本只在根 [Cargo.toml](../../Cargo.toml) 的 `[workspace.package] version` 设置，格式为 **年.月.日[+小版本]**。按北京时间的发布日期编号，年份四位，月、日和小版本不补零。每天从 0 开始，首版省略后缀。Windows 数值版本固定四段，小版本上限为 65,535。

| 场景 | Cargo 版本 | 发布标签 | Windows 数值版本 |
| --- | --- | --- | --- |
| 当天首版 | `2026.12.8` | `v2026.12.8` | `2026.12.8.0` |
| 当天第 1 次修订 | `2026.12.8+1` | `v2026.12.8+1` | `2026.12.8.1` |
| 当天第 2 次修订 | `2026.12.8+2` | `v2026.12.8+2` | `2026.12.8.2` |
| 次日首版 | `2026.12.9` | `v2026.12.9` | `2026.12.9.0` |

界面、日志、EXE 的 `FileVersion` 和 `ProductVersion` 字符串、更新器和更新包名均使用公开版本。Cargo 中显式的 `+0` 会在公开版本中省略。应用更新器按数值比较修订号，`+10` 大于 `+9`。Cargo 的依赖版本比较仍遵循自身规则。驱动版本独立记录在 [driver/source.lock.json](../../driver/source.lock.json)。

旧 `1.x` 客户端忽略标签中 `+` 后的内容。可先通过应用内更新升到不带后缀的日期首版，或从发布页下载带修订号的 EXE 并手动替换。

## 历史版本保留规则

保留所有已发布的 Git 标签。GitHub Releases 保留最新和上一稳定版、应用与驱动的重要里程碑版本，以及 Issue 排查或回滚仍需使用的版本和附件。

清理已被后续版本取代的 Release 时：

1. 归档原始发布元数据、发布说明、标签指向的提交和全部附件。核对文件清单、大小和发布时的校验和，确认归档可用于恢复。
2. 检查文档和 Issue 中的链接，将源码引用改为对应标签的源码页。仍需提供原始下载的版本继续保留。
3. 只删除 Release，保留标签。核对标签仍指向原提交，并检查最新版和下载链接。

[应用内更新](../../crates/snug-win/src/update.rs)直接下载最新版，不需要逐版安装。跨版本更新说明从 GitHub Releases 汇总，已删除版本的说明不会再显示。历史改动可查阅[更新记录](../../CHANGELOG.md)。

## 本地构建

按[开发指南](README.md#命令行)准备 Windows 构建环境。下列命令从仓库根目录运行。每一步成功后再继续，避免将旧产物打入新包。

### 准备签名驱动

仓库不随源码分发签名驱动归档。可从对应 Release 取得独立驱动 ZIP，或按[驱动构建说明](../../driver/README.md#构建与签名)自行构建并签名。自签发行需先核对同一版本的公开 CER，在能验证项目签名的构建机上操作。

确认 `driver/source.lock.json` 中的 `releaseArchiveSha256`、`releaseSourceTreeSha256` 和[驱动签名策略](#驱动签名策略)与输入一致。只更新 IPC 测试用的 `mock.rs` 时，按[驱动源码校验规则](../../driver/README.md#源码与版本)同时核对当前源码和签名时的源码。

将归档放到以下路径，或将 `-ArchivePath` 改为归档实际位置。

```powershell
pwsh -File scripts/prepare-driver.ps1 -ArchivePath driver/virtual-desktop-driver-installer-x64.zip
```

校验通过后，脚本将归档和 `driver-package.json` 放入 `driver/`。此时可运行[带驱动的发行检查](quality.md#带驱动的发行检查)。

### 编译、签名与打包

```powershell
pwsh -File scripts/compile-release.ps1 --target-dir target/release-check
```

[构建脚本](../../scripts/compile-release.ps1)启用 `bundled-driver`，将驱动归档、清单和安装脚本嵌入应用。更新源默认是 `mirakyux/snug-win-rust`。定制构建需在编译前设置 `SNUG_RELEASES_REPO`，打包和预检时保持相同的仓库坐标。

自签发行时，**先用项目证书签署 `target/release-check/release/snug.exe` 并确认签名有效**，再执行以下命令。仅做本地未签名候选时，可用 `-OutDir` 和 `-DistDir` 指定同一个独立目录。

```powershell
$exe = 'target/release-check/release/snug.exe'
pwsh -File scripts/build-release.ps1 -Exe $exe -OutDir dist
pwsh -File scripts/preflight.ps1 -Exe $exe -DistDir dist
```

[预检](../../scripts/preflight.ps1)核对版本、[体积](size-budget.md)、清单、依赖、内嵌驱动、发行包和更新源。留意汇总中的 `SKIP`，例如缺少 MSVC 或 SDK 工具时，脚本可能跳过依赖或清单检查。

## 驱动签名策略

| `releaseSignaturePolicy` | 验证方式 |
| --- | --- |
| `kernel`（省略字段时的默认值） | 通过 `signtool verify /kp` 校验 CAT 签名，核对 INF 和 DLL 属于该 CAT |
| `self-signed` | `releaseSignerThumbprint` 必须固定为签名证书的 40 位指纹。CAT 与 DLL 的 Authenticode 状态均应为 `Valid` 且签名者匹配。再用 `/pa` 检查 CAT 签名和 INF、DLL 的目录成员关系 |

两种策略都校验归档、源码、文件哈希和版本。核验失败时不会自动切换策略。

当前锁文件采用 `self-signed`，证书指纹为 `BCCCC3AE6F561ED813B9BAE387CB50C5A5890B31`。v2026.12.9 沿用 v1.5.0 的这张项目证书，历史 `/kp` 校验因内核不信任该证书而失败。应用现在会在已获管理员授权的驱动安装路径中核对该指纹并自动导入公开证书；Windows 策略仍可能拒绝自签驱动，因此必须保留真实 Windows 安装验收。[Microsoft 测试证书说明](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/installing-test-certificates)

## 发布资产

[打包脚本](../../scripts/build-release.ps1)生成前四项。自签发行还需准备最后两项，并在发布说明中列出 EXE 和驱动所用证书、证书的 SHA-256、实际验证的 Windows 环境和待验项目。

| 文件 | 用途 |
| --- | --- |
| `snug.exe` | 用户可直接运行的 Windows x64 单文件 |
| `Snug-v<版本>-win-x64-selfcontained.zip` | 应用内更新包，根目录只含同一份 `snug.exe` |
| `checksums.txt` | EXE 和 ZIP 的 SHA-256 |
| `snug.blocks.json` | 最终 EXE 的分块索引，供更新器复用本地内容 |
| `Snug-Self-Signed.cer` | 自签发行使用的公开证书，不含私钥 |
| `snug-virtual-display-<驱动版本>-x64-self-signed.zip` | 自签驱动归档，供重建或独立核验 |

## 发布与核验

**项目自签发行**时，在本地完成签名、打包和预检，手动创建草稿并上传[发布资产](#发布资产)。

使用 [Release 工作流](../../.github/workflows/release.yml)创建草稿时，工作流会从最新公开 Release 下载与 `driver/source.lock.json` 匹配的自签驱动包和证书，再核对归档哈希、文件清单和内嵌签名者指纹。托管 runner 不自动信任项目证书，因此工作流不会把本机信任链当作自签证据，也不签署 EXE；本地发布检查仍会在已信任项目证书的机器上执行完整 `signtool` 校验。从 `main` 手动运行时，留空 `tag` 即按 Cargo 公开版本生成标签。

1. 下载草稿里的 `snug.exe`，按[真机验收单](end-to-end.md)核对首次安装、旧驱动升级、实际加载的驱动、UU 建屏和撤屏。记录验收文件的 SHA-256。
2. 运行 [Publish verified draft](../../.github/workflows/publish.yml)，填写草稿标签 `tag` 和实测文件的 `exe_sha256`。工作流核对 EXE、更新 ZIP、包内 EXE、校验和及已有的分块索引，再直接公开草稿。手动发布时也沿用验收过的文件。
3. 从 [GitHub Releases](https://github.com/mirakyux/snug-win-rust/releases/latest) 重新下载 EXE 和更新包并核对哈希。应用内更新由普通权限进程执行，受保护安装目录需要管理员手动替换。

[驱动说明](../../driver/README.md) · [代码质量门禁](quality.md) · [开发指南](README.md)
