use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Once};
use std::time::Duration;

static CRYPTO_INIT: Once = Once::new();

const GITHUB_API_BASE: &str = "https://api.github.com";
const MAX_API_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ETAG_CACHE_ENTRIES: usize = 256;

pub fn ensure_crypto_provider() {
    CRYPTO_INIT.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[derive(Clone)]
struct CachedApiResponse {
    etag: String,
    body: Arc<[u8]>,
}

/// Lightweight GitHub REST API client built directly on `reqwest` + `serde_json`
/// with bounded `ETag` / `If-None-Match` conditional caching (`304 Not Modified`
/// responses do not count against GitHub's hourly rate limit).
#[derive(Clone)]
pub struct GithubClient {
    http: reqwest::Client,
    token: Option<Arc<str>>,
    api_base: Arc<str>,
    etag_cache: Arc<Mutex<HashMap<String, CachedApiResponse>>>,
}

impl GithubClient {
    pub fn new(
        token: Option<&str>,
        connect_timeout: Duration,
        request_timeout: Duration,
    ) -> Result<Self> {
        Self::with_base_url(GITHUB_API_BASE, token, connect_timeout, request_timeout)
    }

    pub(crate) fn with_base_url(
        api_base: &str,
        token: Option<&str>,
        connect_timeout: Duration,
        request_timeout: Duration,
    ) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent("appimage-hub")
            .connect_timeout(connect_timeout)
            .timeout(request_timeout)
            .redirect(reqwest::redirect::Policy::limited(5))
            .build()
            .context("failed to build GitHub HTTP client")?;
        let token = token
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(Arc::<str>::from);
        Ok(Self {
            http,
            token,
            api_base: Arc::from(api_base.trim_end_matches('/')),
            etag_cache: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.api_base, path);
        let cached = self
            .etag_cache
            .lock()
            .ok()
            .and_then(|cache| cache.get(&url).cloned());

        let mut req = self
            .http
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(ref token) = self.token {
            req = req.bearer_auth(token);
        }
        if let Some(ref entry) = cached {
            req = req.header(reqwest::header::IF_NONE_MATCH, &entry.etag);
        }

        let resp = req
            .send()
            .await
            .with_context(|| format!("GitHub API request failed: {path}"))?;
        let status = resp.status();

        if status == reqwest::StatusCode::NOT_MODIFIED {
            if let Some(entry) = cached {
                return serde_json::from_slice(&entry.body)
                    .with_context(|| format!("failed to parse cached GitHub response for {path}"));
            }
        }

        let etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);

        if resp
            .content_length()
            .is_some_and(|len| len > MAX_API_RESPONSE_BYTES as u64)
        {
            anyhow::bail!("GitHub API response exceeded size limit for {path}");
        }

        use futures_util::StreamExt as _;
        let mut stream = resp.bytes_stream();
        let mut body = Vec::new();
        while let Some(chunk) = stream.next().await {
            let chunk =
                chunk.with_context(|| format!("failed reading GitHub API body for {path}"))?;
            if body.len().saturating_add(chunk.len()) > MAX_API_RESPONSE_BYTES {
                anyhow::bail!("GitHub API response exceeded size limit for {path}");
            }
            body.extend_from_slice(&chunk);
        }

        if !status.is_success() {
            let api_msg = serde_json::from_slice::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| {
                    v.get("message")
                        .and_then(|m| m.as_str())
                        .map(str::to_string)
                });
            match api_msg {
                Some(msg) => anyhow::bail!("GitHub API returned {status}: {msg}"),
                None => anyhow::bail!("GitHub API returned {status} for {path}"),
            }
        }

        let parsed = serde_json::from_slice::<T>(&body)
            .with_context(|| format!("failed to parse GitHub API JSON for {path}"))?;

        if let Some(etag) = etag {
            if let Ok(mut cache) = self.etag_cache.lock() {
                if cache.len() >= MAX_ETAG_CACHE_ENTRIES && !cache.contains_key(&url) {
                    cache.clear();
                }
                cache.insert(
                    url,
                    CachedApiResponse {
                        etag,
                        body: Arc::from(body),
                    },
                );
            }
        }

        Ok(parsed)
    }

    pub async fn latest_release(&self, owner: &str, repo: &str) -> Result<GithubRelease> {
        let path = format!(
            "/repos/{}/{}/releases/latest",
            encode_path_segment(owner),
            encode_path_segment(repo)
        );
        self.get_json(&path).await
    }

    pub async fn release_by_tag(
        &self,
        owner: &str,
        repo: &str,
        tag: &str,
    ) -> Result<GithubRelease> {
        let path = format!(
            "/repos/{}/{}/releases/tags/{}",
            encode_path_segment(owner),
            encode_path_segment(repo),
            encode_path_segment(tag)
        );
        self.get_json(&path).await
    }

    pub async fn release_asset(
        &self,
        owner: &str,
        repo: &str,
        asset_id: u64,
    ) -> Result<GithubReleaseAsset> {
        let path = format!(
            "/repos/{}/{}/releases/assets/{asset_id}",
            encode_path_segment(owner),
            encode_path_segment(repo)
        );
        self.get_json(&path).await
    }

    pub async fn commit_sha(&self, owner: &str, repo: &str, git_ref: &str) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct CommitResponse {
            sha: String,
        }
        let path = format!(
            "/repos/{}/{}/commits/{}",
            encode_path_segment(owner),
            encode_path_segment(repo),
            encode_path_segment(git_ref)
        );
        let commit: CommitResponse = self.get_json(&path).await?;
        Ok(commit.sha)
    }
}

