//! Export and import of the managed applications list for OS reinstalls
//! and distro migrations.

use super::*;
use crate::export_list::{plan_import, AppListExport, ExportedSource};

impl ManagerApp {
    /// Opens a native Save dialog and writes a portable JSON backup of the
    /// current application list.
    pub(crate) fn export_apps_list(&mut self) {
        let Some(entries) = self.config.lock().ok().map(|cfg| cfg.applications.clone()) else {
            self.set_status("Could not access application library");
            return;
        };

        if entries.is_empty() {
            self.set_status("No applications to export");
            return;
        }

        let Some(path) = rfd::FileDialog::new()
            .set_title("Export AppImage Hub Apps List")
            .set_file_name("appimage-hub-apps.json")
            .add_filter("AppImage Hub Backup (JSON)", &["json"])
            .save_file()
        else {
            return;
        };

        let export = AppListExport::from_entries(&entries);
        match export.write_to_path(&path) {
            Ok(()) => {
                let count = export.apps.len();
                let noun = if count == 1 { "app" } else { "apps" };
                self.set_status(format!("Exported {count} {noun} to {}", path.display()));
            }
            Err(error) => {
                self.report_error("Export failed", format!("{error:#}"));
            }
        }
    }

    /// Opens a native Open dialog, reads a portable JSON backup, deduplicates
    /// against the current library, and queues all missing GitHub-backed apps
    /// for automatic download and installation.
    pub(crate) fn import_apps_list(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import AppImage Hub Apps List")
            .add_filter("AppImage Hub Backup (JSON)", &["json"])
            .pick_file()
        else {
            return;
        };

        let export = match AppListExport::read_from_path(&path) {
            Ok(list) => list,
            Err(error) => {
                self.report_error("Import failed", format!("{error:#}"));
                return;
            }
        };

        if export.apps.is_empty() {
            self.set_status("Backup file contains no applications");
            return;
        }

        let Some(existing) = self.config.lock().ok().map(|cfg| cfg.applications.clone()) else {
            self.set_status("Could not access application library");
            return;
        };

        let plan = plan_import(&export, &existing);
        let mut queued = 0_usize;

        for app in plan.to_install {
            if let ExportedSource::Github { github_repo } = app.source {
                self.start_install_from_repo(
                    github_repo,
                    app.display_name,
                    app.asset_preference,
                    app.categories,
                    app.startup_wm_class,
                    app.desktop_shortcut,
                    app.menu_entry,
                    app.mime_types,
                    app.exec_arg,
                    app.args,
                );
                queued += 1;
            }
        }

        let mut parts: Vec<String> = Vec::new();
        if queued > 0 {
            let noun = if queued == 1 { "app" } else { "apps" };
            parts.push(format!("Queued {queued} {noun} for install"));
        }
        if !plan.already_installed.is_empty() {
            parts.push(format!(
                "{} already installed",
                plan.already_installed.len()
            ));
        }
        if !plan.local_only_manual.is_empty() {
            let names = if plan.local_only_manual.len() <= 3 {
                plan.local_only_manual.join(", ")
            } else {
                format!(
                    "{}, +{} more",
                    plan.local_only_manual[..3].join(", "),
                    plan.local_only_manual.len() - 3
                )
            };
            parts.push(format!(
                "{} local-only skipped (re-import manually: {names})",
                plan.local_only_manual.len()
            ));
        }

        if parts.is_empty() {
            self.set_status("Nothing new to import");
        } else {
            self.set_status(parts.join(" · "));
        }
    }
}
