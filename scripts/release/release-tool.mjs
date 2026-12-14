#!/usr/bin/env node
/**
 * AppImage Hub — Release Tool
 *
 * Zero-dependency Node.js CLI for versioning, clean zero-emoji release notes,
 * SHA-256 checksums, parity verification, and one-command GitHub Actions releases.
 *
 * Commands:
 *   next     [patch|minor|major|<X.Y.Z>]           Compute the next SemVer from latest git tag / Cargo.toml
 *   bump     <X.Y.Z|patch|minor|major>             Sync SemVer across Cargo.toml, Cargo.lock, and packaging metadata
 *   notes    [<X.Y.Z>] [--summary "..."]           Generate clean, zero-emoji RELEASE.md and update CHANGELOG.md
 *   prepare  [patch|minor|major|<X.Y.Z>]           Bump version, generate notes, and run local verification gates
 *   publish  [patch|minor|major|<X.Y.Z>]           Prepare, commit to production, tag vX.Y.Z, and push to trigger CI release
 *   checksum [--dir <dir>] [--version <X.Y.Z>]     Compute SHA-256 digest and write `<AppImage>.sha256`
 *   verify   [--dir <dir>] [--tag <vX.Y.Z>]        Verify 5-file version parity, optional RELEASE.md, and artifact SHA-256
 */

import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, "../..");

const REPO_URL = "https://github.com/MichaelX17/AppImage-Hub";
const DEFAULT_BRANCH = "production";

const CARGO_TOML = path.join(ROOT_DIR, "Cargo.toml");
const CARGO_LOCK = path.join(ROOT_DIR, "Cargo.lock");
const RELEASE_MD = path.join(ROOT_DIR, "RELEASE.md");
const CHANGELOG_MD = path.join(ROOT_DIR, "CHANGELOG.md");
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

const EMOJI_RE = /\p{Extended_Pictographic}/u;
const EMOJI_STRIP_RE = /[\p{Extended_Pictographic}\uFE0F\u200D]/gu;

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

function runGit(args, options = {}) {
  try {
    return execFileSync("git", args, {
      cwd: ROOT_DIR,
      encoding: "utf8",
      stdio: options.inherit ? "inherit" : ["ignore", "pipe", "pipe"],
    });
  } catch (err) {
    if (options.allowFailure) {
      return null;
    }
    const stderr = err && err.stderr ? String(err.stderr).trim() : "";
    die(`git ${args.join(" ")} failed${stderr ? `:\n${stderr}` : ""}`);
  }
}

function runStep(cmd, args) {
  console.log(`> ${cmd} ${args.join(" ")}`);
  try {
    execFileSync(cmd, args, {
      cwd: ROOT_DIR,
      stdio: "inherit",
    });
  } catch {
    die(`Command failed: ${cmd} ${args.join(" ")}`);
  }
}

function isValidSemver(raw) {
  return /^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(raw);
}

function parseSemverCore(raw) {
  const cleaned = String(raw).trim().replace(/^v/, "");
  const match = /^(\d+)\.(\d+)\.(\d+)/.exec(cleaned);
  if (!match) {
    return null;
  }
  return [Number(match[1]), Number(match[2]), Number(match[3])];
}

function compareSemver(a, b) {
  const pa = parseSemverCore(a);
  const pb = parseSemverCore(b);
  if (!pa || !pb) {
    return 0;
  }
  for (let i = 0; i < 3; i += 1) {
    if (pa[i] !== pb[i]) {
      return pa[i] - pb[i];
    }
  }
  return 0;
}

function bumpSemver(baseVersion, kind) {
  const core = parseSemverCore(baseVersion);
  if (!core) {
    die(`Cannot increment non-SemVer version: '${baseVersion}'`);
  }
  const [major, minor, patch] = core;
  switch (kind) {
    case "major":
      return `${major + 1}.0.0`;
    case "minor":
      return `${major}.${minor + 1}.0`;
    case "patch":
      return `${major}.${minor}.${patch + 1}`;
    default:
      die(`Unknown bump kind '${kind}'. Use patch, minor, major, or X.Y.Z.`);
  }
}

