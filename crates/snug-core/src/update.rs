//! 版本比较、校验和解析、GitHub Release 解析与开机启动任务 XML。
//!
//! 移植自 C# 文件 `SnugWin.Core/Support/UpdateAndStartup.cs`：
//! `AppVersionHelper`、`ChecksumParser`、`GitHubReleaseParser`、`StartupTaskDefinition`
//! 以及 `ReleasePackageKind` / `UpdateAssetInfo` / `UpdateReleaseInfo`。
//! C# 里它们是静态类，Rust 里按职责拆成本模块的公开函数。

use serde_json::Value;

/// 发布包的两种形态（对应 C# `ReleasePackageKind`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleasePackageKind {
    SelfContained,
    FrameworkDependent,
}

impl ReleasePackageKind {
    /// 资源名里的后缀，见 [`preferred_asset_name`]。
    pub fn suffix(self) -> &'static str {
        match self {
            Self::SelfContained => "selfcontained",
            Self::FrameworkDependent => "frameworkdependent",
        }
    }
}

/// 一个发布附件（对应 C# `UpdateAssetInfo`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateAssetInfo {
    pub name: String,
    pub download_url: String,
    pub size: i64,
}

impl UpdateAssetInfo {
    pub fn new(name: impl Into<String>, download_url: impl Into<String>, size: i64) -> Self {
        Self { name: name.into(), download_url: download_url.into(), size }
    }
}

/// 一次最新发布（对应 C# `UpdateReleaseInfo`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateReleaseInfo {
    pub tag_name: String,
    pub normalized_version: String,
    pub html_url: String,
    pub body: String,
    pub assets: Vec<UpdateAssetInfo>,
}

/// 规范化版本号（对应 C# `AppVersionHelper.Normalize`）。
///
/// 去空白、前导 `v`/`V` 和预发布标记。日期版本保留数字 `+修订`，省略为 0 的修订；
/// 旧版及非数字构建元数据继续忽略。空值返回 `"0.0.0"`。
pub fn normalize(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "0.0.0".to_string();
    }
    let mut text = trimmed;
    if let Some(rest) = text.strip_prefix(['v', 'V']) {
        text = rest;
    }
    let (base, metadata) = text.split_once('+').map_or((text, None), |(base, metadata)| (base, Some(metadata)));
    text = base;
    if let Some(index) = text.find('-') {
        text = &text[..index];
    }
    if text.split('.').next().is_some_and(|year| year.len() >= 4) {
        let revision = metadata.filter(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()));
        let candidate = if text.split('.').count() == 3 && let Some(revision) = revision {
            format!("{text}+{revision}")
        } else {
            text.to_string()
        };
        return crate::version::DateVersion::parse(&candidate)
            .map_or(candidate, |version| version.to_string());
    }
    if text.trim().is_empty() {
        "0.0.0".to_string()
    } else {
        text.to_string()
    }
}

/// 日期版本解析成 `(年, 月, 日, 修订)`；旧版保留 C# `Version` 的两至四段规则。
/// 缺的段补 0，负数不存在。
pub fn try_parse_semver(raw: &str) -> Option<(i64, i64, i64, i64)> {
    let normalized = normalize(raw);
    if normalized.split('.').next().is_some_and(|year| year.len() >= 4) {
        let [year, month, day, revision] = crate::version::DateVersion::parse(&normalized)?.parts();
        return Some((year.into(), month.into(), day.into(), revision.into()));
    }
    let parts: Vec<&str> = normalized.split('.').collect();
    if parts.len() < 2 || parts.len() > 4 {
        return None;
    }
    let mut numbers = [0i64; 4];
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() {
            return None;
        }
        let value: i64 = part.parse().ok()?;
        if value < 0 {
            return None;
        }
        numbers[index] = value;
    }
    Some((numbers[0], numbers[1], numbers[2], numbers[3]))
}

/// 候选版本是否比当前版本新（对应 C# `AppVersionHelper.IsNewer`）。
///
/// 候选解析失败 → `false`；当前版本解析失败 → `true`（任何能解析的都比"读不出版本"新）。
pub fn is_newer(candidate_tag: &str, current_version: &str) -> bool {
    let Some(candidate) = try_parse_semver(candidate_tag) else {
        return false;
    };
    match try_parse_semver(current_version) {
        Some(current) => candidate > current,
        None => true,
    }
}

/// 发布资源文件名（对应 C# `AppVersionHelper.PreferredAssetName`）。
pub fn preferred_asset_name(tag_or_version: &str, kind: ReleasePackageKind) -> String {
    let version = normalize(tag_or_version);
    format!("SnugWin-v{version}-win-x64-{}.zip", kind.suffix())
}

