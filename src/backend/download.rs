//! Managed-AppImage update transfer.
use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_download_and_replace(
    config: Arc<Mutex<Config>>,
    http: reqwest::Client,
    evt_tx: EventSender,
    cancel: Arc<AtomicBool>,
    op_id: String,
    app_id: String,
    url: String,
    tag: String,
    commit_hash: String,
    checksum_url: Option<String>,
) {
    let label = format!("Update {app_id}");
    let _ = evt_tx
        .send(BackendEvent::DownloadStarted {
            op_id: op_id.clone(),
            app_id: Some(app_id.clone()),
            label: label.clone(),
            kind: OpKind::Update,
        })
        .await;

    let target_and_needs_icon = config.lock().ok().and_then(|c| {
        c.applications.iter().find(|a| a.id == app_id).map(|a| {
            let needs_icon = a.icon_path.as_ref().map(|p| !p.exists()).unwrap_or(true);
            (a.local_path.clone(), needs_icon)
        })
    });
    if let Some((target, needs_icon)) = target_and_needs_icon {
        // Keep the clean, stable file name: the new build is
        // swapped in place instead of adopting the upstream
        // asset name.
        if let Some(parent) = target.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let tmp = downloader::temp_path_for(&target);
        let res =
            downloader::download_to_path_with_sha256(&http, &url, &tmp, cancel.clone(), |p| {
                let _ = evt_tx.try_send(BackendEvent::DownloadProgress {
                    op_id: op_id.clone(),
                    fraction: p.fraction,
                    downloaded: p.downloaded,
                    total: p.total,
                });
            })
            .await;
        match res {
            Ok(downloaded_sha256) => {
                let finalized = match finalize_transfer(
                    &http,
                    checksum_url.as_deref(),
                    &tmp,
                    &target,
                    downloaded_sha256,
                )
                .await
                {
                    Ok(finalized) => finalized,
                    Err(error) => {
                        let _ = evt_tx
                            .send(BackendEvent::Error {
                                op_id: Some(op_id),
                                app_id: Some(app_id),
                                message: format!("{error:#}"),
                            })
                            .await;
                        return;
                    }
                };
                let checksum = finalized.checksum;
                let downloaded_fingerprint = finalized.fingerprint;
                let config_bg = config.clone();
                let app_id_bg = app_id.clone();
                let tag_bg = tag.clone();
                let commit_bg = commit_hash.clone();
                let target_bg = target.clone();
                // Run single-pass metadata/icon extraction, config persist,
                // shortcut refresh, and sidecar write off the Tokio worker pool
                // and without holding `Mutex<Config>` during `7z` extraction.
                let _ = tokio::task::spawn_blocking(move || {
                    let policy = crate::appimage::ExtractionPolicy::NeverExecute;
                    let extracted_meta = if needs_icon {
                        target_bg.parent().and_then(|folder| {
                            crate::appimage::extract_metadata_with_policy(
                                &target_bg,
                                Some(folder),
                                policy,
                            )
                            .ok()
                        })
                    } else {
                        crate::appimage::extract_metadata_without_icon(&target_bg, policy).ok()
                    };
                    let refreshed_wm_class = extracted_meta
                        .as_ref()
                        .and_then(|meta| meta.startup_wm_class.clone());
                    let extracted_icon = extracted_meta
                        .as_ref()
                        .and_then(|meta| meta.icon_path.clone());

                    let mut updated_entry: Option<AppEntry> = None;
                    if let Ok(mut cfg) = config_bg.lock() {
                        if let Some(entry) = cfg.applications.iter_mut().find(|a| a.id == app_id_bg)
                        {
                            entry.current_version = tag_bg;
                            entry.commit_hash = Some(commit_bg);
                            entry.file_fingerprint = downloaded_fingerprint;
                            if entry.startup_wm_class_auto != Some(false) {
                                if let Some(wm_class) = &refreshed_wm_class {
                                    entry.startup_wm_class = Some(wm_class.clone());
                                    entry.startup_wm_class_auto = Some(true);
                                }
                            }
                            if needs_icon {
                                if let Some(icon) = extracted_icon {
                                    entry.icon_path = Some(icon);
                                }
                            }
                            updated_entry = Some(entry.clone());
                        }
                        let _ = cfg.save();
                    }
                    if let Some(entry) = updated_entry {
                        // Updates only refresh shortcuts that
                        // already exist; they never create new ones.
                        refresh_existing_shortcuts(&entry);
                        let _ = appmeta::write_for_entry(&entry);
                    }
                })
                .await;
                let _ = evt_tx
                    .send(BackendEvent::DownloadComplete {
                        op_id,
                        app_id,
                        tag,
                        checksum,
                    })
                    .await;
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                if cancel.load(Ordering::Relaxed) {
                    let _ = evt_tx.send(BackendEvent::DownloadCancelled { op_id }).await;
                } else {
                    let _ = evt_tx
                        .send(BackendEvent::Error {
                            op_id: Some(op_id),
                            app_id: Some(app_id),
                            message: format!("{e:#}"),
                        })
                        .await;
                }
            }
        }
    } else {
        let _ = evt_tx
            .send(BackendEvent::Error {
                op_id: Some(op_id),
                app_id: Some(app_id),
                message: "target app not found".into(),
            })
            .await;
    }
}

