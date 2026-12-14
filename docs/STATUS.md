# AppImage Hub — Project Status

> Single source of truth for current state. Read this first at the start of every session and update it when milestones land.

- **Current Published Version:** `v0.3.3` (pushed to `production` & tagged `v0.3.3`)
- **Active Branch:** `production` (pushing `v*` triggers `.github/workflows/release.yml`)
- **Toolchain:** Rust `2021`, MSRV `1.88`, `eframe`/`egui` `0.31`, `tokio` `1`, Node.js `22` (release CLI)
- **Last Verified:** `2026-12-14`

## Verified Gates
- `cargo fmt --check` — PASS
- `cargo clippy --all-targets --all-features -- -D warnings` — PASS
- `cargo test --all-targets` — PASS (175 unit tests + 10/10 offline integration gates in `tests/release_gates.rs`)
- `node scripts/release/release-tool.mjs verify --tag v0.3.3 --check-notes` — PASS (`v0.3.3` parity across all 5 files + zero-emoji `RELEASE.md`)

## Recent Completed Work
1. **Portable Export & Import Apps List** (`src/export_list.rs`, `src/app/export.rs`, Settings → Storage, `Ctrl+K` Palette, + 2 release-gate tests) — shipped in `v0.3.3`.
2. **One-Command Release Module** (`scripts/release/release-tool.mjs` `next`/`notes`/`prepare`/`publish`, zero-emoji Markdown enforcement, upstream behind-check, `.github/workflows/release.yml`, `PUBLISH.md`) — shipped in `v0.3.3`.
3. **3-Layer AI Engineering Harness** (`.agents/`, `docs/`, `AGENTS.md`, `GEMINI.md`, `.geminiignore`) — shipped in `v0.3.3`.
4. **Cross-Chat Sync Detector** (`scripts/dev/sync-check.mjs`) — catches commits since latest push, remote incoming commits (`--fetch`), working-tree edits, and `ARCHITECTURE_MAP.md` drift.

## Known Drift / Watch Items
- `README.md` still references `0.3.0` in its install example (tracked in `docs/BACKLOG.md`).
- 7 source files exceed 900 LOC (`src/ui/app_list.rs`, `src/app/actions.rs`, `src/ui/theme.rs`, `src/ui/side_panel.rs`, `src/appimage.rs`, `src/desktop_entry.rs`, `src/ui/settings_panel.rs`). Keep new features in dedicated modules rather than expanding these files.

## Immediate Next Steps
1. Commit `scripts/dev/sync-check.mjs` and updated harness docs on `production`.
2. Pick next P1/P2 item from `docs/BACKLOG.md`.
