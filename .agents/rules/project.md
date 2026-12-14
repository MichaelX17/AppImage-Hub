---
trigger: always_on
---

# AppImage Hub — Project Rules (Layer 1)

Single-crate Linux desktop app (`appimage-hub`, MIT OR Apache-2.0):
**Rust 2021 (MSRV 1.88) · `eframe`/`egui` 0.31 · `tokio` 1 · `reqwest`/`octocrab`/`rustls` · `ring`/`argon2`/`keyring`**.
File-based persistence only (TOML config + JSON sidecars; no SQL database).

## 1. Production Safety Invariants
1. **No panics in production code:** Never use `.unwrap()` or `.expect()` outside `#[cfg(test)]` / `tests/`. Propagate errors with `anyhow` / `thiserror` or handle gracefully.
2. **Atomic durability:** All config, sidecar, export, and secret writes must go through `fsutil::write_atomic` or `fsutil::write_atomic_private` (never raw `std::fs::write` in persistence modules).
3. **Download & storage containment:**
   - Downloads must stream to `create_new` + `O_NOFOLLOW` sibling temp files, enforce size/ELF/SHA-256 checks, and swap via `downloader::atomic_replace`.
   - Managed deletions must validate `storage::is_in_storage_root` without following final-component symlinks.
4. **Secret isolation:** Never write GitHub tokens or credentials into portable `AppImageHub.config/` or exported JSON backups. Tokens belong only in OS keyring (`secrets.rs`) or XDG `0600` `AIHT2` fallback.
5. **Desktop & launcher hygiene:** Sanitize all `.desktop` fields against key/newline injection (`desktop_entry.rs`). Strip inherited AppImage env vars (`APPIMAGE`, `APPDIR`, `LD_LIBRARY_PATH`) when launching child apps (`launcher.rs`).
6. **UI/Backend boundary:** `src/ui/` must remain pure presentation + `ManagerApp` callbacks; never import `reqwest`, `octocrab`, `keyring`, or `src/backend/` directly inside `src/ui/`.
7. **Release & branch safety:**
   - Live branch is `production`. Never force-push or tag `v*` without green gates.
   - Never bump versions by hand — always use `node scripts/release/release-tool.mjs`.
   - Release notes (`RELEASE.md` / `CHANGELOG.md`) must be clean Markdown with **zero emojis**.

## 2. No-`rm` Backup Rule
- Never run `rm` or `rm -rf` on project source, docs, or config files.
- Move superseded or obsolete files into `.trash_backup/YYYYMMDD-HHMMSS/` (ignored by `.gitignore`) so recovery is immediate.

## 3. Token-Efficiency Rules
1. **Sync & orient first:** Run `node scripts/dev/sync-check.mjs` (add `--fetch` before pushing/releasing) to catch commits, pushes, or edits made in other chats, then read `docs/STATUS.md` and `docs/ARCHITECTURE_MAP.md` before scanning `src/`.
2. **Stay out of noise:** Never read `Cargo.lock`, `target/`, `dist/`, or `.trash_backup/`.
3. **Ranged reads on large files:** Files >500 LOC (`app_list.rs`, `actions.rs`, `theme.rs`, `side_panel.rs`, `settings_panel.rs`, `appimage.rs`, `desktop_entry.rs`) must be searched/outlined first and read in targeted ranges.
4. **Delegate broad surveys:** Use read-only subagents for multi-file codebase audits so the main chat stays compact.
5. **Load Layer 3 skills on demand:** Read `.agents/skills/{backend,design,structure,debug}/SKILL.md` only when working in that domain.

## 4. Required Verification Loop
Before reporting code work done, run:
- `cargo fmt --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all-targets`
- When touching release/packaging files: `node scripts/release/release-tool.mjs verify`
