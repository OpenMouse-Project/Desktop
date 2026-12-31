// Bundles js/entry.ts (and, through it, @openmouse/protocol plus the Tauri
// app's js/native-hid/*) into one script for the embedded QuickJS runtime.
// Run from build.rs; output is js/dist/bundle.js.
import { build } from "../../node_modules/esbuild/lib/main.js";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { redragonSpeedup } from "./redragon-speedup.mjs";
import { travelRate } from "./travel-rate.mjs";

function writeIfChanged(filePath, nextContent) {
  const buf = Buffer.isBuffer(nextContent) ? nextContent : Buffer.from(nextContent, "utf8");
  try {
    const prev = fs.readFileSync(filePath);
    if (prev.equals(buf)) return;
  } catch {}
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, buf);
}

const here = path.dirname(fileURLToPath(import.meta.url));
const bundleResult = await build({
  entryPoints: [path.join(here, "entry.ts")],
  outfile: path.join(here, "dist/bundle.js"),
  write: false,
  bundle: true,
  format: "iife",
  target: "es2020",
  platform: "neutral",
  mainFields: ["module", "main"],
  conditions: ["import"],
  // Identifiers are mangled too, but `keepNames` preserves the constructor
  // names scan.ts reports in its errors. Together that is ~25% off the bundle
  // (879 KB -> 657 KB at the time of writing), which is source QuickJS has to
  // parse on first device use.
  minifyWhitespace: true,
  minifySyntax: true,
  minifyIdentifiers: true,
  keepNames: true,
  legalComments: "none",
  plugins: [redragonSpeedup, travelRate],
  alias: {
    "@tauri-apps/api/core": path.join(here, "shims/tauri-core.ts"),
    "@tauri-apps/api/event": path.join(here, "shims/tauri-event.ts"),
  },
  logLevel: "warning",
});
writeIfChanged(path.join(here, "dist/bundle.js"), bundleResult.outputFiles[0].contents);

// Auto-generate the changelog from git tags and Conventional Commits, with
// optional manual overrides in js/lib/changelog.ts. Both the in-app Updates
// page and the GitHub Release workflow read js/dist/changelog.json.
function readManualOverrides() {
  const byVersion = new Map();
  const changelogPath = path.join(here, "lib/changelog.ts");
  if (!fs.existsSync(changelogPath)) return byVersion;
  return build({
    entryPoints: [changelogPath],
    bundle: true,
    format: "cjs",
    platform: "node",
    write: false,
    logLevel: "warning",
  }).then((res) => {
    const mod = { exports: {} };
    new Function("module", "exports", res.outputFiles[0].text)(mod, mod.exports);
    for (const entry of mod.exports.CHANGELOG ?? []) {
      byVersion.set(entry.version, entry);
    }
    return byVersion;
  });
}

function git(...args) {
  return execFileSync("git", args, {
    cwd: path.join(here, "../.."),
    encoding: "utf8",
    stdio: ["ignore", "pipe", "ignore"],
  }).trim();
}

function readCargoVersion() {
  const toml = fs.readFileSync(path.join(here, "../Cargo.toml"), "utf8");
  const match = toml.match(/^version\s*=\s*"([^"]+)"/m);
  return match ? match[1] : "0.0.0";
}

const PLATFORM_ORDER = ["windows", "macos", "linux"];

function detectPlatforms(scope, text) {
  const found = new Set();
  if (scope) {
    for (const token of scope.toLowerCase().split(/[,/|+&\s]+/)) {
      if (token === "windows" || token === "win" || token === "win32") found.add("windows");
      else if (token === "macos" || token === "mac" || token === "osx" || token === "darwin") found.add("macos");
      else if (
        token === "linux" ||
        token === "arch" ||
        token === "aur" ||
        token === "ubuntu" ||
        token === "fedora" ||
        token === "debian" ||
        token === "wayland" ||
        token === "x11"
      ) {
        found.add("linux");
      }
    }
  }
  if (/\bwindows\b/i.test(text)) found.add("windows");
  if (/\bmacos\b/i.test(text)) found.add("macos");
  if (/\blinux\b/i.test(text)) found.add("linux");

  if (found.size === 0 || found.size === PLATFORM_ORDER.length) return null;
  return PLATFORM_ORDER.filter((p) => found.has(p));
}

