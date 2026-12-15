#Requires -Version 7.0
# Build the bundled Windows executable. Forward Cargo options such as --offline
# and --target-dir. Cargo merges this array with the workspace's static CRT flags.
$ErrorActionPreference = 'Stop'
$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $repoRoot
try {
    $cargoHome = if ($env:CARGO_HOME) { [IO.Path]::GetFullPath($env:CARGO_HOME) } else { Join-Path $HOME '.cargo' }
    $flags = @(
        "--remap-path-prefix=$repoRoot=snug"
        "--remap-path-prefix=$cargoHome\registry\src=cargo"
        "--remap-path-prefix=$cargoHome\git\checkouts=git"
    )
    $config = 'target.x86_64-pc-windows-msvc.rustflags=' + (ConvertTo-Json -InputObject $flags -Compress)
    cargo build --release --locked -p snug-app --features bundled-driver --config $config @args
    if ($LASTEXITCODE -ne 0) { throw "Snug release build failed (cargo exit $LASTEXITCODE)" }
} finally {
    Pop-Location
}