/// 从 `checksums.txt` 里找某个文件名的 SHA-256（对应 C# `ChecksumParser.TryFindSha256`）。
///
/// 每行形状是 `64 位十六进制 + 空白 + 文件名`（GitHub 的 `sha256sum` 格式，
/// 文件名前可能带 `*`，也可能带目录）；找到时返回大写的哈希。
pub fn try_find_sha256(checksums_text: &str, file_name: &str) -> Option<String> {
    if checksums_text.trim().is_empty() || file_name.trim().is_empty() {
        return None;
    }
    let target = path_file_name(file_name.trim());

    for raw_line in checksums_text.split('\n') {
        let line = raw_line.trim();
        if line.len() < 66 {
            continue;
        }
        // 哈希必须是前 64 个 ASCII 字符，第 65 个字符是空格或制表符。
        let separator = line.find([' ', '\t']);
        if separator != Some(64) {
            continue;
        }
        let hash = &line[..64];
        if !is_hex_64(hash) {
            continue;
        }
        let name = line[65..].trim().trim_start_matches('*');
        if path_file_name(name).eq_ignore_ascii_case(target) {
            return Some(hash.to_ascii_uppercase());
        }
    }
    None
}

fn is_hex_64(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// `Path.GetFileName` 的等价物（Windows 路径，`/` 也当分隔符）。
fn path_file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or("")
}

/// 解析 GitHub "latest release" JSON（对应 C# `GitHubReleaseParser.ParseLatestRelease`）。
///
/// 解析失败、不是对象、`tag_name` 为空都返回 `None`；附件缺名字或缺下载地址时跳过。
pub fn parse_latest_release(json: &str) -> Option<UpdateReleaseInfo> {
    if json.trim().is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(json).ok()?;
    let object = value.as_object()?;

    let tag = object.get("tag_name").and_then(Value::as_str).unwrap_or("").trim();
    if tag.is_empty() {
        return None;
    }
    let html_url = object.get("html_url").and_then(Value::as_str).unwrap_or("");
    let body = object.get("body").and_then(Value::as_str).unwrap_or("");

    let mut assets = Vec::new();
    if let Some(items) = object.get("assets").and_then(Value::as_array) {
        for item in items {
            let Some(item) = item.as_object() else {
                continue;
            };
            let name = item.get("name").and_then(Value::as_str).unwrap_or("");
            let download_url =
                item.get("browser_download_url").and_then(Value::as_str).unwrap_or("");
            // C# 只在 TryGetInt64 成功时取 size，否则按 0。
            let size = item.get("size").and_then(Value::as_i64).unwrap_or(0);
            if !name.is_empty() && !download_url.is_empty() {
                assets.push(UpdateAssetInfo::new(name, download_url, size));
            }
        }
    }

    Some(UpdateReleaseInfo {
        tag_name: tag.to_string(),
        normalized_version: normalize(tag),
        html_url: html_url.to_string(),
        body: body.to_string(),
        assets,
    })
}

/// 开机启动任务（对应 C# `StartupTaskDefinition`）。
pub const TASK_NAME: &str = "SnugWinAutoStart";
pub const STARTUP_DELAY: &str = "PT20S";
/// 静默启动参数。
pub const MINIMIZED_ARG: &str = "--minimized";

/// 生成计划任务的 XML（对应 C# `StartupTaskDefinition.BuildTaskXml`）。
///
/// `working_directory` 缺省时取可执行文件所在目录；XML 特殊字符会转义。
pub fn build_task_xml(exe_path: &str, working_directory: Option<&str>) -> String {
    let safe_exe = xml_escape(exe_path);
    let directory = working_directory.map(str::to_string).unwrap_or_else(|| parent_dir(exe_path));
    let safe_dir = xml_escape(&directory);
    let safe_args = xml_escape(MINIMIZED_ARG);

    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.3" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>SnugWin UU远程手机竖屏伴侣开机静默启动</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <Delay>{STARTUP_DELAY}</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{safe_exe}</Command>
      <Arguments>{safe_args}</Arguments>
      <WorkingDirectory>{safe_dir}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>"#
    )
}

