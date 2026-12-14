---
name: structure
description: Module boundaries, file-size budgets, 5-file SemVer parity, and .gitignore allowlist checks for AppImage Hub.
---

# Structure & Release Parity Skill

Use this skill when adding new modules, splitting large files, updating packaging/version files, or touching `.gitignore`.

## Structural Rules
1. **Layer boundaries:**
   - `src/ui/` → presentation only (no `crate::backend`, `reqwest`, `octocrab`, `keyring`).
   - `src/app/` → state & user-intent orchestration; keep new features in dedicated submodules (`src/app/export.rs`, etc.) rather than expanding `src/app/actions.rs`.
   - `src/*.rs` → pure/OS primitives exported from `src/lib.rs` so `tests/release_gates.rs` can test them offline.
2. **File-size budgets:** Target <400 LOC for new modules; warn >600 LOC; flag >1,000 LOC hotspots for modularization.
3. **Strict `.gitignore` allowlist:** `.gitignore` starts with `/*`. Any new root-level file or folder meant to be committed must be explicitly allowlisted (`!/path`).
4. **5-file SemVer parity:** Never edit versions manually — run `node scripts/release/release-tool.mjs bump <patch|minor|major|X.Y.Z>`.

## Verification Script
Run the zero-dependency Node.js structural & parity checker:
```bash
node .agents/skills/structure/scripts/check_structure.mjs
```
