#!/usr/bin/env python3
"""Zero-dependency UI/design-system auditor for AppImage Hub (egui 0.31)."""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[4]
UI_DIR = ROOT / "src/ui"

COLOR_ALLOWED = {
    "src/ui/theme.rs",
    "src/ui/animated_bg.rs",
    "src/ui/colorpick.rs",
    "src/ui/background_card.rs",
}

HARDCODED_COLOR_RE = re.compile(r"\bColor32::from_(?:rgb|rgba_unmultiplied|rgba_premultiplied)\s*\(")
FORBIDDEN_IMPORTS_RE = re.compile(
    r"(?:^\s*use\s+(?:reqwest|octocrab|keyring|crate::backend)\b|\b(?:reqwest|octocrab|keyring|crate::backend)::)"
)


def main() -> int:
    files = sorted(UI_DIR.rglob("*.rs"))
    color_hits: list[str] = []
    boundary_hits: list[str] = []
    large_files: list[tuple[str, int]] = []

    for path in files:
        rel = path.relative_to(ROOT).as_posix()
        lines = path.read_text(encoding="utf-8").splitlines()
        if len(lines) > 600:
            large_files.append((rel, len(lines)))

        for idx, line in enumerate(lines, start=1):
            code = line.split("//", 1)[0]
            if rel not in COLOR_ALLOWED and HARDCODED_COLOR_RE.search(code):
                color_hits.append(f"{rel}:{idx}: {code.strip()}")
            if FORBIDDEN_IMPORTS_RE.search(code):
                boundary_hits.append(f"{rel}:{idx}: {code.strip()}")

    print(f"Audited {len(files)} UI files in src/ui/.")

    if large_files:
        print("\nLarge UI modules (>600 LOC — avoid expanding):")
        for rel, loc in sorted(large_files, key=lambda x: -x[1]):
            print(f"  [INFO] {rel}: {loc} lines")

    if color_hits:
        print(f"\nHardcoded Color32 outside theme/picker modules ({len(color_hits)}):")
        for hit in color_hits[:20]:
            print(f"  [WARN] {hit}")
        if len(color_hits) > 20:
            print(f"  ... and {len(color_hits) - 20} more")

    if boundary_hits:
        print(f"\nUI/Backend boundary violations ({len(boundary_hits)}):")
        for hit in boundary_hits:
            print(f"  [FAIL] {hit}")
        return 1

    print("\n[OK] UI/Backend import boundary is clean.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
