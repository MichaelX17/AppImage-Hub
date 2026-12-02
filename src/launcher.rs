use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// Environment variables injected by an AppImage runtime that can break host
/// tools (`gio`, `xdg-open`, browsers, file managers) when inherited.
const APPIMAGE_ENV_VARS: &[&str] = &[
    "APPIMAGE",
    "APPDIR",
    "ARGV0",
    "OWD",
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "QT_PLUGIN_PATH",
    "QML2_IMPORT_PATH",
    "GTK_PATH",
    "GSETTINGS_SCHEMA_DIR",
    "PYTHONHOME",
];

fn sanitized_host_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    for var in APPIMAGE_ENV_VARS {
        cmd.env_remove(var);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

/// Starts the AppImage without waiting for it to exit — arguments are passed
/// literally (no shell), immune to injection.
///
/// The caller owns the child and should reap it (for example on a background
/// thread) so a long-running application never blocks the UI or the backend.
pub fn spawn(appimage: &Path, args: &[String]) -> Result<Child> {
    Command::new(appimage)
        .args(args)
        .spawn()
        .with_context(|| format!("failed to launch {}", appimage.display()))
}

/// Opens an external `http://` or `https://` URL directly in the user's web
/// browser on a detached background thread.
///
/// Uses `gio open` first (with AppImage environment variables stripped) so KDE's
/// `kioexec` never intercepts the URL to download an offline cached copy under
/// `~/.cache/kioexec/krun/...`. Falls back to `$BROWSER` and sanitized `xdg-open`.
pub fn open_external_url(url: String) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("open-url".into())
        .spawn(move || {
            // 1. Prefer `gio open`, which resolves `x-scheme-handler/https` directly
            //    from mimeapps.list without triggering KDE's `kioexec` download-and-copy.
            if let Ok(status) = sanitized_host_command("gio").arg("open").arg(&url).status() {
                if status.success() {
                    return;
                }
            }

            // 2. Respect explicit `$BROWSER` if configured.
            if let Ok(browser) = std::env::var("BROWSER") {
                let browser = browser.trim();
                if !browser.is_empty() && sanitized_host_command(browser).arg(&url).spawn().is_ok()
                {
                    return;
                }
            }

            // 3. Final fallback: sanitized `xdg-open`.
            let _ = sanitized_host_command("xdg-open").arg(&url).spawn();
        });
}

/// Opens a local directory in the system file manager with AppImage runtime
/// variables stripped.
pub fn open_directory(dir: &Path) {
    let dir = dir.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("open-dir".into())
        .spawn(move || {
            if let Ok(status) = sanitized_host_command("gio").arg("open").arg(&dir).status() {
                if status.success() {
                    return;
                }
            }
            let _ = sanitized_host_command("xdg-open").arg(&dir).spawn();
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn spawn_returns_without_waiting_for_child() {
        use std::os::unix::fs::PermissionsExt as _;
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("aim-launch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("app.appimage");
        std::fs::write(&script, "#!/bin/sh\nsleep 5\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

        let started = Instant::now();
        let mut child = spawn(&script, &[]).unwrap();
        let elapsed = started.elapsed();

        // The child is still sleeping; spawn must not have waited for it.
        assert!(
            elapsed < Duration::from_secs(2),
            "spawn blocked for {elapsed:?}"
        );

        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
