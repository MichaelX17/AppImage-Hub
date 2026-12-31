# AppImage Hub v0.3.5

**Comprehensive performance and resource consumption optimizations across idle CPU/GPU, 60 FPS UI rendering, RAM/VRAM bounds, async backend I/O, GitHub ETag caching, and release binary size.**

Released 2026-12-31 · [Full changelog](https://github.com/MichaelX17/AppImage-Hub/blob/production/CHANGELOG.md) · [Compare v0.3.4...v0.3.5](https://github.com/MichaelX17/AppImage-Hub/compare/v0.3.4...v0.3.5)

---

## Fixed & Improved

- Optimize idle CPU/GPU, RAM/VRAM bounds, async I/O, and binary size (`dfb12bb`)

---

## Upgrade Notes

1. Download `AppImage-Hub-0.3.5-x86_64.AppImage` below (or use the built-in self-updater in Settings -> About).
2. Replace your existing AppImage and launch. Managed applications, settings, and sidecars carry over automatically.

---

## Download

| File | SHA-256 |
| --- | --- |
| `AppImage-Hub-0.3.5-x86_64.AppImage` | *(Generated on release build)* |

- **Architecture:** x86_64
- **Requires:** Linux desktop with FUSE 2/3 (or AppImage extract-and-run support)

---

## Verification

- `cargo fmt --check`
- `cargo clippy --all-targets --all-features -- -D warnings`
- `cargo test --all-targets`
- Packaging metadata synchronized to `v0.3.5`

[Issues](https://github.com/MichaelX17/AppImage-Hub/issues) · [Repository](https://github.com/MichaelX17/AppImage-Hub)