function listReleaseTags() {
  const out = runGit(["tag", "-l", "v*", "--sort=-v:refname"], {
    allowFailure: true,
  });
  if (!out) {
    return [];
  }
  return out
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((tag) => parseSemverCore(tag) !== null);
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

function resolveBaselineVersion() {
  const cargoVersion = readCargoVersion();
  const tags = listReleaseTags();
  const latestTag = tags[0] ?? null;
  const latestTagVersion = latestTag ? latestTag.replace(/^v/, "") : null;

  let baseline = cargoVersion;
  if (latestTagVersion && compareSemver(latestTagVersion, baseline) > 0) {
    baseline = latestTagVersion;
  }
  return { cargoVersion, latestTag, baseline };
}

function resolveTargetVersion(spec) {
  const { baseline, latestTag } = resolveBaselineVersion();
  const raw = (spec ?? "patch").trim();
  if (raw === "patch" || raw === "minor" || raw === "major") {
    return {
      version: bumpSemver(baseline, raw),
      baseline,
      latestTag,
    };
  }
  const cleaned = raw.replace(/^v/, "");
  if (!isValidSemver(cleaned)) {
    die(
      `Invalid version or bump kind: '${raw}'. Use patch, minor, major, or X.Y.Z.`
    );
  }
  return { version: cleaned, baseline, latestTag };
}

function sanitizeNoEmoji(text) {
  return String(text).replace(EMOJI_STRIP_RE, "").replace(/\s{2,}/g, " ").trim();
}

function assertNoEmoji(text, label) {
  const match = EMOJI_RE.exec(text);
  if (match) {
    die(`${label} contains an emoji character ('${match[0]}'). Release notes must be emoji-free.`);
  }
}

function computeFileSha256(filePath) {
  const hash = crypto.createHash("sha256");
  const data = fs.readFileSync(filePath);
  hash.update(data);
  return hash.digest("hex").toLowerCase();
}

function applyBump(nextVersion) {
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

function collectCommitsSince(sinceTag) {
  const range = sinceTag ? `${sinceTag}..HEAD` : "HEAD";
  const out = runGit(["log", range, "--no-merges", "--pretty=format:%h\x1f%s"], {
    allowFailure: true,
  });
  if (!out) {
    return [];
  }
  return out
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const [hash, subject = ""] = line.split("\x1f");
      return { hash, subject: sanitizeNoEmoji(subject) };
    })
    .filter(
      ({ subject }) =>
        subject.length > 0 && !/^chore(\(release\))?:\s*release\s+v?\d/i.test(subject)
    );
}

function formatCommitBullet({ hash, subject }) {
  const conventional = /^([a-zA-Z]+)(?:\(([^)]+)\))?(!)?:\s*(.+)$/.exec(subject);
  if (!conventional) {
    return `- ${subject} (\`${hash}\`)`;
  }
  const [, , scope, breaking, desc] = conventional;
  const cleanDesc = desc.charAt(0).toUpperCase() + desc.slice(1);
  const prefix = scope ? `**${scope}:** ` : "";
  const breakTag = breaking ? "[Breaking] " : "";
  return `- ${breakTag}${prefix}${cleanDesc} (\`${hash}\`)`;
}

function classifyCommits(commits) {
  const buckets = {
    highlights: [],
    fixes: [],
    maintenance: [],
  };

  for (const commit of commits) {
    const match = /^([a-zA-Z]+)(?:\([^)]+\))?!?:\s*/.exec(commit.subject);
    const type = match ? match[1].toLowerCase() : "";
    if (type === "feat") {
      buckets.highlights.push(formatCommitBullet(commit));
    } else if (type === "fix" || type === "perf" || type === "refactor") {
      buckets.fixes.push(formatCommitBullet(commit));
    } else {
      buckets.maintenance.push(formatCommitBullet(commit));
    }
  }

  return buckets;
}

