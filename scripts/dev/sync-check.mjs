#!/usr/bin/env node
/**
 * AppImage Hub — Cross-Chat Change & Sync Detector
 *
 * Zero-dependency Node.js CLI that catches commits, pushes, working-tree edits,
 * and doc drift made in other AI chats or terminals since the latest push
 * (or since the last recorded chat checkpoint).
 *
 * Usage:
 *   node scripts/dev/sync-check.mjs [--fetch] [--mark] [--json] [--strict]
 */

import { execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT = path.resolve(__dirname, "../..");
const CHECKPOINT_FILE = path.join(ROOT, ".git", "ai-sync-checkpoint.json");

function parseArgs(argv) {
  const flags = {};
  for (const arg of argv) {
    if (arg === "--help" || arg === "-h") flags.help = true;
    else if (arg === "--fetch") flags.fetch = true;
    else if (arg === "--mark") flags.mark = true;
    else if (arg === "--json") flags.json = true;
    else if (arg === "--strict") flags.strict = true;
  }
  return flags;
}

function runGit(args) {
  try {
    return execFileSync("git", args, {
      cwd: ROOT,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
    }).trim();
  } catch {
    return null;
  }
}

function walkRs(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walkRs(full, out);
    else if (entry.isFile() && entry.name.endsWith(".rs")) out.push(full);
  }
  return out;
}

function readCheckpoint() {
  if (!fs.existsSync(CHECKPOINT_FILE)) return null;
  try {
    return JSON.parse(fs.readFileSync(CHECKPOINT_FILE, "utf8"));
  } catch {
    return null;
  }
}

function writeCheckpoint(data) {
  fs.writeFileSync(CHECKPOINT_FILE, `${JSON.stringify(data, null, 2)}\n`, "utf8");
}

function parseLogLines(raw) {
  if (!raw) return [];
  return raw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const [hash, date, subject = ""] = line.split("\x1f");
      return { hash, date, subject };
    });
}

function findUnmappedSrcFiles() {
  const archPath = path.join(ROOT, "docs", "ARCHITECTURE_MAP.md");
  if (!fs.existsSync(archPath)) return [];
  const arch = fs.readFileSync(archPath, "utf8");
  return walkRs(path.join(ROOT, "src"))
    .map((f) => path.relative(ROOT, f).replaceAll(path.sep, "/"))
    .filter((rel) => rel !== "src/main.rs" && rel !== "src/ui/mod.rs")
    .filter((rel) => !arch.includes(rel))
    .sort();
}