fn encode_path_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(&mut out, "%{byte:02X}");
        }
    }
    out
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GithubRelease {
    pub tag_name: String,
    #[serde(default)]
    pub target_commitish: String,
    #[serde(default)]
    pub assets: Vec<GithubReleaseAsset>,
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct GithubReleaseAsset {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    pub browser_download_url: String,
    #[serde(default)]
    pub digest: Option<String>,
    #[serde(default)]
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag: String,
    pub download_url: String,
    pub commit_hash: String,
    /// Size reported by the GitHub release, used as an early sanity bound.
    pub asset_size: u64,
    /// `<asset>.sha256` / `<asset>.sha256sum` published in the same release.
    pub checksum_url: Option<String>,
}

/// True when `checksum_name` is the published digest for `asset_name`.
fn is_checksum_for_asset(checksum_name: &str, asset_name: &str) -> bool {
    let lower = checksum_name.to_lowercase();
    lower == format!("{}.sha256", asset_name.to_lowercase())
        || lower == format!("{}.sha256sum", asset_name.to_lowercase())
}

fn normalize_repo(repo: &str) -> Result<(String, String)> {
    let mut s = repo.trim().trim_end_matches('/').to_string();
    if s.is_empty() {
        anyhow::bail!("repo must be in 'owner/repo' format");
    }
    for prefix in ["https://github.com/", "http://github.com/", "github.com/"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.to_string();
            break;
        }
    }
    let s = s.trim_end_matches('/');
    let s = s.strip_suffix(".git").unwrap_or(s);
    let s = s.split("/releases").next().unwrap_or(s);
    let mut parts = s.split('/').filter(|p| !p.is_empty());
    let owner = parts
        .next()
        .context("repo must be in 'owner/repo' format")?;
    let name = parts
        .next()
        .context("repo must be in 'owner/repo' format")?;
    Ok((owner.to_string(), name.to_string()))
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct GithubAssetInfo {
    pub name: String,
    pub size: u64,
    pub download_url: String,
}

/// Determines if an asset filename is a genuine AppImage executable binary,
/// excluding checksums, signatures, blockmaps, and update metadata files.
pub fn is_valid_appimage_asset(name: &str) -> bool {
    let lower = name.to_lowercase();

    // Must end with .appimage
    if !lower.ends_with(".appimage") {
        return false;
    }

    // Must not be a hash, checksum, or signature file
    let invalid_suffixes = [
        ".zsync",
        ".sha256",
        ".sha512",
        ".sha1",
        ".md5",
        ".asc",
        ".sig",
        ".signature",
        ".torrent",
        ".txt",
        ".json",
        ".yaml",
        ".yml",
        ".blockmap",
    ];
    for suffix in &invalid_suffixes {
        if lower.ends_with(suffix) {
            return false;
        }
    }

    true
}

/// Determines if a `.zip` release asset is a plausible Linux archive that might
/// wrap an `.AppImage` (e.g. `melonDS-1.0-appimage-x86_64.zip`).
///
/// Obvious non-Linux platform zips (Windows, macOS, Android, source bundles) are
/// filtered out before probing the remote ZIP Central Directory.
pub fn is_candidate_zip_asset(name: &str) -> bool {
    let lower = name.to_lowercase();
    if !lower.ends_with(".zip") {
        return false;
    }

    let excluded_tokens = [
        "windows",
        "win32",
        "win64",
        "win-x64",
        "win_x64",
        "win-arm",
        "win_arm",
        "msvc",
        "mingw",
        "macos",
        "darwin",
        "osx",
        "apple",
        "universal-mac",
        "android",
        "ios",
        "freebsd",
        "netbsd",
        "openbsd",
        "source",
        "sources",
        "src",
        "flatpak",
        "snap",
    ];
    for token in &excluded_tokens {
        if lower.contains(token) {
            return false;
        }
    }

    // Also exclude standalone "-win." / "_win." / "-win-" / "_win_" markers.
    for marker in ["-win.", "_win.", "-win-", "_win_"] {
        if lower.contains(marker) {
            return false;
        }
    }

    true
}

/// Scores an AppImage (or candidate `.zip`) asset filename based on how well it matches
/// the target system architecture and penalizes unwanted artifacts.
pub fn score_asset(name: &str, target_arch: &str) -> i32 {
    let lower = name.to_lowercase();
    let mut score = 100;

    // Prefer direct `.AppImage` binaries over `.zip` wrappers when both exist,
    // while favoring `.zip` archives that explicitly mention `appimage` or `linux`.
    if lower.ends_with(".zip") {
        if lower.contains("appimage") {
            score -= 5;
        } else if lower.contains("linux") {
            score -= 15;
        } else {
            score -= 25;
        }
    }

    // Check architecture matching
    match target_arch {
        "x86_64" => {
            if lower.contains("x86_64") || lower.contains("amd64") || lower.contains("x64") {
                score += 60;
            } else if lower.contains("aarch64")
                || lower.contains("arm64")
                || lower.contains("armhf")
                || lower.contains("armv7")
                || lower.contains("i686")
                || lower.contains("i386")
            {
                score -= 100;
            }
        }
        "aarch64" => {
            if lower.contains("aarch64") || lower.contains("arm64") {
                score += 60;
            } else if lower.contains("x86_64")
                || lower.contains("amd64")
                || lower.contains("x64")
                || lower.contains("i686")
                || lower.contains("i386")
            {
                score -= 100;
            }
        }
        _ => {
            if lower.contains(target_arch) {
                score += 60;
            }
        }
    }

    // Penalties for debug or development artifacts
    if lower.contains("debug") || lower.contains("dbg") || lower.contains("symbols") {
        score -= 50;
    }
    if lower.contains("untested") || lower.contains("sources") || lower.contains("devel") {
        score -= 30;
    }

    // Slight preference for standard release/stable names
    if lower.contains("stable") || lower.contains("release") {
        score += 10;
    }

    score
}

fn build_zip_probe_client() -> Option<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("appimage-manager")
        .connect_timeout(std::time::Duration::from_secs(10))
        .read_timeout(std::time::Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .ok()
}

/// Probes up to 8 candidate `.zip` release assets concurrently via HTTP Range
/// requests and returns only those whose ZIP Central Directory contains a valid
/// `.AppImage` entry.
async fn filter_verified_zip_assets<'a>(
    candidates: Vec<&'a GithubReleaseAsset>,
    shared_http: Option<&reqwest::Client>,
) -> Vec<&'a GithubReleaseAsset> {
    if candidates.is_empty() {
        return Vec::new();
    }
    let http = match shared_http {
        Some(client) => client.clone(),
        None => match build_zip_probe_client() {
            Some(client) => client,
            None => return Vec::new(),
        },
    };
    let futures = candidates.into_iter().take(8).map(|asset| {
        let http = http.clone();
        async move {
            if !asset.browser_download_url.starts_with("https://") {
                return None;
            }
            let url = asset.browser_download_url.as_str();
            if crate::zip_appimage::remote_zip_contains_appimage(&http, url, asset.size).await {
                Some(asset)
            } else {
                None
            }
        }
    });
    futures_util::future::join_all(futures)
        .await
        .into_iter()
        .flatten()
        .collect()
}

