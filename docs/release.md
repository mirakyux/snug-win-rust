# Snug 发布指南

## 分支与版本

- `main` 是 GitHub 默认分支，承载可交付代码和发布标签。
- `dev` 用于开发。改动验证后合入 `main`，从合入的提交构建发布资产。

应用版本取自根目录 `Cargo.toml` 的 `[workspace.package] version`。EXE 资源、Git 标签 `v<版本>` 和更新包文件名使用这一版本。Windows 驱动的内部版本记录在 [driver/source.lock.json](../driver/source.lock.json)。

## 本地构建

在 Windows x64 上准备 PowerShell 7、Rust MSVC 工具链、Visual Studio C++ Build Tools 和 Windows SDK。验证应用代码时，从仓库根目录执行下面两条命令。

```powershell
cargo test --workspace --locked
cargo build --release --locked -p snug-app
```

带驱动的构建需要与当前源码匹配的签名归档。标准发布流程还要求在 `driver/source.lock.json` 登记归档哈希和对应源码哈希。准备好驱动后，执行构建、打包和预检。 [驱动构建说明](../driver/README.md)

```powershell
pwsh -File scripts/prepare-driver.ps1 -ArchivePath driver/release/virtual-desktop-driver-installer-x64.zip
cargo build --release --locked -p snug-app --features bundled-driver --target-dir target/release-check
pwsh -File scripts/build-release.ps1 -Exe target/release-check/release/snug.exe -ReleasesRepo mirakyux/snug-win-rust
pwsh -File scripts/preflight.ps1 -Exe target/release-check/release/snug.exe -ReleasesRepo mirakyux/snug-win-rust
```

生成的 EXE 内嵌虚拟屏驱动、完整性清单和安装脚本。启动时，Snug 按 Windows 实际绑定的驱动判断是否需要安装或升级。

## 发布资产

| 文件 | 用途 |
| --- | --- |
| `snug.exe` | 用户直接下载运行的 Windows x64 单文件 |
| `Snug-v<版本>-win-x64-selfcontained.zip` | 应用内更新包，根目录只含同一份 `snug.exe` |
| `checksums.txt` | EXE 和 ZIP 的 SHA-256 |
| `snug.blocks.json` | 已签名 EXE 的分块索引，供更新器复用本地内容 |

自签发行版需公开说明 EXE 和内嵌驱动所用证书、证书的 SHA-256 和已验证的 Windows 环境，并附上公开 `.cer`。给 EXE 签名后再生成 ZIP 和校验和。Windows 根据证书信任和驱动签名策略决定能否安装驱动。 [Microsoft 测试证书说明](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/installing-test-certificates)

## 发布与核验

在 GitHub Actions 中从 `main` 运行 **Release**。工作流按选定提交检查签名驱动、运行测试、打包并创建草稿。留空 `tag` 时，工作流使用 `Cargo.toml` 中的版本。

下载草稿中的 `snug.exe`，验收首次安装、旧驱动升级、实际加载的驱动和 UU 建屏与撤屏。记录测过的 EXE 的 SHA-256，再运行 **Publish verified draft**，提交相同的标签和 EXE 哈希。工作流核对附件与 ZIP 内的文件后公开同一份资产。 [真机验收单](acceptance.md)

手动发布也使用上表中的文件名。公开后重新下载 EXE 和更新包并核对哈希。应用内更新会查询最新正式版、检查 ZIP 哈希，然后由普通权限进程替换 EXE。受保护安装目录需要管理员手动更新。 [GitHub Releases](https://github.com/mirakyux/snug-win-rust/releases/latest)
