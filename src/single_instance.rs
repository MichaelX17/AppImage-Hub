//! Single-instance process lock and window-focus handoff.
//!
//! Uses a kernel `flock(LOCK_EX | LOCK_NB)` lock file paired with a per-user
//! Unix domain socket so:
//! - crashes / `SIGKILL` never leave a stale lock behind (the OS releases `flock`),
//! - launching a second instance wakes and focuses the existing window, then exits cleanly,
//! - self-update restarts can cleanly release the lock before spawning the new binary.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};

const RESTART_ENV_VAR: &str = "APPIMAGE_HUB_RESTARTING";
const FOCUS_MSG: &[u8] = b"focus\n";

struct GlobalInstanceState {
    lock_file: Option<File>,
    socket_path: Option<PathBuf>,
    focus_requested: Arc<AtomicBool>,
    egui_ctx: Mutex<Option<eframe::egui::Context>>,
}

static GLOBAL_INSTANCE: OnceLock<Mutex<GlobalInstanceState>> = OnceLock::new();

fn global_state() -> &'static Mutex<GlobalInstanceState> {
    GLOBAL_INSTANCE.get_or_init(|| {
        Mutex::new(GlobalInstanceState {
            lock_file: None,
            socket_path: None,
            focus_requested: Arc::new(AtomicBool::new(false)),
            egui_ctx: Mutex::new(None),
        })
    })
}

/// Result of attempting to claim the single-instance lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcquireStatus {
    Primary,
    AlreadyRunning,
}

/// Returns the per-user runtime directory for the lock file and IPC socket.
fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
    {
        return dir;
    }
    crate::config::config_dir().to_path_buf()
}

fn default_paths() -> (PathBuf, PathBuf) {
    let dir = runtime_dir();
    (dir.join("appimage-hub.lock"), dir.join("appimage-hub.sock"))
}

/// Attempts to acquire the process-wide single-instance lock.
///
/// If another instance is already running, notifies it to focus its window and
/// returns [`AcquireStatus::AlreadyRunning`].
pub fn acquire_global() -> AcquireStatus {
    let (lock_path, socket_path) = default_paths();
    let restarting = std::env::var_os(RESTART_ENV_VAR).is_some();
    if restarting {
        // Clear the marker so child processes launched from the app do not inherit it.
        std::env::remove_var(RESTART_ENV_VAR);
    }

    let deadline = if restarting {
        Instant::now() + Duration::from_secs(2)
    } else {
        Instant::now()
    };

    loop {
        match try_acquire_at(&lock_path, &socket_path) {
            Ok((lock_file, listener)) => {
                let focus_flag = {
                    let mut guard = match global_state().lock() {
                        Ok(g) => g,
                        Err(e) => e.into_inner(),
                    };
                    guard.lock_file = Some(lock_file);
                    guard.socket_path = Some(socket_path);
                    guard.focus_requested.clone()
                };
                if let Some(listener) = listener {
                    spawn_focus_listener(listener, focus_flag, true);
                }
                return AcquireStatus::Primary;
            }
            Err(AcquireError::AlreadyLocked) => {
                if Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
                notify_existing_instance(&socket_path);
                return AcquireStatus::AlreadyRunning;
            }
            Err(AcquireError::Io) => {
                // Fail open on unexpected filesystem/permission issues so the user is never locked out.
                return AcquireStatus::Primary;
            }
        }
    }
}

/// Registers the active `egui::Context` so incoming focus signals wake the UI immediately.
pub fn register_egui_context(ctx: eframe::egui::Context) {
    if let Ok(state) = global_state().lock() {
        if let Ok(mut slot) = state.egui_ctx.lock() {
            *slot = Some(ctx);
        }
    }
}

/// Returns `true` once when a secondary launch asked this instance to focus its window.
pub fn take_focus_request() -> bool {
    global_state()
        .lock()
        .map(|s| s.focus_requested.swap(false, Ordering::AcqRel))
        .unwrap_or(false)
}

