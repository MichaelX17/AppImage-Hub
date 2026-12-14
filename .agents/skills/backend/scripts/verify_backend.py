#!/usr/bin/env python3
"""Zero-dependency static invariant scanner for AppImage Hub backend/core modules."""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]

BACKEND_PATHS = [
    "src/backend.rs",
    "src/backend",
    "src/config.rs",
    "src/appmeta.rs",
    "src/export_list.rs",
    "src/fsutil.rs",
    "src/storage.rs",
    "src/downloader.rs",
    "src/secrets.rs",
    "src/desktop_entry.rs",
    "src/launcher.rs",
    "src/github.rs",
    "src/single_instance.rs",
    "src/zip_appimage.rs",
]

PERSISTENCE_FILES = {
    "src/config.rs",
    "src/appmeta.rs",
    "src/export_list.rs",
    "src/secrets.rs",
    "src/desktop_entry.rs",
}

UNWRAP_RE = re.compile(r"\.(?:unwrap|expect)\s*\(")
RAW_FS_WRITE_RE = re.compile(r"\b(?:std::fs|tokio::fs)::write\s*\(")
CFG_TEST_RE = re.compile(r"^\s*#\[cfg\([^]]*\btest\b")


def collect_rs_files() -> list[Path]:
    files: list[Path] = []
    for rel in BACKEND_PATHS:
        target = ROOT / rel
        if target.is_file():
            files.append(target)
        elif target.is_dir():
            files.extend(sorted(target.rglob("*.rs")))
    return files


def strip_test_tail(lines: list[str]) -> list[tuple[int, str]]:
    """Return (1-based line_no, text) excluding #[cfg(test)] mod tests tails."""
    kept: list[tuple[int, str]] = []
    for idx, line in enumerate(lines, start=1):
        if CFG_TEST_RE.match(line):
            break
        kept.append((idx, line))
    return kept


def scan() -> tuple[list[str], list[str]]:
    errors: list[str] = []
    warnings: list[str] = []

    for path in collect_rs_files():
        rel = path.relative_to(ROOT).as_posix()
        lines = path.read_text(encoding="utf-8").splitlines()
        prod_lines = strip_test_tail(lines)

        for line_no, line in prod_lines:
            code = line.split("//", 1)[0]
            if UNWRAP_RE.search(code):
                errors.append(f"{rel}:{line_no}: unwrap/expect in production code -> {code.strip()}")
            if rel in PERSISTENCE_FILES and RAW_FS_WRITE_RE.search(code):
                warnings.append(
                    f"{rel}:{line_no}: raw fs::write in persistence module (prefer fsutil::write_atomic*) -> {code.strip()}"
                )

    return errors, warnings


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify AppImage Hub backend invariants.")
    parser.add_argument(
        "--run-gates",
        action="store_true",
        help="Also execute `cargo test --test release_gates`.",
    )
    args = parser.parse_args()

    errors, warnings = scan()
    print(f"Scanned {len(collect_rs_files())} backend/core Rust files.")

    if warnings:
        print(f"\nWarnings ({len(warnings)}):")
        for w in warnings:
            print(f"  [WARN] {w}")

    if errors:
        print(f"\nViolations ({len(errors)}):")
        for e in errors:
            print(f"  [FAIL] {e}")
        return 1

    print("[OK] No production unwrap/expect violations in backend/core modules.")

    if args.run_gates:
        print("\nRunning offline release gates...")
        res = subprocess.run(["cargo", "test", "--test", "release_gates"], cwd=ROOT)
        if res.returncode != 0:
            return res.returncode

    return 0


if __name__ == "__main__":
    sys.exit(main())