function formatCommitSubject(subject) {
  if (/^Merge\b/i.test(subject)) return null;
  const match = subject.match(/^([a-z]+)(?:\(([^)]+)\))?(!)?:\s*(.+)$/i);
  if (!match) return null;
  const type = match[1].toLowerCase();
  const scope = (match[2] ?? "").trim();
  const text = match[4].trim();
  if (!text) return null;
  let formatted = null;
  if (type === "feat") formatted = `New: ${text}`;
  else if (type === "perf") formatted = `Improved: ${text}`;
  else if (type === "fix") formatted = `Fixed: ${text}`;
  // Skip internal commits (chore, ci, docs, refactor, test, build, style)
  if (!formatted) return null;
  const platforms = detectPlatforms(scope, text);
  return platforms ? { text: formatted, platforms } : formatted;
}

function collectChanges(range, maxCount = 30) {
  const args = ["log", "--no-merges"];
  if (maxCount > 0) args.push(`--max-count=${maxCount}`);
  args.push("--format=%s");
  if (range) args.push(range);
  const raw = git(...args);
  if (!raw) return [];
  const seen = new Set();
  const changes = [];
  for (const line of raw.split(/\r?\n/)) {
    const formatted = formatCommitSubject(line.trim());
    const key = typeof formatted === "string" ? formatted : formatted?.text;
    if (formatted && key && !seen.has(key)) {
      seen.add(key);
      changes.push(formatted);
    }
  }
  return changes;
}

const STABLE_TAG = /^v\d+\.\d+\.\d+$/;

function tagList() {
  try {
    const out = git("tag", "--list", "v*.*.*", "--sort=-v:refname");
    return out ? out.split(/\r?\n/).filter((tag) => STABLE_TAG.test(tag)) : [];
  } catch {
    return null;
  }
}

function currentNightlyVersion(baseVersion) {
  const build = (process.env.OPENMOUSE_BUILD ?? "").trim();
  return build ? `${baseVersion}-nightly.${build}` : `${baseVersion}-nightly`;
}

function isNightlyBuild() {
  return (process.env.OPENMOUSE_CHANNEL ?? "").trim().toLowerCase() === "nightly";
}

function tryGit(...args) {
  try {
    return git(...args);
  } catch {
    return null;
  }
}

function tryCollectChanges(range, maxCount) {
  try {
    return collectChanges(range, maxCount);
  } catch {
    return null;
  }
}

function collectTaggedEntries(tags, overrides, maxTags = 10) {
  const entries = [];
  const limit = Math.min(tags.length, maxTags);
  for (let i = 0; i < limit; i++) {
    const tag = tags[i];
    const version = tag.replace(/^v/, "");
    if (overrides.has(version)) {
      entries.push(overrides.get(version));
      continue;
    }
    const prevTag = tags[i + 1] ?? null;
    const range = prevTag ? `${prevTag}..${tag}` : tag;
    let date = new Date().toISOString().slice(0, 10);
    try {
      date = git("log", "-1", "--format=%cs", tag) || date;
    } catch {}
    const changes = collectChanges(range);
    entries.push({
      version,
      date,
      changes: changes.length > 0 ? changes : ["Maintenance release"],
    });
  }
  return entries;
}

