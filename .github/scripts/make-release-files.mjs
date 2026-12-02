// Writes the two files a release publishes besides the installer itself:
//
//   latest.json  what the app's update check reads
//                (releases/latest/download/latest.json): the newest version,
//                its notes, and where to download the installer, with the
//                installer's SHA-256 so an in-app updater can verify what it
//                downloaded.
//   notes.md     the release description on GitHub.
//
// Platform keys: the app looks up its own key in `update_check::current_platform_key`
// and self-updates only from entries it finds there (it runs the download as an
// installer). Linux ships a tarball, which cannot be run, so its entry is
// `linux-x86_64-tarball`, not `linux-x86_64`: the app never matches it, shows
// "update available" and sends Linux users to the release page. Do not rename
// it to `linux-x86_64` without writing a Linux updater first.
//
// Notes come from the app's own changelog (gpui/js/dist/changelog.json,
// produced by gpui/build.rs from gpui/js/lib/changelog.ts), so the release
// page and the in-app "What's new" always say the same thing.
//
// Usage:
//   node make-release-files.mjs <tag> <repo> <out-dir> <changelog-json> <platform>=<file> [...]
//
// Example:
//   node make-release-files.mjs v1.0.0 OpenMouse-Project/Desktop release \
//     gpui/js/dist/changelog.json \
//     windows-x86_64=release/OpenMouseDesktopSetup.exe \
//     macos-aarch64=release/OpenMouse.dmg \
//     linux-x86_64-tarball=release/openmouse-desktop-linux-x86_64.tar.gz

import { createHash } from "node:crypto";
import { readFileSync, statSync, writeFileSync } from "node:fs";
import path from "node:path";

const [tag, repo, outDir, changelogPath, ...platformArgs] = process.argv.slice(2);
if (!tag || !repo || !outDir || !changelogPath || platformArgs.length === 0) {
  console.error(
    "usage: make-release-files.mjs <tag> <repo> <out-dir> <changelog-json> <platform>=<file> [...]"
  );
  process.exit(2);
}

const version = tag.replace(/^v/, "");
const changelog = JSON.parse(readFileSync(changelogPath, "utf8"));
const entry = changelog.find((item) => item.version === version);
if (!entry) {
  console.error(`gpui/js/lib/changelog.ts has no entry for ${version}; add one before releasing.`);
  process.exit(1);
}

const PLATFORM_ORDER = ["windows", "macos", "linux"];
const PLATFORM_LABELS = {
  windows: "Windows",
  macos: "macOS",
  linux: "Linux",
};

function normalizeChange(item) {
  if (typeof item === "string") {
    return { text: item, platforms: [] };
  }
  const raw = Array.isArray(item?.platforms) ? item.platforms : [];
  const unique = PLATFORM_ORDER.filter((p) => raw.includes(p));
  const platforms = unique.length === PLATFORM_ORDER.length ? [] : unique;
  return { text: String(item?.text ?? ""), platforms };
}

function platformLabel(platforms) {
  if (platforms.length === 0) return "All Platforms";
  return platforms.map((p) => PLATFORM_LABELS[p] ?? p).join(" & ");
}

const normalizedChanges = entry.changes.map(normalizeChange);

const notes = normalizedChanges
  .map(({ text, platforms }) =>
    platforms.length > 0 ? `- [${platformLabel(platforms)}] ${text}` : `- ${text}`
  )
  .join("\n");

function formatKindGroups(lines, headingPrefix) {
  const groups = [
    { prefix: "New:", title: "New", items: [] },
    { prefix: "Improved:", title: "Improved", items: [] },
    { prefix: "Fixed:", title: "Fixed", items: [] },
    { prefix: null, title: "Other", items: [] },
  ];
  for (const line of lines) {
    const matched = groups.find((g) => g.prefix && line.startsWith(g.prefix));
    if (matched) {
      matched.items.push(line.slice(matched.prefix.length).trim());
    } else {
      groups[3].items.push(line);
    }
  }
  return groups
    .filter((g) => g.items.length > 0)
    .map((g) => `${headingPrefix} ${g.title}\n\n${g.items.map((item) => `- ${item}`).join("\n")}`)
    .join("\n\n");
}

// Format GitHub Release notes grouped by OS (when OS-specific items exist) and
// by section (matching the in-app Updates UI).
function formatReleaseMarkdown(changes) {
  const hasPlatformSpecific = changes.some((c) => c.platforms.length > 0);
  if (!hasPlatformSpecific) {
    return formatKindGroups(
      changes.map((c) => c.text),
      "###"
    );
  }

  const buckets = new Map();
  for (const change of changes) {
    const key = change.platforms.join(",");
    if (!buckets.has(key)) {
      buckets.set(key, { platforms: change.platforms, lines: [] });
    }
    buckets.get(key).lines.push(change.text);
  }

  const ordered = [...buckets.values()].sort((a, b) => {
    if (a.platforms.length !== b.platforms.length) {
      return a.platforms.length - b.platforms.length;
    }
    for (let i = 0; i < a.platforms.length; i++) {
      const diff = PLATFORM_ORDER.indexOf(a.platforms[i]) - PLATFORM_ORDER.indexOf(b.platforms[i]);
      if (diff !== 0) return diff;
    }
    return 0;
  });

  return ordered
    .map(({ platforms, lines }) => `### ${platformLabel(platforms)}\n\n${formatKindGroups(lines, "####")}`)
    .join("\n\n");
}

const releaseMarkdown = formatReleaseMarkdown(normalizedChanges);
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
    url: `https://github.com/${repo}/releases/download/${tag}/${asset}`,
    sha256: createHash("sha256").update(data).digest("hex"),
    size: statSync(filePath).size,
  };
}

const latest = {
  version,
  notes,
  pub_date: new Date().toISOString(),
  platforms,
};

writeFileSync(path.join(outDir, "latest.json"), `${JSON.stringify(latest, null, 2)}\n`);
writeFileSync(path.join(outDir, "notes.md"), `${releaseMarkdown}\n`);
console.log(`wrote latest.json (${Object.keys(platforms).join(", ")}) and notes.md for ${version}`);
