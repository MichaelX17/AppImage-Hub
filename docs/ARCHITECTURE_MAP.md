# AppImage Hub — Architecture Map

> Jump directly to the right module instead of grepping `src/`.

## 1. High-Level Data Flow
`src/main.rs` (3 LOC) → `src/lib.rs::run()` (single-instance `flock` + `eframe::run_native`) → `ManagerApp` (`src/app.rs` + `src/app/`) ↔ `mpsc` channels (`BackendCommand` / `BackendEvent`) ↔ Tokio worker (`src/backend.rs` + `src/backend/`).

- **UI layer (`src/ui/`)**: Pure `egui 0.31` rendering ("Obsidian / Alabaster Studio" theme) + callbacks into `ManagerApp`. Never imports `src/backend/`, `reqwest`, `octocrab`, or `keyring`.
- **App layer (`src/app/`)**: UI state, snapshot cache (`CONFIG_GENERATION`), user intent handlers, event application, and export/import orchestration.
- **Backend layer (`src/backend/`)**: Async GitHub API queries, streaming downloads, SHA-256 verification, atomic swaps, and self-updates.
- **Core primitives (`src/*.rs`)**: Pure/OS-facing modules tested offline in `tests/release_gates.rs`.

## 2. Module Map

### Core Primitives (`src/*.rs`)
| File | Responsibility |
| :--- | :--- |
| `src/lib.rs` | Public module exports, single-instance lock acquisition, `eframe` viewport & `window_state.json`. |
| `src/config.rs` | `Config`, `AppEntry`, `AppSource`, `ThemeSettings`, `FileFingerprint`, `sha256_file`, portable/XDG config + quarantine. |
| `src/export_list.rs` | Portable JSON apps list export/import (`schema: 1`), repo normalization, and `plan_import` deduplication. |
| `src/appmeta.rs` | Per-AppImage JSON sidecar (`AppMetadataFile`, `SCHEMA_VERSION = 1`) with quarantine & future-schema guard. |
| `src/fsutil.rs` | Atomic writes (`write_atomic`, `write_atomic_private`), `ensure_private_dir`, `sync_parent_dir`, `quarantine`. |
| `src/storage.rs` | Managed storage root normalization (`is_in_storage_root`, `legacy_root_for_entry`) and symlink-safe deletion. |
| `src/downloader.rs` | Bounded streaming downloads (`create_new` + `O_NOFOLLOW`), `Content-Length` & ELF checks, `fsync`, `atomic_replace`. |
| `src/secrets.rs` | GitHub token in OS keyring with Argon2id + AES-256-GCM fallback (`AIHT2`, `0600`, auto-migrates `AIHT1`). |
| `src/desktop_entry.rs` | Freedesktop `.desktop` generation/sanitization, Start Menu & Desktop shortcuts, `kmenuedit`, `mimeapps.list`. |
| `src/appimage.rs` | SquashFS/AppImage inspection (non-executing `7z` extraction of `.desktop`, icons, `StartupWMClass`, MIME types). |
| `src/zip_appimage.rs` | Local & remote HTTP `Range` `.zip` inspection and safe extraction of embedded `.AppImage` files. |
| `src/github.rs` | GitHub API client (`octocrab`), release/asset selection, commit resolution, `rustls` ring provider init. |
| `src/launcher.rs` | Child AppImage execution while stripping `APPIMAGE`, `APPDIR`, `LD_LIBRARY_PATH`, etc. |
| `src/args.rs` | Dependency-free POSIX-subset tokenizer for custom launch args passed directly to `execve`. |
| `src/scan.rs` | Local-file integrity checks (`LocalFileIssue::{Changed, Missing}`) and baseline fingerprint verification. |
| `src/single_instance.rs` | `flock(LOCK_EX \| LOCK_NB)` lock file, Unix socket focus handoff, and `APPIMAGE_HUB_RESTARTING` release. |
| `src/xdg.rs` | XDG dirs (`desktop_dir`, `applications_dir`, `default_managed_apps_dir`) and canonical path sanitization. |
| `src/permissions.rs` | Unix `chmod 0755` (`set_executable`). |

