#!/usr/bin/env node
/**
 * Zero-dependency structural & release-parity checker for AppImage Hub.
 */

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT = path.resolve(__dirname, "../../../..");
const SRC_DIR = path.join(ROOT, "src");

const WARN_LOC = 600;
const CRITICAL_LOC = 1000;
const UI_FORBIDDEN_RE = /(?:^\s*use\s+(?:reqwest|octocrab|keyring|crate::backend)\b|\b(?:reqwest|octocrab|keyring|crate::backend)::)/;

function walkRs(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walkRs(full, out);
    } else if (entry.isFile() && entry.name.endsWith(".rs")) {
      out.push(full);
    }
  }
  return out;
}

function readCargoVersion() {
  const cargo = fs.readFileSync(path.join(ROOT, "Cargo.toml"), "utf8");
  const m = /^\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m.exec(cargo);
  return m ? m[1] : "unknown";
}

function main() {
  const files = walkRs(SRC_DIR).sort();
  const warnings = [];
  const critical = [];
  const boundaryErrors = [];
  let totalLoc = 0;

  for (const file of files) {
    const rel = path.relative(ROOT, file).replaceAll(path.sep, "/");
    const lines = fs.readFileSync(file, "utf8").split(/\r?\n/);
    const loc = lines.length;
    totalLoc += loc;

    if (loc > CRITICAL_LOC) {
      critical.push({ rel, loc });
    } else if (loc > WARN_LOC) {
      warnings.push({ rel, loc });
    }

    if (rel.startsWith("src/ui/")) {
      lines.forEach((line, idx) => {
        const code = line.split("//", 1)[0];
        if (UI_FORBIDDEN_RE.test(code)) {
          boundaryErrors.push(`${rel}:${idx + 1}: ${code.trim()}`);
        }
      });
    }
  }

  console.log(`Scanned ${files.length} Rust source files (${totalLoc} LOC total).`);

  if (critical.length > 0) {
    console.log(`\nHotspots >${CRITICAL_LOC} LOC (do not expand; split when touching):`);
    for (const item of critical.sort((a, b) => b.loc - a.loc)) {
      console.log(`  [HOTSPOT] ${item.rel}: ${item.loc} LOC`);
    }
  }

  if (warnings.length > 0) {
    console.log(`\nWatchlist >${WARN_LOC} LOC:`);
    for (const item of warnings.sort((a, b) => b.loc - a.loc)) {
      console.log(`  [WATCH]   ${item.rel}: ${item.loc} LOC`);
    }
  }

  // Check 5-file release parity via release-tool.mjs
  console.log("\nChecking 5-file SemVer parity...");
  try {
    const out = execFileSync(
      process.execPath,
      [path.join(ROOT, "scripts/release/release-tool.mjs"), "verify"],
      { cwd: ROOT, encoding: "utf8" }
    ).trim();
    console.log(`  [OK] ${out}`);
  } catch (err) {
    console.error(`  [FAIL] release-tool verify failed:\n${err.stderr || err.message}`);
    process.exit(1);
  }

  // Check doc version drift (informational)
  const ver = readCargoVersion();
  const docDrift = [];
  for (const doc of ["RELEASE.md", "README.md", "CHANGELOG.md"]) {
    const full = path.join(ROOT, doc);
    if (fs.existsSync(full)) {
      const content = fs.readFileSync(full, "utf8");
      if (!content.includes(ver)) {
        docDrift.push(doc);
      }
    }
  }
  if (docDrift.length > 0) {
    console.log(`\nDoc version drift (do not yet mention ${ver}): ${docDrift.join(", ")}`);
  }

  if (boundaryErrors.length > 0) {
    console.error(`\nUI/Backend boundary violations (${boundaryErrors.length}):`);
    for (const e of boundaryErrors) {
      console.error(`  [FAIL] ${e}`);
    }
    process.exit(1);
  }

  console.log("\n[OK] Structural checks passed.");
}

main();
