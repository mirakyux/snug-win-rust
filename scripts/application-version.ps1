Set-StrictMode -Version Latest

# Cargo、EXE 字符串、标签和资产名统一使用 年.月.日[+N]。
function ConvertTo-SnugPublicVersion {
    param([Parameter(Mandatory)][string]$Version, [switch]$Cargo)

    $raw = $Version.Trim()
    if ($Cargo -or $raw.Contains('+')) {
        $match = [regex]::Match($raw, '\A(?<base>[0-9]+\.[0-9]+\.[0-9]+)(?:\+(?<metadata>[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?\z')
        if (-not $match.Success) { throw "无效应用版本：$Version" }
        $raw = $match.Groups['base'].Value
        # 旧 1.x 版本的构建元数据不参与发布版本；日期版本只接受数值修订。
        if ($raw.Split('.')[0].Length -ge 4 -and $match.Groups['metadata'].Success) {
            $raw += '.' + $match.Groups['metadata'].Value
        }
    }

    if ($raw -notmatch '\A[0-9]+\.[0-9]+\.[0-9]+(?:\.[0-9]+)?\z') {
        throw "无效应用版本：$Version；应为 年.月.日[+小版本]"
    }
    $parts = $raw.Split('.')
    $numbers = foreach ($part in $parts) {
        $number = [uint16]0
        if (-not [uint16]::TryParse($part, [ref]$number)) {
            throw "应用版本字段超出 Windows 的 0..65535 范围：$Version"
        }
        $number
    }
    $isDateVersion = $parts[0].Length -ge 4 -or $numbers[0] -ge 1000
    if ($isDateVersion) {
        if ($parts[0].Length -ne 4 -or @($parts | Where-Object { $_.Length -gt 1 -and $_.StartsWith('0') }).Count -gt 0) {
            throw "日期版本的年份须为四位，月、日和小版本不补零：$Version"
        }
        try { $null = [datetime]::new($numbers[0], $numbers[1], $numbers[2]) }
        catch { throw "应用版本包含无效公历日期：$Version" }
    }
    $public = $numbers[0..2] -join '.'
    if ($numbers.Count -eq 4 -and $numbers[3] -ne 0) {
        $separator = if ($isDateVersion) { '+' } else { '.' }
        $public += $separator + $numbers[3]
    }
    return $public
}

function Read-SnugWorkspaceVersion {
    param([Parameter(Mandatory)][string]$CargoToml)

    $toml = Get-Content -LiteralPath $CargoToml -Raw
    $section = [regex]::Match($toml, '(?ms)^\[workspace\.package\][ \t]*\r?\n(.*?)(?=^\[|\z)')
    $version = [regex]::Match($section.Groups[1].Value, '(?m)^version\s*=\s*"([^"]+)"')
    if (-not $version.Success) { throw '根 Cargo.toml 里找不到 [workspace.package] version' }
    return ConvertTo-SnugPublicVersion -Version $version.Groups[1].Value -Cargo
}

function Get-SnugReleaseMetadata {
    param([Parameter(Mandatory)][string]$CargoToml, [string]$Tag)

    $version = Read-SnugWorkspaceVersion -CargoToml $CargoToml
    $tag = ([string]$Tag).Trim()
    if (-not $tag) { $tag = "v$version" }
    if ($tag -cne "v$version") {
        throw "tag '$tag' 与 Cargo.toml 的对外版本 'v$version' 不一致；小版本为 0 时省略，日期不补零。"
    }
    return [pscustomobject]@{ Version = $version; Tag = $tag }
}
