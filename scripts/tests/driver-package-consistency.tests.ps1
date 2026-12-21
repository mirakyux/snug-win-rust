#Requires -Version 7.0
[CmdletBinding()]
param(
    [string]$SignedArchive,
    [string]$SignerThumbprint
)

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
    Test-Case 'kernel signature policy remains the default' {
        $policy = Get-DriverPackageSignaturePolicy -Lock @{}
        if ($policy.Name -cne 'kernel' -or $policy.SignerThumbprint) { throw '默认策略必须是 kernel' }
        $policy = Get-DriverPackageSignaturePolicy -Lock @{ releaseSignaturePolicy = 'kernel' }
        if ($policy.Name -cne 'kernel') { throw '显式 kernel 策略未保留' }
    }

    Test-Case 'self-signed release requires a pinned signer and rejects unknown policy' {
        Assert-Throws 'releaseSignerThumbprint' {
            Get-DriverPackageSignaturePolicy -Lock @{ releaseSignaturePolicy = 'self-signed' }
        }
        Assert-Throws 'releaseSignerThumbprint' {
            Get-DriverPackageSignaturePolicy -Lock @{ releaseSignaturePolicy = 'self-signed'; releaseSignerThumbprint = 'invalid' }
        }
        Assert-Throws '未知驱动发布签名策略' {
            Get-DriverPackageSignaturePolicy -Lock @{ releaseSignaturePolicy = 'disabled' }
        }
    }

    Test-Case 'source and owned protocol are consistent before release signing' {
        $issues = @(Get-DriverPackageConsistencyIssues -RepositoryRoot $repo -CheckProtocolSource -SourceOnly)
        if ($issues.Count -ne 0) { throw ($issues -join '；') }
    }

    Test-Case 'only a pinned change to the test-only IPC mock can reuse the signed source tree' {
        $src = Join-Path $root 'driver-ipc/src'
        $mock = Join-Path $src 'mock.rs'
        $lib = Join-Path $src 'lib.rs'
        $null = [IO.Directory]::CreateDirectory($src)
        try {
            [IO.File]::WriteAllText($lib, "#[cfg(test)]`nmod mock;")
            [IO.File]::WriteAllText($mock, 'old mock')
            $pins = @{
                releaseArchiveSha256 = 'A' * 64
                releaseSourceTreeSha256 = Get-DriverSourceTreeSha256 -SourceRoot $root
                releaseIpcMockSha256 = (Get-FileHash -LiteralPath $mock -Algorithm SHA256).Hash
            }
            [IO.File]::WriteAllText($mock, 'new mock')
            $pins.sourceTreeSha256 = Get-DriverSourceTreeSha256 -SourceRoot $root
            Assert-DriverPackageReleasePin -Lock $pins -SourceRoot $root
            $sameTree = $pins.Clone()
            $sameTree.releaseSourceTreeSha256 = $sameTree.sourceTreeSha256
            $sameTree.Remove('releaseIpcMockSha256')
            Assert-DriverPackageReleasePin -Lock $sameTree -SourceRoot $root
            $invalid = $pins.Clone()
            $invalid.releaseIpcMockSha256 = '0' * 64
            Assert-Throws '源码树不一致' { Assert-DriverPackageReleasePin -Lock $invalid -SourceRoot $root }
            $invalid.Remove('releaseIpcMockSha256')
            Assert-Throws '源码树不一致' { Assert-DriverPackageReleasePin -Lock $invalid -SourceRoot $root }
            [IO.File]::WriteAllText($mock, 'unapproved mock')
            Assert-Throws 'SHA-256 与 source.lock.json 不一致' {
                Assert-DriverPackageReleasePin -Lock $sameTree -SourceRoot $root
            }
            Assert-Throws 'SHA-256 与 source.lock.json 不一致' {
                Assert-DriverPackageReleasePin -Lock $pins -SourceRoot $root
            }
            [IO.File]::WriteAllText($lib, 'mod mock;')
            $pins.sourceTreeSha256 = Get-DriverSourceTreeSha256 -SourceRoot $root
            Assert-Throws '源码树不一致' {
                Assert-DriverPackageReleasePin -Lock $pins -SourceRoot $root
            }
        } finally {
            [IO.File]::Delete($mock)
            [IO.File]::Delete($lib)
            [IO.Directory]::Delete($src)
            [IO.Directory]::Delete((Split-Path -Parent $src))
        }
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
        Assert-Throws '自签驱动签名无效' {
            Assert-DriverCatalog -CatalogPath $fakeCatalog -InfPath $fakeCatalog -DllPath $fakeCatalog `
                -SignaturePolicy self-signed -SignerThumbprint ('A' * 40)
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

    Test-Case 'staged manifest must preserve the verified self-signed policy' {
        $expected = [ordered]@{
            driverVersion = $lock.driverVersion
            driverDate = $lock.driverDate
            archiveSha256 = $lock.releaseArchiveSha256
            files = [ordered]@{ 'VirtualDisplayDriver.dll' = ('A' * 64) }
            sourceTreeSha256 = $lock.sourceTreeSha256
            protocolCapabilities = $lock.requiredProtocolCapabilities
            signaturePolicy = 'self-signed'
            signerThumbprint = 'A' * 40
        }
        $manifest = $expected | ConvertTo-Json -Depth 4 | ConvertFrom-Json -AsHashtable
        Assert-DriverPackageManifest -Manifest $manifest -Expected $expected
        $manifest.signaturePolicy = 'kernel'
        Assert-Throws 'signaturePolicy' { Assert-DriverPackageManifest -Manifest $manifest -Expected $expected }
        $manifest.signaturePolicy = 'self-signed'
        $manifest.signerThumbprint = 'B' * 40
        Assert-Throws 'signerThumbprint' { Assert-DriverPackageManifest -Manifest $manifest -Expected $expected }
    }

    if ($SignedArchive) {
        $signedLock = Read-DriverSourceLock -RepositoryRoot $repo
        $signedLock.releaseArchiveSha256 = (Get-FileHash -LiteralPath $SignedArchive -Algorithm SHA256).Hash
        $signedLock.Remove('releaseSignaturePolicy')
        $signedLock.Remove('releaseSignerThumbprint')
        Test-Case 'the real self-signed package cannot silently fall back from kernel policy' {
            Assert-Throws 'Windows 驱动签名校验失败' { Read-VerifiedDriverPackage -Lock $signedLock -ArchivePath $SignedArchive }
        }
        $signedLock.releaseSignaturePolicy = 'self-signed'
        $signedLock.releaseSignerThumbprint = $SignerThumbprint
        Test-Case 'the real self-signed package verifies its pinned signer and catalog members' {
            $verified = Read-VerifiedDriverPackage -Lock $signedLock -ArchivePath $SignedArchive
            if ($verified.sourceTreeSha256 -cne $signedLock.releaseSourceTreeSha256) {
                throw '驱动清单未保留实际签名时的源码树'
            }
            if ($verified.signaturePolicy -cne 'self-signed' -or $verified.signerThumbprint -ine $SignerThumbprint) {
                throw '已校验清单缺少签名策略证据'
            }
            Assert-DriverPackageManifest -Manifest $verified -Expected $verified
        }
        Test-Case 'a different pinned signer rejects the same signed package' {
            $signedLock.releaseSignerThumbprint = '0' * 40
            Assert-Throws '签名者与登记指纹不一致' { Read-VerifiedDriverPackage -Lock $signedLock -ArchivePath $SignedArchive }
            $signedLock.releaseSignerThumbprint = $SignerThumbprint
        }
        $memberRoot = Join-Path $root 'members'
        [IO.Directory]::CreateDirectory($memberRoot) | Out-Null
        try {
            [IO.Compression.ZipFile]::ExtractToDirectory($SignedArchive, $memberRoot)
            $cat = Join-Path $memberRoot 'VirtualDisplayDriver.cat'
            $dll = Join-Path $memberRoot 'VirtualDisplayDriver.dll'
            $inf = Join-Path $memberRoot 'VirtualDisplayDriver.inf'
            Test-Case 'a changed INF fails catalog membership under explicit self-signed policy' {
                [IO.File]::AppendAllText($inf, "`r`n; changed after signing`r`n")
                Assert-Throws 'Windows 驱动签名校验失败' {
                    Assert-DriverCatalog -CatalogPath $cat -InfPath $inf -DllPath $dll `
                        -SignaturePolicy self-signed -SignerThumbprint $SignerThumbprint
                }
            }
        } finally {
            foreach ($file in Get-ChildItem -LiteralPath $memberRoot -File) { [IO.File]::Delete($file.FullName) }
            [IO.Directory]::Delete($memberRoot)
        }
    }
} finally {
    [IO.File]::Delete($zip)
    [IO.File]::Delete((Join-Path $root 'VirtualDisplayDriver.cat'))
    [IO.Directory]::Delete($root)
}
