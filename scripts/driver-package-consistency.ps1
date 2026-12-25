Set-StrictMode -Version Latest

function Get-DriverPackageConsistencyIssues {
    param(
        [Parameter(Mandatory)][string]$RepositoryRoot,
        [string]$ArchivePath,
        [switch]$CheckProtocolSource,
        [switch]$SourceOnly
    )

    $issues = [System.Collections.Generic.List[string]]::new()
    try {
        $lock = Read-DriverSourceLock -RepositoryRoot $RepositoryRoot
    } catch {
        return @($_.Exception.Message)
    }

    if ($CheckProtocolSource -or -not $SourceOnly) {
        try {
            $sourceRoot = Join-Path $RepositoryRoot 'vendor/virtual-display-rs'
            # 完整打包由 Read-VerifiedDriverPackage 一次核对工作树与签名树。
            if ($SourceOnly) {
                $actualSourceHash = Get-DriverSourceTreeSha256 -SourceRoot $sourceRoot
                if ($actualSourceHash -ine $lock.sourceTreeSha256) {
                    $issues.Add("驱动源码树 SHA-256 与 source.lock.json 不一致：$actualSourceHash")
                }
            }
            foreach ($issue in @(Get-DriverProtocolSourceIssues -SourceRoot $sourceRoot -Lock $lock)) {
                $issues.Add([string]$issue)
            }
        } catch {
            $issues.Add("读取驱动源码失败：$($_.Exception.Message)")
        }
    }

    if (-not $SourceOnly -and $issues.Count -eq 0) {
        try {
            if (-not $ArchivePath) {
                $ArchivePath = Join-Path $RepositoryRoot 'driver/virtual-desktop-driver-installer-x64.zip'
            }
            $expected = Read-VerifiedDriverPackage -Lock $lock -ArchivePath $ArchivePath -SourceRoot $sourceRoot
            $manifestPath = Join-Path (Split-Path -Parent ([IO.Path]::GetFullPath($ArchivePath))) 'driver-package.json'
            if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
                throw "缺少已准备的驱动清单：$manifestPath"
            }
            $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json -AsHashtable
            Assert-DriverPackageManifest -Manifest $manifest -Expected $expected
        } catch {
            $issues.Add($_.Exception.Message)
        }
    }
    return @($issues)
}

function Read-DriverSourceLock {
    param([Parameter(Mandatory)][string]$RepositoryRoot)

    $lockPath = Join-Path $RepositoryRoot 'driver/source.lock.json'
    try {
        $lock = Get-Content -LiteralPath $lockPath -Raw | ConvertFrom-Json -AsHashtable
    } catch {
        throw "读取 driver/source.lock.json 失败：$($_.Exception.Message)"
    }

    if ($lock.driverVersion -notmatch '^\d+\.\d+\.\d+\.\d+$') {
        throw 'source.lock.json 缺少有效的四段 driverVersion'
    }
    $parsedDate = [datetime]::MinValue
    if (-not [datetime]::TryParseExact([string]$lock.driverDate, 'MM/dd/yyyy',
            [Globalization.CultureInfo]::InvariantCulture, [Globalization.DateTimeStyles]::None,
            [ref]$parsedDate)) {
        throw 'source.lock.json 缺少有效的 driverDate (MM/dd/yyyy)'
    }
    if ($lock.sourceArchiveSha256 -notmatch '^[0-9A-Fa-f]{64}$' -or
        $lock.sourceTreeSha256 -notmatch '^[0-9A-Fa-f]{64}$') {
        throw 'source.lock.json 缺少有效的上游归档或 Snug 驱动源码树 SHA-256'
    }
    if ($lock.requiredProtocolCapabilities -isnot [array] -or $lock.requiredProtocolCapabilities.Count -eq 0) {
        throw 'source.lock.json 没有声明最低协议能力'
    }
    $minimumVersion = $null
    $driverVersion = $null
    if (-not [version]::TryParse([string]$lock.minimumDriverVersion, [ref]$minimumVersion) -or
        -not [version]::TryParse([string]$lock.driverVersion, [ref]$driverVersion) -or
        $driverVersion -lt $minimumVersion) {
        throw 'source.lock.json 的驱动版本无效或低于最低协议版本'
    }
    $null = Get-DriverPackageSignaturePolicy -Lock $lock
    return $lock
}

