// Writes the two files the nightly prerelease publishes besides the binaries:
//
//   latest.json  what the app's update check reads on the Nightly channel
//                (releases/download/nightly/latest.json). Same shape as the
//                stable latest.json, plus `channel`, an integer `build`
//                (UTC commit timestamp YYYYMMDDHHMM, so a newer build always
//                compares greater) and the `commit` it was built from.
//   notes.md     the prerelease description on GitHub.
//
// Platform keys match the stable release (see make-release-files.mjs): only
// `windows-x86_64` and `macos-aarch64-dmg` are self-updatable by the app; the
// Linux tarball cannot be run as an installer, so its key is
// `linux-x86_64-tarball`.
//
// Notes are the commit subjects since the previous nightly (PREV_COMMIT), or
// the last 20 commits when there is none (first nightly, or the previous
// commit is no longer in history).
//
// Inputs come from the environment so the workflow does not need to quote
// them through the shell:
//   VERSION            e.g. 1.10.0-nightly.202612180300
//   BUILD              e.g. 202612180300
//   SHA                the commit the build came from
//   PREV_COMMIT        commit of the previous nightly (may be empty)
//   GITHUB_REPOSITORY  owner/name, used to build download URLs
//
// Usage:
//   node make-nightly-files.mjs <out-dir> <platform>=<file> [...]
//
// Example:
//   node make-nightly-files.mjs release \
//     windows-x86_64=release/OpenMouseDesktopSetup-nightly.202612180300.exe \
//     macos-aarch64-dmg=release/OpenMouse-nightly.202612180300.dmg \
//     linux-x86_64-tarball=release/openmouse-desktop-nightly.202612180300-linux-x86_64.tar.gz

import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";

const [outDir, ...platformArgs] = process.argv.slice(2);
if (!outDir || platformArgs.length === 0) {
  console.error("usage: make-nightly-files.mjs <out-dir> <platform>=<file> [...]");
  process.exit(2);
}

function requireEnv(name) {
  const value = (process.env[name] ?? "").trim();
  if (!value) {
    console.error(`make-nightly-files.mjs: ${name} is not set`);
    process.exit(2);
  }
  return value;
}

const version = requireEnv("VERSION");
const buildText = requireEnv("BUILD");
const sha = requireEnv("SHA");
const repo = requireEnv("GITHUB_REPOSITORY");
const prevCommit = (process.env.PREV_COMMIT ?? "").trim();

if (!/^\d+$/.test(buildText)) {
  console.error(`make-nightly-files.mjs: BUILD must be digits only, got "${buildText}"`);
  process.exit(2);
}
const build = Number.parseInt(buildText, 10);

function git(...args) {
  return execFileSync("git", args, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
}

function subjects(range, extra = []) {
  return git("log", "--no-merges", "--format=%s", ...extra, range)
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

// Commit subjects since the previous nightly. A missing/unreachable
// PREV_COMMIT (history rewritten, shallow clone) falls back to the last 20.
let changes = [];
let since = null;
if (prevCommit && prevCommit !== sha) {
  try {
    changes = subjects(`${prevCommit}..${sha}`);
    since = prevCommit;
  } catch {
    changes = [];
  }
}
if (!since && prevCommit !== sha) {
  changes = subjects(sha, ["-n", "20"]);
}

const bullets = changes.map((subject) => `- ${subject}`);
const notes = bullets.length > 0 ? bullets.join("\n") : "- No code changes since the previous nightly.";

const platforms = {};
for (const spec of platformArgs) {
  const eq = spec.indexOf("=");
  if (eq <= 0 || eq === spec.length - 1) {
    console.error(`invalid platform asset argument (expected <platform>=<file>): ${spec}`);
    process.exit(2);
  }
  const platform = spec.slice(0, eq);
  const filePath = spec.slice(eq + 1);
  const data = readFileSync(filePath);
  const asset = path.basename(filePath);
  platforms[platform] = {
    url: `https://github.com/${repo}/releases/download/nightly/${asset}`,
    sha256: createHash("sha256").update(data).digest("hex"),
    size: statSync(filePath).size,
  };
}

const latest = {
  version,
  channel: "nightly",
  build,
  commit: sha,
  notes,
  pub_date: new Date().toISOString(),
  platforms,
};

const heading = since
  ? `Changes since the previous nightly (\`${since.slice(0, 7)}\`):`
  : "Recent changes:";
const notesMd = [
  `**Nightly build ${version}**`,
  "",
  `Built from commit \`${sha.slice(0, 7)}\`. Nightly builds are untested previews and may be unstable; they update to the next nightly or switch back to Stable from within the app.`,
  "",
  heading,
  "",
  notes,
  "",
].join("\n");

mkdirSync(outDir, { recursive: true });
writeFileSync(path.join(outDir, "latest.json"), `${JSON.stringify(latest, null, 2)}\n`);
writeFileSync(path.join(outDir, "notes.md"), notesMd);
console.log(`wrote latest.json (${Object.keys(platforms).join(", ")}) and notes.md for ${version}`);
