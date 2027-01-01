//! On-demand GitHub release checker for Cutie Linux.
//!
//! Queries `https://api.github.com/repos/STIWARTs/Island/releases/latest`
//! using system `curl` (no extra Rust TLS/HTTP crates). Never polls at rest;
//! runs only once shortly after startup and when the user clicks "Check now".

use serde::Deserialize;
use std::process::Command;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASES_API_URL: &str = "https://api.github.com/repos/STIWARTs/Island/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/STIWARTs/Island/releases";
const ALLOWED_RELEASE_PREFIX: &str = "https://github.com/STIWARTs/Island/releases";
const USER_AGENT: &str = concat!(
    "Cutie/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/STIWARTs/Island)"
);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateStatus {
    pub available: bool,
    pub latest_version: String,
    pub release_url: String,
    pub message: String,
}

#[derive(Deserialize)]
struct GithubRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    html_url: String,
}

/// Parse a `major.minor.patch` version string (optional leading `v` or `-suffix`).
pub fn parse_semver(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Return true if `latest` is strictly newer than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Ensure a release URL points strictly to this repository's GitHub Releases.
pub fn is_allowed_release_url(url: &str) -> bool {
    !url.is_empty()
        && url.len() <= 512
        && url.starts_with(ALLOWED_RELEASE_PREFIX)
        && !url.bytes().any(|b| b < 0x20 || b == 0x7f)
}

/// Parse a GitHub `/releases/latest` JSON payload against `current_version`.
pub fn parse_release_response(body: &str, current_version: &str) -> Result<UpdateStatus, String> {
    let rel: GithubRelease =
        serde_json::from_str(body).map_err(|e| format!("Invalid GitHub response: {e}"))?;
    let latest_clean = rel
        .tag_name
        .trim()
        .strip_prefix('v')
        .unwrap_or(rel.tag_name.trim())
        .to_string();
    if parse_semver(&latest_clean).is_none() {
        return Err("No valid release version found".to_string());
    }
    let release_url = if is_allowed_release_url(&rel.html_url) {
        rel.html_url
    } else {
        RELEASES_PAGE_URL.to_string()
    };
    let available = is_newer(&latest_clean, current_version);
    let message = if available {
        format!("Update v{latest_clean} available")
    } else {
        "Up to date".to_string()
    };
    Ok(UpdateStatus {
        available,
        latest_version: latest_clean,
        release_url,
        message,
    })
}

/// Fetch the latest release metadata from GitHub Releases over HTTPS via `curl`.
pub fn check_latest_release() -> Result<UpdateStatus, String> {
    let output = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--max-time",
            "8",
            "--max-filesize",
            "262144",
            "--user-agent",
            USER_AGENT,
            "--header",
            "Accept: application/vnd.github+json",
            "--write-out",
            "\n%{http_code}",
            "--",
            RELEASES_API_URL,
        ])
        .output()
        .map_err(|_| "curl unavailable".to_string())?;
    if !output.status.success() {
        return Err("Could not reach GitHub".to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (body, code_str) = text
        .rsplit_once('\n')
        .ok_or_else(|| "Empty response from GitHub".to_string())?;
    match code_str.trim().parse::<u16>().unwrap_or(0) {
        200 => parse_release_response(body, CURRENT_VERSION),
        403 | 429 => Err("GitHub rate limit reached".to_string()),
        404 => Err("No releases published".to_string()),
        code => Err(format!("GitHub returned HTTP {code}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_comparison() {
        assert_eq!(parse_semver("v0.2.34"), Some((0, 2, 34)));
        assert_eq!(parse_semver("1.3.0-rc1"), Some((1, 3, 0)));
        assert_eq!(parse_semver("0.3"), Some((0, 3, 0)));
        assert_eq!(parse_semver("bad"), None);
        assert_eq!(parse_semver("1.2.3.4"), None);

        assert!(is_newer("v0.2.35", "0.2.34"));
        assert!(is_newer("0.3.0", "0.2.99"));
        assert!(!is_newer("v0.2.34", "0.2.34"));
        assert!(!is_newer("v0.2.33", "0.2.34"));
    }

    #[test]
    fn release_url_validation_rejects_external_hosts() {
        assert!(is_allowed_release_url(
            "https://github.com/STIWARTs/Island/releases/tag/v0.2.35"
        ));
        assert!(!is_allowed_release_url("https://example.com/evil"));
        assert!(!is_allowed_release_url("javascript:alert(1)"));
    }

    #[test]
    fn parses_newer_and_current_github_releases() {
        let newer = r#"{"tag_name":"v0.2.35","html_url":"https://github.com/STIWARTs/Island/releases/tag/v0.2.35"}"#;
        let st = parse_release_response(newer, "0.2.34").unwrap();
        assert!(st.available);
        assert_eq!(st.latest_version, "0.2.35");
        assert_eq!(st.message, "Update v0.2.35 available");

        let same = r#"{"tag_name":"v0.2.34","html_url":"https://evil.example/x"}"#;
        let st2 = parse_release_response(same, "0.2.34").unwrap();
        assert!(!st2.available);
        assert_eq!(st2.release_url, RELEASES_PAGE_URL);
        assert_eq!(st2.message, "Up to date");
    }
}