function Get-DriverPackageSignaturePolicy {
    param([Parameter(Mandatory)]$Lock)

    $policy = if ($Lock.Contains('releaseSignaturePolicy')) { [string]$Lock.releaseSignaturePolicy } else { 'kernel' }
    if ($policy -cnotin @('kernel', 'self-signed')) {
        throw "未知驱动发布签名策略：$policy"
    }
    $thumbprint = ''
    if ($policy -ceq 'self-signed') {
        $thumbprint = [string]$Lock['releaseSignerThumbprint']
        if ($thumbprint -notmatch '\A[0-9A-Fa-f]{40}\z') {
            throw '自签驱动发布必须登记 40 位 releaseSignerThumbprint'
        }
        $thumbprint = $thumbprint.ToUpperInvariant()
    }
    return [pscustomobject]@{ Name = $policy; SignerThumbprint = $thumbprint }
}

function Assert-DriverPackageReleasePin {
    param(
        [Parameter(Mandatory)]$Lock,
        [string]$SourceRoot
    )

    if ($Lock.releaseArchiveSha256 -notmatch '^[0-9A-Fa-f]{64}$' -or
        $Lock.releaseSourceTreeSha256 -notmatch '^[0-9A-Fa-f]{64}$') {
        throw '未登记 Snug 自有的正式签名驱动包及其构建源码 SHA-256'
    }
    # 单独验证归档时若两份摘要不同，也必须回到源码核对 IPC 测试文件。
    if (-not $SourceRoot -and $Lock.releaseSourceTreeSha256 -ine $Lock.sourceTreeSha256) {
        $SourceRoot = Join-Path $PSScriptRoot '../vendor/virtual-display-rs'
    }
    if ($SourceRoot -and
        (Get-DriverSourceTreeSha256 -SourceRoot $SourceRoot -ReleaseLock $Lock) -ine $Lock.releaseSourceTreeSha256) {
        throw '签名驱动包对应的源码树与当前 Snug 驱动源码树不一致'
    }
    $null = Get-DriverPackageSignaturePolicy -Lock $Lock
}

