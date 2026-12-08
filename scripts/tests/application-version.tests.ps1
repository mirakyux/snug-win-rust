#Requires -Version 7.0
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$helper = Join-Path $repo 'scripts/application-version.ps1'
. $helper
$passed = 0

function Assert-Equal($Actual, $Expected) {
    if ($Actual -cne $Expected) { throw "Expected '$Expected', got '$Actual'" }
    $script:passed++
}

function Assert-Rejected([scriptblock]$Body) {
    try { & $Body | Out-Null } catch { $script:passed++; return }
    throw 'Expected invalid version or tag to be rejected'
}

foreach ($case in @(
    @('2026.12.8', '2026.12.8'),
    @('2026.12.8+0', '2026.12.8'),
    @('2026.12.8+1', '2026.12.8+1'),
    @('2026.12.8+10', '2026.12.8+10'),
    @('2026.12.8+65535', '2026.12.8+65535'),
    @('2000.2.29', '2000.2.29'),
    @('2028.2.29', '2028.2.29'),
    @('1.5.0', '1.5.0'),
    @('1.5.0+build.7', '1.5.0')
)) {
    Assert-Equal (ConvertTo-SnugPublicVersion -Version $case[0] -Cargo) $case[1]
}
Assert-Equal (ConvertTo-SnugPublicVersion '2026.12.8.0') '2026.12.8'
Assert-Equal (ConvertTo-SnugPublicVersion '2026.12.8.1') '2026.12.8+1'
Assert-Equal (ConvertTo-SnugPublicVersion '1.5.0.0') '1.5.0'
foreach ($invalid in @(
    '2026.2.29', '1900.2.29', '2026.4.31', '2026.0.8', '2026.13.8',
    '2026.12.0', '2026.12.08', '2026.12.8+01', '2026.12.8+65536',
    '0000.1.1', '10000.1.1', '2026.12.8+abc', '2026.12.8+', '2026.12.8.1'
)) {
    Assert-Rejected { ConvertTo-SnugPublicVersion -Version $invalid -Cargo }
}

