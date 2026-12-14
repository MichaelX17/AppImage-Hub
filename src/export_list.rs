//! Portable export & import of the user's AppImage Hub application list.
//!
//! Designed for OS reinstalls and distro migrations: captures every portable
//! app preference (GitHub repo, asset selector, launch args, desktop/menu
//! shortcuts, categories, MIME types) while deliberately excluding
//! machine-specific paths, file fingerprints, and credentials.

use crate::config::{AppEntry, AppSource};
use crate::fsutil;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Current schema version for exported application lists.
pub const EXPORT_SCHEMA_VERSION: u32 = 1;

/// Maximum accepted size for an imported JSON file (4 MiB).
pub const MAX_IMPORT_BYTES: u64 = 4 * 1024 * 1024;

/// Portable backup document written by Export List and read by Import List.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppListExport {
    pub schema: u32,
    pub exported_at_unix: i64,
    #[serde(default)]
    pub app_version: String,
    #[serde(default)]
    pub apps: Vec<ExportedApp>,
}

/// Source descriptor for an exported application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ExportedSource {
    Github { github_repo: String },
    LocalOnly,
}

/// Portable representation of a single managed application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedApp {
    pub display_name: String,
    pub source: ExportedSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_preference: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generic_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<String>,
    #[serde(default = "default_true")]
    pub startup_notify: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub startup_wm_class: Option<String>,
    #[serde(default = "default_true")]
    pub desktop_shortcut: bool,
    #[serde(default = "default_true")]
    pub menu_entry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_types: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exec_arg: Option<String>,
}

fn default_true() -> bool {
    true
}

/// Classification of entries in an imported list against the current library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportPlan {
    /// GitHub-backed apps not yet present in the current library, ready to install.
    pub to_install: Vec<ExportedApp>,
    /// Display names of apps already present in the current library (skipped).
    pub already_installed: Vec<String>,
    /// Display names of local-only apps that have no download URL (manual re-import).
    pub local_only_manual: Vec<String>,
}

impl ExportedApp {
    pub fn from_entry(entry: &AppEntry) -> Self {
        let source = match &entry.source {
            AppSource::GithubOnly { github_repo } | AppSource::LocalWithRepo { github_repo } => {
                ExportedSource::Github {
                    github_repo: github_repo.trim().to_string(),
                }
            }
            AppSource::LocalOnly => ExportedSource::LocalOnly,
        };
        let last_version = {
            let trimmed = entry.current_version.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        };
        // Only preserve explicit user-supplied StartupWMClass; auto-detected
        // values will be re-extracted from the newly downloaded AppImage.
        let startup_wm_class = if entry.startup_wm_class_auto == Some(false) {
            entry.startup_wm_class.clone()
        } else {
            None
        };

        Self {
            display_name: entry.display_name.clone(),
            source,
            last_version,
            asset_preference: entry.asset_preference.clone(),
            args: entry.args.clone(),
            generic_name: entry.generic_name.clone(),
            comment: entry.comment.clone(),
            categories: entry.categories.clone(),
            startup_notify: entry.startup_notify,
            startup_wm_class,
            desktop_shortcut: entry.desktop_shortcut,
            menu_entry: entry.menu_entry,
            mime_types: entry.mime_types.clone(),
            exec_arg: entry.exec_arg.clone(),
        }
    }
}

impl AppListExport {
    /// Builds a portable export document from the current managed applications.
    pub fn from_entries(entries: &[AppEntry]) -> Self {
        let mut apps: Vec<ExportedApp> = entries.iter().map(ExportedApp::from_entry).collect();
        apps.sort_by(|a, b| {
            a.display_name
                .to_lowercase()
                .cmp(&b.display_name.to_lowercase())
        });
        let exported_at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        Self {
            schema: EXPORT_SCHEMA_VERSION,
            exported_at_unix,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            apps,
        }
    }

    /// Atomically writes this export document as pretty-printed JSON.
    pub fn write_to_path(&self, path: &Path) -> Result<()> {
        let mut json =
            serde_json::to_string_pretty(self).context("failed to serialize apps list")?;
        json.push('\n');
        fsutil::write_atomic(path, json.as_bytes())
            .with_context(|| format!("failed to write {}", path.display()))
    }

