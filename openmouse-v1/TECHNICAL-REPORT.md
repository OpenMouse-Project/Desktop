# OpenMouse Desktop v1.3.1 — Architecture & Invariants (factual report)

Scope: 5 parallel subsystem audits (HID crate / JS bridge / device+persistence / updater+marketplace / platform+games), cross-checked by direct grep. UI rendering is excluded except where it stores core state. `@openmouse/protocol` + `@openmouse/keyboard-protocol` package internals were not read; their shapes are recorded only where local Rust/TS types or fixtures pin them. Tags: **[E]** enforced in code, **[C]** stated in comments/docs only, **[T]** pinned by a test, **[A]** assumed of external/package behaviour.

## 1. Components

| Component | Location | Role (fact) |
|---|---|---|
| App binary | `gpui/src/bin/main.rs` | Startup sequencing, single-instance, window/tray wiring |
| App state | `gpui/src/app.rs` (`AppView`, ~80 fields) + 33 `app/*.rs` impl files | Devices, settings, profiles, marketplace, OBS, USB map state in one struct |
| HID transport crate | `crates/openmouse-hid/src/lib.rs` (2,303 LOC), `hid_descriptor.rs` | hidapi enumeration/open/read/write/feature reports; deps: `hidapi 2.6.6`, `parking_lot 0.12`, `serde 1` |
| Presence crate | `crates/openmouse-presence/src/lib.rs` (190 LOC) | Discord IPC; dep `discord-rich-presence 1.1.0` |
| JS bridge | `gpui/src/hid.rs` (1,178 LOC) | QuickJS runtime hosting the bundled TS drivers; JSON-string boundary both ways |
| Driver layer | `gpui/js/**` (~8.2k LOC TS) + npm packages `@openmouse/protocol 0.68.1`, `@openmouse/keyboard-protocol 1.10.0` | Device identification, status reads, setting writes, control descriptors |
| Marketplace Worker | `marketplace-worker/src/index.js` (502 LOC) | Cloudflare Worker + R2; catalog, theme hosting, Discord OAuth, admin API |
| Windows installer | `gpui/installer/src/*` (standalone crate, version `1.3.1`) | Install/uninstall/update (`--update`), payload deflate-embedded in `build.rs` |
| Linux installer | `install-linux.sh` (807 lines) | Distro deps, tarball download+SHA-256, udev rule, launcher/autostart files |
| Vendored patch | `gpui/vendor/gpui-pre-apple` 0.3.9 via `[patch.crates-io]` (`gpui/Cargo.toml:45`) | GPUI macOS Metal alpha fix; pins GPUI pre-release line |

Tree state at audit: version `1.3.1` in `gpui/Cargo.toml`, `gpui/installer/Cargo.toml`, root `package.json`; both shared crates at `0.0.1`. 176 `#[test]` attributes total (`gpui/src`, `crates/`, `gpui/tests/`, `gpui/installer/src`).

## 2. Build pipeline (facts)

1. `gpui/build.rs` panics if `../node_modules/esbuild` is absent; runs `node js/build.mjs`; panics on spawn failure or non-zero exit **[E]** (`build.rs:27-34`). Emits MSVC stack size 16 MiB debug / 4 MiB release **[E]**.
2. `js/build.mjs` bundles `entry.ts` → `js/dist/bundle.js`: IIFE, `es2020`, neutral platform, whitespace/syntax/identifier minify with `keepNames:true`, legal comments stripped, Tauri API aliased to local shims, two esbuild plugins that string-patch published protocol files (Redragon Holtek shortcut caching; Keychron depth-poll `50`→`4` ms) — each plugin falls back to the unpatched file with a warning if its exact-match edit fails **[E]**.
3. The same script generates `js/dist/changelog.json` from git tags (`v*.*.*`, max 10) + conventional-commit subjects (`feat→New:`, `perf→Improved:`, `fix→Fixed:`, others dropped), with manual overrides from `js/lib/changelog.ts` (currently empty array) **[E]**.
4. Release CI (`.github/workflows/release.yml`) checks tag == `gpui/Cargo.toml` version (Windows job also checks installer version), runs `cargo test`, builds per-OS, then `make-release-files.mjs` emits `latest.json` `{version, notes, pub_date, platforms{url, sha256, size}}` and `notes.md` **[E]**.
5. Protocol auto-bump workflows (hourly cron, offset minutes) install the latest npm protocol version, run `node gpui/js/build.mjs` + `cargo test`, and commit `package.json`/`package-lock.json` directly on success **[E]**.

## 3. Runtime topology

Threads/processes that exist simultaneously **[E]**:

- **JS runtime thread** `openmouse-hid-js`: owns QuickJS `AsyncRuntime`; evaluates the bundle once at start; serves `Msg::Call` and `Msg::InputReport` sequentially; runs GC when idle **[E]** (`hid.rs:551-568, 727-768`).
- **HID-API thread** `openmouse-hid-api`: single long-lived thread owning all `HidApi` enumerate/open calls (`hid_list_interfaces`, `hid_vendors_with_usage`, `hid_open`) **[E]** (`hid.rs:839-848, 916-924`).
- **4 IO threads** `openmouse-hid-io-0..3`: shared receiver behind a mutex; all other `hid_*` commands **[E]** (`hid.rs:850-867`).
- **Per-call thread**: every `HidService::call` spawns one OS thread that blocks on the reply oneshot and performs JSON parsing/logging there **[E]** (`hid.rs:687-692`).
- **Reader thread per open HID split** in `openmouse-hid` **[E]**; **single-instance listener threads** (`single-instance`, `single-instance-client`) **[E]**; **OBS accept thread** (only when enabled) **[E]**; **active-mouse thread** (Windows only, only when OBS starts its `Monitor`) **[E]**; **rescue-hotkey thread** (Windows/Linux) **[E]**; **tray pin-retry thread** (Windows, on demand) **[E]**.
- GPUI tasks: device scan/connect/watch loops, game watcher (2 loops), battery poll, wallpaper watcher, update watcher (6 h), art prefetch **[E]**.

Device data flow (scan → connect → write), facts:

1. `listCandidates` (JS) enumerates via `hid_list_interfaces` over all known vendor IDs, matches drivers via registry `supports()`, appends keyboards, appends mocks; Rust stores result as `Vec<Candidate>` **[E]**.
2. `connect(key)` (JS) tries each candidate driver in score order: open (10 s timeout), `readStatus()` (120 s timeout); first success returns `{key, brand, driver=constructor name, status, controls, tabs}`; all-fail throws aggregated `No driver answered… Tried:\n name: msg` **[E]** (`scan.ts:144-167`).
3. Writes go JS `writeOnce` → per-brand Logitech/generic client loops (open 10 s, device-index resolve 45 s where applicable, action 15 s, “queued-not-processed” retry 6×500 ms) **[E]**.
4. Rust write path: single in-flight `writing: Option<String>`; further edits queue; on completion `read_back` reconnects after 800 ms settle and compares expected vs reported values **[E]** (see §6).

## 4. HID transport crate — facts

- Public API is exactly: `hid_list_interfaces`, `hid_vendors_with_usage`, `hid_open`, `hid_close`, `hid_send_report`, `hid_send_feature_report`, `hid_get_input_report`, `hid_get_feature_report`, `hid_prune_disconnected`, `set_idle_backoff`, `log`, statics `LOG_SINK`, types `HidInterface`, `HidInputReportPayload`, `HidApiHandle`, `HidRegistry`, `ReportSink`, re-exported `CollectionInfo` **[E]** (`lib.rs:76-1850`).
- `hid_close` removes nothing and stops nothing; it logs and returns `Ok(())`. Handles/readers live until stale-replacement, disconnect-drop, or process exit **[E]** (`lib.rs:1510-1525`).
- Reader loop per split: `try_lock` device → `read_timeout(10 ms)` into 64-byte buffer → optional dedup → sink delivery → 5 ms lock-free gap → optional 100 ms park if idle ≥2 s and backoff enabled. Consecutive read errors back off 50→100→200→400→800→1600→2000 ms, first failure only logged **[E]** (`lib.rs:1326-1505`).
- Duplicate suppression: reports with id `0x10`/`0x11`, same bytes, from a *different* split within 50 ms of the previous such report, are dropped **[E/T]** (`lib.rs:1430-1451`).
- `try_each` (reads): order key `(!exact_len, !hinted, !declaring, silent)`; `Answered` caches route `(report_id, expected_len)→split` and unsilences the split; `Silent` (echo or all-zero feature reply) marks split silent, never caches route; if all splits silent, set is cleared and last silent payload is returned as `Ok` **[E]** (`lib.rs:1943-2036, 1676-1696`).
- `send_each` (writes): declaring splits first, exact-length first for feature; first success returns unless `fan_out` (Razer VID `0x1532`, except three declaring-only PIDs) **[E]**.
- Declaring-only PIDs: `0x1532:0x0091` Viper 8K, `0x1532:0x007d` DeathAdder V2 Pro receiver, `0x1532:0x0099` Basilisk V3 — feature send+get restricted to descriptor-declaring splits; output reports still fan out **[E]** (`lib.rs:275-327, 1542-1580`).
- Descriptor parser: full HID item walk; six exact error strings; reports outside a collection are dropped without error; bit totals saturate; `feature_buffer_len = clamp(bits/8+1, 2, 4096)`; no parser-internal length/depth limits — caller buffer bound is `hidapi::MAX_REPORT_DESCRIPTOR_SIZE` **[E]** (`hid_descriptor.rs:61-278`, `lib.rs:535`).
- Windows-only: SetupDi sub-collection path enumeration merged at list and open time, stored in global `EXTRA_WINDOWS_PATHS` **[E]** (`lib.rs:117-267, 858-901`). macOS-only: `set_open_exclusive(false)` once at `HidApi` creation **[E]** (`lib.rs:753-762`). Linux-only: sysfs descriptor read for `/dev/hidrawN` paths; Logitech DJ virtual-subdevice exclusion when a receiver (`046d:c500–c5ff`) is present **[E]** (`lib.rs:553-629, 796-919`).

