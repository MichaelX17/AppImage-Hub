#!/usr/bin/env python3
"""Zero-dependency read-only environment & CI gate diagnostic for AppImage Hub."""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]


def run_capture(cmd: list[str]) -> str:
    if shutil.which(cmd[0]) is None:
        return "not found"
    try:
        out = subprocess.check_output(cmd, cwd=ROOT, stderr=subprocess.STDOUT, text=True)
        return out.strip().splitlines()[0] if out.strip() else "ok"
    except subprocess.CalledProcessError as exc:
        return f"error (exit {exc.returncode})"


def inspect_runtime_paths() -> None:
    xdg_config = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config"))
    cfg_dir = xdg_config / "appimage-manager"
    xdg_runtime = Path(os.environ.get("XDG_RUNTIME_DIR", str(cfg_dir)))

    print("\nLocal runtime paths (read-only, no secrets read):")
    print(f"  Config dir: {cfg_dir} ({'exists' if cfg_dir.exists() else 'absent'})")
    if cfg_dir.exists():
        corrupt = sorted(p.name for p in cfg_dir.glob("*.corrupt-*"))
        print(f"  Quarantined files: {', '.join(corrupt) if corrupt else 'none'}")
        enc = cfg_dir / "github_token.enc"
        print(f"  Token fallback file: {'present' if enc.exists() else 'absent'}")

    lock = xdg_runtime / "appimage-hub.lock"
    sock = xdg_runtime / "appimage-hub.sock"
    print(f"  Lock file:   {lock} ({'present' if lock.exists() else 'absent'})")
    print(f"  IPC socket:  {sock} ({'present' if sock.exists() else 'absent'})")


def run_gates() -> int:
    gates = [
        ("fmt", ["cargo", "fmt", "--check"]),
        ("clippy", ["cargo", "clippy", "--all-targets", "--all-features", "--", "-D", "warnings"]),
        ("test", ["cargo", "test", "--all-targets"]),
        ("release-parity", ["node", "scripts/release/release-tool.mjs", "verify"]),
    ]
    if shutil.which("cargo-deny"):
        gates.append(("cargo-deny", ["cargo", "deny", "check"]))

    failed = False
    for name, cmd in gates:
        print(f"\n==> Gate [{name}]: {' '.join(cmd)}")
        res = subprocess.run(cmd, cwd=ROOT)
        if res.returncode != 0:
            print(f"[FAIL] Gate '{name}' failed with exit {res.returncode}")
            failed = True
        else:
            print(f"[PASS] Gate '{name}'")
    return 1 if failed else 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Diagnose AppImage Hub environment and CI gates.")
    parser.add_argument("--gates", action="store_true", help="Run full local CI verification gates.")
    args = parser.parse_args()

    print("AppImage Hub — Environment Snapshot")
    print(f"  Repo root:   {ROOT}")
    print(f"  Git branch:  {run_capture(['git', 'rev-parse', '--abbrev-ref', 'HEAD'])}")
    print(f"  Git HEAD:    {run_capture(['git', 'rev-parse', '--short', 'HEAD'])}")
    print(f"  rustc:       {run_capture(['rustc', '--version'])}")
    print(f"  cargo:       {run_capture(['cargo', '--version'])}")
    print(f"  cargo-deny:  {run_capture(['cargo', 'deny', '--version'])}")
    print(f"  node:        {run_capture(['node', '--version'])}")
    print(f"  python3:     {run_capture(['python3', '--version'])}")
    print(f"  7z:          {run_capture(['7z', '--help']) if shutil.which('7z') else 'not found'}")

    inspect_runtime_paths()

    if args.gates:
        return run_gates()
    return 0


if __name__ == "__main__":
    sys.exit(main())
