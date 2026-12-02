# AppImage Hub v0.3.0

**A complete modern UI/UX overhaul, enhanced personalization, asynchronous startup performance, and refined interaction design.**

Released 2026-11-27 · [Full changelog](https://github.com/MichaelX17/AppImage-Hub/blob/main/CHANGELOG.md)

---

## Preview

| AppImage Hub v0.3.0 Interface |
| :---: |
| *(Place your screenshot here, e.g. `![AppImage Hub v0.3.0](assets/screenshot.png)`)* |

---

## Highlights

### 🎨 Modern UI & Soft Aesthetic Overhaul
- **Redesigned from scratch:** Replaced harsh neon styling with an elegant, modern, and calm visual language inspired by minimalist desktop suites.
- **Bento & Dense List views:** Redesigned responsive card grid with Bento statistics summary tiles alongside a compact, linear-style list view.
- **Procedural vector icons:** Introduced Lucide-inspired crisp vector iconography rendered procedurally at native resolution (no external font dependencies).
- **Typography:** Real system font hierarchy supporting Bold, Medium, Regular, and Monospace weights with responsive fallbacks.

### 🌗 Dark & Light Themes with Custom Detail Accents
- **Curated themes:** Obsidian Dark and Alabaster Light modes.
- **Custom color accents:** Users can freely personalize detail colors (accent, card surfaces, borders, text) through the Settings panel.
- **Fix white-on-white text in Light mode:** Restored high-contrast legibility across button labels and badges in light mode.
- **100% opaque window borders:** Pre-blended border and hairline strokes to prevent compositor transparency bleed-through on Linux Wayland/X11 desktops.

### ⚡ Instant Launch & Startup Audit
- **Zero freeze on launch:** Eliminated the 2-second "Not responding" title bar stall.
- **Asynchronous startup tasks:** Moved local AppImage directory scanning and GitHub keyring/credential loading off the UI thread into background workers, ensuring immediate 60fps window presentation.
- **Reduced GitHub cooldown:** Decreased update check cooldown from 2 minutes to 1 minute when an authenticated GitHub token is provided.

### ✨ UX Refinements & Interactive Enhancements
- **Smooth in-app toasts:** Added 0.5s fade-in/fade-out animation and 5s auto-dismissal for non-intrusive status notifications.
- **Solid non-overlapping scrollbars:** Adjusted scrolling style from floating to solid so scrollbars sit neatly beside content rather than overlapping cards and buttons.
- **Hover "Go to GitHub" action:** Hovering any app's GitHub repository link for more than 3 seconds displays a contextual button to open the repository in the default web browser.
- **Command Palette:** Quick-access `Ctrl+K` command palette for fast keyboard-driven navigation and app launching.

---

## Fixed & Improved

- **Compositor transparency bleed:** Ensured framebuffer clear color and border lines use opaque pre-blended channels to avoid desktop window bleed-through.
- **Distinct Info card styling:** Dashboard metric cards (Library, Updates, Sync Status) now feature a distinctive surface background to separate them from app cards.
- **Responsive card layout:** Improved truncation, layout scaling, and spacing across various window widths.
- **Settings screen:** Expanded full-page, multi-tab settings screen to customize themes, storage locations, GitHub tokens, and view preferences.

---

## Verification

- `cargo check --all-targets` passes cleanly.
- `cargo clippy --all-targets` passes with 0 warnings.
- `cargo test --lib` passes with 158 tests passing.
- Packaging files (`Cargo.toml`, `.appimage-hub.json`, AppStream metainfo, and `.desktop` entry) validated and synchronized to v0.3.0.

---

## Upgrade Notes

1. Download `AppImage-Hub-0.3.0-x86_64.AppImage` below.
2. Replace your existing executable and launch. Your existing applications, settings, and metadata sidecars will carry over seamlessly.

---

## Download

| File | SHA-256 |
| --- | --- |
| `AppImage-Hub-0.3.0-x86_64.AppImage` | *(Generated on release build)* |

- **Architecture:** x86_64
- **Requires:** Linux desktop with FUSE 2/3 (or system configured to run AppImages)

---

- [Issues](https://github.com/MichaelX17/AppImage-Hub/issues)
- [Repository](https://github.com/MichaelX17/AppImage-Hub)