pub async fn fetch_available_appimages(
    client: &GithubClient,
    repo: &str,
) -> Result<Vec<GithubAssetInfo>> {
    fetch_available_appimages_with_http(client, None, repo).await
}

pub async fn fetch_available_appimages_with_http(
    client: &GithubClient,
    http: Option<&reqwest::Client>,
    repo: &str,
) -> Result<Vec<GithubAssetInfo>> {
    let (owner, name) = normalize_repo(repo)?;
    let release = client
        .latest_release(&owner, &name)
        .await
        .with_context(|| format!("failed to fetch latest release for {owner}/{name}"))?;

    let arch = std::env::consts::ARCH;
    let direct_assets: Vec<_> = release
        .assets
        .iter()
        .filter(|a| is_valid_appimage_asset(&a.name))
        .collect();

    let mut zip_candidates: Vec<_> = release
        .assets
        .iter()
        .filter(|a| {
            is_candidate_zip_asset(&a.name)
                && (direct_assets.is_empty() || a.name.to_lowercase().contains("appimage"))
        })
        .collect();
    zip_candidates.sort_by_key(|a| std::cmp::Reverse(score_asset(&a.name, arch)));

    let verified_zips = filter_verified_zip_assets(zip_candidates, http).await;

    let mut assets: Vec<GithubAssetInfo> = direct_assets
        .into_iter()
        .chain(verified_zips)
        .map(|a| GithubAssetInfo {
            name: a.name.clone(),
            size: a.size,
            download_url: a.browser_download_url.clone(),
        })
        .collect();

    // Sort by smart score descending, so best match is first in the list
    assets.sort_by_key(|a| std::cmp::Reverse(score_asset(&a.name, arch)));
    Ok(assets)
}

