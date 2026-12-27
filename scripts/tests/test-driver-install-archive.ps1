#Requires -Version 7.0
# Run the installer's archive step in a fresh Windows PowerShell 5.1 process.
# Build the fixture here so the child does not preload the ZIP assembly.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$installer = Join-Path $repo 'driver/Install-SnugDriver.ps1'
$fixture = [IO.Directory]::CreateTempSubdirectory('snug-install-archive-').FullName

try {
    $sourceFiles = Join-Path $fixture 'source'
    [IO.Directory]::CreateDirectory($sourceFiles) | Out-Null
    $expectedFiles = @('VirtualDisplayDriver.inf', 'VirtualDisplayDriver.cat', 'VirtualDisplayDriver.dll',
        'LICENSE.txt', 'DRIVER-LOGGER-LICENSE.txt')
    $hashes = [ordered]@{}
    foreach ($name in $expectedFiles) {
        $file = Join-Path $sourceFiles $name
        [IO.File]::WriteAllText($file, "Snug fixture for $name")
        $hashes[$name] = (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash
    }
    $zip = Join-Path $fixture 'driver.zip'
    [IO.Compression.ZipFile]::CreateFromDirectory($sourceFiles, $zip)
    [ordered]@{
        archiveSha256 = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash
        files = $hashes
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $fixture 'driver-package.json') -Encoding utf8

    $childScript = @'
param([string]$Installer, [string]$Fixture)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')
$expectedFiles = @('VirtualDisplayDriver.inf', 'VirtualDisplayDriver.cat', 'VirtualDisplayDriver.dll',
    'LICENSE.txt', 'DRIVER-LOGGER-LICENSE.txt')
$tokens = $null
$parseErrors = $null
$scriptAst = [Management.Automation.Language.Parser]::ParseFile($Installer, [ref]$tokens, [ref]$parseErrors)
if ($parseErrors.Count -ne 0) { throw ($parseErrors | Out-String) }

$scriptText = Get-Content -LiteralPath $Installer -Raw
foreach ($needle in @(
    "`$certificateName = 'Snug-Self-Signed.cer'",
    'function Ensure-SigningCertificateTrusted',
    'StoreName]::Root',
    'StoreName]::TrustedPublisher',
    "Ensure-SigningCertificateTrusted `$manifest"
)) {
    if ($scriptText.IndexOf($needle, [StringComparison]::Ordinal) -lt 0) {
        throw "Installer certificate trust path is missing: $needle"
    }
}

# Evaluate only the archive and hashing functions. The device commands are never loaded.
foreach ($name in @('Get-StreamSha256', 'Get-Sha256', 'Expand-VerifiedPackage')) {
    $definition = $scriptAst.Find({
        param($node)
        $node -is [Management.Automation.Language.FunctionDefinitionAst] -and $node.Name -eq $name
    }, $false)
    if ($null -eq $definition) { throw "Installer function is missing: $name" }
    . ([scriptblock]::Create($definition.Extent.Text))
}

$zip = Join-Path $Fixture 'driver.zip'
$manifest = Get-Content -LiteralPath (Join-Path $Fixture 'driver-package.json') -Raw | ConvertFrom-Json
$destination = Join-Path $Fixture 'output'
Expand-VerifiedPackage $manifest $zip $destination

foreach ($name in $expectedFiles) {
    if ((Get-Sha256 (Join-Path $destination $name)) -ine $manifest.files.PSObject.Properties[$name].Value) {
        throw "Extracted driver fixture differs: $name"
    }
}
Write-Host 'Driver archive extracted and verified in a fresh Windows PowerShell 5.1 process.'
'@

    $childPath = Join-Path $fixture 'verify.ps1'
    [IO.File]::WriteAllText($childPath, $childScript)
    $powershell = Join-Path ([Environment]::SystemDirectory) 'WindowsPowerShell/v1.0/powershell.exe'
    & $powershell -NoProfile -NonInteractive -File $childPath -Installer $installer -Fixture $fixture
    if ($LASTEXITCODE -ne 0) { throw "Installer archive test failed (exit $LASTEXITCODE)." }
} finally {
    $path = [IO.Path]::GetFullPath($fixture)
    if ([IO.Path]::GetDirectoryName($path) -ine [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetTempPath()) -or
        -not [IO.Path]::GetFileName($path).StartsWith('snug-install-archive-', [StringComparison]::Ordinal)) {
        throw "Unexpected fixture directory: $path"
    }
    Remove-Item -LiteralPath $path -Recurse
}
