# Publishing a Release (GitHub Actions)

This guide documents the exact workflow for bumping the AppImage Hub version, committing to `production`, and pushing a release tag to trigger GitHub Actions.

---

## 1. Prerequisites & Branch Rules

- **Release branch:** `production`
- **Tag format:** `v<X.Y.Z>` (e.g., `v0.3.1`) — pushing any tag matching `v*` triggers `.github/workflows/release.yml`.
- **Permissions:** `.github/workflows/release.yml` uses the built-in `GITHUB_TOKEN` with `contents: write` — no extra signing secrets are required.
- **Tag / Version parity:** The workflow verifies that the pushed tag (`v<X.Y.Z>`) matches `version` in `Cargo.toml` before building.

---

## 2. Bump the Version

1. Check the current branch, latest tag, and working tree:
   ```bash
   git status
   git branch -vv
   git tag -l --sort=-v:refname
   ```

2. Bump the SemVer across `Cargo.toml`, `Cargo.lock`, `packaging/io.github.michaelx17.AppImageHub.desktop`, `packaging/.appimage-hub.json`, and `packaging/io.github.michaelx17.AppImageHub.metainfo.xml`:
   ```bash
   node scripts/release/release-tool.mjs bump <X.Y.Z>
   node scripts/release/release-tool.mjs verify --tag v<X.Y.Z>
   ```

3. *(Optional)* Update `RELEASE.md` with highlights for `v<X.Y.Z>`. If `RELEASE.md` mentions `v<X.Y.Z>`, the workflow uses it as the release body and automatically fills in the built SHA-256 hash; otherwise GitHub generates release notes automatically and appends the download/checksum table.

---

## 3. Run Verification Checks

Run formatting, lint, and full test checks locally:
```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
```

---

## 4. Commit, Tag, and Push to `production`

1. Stage and commit all changes on `production`:
   ```bash
   git add -A
   git commit -m "chore: release v<X.Y.Z>"
   ```
   *(If git author identity is not configured globally on the machine, pass `-c user.name=MichaelX17 -c user.email=mfpersonal777@gmail.com` before `commit`.)*

2. Create the release tag:
   ```bash
   git tag v<X.Y.Z>
   ```

3. Push both `production` and the tag to `origin`:
   ```bash
   git push origin production v<X.Y.Z>
   ```
   > **Note for AI assistants:** If `git push` hangs or fails with `unable to get password from user` because Git Credential Manager requires interactive sign-in, stop and ask the user to run `git push origin production v<X.Y.Z>` in their own terminal.

---

## 5. GitHub Actions Output & Publishing

Pushing `v<X.Y.Z>` automatically runs `.github/workflows/release.yml`:
1. **`build-linux`** (`ubuntu-22.04`):
   - Verifies that `v<X.Y.Z>` matches `Cargo.toml`.
   - Runs `cargo clippy --all-targets -- -D warnings` and `cargo test --all-targets`.
   - Builds `AppImage-Hub-<X.Y.Z>-x86_64.AppImage` via `packaging/build-appimage.sh`.
   - Generates `AppImage-Hub-<X.Y.Z>-x86_64.AppImage.sha256`.
2. **`publish-release`**:
   - Creates (or updates) a **Draft GitHub Release** for `v<X.Y.Z>` with both the `.AppImage` and `.AppImage.sha256` assets attached.

You can also trigger `.github/workflows/release.yml` manually from **Actions → Release → Run workflow** (`workflow_dispatch`).

To make the release live to users:
1. Open **GitHub → Releases** for `MichaelX17/AppImage-Hub`.
2. Review the **Draft** release for `v<X.Y.Z>` and click **Publish release**.
