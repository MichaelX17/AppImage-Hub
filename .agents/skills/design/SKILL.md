---
name: design
description: Obsidian / Alabaster Studio design system conventions for AppImage Hub's egui 0.31 UI, dark/light parity, responsive breakpoints, and procedural icons.
---

# Design System Skill ("Obsidian / Alabaster Studio")

Use this skill whenever editing `src/ui/` or UI layout code in `src/app/render.rs`, `src/app/toolbar.rs`, or `src/app/first_run.rs`.

## UI Conventions
1. **Use `theme.rs` tokens, not hardcoded colors:** Pull colors from `theme::current()`, `theme::text_primary()`, `theme::accent()`, `theme::surface_raised()`, `theme::border()`, etc., so both **Obsidian Dark** and **Alabaster Light** themes (plus custom user accents) stay legible.
2. **Use `breakpoints.rs` for responsiveness:** Always switch on `SizeClass` (`Large`, `Medium`, `Narrow`, `Tight`) or `breakpoints::BP_*` constants instead of ad-hoc pixel cutoffs.
3. **Use procedural icons (`src/ui/icons.rs`):** Add vector strokes to `Icon` rather than embedding bitmap icons or Unicode emojis in UI labels.
4. **Use `theme::settings_card`, `theme::setting_row`, `theme::pill_action`, `theme::divider`:** Keep spacing, corner radii (`theme::radius_*`), and typography (`fonts::bold/medium/regular/mono`) consistent across screens.
5. **Respect UI/Backend separation:** Never import `src/backend/`, `reqwest`, `octocrab`, or `keyring` inside `src/ui/`. Dispatch user intent via `ManagerApp` methods.

## Verification Script
Audit `src/ui/` for hardcoded RGB colors outside palette/picker modules and oversized UI files:
```bash
python3 .agents/skills/design/scripts/audit_ui.py
```
