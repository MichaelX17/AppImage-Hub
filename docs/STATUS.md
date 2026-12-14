# AppImage Hub — Project Status

> Single source of truth for current state. Read this first at the start of every session and update it when milestones land.

- **Current Published Version:** `v0.3.2` (next target: `v0.3.3`)
- **Active Branch:** `production` (pushing `v*` triggers `.github/workflows/release.yml`)
- **Toolchain:** Rust `2021`, MSRV `1.88`, `eframe`/`egui` `0.31`, `tokio` `1`, Node.js `22` (release CLI)
- **Last Verified:** `2026-12-14`

## Verified Gates
- `cargo fmt --check` — PASS
- `cargo clippy --all-targets --all-features -- -D warnings` — PASS
- `cargo test --all-targets` — PASS (unit tests + 10/10 offline integration gates in `tests/release_gates.rs`)
- `node scripts/release/release-tool.mjs verify` — PASS (`v0.3.2` parity across all 5 files)

## Uncommitted / In-Progress Work
1. **Portable Export & Import Apps List** (`src/export_list.rs`, `src/app/export.rs`, Settings → Storage, `Ctrl+K` Palette, + 2 release-gate tests) — implemented and verified locally.
2. **One-Command Release Module** (`scripts/release/release-tool.mjs` `next`/`notes`/`prepare`/`publish`, zero-emoji Markdown enforcement, `.github/workflows/release.yml`, `PUBLISH.md`) — implemented and dry-run verified.
3. **3-Layer AI Engineering Harness** (`.agents/`, `docs/`, `AGENTS.md`, `GEMINI.md`, `.geminiignore`) — being installed now.

## Known Drift / Watch Items
- `RELEASE.md` (at `v0.3.0`), `CHANGELOG.md` (ends at `0.2.1`), and `README.md` (cites `0.3.0`) will be updated automatically on the next `release-tool.mjs publish` (except `README.md`, tracked in `docs/BACKLOG.md`).
- 7 source files exceed 900 LOC (`src/ui/app_list.rs`, `src/app/actions.rs`, `src/ui/theme.rs`, `src/ui/side_panel.rs`, `src/appimage.rs`, `src/desktop_entry.rs`, `src/ui/settings_panel.rs`). Keep new features in dedicated modules rather than expanding these files.

## Immediate Next Steps
1. Commit the new features and harness on `production`.
2. Run `node scripts/release/release-tool.mjs publish patch --summary "..."` when ready to ship `v0.3.3`.
