#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$ArchivePath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'driver-package-consistency.ps1')

$repositoryRoot = Split-Path -Parent $PSScriptRoot
$sourceRoot = Join-Path $repositoryRoot 'vendor/virtual-display-rs'
$lock = Read-DriverSourceLock -RepositoryRoot $repositoryRoot
$sourceIssues = @(Get-DriverProtocolSourceIssues -SourceRoot $sourceRoot -Lock $lock)
if ($sourceIssues.Count -gt 0) {
    throw "驱动源码未通过校验：$($sourceIssues -join '；')"
}
$source = (Resolve-Path -LiteralPath $ArchivePath).Path
$driverDir = Join-Path $repositoryRoot 'driver'
$stagedArchive = Join-Path $driverDir 'virtual-desktop-driver-installer-x64.zip'
$stagedManifest = Join-Path $driverDir 'driver-package.json'
$nonce = [guid]::NewGuid().ToString('N')
$tempArchive = Join-Path $driverDir "$nonce.driver.zip"
$tempManifest = Join-Path $driverDir "$nonce.driver.json"
try {
    # 校验即将写入的副本，ZIP 与清单都校验完成后才替换内嵌输入。
    [IO.File]::Copy($source, $tempArchive)
    $manifest = Read-VerifiedDriverPackage -Lock $lock -ArchivePath $tempArchive -SourceRoot $sourceRoot
    $manifest | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $tempManifest -Encoding utf8
    [IO.File]::Move($tempArchive, $stagedArchive, $true)
    [IO.File]::Move($tempManifest, $stagedManifest, $true)
} finally {
    [IO.File]::Delete($tempArchive)
    [IO.File]::Delete($tempManifest)
}

Write-Host "Snug 自有驱动 $($manifest.driverVersion) 已通过签名与内容校验，供应用构建使用。"