    /// Reads and validates an exported apps list JSON file.
    pub fn read_from_path(path: &Path) -> Result<Self> {
        let meta = std::fs::metadata(path)
            .with_context(|| format!("failed to inspect {}", path.display()))?;
        if meta.len() > MAX_IMPORT_BYTES {
            bail!(
                "import file is too large ({} bytes; limit {} bytes)",
                meta.len(),
                MAX_IMPORT_BYTES
            );
        }
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display()))?;
        let parsed: Self = serde_json::from_str(&raw)
            .with_context(|| format!("invalid apps list JSON in {}", path.display()))?;
        if parsed.schema == 0 || parsed.schema > EXPORT_SCHEMA_VERSION {
            bail!(
                "unsupported apps list schema v{} (this version of AppImage Hub supports up to v{})",
                parsed.schema,
                EXPORT_SCHEMA_VERSION
            );
        }
        Ok(parsed)
    }
}

/// Normalizes a GitHub repository identifier (`owner/repo` or full GitHub URL)
/// into a canonical lowercase `owner/repo` key for deduplication.
pub fn normalize_repo_key(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    let without_scheme = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("github.com/"))
        .unwrap_or(trimmed);
    let without_git = without_scheme
        .strip_suffix(".git")
        .unwrap_or(without_scheme);
    let mut parts = without_git.split('/').filter(|s| !s.is_empty());
    match (parts.next(), parts.next()) {
        (Some(owner), Some(repo)) => format!("{}/{}", owner.to_lowercase(), repo.to_lowercase()),
        _ => without_git.to_lowercase(),
    }
}