## 5. JS bridge — facts

- Host surface installed by Rust: `__host.{platform, log, profileFiles, sleep, invoke, storageLoad, storageSave}`; `__dispatch(event, json)` is installed by the JS event shim, not Rust **[E]** (`hid.rs:827-956`, `tauri-event.ts:11-30`).
- `dispatch()` command table: `hid_list_interfaces`, `hid_vendors_with_usage`, `hid_open`, `hid_close`, `hid_send_report`, `hid_send_feature_report`, `hid_get_feature_report`, `hid_get_input_report`, `via_definition`; unknown command → `Err("unknown command …")` **[E]** (`hid.rs:1020-1107`).
- **Verified fact:** JS calls `invoke("log_line", …)` at `native-hid/write.ts:303,322`; no `log_line` arm exists in Rust `dispatch` (grep-verified); the rejection is swallowed by `.catch(()=>{})` at both sites **[E]**.
- `__api` methods (all string-in/string-out): `listCandidates`, `setPrefs`, `deviceImage`, `buttonDepth`, `stopButtonDepth`, `macros`, `keyboard`, `connect`, `onboardProfiles`, `onboardAction`, `applyProfile`, `write` (Rust never calls internal `writeOnce` directly) **[E]** (`entry.ts:40-421`).
- JS-held state: `lastList` (replaced wholesale only by `listCandidates`), `lastStatus`/`lastCaps` (set only on mouse `connect`), `written` (per-key record injected by reference as `status.written`), one `DepthStream` instance **[E]** (`entry.ts:27-38`).
- Every device op except mock-early-exit paths requires `lastList` presence, else throws `Unknown interface {key}; list candidates first.` **[E]**.
- `profileFiles(action,name,text)`: name ≤40 chars, Unicode-alphanumeric/` ` `-` `_`, no leading space; content ≤1,000,000 bytes; save via `.json.tmp`+rename; load via `take(1_000_001)`; returns `{"ok":…}`/`{"error":…}` JSON string **[E/T]** (`hid.rs:963-1014`).
- Driver identification: mouse candidates from `@openmouse/protocol` registry filtered by `supports()` over merged or per-collection probe devices, sorted by max `score()`; keyboard driver = first `supports()` hit in keyboard-protocol registry; keyboard ops implemented only for VIA, Wuque Studio, MCHOSE (+ Logitech polling-rate/onboard paths in `writeKeyboard`); `keyboardOp` has no Logitech branch **[E]** (`brands.ts:75-190`, `keyboards.ts:38-275`).
- Control descriptors: `ControlSpec.kind` is a free `String`; Rust doc comment lists `choice|toggle|number|info`, and JS emits at least `choice, toggle, number, info, text, stepped, button, openImage` in control objects **[E]** (grep counts: choice 84, toggle 38, number 30, info 15, text 7, stepped 4, button 3, openImage 1). Test fixtures contain only `choice/info/number/toggle` **[E]**.
- Mock devices: `OPENMOUSE_MOCK` value is filtered to `[A-Za-z0-9,!]` before eval into `globalThis.__mock`; substrings `slx/ulx/mag/kb/mchose/x3` select mock candidates; trailing `!` suppresses real enumeration in `entry.ts`, not in `mock.ts` **[E]** (`hid.rs:742-746`, `mock.ts:8-35`, `entry.ts:42-54`).

## 6. Device lifecycle, writes, profiles — facts

