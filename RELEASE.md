# AppImage Hub v0.3.4

**Uniform status pill sizing across app cards and list rows.**

Released 2026-12-14 · [Full changelog](https://github.com/MichaelX17/AppImage-Hub/blob/production/CHANGELOG.md) · [Compare v0.3.3...v0.3.4](https://github.com/MichaelX17/AppImage-Hub/compare/v0.3.3...v0.3.4)

---

## Fixed & Improved

- **ui:** Use uniform width for app status pills (`1bd0ff9`)

---

## Maintenance & Tooling

- **harness:** Add sync-check script and update workflow docs (`a8d40a4`)

---

## Upgrade Notes

1. Download `AppImage-Hub-0.3.4-x86_64.AppImage` below (or use the built-in self-updater in Settings -> About).
2. Replace your existing AppImage and launch. Managed applications, settings, and sidecars carry over automatically.

---

## Download

| File | SHA-256 |
| --- | --- |
| `AppImage-Hub-0.3.4-x86_64.AppImage` | *(Generated on release build)* |

- **Architecture:** x86_64
- **Requires:** Linux desktop with FUSE 2/3 (or AppImage extract-and-run support)

---

## Verification

- `cargo fmt --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all-targets`
- Packaging metadata synchronized to `v0.3.4`

[Issues](https://github.com/MichaelX17/AppImage-Hub/issues) · [Repository](https://github.com/MichaelX17/AppImage-Hub)