// Nightly builds follow the rolling `nightly` channel, showing the changes
// since the previous nightly (passed by the Nightly workflow as
// OPENMOUSE_PREV_COMMIT) at the top, followed by any earlier nightly changes
// since the newest stable tag and the recent stable release history.
function generateNightlyChangelog(overrides) {
  const baseVersion = readCargoVersion();
  if (!baseVersion) return null;
  const version = currentNightlyVersion(baseVersion);
  const tags = tagList();
  const latestTag = tags?.[0] ?? null;

  let date = new Date().toISOString().slice(0, 10);
  const head = tryGit("rev-parse", "HEAD");
  try {
    date = git("log", "-1", "--format=%cs") || date;
  } catch {}

  const prev = (process.env.OPENMOUSE_PREV_COMMIT ?? "").trim();
  const prevExists = Boolean(prev && tryGit("cat-file", "-e", `${prev}^{commit}`) !== null);
  const prevIsAncestorOfTag = Boolean(
    prevExists && latestTag && tryGit("merge-base", "--is-ancestor", prev, latestTag) !== null,
  );
  const usePrevRange = prevExists && !prevIsAncestorOfTag;

  let currentEntry;
  if (overrides.has(version)) {
    currentEntry = overrides.get(version);
  } else {
    let changes = [];
    let sameAsPrevious = false;
    let historyUnavailable = false;
    if (prev && head && prev === head) {
      sameAsPrevious = true;
    } else if (usePrevRange) {
      const collected = tryCollectChanges(`${prev}..HEAD`, 0);
      historyUnavailable = collected === null;
      changes = collected ?? [];
    } else if (head) {
      const collected = tryCollectChanges(latestTag ? `${latestTag}..HEAD` : null, 0);
      historyUnavailable = collected === null;
      changes = collected ?? [];
    }

    const fallback = historyUnavailable
      ? "Release notes unavailable for this nightly."
      : sameAsPrevious
        ? "No user-facing changes since the previous nightly."
        : "No user-facing changes since the previous release.";
    currentEntry = {
      version,
      date,
      changes: changes.length > 0 ? changes : [fallback],
    };
  }

  const entries = [currentEntry];

  // Include earlier nightly commits between the latest stable tag and `prev`
  // so nothing disappears from the timeline between the current nightly and
  // the last stable release.
  const earlierVersion = `${baseVersion}-nightly`;
  if (usePrevRange && version !== earlierVersion) {
    const earlierChanges = tryCollectChanges(latestTag ? `${latestTag}..${prev}` : prev, 0);
    if (earlierChanges && earlierChanges.length > 0) {
      const prevDate = tryGit("log", "-1", "--format=%cs", prev) || date;
      entries.push({
        version: earlierVersion,
        date: prevDate,
        changes: earlierChanges,
      });
    }
  }

  if (tags && tags.length > 0) {
    entries.push(...collectTaggedEntries(tags, overrides));
  }

  return entries;
}

function generateChangelogFromGit(overrides) {
  const cargoVersion = readCargoVersion();
  const tags = tagList();
  if (tags === null) return null;

  const entries = [];
  const latestTag = tags[0] ?? null;
  const latestTagVersion = latestTag ? latestTag.replace(/^v/, "") : null;

  // Include an entry for the current Cargo.toml version if it isn't tagged yet
  // (e.g. local dev builds or the commit being prepared for a release).
  if (cargoVersion && cargoVersion !== latestTagVersion) {
    if (overrides.has(cargoVersion)) {
      entries.push(overrides.get(cargoVersion));
    } else {
      let date = new Date().toISOString().slice(0, 10);
      try {
        date = git("log", "-1", "--format=%cs") || date;
      } catch {}
      const range = latestTag ? `${latestTag}..HEAD` : null;
      const changes = collectChanges(range);
      entries.push({
        version: cargoVersion,
        date,
        changes: changes.length > 0 ? changes : ["Maintenance release"],
      });
    }
  }

  // Add entries for tagged releases (up to the 10 most recent).
  entries.push(...collectTaggedEntries(tags, overrides));

  return entries.length > 0 ? entries : null;
}

const overrides = await readManualOverrides();
const generated = isNightlyBuild() ? generateNightlyChangelog(overrides) : generateChangelogFromGit(overrides);
const finalEntries = generated ?? [...overrides.values()];
writeIfChanged(path.join(here, "dist/changelog.json"), JSON.stringify(finalEntries, null, 2));