function buildReleaseMarkdown({ version, prevTag, summary, commits }) {
  const today = new Date().toISOString().slice(0, 10);
  const tag = `v${version}`;
  const appimageName = `AppImage-Hub-${version}-x86_64.AppImage`;
  const cleanSummary = sanitizeNoEmoji(
    summary ||
      "Feature additions, stability fixes, and workflow improvements for AppImage Hub."
  );

  const buckets = classifyCommits(commits);
  const sections = [];

  if (buckets.highlights.length > 0) {
    sections.push(`## Highlights\n\n${buckets.highlights.join("\n")}`);
  }
  if (buckets.fixes.length > 0) {
    sections.push(`## Fixed & Improved\n\n${buckets.fixes.join("\n")}`);
  }
  if (buckets.maintenance.length > 0) {
    sections.push(`## Maintenance & Tooling\n\n${buckets.maintenance.join("\n")}`);
  }
  if (sections.length === 0) {
    sections.push(
      "## Highlights\n\n- Maintenance and stability improvements."
    );
  }

  const compareLink = prevTag
    ? ` · [Compare ${prevTag}...${tag}](${REPO_URL}/compare/${prevTag}...${tag})`
    : "";

  const markdown = [
    `# AppImage Hub ${tag}`,
    "",
    `**${cleanSummary}**`,
    "",
    `Released ${today} · [Full changelog](${REPO_URL}/blob/${DEFAULT_BRANCH}/CHANGELOG.md)${compareLink}`,
    "",
    "---",
    "",
    sections.join("\n\n---\n\n"),
    "",
    "---",
    "",
    "## Upgrade Notes",
    "",
    `1. Download \`${appimageName}\` below (or use the built-in self-updater in Settings -> About).`,
    "2. Replace your existing AppImage and launch. Managed applications, settings, and sidecars carry over automatically.",
    "",
    "---",
    "",
    "## Download",
    "",
    "| File | SHA-256 |",
    "| --- | --- |",
    `| \`${appimageName}\` | *(Generated on release build)* |`,
    "",
    "- **Architecture:** x86_64",
    "- **Requires:** Linux desktop with FUSE 2/3 (or AppImage extract-and-run support)",
    "",
    "---",
    "",
    "## Verification",
    "",
    "- `cargo fmt --check`",
    "- `cargo clippy --all-targets --all-features -- -D warnings`",
    "- `cargo test --all-targets`",
    `- Packaging metadata synchronized to \`${tag}\``,
    "",
    `[Issues](${REPO_URL}/issues) · [Repository](${REPO_URL})`,
    "",
  ].join("\n");

  assertNoEmoji(markdown, "Generated RELEASE.md");
  return { markdown, buckets, cleanSummary, today };
}

function updateChangelog({ version, today, cleanSummary, buckets }) {
  if (!fs.existsSync(CHANGELOG_MD)) {
    return;
  }
  const existing = fs.readFileSync(CHANGELOG_MD, "utf8");
  if (existing.includes(`## ${version} `)) {
    return;
  }

  const parts = [`## ${version} — ${today}`, "", cleanSummary];
  if (buckets.highlights.length > 0) {
    parts.push("", "### Added", "", ...buckets.highlights);
  }
  if (buckets.fixes.length > 0) {
    parts.push("", "### Fixed & Improved", "", ...buckets.fixes);
  }
  if (buckets.maintenance.length > 0) {
    parts.push("", "### Maintenance", "", ...buckets.maintenance);
  }
  const block = `${parts.join("\n")}\n\n`;
  assertNoEmoji(block, "CHANGELOG.md entry");

  const insertMarker = /^## /m;
  const idx = existing.search(insertMarker);
  const updated =
    idx >= 0
      ? `${existing.slice(0, idx)}${block}${existing.slice(idx)}`
      : `${existing.trimEnd()}\n\n${block}`;
  fs.writeFileSync(CHANGELOG_MD, updated, "utf8");
}

function findAppImageInDir(dirPath, version) {
  if (!fs.existsSync(dirPath)) {
    return null;
  }
  const files = fs
    .readdirSync(dirPath)
    .map((name) => path.join(dirPath, name))
    .filter((full) => fs.statSync(full).isFile());

  const exact = files.find(
    (f) =>
      path.basename(f).startsWith(`AppImage-Hub-${version}-`) &&
      f.toLowerCase().endsWith(".appimage")
  );
  return (
    exact ?? files.find((f) => f.toLowerCase().endsWith(".appimage")) ?? null
  );
}

