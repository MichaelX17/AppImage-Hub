# AppImage Hub v0.3.3

**Portable apps list export/import, automated zero-emoji release workflow, and 3-layer AI engineering harness.**

Released 2026-12-14 · [Full changelog](https://github.com/MichaelX17/AppImage-Hub/blob/production/CHANGELOG.md) · [Compare v0.3.2...v0.3.3](https://github.com/MichaelX17/AppImage-Hub/compare/v0.3.2...v0.3.3)

---

## Highlights

- **release:** Add one-command release workflow and zero-emoji notes generator (`75bc32b`)
- **export:** Add portable JSON apps list export and import (`c37c453`)

---

## Maintenance & Tooling

- **harness:** Add 3-layer AI engineering harness and verification scripts (`3200580`)

---

## Upgrade Notes

1. Download `AppImage-Hub-0.3.3-x86_64.AppImage` below (or use the built-in self-updater in Settings -> About).
2. Replace your existing AppImage and launch. Managed applications, settings, and sidecars carry over automatically.

---

## Download

| File | SHA-256 |
| --- | --- |
| `AppImage-Hub-0.3.3-x86_64.AppImage` | *(Generated on release build)* |

- **Architecture:** x86_64
- **Requires:** Linux desktop with FUSE 2/3 (or AppImage extract-and-run support)

---

## Verification

- `cargo fmt --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all-targets`
- Packaging metadata synchronized to `v0.3.3`

[Issues](https://github.com/MichaelX17/AppImage-Hub/issues) · [Repository](https://github.com/MichaelX17/AppImage-Hub)