#[cfg(test)]
pub async fn fetch_latest_release(client: &GithubClient, repo: &str) -> Result<ReleaseInfo> {
    fetch_latest_release_with_selector(client, repo, None).await
}

fn looks_like_commit_hash(value: &str) -> bool {
    let value = value.trim();
    value.len() >= 7 && value.chars().all(|c| c.is_ascii_hexdigit())
}

async fn resolve_release_commit(
    client: &GithubClient,
    owner: &str,
    repo: &str,
    tag: &str,
    target_commitish: &str,
) -> Result<String> {
    // Some repositories use a full commit SHA as target_commitish.
    if looks_like_commit_hash(target_commitish) {
        return Ok(target_commitish.trim().to_string());
    }

    // Resolve the release tag to its commit. This is the authoritative path
    // for static tags such as "latest".
    if let Ok(sha) = client.commit_sha(owner, repo, tag).await {
        return Ok(sha);
    }

    // Fall back to target_commitish (usually a branch name) if the tag cannot
    // be resolved directly.
    let target = target_commitish.trim();
    if !target.is_empty() {
        return client
            .commit_sha(owner, repo, target)
            .await
            .with_context(|| {
                format!("failed to resolve release commit for {owner}/{repo} at {target}")
            });
    }

    anyhow::bail!("release {tag} has no resolvable commit hash")
}