- Tile states: `Idle | Connecting | Connected(DeviceReadout) | Failed(String)`; connect sets `Connecting` unless quiet; quiet-refresh failure preserves existing `Connected` readout **[E]** (`device_state.rs:135-141`, `device_io.rs:1012-1088`).
- Scan rebuilds tiles by key, reuses old tile objects, excludes `ignored_keys`; a connect error containing `"is not a mouse"` (lowercased) adds the key to `ignored_keys` and removes the tile; `retry_receiver` polls it (5 s active / 15 s inactive) until it answers differently **[E]** (`device_io.rs:50-276`).
- Hotplug: Windows `CM_Register_Notification` (416-byte filter, leaked sender, never unregistered) → 700 ms debounce drain → scan; other platforms poll `ACTIVITY.sleep(3 s, 15 s)` → scan **[E]** (`hotplug.rs:9-107`, `device_io.rs:149-190`).
- Reconnect ordering: if nothing connected, `last_device` first then others in list order; if something is connected, only `last_device` (when not connected) is attempted; no reconnect while a device page is open **[E/T]** (`reconnect.rs:9-60`).
- Write queue invariants **[E]**: at most one `writing` at a time; `queue()` dedups by `(key, action|id)` keeping newest at back; `next_write` pops oldest, drops non-rescue edits whose key ≠ selected tile (recursing to next), rescue edits (left-click restore) bypass selection by temporarily switching `selected`; `write_failed` retains only rescue entries in the queue.
- Confirmation gate: `warning()` evaluates 11 ordered rules (reset-button-map, MCHOSE profile ops with `-1` sentinel, calibrate `0|2`, any-id-contains-`reset`, host switch, `omni.pair==1` early-return, `value==current` gate, `x.map.*`, primary-button, left-button remap with `"Left click"`/`logi.remap.80==80` restore exceptions); anything unmatched returns `None` (no confirmation) **[E/T]** (`write_safety.rs:60-154`).
- Read-back verification: after 800 ms settle, aborts if a newer write round started, `writing` is set, or queue non-empty; sets `writing="check"`; reconnects with up-to-10×500 ms busy retries; preserves old values when: Logitech polling-rate written (stale-polling), lighting is `write_only`, or `values_verified==false`; mismatch determined by `same_value` (numbers `<0.005`, else JSON equality); `lighting` action expectations are never checked (no `control:` prefix path) **[E]** (`safety.rs:182-298, 440-463`).
- Error text mapping `problem()`: first non-“unsupported” attempt wins; keyword branches in order runtime-stopped → timeout → busy → disconnected/not-open → generic with 160-char truncation **[E/T]** (`write_safety.rs:12-45`).
- Profiles: `Profiles = game → device(vid:pid) → GameProfile`; `is_meaningful` excludes `auto_apply`-only; `set()` stores iff meaningful-or-auto, else clears; legacy flat format detected by presence of `dpi|polling|lod|surface|auto_apply` keys, stored under `"*"`, visible only to the legacy heir (first connected non-keyboard device with `dpi.is_some()`), adopted (rewritten under device key, `"*"` removed) on first heir edit **[E/T]** (`profiles.rs:124-262`).
- Game-profile application: start-edge (closed-before-started ordering in batch) → snapshot current touched fields into restores (existing restore wins per-field via `or`) → apply via single JS `applyProfile` call → patch readout on success → always `read_back(empty)`; in-flight/override sets prevent double-apply; close-edge restores saved profile and clears it only on successful apply **[E]** (`profile_ui.rs:159-465`).
- Locked editing: while a game override controls the selected device, `perf.*` writes are refused with toast and profile-edit mode reroutes writes into the profile object instead of the device **[E]** (`device_io.rs:532-563, 923-940`).

## 7. Persistence — facts

| File | Path base | Write mechanism | Corrupt/missing behaviour |
|---|---|---|---|
| `settings.json` | config/openmouse | `.json.part`+rename; errors ignored (`let _=`) | defaults; parse error → rename to `.json.bad`, log line |
| `game-profiles.json` | config/openmouse | same atomic path | empty `Profiles` |
| `game-restores.json` | config/openmouse | same atomic path | empty map (lazy-loaded once, cached in static `Mutex`) |
| `driver-storage.json` | config/openmouse | plain `fs::write`, no temp/rename | load returns `"{}"` |
| `keyboard-profiles/<name>.json` | config/openmouse | `<name>.json.tmp`+rename, ≤1 MB | `{"error":…}` JSON |
| `custom-games.json` | config/openmouse | `.json.part`+rename | empty vec |
| `logs/openmouse.log` (+`.old.log`, `crash-*.txt`) | data_local/openmouse/logs | append; rotate at 1 MiB to `.old.log` | — |
| themes `<id>.css` | config/openmouse/themes | direct `fs::write` of original text | unparseable files skipped at list |
| VIA definitions, device/game/app art, chimes, updates | cache/openmouse/… | `.part`+rename (art), direct writes (VIA cache, chime WAVs) | refetch/retry |

Settings load-time clamps (not applied on save): opacity 40–100, blur 0–80, vibrancy 0–200, low-battery threshold 5–50 **[E]**. `Settings::default()` is defined as `Settings::load()` **[E]**. Battery samples/restores/alert state: samples and alert-set are memory-only; restores persist via `game-restores.json` **[E]**.

## 8. Platform/startup — facts

