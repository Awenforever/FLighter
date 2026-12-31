//! Update-check helpers shared by the UI and tests.
//!
//! Pure logic only: version ordering, GitHub release JSON parsing, checksum
//! lookup and a small SHA-256 implementation used to verify downloaded
//! installers before they are launched. Network and file I/O live in
//! `flighter-win::update` so this module stays testable everywhere.

use std::cmp::Ordering;

use serde_json::Value;

/// GitHub REST endpoint for the newest published release.
pub const RELEASES_LATEST_URL: &str =
    "https://api.github.com/repos/Awenforever/FLighter/releases/latest";

/// Human-readable releases page (used by the UI when offline/errors occur).
pub const RELEASES_PAGE_URL: &str = "https://github.com/Awenforever/FLighter/releases";

/// Parsed information about a published release that FLighter can install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateRelease {
    pub tag: String,
    pub version: (u64, u64, u64),
    pub html_url: String,
    pub installer_name: String,
    pub installer_url: String,
    pub sums_url: String,
}

/// Parse `v1.2.3`, `1.2.3` or `1.2.3-rc1` into a numeric triple.
#[must_use]
pub fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let trimmed = text.trim();
    let trimmed = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let core = trimmed.split(['-', '+', ' ']).next()?;
    let parts: Vec<&str> = core.split('.').collect();
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut nums = [0_u64; 3];
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.chars().all(|ch| ch.is_ascii_digit()) {
            return None;
        }
        nums[index] = part.parse().ok()?;
    }
    Some((nums[0], nums[1], nums[2]))
}

/// True when `latest` is a strictly newer semantic version than `current`.
#[must_use]
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

/// Compare two version strings; `None` when either cannot be parsed.
#[must_use]
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    Some(parse_version(a)?.cmp(&parse_version(b)?))
}

/// Parse a GitHub `GET /releases/latest` body and select the Windows installer
/// and checksum assets. Non-Windows assets are ignored.
pub fn parse_release_json(body: &str) -> Result<UpdateRelease, String> {
    let value: Value =
        serde_json::from_str(body).map_err(|error| format!("invalid release JSON: {error}"))?;
    let tag = value
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .ok_or_else(|| "release has no tag_name".to_string())?
        .to_string();
    let version = parse_version(&tag).ok_or_else(|| format!("unrecognized release tag: {tag}"))?;
    let html_url = value
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("https://github.com/Awenforever/FLighter/releases")
        .to_string();
    let assets = value
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| "release has no assets list".to_string())?;
    let mut installer: Option<(String, String)> = None;
    let mut sums_url: Option<String> = None;
    for asset in assets {
        let Some(name) = asset.get("name").and_then(Value::as_str) else {
            continue;
        };
        let Some(url) = asset.get("browser_download_url").and_then(Value::as_str) else {
            continue;
        };
        if name.ends_with("-win64-setup.exe") && !name.contains('/') {
            installer = Some((name.to_string(), url.to_string()));
        } else if name == "SHA256SUMS.txt" {
            sums_url = Some(url.to_string());
        }
    }
    let (installer_name, installer_url) =
        installer.ok_or_else(|| "release has no Windows installer asset".to_string())?;
    let sums_url = sums_url.ok_or_else(|| "release has no SHA256SUMS.txt asset".to_string())?;
    Ok(UpdateRelease {
        tag,
        version,
        html_url,
        installer_name,
        installer_url,
        sums_url,
    })
}

/// Find the SHA-256 for `asset_name` in a `SHA256SUMS.txt` file
/// (`<64 hex>  <name>` or `<64 hex> *<name>`).
#[must_use]
pub fn parse_checksum(text: &str, asset_name: &str) -> Option<String> {
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(hash) = fields.next() else {
            continue;
        };
        let Some(name) = fields.next() else {
            continue;
        };
        if name.trim_start_matches('*') == asset_name
            && hash.len() == 64
            && hash.chars().all(|ch| ch.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// Lower-case hexadecimal SHA-256 digest of `data` (FIPS 180-4).
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in message.as_chunks::<64>().0 {
        let mut w = [0_u32; 64];
        for (index, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[index] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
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
    let mut out = String::with_capacity(64);
    for word in state {
        use std::fmt::Write as _;
        let _ = write!(out, "{word:08x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b"The quick brown fox jumps over the lazy dog"),
            "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
        );
    }

    #[test]
    fn version_ordering_handles_v_prefix_and_suffixes() {
        assert!(is_newer("v1.0.1", "1.0.0"));
        assert!(is_newer("1.1.0", "v1.0.9"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.9", "1.0.0"));
        assert!(is_newer("1.2.3-rc1", "1.2.2"));
        assert_eq!(compare_versions("v2.0", "1.9.9"), Some(Ordering::Greater));
        assert!(parse_version("not-a-version").is_none());
    }

    #[test]
    fn parses_release_json_and_selects_windows_installer() {
        let body = r#"{
            "tag_name": "v1.2.0",
            "html_url": "https://github.com/Awenforever/FLighter/releases/tag/v1.2.0",
            "assets": [
                {"name": "FLighter-1.2.0-win64-portable.zip", "browser_download_url": "https://example.invalid/portable.zip"},
                {"name": "FLighter-1.2.0-win64-setup.exe", "browser_download_url": "https://example.invalid/setup.exe"},
                {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.invalid/SHA256SUMS.txt"}
            ]
        }"#;
        let release = parse_release_json(body).unwrap();
        assert_eq!(release.tag, "v1.2.0");
        assert_eq!(release.version, (1, 2, 0));
        assert_eq!(release.installer_name, "FLighter-1.2.0-win64-setup.exe");
        assert_eq!(release.installer_url, "https://example.invalid/setup.exe");
        assert_eq!(release.sums_url, "https://example.invalid/SHA256SUMS.txt");
        assert!(parse_release_json("{}").is_err());
    }

    #[test]
    fn checksum_lookup_matches_only_the_requested_asset() {
        let sums = "\
aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  FLighter-1.0.0-win64-setup.exe\n\
BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB *FLighter-1.0.0-win64-portable.zip\n";
        assert_eq!(
            parse_checksum(sums, "FLighter-1.0.0-win64-setup.exe").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(
            parse_checksum(sums, "FLighter-1.0.0-win64-portable.zip").as_deref(),
            Some("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb")
        );
        assert!(parse_checksum(sums, "other.exe").is_none());
    }
}
