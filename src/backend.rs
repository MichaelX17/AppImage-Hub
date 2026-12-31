use crate::app::{
    apply_app_shortcuts, current_appimage_path, hub_update_is_available_robust, now_unix,
    refresh_existing_shortcuts, resolve_categories, token_is_present, update_check_cooldown_secs,
    BackendCommand, BackendEvent, ChecksumStatus, OpKind, API_CONNECT_TIMEOUT, API_REQUEST_TIMEOUT,
    DOWNLOAD_CONNECT_TIMEOUT, DOWNLOAD_IDLE_TIMEOUT, MAX_CONCURRENT_TRANSFERS,
    UPDATE_CHECK_TASK_TIMEOUT,
};
use crate::appmeta;
use crate::config::{AppEntry, AppSource, Config};
use crate::scan::{baseline_fingerprint, persist_baseline_fingerprint, verified_local_file_issue};
use crate::{downloader, github, permissions, xdg};
use anyhow::Context;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Notify, Semaphore};
use uuid::Uuid;

const MAX_CONCURRENT_UPDATE_CHECKS: usize = 6;

pub(super) type ReleaseCacheKey = (String, String);
pub(super) type ReleaseCache = Arc<Mutex<HashMap<ReleaseCacheKey, (Instant, github::ReleaseInfo)>>>;
pub(super) type InFlightReleases = Arc<Mutex<HashMap<ReleaseCacheKey, Arc<Notify>>>>;

struct CachedFileHash {
    path: PathBuf,
    size: u64,
    mtime: u64,
    sha256: String,
}

/// Wrapper around the backend event channel that wakes the egui repaint loop
/// immediately whenever an event is delivered, allowing the UI to sit at 0%
/// idle CPU with no 1 Hz polling timer.
#[derive(Clone)]
pub(super) struct EventSender {
    tx: mpsc::Sender<BackendEvent>,
    ctx: eframe::egui::Context,
}

impl EventSender {
    pub(super) async fn send(&self, event: BackendEvent) -> bool {
        if self.tx.send(event).await.is_ok() {
            self.ctx.request_repaint();
            true
        } else {
            false
        }
    }

    pub(super) fn try_send(&self, event: BackendEvent) -> bool {
        if self.tx.try_send(event).is_ok() {
            self.ctx.request_repaint();
            true
        } else {
            false
        }
    }
}

fn build_github_client(token: Option<&str>) -> anyhow::Result<github::GithubClient> {
    github::GithubClient::new(token, API_CONNECT_TIMEOUT, API_REQUEST_TIMEOUT)
}

/// A claimed job key. Dropping it releases the key for a future job.
struct JobClaim {
    key: String,
    active: Arc<Mutex<HashSet<String>>>,
}

impl Drop for JobClaim {
    fn drop(&mut self) {
        if let Ok(mut active) = self.active.lock() {
            active.remove(&self.key);
        }
    }
}

/// Claims `key` so two jobs with the same operation id or app id cannot run at
/// the same time. Returns `None` when the key is already held.
fn claim_job(active: &Arc<Mutex<HashSet<String>>>, key: String) -> Option<JobClaim> {
    let mut active_guard = active.lock().ok()?;
    if !active_guard.insert(key.clone()) {
        return None;
    }
    drop(active_guard);
    Some(JobClaim {
        key,
        active: active.clone(),
    })
}