- Startup order **[E]** (`main.rs:9-174`): `logging::init()` → headless `--list-supported <path>` check (writes file, returns) → single-instance acquire (autostart-secondary returns without forward; failed forward retries acquire once; lock *errors* start the app anyway with no instance) → wake listener opened (`mem::forget` lock on listen success; drop lock on listen error) → `application().run` → Linux: headless `AppView` + background tasks + rescue listener before any window; non-Linux: window first → tray install → wake-drain spawn → initial-window disposition (autostart = hide/minimize + `ACTIVITY.set_active(false)`).
- Single instance **[E/T]**: file lock `try_lock` on `<data_local>/openmouse/instance.lock` (temp fallback); IPC via `interprocess` local socket, line protocol `show`→`ok <pid>`→`ready`; connect window 2 s / retry 100 ms / reply 2 s / request timeout 1 s / max request 64 bytes / max 8 connections; Windows secondary calls `AllowSetForegroundWindow`.
- Autostart detection is exactly `args.contains("--autostart")` **[E]**; registration: macOS LaunchAgent plist `app.openmouse.desktop`, Windows HKCU `Run` value, Linux/other `~/.config/autostart/openmouse.desktop` **[E]**.
- Tray: Linux = ksni StatusNotifierItem (commands `Show/Quit/Battery/TrayHost`; watcher-offline switches quit mode to Default and reopens window if none); Windows/macOS = `tray-icon` crate (close hides window, returns `false`); other platforms `install` returns `false` **[E]**.
- Games detection: catalog embedded from `public/games.json` + custom entries; install state recomputed from scratch each scan (Steam `libraryfolders.vdf`+`appmanifest_*.acf` with stateflags/installdir rules, Epic `*.item` JSON, Riot payload-path identity), manifest paths validated by `safe_relative`; running state by process exe basename (Linux also argv[0] for Wine/Proton), transitions only emitted; watcher intervals 2 s/2 s process, 10 s/60 s install (active/inactive) **[E/T]** (`install_scan.rs`, `game_watcher.rs:12-15`).
- Logging **[E/T]**: every line passes `redact()` (home path → `~` in 3 spellings; `/Users/`, `/home/`, `\Users\` user segment → `<user>`; device-path markers → `<device>`; `serial…:`/`=` values → `<redacted>`; hex byte lists → `[bytes]`); HID-transport lines reach the file only if containing one of 7 keywords; identical consecutive lines collapse with a repeat count; panic hook writes `crash-<millis>.txt` (version/system/thread/location/message/backtrace/last 100 log lines), retains 10, marks seen by rename to `.seen.txt`; log line dropped if mutex contended *while panicking* **[E]** (`logging.rs:71-307`).
- Conflict apps: static 5-rule table (G HUB, LGS, Synapse, SteelSeries GG, iCUE), exact lowercase exe-name match, reported iff `always_alert` or connected brand substring-matches **[E/T]**.
- USB topology: `scan()` per-OS modules (Windows 1,110 lines, Linux 336 lines, macOS = shared code only, zero controllers returned on macOS) **[E]** (`usb_topology.rs:332-362`).

## 9. Update / marketplace / worker — facts (no evaluation)

- Update metadata: `latest.json` fetched with `curl -sSfL -m 10`; default URL GitHub Releases `latest/download/latest.json`, overridable by non-empty `OPENMOUSE_UPDATE_URL` **[E]**. Asset key per OS/arch from `platforms` map; `is_newer` = lexicographic `Vec<u32>` compare with non-numeric parts = 0 **[E/T]**.
- Download: curl `--connect-timeout 15 --speed-limit 1024 --speed-time 120`; filename version sanitized to `[A-Za-z0-9._-]`; existing final file reused only if SHA-256 verifies; every failure branch deletes `.part`; verification requires 64-hex-char expected value (case-insensitive) **[E/T]**.
- Install handoff: Windows spawns installer with `--update` (installer sleeps 400 ms, 12×250 ms write retries, `taskkill` at attempt ≥2); macOS/Linux spawn detached `/bin/sh` scripts that wait ≤80×0.25 s for PID exit, then stage-and-swap (macOS: `ditto` + `xattr -dr com.apple.quarantine`; Linux: `tar -xzf` + atomic `mv` of binary) **[E]**.
- Marketplace client limits: theme ≤256 KiB, catalog ≤8 MiB (`--max-filesize` enforced at curl layer too); `sanitize_id` = lowercase, non-`[a-z0-9_-]`→`-`, trim `-`, empty→`custom-theme`, no length cap; remote catalog replaces bundled entries by sanitized id, failure keeps bundled catalog **[E]**.
- Worker **[E]**: routes `GET /index.json`, `GET /themes/<id>.css`, `GET /auth/discord/start|callback`, `POST /api/themes/submit`, admin ban/approve/verify/delete; tokens = `base64url(payload).base64url(HMAC-SHA256)` (session TTL 30 d, OAuth state 600 s); submit order = auth → ban → rate-limit bump (5/hr, bump precedes body validation) → size (64 KiB) → 8 required colour-token groups → ownership conflict → publish-or-pending by `AUTO_PUBLISH` (code default `"true"` when unset; shipped `wrangler.toml` sets `"true"`); index/ban/rate-limit updates are get→mutate→put sequences on single R2 objects **[E]**.
- Discord sign-in (client) **[E]**: loopback listener on ephemeral port, nonce = hex(pid)+hex(nanos), 120 s deadline, single 4 KiB `read()` per connection, nonce mismatch → 404 and continue loop; resulting session persisted in `settings.json` plaintext field `marketplace_session` **[E]**.
- OBS **[E/T]**: binds `127.0.0.1:47850` only; endpoints `/`, `/state`, `/logo`, `/art`; request head capped at 2,048 bytes, timeouts 2 s; responses carry no CORS header; `art_path` is `#[serde(skip)]`; page polls `/state` every 500 ms.
- `install-linux.sh` **[E]**: x86_64-only guard; downloads tarball + `.sha256`, requires non-empty matching sum; installs byte-identical udev rule/helper (pinned by Rust test against `hid_access.rs` constants); `--system` → `/opt/openmouse-desktop` + `/usr/local/bin` link.

## 10. Invariants catalogue

### A. Device identity & transport
1. **[E]** Group key = `(vid,pid)` tuple / `"vvvv:pppp"` string everywhere (registry, tiles, profiles, JS `lastList`). Two physical devices with identical vid:pid are one logical device by construction.
2. **[E]** `hid_open` is idempotent-reuse: existing group reused iff not flagged disconnected **and** ≥1 reader thread unfinished (`any`, not `all`); else old splits stopped+unparked and reopened.
3. **[E]** Split order = ranked enumeration (exact preferred usage → page ≥0xFF00 → page 0x000C → other), one split per distinct path.
4. **[E]** macOS opens are non-exclusive (set once at creation); **[C]** exclusive mode documented as freezing OS input and intentionally not reintroduced.
5. **[E]** Empty descriptor/layout = “unknown”, never “declares nothing”: `declaring_only_splits` falls back to all splits when none declare.
6. **[E]** Feature-read length = declared length when declared (regardless of requested), else `requested+1`; buffer includes report-id byte; payload excludes it; 0-byte read is an error, never a panic **[T]**.
7. **[E]** Echo (reply == last feature payload sent, same length) or all-zero feature reply ⇒ `Silent`; silent splits never enter route cache; route key includes `expected_len`.
8. **[E]** Only feature sends record `last_sent`; output sends do not (echo detection exists only on the feature path).
9. **[E]** `hid_prune_disconnected` drops groups with queried VID absent from enumeration; empty `present` drops all queried-VID groups.
10. **[C]** HID++ duplicate delivery across splits is a macOS platform behaviour (comment rationale for the 50 ms window) **[A]** upstream hidapi.

### B. Concurrency & locking
11. **[E]** `with_hid_api` is `try_lock`-only; contention returns the exact string `"This device is already busy with another request. Try again in a moment."` immediately; it is the sole production source of that string, and JS compares against a byte-identical constant **[E/T]** (`lib.rs:528-533, 728-731` — contended-call test pins non-blocking return within 5 s).
12. **[E]** Device mutexes: readers `try_lock` (+5 ms lock-free gap per iteration); writers block on `lock()`. The gap-after-emission ordering is the stated anti-starvation mechanism **[C]** (`lib.rs:350-362`).
13. **[E]** Reader threads are never joined on teardown (`drop_group` sets stop only; stale-reopen additionally unparks) **[C]** rationale: blocked in `hid_read` on vanished device.
14. **[E]** JS runtime is single-threaded and sequential per message; `Msg` channel is unbounded; per-call reply threads only parse/log, never touch QuickJS **[E]**.
15. **[E]** Enumerate/open HID calls are funnelled to one dedicated thread (macOS run-loop affinity stated **[C]**); all other HID ops to a 4-thread pool sharing one receiver **[E]**.
16. **[E]** Descriptor/layout caches are write-on-success-only (failures uncached **[C]**-stated for transient recovery), keyed `"vvvv:pppp <path>"`, never invalidated; split layout is a one-time clone at open **[E]**.
17. **[E]** `std::Mutex` poison recovery exists at specific sites (`RESTORES`, tray PIN_WRITE, logging, active-mouse SHARED, chrome CACHE, audio CURRENT) via `into_inner()`; other sites `unwrap()` the lock (e.g. theme `DYNAMIC_CACHE`) **[E]**.
18. **[E]** App-level: at most one device write in flight (`devices.writing`); read-back is a distinct `writing=="check"` phase gated by write-round counter equality **[E]**.

### C. JS↔Rust serialization boundary
19. **[E]** All `__api` traffic is JSON strings (or raw key strings for `connect`/`buttonDepth`); Rust parses with `serde_json::from_str` into mirror types; extra JSON fields are ignored (no `deny_unknown_fields` on any mirror type) **[E]**.
20. **[E]** Required-vs-default: `Interface`/`Candidate.brands`/`ConnectedDevice.key|brand|driver|status`/`ControlSpec.id|label|kind` are required; `Tabs` fields, `ControlSpec.current` (→`Null`), `OnboardProfile.crcValid` (→`true`), `Magnetic*` fields default on absence **[E]**.
21. **[E]** Numeric narrowing at `dispatch`: ids `as u16`, reportId `as u8`, data elements `as u8` (non-numeric elements *dropped* by `filter_map`), length `as usize`; missing/negative/float numerics → `"{command}: missing \`{key}\`"` **[E]**.
22. **[E]** JS→Rust driver errors surface to Rust as the thrown message only (`describe()` extracts exception message + logs stack via app logger); synchronous call failures bypass `describe` **[E]**.
23. **[E]** `console.log/info/debug` from drivers never reaches the app log (host log forwards only `[js warn]`/`[js error]` prefixes that `globals.ts` adds) **[E]**.
24. **[E]** JS state (`lastList/lastStatus/lastCaps/written`) is never invalidated by disconnects — only replaced by the next `listCandidates`/`connect` **[E]**.
25. **[E]** Verified dead call: `invoke("log_line")` (2 JS sites) → `unknown command` rejection, swallowed locally; no Rust handler exists **[E]**.

### D. Write path & profiles
26. **[E]** Every non-mock write is followed by `read_back` (except confirmed-tabs keyboard writes which return fresh tabs); read-back failure-after-successful-write does not roll back the device write **[E]**.
27. **[E]** `values_verified==false` and write-only lighting mean the UI keeps displaying old values by design; mismatch checking is skipped entirely when `!values_verified` **[E]**.
28. **[E]** Confirmation prompts are exhaustive-list-based: unmatched control IDs (including unknown brands) have no confirmation step **[E]** — the rule list in `warning()` is the complete enforcement set.
29. **[E]** “Restoring left click” is exempt from warning (value-based exceptions in rule 11) and from the selected-device queue drop (rescue bypass) **[E/T]**.
30. **[E]** Profile application never runs twice concurrently for same (game,device): `profile_inflight` + `profile_overrides` membership checked before apply; restore applies use inflight key `("", device)` **[E]**.
31. **[E]** Existing restore snapshot wins field-by-field over a newly captured snapshot (`GameProfile::or`) **[E]**.
32. **[E]** Legacy `"*"` profile applies to exactly one device (the heir); `set()` by the heir deletes `"*"`; `set()` by others leaves it **[E/T]**.

### E. Persistence
33. **[E]** Settings/profiles/restores/custom-games saves are temp+rename; `driver-storage.json`, theme CSS files, and VIA cache are direct writes (no rename) **[E]**.
34. **[E]** Save errors are ignored at call sites (`let _ =`) for settings/profiles; load errors degrade to defaults (settings/profiles/custom-games) or `"{}"`/`[]` (driver storage, keyboard list) **[E]**.
35. **[E]** Corrupt JSON (parse error only) is quarantined to `.json.bad` via `read_json`; missing/unreadable files are not renamed **[E]**.
36. **[E]** Clamps apply at load only; on-disk values outside ranges round-trip unclamped if written by the live settings object **[E]**.

### F. Startup & single-instance
37. **[E]** Headless `--list-supported` runs before logging-dependent UI work and before single-instance acquisition; with no path argument it is a no-op and startup proceeds **[E]**.
38. **[E]** Lock-acquisition *error* never prevents startup (instance=`None`); lock *contention* by a non-answering holder does prevent startup after one retry **[E]**.
39. **[E]** Autostart-launched secondary instances send no wake (short-circuit `||`) **[E]**.
40. **[E]** Linux autostart with tray present opens no window; with tray absent falls back to a minimized window; non-Linux always opens a window **[E]**.
41. **[E]** `forward()` waits at most 4 s total (2 s connect window + 2 s reply bound); primary serves at most 8 concurrent clients, byte-at-a-time line reads capped at 64 bytes with 1 s per-step timeout **[E/T]**.

### G. Logging & privacy
42. **[E]** Redaction order is fixed: home spellings → user-segment markers → device-path markers → serial values → byte lists; applied to logs, crash messages, locations, and backtrace lines **[E/T]**.
43. **[E]** Transport narration (per-report bytes etc.) is filtered out by the 7-keyword allowlist in `device_line`; only connection/failure lines persist **[E/T]**.
44. **[E]** Crash reports are never transmitted by any code path in this module; unseen-report surfacing is rename-based (`.seen.txt`) **[E]**.
45. **[C]** Presence crate logs the full Discord IPC response JSON through the same redactor — redaction rules (serials/paths/bytes) do not cover arbitrary free-text fields **[A]**.

### H. Update / marketplace / network trust boundaries
46. **[E]** The only integrity check on a downloaded installer is SHA-256 against the value in the same `latest.json` that carried the URL; no signature verification exists in `update_check.rs` **[E]**.
47. **[E]** `download_and_verify` cleans `.part` on every failure branch and re-verifies reused files; zero-byte downloads are failures **[E/T]**.
48. **[E]** Client-side theme handling never executes CSS: parser extracts metadata comments + `--*` variables and parses colours only; install writes the original text verbatim **[E]**.
49. **[E]** Worker token verification accepts missing/non-numeric `exp`; rejects only when numeric `exp` < now **[E]** (`index.js:77-94`).
50. **[E]** Worker rate-limit stamp is written before request-body validation (invalid submits consume quota); banned/rate/index updates are non-atomic get→mutate→put on single R2 objects **[E]**.
51. **[E]** Worker `AUTO_PUBLISH` unset ⇒ publish-immediately; any value ≠ literal `true` (case-insensitive) ⇒ pending queue **[E]**.
52. **[E]** Admin auth is exact string equality against `Bearer <ADMIN_TOKEN>`; unset token ⇒ all admin routes 401 **[E]**.
53. **[E]** OBS state endpoint emits no CORS headers and binds loopback only; `art_path` never serialized **[E/T]**.
54. **[E]** Env overrides exist in release-path code for update URL and all three marketplace URLs, plus `OPENMOUSE_MOCK`, `OPENMOUSE_START_PAGE`, `OPENMOUSE_MOCK_UPDATE` **[E]**.

### I. External-process & network inventory (complete for audited files)
- Processes spawned: `curl` (update fetch/download, marketplace catalog/theme/submit via stdin config, credits, game art, device art, VIA definitions), `node` (build only), `pkexec` (udev install), `paplay`/`aplay` (Linux chimes), `sips` (macOS icons/wallpaper), `osascript` (macOS wallpaper path), `open`/`xdg-open`/`explorer`/`rundll32` (browser/folder), `hdiutil`/`ditto`/`xattr` (macOS update script), `tar` (Linux update script), `taskkill` (Windows installer), `cmd` (Windows self-delete), `sudo`/`install`/`udevadm`/`ldconfig`-family (install-linux.sh) **[E]**.
- Remote endpoints (constants): GitHub Releases (`latest.json`, assets), `marketplace.openmouse.app` (index/themes/OAuth/submit; env-overridable), `img.openmouse.app` + embedded `/devices/*` art, Steam CDN art, `usevia.app/definitions/{v2,v3}/<id>.json`, `raw.githubusercontent.com/…/public/credits.json`, Discord OAuth/API + IPC (client-id `1555824483389149245`), `openmouse.app` (presence button URL) **[E]**.

### J. Test-pinned invariants (selection; 176 tests total)
Bundle loads <8 s with stub host **[T]**; mock keyboard/MCHOSE/mag full list→connect→write→readback cycles **[T]**; JS descriptor fixtures deserialize into Rust types (6 fixture files, kinds limited to choice/info/number/toggle) **[T]**; HID descriptor→collections/lengths, truncated descriptors rejected **[T]**; route ordering, echo detection, zero-byte feature read, busy-refusal, idle-backoff gating, Razer declaring-only (Viper 8K asserted; `0x007d`/`0x0099` present in code, not asserted true) **[T]**; legacy profile migration + per-device isolation **[T]**; warning rule table incl. restore exceptions **[T]**; write-error message mapping **[T]**; single-instance forward/timeout/oversized-request/kill-release **[T]**; update SHA-256 vectors + local-HTTP download good/bad/404 **[T]**; install-scan Steam/Epic/Riot acceptance+rejection matrices (12 tests) **[T]**; game-watcher transition-only notifications **[T]**; logging redaction/rotation/seen-marking **[T]**; udev rule byte-identical between Rust and `install-linux.sh` heredocs **[T]**.

---
Skipped: protocol-package internals, GPUI rendering internals, and any runtime execution beyond source reading (one prior `openmouse-hid` unit run: 15/15 pass; spot-checks this session verified the `log_line` absence, kind grep counts, version strings, 176-test count, and a clean tree). Risk: driver-package status shapes are pinned here only where local types/fixtures/tests pin them; a shape change inside `@openmouse/protocol` would surface as a `serde_json` parse error at `HidService` call sites, not in this report.