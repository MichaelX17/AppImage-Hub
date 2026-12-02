#!/usr/bin/env node
/**
 * AppImage Hub — Release Tool
 *
 * Zero-dependency Node.js CLI (modeled after scripts/release/release-tool.mjs) that manages:
 *   1. `bump`     — Sync SemVer across Cargo.toml, Cargo.lock, and all packaging metadata files
 *   2. `checksum` — Compute SHA-256 digest and write `<AppImage>.sha256`
 *   3. `verify`   — Verify version parity across all files (and optional `--tag`) plus artifact SHA-256
 *
 * Usage:
 *   node scripts/release/release-tool.mjs bump <X.Y.Z>
 *   node scripts/release/release-tool.mjs checksum [--dir <dir>] [--version <X.Y.Z>]
 *   node scripts/release/release-tool.mjs verify [--dir <dir>] [--tag <vX.Y.Z>]
 */

import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, "../..");

const CARGO_TOML = path.join(ROOT_DIR, "Cargo.toml");
const CARGO_LOCK = path.join(ROOT_DIR, "Cargo.lock");
const DESKTOP_FILE = path.join(
  ROOT_DIR,
  "packaging",
  "io.github.michaelx17.AppImageHub.desktop"
);
const HUB_META_JSON = path.join(ROOT_DIR, "packaging", ".appimage-hub.json");
const METAINFO_XML = path.join(
  ROOT_DIR,
  "packaging",
  "io.github.michaelx17.AppImageHub.metainfo.xml"
);

function die(message) {
  console.error(`Error: ${message}`);
  process.exit(1);
}

function parseArgs(argv) {
  const positionals = [];
  const flags = {};

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--help" || arg === "-h") {
      flags.help = true;
    } else if (arg.startsWith("--")) {
      const key = arg.slice(2);
      const next = argv[i + 1];
      if (next !== undefined && !next.startsWith("--")) {
        flags[key] = next;
        i += 1;
      } else {
        flags[key] = true;
      }
    } else {
      positionals.push(arg);
    }
  }

  return { positionals, flags };
}

function isValidSemver(raw) {
  return /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(raw);
}

function readCargoVersion() {
  const content = fs.readFileSync(CARGO_TOML, "utf8");
  const match = /^\[package\][\s\S]*?^version\s*=\s*"([^"]+)"/m.exec(content);
  if (!match || !isValidSemver(match[1])) {
    die(`Invalid or missing [package] version in ${CARGO_TOML}`);
  }
  return match[1];
}

function readCargoLockVersion() {
  if (!fs.existsSync(CARGO_LOCK)) {
    return null;
  }
  const content = fs.readFileSync(CARGO_LOCK, "utf8");
  const match =
    /\[\[package\]\]\r?\nname\s*=\s*"appimage-hub"\r?\nversion\s*=\s*"([^"]+)"/.exec(
      content
    );
  return match ? match[1] : null;
}

function readDesktopVersion() {
  const content = fs.readFileSync(DESKTOP_FILE, "utf8");
  const match = /^X-AppImage-Version=(.+)$/m.exec(content);
  return match ? match[1].trim() : null;
}

function readHubMetaVersion() {
  const meta = JSON.parse(fs.readFileSync(HUB_META_JSON, "utf8"));
  return typeof meta.current_version === "string"
    ? meta.current_version.trim()
    : null;
}

function readMetainfoLatestVersion() {
  const content = fs.readFileSync(METAINFO_XML, "utf8");
  const match = /<release\s+version="([^"]+)"/.exec(content);
  return match ? match[1].trim() : null;
}

function computeFileSha256(filePath) {
  const hash = crypto.createHash("sha256");
  const data = fs.readFileSync(filePath);
  hash.update(data);
  return hash.digest("hex").toLowerCase();
}

