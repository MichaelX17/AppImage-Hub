# Publishing a Release (GitHub Actions)

This guide documents the one-command and step-by-step workflows for bumping the AppImage Hub version, generating clean emoji-free release notes, pushing to `production`, and triggering the GitHub Actions release pipeline.

---

## 1. Prerequisites & Branch Rules

- **Release branch:** `production`
- **Tag format:** `v<X.Y.Z>` (e.g., `v0.3.3`) — pushing any tag matching `v*` triggers `.github/workflows/release.yml`.
- **Permissions:** `.github/workflows/release.yml` uses the built-in `GITHUB_TOKEN` with `contents: write` — no extra signing secrets are required.
- **Release notes policy:** `RELEASE.md` and `CHANGELOG.md` use clean, modern Markdown with **no emojis** (enforced by `release-tool.mjs verify --check-notes` and CI).

---

## 2. One-Command Release (AI & Human Workflow)

When asked to *"Push this and create a new release"*, run:

1. Preview the computed next version and generated `RELEASE.md` (no files modified):
   ```bash
   node scripts/release/release-tool.mjs publish patch --summary "Concise summary of this release." --dry-run
   ```
   *(Replace `patch` with `minor`, `major`, or an explicit `X.Y.Z` when needed.)*

2. Execute the full release (bumps all 5 version files, generates zero-emoji `RELEASE.md` + `CHANGELOG.md`, runs `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all-targets`, commits to `production`, creates annotated tag `v<X.Y.Z>`, and pushes both to `origin`):
   ```bash
   node scripts/release/release-tool.mjs publish patch --summary "Concise summary of this release."
   ```

> **Note for AI assistants:** If `git push` fails because Git Credential Manager requires interactive sign-in, stop after commit/tag (or run `prepare` first) and ask the user to run `git push origin production v<X.Y.Z>` in their terminal.

---

## 3. Step-by-Step Subcommands

All subcommands live in `scripts/release/release-tool.mjs` (zero external dependencies):

- **Compute next version:**
  ```bash
  node scripts/release/release-tool.mjs next patch --json
  ```
- **Bump version across all 5 files (`Cargo.toml`, `Cargo.lock`, `.desktop`, `.appimage-hub.json`, `metainfo.xml`):**
  ```bash
  node scripts/release/release-tool.mjs bump patch
  ```
- **Generate clean zero-emoji `RELEASE.md` + `CHANGELOG.md` from git commits:**
  ```bash
  node scripts/release/release-tool.mjs notes --summary "Concise summary of changes."
  ```
- **Prepare and verify locally without committing or pushing:**
  ```bash
  node scripts/release/release-tool.mjs prepare patch --summary "Concise summary of changes."
  ```
- **Verify version parity and emoji-free notes:**
  ```bash
  node scripts/release/release-tool.mjs verify --tag v<X.Y.Z> --check-notes
  ```

---

## 4. GitHub Actions Pipeline (`.github/workflows/release.yml`)

Pushing `v<X.Y.Z>` automatically runs:
1. **`build-linux`** (`ubuntu-22.04`):
   - Validates 5-file SemVer parity against the pushed tag.
   - Runs `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, and `cargo test --all-targets`.
   - Builds `AppImage-Hub-<X.Y.Z>-x86_64.AppImage` via `packaging/build-appimage.sh` and generates `.sha256`.
2. **`publish-release`**:
   - Verifies `RELEASE.md` matches `v<X.Y.Z>` and contains zero emojis.
   - Replaces `*(Generated on release build)*` with the built SHA-256 hash.
   - Creates or updates and publishes the GitHub Release with both `.AppImage` and `.AppImage.sha256` attached.

You can also trigger `.github/workflows/release.yml` manually from **Actions -> Release -> Run workflow** (`workflow_dispatch`, with an optional `draft` toggle).