pub async fn fetch_latest_release_with_selector(
    client: &GithubClient,
    repo: &str,
    manual_asset: Option<&str>,
) -> Result<ReleaseInfo> {
    fetch_latest_release_with_selector_and_http(client, None, repo, manual_asset).await
}

pub async fn fetch_latest_release_with_selector_and_http(
    client: &GithubClient,
    http: Option<&reqwest::Client>,
    repo: &str,
    manual_asset: Option<&str>,
) -> Result<ReleaseInfo> {
    let (owner, name) = normalize_repo(repo)?;

    let release = client
        .latest_release(&owner, &name)
        .await
        .with_context(|| format!("failed to fetch latest release for {owner}/{name}"))?;

    let arch = std::env::consts::ARCH;

    let direct_assets: Vec<_> = release
        .assets
        .iter()
        .filter(|a| is_valid_appimage_asset(&a.name))
        .collect();

    let mut zip_candidates: Vec<_> = release
        .assets
        .iter()
        .filter(|a| is_candidate_zip_asset(&a.name))
        .collect();
    zip_candidates.sort_by_key(|a| std::cmp::Reverse(score_asset(&a.name, arch)));

    fn find_matching_asset<'a>(
        assets: &[&'a GithubReleaseAsset],
        pref: &str,
    ) -> Option<&'a GithubReleaseAsset> {
        let pref_trimmed = pref.trim();
        assets
            .iter()
            .copied()
            .find(|a| a.name == pref_trimmed)
            .or_else(|| {
                assets
                    .iter()
                    .copied()
                    .find(|a| a.name.eq_ignore_ascii_case(pref_trimmed))
            })
            .or_else(|| {
                let pref_lower = pref_trimmed.to_lowercase();
                assets
                    .iter()
                    .copied()
                    .find(|a| a.name.to_lowercase().contains(&pref_lower))
            })
    }

    let selected_asset = if let Some(pref) = manual_asset.map(str::trim).filter(|p| !p.is_empty()) {
        if let Some(found) = find_matching_asset(&direct_assets, pref) {
            Some(found)
        } else if let Some(zip_match) = find_matching_asset(&zip_candidates, pref) {
            let verified = filter_verified_zip_assets(vec![zip_match], http).await;
            if let Some(found) = verified.into_iter().next() {
                Some(found)
            } else {
                anyhow::bail!(
                    "selected zip asset '{}' in release {} does not contain an AppImage",
                    zip_match.name,
                    release.tag_name
                );
            }
        } else {
            None
        }
    } else {
        None
    };

    let asset = match selected_asset {
        Some(found) => found,
        None => {
            let best_direct = direct_assets
                .iter()
                .copied()
                .max_by_key(|a| score_asset(&a.name, arch));
            if let Some(best) = best_direct.filter(|a| score_asset(&a.name, arch) >= 50) {
                best
            } else {
                let verified_zips = filter_verified_zip_assets(zip_candidates, http).await;
                direct_assets
                    .into_iter()
                    .chain(verified_zips)
                    .max_by_key(|a| score_asset(&a.name, arch))
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "no valid AppImage asset (or .zip containing an AppImage) found in release {}",
                            release.tag_name
                        )
                    })?
            }
        }
    };

    if !asset.browser_download_url.starts_with("https://") {
        anyhow::bail!(
            "refusing to download from a non-HTTPS URL: {}",
            asset.browser_download_url
        );
    }

    let checksum_url = release
        .assets
        .iter()
        .find(|candidate| {
            is_checksum_for_asset(&candidate.name, &asset.name)
                && candidate.browser_download_url.starts_with("https://")
        })
        .map(|candidate| candidate.browser_download_url.clone());

    let commit_hash = resolve_release_commit(
        client,
        &owner,
        &name,
        &release.tag_name,
        &release.target_commitish,
    )
    .await?;

    Ok(ReleaseInfo {
        tag: release.tag_name.clone(),
        download_url: asset.browser_download_url.clone(),
        commit_hash,
        asset_size: asset.size,
        checksum_url,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_asset_matches_its_appimage() {
        assert!(is_checksum_for_asset(
            "MyApp-1.0-x86_64.AppImage.sha256",
            "MyApp-1.0-x86_64.AppImage"
        ));
        assert!(is_checksum_for_asset(
            "myapp-1.0-x86_64.appimage.SHA256SUM",
            "MyApp-1.0-x86_64.AppImage"
        ));
        assert!(!is_checksum_for_asset(
            "Other.sha256",
            "MyApp-1.0-x86_64.AppImage"
        ));
        assert!(!is_checksum_for_asset(
            "MyApp-1.0-x86_64.AppImage",
            "MyApp-1.0-x86_64.AppImage"
        ));
    }

    #[test]
    fn normalize_repo_accepts_common_forms() -> Result<()> {
        let cases = [
            (
                "obsidianmd/obsidian-releases",
                ("obsidianmd", "obsidian-releases"),
            ),
            (
                "https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher",
                ("Heroic-Games-Launcher", "HeroicGamesLauncher"),
            ),
            (
                "https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher/releases",
                ("Heroic-Games-Launcher", "HeroicGamesLauncher"),
            ),
            (
                "https://github.com/Heroic-Games-Launcher/HeroicGamesLauncher/",
                ("Heroic-Games-Launcher", "HeroicGamesLauncher"),
            ),
            (
                "github.com/linuxdeploy/linuxdeploy.git",
                ("linuxdeploy", "linuxdeploy"),
            ),
        ];
        for (input, (o, n)) in cases {
            let got = normalize_repo(input)?;
            assert_eq!(got, (o.to_string(), n.to_string()), "input={input}");
        }
        Ok(())
    }

    #[test]
    fn test_is_valid_appimage_asset() {
        assert!(is_valid_appimage_asset("MyApp-1.0.0-x86_64.AppImage"));
        assert!(is_valid_appimage_asset("myapp.appimage"));
        assert!(is_valid_appimage_asset("Krita-5.2.2-x86_64-qt6.AppImage"));

        // Hashes, signatures, and zsync must be rejected
        assert!(!is_valid_appimage_asset(
            "MyApp-1.0.0-x86_64.AppImage.zsync"
        ));
        assert!(!is_valid_appimage_asset(
            "MyApp-1.0.0-x86_64.AppImage.sha256"
        ));
        assert!(!is_valid_appimage_asset("MyApp-1.0.0-x86_64.AppImage.asc"));
        assert!(!is_valid_appimage_asset("MyApp-1.0.0-x86_64.AppImage.sig"));
        assert!(!is_valid_appimage_asset(
            "MyApp-1.0.0-x86_64.AppImage.blockmap"
        ));
        assert!(!is_valid_appimage_asset("MyApp-1.0.0.tar.gz"));
        assert!(!is_valid_appimage_asset("MyApp.deb"));
    }

    #[test]
    fn commit_hash_detection_accepts_full_and_short_shas() {
        assert!(looks_like_commit_hash(
            "0123456789abcdef0123456789abcdef01234567"
        ));
        assert!(looks_like_commit_hash("0123456"));
        assert!(!looks_like_commit_hash("main"));
        assert!(!looks_like_commit_hash("latest"));
    }

    #[test]
    fn test_score_asset_architectures() {
        // On x86_64: x86_64 and amd64 score highest
        let x86_score = score_asset("MyApp-x86_64.AppImage", "x86_64");
        let amd64_score = score_asset("MyApp-amd64.AppImage", "x86_64");
        let aarch64_score = score_asset("MyApp-aarch64.AppImage", "x86_64");
        let debug_score = score_asset("MyApp-x86_64-debug.AppImage", "x86_64");

        assert!(x86_score > aarch64_score);
        assert!(amd64_score > aarch64_score);
        assert!(x86_score > debug_score);

        // On aarch64: aarch64 and arm64 score highest
        let arm_score = score_asset("MyApp-aarch64.AppImage", "aarch64");
        let arm64_score = score_asset("MyApp-arm64.AppImage", "aarch64");
        let intel_score = score_asset("MyApp-x86_64.AppImage", "aarch64");

        assert!(arm_score > intel_score);
        assert!(arm64_score > intel_score);
    }

    #[test]
    fn test_candidate_zip_asset_filtering_and_scoring() {
        assert!(is_candidate_zip_asset("melonDS-1.0-appimage-x86_64.zip"));
        assert!(is_candidate_zip_asset("melonDS-1.0-linux-x86_64.zip"));
        assert!(!is_candidate_zip_asset("melonDS-1.0-windows-x86_64.zip"));
        assert!(!is_candidate_zip_asset("melonDS-1.0-macOS-universal.zip"));
        assert!(!is_candidate_zip_asset("melonDS-1.0-win64.zip"));
        assert!(!is_candidate_zip_asset("melonDS-1.0-source.zip"));
        assert!(!is_candidate_zip_asset("melonDS-1.0-x86_64.AppImage"));

        // Direct AppImage beats .zip wrapper for the same arch, and appimage-named .zip beats generic .zip.
        let direct = score_asset("melonDS-1.0-x86_64.AppImage", "x86_64");
        let appimage_zip = score_asset("melonDS-1.0-appimage-x86_64.zip", "x86_64");
        let linux_zip = score_asset("melonDS-1.0-linux-x86_64.zip", "x86_64");
        assert!(direct > appimage_zip);
        assert!(appimage_zip > linux_zip);
    }

    #[tokio::test]
    async fn github_client_reuses_etag_on_304_not_modified() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        let server = tokio::spawn(async move {
            for request_num in 0..2 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0_u8; 2048];
                let n = sock.read(&mut buf).await.unwrap();
                let req = String::from_utf8_lossy(&buf[..n]);
                if request_num == 0 {
                    let body = r#"{"tag_name":"v1.2.3","target_commitish":"abc1234","assets":[]}"#;
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nETag: \"v123\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    sock.write_all(resp.as_bytes()).await.unwrap();
                } else {
                    assert!(
                        req.to_ascii_lowercase().contains("if-none-match: \"v123\""),
                        "expected If-None-Match header, got: {req}"
                    );
                    let resp =
                        "HTTP/1.1 304 Not Modified\r\nETag: \"v123\"\r\nConnection: close\r\n\r\n";
                    sock.write_all(resp.as_bytes()).await.unwrap();
                }
            }
        });

        let client = GithubClient::with_base_url(
            &format!("http://{addr}"),
            None,
            Duration::from_secs(5),
            Duration::from_secs(5),
        )?;
        let first = client.latest_release("owner", "repo").await?;
        let second = client.latest_release("owner", "repo").await?;
        assert_eq!(first.tag_name, "v1.2.3");
        assert_eq!(second.tag_name, "v1.2.3");
        server.await?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires GitHub network access"]
    async fn fetch_latest_release_real_repo() -> Result<()> {
        ensure_crypto_provider();
        let client = GithubClient::new(None, Duration::from_secs(15), Duration::from_secs(30))?;
        let info = fetch_latest_release(&client, "obsidianmd/obsidian-releases").await?;
        assert!(!info.tag.is_empty(), "tag should not be empty");
        assert!(
            info.download_url.starts_with("http"),
            "download URL should be http(s): {}",
            info.download_url
        );
        assert!(
            !info.commit_hash.is_empty(),
            "commit hash should not be empty"
        );
        Ok(())
    }
}