function cmdBump(positionals) {
  const rawVersion = positionals[0];
  if (!rawVersion) {
    die("Usage: node scripts/release/release-tool.mjs bump <X.Y.Z>");
  }
  const nextVersion = rawVersion.trim().replace(/^v/, "");
  if (!isValidSemver(nextVersion)) {
    die(`Invalid SemVer version: '${rawVersion}'. Expected format like 0.3.1`);
  }

  const prevVersion = readCargoVersion();
  const today = new Date().toISOString().slice(0, 10);

  // 1. Cargo.toml ([package] version)
  const cargoContent = fs.readFileSync(CARGO_TOML, "utf8");
  const updatedCargo = cargoContent.replace(
    /^(\[package\][\s\S]*?^version\s*=\s*")([^"]+)(")/m,
    `$1${nextVersion}$3`
  );
  if (updatedCargo === cargoContent && prevVersion !== nextVersion) {
    die(`Failed to update version in ${CARGO_TOML}`);
  }
  fs.writeFileSync(CARGO_TOML, updatedCargo, "utf8");

  // 2. Cargo.lock (appimage-hub package entry)
  if (fs.existsSync(CARGO_LOCK)) {
    const lockContent = fs.readFileSync(CARGO_LOCK, "utf8");
    const updatedLock = lockContent.replace(
      /(\[\[package\]\]\r?\nname\s*=\s*"appimage-hub"\r?\nversion\s*=\s*")([^"]+)(")/,
      `$1${nextVersion}$3`
    );
    if (updatedLock === lockContent && readCargoLockVersion() !== nextVersion) {
      die(`Failed to update appimage-hub version in ${CARGO_LOCK}`);
    }
    fs.writeFileSync(CARGO_LOCK, updatedLock, "utf8");
  }

  // 3. packaging/io.github.michaelx17.AppImageHub.desktop
  const desktopContent = fs.readFileSync(DESKTOP_FILE, "utf8");
  const updatedDesktop = desktopContent.replace(
    /^(X-AppImage-Version=).*$/m,
    `$1${nextVersion}`
  );
  if (updatedDesktop === desktopContent && readDesktopVersion() !== nextVersion) {
    die(`Failed to update X-AppImage-Version in ${DESKTOP_FILE}`);
  }
  fs.writeFileSync(DESKTOP_FILE, updatedDesktop, "utf8");

  // 4. packaging/.appimage-hub.json
  const hubMeta = JSON.parse(fs.readFileSync(HUB_META_JSON, "utf8"));
  hubMeta.current_version = nextVersion;
  fs.writeFileSync(
    HUB_META_JSON,
    `${JSON.stringify(hubMeta, null, 2)}\n`,
    "utf8"
  );

  // 5. packaging/io.github.michaelx17.AppImageHub.metainfo.xml
  const metainfoContent = fs.readFileSync(METAINFO_XML, "utf8");
  if (!metainfoContent.includes(`version="${nextVersion}"`)) {
    const updatedMetainfo = metainfoContent.replace(
      /(<releases>\r?\n)/,
      `$1    <release version="${nextVersion}" date="${today}"/>\n`
    );
    if (updatedMetainfo === metainfoContent) {
      die(`Could not find <releases> section in ${METAINFO_XML}`);
    }
    fs.writeFileSync(METAINFO_XML, updatedMetainfo, "utf8");
  }

  console.log(`Updated version: ${prevVersion} -> ${nextVersion}`);
  console.log("  - Cargo.toml");
  console.log("  - Cargo.lock");
  console.log("  - packaging/io.github.michaelx17.AppImageHub.desktop");
  console.log("  - packaging/.appimage-hub.json");
  console.log("  - packaging/io.github.michaelx17.AppImageHub.metainfo.xml");
}

function findAppImageInDir(dirPath, version) {
  if (!fs.existsSync(dirPath)) {
    return null;
  }
  const files = fs
    .readdirSync(dirPath)
    .map((name) => path.join(dirPath, name))
    .filter((full) => fs.statSync(full).isFile());

  const exact = files.find((f) =>
    path.basename(f).startsWith(`AppImage-Hub-${version}-`) &&
    f.toLowerCase().endsWith(".appimage")
  );
  return (
    exact ?? files.find((f) => f.toLowerCase().endsWith(".appimage")) ?? null
  );
}

