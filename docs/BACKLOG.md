# AppImage Hub — Backlog

Prioritized engineering and documentation items verified against the codebase.

## P1 — High Value / Low Risk
- [ ] **Sync `README.md` install example** from `0.3.0` to current release version (or use generic `<VERSION>` placeholder so it never drifts).
- [ ] **Ship `v0.3.3`** including Portable Export/Import Apps List, upgraded zero-emoji Release Module, and 3-layer AI harness.
- [ ] **Add `cargo deny check` to `.github/workflows/release.yml`** so tag builds enforce the exact same dependency/license policy as `.github/workflows/ci.yml`.

## P2 — Structural Modularization (Hotspots >900 LOC)
- [ ] Split `src/ui/app_list.rs` (1,781 LOC) into `grid.rs`, `list.rs`, and `card_actions.rs`.
- [ ] Split `src/app/actions.rs` (1,712 LOC) into `import_local.rs`, `manage.rs`, and `settings_actions.rs`.
- [ ] Split `src/ui/theme.rs` (1,502 LOC) into `palette_colors.rs`, `presets.rs`, and `widgets.rs`.
- [ ] Split `src/ui/side_panel.rs` (1,162 LOC) into form state vs. render sections.

## P3 — Feature Enhancements
- [ ] **Export List preview dialog:** Show a pre-import confirmation modal listing apps to install / skip / manual local-only before starting downloads.
- [ ] **Optional `aarch64` CI build** in `.github/workflows/release.yml` (`packaging/build-appimage.sh` already supports `aarch64` locally).
