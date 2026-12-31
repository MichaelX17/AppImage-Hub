//! Update checks, release cache, and commit comparison.
use super::*;

/// Outcome of one successful update check; the caller turns it into exactly one
/// terminal event.
enum CheckUpdateOutcome {
    Available {
        tag: String,
        url: String,
        commit_hash: String,
        checksum_url: Option<String>,
    },
    UpToDate {
        tag: String,
    },
}

/// RAII guard that removes an in-flight repo entry and wakes waiting tasks even
/// when the fetch fails, errors, or is cancelled by timeout.
struct InFlightGuard {
    key: ReleaseCacheKey,
    map: InFlightReleases,
    notify: Arc<Notify>,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.map.lock() {
            guard.remove(&self.key);
        }
        self.notify.notify_waiters();
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_check_update(
    config: Arc<Mutex<Config>>,
    octo: github::GithubClient,
    http: reqwest::Client,
    release_cache: ReleaseCache,
    in_flight_releases: InFlightReleases,
    release_cache_ttl: Duration,
    evt_tx: EventSender,
    app_id: String,
) {
    let outcome = tokio::time::timeout(
        UPDATE_CHECK_TASK_TIMEOUT,
        perform_check_update(
            &config,
            &octo,
            &http,
            &release_cache,
            &in_flight_releases,
            release_cache_ttl,
            &app_id,
        ),
    )
    .await;

    let event = match outcome {
        Ok(Ok(CheckUpdateOutcome::Available {
            tag,
            url,
            commit_hash,
            checksum_url,
        })) => BackendEvent::UpdateAvailable {
            app_id: app_id.clone(),
            tag,
            url,
            commit_hash,
            checksum_url,
        },
        Ok(Ok(CheckUpdateOutcome::UpToDate { tag })) => BackendEvent::UpToDate {
            app_id: app_id.clone(),
            tag,
        },
        Ok(Err(error)) => BackendEvent::Error {
            op_id: None,
            app_id: Some(app_id.clone()),
            message: format!("{error:#}"),
        },
        Err(_) => BackendEvent::Error {
            op_id: None,
            app_id: Some(app_id.clone()),
            message: "update check timed out".into(),
        },
    };
    let _ = evt_tx.send(event).await;
}

async fn perform_check_update(
    config: &Arc<Mutex<Config>>,
    octo: &github::GithubClient,
    http: &reqwest::Client,
    release_cache: &ReleaseCache,
    in_flight_releases: &InFlightReleases,
    release_cache_ttl: Duration,
    app_id: &str,
) -> anyhow::Result<CheckUpdateOutcome> {
    let entry = config
        .lock()
        .ok()
        .and_then(|cfg| {
            cfg.applications
                .iter()
                .find(|app| app.id == app_id)
                .cloned()
        })
        .ok_or_else(|| anyhow::anyhow!("app not found"))?;

    let repo = match &entry.source {
        AppSource::LocalWithRepo { github_repo } | AppSource::GithubOnly { github_repo } => {
            github_repo.clone()
        }
        AppSource::LocalOnly => {
            anyhow::bail!("app is not tracked by a GitHub repository")
        }
    };

    let cache_key: ReleaseCacheKey = (
        repo.trim().to_lowercase(),
        entry
            .asset_preference
            .as_deref()
            .unwrap_or("")
            .trim()
            .to_lowercase(),
    );

    let info = loop {
        let now = Instant::now();
        let cached = release_cache.lock().ok().and_then(|cache| {
            cache.get(&cache_key).and_then(|(fetched_at, info)| {
                (now.duration_since(*fetched_at) < release_cache_ttl).then(|| info.clone())
            })
        });
        if let Some(info) = cached {
            break info;
        }

        // Singleflight: if another task is already fetching this exact
        // (repo, asset_preference), wait for it instead of stampeding GitHub.
        enum SingleflightSlot {
            Leader(InFlightGuard),
            Waiter(Arc<Notify>),
        }
        let slot = {
            let mut in_flight = match in_flight_releases.lock() {
                Ok(g) => g,
                Err(e) => e.into_inner(),
            };
            if let Some(existing) = in_flight.get(&cache_key) {
                SingleflightSlot::Waiter(existing.clone())
            } else {
                let notify = Arc::new(Notify::new());
                in_flight.insert(cache_key.clone(), notify.clone());
                SingleflightSlot::Leader(InFlightGuard {
                    key: cache_key.clone(),
                    map: in_flight_releases.clone(),
                    notify,
                })
            }
        };

        match slot {
            SingleflightSlot::Leader(_guard) => {
                let fetched = github::fetch_latest_release_with_selector_and_http(
                    octo,
                    Some(http),
                    &repo,
                    entry.asset_preference.as_deref(),
                )
                .await?;
                let fetched_at = Instant::now();
                if let Ok(mut cache) = release_cache.lock() {
                    cache.retain(|_, (ts, _)| fetched_at.duration_since(*ts) < release_cache_ttl);
                    cache.insert(cache_key.clone(), (fetched_at, fetched.clone()));
                }
                break fetched;
            }
            SingleflightSlot::Waiter(notify) => {
                notify.notified().await;
            }
        }
    };

    // Combine file verification, baseline hashing, and baseline persistence into
    // a single blocking task so we never run fsyncs on Tokio async workers.
    let status_entry = entry.clone();
    let config_bg = config.clone();
    let local_issue = tokio::task::spawn_blocking(move || {
        let issue = verified_local_file_issue(&status_entry);
        if issue.is_none() {
            if let Some(fingerprint) = baseline_fingerprint(&status_entry) {
                persist_baseline_fingerprint(&config_bg, &status_entry.id, fingerprint, false);
            }
        }
        issue
    })
    .await
    .unwrap_or(None);

    let commit_changed = is_update_available(
        Some(entry.commit_hash.as_deref().unwrap_or_default()),
        &info.commit_hash,
    );

    if local_issue.is_none() && !commit_changed {
        Ok(CheckUpdateOutcome::UpToDate { tag: info.tag })
    } else {
        Ok(CheckUpdateOutcome::Available {
            tag: info.tag,
            url: info.download_url,
            commit_hash: info.commit_hash,
            checksum_url: info.checksum_url,
        })
    }
}

/// Commit-hash-only update comparison. A missing local hash means the release
/// must be installed once to establish a baseline.
pub(crate) fn is_update_available(installed_commit: Option<&str>, remote_commit: &str) -> bool {
    let Some(installed) = installed_commit.map(str::trim).filter(|c| !c.is_empty()) else {
        return true;
    };
    !installed.eq_ignore_ascii_case(remote_commit.trim())
}