pub(super) async fn verify_download_checksum(
    http: &reqwest::Client,
    checksum_url: Option<&str>,
    downloaded_sha256: &str,
) -> anyhow::Result<ChecksumStatus> {
    let Some(url) = checksum_url else {
        return Ok(ChecksumStatus::Unavailable);
    };
    let text = downloader::fetch_checksum(http, url).await?;
    let expected = downloader::parse_sha256(&text).ok_or_else(|| {
        anyhow::anyhow!("the checksum file at {url} does not contain a SHA-256 digest")
    })?;

    downloader::verify_sha256_digest(downloaded_sha256, &expected)?;
    Ok(ChecksumStatus::Verified)
}

/// Shared download finalization: checksum, chmod, atomic replace, fingerprint.
/// The temp file is removed on any failure, so both update and install paths
/// share exactly one implementation.
pub(super) struct FinalizedTransfer {
    pub checksum: ChecksumStatus,
    pub fingerprint: Option<crate::config::FileFingerprint>,
}

pub(super) async fn finalize_transfer(
    http: &reqwest::Client,
    checksum_url: Option<&str>,
    temp: &Path,
    target: &Path,
    downloaded_sha256: String,
) -> anyhow::Result<FinalizedTransfer> {
    let mut extracted_temp: Option<PathBuf> = None;
    let result = async {
        let checksum = verify_download_checksum(http, checksum_url, &downloaded_sha256).await?;
        let temp_owned = temp.to_path_buf();
        let target_owned = target.to_path_buf();
        let extracted_path = downloader::temp_path_for(target);
        let extracted_for_task = extracted_path.clone();

        let (fingerprint, used_extracted) = tokio::task::spawn_blocking(move || {
            let (final_temp, final_sha256, used_extracted) =
                if crate::zip_appimage::is_zip_file(&temp_owned) {
                    let (_, sha) = crate::zip_appimage::extract_appimage_from_zip_with_sha256(
                        &temp_owned,
                        &extracted_for_task,
                    )?;
                    let _ = std::fs::remove_file(&temp_owned);
                    (extracted_for_task, sha, true)
                } else {
                    downloader::ensure_elf_header(&temp_owned)?;
                    (temp_owned, downloaded_sha256, false)
                };

            permissions::set_executable(&final_temp)?;
            downloader::atomic_replace(&final_temp, &target_owned)?;

            let fingerprint = crate::config::file_fingerprint(&target_owned).map(|mut fp| {
                fp.sha256 = Some(final_sha256);
                fp
            });
            Ok::<_, anyhow::Error>((fingerprint, used_extracted))
        })
        .await
        .map_err(|error| anyhow::anyhow!("transfer finalization task failed: {error}"))??;

        if used_extracted {
            extracted_temp = None;
        }
        Ok(FinalizedTransfer {
            checksum,
            fingerprint,
        })
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(temp).await;
        if let Some(extracted) = extracted_temp {
            let _ = tokio::fs::remove_file(extracted).await;
        }
    }
    result
}