/// Plans which exported entries should be installed, skipped, or reported as
/// manual local-only apps against the user's current `existing` library.
pub fn plan_import(export: &AppListExport, existing: &[AppEntry]) -> ImportPlan {
    let mut seen_repos: HashSet<String> = existing
        .iter()
        .filter_map(|e| match &e.source {
            AppSource::GithubOnly { github_repo } | AppSource::LocalWithRepo { github_repo } => {
                Some(normalize_repo_key(github_repo))
            }
            AppSource::LocalOnly => None,
        })
        .collect();

    let mut seen_local_names: HashSet<String> = existing
        .iter()
        .map(|e| e.display_name.trim().to_lowercase())
        .collect();

    let mut plan = ImportPlan::default();

    for app in &export.apps {
        let label = if app.display_name.trim().is_empty() {
            match &app.source {
                ExportedSource::Github { github_repo } => github_repo.clone(),
                ExportedSource::LocalOnly => "Unnamed App".to_string(),
            }
        } else {
            app.display_name.trim().to_string()
        };

        match &app.source {
            ExportedSource::Github { github_repo } => {
                let repo_trimmed = github_repo.trim();
                if repo_trimmed.is_empty() {
                    plan.local_only_manual.push(label);
                    continue;
                }
                let key = normalize_repo_key(repo_trimmed);
                if seen_repos.contains(&key) {
                    plan.already_installed.push(label);
                } else {
                    seen_repos.insert(key);
                    plan.to_install.push(app.clone());
                }
            }
            ExportedSource::LocalOnly => {
                let name_key = label.to_lowercase();
                if seen_local_names.contains(&name_key) {
                    plan.already_installed.push(label);
                } else {
                    seen_local_names.insert(name_key);
                    plan.local_only_manual.push(label);
                }
            }
        }
    }

    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FileFingerprint;
    use std::path::PathBuf;

    fn sample_github_entry(name: &str, repo: &str) -> AppEntry {
        AppEntry {
            id: "11111111-1111-4111-8111-111111111111".into(),
            display_name: name.into(),
            source: AppSource::GithubOnly {
                github_repo: repo.into(),
            },
            local_path: PathBuf::from(
                "/home/olduser/.local/share/appimage-manager/apps/x.appimage",
            ),
            current_version: "v1.2.3".into(),
            args: vec!["--no-sandbox".into(), "--ozone-platform=wayland".into()],
            icon_path: Some(PathBuf::from("/home/olduser/.local/share/icons/x.png")),
            generic_name: Some("Editor".into()),
            comment: Some("Fast editor".into()),
            categories: Some("Development;".into()),
            startup_notify: true,
            startup_wm_class: Some("CustomClass".into()),
            startup_wm_class_auto: Some(false),
            asset_preference: Some("x86_64.AppImage".into()),
            added_at: Some(1_700_000_000),
            commit_hash: Some("deadbeef".into()),
            file_fingerprint: Some(FileFingerprint {
                size: 42,
                mtime: 100,
                sha256: Some("abc".into()),
            }),
            desktop_shortcut: true,
            menu_entry: true,
            mime_types: Some("x-scheme-handler/demo;".into()),
            exec_arg: Some("%U".into()),
        }
    }

    #[test]
    fn normalize_repo_key_handles_urls_and_case() {
        assert_eq!(
            normalize_repo_key("https://github.com/MichaelX17/AppImage-Hub.git/"),
            "michaelx17/appimage-hub"
        );
        assert_eq!(
            normalize_repo_key("MichaelX17/AppImage-Hub"),
            "michaelx17/appimage-hub"
        );
    }

    #[test]
    fn export_preserves_portable_fields_and_strips_machine_paths() {
        let entry = sample_github_entry("Zed", "zed-industries/zed");
        let export = AppListExport::from_entries(&[entry]);
        assert_eq!(export.schema, EXPORT_SCHEMA_VERSION);
        assert_eq!(export.apps.len(), 1);
        let app = &export.apps[0];
        assert_eq!(app.display_name, "Zed");
        assert_eq!(app.args, vec!["--no-sandbox", "--ozone-platform=wayland"]);
        assert_eq!(app.startup_wm_class.as_deref(), Some("CustomClass"));
        let raw = serde_json::to_string(&export).expect("serialize");
        assert!(!raw.contains("/home/olduser"));
        assert!(!raw.contains("deadbeef"));
    }

    #[test]
    fn plan_import_deduplicates_github_and_separates_local_only() {
        let existing = vec![sample_github_entry(
            "AppImage Hub",
            "https://github.com/MichaelX17/AppImage-Hub",
        )];
        let export = AppListExport {
            schema: EXPORT_SCHEMA_VERSION,
            exported_at_unix: 0,
            app_version: "0.3.2".into(),
            apps: vec![
                ExportedApp {
                    display_name: "AppImage Hub".into(),
                    source: ExportedSource::Github {
                        github_repo: "michaelx17/appimage-hub".into(),
                    },
                    last_version: None,
                    asset_preference: None,
                    args: vec![],
                    generic_name: None,
                    comment: None,
                    categories: None,
                    startup_notify: true,
                    startup_wm_class: None,
                    desktop_shortcut: false,
                    menu_entry: true,
                    mime_types: None,
                    exec_arg: None,
                },
                ExportedApp {
                    display_name: "Obsidian".into(),
                    source: ExportedSource::Github {
                        github_repo: "obsidianmd/obsidian-releases".into(),
                    },
                    last_version: Some("v1.7.0".into()),
                    asset_preference: Some("x86_64.AppImage".into()),
                    args: vec!["--enable-features=UseOzonePlatform".into()],
                    generic_name: None,
                    comment: None,
                    categories: Some("Office;".into()),
                    startup_notify: true,
                    startup_wm_class: None,
                    desktop_shortcut: true,
                    menu_entry: true,
                    mime_types: None,
                    exec_arg: None,
                },
                ExportedApp {
                    display_name: "Custom Local Tool".into(),
                    source: ExportedSource::LocalOnly,
                    last_version: None,
                    asset_preference: None,
                    args: vec![],
                    generic_name: None,
                    comment: None,
                    categories: None,
                    startup_notify: true,
                    startup_wm_class: None,
                    desktop_shortcut: false,
                    menu_entry: true,
                    mime_types: None,
                    exec_arg: None,
                },
            ],
        };

        let plan = plan_import(&export, &existing);
        assert_eq!(plan.already_installed, vec!["AppImage Hub"]);
        assert_eq!(plan.to_install.len(), 1);
        assert_eq!(plan.to_install[0].display_name, "Obsidian");
        assert_eq!(plan.local_only_manual, vec!["Custom Local Tool"]);
    }
}
