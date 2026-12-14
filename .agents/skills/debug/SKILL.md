---
name: debug
description: Fast triage playbook and environment diagnostic script for AppImage Hub runtime, config quarantine, locking, self-update, and CI failures.
---

# Debug & Environment Triage Skill

Use this skill when diagnosing runtime failures, CI errors, single-instance lock collisions, corrupt config/sidecars, or GitHub self-update issues.

## Quick Triage Playbook
1. **App fails to start or focuses another window:** Check `$XDG_RUNTIME_DIR/appimage-hub.lock` and `appimage-hub.sock` (`src/single_instance.rs`). During self-update restarts, `APPIMAGE_HUB_RESTARTING` allows a 2s lock retry.
2. **Settings reset or parse error on startup:** Check `$XDG_CONFIG_HOME/appimage-manager/` (or `<exe_dir>/AppImageHub.config/` in portable mode) for `config.toml.corrupt-*` quarantined files (`src/config.rs`, `src/fsutil.rs`).
3. **GitHub API 403 / rate limit:** Anonymous cooldown is 5 min; authenticated is 1 min. Verify keyring entry (`appimage-hub` / `github-token`) or `$XDG_CONFIG_HOME/appimage-manager/github_token.enc` (`0600`, `AIHT2`).
4. **Self-update SHA-256 mismatch:** GitHub API digests may include a `sha256:` prefix — handled by `normalize_sha256_digest` in `src/backend/self_update.rs`.
5. **AppImage FUSE / Wayland issues:** Set `APPIMAGE_EXTRACT_AND_RUN=1` when FUSE 2/3 is unavailable.

## Diagnostic Script
Run the read-only environment & repo snapshot (never reads secret contents; pass `--gates` to run the full CI gate suite):
```bash
python3 .agents/skills/debug/scripts/diagnose_env.py
python3 .agents/skills/debug/scripts/diagnose_env.py --gates
```