pub(crate) fn spawn_backend(
    config: Arc<Mutex<Config>>,
    mut cmd_rx: mpsc::Receiver<BackendCommand>,
    evt_tx: mpsc::Sender<BackendEvent>,
    stored_github_token: Option<String>,
    ctx: eframe::egui::Context,
) {
    let evt_tx = EventSender { tx: evt_tx, ctx };
    std::thread::Builder::new()
        .name("appimage-hub-backend".into())
        .spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("appimage-hub-tokio")
                .enable_all()
                .build();
            let Ok(rt) = rt else {
                return;
            };
            rt.block_on(async move {
                let initial_token = stored_github_token.or_else(|| {
                    std::env::var("GITHUB_TOKEN")
                        .ok()
                        .or_else(|| std::env::var("GH_TOKEN").ok())
                        .filter(|token| !token.trim().is_empty())
                });
                let mut octo = match build_github_client(initial_token.as_deref()) {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = evt_tx
                            .send(BackendEvent::Error {
                                op_id: None,
                                app_id: None,
                                message: format!("failed to init GitHub client: {e}"),
                            })
                            .await;
                        return;
                    }
                };
                // Downloads get their own client: no total timeout (large files are
                // legitimate) but bounded connect and idle times.
                let http = match reqwest::Client::builder()
                    .user_agent("appimage-manager")
                    .connect_timeout(DOWNLOAD_CONNECT_TIMEOUT)
                    .read_timeout(DOWNLOAD_IDLE_TIMEOUT)
                    .redirect(reqwest::redirect::Policy::limited(5))
                    .build()
                {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = evt_tx
                            .send(BackendEvent::Error {
                                op_id: None,
                                app_id: None,
                                message: format!("failed to init HTTP client: {e}"),
                            })
                            .await;
                        return;
                    }
                };

                // Bounds how many transfers run at once so "Update All" does not
                // saturate the link, while still overlapping independent apps.
                let transfers = Arc::new(Semaphore::new(MAX_CONCURRENT_TRANSFERS));
                let update_checks = Arc::new(Semaphore::new(MAX_CONCURRENT_UPDATE_CHECKS));
                // Defense in depth against duplicate operation/app ids.
                let active_jobs: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
                // Multiple apps can share one repository. Cache release lookups for
                // the same rate-limit window (2 min with a token, 5 min without) so
                // a batch check costs one request per unique (repo, asset_preference).
                let release_cache: ReleaseCache = Arc::new(Mutex::new(HashMap::new()));
                let in_flight_releases: InFlightReleases = Arc::new(Mutex::new(HashMap::new()));
                // Cached local Hub AppImage hash keyed by (path, size, modified_unix).
                let hub_hash_cache: Arc<Mutex<Option<CachedFileHash>>> = Arc::new(Mutex::new(None));
                let mut handles: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
                let mut release_cache_ttl = Duration::from_secs(update_check_cooldown_secs(
                    token_is_present(initial_token.as_deref()),
                ));

                while let Some(cmd) = cmd_rx.recv().await {
                    // Reap finished tasks so the handle map does not grow forever.
                    handles.retain(|_, handle| !handle.is_finished());
                    match cmd {
                        BackendCommand::SetGithubToken(token) => {
                            release_cache_ttl = Duration::from_secs(update_check_cooldown_secs(
                                token_is_present(token.as_deref()),
                            ));
                            match build_github_client(token.as_deref()) {
                                Ok(client) => octo = client,
                                Err(e) => {
                                    let _ = evt_tx
                                        .send(BackendEvent::Error {
                                            op_id: None,
                                            app_id: None,
                                            message: format!("failed to update GitHub client: {e}"),
                                        })
                                        .await;
                                }
                            }
                        }
                        BackendCommand::CheckHubUpdate => {
                            let octo_client = octo.clone();
                            let config = config.clone();
                            let evt_tx = evt_tx.clone();
                            let active_jobs = active_jobs.clone();
                            let hub_hash_cache = hub_hash_cache.clone();
                            tokio::spawn(async move {
                                let Some(_claim) = claim_job(&active_jobs, "hub-check".to_string())
                                else {
                                    return;
                                };
                                let result =
                                    tokio::time::timeout(API_REQUEST_TIMEOUT, async move {
                                        let (owner, repo) = ("MichaelX17", "AppImage-Hub");
                                        let release = match octo_client
                                            .release_by_tag(owner, repo, "release")
                                            .await
                                        {
                                            Ok(r) => r,
                                            Err(_) => octo_client
                                                .latest_release(owner, repo)
                                                .await
                                                .with_context(|| {
                                                    "failed to fetch release for MichaelX17/AppImage-Hub"
                                                })?,
                                        };

                                        let target_asset = release
                                            .assets
                                            .iter()
                                            .find(|a| github::is_valid_appimage_asset(&a.name))
                                            .cloned()
                                            .ok_or_else(|| {
                                                anyhow::anyhow!(
                                                    "no .AppImage asset found in release"
                                                )
                                            })?;

                                        let mut raw_digest = target_asset.digest.clone();
                                        let mut raw_updated_at = target_asset.updated_at.clone();

                                        if raw_digest.is_none() {
                                            if let Ok(full_asset) = octo_client
                                                .release_asset(owner, repo, target_asset.id)
                                                .await
                                            {
                                                if full_asset.digest.is_some() {
                                                    raw_digest = full_asset.digest;
                                                }
                                                if raw_updated_at.is_none() {
                                                    raw_updated_at = full_asset.updated_at;
                                                }
                                            }
                                        }

                                        Ok::<_, anyhow::Error>((
                                            target_asset,
                                            raw_digest,
                                            raw_updated_at,
                                        ))
                                    })
                                    .await;

                                match result {
                                    Ok(Ok((asset, digest, updated_at))) => {
                                        let local_path = current_appimage_path();
                                        let (local_hash, local_size) = if let Some(ref path) =
                                            local_path
                                        {
                                            let path_clone = path.clone();
                                            let cache_clone = hub_hash_cache.clone();
                                            tokio::task::spawn_blocking(move || {
                                                let meta = std::fs::metadata(&path_clone).ok();
                                                let size = meta.as_ref().map(|m| m.len());
                                                let mtime = meta
                                                    .as_ref()
                                                    .and_then(|m| m.modified().ok())
                                                    .and_then(|t| {
                                                        t.duration_since(std::time::UNIX_EPOCH).ok()
                                                    })
                                                    .map(|d| d.as_secs())
                                                    .unwrap_or(0);
                                                if let (Some(sz), Ok(guard)) =
                                                    (size, cache_clone.lock())
                                                {
                                                    if let Some(cached) = guard.as_ref() {
                                                        if cached.path == path_clone
                                                            && cached.size == sz
                                                            && cached.mtime == mtime
                                                        {
                                                            return (
                                                                Some(cached.sha256.clone()),
                                                                Some(sz),
                                                            );
                                                        }
                                                    }
                                                }
                                                let hash = crate::config::sha256_file(&path_clone);
                                                if let (Some(sz), Some(ref h)) = (size, &hash) {
                                                    if let Ok(mut guard) = cache_clone.lock() {
                                                        *guard = Some(CachedFileHash {
                                                            path: path_clone,
                                                            size: sz,
                                                            mtime,
                                                            sha256: h.clone(),
                                                        });
                                                    }
                                                }
                                                (hash, size)
                                            })
                                            .await
                                            .unwrap_or((None, None))
                                        } else {
                                            (None, None)
                                        };

                                        let last_state = config
                                            .lock()
                                            .ok()
                                            .and_then(|cfg| cfg.last_hub_update.clone());

                                        let asset_id = asset.id;
                                        let asset_size = asset.size;
                                        let download_url = asset.browser_download_url;

                                        let update_available = hub_update_is_available_robust(
                                            local_hash.as_deref(),
                                            digest.as_deref(),
                                            last_state.as_ref(),
                                            asset_id,
                                            asset_size,
                                            local_size,
                                        );

                                        if update_available {
                                            let _ = evt_tx
                                                .send(BackendEvent::HubUpdateAvailable {
                                                    url: download_url,
                                                    expected_digest: digest,
                                                    asset_id,
                                                    asset_size,
                                                    updated_at,
                                                })
                                                .await;
                                        } else {
                                            let _ = evt_tx.send(BackendEvent::HubUpToDate).await;
                                        }
                                    }
                                    Ok(Err(e)) => {
                                        let _ = evt_tx
                                            .send(BackendEvent::HubUpdateFailed {
                                                message: format!("{e:#}"),
                                            })
                                            .await;
                                    }
                                    Err(_) => {
                                        let _ = evt_tx
                                            .send(BackendEvent::HubUpdateFailed {
                                                message: "GitHub API request timed out".into(),
                                            })
                                            .await;
                                    }
                                }
                            });
                        }
                        BackendCommand::SelfUpdate {
                            url,
                            target,
                            expected_digest,
                            asset_id,
                            asset_size,
                            updated_at,
                            cancel,
                        } => {
                            if handles.contains_key("self-update") {
                                let _ = evt_tx
                                    .send(BackendEvent::HubUpdateFailed {
                                        message: "An AppImage Hub update is already running."
                                            .into(),
                                    })
                                    .await;
                                continue;
                            }
                            let evt_tx = evt_tx.clone();
                            let http = http.clone();
                            let transfers = transfers.clone();
                            let config = config.clone();
                            handles.insert(
                                "self-update".to_string(),
                                tokio::spawn(async move {
                                    let _permit = match transfers.acquire().await {
                                        Ok(permit) => permit,
                                        Err(_) => return,
                                    };
                                    run_self_update(
                                        http,
                                        config,
                                        url,
                                        target,
                                        expected_digest,
                                        asset_id,
                                        asset_size,
                                        updated_at,
                                        cancel,
                                        evt_tx,
                                    )
                                    .await;
                                }),
                            );
                        }
                        BackendCommand::CheckUpdate { app_id } => {
                            let config = config.clone();
                            let octo = octo.clone();
                            let http = http.clone();
                            let evt_tx = evt_tx.clone();
                            let release_cache = release_cache.clone();
                            let in_flight_releases = in_flight_releases.clone();
                            let update_checks = update_checks.clone();
                            let release_cache_ttl = release_cache_ttl;
                            tokio::spawn(async move {
                                let _permit = match update_checks.acquire().await {
                                    Ok(permit) => permit,
                                    Err(_) => return,
                                };
                                run_check_update(
                                    config,
                                    octo,
                                    http,
                                    release_cache,
                                    in_flight_releases,
                                    release_cache_ttl,
                                    evt_tx,
                                    app_id,
                                )
                                .await;
                            });
                        }
                        BackendCommand::DownloadAndReplace {
                            op_id,
                            app_id,
                            url,
                            tag,
                            commit_hash,
                            checksum_url,
                            cancel,
                        } => {
                            let config = config.clone();
                            let http = http.clone();
                            let evt_tx = evt_tx.clone();
                            let transfers = transfers.clone();
                            let active_jobs = active_jobs.clone();
                            let key = op_id.clone();
                            handles.insert(
                                key,
                                tokio::spawn(async move {
                                    let Some(_op_claim) =
                                        claim_job(&active_jobs, format!("op:{op_id}"))
                                    else {
                                        let _ = evt_tx
                                            .send(BackendEvent::Error {
                                                op_id: Some(op_id),
                                                app_id: Some(app_id),
                                                message: "duplicate operation id; ignoring".into(),
                                            })
                                            .await;
                                        return;
                                    };
                                    let Some(_app_claim) =
                                        claim_job(&active_jobs, format!("app:{app_id}"))
                                    else {
                                        let _ = evt_tx
                                            .send(BackendEvent::Error {
                                                op_id: Some(op_id),
                                                app_id: Some(app_id),
                                                message:
                                                    "this app already has an update in progress"
                                                        .into(),
                                            })
                                            .await;
                                        return;
                                    };
                                    let _permit = match transfers.acquire().await {
                                        Ok(permit) => permit,
                                        Err(_) => return,
                                    };
                                    run_download_and_replace(
                                        config,
                                        http,
                                        evt_tx,
                                        cancel,
                                        op_id,
                                        app_id,
                                        url,
                                        tag,
                                        commit_hash,
                                        checksum_url,
                                    )
                                    .await;
                                }),
                            );
                        }
                        BackendCommand::InstallFromRepo {
                            op_id,
                            github_repo,
                            display_name,
                            asset_name,
                            categories,
                            startup_wm_class,
                            desktop_shortcut,
                            menu_entry,
                            mime_types,
                            exec_arg,
                            args,
                            cancel,
                        } => {
                            let config = config.clone();
                            let http = http.clone();
                            let evt_tx = evt_tx.clone();
                            let octo = octo.clone();
                            let transfers = transfers.clone();
                            let active_jobs = active_jobs.clone();
                            let key = op_id.clone();
                            handles.insert(
                                key,
                                tokio::spawn(async move {
                                    let Some(_op_claim) =
                                        claim_job(&active_jobs, format!("op:{op_id}"))
                                    else {
                                        let _ = evt_tx
                                            .send(BackendEvent::Error {
                                                op_id: Some(op_id),
                                                app_id: None,
                                                message: "duplicate operation id; ignoring".into(),
                                            })
                                            .await;
                                        return;
                                    };
                                    let _permit = match transfers.acquire().await {
                                        Ok(permit) => permit,
                                        Err(_) => return,
                                    };
                                    run_install_from_repo(
                                        config,
                                        http,
                                        evt_tx,
                                        octo,
                                        op_id,
                                        github_repo,
                                        display_name,
                                        asset_name,
                                        categories,
                                        startup_wm_class,
                                        desktop_shortcut,
                                        menu_entry,
                                        mime_types,
                                        exec_arg,
                                        args,
                                        cancel,
                                    )
                                    .await;
                                }),
                            );
                        }
                        BackendCommand::FetchRepoAssets { repo } => {
                            let octo = octo.clone();
                            let http = http.clone();
                            let evt_tx = evt_tx.clone();
                            tokio::spawn(async move {
                                let result = tokio::time::timeout(
                                    API_REQUEST_TIMEOUT,
                                    github::fetch_available_appimages_with_http(
                                        &octo,
                                        Some(&http),
                                        &repo,
                                    ),
                                )
                                .await;
                                match result {
                                    Ok(Ok(assets)) => {
                                        let _ = evt_tx
                                            .send(BackendEvent::RepoAssetsFetched { repo, assets })
                                            .await;
                                    }
                                    Ok(Err(e)) => {
                                        let _ = evt_tx
                                            .send(BackendEvent::RepoAssetsFailed {
                                                error: format!("{e:#}"),
                                            })
                                            .await;
                                    }
                                    Err(_) => {
                                        let _ = evt_tx
                                            .send(BackendEvent::RepoAssetsFailed {
                                                error: "GitHub API request timed out".into(),
                                            })
                                            .await;
                                    }
                                }
                            });
                        }
                        BackendCommand::AcceptCurrentFile { app_id } => {
                            let config = config.clone();
                            let evt_tx = evt_tx.clone();
                            let active_jobs = active_jobs.clone();
                            tokio::spawn(async move {
                                let Some(_claim) =
                                    claim_job(&active_jobs, format!("accept:{app_id}"))
                                else {
                                    return;
                                };
                                let app_id_bg = app_id.clone();
                                let error = tokio::task::spawn_blocking(move || {
                                    let entry = config.lock().ok().and_then(|c| {
                                        c.applications.iter().find(|a| a.id == app_id_bg).cloned()
                                    });
                                    let Some(entry) = entry else {
                                        return Some("app not found".to_string());
                                    };
                                    if !entry.local_path.exists() {
                                        return Some("AppImage file is missing".to_string());
                                    }
                                    let Some(fingerprint) =
                                        crate::config::file_fingerprint_with_hash(
                                            &entry.local_path,
                                        )
                                    else {
                                        return Some(
                                            "failed to read the AppImage file".to_string(),
                                        );
                                    };
                                    let stored = persist_baseline_fingerprint(
                                        &config,
                                        &app_id_bg,
                                        fingerprint,
                                        true,
                                    );
                                    (!stored).then(|| "app not found".to_string())
                                })
                                .await
                                .unwrap_or_else(|_| {
                                    Some("failed to read the AppImage file".to_string())
                                });
                                let _ = evt_tx
                                    .send(BackendEvent::FileAccepted { app_id, error })
                                    .await;
                            });
                        }
                    }
                }
            });
        })
        .ok();
}

mod download;
mod install;
mod self_update;
mod update_check;

use download::run_download_and_replace;
use install::run_install_from_repo;
use self_update::run_self_update;
#[allow(unused_imports)]
pub(crate) use update_check::is_update_available;
use update_check::run_check_update;
