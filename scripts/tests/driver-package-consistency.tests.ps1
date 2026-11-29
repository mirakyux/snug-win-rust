#Requires -Version 7.0
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path (Split-Path -Parent $PSScriptRoot) 'driver-package-consistency.ps1')

function Assert-Throws {
    param([string]$ErrorPattern, [scriptblock]$Body)
    try {
        & $Body | Out-Null
    } catch {
        if ($_.Exception.Message -match $ErrorPattern) { return }
        throw
    }
    throw "应拒绝无效输入：$ErrorPattern"
}

function Test-Case {
    param([string]$Name, [scriptblock]$Body)
    & $Body
    Write-Host "PASS $Name"
}

# 使用当前 checkout 的驱动源码；伪造 ZIP 只覆盖失败分支，不能成为可发布的输入。
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$root = [IO.Directory]::CreateTempSubdirectory('snug-driver-consistency-test-').FullName
$zip = Join-Path $root 'test.zip'
$lock = Read-DriverSourceLock -RepositoryRoot $repo
$entries = [ordered]@{
    'VirtualDisplayDriver.dll' = 'not a PE file'
    'VirtualDisplayDriver.inf' = "DriverVer = $($lock.driverDate),$($lock.driverVersion)"
    'VirtualDisplayDriver.cat' = 'not a signed catalog'
    'LICENSE.txt' = 'fixture license'
    'DRIVER-LOGGER-LICENSE.txt' = 'fixture logger license'
}

function New-TestArchive($InputEntries) {
    [IO.File]::Delete($zip)
    $archive = [IO.Compression.ZipFile]::Open($zip, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($name in $InputEntries.Keys) {
            $writer = [IO.StreamWriter]::new($archive.CreateEntry($name).Open())
            try {
                $writer.Write($InputEntries[$name])
            } finally {
                $writer.Dispose()
            }
        }
    } finally {
        $archive.Dispose()
    }
}

try {
    Test-Case 'source and owned protocol are consistent before release signing' {
        $issues = @(Get-DriverPackageConsistencyIssues -RepositoryRoot $repo -CheckProtocolSource -SourceOnly)
        if ($issues.Count -ne 0) { throw ($issues -join '；') }
    }

    Test-Case 'missing release approval is rejected' {
        $lock.releaseArchiveSha256 = $null
        $lock.releaseSourceTreeSha256 = $null
        Assert-Throws '未登记' { Read-VerifiedDriverPackage -Lock $lock -ArchivePath $zip }
    }

    New-TestArchive $entries
    $lock.releaseArchiveSha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
    Test-Case 'signed artifact from a different source tree is rejected at the same version' {
        $lock.releaseSourceTreeSha256 = 'F' * 64
        Assert-Throws '源码树不一致' { Read-VerifiedDriverPackage -Lock $lock -ArchivePath $zip }
    }
    $lock.releaseSourceTreeSha256 = $lock.sourceTreeSha256

    Test-Case 'archive mutation is rejected before reading package entries' {
        $entries['LICENSE.txt'] = 'changed after hash was pinned'
        New-TestArchive $entries
        Assert-Throws 'ZIP 的 SHA-256' { Read-VerifiedDriverPackage -Lock $lock -ArchivePath $zip }
    }

    Test-Case 'nested files are rejected even if the archive hash matches' {
        $license = $entries['LICENSE.txt']
        $entries.Remove('LICENSE.txt')
        $entries['nested/LICENSE.txt'] = $license
        New-TestArchive $entries
        $lock.releaseArchiveSha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
        Assert-Throws '根目录文件缺失' { Read-VerifiedDriverPackage -Lock $lock -ArchivePath $zip }
        $entries.Remove('nested/LICENSE.txt')
        $entries['LICENSE.txt'] = $license
    }

    Test-Case 'stale Windows driver metadata is rejected even if the archive hash matches' {
        $matchingInf = $entries['VirtualDisplayDriver.inf']
        $entries['VirtualDisplayDriver.inf'] = 'DriverVer = 11/26/2026,0.3.1.0'
        New-TestArchive $entries
        $lock.releaseArchiveSha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
        Assert-Throws 'INF DriverVer' { Read-VerifiedDriverPackage -Lock $lock -ArchivePath $zip }
        $entries['VirtualDisplayDriver.inf'] = $matchingInf
    }

    Test-Case 'an unversioned DLL is rejected even if the INF and archive hash match' {
        New-TestArchive $entries
        $lock.releaseArchiveSha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
        Assert-Throws 'DLL 文件版本' { Read-VerifiedDriverPackage -Lock $lock -ArchivePath $zip }
    }

    Test-Case 'unsigned catalog fails the actual Windows driver trust check' {
        $fakeCatalog = Join-Path $root 'VirtualDisplayDriver.cat'
        [IO.File]::WriteAllText($fakeCatalog, $entries['VirtualDisplayDriver.cat'])
        Assert-Throws 'Windows 驱动签名校验失败' {
            Assert-DriverCatalog -CatalogPath $fakeCatalog -InfPath $fakeCatalog -DllPath $fakeCatalog
        }
    }

    Test-Case 'stale staged manifest cannot approve a different driver DLL' {
        $expected = [ordered]@{
            driverVersion = $lock.driverVersion
            driverDate = $lock.driverDate
            archiveSha256 = $lock.releaseArchiveSha256
            files = [ordered]@{ 'VirtualDisplayDriver.dll' = ('A' * 64) }
            sourceTreeSha256 = $lock.sourceTreeSha256
            protocolCapabilities = $lock.requiredProtocolCapabilities
        }
        $manifest = $expected | ConvertTo-Json -Depth 4 | ConvertFrom-Json -AsHashtable
        Assert-DriverPackageManifest -Manifest $manifest -Expected $expected
        $manifest.files['VirtualDisplayDriver.dll'] = 'B' * 64
        Assert-Throws 'VirtualDisplayDriver.dll SHA-256' {
            Assert-DriverPackageManifest -Manifest $manifest -Expected $expected
        }
    }
} finally {
    [IO.File]::Delete($zip)
    [IO.File]::Delete((Join-Path $root 'VirtualDisplayDriver.cat'))
    [IO.Directory]::Delete($root)
}
