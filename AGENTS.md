# AppImage Hub — Agent Entry Point

Start every task in this order (3-layer low-token workflow):
1. **Layer 1 (Rules):** Follow `.agents/rules/project.md` (production invariants, no-`rm` backup rule, token-efficiency rules).
2. **Layer 2 (Context):** Read `docs/STATUS.md` and `docs/ARCHITECTURE_MAP.md` before exploring `src/`.
3. **Layer 3 (On-demand Skills):** Load `.agents/skills/{backend,design,structure,debug}/SKILL.md` and run their zero-dependency verification scripts when working in that domain.

## Essential Commands
- Sync check (cross-chat changes): `node scripts/dev/sync-check.mjs` (or `--fetch` / `--mark`)
- Format: `cargo fmt --check`
- Lint: `cargo clippy --all-targets --all-features -- -D warnings`
- Test: `cargo test --all-targets`
- Release: `node scripts/release/release-tool.mjs --help` (see `PUBLISH.md`)