function Read-VerifiedDriverPackage {
    param(
        [Parameter(Mandatory)]$Lock,
        [Parameter(Mandatory)][string]$ArchivePath,
        [string]$SourceRoot
    )

    Assert-DriverPackageReleasePin -Lock $Lock -SourceRoot $SourceRoot
    if (-not (Test-Path -LiteralPath $ArchivePath -PathType Leaf)) {
        throw "缺少 Snug 签名驱动包：$ArchivePath"
    }

    # 核验 SHA-256 与解压使用同一只读句柄。
    $inputStream = [IO.File]::Open($ArchivePath, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::Read)
    $scratch = $null
    $entries = @('VirtualDisplayDriver.dll', 'VirtualDisplayDriver.inf', 'VirtualDisplayDriver.cat',
        'LICENSE.txt', 'DRIVER-LOGGER-LICENSE.txt')
    try {
        $archiveHash = (Get-FileHash -InputStream $inputStream -Algorithm SHA256).Hash
        if ($archiveHash -ine $Lock.releaseArchiveSha256) {
            throw "Snug 驱动 ZIP 的 SHA-256 与 source.lock.json 不一致：$archiveHash"
        }
        $inputStream.Position = 0
        $scratch = [IO.Directory]::CreateTempSubdirectory('snug-driver-verify-').FullName
        $archive = [IO.Compression.ZipArchive]::new($inputStream, [IO.Compression.ZipArchiveMode]::Read, $true)
        try {
            if ($archive.Entries.Count -ne $entries.Count) {
                throw 'Snug 驱动 ZIP 必须只包含约定的五个根目录文件'
            }
            $files = [ordered]@{}
            foreach ($name in $entries) {
                $matchingEntries = @($archive.Entries | Where-Object { $_.FullName -ceq $name })
                if ($matchingEntries.Count -ne 1 -or $matchingEntries[0].Length -le 0 -or $matchingEntries[0].Length -gt 64MB) {
                    throw "Snug 驱动 ZIP 的根目录文件缺失、重复或大小无效：$name"
                }
                $destination = Join-Path $scratch $name
                [IO.Compression.ZipFileExtensions]::ExtractToFile($matchingEntries[0], $destination)
                $files[$name] = (Get-FileHash -LiteralPath $destination -Algorithm SHA256).Hash
            }
        } finally {
            $archive.Dispose()
        }

        $inf = Join-Path $scratch 'VirtualDisplayDriver.inf'
        $dll = Join-Path $scratch 'VirtualDisplayDriver.dll'
        $cat = Join-Path $scratch 'VirtualDisplayDriver.cat'
        $infText = Get-Content -LiteralPath $inf -Raw
        $infVersions = [regex]::Matches($infText, '(?im)^[ \t]*DriverVer[ \t]*=[ \t]*([^,\r\n;]+),([^\r\n;]+)')
        if ($infVersions.Count -ne 1 -or $infVersions[0].Groups[1].Value.Trim() -cne $Lock.driverDate -or
            $infVersions[0].Groups[2].Value.Trim() -cne $Lock.driverVersion) {
            throw '驱动 INF DriverVer 日期或版本与 source.lock.json 不一致'
        }

        $version = [Diagnostics.FileVersionInfo]::GetVersionInfo($dll)
        if ($version.FileVersion -cne $Lock.driverVersion -or $version.ProductVersion -cne $Lock.driverVersion) {
            throw "驱动 DLL 文件版本或产品版本与 source.lock.json 不一致：$($version.FileVersion) / $($version.ProductVersion)"
        }
        $signature = Get-DriverPackageSignaturePolicy -Lock $Lock
        Assert-DriverCatalog -CatalogPath $cat -InfPath $inf -DllPath $dll `
            -SignaturePolicy $signature.Name -SignerThumbprint $signature.SignerThumbprint
        $manifest = [ordered]@{
            driverVersion = $Lock.driverVersion
            driverDate = $Lock.driverDate
            archiveSha256 = $archiveHash
            files = $files
            sourceTreeSha256 = $Lock.releaseSourceTreeSha256
            protocolCapabilities = @($Lock.requiredProtocolCapabilities)
        }
        if ($signature.Name -ceq 'self-signed') {
            $manifest.signaturePolicy = $signature.Name
            $manifest.signerThumbprint = $signature.SignerThumbprint
        }
        return $manifest
    } finally {
        $inputStream.Dispose()
        if ($scratch) {
            foreach ($name in $entries) {
                [IO.File]::Delete((Join-Path $scratch $name))
            }
            [IO.Directory]::Delete($scratch)
        }
    }
}

function Assert-DriverCatalog {
    param(
        [Parameter(Mandatory)][string]$CatalogPath,
        [Parameter(Mandatory)][string]$InfPath,
        [Parameter(Mandatory)][string]$DllPath,
        [ValidateSet('kernel', 'self-signed')][string]$SignaturePolicy = 'kernel',
        [string]$SignerThumbprint
    )

    if ($SignaturePolicy -ceq 'self-signed') {
        if ($SignerThumbprint -notmatch '\A[0-9A-Fa-f]{40}\z') {
            throw '自签驱动发布必须登记 40 位 releaseSignerThumbprint'
        }
        $allowUntrustedSelfSigned = $env:SNUG_ALLOW_UNTRUSTED_SELF_SIGNED -eq '1'
        $trustUnavailable = $false
        foreach ($file in @($CatalogPath, $DllPath)) {
            $signature = Get-AuthenticodeSignature -LiteralPath $file
            if ($null -eq $signature.SignerCertificate -or
                $signature.SignerCertificate.Thumbprint -ine $SignerThumbprint) {
                throw "自签驱动签名无效或签名者与登记指纹不一致：$([IO.Path]::GetFileName($file))"
            }
            if ($signature.Status -ne 'Valid') {
                if (-not $allowUntrustedSelfSigned -or $signature.Status -notin @('UnknownError', 'NotTrusted')) {
                    throw "自签驱动签名无效或签名者与登记指纹不一致：$([IO.Path]::GetFileName($file))（$($signature.Status)）"
                }
                $trustUnavailable = $true
                Write-Warning "未能在当前证书存储建立自签证书信任链，已核对 $([IO.Path]::GetFileName($file)) 的签名者指纹"
            }
        }
        if ($trustUnavailable) {
            Write-Warning 'SNUG_ALLOW_UNTRUSTED_SELF_SIGNED=1：托管 runner 不执行依赖本机信任链的 signtool 验证；归档哈希、签名者指纹和文件清单仍已核对。'
            return
        }
    }

    $kitsKey = 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots'
    $kits = Get-ItemPropertyValue -LiteralPath $kitsKey -Name KitsRoot10 -ErrorAction Stop
    $tools = @(Get-ChildItem -LiteralPath (Join-Path $kits 'bin') -Directory |
        Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
        Sort-Object { [version]$_.Name } -Descending |
        ForEach-Object { Join-Path $_.FullName 'x64/signtool.exe' } |
        Where-Object { Test-Path -LiteralPath $_ -PathType Leaf })
    if ($tools.Count -eq 0) { throw '未找到 Windows SDK 的 x64 signtool.exe' }

    # 默认使用内核策略；自签发行必须显式登记并通过上面的签名者核对，失败不降级。
    # 两种策略都校验 CAT 的签名以及 INF、DLL 的显式目录成员关系。
    $signTool = $tools[0]
    $policyArgument = if ($SignaturePolicy -ceq 'self-signed') { '/pa' } else { '/kp' }
    foreach ($file in @($CatalogPath, $InfPath, $DllPath)) {
        $arguments = @('verify', $policyArgument)
        if ($file -ne $CatalogPath) { $arguments += @('/c', $CatalogPath) }
        $result = & $signTool @arguments $file 2>&1
        if ($LASTEXITCODE -ne 0) {
            throw "Windows 驱动签名校验失败 ($([IO.Path]::GetFileName($file)))：$($result -join ' ')"
        }
    }
}

function Assert-DriverPackageManifest {
    param(
        [Parameter(Mandatory)]$Manifest,
        [Parameter(Mandatory)]$Expected
    )

    if ($Manifest -isnot [System.Collections.IDictionary] -or $Manifest.Count -ne $Expected.Count) {
        throw '驱动清单的结构无效'
    }
    foreach ($key in 'driverVersion', 'driverDate', 'archiveSha256', 'sourceTreeSha256') {
        if ($Manifest[$key] -cne $Expected[$key]) {
            throw "驱动清单的 $key 与已校验的归档或源码不一致"
        }
    }
    foreach ($key in 'signaturePolicy', 'signerThumbprint') {
        if ($Expected.Contains($key) -and $Manifest[$key] -cne $Expected[$key]) {
            throw "驱动清单的 $key 与已校验的签名策略不一致"
        }
    }
    if ($Manifest.files -isnot [System.Collections.IDictionary] -or $Manifest.files.Count -ne $Expected.files.Count) {
        throw '驱动清单的文件 SHA-256 项不完整'
    }
    foreach ($name in $Expected.files.Keys) {
        if ($Manifest.files[$name] -cne $Expected.files[$name]) {
            throw "驱动清单的 $name SHA-256 与已校验的归档不一致"
        }
    }
    if ($Manifest.protocolCapabilities -isnot [array] -or
        $Manifest.protocolCapabilities.Count -ne $Expected.protocolCapabilities.Count) {
        throw '驱动清单的协议能力与当前源码不一致'
    }
    for ($index = 0; $index -lt $Expected.protocolCapabilities.Count; $index++) {
        if ($Manifest.protocolCapabilities[$index] -cne $Expected.protocolCapabilities[$index]) {
            throw '驱动清单的协议能力与当前源码不一致'
        }
    }
}

function Get-DriverSourceTreeSha256 {
    param(
        [Parameter(Mandatory)][string]$SourceRoot,
        $ReleaseLock
    )
    if (-not (Test-Path -LiteralPath $SourceRoot -PathType Container)) {
        throw "驱动源码目录不存在：$SourceRoot"
    }

    $root = (Resolve-Path -LiteralPath $SourceRoot).Path
    $entries = [System.Collections.Generic.List[string]]::new()
    $utf8Strict = [Text.UTF8Encoding]::new($false, $true)
    $utf8NoBom = [Text.UTF8Encoding]::new($false)
    foreach ($file in Get-ChildItem -LiteralPath $root -Recurse -File -Force) {
        $relative = [IO.Path]::GetRelativePath($root, $file.FullName).Replace('\', '/')
        $segments = $relative.Split('/')
        if ($segments -contains 'target' -or $segments -contains '.git') { continue }
        $bytes = [IO.File]::ReadAllBytes($file.FullName)
        $canonicalBytes = $bytes
        if ($bytes -notcontains 0) {
            try {
                $text = $utf8Strict.GetString($bytes)
                $canonicalText = [regex]::Replace($text, "`r`n?", "`n")
                $canonicalBytes = $utf8NoBom.GetBytes($canonicalText)
            } catch {
                # Non-UTF8 payloads remain byte-exact.
            }
        }
        $hash = (Get-BytesSha256 $canonicalBytes).ToLowerInvariant()
        $entries.Add("$relative`t$hash")
    }
    if ($entries.Count -eq 0) { throw "驱动源码目录为空：$SourceRoot" }

    $sorted = $entries.ToArray()
    [Array]::Sort($sorted, [StringComparer]::Ordinal)
    $current = Get-BytesSha256 ($utf8NoBom.GetBytes(($sorted -join "`n") + "`n"))
    if ($null -eq $ReleaseLock) { return $current }
    if ($current -ine $ReleaseLock.sourceTreeSha256) {
        throw "驱动源码树 SHA-256 与 source.lock.json 不一致：$current"
    }
    if ($current -ieq $ReleaseLock.releaseSourceTreeSha256) { return $current }
    if ($ReleaseLock['releaseIpcMockSha256'] -notmatch '\A[0-9A-Fa-f]{64}\z') {
        throw '签名驱动包对应的源码树与当前 Snug 驱动源码树不一致'
    }

    # 只在内存中的发布清单还原原版 mock 的摘要，其他文件（包括 mod mock 的声明）逐项保留。
    $prefix = "driver-ipc/src/mock.rs`t"
    for ($i = 0; $i -lt $sorted.Length; $i++) {
        if ($sorted[$i].StartsWith($prefix, [StringComparison]::Ordinal)) {
            $sorted[$i] = $prefix + $ReleaseLock.releaseIpcMockSha256.ToLowerInvariant()
            return Get-BytesSha256 ($utf8NoBom.GetBytes(($sorted -join "`n") + "`n"))
        }
    }
    throw '驱动源码缺少 driver-ipc/src/mock.rs'
}

