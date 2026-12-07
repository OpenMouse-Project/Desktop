# OpenMouse v2 — End-User Install & Self-Update Upgrade Plan

## 1. Goals & Problem Statement

Make installing, verifying, and updating **OpenMouse v2** (`openmoused`, `omctl`, `openmouse`) on Linux & Omarchy effortless, safe, and self-healing—from first-time `curl | bash` or Arch `PKGBUILD` install through one-click in-app and CLI updates.

### Current Gaps Identified in the Workspace
1. **Installer assumes prebuilt local Cargo artifacts**: [install-linux.sh](file:///home/marvin/codes/Desktop/openmouse-v2/packaging/linux/install-linux.sh) exits if `target/release/{openmoused,omctl,openmouse-ui}` are missing, cannot download GitHub releases when piped via `curl | bash`, always calls `sudo` (breaks in non-TTY / GUI contexts where `pkexec` works), skips icon/desktop-database/PATH setup, and has no rollback if `openmoused` fails to start.
2. **Release workflows still target legacy `gpui/`**: [.github/workflows/release.yml](file:///home/marvin/codes/Desktop/.github/workflows/release.yml), [.github/workflows/dev-release-arch.yml](file:///home/marvin/codes/Desktop/.github/workflows/dev-release-arch.yml), and [.github/scripts/package-linux.sh](file:///home/marvin/codes/Desktop/.github/scripts/package-linux.sh) still build `gpui/target/release/openmouse-gpui` instead of `openmouse-v2`.
3. **Self-updater only checks, never applies**: [updater.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-platform/src/updater.rs) already has `check_for_update` and `download_and_verify` (SHA-256 + atomic `.part`), but there is no safe archive extraction, binary swap, rollback, or daemon restart pipeline.
4. **In-app UI & CLI lack update/diagnostics workflows**: [settings.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-ui/src/view/settings.rs) only emits a toast on "Check for Updates", and [openmouse-cli/src/main.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-cli/src/main.rs) has no `update`, `doctor`, or `version` commands.
5. **No Arch/Omarchy `PKGBUILD`**: Users on Arch/Omarchy cannot install system-wide via `makepkg -si` or AUR without hand-writing a package, and a self-updater must never overwrite Pacman-owned `/usr/bin/*` files.

---

## 2. End-to-End Architecture

```mermaid
flowchart TD
    GH["GitHub Releases (latest.json + tar.gz + .sha256)"]
    CURL["curl | bash (install-linux.sh)"]
    CLI["omctl update / omctl doctor"]
    UI["Rune UI Settings -> Updates & Health"]
    PKG["Arch / Omarchy PKGBUILD (pacman)"]

    UPD["openmouse-platform::updater (verify SHA-256, safe extract, atomic swap, rollback)"]
    DOC["openmouse-platform::doctor (udev, hidraw ACL, daemon, PATH, version skew)"]
    BIN["~/.local/bin/{openmoused, omctl, openmouse}"]
    SYS["systemd --user openmoused.service"]

    GH --> CURL
    GH --> UPD
    CLI --> UPD
    CLI --> DOC
    UI --> UPD
    UI --> DOC
    CURL --> BIN
    UPD --> BIN
    BIN --> SYS
    PKG -->|"Managed by pacman (/usr/bin) - self-update defers to pacman"| SYS
```

### Shared Release Artifact Contract (`openmouse-v2`)
Every release artifact (consumed identically by `install-linux.sh`, `omctl update`, and the Rune UI updater) follows one canonical layout:

- **Tarball name**:
  - Stable portable Linux: `openmouse-v2-linux-x86_64.tar.gz` (+ `.sha256`)
  - Arch dev prerelease: `openmouse-v2-${TAG}-arch-x86_64.tar.gz` (+ `.sha256`)
- **Tarball contents** (single top-level `openmouse/` directory):
  ```text
  openmouse/
    bin/openmoused
    bin/omctl
    bin/openmouse
    share/openmoused.service
    share/openmouse.desktop
    share/99-openmouse.rules
    share/openmouse.svg
    install-linux.sh
    uninstall-linux.sh
    VERSION
  ```
- **`latest.json` schema** (100% backwards-compatible with existing [updater.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-platform/src/updater.rs)):
  ```json
  {
    "version": "2.1.0",
    "notes": "Highlights for v2.1.0...",
    "platforms": {
      "linux-x86_64": {
        "url": "https://github.com/OpenMouse-Project/Desktop/releases/download/v2.1.0/openmouse-v2-linux-x86_64.tar.gz",
        "sha256": "<64-char-hex>",
        "size": 12345678
      }
    }
  }
  ```

---

## 3. Component-by-Component Plan

### Pillar 1 — Upgraded `install-linux.sh` & `uninstall-linux.sh`
**Files**: [install-linux.sh](file:///home/marvin/codes/Desktop/openmouse-v2/packaging/linux/install-linux.sh), [uninstall-linux.sh](file:///home/marvin/codes/Desktop/openmouse-v2/packaging/linux/uninstall-linux.sh), `openmouse-v2/packaging/omarchy/openmouse.svg`

1. **Three automatic source modes**:
   - **Packaged tarball mode** (running extracted tarball where `$SCRIPT_DIR/bin/openmoused` exists): installs directly from `$SCRIPT_DIR/bin/`.
   - **Local repo mode** (running from git checkout): uses `target/release/` if present, or builds automatically with `--build` / `--quick` (`--profile release-quick`) if binaries are missing or stale.
   - **Remote `curl | bash` mode** (no local repo/tarball detected, or `--from-release` passed): fetches `latest.json` (or `--version vX.Y.Z` / `--channel dev`), downloads tarball + `.sha256`, verifies checksum with `sha256sum -c` before extracting to `mktemp -d`, then delegates to the verified bundle's installer.
2. **Safe elevation for udev rules**:
   - Preserves the [packaging.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-platform/src/packaging.rs) test invariant: **always** installs from `$SCRIPT_DIR/99-openmouse.rules` via `install -Dm644 "$SCRIPT_DIR/99-openmouse.rules"` (never embeds `SUBSYSTEM==` rule lines inside `install-linux.sh`).
   - Skips elevation entirely when `/etc/udev/rules.d/99-openmouse.rules` is already identical (`cmp -s`).
   - When an update is needed: uses `sudo` if stdin is an interactive TTY, `pkexec` if a graphical desktop session (`WAYLAND_DISPLAY` / `DISPLAY`) is present without a TTY, or prints the exact one-line copyable command and continues without aborting the user-space install.
3. **Atomic binary swap + health-checked rollback**:
   - Stages binaries as `~/.local/bin/<name>.new`, backs up existing binaries to `~/.local/bin/<name>.prev`, atomically `mv -f` into place, stops stray dev `openmoused` processes holding `hid-owner.lock`, reloads & restarts `openmoused.service`.
   - Verifies `systemctl --user is-active openmoused.service` and `omctl status`. If startup fails, automatically restores `*.prev` backups, restarts the prior daemon, prints `journalctl --user -u openmoused -n 20`, and exits non-zero.
4. **Desktop & shell polish**:
   - Installs `openmouse.svg` icon into `~/.local/share/icons/hicolor/scalable/apps/openmouse.svg` and updates `openmouse.desktop` (`Icon=openmouse`, `Exec=%h/.local/bin/openmouse` or `openmouse`).
   - Runs `update-desktop-database` and `gtk-update-icon-cache` if available.
   - Checks whether `~/.local/bin` is in `$PATH` and prints the exact shell rc line if missing.
   - Supports `--dry-run`, `--skip-udev`, `--version <tag>`, `--quick`, and `--no-restart`.
5. **Upgraded `uninstall-linux.sh`**:
   - Adds `--purge` flag (opt-in deletion of `~/.config/openmouse` and `~/.local/state/openmouse`; default preserves user profiles/settings).
   - Cleans up `*.prev` backup binaries, icons, desktop entry, systemd unit, and udev rule (`pkexec`/`sudo` fallback).

---

### Pillar 2 — Shared Self-Updater & Diagnostics Engine (`openmouse-platform`)
**Files**: [updater.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-platform/src/updater.rs), new `openmouse-v2/crates/openmouse-platform/src/doctor.rs`, [openmouse-platform/src/lib.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-platform/src/lib.rs)

> [!IMPORTANT]
> Must strictly preserve `#![forbid(unsafe_code)]`, zero network access inside unit tests (use `http::tests::serve_once` local loopback server), and atomic file operations with cleanup on error.

1. **`updater.rs` extensions**:
   - `pub enum InstallKind { UserLocal(PathBuf), SystemPackage { manager: &'static str, bin_dir: PathBuf }, Custom(PathBuf) }` — inspects `current_exe()` and `/var/lib/pacman/local/openmouse-*` (or `/usr/bin` prefix) so self-update **never** fights Pacman or tries to write to root-owned `/usr/bin`.
   - `pub fn current_platform_key() -> &'static str` (e.g. `"linux-x86_64"`, `"linux-aarch64"`).
   - `pub fn parse_tar_and_extract_safe(archive_path: &Path, stage_dir: &Path) -> Result<StagedRelease, String>` — extracts verified `.tar.gz` (using pure-Rust `flate2` + `tar` crates, OR validated `tar --no-same-owner --no-same-permissions` invocation with pre-listing entry validation rejecting absolute paths, `..` traversal, and escaping symlinks; pure-Rust `flate2` + `tar` is cleaner and cross-platform if adding 2 lightweight workspace deps is acceptable—see Open Questions).
   - `pub fn apply_staged_update(staged: &StagedRelease, target_bin_dir: &Path, restart_daemon: bool) -> Result<AppliedUpdate, String>`:
     - Verifies all 3 binaries (`openmoused`, `omctl`, `openmouse`) exist, are non-empty, and have ELF magic (`\x7fELF`) on Linux.
     - Copies to `<bin>.new` with `0o755`, renames live `<bin>` → `<bin>.prev`, renames `<bin>.new` → `<bin>` (same filesystem atomic rename).
     - Updates `~/.config/systemd/user/openmoused.service` and `~/.local/share/applications/openmouse.desktop` if shipped in bundle.
     - Restarts `openmoused.service` via `systemctl --user daemon-reload && systemctl --user restart openmoused.service` and runs a 5-second health check on the daemon socket (`Ping` + `Hello`).
     - On any failure during swap or health check, automatically invokes `rollback_update(target_bin_dir)`.
   - `pub fn rollback_update(target_bin_dir: &Path) -> Result<(), String>` and `pub fn has_rollback_backup(target_bin_dir: &Path) -> bool`.
   - `pub fn check_udev_drift() -> UdevStatus` (`UpToDate`, `Missing`, `Outdated`, `UnsupportedOs`) comparing `/etc/udev/rules.d/99-openmouse.rules` and `/usr/lib/udev/rules.d/99-openmouse.rules` against `crate::packaging::UDEV_RULES`.

2. **New `doctor.rs` diagnostics module**:
   - `pub struct DoctorCheck { pub id: &'static str, pub label: String, pub status: CheckStatus, pub detail: String, pub fix_hint: Option<String> }` (`Ok`, `Warn`, `Fail`).
   - Checks performed:
     1. **Install layout & ownership**: binary locations (`openmoused`, `omctl`, `openmouse`), `UserLocal` vs `SystemPackage`, `~/.local/bin` in `$PATH`.
     2. **Daemon service**: `systemctl --user is-active openmoused.service`, `is-enabled`, socket file presence, lock-holder check (`daemon.lock`, `hid-owner.lock`).
     3. **Version alignment**: compares `omctl` version vs live daemon `Hello` / binary `--version` (flags version skew immediately!).
     4. **HID permissions & udev rules**: `check_udev_drift()`, plus scans `/dev/hidraw*` for supported vendor IDs (`046d`, `1532`, `1d57`, `3434`, `3710`, `373b`, `3837`, `4653`, `feed`) and verifies read/write access without opening the device via `hidapi` (preserving single-HID ownership!).
     5. **Desktop & GPU readiness**: desktop entry installed, icon installed, `WAYLAND_DISPLAY`/`DISPLAY` + Vulkan ICD presence.
   - `pub fn fix_udev_command() -> Vec<String>` and `pub fn run_fix_udev_elevated() -> Result<(), String>` (writes verified `packaging::UDEV_RULES` to a temp file, installs to `/etc/udev/rules.d/99-openmouse.rules` via `pkexec` or `sudo`, reloads & triggers `hidraw`).

---

### Pillar 3 — `omctl update`, `omctl doctor`, and `omctl version` (`openmouse-cli`)
**Files**: [openmouse-cli/src/main.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-cli/src/main.rs) (split into `src/cmd_update.rs` & `src/cmd_doctor.rs` to keep `main.rs` clean)

| Command | Behavior |
|---|---|
| `omctl version [--json]` | Prints `omctl` version, install type (`user` / `pacman`), and live `openmoused` reachability/version. |
| `omctl doctor [--json] [--fix-udev]` | Runs all `openmouse_platform::doctor` checks, prints crisp `OK` / `WARN` / `FAIL` table (or JSON), and optionally invokes elevated udev repair via `--fix-udev`. Non-zero exit if any `Fail` check exists. |
| `omctl update --check [--json]` | Fetches `latest.json` (respecting `OPENMOUSE_UPDATE_URL`), reports up-to-date vs available version + release notes + asset size. |
| `omctl update [--version <tag>] [--force]` | Checks install ownership (refuses gracefully with `pacman`/`paru` hint if system-managed), downloads + verifies SHA-256, atomically swaps binaries, restarts `openmoused.service`, verifies daemon health, and auto-rolls back on error. |
| `omctl update --rollback` | Restores `*.prev` binaries atomically and restarts `openmoused.service`. |

---

### Pillar 4 — In-App Updater & System Health in Rune UI (`openmouse-ui`)
**Files**: [state_extras.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-ui/src/state_extras.rs), [state.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-ui/src/state.rs), [settings.rs](file:///home/marvin/codes/Desktop/openmouse-v2/crates/openmouse-ui/src/view/settings.rs), new `openmouse-v2/crates/openmouse-ui/src/view/settings_updates.rs` (`<= 300` lines!)

1. **Explicit state machine (`AppUpdateState`)**:
   ```rust
   pub enum AppUpdateState {
       Idle,
       Checking,
       UpToDate { version: String },
       Available { version: String, notes: String, url: String, sha256: String, size: Option<u64> },
       Downloading { version: String },
       Applying { version: String },
       RestartReady { version: String },
       Failed { message: String },
   }
   ```
   - Driven off the UI main thread via `std::thread::spawn` + `EngineEvent` / `Arc<Mutex<...>>` + `wake_from_anywhere()` so Rune's frame loop never blocks (`0 ms` main-thread I/O!).
2. **Settings → "Updates & System Health" card** (`settings_updates.rs`):
   - **Update status row**: `Badge` (`Up to date` / `vX.Y.Z available` / `Arch Package` / `Restart to finish`), release notes summary, and action buttons:
     - **Check for Updates**
     - **Download & Install** (enabled for `UserLocal` installs when an update is available; shows indeterminate `Progress` during download/verify/swap)
     - **Restart OpenMouse** (spawns the newly installed `openmouse` binary cleanly and exits the current UI process)
     - **Rollback** (shown only when `has_rollback_backup()` is true)
     - For `SystemPackage` (Pacman/AUR) installs: shows an informative `Callout` with a one-click **Copy update command** button (`sudo pacman -Syu` / `paru -Syu openmouse`).
   - **Permissions & Service Health strip**:
     - Runs lightweight `doctor` check on demand (and flags missing/outdated udev rules with a warning `Callout`).
     - One-click **Fix HID Permissions** button invoking `pkexec` (with copyable terminal fallback if no polkit agent is active) + **Restart Daemon** button.
   - Keeps all existing `headless_ui.rs` keys (`om/settings/check_updates`, `om/settings/version`, `om/settings/daemon`) and AccessKit labels 100% intact.

---

### Pillar 5 — Arch / Omarchy `PKGBUILD` & GitHub Release Pipeline
**Files**:
- `openmouse-v2/packaging/linux/package-v2-linux.sh` — builds `openmouse-v2-<variant>.tar.gz`, `.sha256`, and generates/updates `latest.json`.
- `openmouse-v2/packaging/arch/PKGBUILD` — standard Arch/Omarchy package:
  - Builds `openmoused`, `omctl`, `openmouse-ui` (`cargo build --release --locked`).
  - Installs binaries into `/usr/bin/{openmoused,omctl,openmouse}`.
  - Installs system-scoped user unit `/usr/lib/systemd/user/openmoused.service` (rewriting `ExecStart=/usr/bin/openmoused`), `/usr/lib/udev/rules.d/99-openmouse.rules`, `/usr/share/applications/openmouse.desktop`, and `/usr/share/icons/hicolor/scalable/apps/openmouse.svg`.
  - Includes `openmouse.install` (`post_install` / `post_upgrade` reloading udev rules and reminding user to `systemctl --user enable --now openmoused.service`).
- `.github/workflows/release-v2.yml` — tag-triggered (`v2.*.*`) + `workflow_dispatch`:
  - Runs `./scripts/guardrails.sh`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace -- --test-threads=1`.
  - Builds portable Linux x86_64 tarball (`ubuntu-22.04`) and optional Arch x86_64 tarball (`archlinux:base-devel`).
  - Generates `latest.json` with verified SHA-256 hashes & byte sizes and attaches all assets to the GitHub Release.
- Updates [justfile](file:///home/marvin/codes/Desktop/openmouse-v2/justfile) with `just install-quick`, `just package`, `just doctor`, and `just uninstall`.

---

## 4. Safety, Security & Verification Invariants

| Invariant | Guarantee |
|---|---|
| **Integrity before touch** | Remote downloads always verify full 64-hex SHA-256 before extraction or touching `~/.local/bin/`. |
| **Safe archive extraction** | Rejects absolute paths, `..` traversal, unexpected filenames, and symlinks pointing outside staging dir. |
| **Zero-downtime atomic rollback** | Existing binaries move to `*.prev` before `*.new` moves in; daemon restart health failure triggers automatic rollback. |
| **Package manager respect** | `InstallKind::SystemPackage` blocks self-overwrite of `/usr/bin/*` and guides the user to `pacman`/`paru`. |
| **Single HID ownership** | `doctor.rs` inspects `/dev/hidraw*` metadata/ACL and sysfs VIDs without opening HID handles; `openmoused` stays the sole HID owner. |
| **Zero `unsafe` & guardrails** | Entire workspace remains `#![forbid(unsafe_code)]`; all UI view files stay `<= 400` lines; `packaging.rs` udev-rule invariant test stays green. |

---

## 5. Phased Execution & Test Plan

1. **Wave 1 — `openmouse-platform` (`updater.rs` + `doctor.rs`)**:
   - Implement `InstallKind`, safe archive extraction, atomic swap + rollback, udev drift detection, and `doctor` checks.
   - **Tests**: loopback mock HTTP server tests for valid update, bad SHA-256 rejection, path-traversal tarball rejection, atomic swap + rollback recovery, `SystemPackage` refusal, and offline/missing-udev negative `doctor` states.
2. **Wave 2 — `openmouse-cli` (`omctl update`, `omctl doctor`, `omctl version`)**:
   - Add CLI parsing, JSON/human output, `--check`, `--rollback`, and `--fix-udev`.
   - **Tests**: CLI argument parsing (positive + invalid flags), JSON schema tests, mock `OPENMOUSE_UPDATE_URL` end-to-end check & dry-run tests.
3. **Wave 3 — `openmouse-ui` (`settings_updates.rs` + `AppUpdateState`)**:
   - Wire async update check/apply state machine and System Health strip into Settings.
   - **Tests**: Headless Rune UI tests covering `UpToDate`, `Available` (both `UserLocal` and `SystemPackage` negative branch), `RestartReady`, `Failed` error display, and zero unnamed AccessKit controls.
4. **Wave 4 — Shell Scripts, Arch `PKGBUILD` & Release Workflow**:
   - Upgrade `install-linux.sh` and `uninstall-linux.sh`, add `package-v2-linux.sh`, `openmouse.svg`, `packaging/arch/PKGBUILD`, `.github/workflows/release-v2.yml`, and `justfile` recipes.
   - **Tests**: `bash -n` + `shellcheck` (if installed), local tarball package + `--dry-run` + real local install verification, full `./scripts/guardrails.sh`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace -- --test-threads=1`.

---

## 6. Key Design Choices to Confirm Before Execution

1. **Archive extraction in Rust**: Should `openmouse-platform` add lightweight pure-Rust `flate2` + `tar` dependencies for self-update extraction (recommended: portable, zero external CLI parsing ambiguity, strict entry-by-entry path traversal checks), or shell out to system `tar`?
2. **Release workflow cutover**: Should we create a separate `.github/workflows/release-v2.yml` (preserving legacy `release.yml` for v1 `gpui/` until you cut over), or replace `release.yml` directly?
3. **Root `curl | bash` entry URL**: Should we keep `openmouse-v2/packaging/linux/install-linux.sh` as the canonical script and optionally add a thin root-level `install-linux.sh` wrapper pointing to it (so `curl -fsSL https://raw.githubusercontent.com/OpenMouse-Project/Desktop/main/install-linux.sh | bash` works out of the box)?
