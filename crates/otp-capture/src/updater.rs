//! Built-in silent periodic auto-updater targeting GitHub Releases.
//!
//! Follows the `sofyanol` release standard: checks `/releases/latest`, streams downloads
//! to a `.tmp` file, atomically renames, and runs the single NSIS installer silently (`/S`).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

pub const DEFAULT_RELEASE_API: &str =
    "https://api.github.com/repos/sofyanol/keymail/releases/latest";
pub const SETUP_ASSET_NAME: &str = "KeyMail-Setup.exe";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub download_url: Option<String>,
    pub release_url: Option<String>,
    pub release_notes: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: Option<String>,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

/// Parses a semantic version string like `"v0.4.22"` or `"0.4.22-beta.1"` into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let core = cleaned.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` when `latest_tag` represents a strictly newer version than `current`.
pub fn is_newer_version(current: &str, latest_tag: &str) -> bool {
    match (parse_semver(current), parse_semver(latest_tag)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

/// Queries the GitHub Releases API for the latest `sofyanol/keymail` release.
pub async fn check_latest_release(current_version: &str) -> Result<UpdateCheckResult, String> {
    // `otp-capture` is a standalone host-agnostic crate and cannot depend on `flectar-mail-core`.
    #[allow(clippy::disallowed_methods)]
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent(format!("KeyMail-Updater/{current_version}"))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .get(DEFAULT_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("GitHub API returned HTTP {}", resp.status()));
    }

    let body = resp
        .text()
        .await
        .map_err(|e| format!("Failed reading release response: {e}"))?;
    let release: GithubRelease =
        serde_json::from_str(&body).map_err(|e| format!("Invalid release JSON: {e}"))?;

    let latest_version = release.tag_name.trim_start_matches(['v', 'V']).to_owned();
    let update_available = is_newer_version(current_version, &release.tag_name);
    let download_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(SETUP_ASSET_NAME))
        .or_else(|| {
            release
                .assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with("-setup.exe"))
        })
        .map(|a| a.browser_download_url.clone());

    Ok(UpdateCheckResult {
        current_version: current_version.to_owned(),
        latest_version,
        update_available,
        download_url,
        release_url: release.html_url,
        release_notes: release.body,
    })
}

/// Downloads the single setup installer to `<temp>\KeyMail-Setup.exe.tmp`,
/// atomically renames it, and launches silent install (`/S`).
pub async fn download_and_silent_install(download_url: &str) -> Result<PathBuf, String> {
    if !download_url.starts_with("https://") {
        return Err("Refusing to download update over non-HTTPS URL".to_owned());
    }
    // `otp-capture` is a standalone host-agnostic crate and cannot depend on `flectar-mail-core`.
    #[allow(clippy::disallowed_methods)]
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent("KeyMail-Updater")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let resp = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Download returned HTTP {}", resp.status()));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading update bytes: {e}"))?;
    if bytes.len() < 100_000 {
        return Err("Downloaded installer is unexpectedly small — aborting.".to_owned());
    }

    let temp_dir = std::env::temp_dir();
    let tmp_path = temp_dir.join(format!("{SETUP_ASSET_NAME}.tmp"));
    let final_path = temp_dir.join(SETUP_ASSET_NAME);

    std::fs::write(&tmp_path, &bytes).map_err(|e| format!("Write temp failed: {e}"))?;
    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&tmp_path, &final_path).map_err(|e| format!("Atomic rename failed: {e}"))?;

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new(&final_path)
            .arg("/S")
            .spawn()
            .map_err(|e| format!("Failed to start silent installer: {e}"))?;
    }

    Ok(final_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags_accurately() {
        assert_eq!(parse_semver("v0.4.22"), Some((0, 4, 22)));
        assert_eq!(parse_semver("0.4.21"), Some((0, 4, 21)));
        assert!(is_newer_version("0.4.21", "v0.4.22"));
        assert!(is_newer_version("0.4.21", "v0.5.0"));
        assert!(is_newer_version("0.4.21", "v1.0.0"));
        assert!(!is_newer_version("0.4.21", "v0.4.21"));
        assert!(!is_newer_version("0.4.22", "v0.4.21"));
    }
}