/// 对应 C# `SecurityElement.Escape`。
fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// `Path.GetDirectoryName` 的等价物（Windows 路径）。
fn parent_dir(path: &str) -> String {
    match path.rfind(['\\', '/']) {
        None => String::new(),
        Some(0) => path[..1].to_string(),
        Some(index) => {
            let head = &path[..index];
            if head.ends_with(':') {
                // "C:\a.exe" → "C:\"
                path[..index + 1].to_string()
            } else {
                head.to_string()
            }
        }
    }
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// 标准 SHA-256。
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_length = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());

    for block in message.chunks_exact(64) {
        let mut schedule = [0u32; 64];
        for (index, chunk) in block.chunks_exact(4).enumerate() {
            schedule[index] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(choose)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(majority);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

/// SHA-256 的十六进制大写串（C# `Convert.ToHexString`）。
pub fn sha256_hex(data: &[u8]) -> String {
    sha256(data).iter().map(|byte| format!("{byte:02X}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 转写自 C# `UpdateAndStartupTests.AppVersionHelper_ComparesSemVerCleanly`。
    #[test]
    fn app_version_helper_compares_semver_cleanly() {
        let cases = [
            ("v1.1.2", "1.1.1+8fc71d4", true),
            ("v1.2.0", "1.1.9", true),
            ("v1.1.1", "1.1.1+abc", false),
            ("v1.1.0", "1.1.1", false),
            ("invalid", "1.1.0", false),
        ];
        for (candidate, current, expected) in cases {
            assert_eq!(is_newer(candidate, current), expected, "IsNewer({candidate:?}, {current:?})");
        }
    }

    #[test]
    fn normalize_strips_prefix_and_suffixes() {
        assert_eq!(normalize(""), "0.0.0");
        assert_eq!(normalize("   "), "0.0.0");
        assert_eq!(normalize("v1.2.3"), "1.2.3");
        assert_eq!(normalize("V1.2.3"), "1.2.3");
        assert_eq!(normalize(" 1.2.3 "), "1.2.3");
        assert_eq!(normalize("1.2.3+build.9"), "1.2.3");
        assert_eq!(normalize("v1.2.3-beta+abc"), "1.2.3");
        assert_eq!(normalize("v"), "0.0.0", "只有前缀时按空处理");
    }

    #[test]
    fn semver_parsing_follows_version_rules() {
        assert_eq!(try_parse_semver("v1.2"), Some((1, 2, 0, 0)));
        assert_eq!(try_parse_semver("1.2.3.4"), Some((1, 2, 3, 4)));
        assert_eq!(try_parse_semver("1"), None, "C# Version 至少两段");
        assert_eq!(try_parse_semver("1.2.3.4.5"), None);
        assert_eq!(try_parse_semver("1.x"), None);
        // C# 的 Normalize 会把空串变成 "0.0.0"，所以空输入也算能解析。
        assert_eq!(try_parse_semver(""), Some((0, 0, 0, 0)));

        // 当前版本读不出来时，能读出来的候选算"更新"。
        assert!(is_newer("1.0.0", "not-a-version"));
    }

    #[test]
    fn date_versions_order_revisions_dates_and_legacy_releases() {
        for (candidate, current, newer) in [
            ("v2026.12.8", "1.5.0", true),
            ("v1.5.1", "2026.12.8", false),
            ("2026.12.8.0", "2026.12.8", false),
            ("2026.12.8+1", "2026.12.8", true),
            ("2026.12.8+2", "2026.12.8+1", true),
            ("2026.12.8+10", "2026.12.8+9", true),
            ("2026.12.9", "2026.12.8+65535", true),
            ("2027.1.1", "2026.12.31+9", true),
            ("2026.12.1", "2026.11.30+9", true),
            ("2026.2.29", "2026.2.28", false),
            ("2026.12.8+65536", "2026.12.8", false),
            ("10000.1.1", "2026.12.8", false),
        ] {
            assert_eq!(is_newer(candidate, current), newer, "{candidate} / {current}");
        }
        assert_eq!(normalize("v2026.12.8+0"), "2026.12.8");
        assert_eq!(normalize("v2026.12.8+2"), "2026.12.8+2");
        assert_eq!(normalize("v2026.12.8.2"), "2026.12.8+2");
        assert_eq!(normalize("v2026.12.8+build.2"), "2026.12.8");
        assert_eq!(normalize("1.5.0+2"), "1.5.0");
    }

    /// 转写自 C# `UpdateAndStartupTests.AppVersionHelper_FormatsAssetName`。
    #[test]
    fn app_version_helper_formats_asset_name() {
        assert_eq!(
            preferred_asset_name("v1.2.0", ReleasePackageKind::SelfContained),
            "SnugWin-v1.2.0-win-x64-selfcontained.zip"
        );
        assert_eq!(
            preferred_asset_name("1.2.0", ReleasePackageKind::FrameworkDependent),
            "SnugWin-v1.2.0-win-x64-frameworkdependent.zip"
        );
    }

    /// 转写自 C# `UpdateAndStartupTests.ChecksumParser_FindsMatchingHashCaseInsensitive`。
    #[test]
    fn checksum_parser_finds_matching_hash_case_insensitive() {
        let text = "643AD866A8BA65A214BD8AE7239EA338174BD127629013055195B418BC6E598F  SnugWin-v1.1.1-win-x64-frameworkdependent.zip\n\
                    a6e8201c5d361a05cd5003e309891c8edc64c59d6e06d1603abff7dfba7a0214  dist/SnugWin-v1.1.1-win-x64-selfcontained.zip\n";

        assert_eq!(
            try_find_sha256(text, "snugwin-v1.1.1-win-x64-selfcontained.zip"),
            Some("A6E8201C5D361A05CD5003E309891C8EDC64C59D6E06D1603ABFF7DFBA7A0214".to_string())
        );
        assert_eq!(try_find_sha256(text, "missing.zip"), None);
        // `sha256sum` 的二进制模式标记（*）与反斜杠路径也要能认出来。
        let starred = "0000000000000000000000000000000000000000000000000000000000000000 *C:\\dist\\SnugWin.zip\n";
        assert_eq!(
            try_find_sha256(starred, "SnugWin.zip"),
            Some("0".repeat(64))
        );
        // 不是 64 位十六进制的行直接跳过。
        let malformed = "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz  SnugWin.zip\n";
        assert_eq!(try_find_sha256(malformed, "SnugWin.zip"), None);
    }

    /// 转写自 C# `UpdateAndStartupTests.GitHubReleaseParser_ParsesLatestReleaseJson`。
    #[test]
    fn github_release_parser_parses_latest_release_json() {
        let json = r###"{
          "tag_name": "v1.2.0",
          "html_url": "https://github.com/nicocart/snug-win/releases/tag/v1.2.0",
          "body": "## Changes\n- Added auto update",
          "assets": [
            {
              "name": "SnugWin-v1.2.0-win-x64-selfcontained.zip",
              "browser_download_url": "https://example.invalid/self.zip",
              "size": 76000000
            },
            {
              "name": "checksums.txt",
              "browser_download_url": "https://example.invalid/checksums.txt",
              "size": 325
            }
          ]
        }"###;

        let info = parse_latest_release(json).expect("应能解析");
        assert_eq!(info.tag_name, "v1.2.0");
        assert_eq!(info.normalized_version, "1.2.0");
        assert_eq!(info.assets.len(), 2);
        assert_eq!(info.assets[1].name, "checksums.txt");
        assert_eq!(info.assets[0].size, 76_000_000);
    }

    #[test]
    fn github_release_parser_rejects_bad_input() {
        assert_eq!(parse_latest_release(""), None);
        assert_eq!(parse_latest_release("not json"), None);
        assert_eq!(parse_latest_release("[]"), None, "根节点必须是对象");
        assert_eq!(parse_latest_release("{\"tag_name\":\"  \"}"), None, "tag 为空");
        // 没有 assets 时返回空列表。
        let info = parse_latest_release("{\"tag_name\":\"v2.0.0\"}").expect("parse");
        assert!(info.assets.is_empty());
        assert_eq!(info.normalized_version, "2.0.0");
    }

    /// Unlike the upstream task, the GUI is never elevated automatically at logon.
    #[test]
    fn startup_task_definition_builds_expected_xml() {
        let xml = build_task_xml(r"C:\Tools\Snug & Win\SnugWin.App.exe", None);

        assert!(xml.starts_with(r#"<?xml version="1.0" encoding="UTF-16"?>"#));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(xml.contains("<Delay>PT20S</Delay>"));
        assert!(!xml.contains("HighestAvailable"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        // & 要转义，否则 XML 不合法。
        assert!(xml.contains(r"<Command>C:\Tools\Snug &amp; Win\SnugWin.App.exe</Command>"));
        assert!(xml.contains(&format!("<Arguments>{MINIMIZED_ARG}</Arguments>")));
        // 工作目录默认取可执行文件所在目录。
        assert!(xml.contains(r"<WorkingDirectory>C:\Tools\Snug &amp; Win</WorkingDirectory>"));
        assert_eq!(TASK_NAME, "SnugWinAutoStart");
    }

    #[test]
    fn startup_task_definition_honours_working_directory_and_escapes_quotes() {
        let xml = build_task_xml("C:\\a\"b\\app.exe", Some("D:\\it's"));
        assert!(xml.contains("C:\\a&quot;b\\app.exe"));
        assert!(xml.contains("D:\\it&apos;s"));
    }

    #[test]
    fn parent_dir_matches_windows_get_directory_name() {
        assert_eq!(parent_dir(r"C:\Tools\app.exe"), r"C:\Tools");
        assert_eq!(parent_dir(r"C:\app.exe"), r"C:\");
        assert_eq!(parent_dir("app.exe"), "");
        assert_eq!(parent_dir(r"C:\a/b.exe"), r"C:\a");
    }
}
