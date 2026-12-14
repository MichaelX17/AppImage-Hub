---
name: backend
description: Rules, invariants, and static verification for AppImage Hub's Rust backend, storage, downloader, secrets, export/import, and desktop integration modules.
---

# Backend & Security Invariants Skill

Use this skill whenever editing `src/backend/`, `src/backend.rs`, `src/config.rs`, `src/appmeta.rs`, `src/export_list.rs`, `src/fsutil.rs`, `src/storage.rs`, `src/downloader.rs`, `src/secrets.rs`, `src/desktop_entry.rs`, `src/launcher.rs`, `src/github.rs`, `src/single_instance.rs`, or `src/zip_appimage.rs`.

## Hard Contracts
1. **No panics in production paths:** Never call `.unwrap()` or `.expect()` outside `#[cfg(test)]` / `tests/`. Return `anyhow::Result` or handle gracefully.
2. **Atomic persistence:** Writes in `config.rs`, `appmeta.rs`, `export_list.rs`, `desktop_entry.rs`, and `secrets.rs` must use `fsutil::write_atomic` or `fsutil::write_atomic_private` (never raw `std::fs::write`).
3. **Download integrity:** Stream into `downloader::temp_path_for(&target)` (`create_new` + `O_NOFOLLOW`), enforce `MAX_DOWNLOAD_BYTES`, `Content-Length`, ELF magic, and SHA-256 (`normalize_sha256_digest` strips optional `sha256:` prefix), then swap via `downloader::atomic_replace`.
4. **Storage containment:** Managed deletions must validate `storage::is_in_storage_root` without following final-component symlinks.
5. **Secret isolation:** Never persist GitHub tokens inside portable `AppImageHub.config/` or exported JSON backups.
6. **Child process hygiene:** Strip `APPIMAGE`, `APPDIR`, and `LD_LIBRARY_PATH` when launching user apps (`launcher.rs`); never execute downloaded AppImages to extract metadata (`ExtractionPolicy::NeverExecute`).

## Verification Script
Run the zero-dependency static invariant checker (add `--run-gates` to also run `cargo test --test release_gates`):
```bash
python3 .agents/skills/backend/scripts/verify_backend.py
python3 .agents/skills/backend/scripts/verify_backend.py --run-gates
```