# 执行 Release 工作流的原始元数据步骤，避免只测未接入的辅助函数。
$workflow = Get-Content (Join-Path $repo '.github/workflows/release.yml') -Raw
$resolve = [regex]::Match($workflow, '(?ms)- name: Resolve tag and version.*?        run: \|\r?\n(.*?)(?=\r?\n      - name:)')
if (-not $resolve.Success) { throw 'Release metadata step was not found' }
$resolveStep = [scriptblock]::Create(($resolve.Groups[1].Value -replace '(?m)^          ', ''))
$testRoot = [IO.Directory]::CreateTempSubdirectory('snug-version-test-').FullName
$oldTag = $env:RELEASE_TAG_INPUT
$oldOutput = $env:GITHUB_OUTPUT
try {
    $null = [IO.Directory]::CreateDirectory((Join-Path $testRoot 'scripts'))
    [IO.File]::Copy($helper, (Join-Path $testRoot 'scripts/application-version.ps1'))
    $manifestPath = Join-Path $testRoot 'Cargo.toml'
    $env:GITHUB_OUTPUT = Join-Path $testRoot 'output.txt'
    Push-Location $testRoot
    try {
        foreach ($case in @(
            @('1.5.0', '', '1.5.0'),
            @('2026.12.8', '', '2026.12.8'),
            @('2026.12.8+0', 'v2026.12.8', '2026.12.8'),
            @('2026.12.8+1', 'v2026.12.8+1', '2026.12.8+1'),
            @('2026.12.8+10', '', '2026.12.8+10')
        )) {
            [IO.File]::WriteAllText($manifestPath, "[package]`nversion = `"9.9.9`"`n[workspace.package]`nversion = `"$($case[0])`"`n[workspace.dependencies]`n")
            [IO.File]::WriteAllText($env:GITHUB_OUTPUT, '')
            $env:RELEASE_TAG_INPUT = $case[1]
            & $resolveStep
            Assert-Equal ((Get-Content $env:GITHUB_OUTPUT) -join ';') "version=$($case[2]);tag=v$($case[2])"
        }
        [IO.File]::WriteAllText($manifestPath, "[workspace.package]`nversion = `"2026.12.8+1`"`n")
        foreach ($tag in @('v2026.12.8', 'v2026.12.8.1', 'v2026.12.8+01', 'V2026.12.8+1', 'v2026.12.08+1')) {
            $env:RELEASE_TAG_INPUT = $tag
            Assert-Rejected { & $resolveStep }
        }
        [IO.File]::WriteAllText($manifestPath, "[workspace.package]`nversion = `"2026.12.8`"`n")
        foreach ($tag in @('v2026.12.8+0', 'v2026.12.8.0')) {
            $env:RELEASE_TAG_INPUT = $tag
            Assert-Rejected { & $resolveStep }
        }
    } finally { Pop-Location }
} finally {
    $env:RELEASE_TAG_INPUT = $oldTag
    $env:GITHUB_OUTPUT = $oldOutput
    [IO.File]::Delete((Join-Path $testRoot 'scripts/application-version.ps1'))
    [IO.Directory]::Delete((Join-Path $testRoot 'scripts'))
    [IO.File]::Delete((Join-Path $testRoot 'Cargo.toml'))
    [IO.File]::Delete((Join-Path $testRoot 'output.txt'))
    [IO.Directory]::Delete($testRoot)
}

# 只提取并执行独立安装脚本的校验函数与资产检查，不联网、不写安装目录。
$installPath = Join-Path $repo 'scripts/install-windows.ps1'
$tokens = $null
$errors = $null
$ast = [Management.Automation.Language.Parser]::ParseFile($installPath, [ref]$tokens, [ref]$errors)
if ($errors.Count) { throw ($errors -join "`n") }
$tagFunction = $ast.Find({ param($node) $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq 'Test-SnugReleaseTag' }, $false)
if (-not $tagFunction) { throw 'Installer tag check was not found' }
. ([scriptblock]::Create($tagFunction.Extent.Text))

# 发布工作流刻意不检出仓库；直接执行其中的 Python 标签检查以核对同一契约。
$publish = Get-Content (Join-Path $repo '.github/workflows/publish.yml') -Raw
$tagCheck = [regex]::Match($publish, '(?ms)          python3 - "\$RELEASE_TAG" <<''TAG''\r?\n(.*?)^          TAG\r?$')
if (-not $tagCheck.Success) { throw 'Publish tag check was not found' }
$pythonCode = $tagCheck.Groups[1].Value -replace '(?m)^          ', ''
$python = (Get-Command python -ErrorAction Stop).Source
foreach ($case in @(
    @('v1.5.0', $true), @('v2026.12.8', $true), @('v2026.12.8+1', $true),
    @('v2026.12.8+10', $true), @('v2026.12.8+65535', $true), @('v2028.2.29', $true),
    @('v2026.12.8+0', $false), @('v2026.12.8.0', $false), @('v2026.12.8.1', $false),
    @('v2026.12.08', $false), @('v2026.12.8+01', $false), @('v2026.12.8+65536', $false),
    @('v2026.2.29', $false), @('v1900.2.29', $false), @('v0001.1.1', $false),
    @('v10000.1.1', $false), @('V2026.12.8', $false), @('v1.5.0+1', $false)
)) {
    Assert-Equal (Test-SnugReleaseTag $case[0]) $case[1]
    $start = [Diagnostics.ProcessStartInfo]::new($python)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardError = $true
    foreach ($argument in @('-c', $pythonCode, $case[0])) { $start.ArgumentList.Add($argument) }
    $process = [Diagnostics.Process]::Start($start)
    try {
        $null = $process.StandardError.ReadToEnd()
        $process.WaitForExit()
        Assert-Equal ($process.ExitCode -eq 0) $case[1]
    } finally { $process.Dispose() }
}

$install = Get-Content $installPath -Raw
$assetBlock = [regex]::Match($install, '(?ms)^\$exe = .*?(?=^\$manifest =)')
if (-not $assetBlock.Success) { throw 'Installer asset check was not found' }
$checkAssets = [scriptblock]::Create($assetBlock.Value)
$repo = 'mirakyux/snug-win-rust'
foreach ($encodedTag in @('v2026.12.8+1', 'v2026.12.8%2B1')) {
    $release = [pscustomobject]@{
        tag_name = 'v2026.12.8+1'
        assets = @(
            [pscustomobject]@{ name = 'snug.exe'; browser_download_url = "https://github.com/$repo/releases/download/$encodedTag/snug.exe" },
            [pscustomobject]@{ name = 'checksums.txt'; browser_download_url = "https://github.com/$repo/releases/download/$encodedTag/checksums.txt" }
        )
    }
    & $checkAssets
    $passed++
    $release.assets[0].browser_download_url = 'https://example.com/snug.exe'
    Assert-Rejected { & $checkAssets }
}

Write-Host "PASS $passed application version, workflow and installer checks"