### Application State (`src/app/`)
| File | Responsibility |
| :--- | :--- |
| `src/app.rs` | `ManagerApp` struct, `BackendCommand`, `BackendEvent`, `RetryAction`, `ActiveOp`, filter/view enums. |
| `src/app/actions.rs` | Add/edit/delete, settings save, shortcuts, update/self-update triggers (1,712 LOC — avoid growing). |
| `src/app/export.rs` | Export/Import apps list UI actions (`export_apps_list`, `import_apps_list`). |
| `src/app/events.rs` | Applies `BackendEvent`s to `ManagerApp` state and Activity Dock. |
| `src/app/render.rs` | `eframe::App::update` layout: sidebar, canvas, drawer, Activity Dock, toasts, modals, `Ctrl+K` palette. |
| `src/app/snapshot.rs` | `CONFIG_GENERATION`-cached view, async startup init, 1 Hz background file polling. |
| `src/app/toolbar.rs` | Canvas hero header: search, Grid/List toggle, Sort popover, Sync, `+ Add App`. |
| `src/app/first_run.rs` | First-run storage folder onboarding screen. |
| `src/app/update_check.rs` | `UpdateCheckProgress` state machine & timeout ticks. |
| `src/app/util.rs` | Shared helpers (`current_appimage_path`, Hub update comparison, category/shortcut helpers). |
| `src/app/tests.rs` | App-layer unit tests. |

### Async Backend (`src/backend/`)
| File | Responsibility |
| :--- | :--- |
| `src/backend.rs` | Tokio worker loop dispatching `BackendCommand`s with concurrency/job-claim guards. |
| `src/backend/download.rs` | Managed app update download, SHA-256 verification, and atomic replace (`finalize_transfer`). |
| `src/backend/install.rs` | GitHub release install pipeline (`run_install_from_repo`) including custom `args` & shortcuts. |
| `src/backend/self_update.rs` | Hub self-update download, SHA-256 verification (`sha256:` prefix stripping), atomic swap. |
| `src/backend/update_check.rs` | GitHub release polling, in-memory TTL cache, and commit-hash comparison. |

### Presentation (`src/ui/`)
| File | Responsibility |
| :--- | :--- |
| `src/ui/theme.rs` | "Obsidian / Alabaster Studio" design system: Dark/Light palettes, custom accents, card/pill/row helpers. |
| `src/ui/app_list.rs` | Bento Grid & Linear List views emitting `CardActions` (1,781 LOC — avoid growing). |
| `src/ui/side_panel.rs` | Slide-over Add/Edit AppImage drawer with validation & asset picker. |
| `src/ui/settings_panel.rs` | Full-page Settings screen (Appearance, Storage + Backup/Restore, Updates, Shortcuts, GitHub API, About). |
| `src/ui/palette.rs` | `Ctrl+K` fuzzy-search Command Palette. |
| `src/ui/update_state.rs` | Floating Activity Dock & toast notifications. |
| `src/ui/animated_bg.rs` | Vertex-colored Gaussian flare animated canvas background. |
| `src/ui/background_card.rs` | Settings card for Static vs. Animated background & flare swatches. |
| `src/ui/colorpick.rs` | Custom HSV color picker widget (`#RRGGBB` input). |
| `src/ui/confirm_dialog.rs` | Confirmation modals (app deletion, storage directory change). |
| `src/ui/breakpoints.rs` | Width breakpoints (`BP_LARGE`, `BP_MEDIUM`, `BP_NARROW`) & `SizeClass`. |
| `src/ui/icons.rs` | Procedural Lucide-style 24×24 vector icons (`Icon`). |
| `src/ui/fonts.rs` | System font loader (Regular, Medium, Bold, Monospace). |
| `src/ui/format.rs` | Human-readable byte size, speed, and ETA formatters. |

## 3. Persistence, Paths & Security Boundaries
- **Config:** `$XDG_CONFIG_HOME/appimage-manager/config.toml` (or `<exe_dir>/AppImageHub.config/config.toml` when `portable.ini` exists). Corrupt files quarantined to `.corrupt-<unix>`.
- **Window state:** `<config_dir>/window_state.json`.
- **Managed apps:** `$XDG_DATA_HOME/appimage-manager/apps/<sanitized>-<id8>/<sanitized>.appimage` + `<sanitized>.json` sidecar.
- **Secrets:** OS keyring (`appimage-hub` / `github-token`) or `$XDG_CONFIG_HOME/appimage-manager/github_token.enc` (`0600`, `AIHT2`). **Never** in portable dir or exported backups.
- **Lock / Socket:** `$XDG_RUNTIME_DIR/appimage-hub.lock` + `appimage-hub.sock`.
- **Desktop integration:** `$XDG_DATA_HOME/applications/*.desktop`, `xdg::desktop_dir()`, `$XDG_CONFIG_HOME/mimeapps.list`.
- **Offline integration gates:** `tests/release_gates.rs` (10 tests covering quarantine, containment, args quoting, `.desktop` injection, `StartupWMClass`, timeouts, truncated downloads, and export/import round-trip & schema rejection).
