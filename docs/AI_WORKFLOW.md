# AppImage Hub — AI Engineering Workflow

This repository uses a **3-layer low-token AI engineering harness** designed to keep context small, edits safe, and releases repeatable.

## The 3 Layers
1. **Layer 1 — Always-Loaded Rules (`.agents/rules/project.md`):** Small (<50 lines) set of hard production invariants, no-`rm` backup policy, and token-efficiency rules.
2. **Layer 2 — Living Docs (`docs/`):**
   - `docs/STATUS.md` — Current version, branch, verified gates, active work.
   - `docs/ARCHITECTURE_MAP.md` — Exact module/file lookup table and persistence paths.
   - `docs/BACKLOG.md` — Prioritized improvements and technical debt.
3. **Layer 3 — On-Demand Skills (`.agents/skills/{backend,design,structure,debug}/`):** Loaded only when working in that domain, each paired with a zero-dependency Python 3 or Node.js verification script.

## Standard Session Loop
1. **Sync & Orient (low token):** Run `node scripts/dev/sync-check.mjs` (with `--fetch` if other sessions may have pushed) to detect commits, working-tree edits, and doc drift made in other chats. Read `docs/STATUS.md` and `docs/ARCHITECTURE_MAP.md` before scanning `src/`. Run `node scripts/dev/sync-check.mjs --mark` after catching up to advance the local checkpoint.
2. **Load domain skill (if applicable):**
   - Backend / storage / crypto / desktop integration → `.agents/skills/backend/SKILL.md`
   - UI / theme / responsive layout → `.agents/skills/design/SKILL.md`
   - Refactoring / module boundaries / SemVer parity → `.agents/skills/structure/SKILL.md`
   - Bug triage / environment / CI failures → `.agents/skills/debug/SKILL.md`
3. **Implement:** Prefer new cohesive modules over growing >900-LOC files. Never run `rm` on tracked/user files — move obsolete files to `.trash_backup/YYYYMMDD-HHMMSS/`.
4. **Verify:**
   - Run the relevant skill script(s) (`verify_backend.py`, `audit_ui.py`, `check_structure.mjs`, `diagnose_env.py`).
   - Run full Rust gates: `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets`.
5. **Update living docs:** Refresh `docs/STATUS.md` and `docs/BACKLOG.md` when milestones complete.

## One-Command Release Flow (`production`)
When asked *"Push this and create a new release"*:
1. Ensure feature/fix changes are committed with clean conventional commit messages (`feat(...)`, `fix(...)`) so release notes auto-populate cleanly.
2. Preview first:
   ```bash
   node scripts/release/release-tool.mjs publish patch --summary "Concise summary." --dry-run
   ```
3. Publish:
   ```bash
   node scripts/release/release-tool.mjs publish patch --summary "Concise summary."
   ```
   This computes the next SemVer, bumps all 5 files, generates emoji-free `RELEASE.md` + `CHANGELOG.md`, runs `fmt`/`clippy`/`test`/`verify --check-notes`, commits to `production`, tags `v<X.Y.Z>`, and pushes to trigger `.github/workflows/release.yml`.