/// Releases the lock file and removes the IPC socket right before a self-update restart.
pub fn release_for_restart() {
    if let Ok(mut state) = global_state().lock() {
        if let Some(sock) = state.socket_path.take() {
            let _ = std::fs::remove_file(sock);
        }
        state.lock_file = None;
    }
}

/// Environment variable name set on self-update restart so the new process waits
/// briefly for the outgoing process to finish releasing the lock.
pub const fn restart_env_var() -> &'static str {
    RESTART_ENV_VAR
}

#[derive(Debug)]
enum AcquireError {
    AlreadyLocked,
    Io,
}

#[cfg(unix)]
fn try_acquire_at(
    lock_path: &Path,
    socket_path: &Path,
) -> Result<(File, Option<UnixListener>), AcquireError> {
    if let Some(parent) = lock_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(lock_path)
        .map_err(|_| AcquireError::Io)?;

    // Non-blocking exclusive lock; automatically released by the OS on process exit/crash.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() == std::io::ErrorKind::WouldBlock
            || err.raw_os_error() == Some(libc::EWOULDBLOCK)
            || err.raw_os_error() == Some(libc::EAGAIN)
        {
            return Err(AcquireError::AlreadyLocked);
        }
        return Err(AcquireError::Io);
    }

    // We own the lock: clear any leftover socket from a previous crash and bind a fresh one.
    let _ = std::fs::remove_file(socket_path);
    let listener = UnixListener::bind(socket_path).ok();
    if listener.is_some() {
        let _ = std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600));
    }

    Ok((file, listener))
}

#[cfg(not(unix))]
fn try_acquire_at(
    _lock_path: &Path,
    _socket_path: &Path,
) -> Result<(File, Option<()>), AcquireError> {
    Err(AcquireError::Io)
}

#[cfg(unix)]
fn notify_existing_instance(socket_path: &Path) {
    if let Ok(mut stream) = UnixStream::connect(socket_path) {
        let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
        let _ = stream.write_all(FOCUS_MSG);
        let _ = stream.flush();
    }
}

#[cfg(not(unix))]
fn notify_existing_instance(_socket_path: &Path) {}

#[cfg(unix)]
fn spawn_focus_listener(
    listener: UnixListener,
    focus_flag: Arc<AtomicBool>,
    wake_global_ctx: bool,
) {
    let _ = std::thread::Builder::new()
        .name("single-instance-ipc".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let mut buf = [0_u8; 32];
                let n = stream.read(&mut buf).unwrap_or(0);
                if n == 0 || buf[..n].starts_with(b"focus") {
                    focus_flag.store(true, Ordering::Release);
                    if wake_global_ctx {
                        if let Ok(state) = global_state().lock() {
                            if let Ok(slot) = state.egui_ctx.lock() {
                                if let Some(ctx) = slot.as_ref() {
                                    ctx.request_repaint();
                                }
                            }
                        }
                    }
                }
            }
        });
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn single_instance_blocks_second_and_delivers_focus() {
        let dir =
            std::env::temp_dir().join(format!("appimage-hub-single-inst-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let lock_path = dir.join("app.lock");
        let sock_path = dir.join("app.sock");

        let (lock_file, listener) = try_acquire_at(&lock_path, &sock_path).unwrap();
        let focus_flag = Arc::new(AtomicBool::new(false));
        spawn_focus_listener(listener.unwrap(), focus_flag.clone(), false);

        // Second attempt must report AlreadyLocked.
        assert!(matches!(
            try_acquire_at(&lock_path, &sock_path),
            Err(AcquireError::AlreadyLocked)
        ));

        // Sending focus wakes the primary instance's flag.
        notify_existing_instance(&sock_path);
        let start = Instant::now();
        while !focus_flag.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(focus_flag.load(Ordering::Acquire));

        // Releasing the lock allows a fresh acquisition.
        drop(lock_file);
        let (lock_file2, _) = try_acquire_at(&lock_path, &sock_path).unwrap();
        drop(lock_file2);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