function Get-DriverProtocolSourceIssues {
    param(
        [Parameter(Mandatory)][string]$SourceRoot,
        [Parameter(Mandatory)]$Lock
    )
    $issues = [System.Collections.Generic.List[string]]::new()
    $ipcContractPath = Join-Path $SourceRoot 'driver-ipc/src/core.rs'
    $handlerPath = Join-Path $SourceRoot 'virtual-display-driver/src/ipc.rs'
    $manifestPath = Join-Path $SourceRoot 'virtual-display-driver/Cargo.toml'
    $buildPath = Join-Path $SourceRoot 'virtual-display-driver/build.rs'
    foreach ($path in @($ipcContractPath, $handlerPath, $manifestPath, $buildPath)) {
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            $issues.Add("驱动源码缺少版本/协议输入：$path")
        }
    }
    if ($issues.Count -gt 0) { return @($issues) }

    $ipcContract = Get-Content -LiteralPath $ipcContractPath -Raw
    $handler = Get-Content -LiteralPath $handlerPath -Raw
    foreach ($capability in @($Lock.requiredProtocolCapabilities)) {
        if ($ipcContract -notmatch "\b$([regex]::Escape($capability))\s*\{") {
            $issues.Add("IPC 协议定义缺少 source.lock 要求的能力：$capability")
        }
        if ($handler -notmatch "RequestCommand::$([regex]::Escape($capability))\b") {
            $issues.Add("驱动 IPC handler 缺少 source.lock 要求的能力：$capability")
        }
    }

    $manifest = Get-Content -LiteralPath $manifestPath -Raw
    $packageMatch = [regex]::Match($manifest, '(?ms)^\[package\].*?^name\s*=\s*"([^"]+)".*?^version\s*=\s*"([^"]+)"')
    $packageName = $packageMatch.Groups[1].Value
    $cargoVersion = $packageMatch.Groups[2].Value
    if ($packageName -cne $Lock.cargoPackage) {
        $issues.Add("Cargo 包名与 source.lock 不一致：$packageName")
    }
    $cargoVersionMatch = [regex]::Match([string]$Lock.driverVersion, '^(\d+\.\d+\.\d+)\.\d+$')
    if (-not $packageMatch.Success -or -not $cargoVersionMatch.Success -or $cargoVersion -cne $cargoVersionMatch.Groups[1].Value) {
        $issues.Add("Cargo crate 三段版本与 source.lock 的驱动资源版本不一致：$cargoVersion / $($Lock.driverVersion)")
    }
    $build = Get-Content -LiteralPath $buildPath -Raw
    foreach ($field in @('FileVersion', 'ProductVersion')) {
        $pattern = '\.set\("' + [regex]::Escape($field) + '",\s*"([^"]+)"\)'
        $versionMatch = [regex]::Match($build, $pattern)
        if (-not $versionMatch.Success -or $versionMatch.Groups[1].Value -cne $Lock.driverVersion) {
            $issues.Add("驱动 build.rs 的 $field 与 source.lock 不一致")
        }
    }
    return @($issues)
}

function Get-BytesSha256 {
    param([Parameter(Mandatory)][byte[]]$Bytes)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    try {
        return [Convert]::ToHexString($sha.ComputeHash($Bytes))
    } finally {
        $sha.Dispose()
    }
}