function main() {
  const flags = parseArgs(process.argv.slice(2));
  if (flags.help) {
    console.log(`AppImage Hub — Cross-Chat Change & Sync Detector

Usage:
  node scripts/dev/sync-check.mjs [options]

Options:
  --fetch    Run 'git fetch origin --tags --quiet' before checking ahead/behind
  --mark     Save current HEAD and working-tree digest as the local checkpoint
  --json     Emit machine-readable JSON
  --strict   Exit with code 1 if behind upstream, unpushed commits exist, or tree is dirty
`);
    process.exit(0);
  }

  let fetchOk = null;
  if (flags.fetch) {
    fetchOk = runGit(["fetch", "origin", "--tags", "--quiet"]) !== null;
  }

  const branch = runGit(["rev-parse", "--abbrev-ref", "HEAD"]) ?? "unknown";
  const headFull = runGit(["rev-parse", "HEAD"]) ?? "unknown";
  const headShort = headFull.slice(0, 7);
  const headSubject = runGit(["log", "-1", "--pretty=format:%s"]) ?? "";
  const upstream =
    runGit(["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]) ??
    (runGit(["rev-parse", "--verify", `origin/${branch}`]) ? `origin/${branch}` : null);

  let ahead = 0;
  let behind = 0;
  let unpushedCommits = [];
  let incomingCommits = [];

  if (upstream) {
    const counts = runGit(["rev-list", "--left-right", "--count", `${upstream}...HEAD`]);
    if (counts) {
      const [b, a] = counts.split(/\s+/).map(Number);
      behind = Number.isFinite(b) ? b : 0;
      ahead = Number.isFinite(a) ? a : 0;
    }
    if (ahead > 0) {
      unpushedCommits = parseLogLines(
        runGit(["log", `${upstream}..HEAD`, "--pretty=format:%h\x1f%cs\x1f%s"])
      );
    }
    if (behind > 0) {
      incomingCommits = parseLogLines(
        runGit(["log", `HEAD..${upstream}`, "--pretty=format:%h\x1f%cs\x1f%s"])
      );
    }
  }

  const statusShort = runGit(["status", "--short"]) ?? "";
  const dirtyFiles = statusShort
    ? statusShort.split(/\r?\n/).filter(Boolean)
    : [];
  const diffStat = dirtyFiles.length > 0 ? runGit(["diff", "--stat", "HEAD"]) ?? "" : "";
  const treeDigest = crypto
    .createHash("sha256")
    .update(`${headFull}\n${statusShort}\n${diffStat}`)
    .digest("hex")
    .slice(0, 12);

  const latestTag = (runGit(["tag", "-l", "v*", "--sort=-v:refname"]) ?? "")
    .split(/\r?\n/)
    .find(Boolean) ?? null;
  const commitsSinceTag = latestTag
    ? parseLogLines(runGit(["log", `${latestTag}..HEAD`, "--pretty=format:%h\x1f%cs\x1f%s"]))
    : [];

  const prevCheckpoint = readCheckpoint();
  let commitsSinceCheckpoint = [];
  let checkpointChanged = false;
  if (prevCheckpoint && prevCheckpoint.head) {
    if (prevCheckpoint.head !== headFull) {
      checkpointChanged = true;
      commitsSinceCheckpoint = parseLogLines(
        runGit(["log", `${prevCheckpoint.head}..HEAD`, "--pretty=format:%h\x1f%cs\x1f%s"])
      );
    } else if (prevCheckpoint.tree_digest !== treeDigest) {
      checkpointChanged = true;
    }
  }

  const unmappedSrcFiles = findUnmappedSrcFiles();

  const report = {
    branch,
    head: headShort,
    head_subject: headSubject,
    upstream,
    fetched: fetchOk,
    ahead,
    behind,
    latest_tag: latestTag,
    unpushed_commits: unpushedCommits,
    incoming_commits: incomingCommits,
    commits_since_tag: commitsSinceTag,
    dirty_files: dirtyFiles,
    checkpoint_previous: prevCheckpoint ? prevCheckpoint.head.slice(0, 7) : null,
    checkpoint_changed: checkpointChanged,
    commits_since_checkpoint: commitsSinceCheckpoint,
    unmapped_src_files: unmappedSrcFiles,
  };

  if (flags.mark) {
    writeCheckpoint({
      head: headFull,
      branch,
      tree_digest: treeDigest,
      marked_at: new Date().toISOString(),
    });
  }

  if (flags.json) {
    console.log(JSON.stringify(report, null, 2));
  } else {
    console.log(`Sync Check — ${branch} @ ${headShort} (${headSubject})`);
    if (upstream) {
      console.log(`  Upstream (${upstream}): ${ahead} ahead, ${behind} behind${flags.fetch ? (fetchOk ? " [fetched]" : " [fetch failed]") : ""}`);
    } else {
      console.log("  Upstream: none configured");
    }
    console.log(`  Latest tag: ${latestTag ?? "none"} (${commitsSinceTag.length} commits since tag)`);

    if (incomingCommits.length > 0) {
      console.log(`\nIncoming commits on ${upstream} (pull/rebase before editing!):`);
      for (const c of incomingCommits) console.log(`  <- ${c.hash} (${c.date}) ${c.subject}`);
    }

    if (unpushedCommits.length > 0) {
      console.log(`\nLocal commits since latest push (${upstream}..HEAD):`);
      for (const c of unpushedCommits) console.log(`  -> ${c.hash} (${c.date}) ${c.subject}`);
    }

    if (commitsSinceCheckpoint.length > 0) {
      console.log(`\nNew commits since last chat checkpoint (${prevCheckpoint.head.slice(0, 7)}..HEAD):`);
      for (const c of commitsSinceCheckpoint) console.log(`  *  ${c.hash} (${c.date}) ${c.subject}`);
    } else if (checkpointChanged && dirtyFiles.length > 0) {
      console.log("\nWorking tree changed since last chat checkpoint.");
    }

    if (dirtyFiles.length > 0) {
      console.log(`\nUncommitted changes (${dirtyFiles.length} files):`);
      for (const line of dirtyFiles.slice(0, 25)) console.log(`  ${line}`);
      if (dirtyFiles.length > 25) console.log(`  ... and ${dirtyFiles.length - 25} more`);
    } else {
      console.log("  Working tree: clean");
    }

    if (unmappedSrcFiles.length > 0) {
      console.log(`\nUnmapped src/ files missing from docs/ARCHITECTURE_MAP.md:`);
      for (const f of unmappedSrcFiles) console.log(`  [DRIFT] ${f}`);
    }

    if (flags.mark) {
      console.log(`\n[OK] Checkpoint updated to ${headShort} (${treeDigest}).`);
    }
  }

  if (flags.strict && (behind > 0 || ahead > 0 || dirtyFiles.length > 0)) {
    process.exit(1);
  }
}

main();