function cmdChecksum(flags) {
  const version = (
    typeof flags.version === "string" ? flags.version : readCargoVersion()
  )
    .trim()
    .replace(/^v/, "");

  if (!isValidSemver(version)) {
    die(`Invalid SemVer version: '${version}'`);
  }

  const dir =
    typeof flags.dir === "string"
      ? path.resolve(flags.dir)
      : path.join(ROOT_DIR, "dist");

  const appimagePath =
    typeof flags.file === "string"
      ? path.resolve(flags.file)
      : findAppImageInDir(dir, version);

  if (!appimagePath || !fs.existsSync(appimagePath)) {
    die(
      `No .AppImage artifact found in ${dir}. Build it first with 'bash packaging/build-appimage.sh'.`
    );
  }

  const filename = path.basename(appimagePath);
  const sha256 = computeFileSha256(appimagePath);
  const shaPath = `${appimagePath}.sha256`;
  fs.writeFileSync(shaPath, `${sha256}  ${filename}\n`, "utf8");

  console.log(`SHA-256 generated:`);
  console.log(`  File:     ${filename}`);
  console.log(`  Checksum: ${sha256}`);
  console.log(`  Output:   ${shaPath}`);
}

function cmdVerify(flags) {
  const cargoVersion = readCargoVersion();
  const checks = [
    ["Cargo.toml", cargoVersion],
    ["Cargo.lock", readCargoLockVersion()],
    ["packaging/io.github.michaelx17.AppImageHub.desktop", readDesktopVersion()],
    ["packaging/.appimage-hub.json", readHubMetaVersion()],
    [
      "packaging/io.github.michaelx17.AppImageHub.metainfo.xml",
      readMetainfoLatestVersion(),
    ],
  ];

  const expected =
    typeof flags.tag === "string"
      ? flags.tag.trim().replace(/^v/, "")
      : cargoVersion;

  if (!isValidSemver(expected)) {
    die(`Invalid SemVer tag/version: '${expected}'`);
  }

  const mismatches = [];
  for (const [label, found] of checks) {
    if (found !== expected) {
      mismatches.push(`  - ${label}: expected ${expected}, found ${found ?? "missing"}`);
    }
  }

  if (mismatches.length > 0) {
    die(
      `Version mismatch detected (expected ${expected}):\n` +
        `${mismatches.join("\n")}\n\n` +
        `Fix by running:\n` +
        `  node scripts/release/release-tool.mjs bump ${expected}`
    );
  }

  console.log(`Version parity OK: v${expected}`);

  const dir =
    typeof flags.dir === "string"
      ? path.resolve(flags.dir)
      : path.join(ROOT_DIR, "dist");

  const appimagePath = findAppImageInDir(dir, expected);
  if (appimagePath) {
    const shaPath = `${appimagePath}.sha256`;
    if (fs.existsSync(shaPath)) {
      const expectedSha = fs
        .readFileSync(shaPath, "utf8")
        .trim()
        .split(/\s+/)[0]
        .toLowerCase();
      const actualSha = computeFileSha256(appimagePath);
      if (actualSha !== expectedSha) {
        die(
          `SHA-256 MISMATCH for ${path.basename(appimagePath)}!\n` +
            `  Expected: ${expectedSha}\n` +
            `  Actual:   ${actualSha}`
        );
      }
      console.log(
        `  [OK] ${path.basename(appimagePath)} (SHA-256 verified: ${actualSha})`
      );
    }
  }
}

function printHelp() {
  console.log(`AppImage Hub — Release Tool

Commands:
  bump <X.Y.Z>  Sync a new SemVer across Cargo.toml, Cargo.lock, and packaging metadata
  checksum      Compute SHA-256 digest for the built .AppImage in dist/
  verify        Verify version parity across all files (and optional --tag) plus SHA-256

Examples:
  node scripts/release/release-tool.mjs bump 0.3.1
  node scripts/release/release-tool.mjs verify --tag v0.3.1
  node scripts/release/release-tool.mjs checksum --dir dist
`);
}

const { positionals, flags } = parseArgs(process.argv.slice(2));
const command = positionals[0];

if (!command || flags.help) {
  printHelp();
  process.exit(0);
}

switch (command) {
  case "bump":
    cmdBump(positionals.slice(1));
    break;
  case "checksum":
    cmdChecksum(flags);
    break;
  case "verify":
    cmdVerify(flags);
    break;
  default:
    die(
      `Unknown command '${command}'. Run with --help to see available commands.`
    );
}
