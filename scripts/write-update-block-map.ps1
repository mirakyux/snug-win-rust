#Requires -Version 7.0
param(
    [Parameter(Mandatory)][string]$Exe,
    [Parameter(Mandatory)][string]$OutputPath
)
$ErrorActionPreference = 'Stop'

# The optional GitHub block download reconstructs the same verified executable.
$blockStream = [IO.File]::OpenRead($Exe)
$blockHasher = [Security.Cryptography.SHA256]::Create()
try {
    $blockBuffer = [byte[]]::new(65536)
    $prefixes = [Collections.Generic.List[string]]::new()
    $blockHashes = @(while (($count = $blockStream.Read($blockBuffer, 0, $blockBuffer.Length)) -gt 0) {
        $prefixes.Add([Convert]::ToHexString($blockBuffer, 0, [Math]::Min(16, $count)).ToLowerInvariant())
        [BitConverter]::ToString($blockHasher.ComputeHash($blockBuffer, 0, $count)).Replace('-', '').ToLowerInvariant()
    })
    $blockJson = @{size = $blockStream.Length; blocks = $blockHashes; prefixes = $prefixes} | ConvertTo-Json -Compress
    [IO.File]::WriteAllText($OutputPath, $blockJson, [Text.Encoding]::ASCII)
} finally {
    $blockHasher.Dispose()
    $blockStream.Dispose()
}