function cmdNext(positionals, flags) {
  const { version, baseline, latestTag } = resolveTargetVersion(positionals[0]);
  if (flags.json) {
    console.log(
      JSON.stringify(
        {
          baseline,
          latest_tag: latestTag,
          next_version: version,
          next_tag: `v${version}`,
        },
        null,
        2
      )
    );
  } else {
    console.log(version);
  }
}

function cmdBump(positionals) {
  const rawSpec = positionals[0];
  if (!rawSpec) {
    die(
      "Usage: node scripts/release/release-tool.mjs bump <X.Y.Z|patch|minor|major>"
    );
  }
  const { version } = resolveTargetVersion(rawSpec);
  applyBump(version);
}

function cmdNotes(positionals, flags) {
  const version = positionals[0]
    ? resolveTargetVersion(positionals[0]).version
    : readCargoVersion();
  const tags = listReleaseTags();
  const prevTag =
    typeof flags.since === "string"
      ? flags.since.trim()
      : tags.find((t) => t !== `v${version}`) ?? null;
  const summary = typeof flags.summary === "string" ? flags.summary : null;
  const commits = collectCommitsSince(prevTag);
  const { markdown, buckets, cleanSummary, today } = buildReleaseMarkdown({
    version,
    prevTag,
    summary,
    commits,
  });

  if (flags["dry-run"]) {
    console.log(markdown);
    return;
  }

  fs.writeFileSync(RELEASE_MD, markdown, "utf8");
  console.log(`Generated RELEASE.md for v${version} (${commits.length} commits since ${prevTag ?? "start"})`);

  if (!flags["no-changelog"]) {
    updateChangelog({ version, today, cleanSummary, buckets });
    console.log(`Updated CHANGELOG.md with v${version}`);
  }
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

  console.log("SHA-256 generated:");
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
      mismatches.push(
        `  - ${label}: expected ${expected}, found ${found ?? "missing"}`
      );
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

  if (flags["check-notes"]) {
    if (!fs.existsSync(RELEASE_MD)) {
      die("RELEASE.md is missing.");
    }
    const notes = fs.readFileSync(RELEASE_MD, "utf8");
    if (!notes.includes(`v${expected}`)) {
      die(`RELEASE.md does not reference v${expected}.`);
    }
    assertNoEmoji(notes, "RELEASE.md");
    console.log(`  [OK] RELEASE.md verified for v${expected} (emoji-free)`);
  }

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

function runVerificationGates(version) {
  runStep("cargo", ["fmt", "--check"]);
  runStep("cargo", [
    "clippy",
    "--all-targets",
    "--all-features",
    "--",
    "-D",
    "warnings",
  ]);
  runStep("cargo", ["test", "--all-targets"]);
  cmdVerify({ tag: `v${version}`, "check-notes": true });
}

function cmdPrepare(positionals, flags) {
  const { version, baseline, latestTag } = resolveTargetVersion(positionals[0]);
  const summary = typeof flags.summary === "string" ? flags.summary : null;
  const prevTag =
    typeof flags.since === "string"
      ? flags.since.trim()
      : latestTag !== `v${version}`
      ? latestTag
      : null;

  if (flags["dry-run"]) {
    const commits = collectCommitsSince(prevTag);
    const { markdown } = buildReleaseMarkdown({
      version,
      prevTag,
      summary,
      commits,
    });
    console.log(`[dry-run] Baseline: ${baseline} -> Target: v${version}`);
    console.log(`[dry-run] Commits since ${prevTag ?? "start"}: ${commits.length}`);
    console.log("--- RELEASE.md preview ---\n");
    console.log(markdown);
    return version;
  }

  applyBump(version);
  cmdNotes([version], {
    since: prevTag ?? undefined,
    summary: summary ?? undefined,
    "no-changelog": flags["no-changelog"],
  });

  if (!flags["skip-checks"]) {
    runVerificationGates(version);
  }

  console.log(`\nRelease v${version} is prepared and verified.`);
  return version;
}

function cmdPublish(positionals, flags) {
  const targetBranch =
    typeof flags.branch === "string" ? flags.branch.trim() : DEFAULT_BRANCH;
  const currentBranch = runGit(["rev-parse", "--abbrev-ref", "HEAD"]).trim();
  if (currentBranch !== targetBranch) {
    die(
      `Current branch is '${currentBranch}', expected '${targetBranch}'. Switch branches or pass --branch <name>.`
    );
  }

  // Catch remote pushes made from other chats/machines before tagging or pushing.
  runGit(["fetch", "origin", "--tags", "--quiet"], { allowFailure: true });
  const counts = runGit(
    ["rev-list", "--left-right", "--count", `origin/${targetBranch}...HEAD`],
    { allowFailure: true }
  );
  if (counts) {
    const [behind] = counts.trim().split(/\s+/).map(Number);
    if (behind > 0) {
      die(
        `Local '${targetBranch}' is ${behind} commit(s) behind 'origin/${targetBranch}'. Pull or rebase changes from other sessions before releasing.`
      );
    }
  }

  const { version } = resolveTargetVersion(positionals[0]);
  const tag = `v${version}`;
  const existingTags = listReleaseTags();
  if (existingTags.includes(tag)) {
    die(`Git tag '${tag}' already exists.`);
  }

  if (flags["dry-run"]) {
    cmdPrepare(positionals, flags);
    console.log("[dry-run] Would execute:");
    console.log("  git add -A");
    console.log(`  git commit -m "chore: release ${tag}"`);
    console.log(`  git tag -a ${tag} -m "AppImage Hub ${tag}"`);
    console.log(`  git push origin ${targetBranch} ${tag}`);
    return;
  }

  cmdPrepare(positionals, flags);

  runGit(["add", "-A"], { inherit: true });
  runGit(["commit", "-m", `chore: release ${tag}`], { inherit: true });
  runGit(["tag", "-a", tag, "-m", `AppImage Hub ${tag}`], { inherit: true });
  runGit(["push", "origin", targetBranch, tag], { inherit: true });

  console.log(
    `\nPushed ${targetBranch} and ${tag}. GitHub Actions will now build and publish the release.`
  );
}

function printHelp() {
  console.log(`AppImage Hub — Release Tool

Commands:
  next     [patch|minor|major|<X.Y.Z>]        Compute the next SemVer from latest tag / Cargo.toml
  bump     <X.Y.Z|patch|minor|major>          Sync SemVer across Cargo.toml, Cargo.lock, and packaging metadata
  notes    [<X.Y.Z>] [--summary "..."]        Generate clean, zero-emoji RELEASE.md and update CHANGELOG.md
  prepare  [patch|minor|major|<X.Y.Z>]        Bump version, generate notes, and run fmt/clippy/test/verify
  publish  [patch|minor|major|<X.Y.Z>]        Prepare, commit to production, tag vX.Y.Z, and push to trigger CI
  checksum [--dir <dir>] [--version <X.Y.Z>]  Compute SHA-256 digest for the built .AppImage in dist/
  verify   [--dir <dir>] [--tag <vX.Y.Z>]     Verify 5-file version parity, optional --check-notes, and SHA-256

Options:
  --summary "<text>"   Custom release summary line for RELEASE.md / CHANGELOG.md
  --since <tag>        Override base tag used to collect commits
  --branch <name>      Target release branch for publish (default: production)
  --check-notes        Verify RELEASE.md matches version and contains zero emojis
  --no-changelog       Skip prepending the entry to CHANGELOG.md
  --skip-checks        Skip cargo fmt/clippy/test during prepare/publish
  --dry-run            Preview version, notes, and git actions without modifying files
  --json               Output machine-readable JSON (for 'next')

Examples:
  node scripts/release/release-tool.mjs next patch --json
  node scripts/release/release-tool.mjs prepare patch --dry-run
  node scripts/release/release-tool.mjs publish patch --summary "Add portable apps list export/import."
`);
}

const { positionals, flags } = parseArgs(process.argv.slice(2));
const command = positionals[0];

if (!command || flags.help) {
  printHelp();
  process.exit(0);
}

switch (command) {
  case "next":
    cmdNext(positionals.slice(1), flags);
    break;
  case "bump":
    cmdBump(positionals.slice(1));
    break;
  case "notes":
    cmdNotes(positionals.slice(1), flags);
    break;
  case "prepare":
    cmdPrepare(positionals.slice(1), flags);
    break;
  case "publish":
    cmdPublish(positionals.slice(1), flags);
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
