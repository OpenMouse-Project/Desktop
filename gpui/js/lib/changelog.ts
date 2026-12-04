// Optional per-version overrides for the auto-generated changelog.
//
// By default, gpui/js/build.mjs generates release notes automatically from git
// tags and Conventional Commits (`feat:` -> New, `perf:` -> Improved,
// `fix:` -> Fixed). Add an entry here only if you want custom wording for a
// specific release version.

export type ChangelogPlatform = "windows" | "macos" | "linux";

export type ChangelogItem =
  | string
  | {
      text: string;
      platforms?: ChangelogPlatform[];
    };

export interface ChangelogEntry {
  version: string;
  /** ISO date (YYYY-MM-DD), not a Date — this is display-only, never compared. */
  date: string;
  changes: ChangelogItem[];
}

export const CHANGELOG: ChangelogEntry[] = [];
