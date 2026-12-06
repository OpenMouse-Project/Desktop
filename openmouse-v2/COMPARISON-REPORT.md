# OpenMouse v1.3.1 vs OpenMouse v2 — Comprehensive Verification & Improvement Report

Date: 2026-12-06 · Method: 6 parallel subagents, read-only on source in both repos, all artifacts under `/tmp/openmouse-eval/` (findings: `sub1-findings.md` … `sub6-findings.md`). Every number below traces to a command, a measured value, a `file:line`, or a captured PNG cited inline. No claim is extrapolated.

Repos compared:
- **Legacy v1.3.1:** `/home/marvin/codes/Desktop` (`package.json` v1.3.1; GPUI app in `gpui/`, Rust crates `crates/openmouse-hid`, `crates/openmouse-presence`, TS drivers via `@openmouse/protocol@0.68.1`). Live binary: `~/.local/share/mise/installs/github-open-mouse-project-desktop/latest/openmouse-desktop` (pid 106706 at measurement time).
- **v2:** `/home/marvin/codes/Desktop/openmouse-v2` (8 Rust crates: hid, protocol, core, platform, ui, extras, daemon, cli/`omctl`).

---

## 1. Executive Summary & Verdict

**Verdict: v2 is NOT yet ready to replace v1.3.1 as a daily driver for a typical user — but it is a sound, well-tested platform to get there from.**

The engineering core is in genuinely good shape: full gate green (check/test/lint all exit 0, **182/182 tests**), a bounded, adversarially-tested daemon RPC, corruption quarantine that works, a transport layer that ports v1's hard-won HID++ routing logic faithfully and adds WireTap, and a UI that outclasses v1's on hierarchy, keyboard discoverability, and chart craft. The v2 daemon idles at **6,376 kB / 9 threads** vs v1's live GUI at **225,856 kB / 48 threads**, with zero Node/QuickJS/esbuild/curl in the runtime story.

What blocks daily-driver status is not correctness of what exists, but **breadth and wiring**:

1. **Device coverage collapses from 109+ JS drivers to 7 native drivers, only 1 bundled spec, and only the Attack Shark R1 path is hardware-verified** (S5 matrix; S4 driver audit). Most mice v1 supports have no v2 driver at all.
2. **Core controls are missing**: LOD, gaming surface, motion sync, macros, magnetic/rapid-trigger, sensitivity curves, receiver panel, full lighting editor (S5: 15 Missing rows, mostly here and in app features).
3. **Several v2 platform features are library-complete but unwired**: tray Show is `|| {}` (`openmouse-ui/src/main.rs:206` per S5), autostart toggle never calls `enable()`, updater has no default URL and no caller for its download path, conflict-app alerts have no consumer, and the entire `openmouse-extras` crate (presence/OBS/themes) has no dependent binary.
4. **CLI sharp edges found live** (S3): `omctl set` is silent fire-and-forget with no `--confirmed` flag (dangerous writes *cannot* be completed via omctl), `omctl status` goes stale after writes, and a DPI write reset polling to 1000 Hz in the mock readout.
5. **Migration is broken**: v1 `game-profiles.json` (typed schema) → v2 `profiles.json` (generic map) has no converter; the `"*"` migration only handles a whole-file flat shape v1 never wrote, and lands where the name-keyed watcher will never apply it (S5). A v1 `settings.json` likewise loads as defaults in v2 (field names differ).

If your mouse is an Attack Shark R1 or a Logitech, and you do not use Marketplace/Games/mouse-map-beyond-`button.0`, v2 is usable today and arguably better. For everyone else, v1 remains the daily driver until driver coverage (or a JS-driver bridge) and the wiring cluster land. v2 contains **zero intentionally-cut features** per the audit — every gap is unimplemented or unwired, not removed by decision (S5) — which makes the remaining work a matter of execution, not redesign.

**Evidence map:** quantified numbers §2 (S2) · parity matrix §3 (S5, 74 rows) · HID claim verdicts §3.1 (S4) · tests §4 (S3) · visuals §5 (S1+S6) · ranked gaps §6 (all).

---

## 2. Quantified Improvements Table

All commands/outputs verbatim in `/tmp/openmouse-eval/sub2-findings.md`.

| Metric | v1.3.1 | v2 | Delta / note |
|---|---|---|---|
| Rust LOC (wc-l, excl. target/.git/node_modules/vendor; v1 excl. nested `openmouse-v2/`) | 107 files / **40,029** | 69 files / **13,503** | tokei Code: 34,098 vs 12,628 |
| TS / JS / Shell LOC | TS 37f/8,245 · JS 5f/944 · Shell 3f/924 | 0 / 0 / 0 (Rust-only crates) | v1 drivers are TS (`gpui/js/`) bundled by esbuild |
| Live RSS + threads | **225,856 kB, 48 threads** (pid 106706, `/proc`+`ps` agree; recheck 226,920 kB) | daemon idle **6,376 kB, 9 threads** (debug, mock, ~5 s idle, SIGTERM→0) | ⚠ not like-for-like: live GUI vs headless daemon |
| GUI render peak RSS | (live GUI above) | **191,200 kB peak** (debug `--snap --scale 2`, `ru_maxrss`; `/usr/bin/time` absent on host) | debug GUI classes are comparable; v2 GUI snap peak ≈ 15% below v1 live |
| Installed/release binary | 90,064,712 B, not stripped (debug_info) | `openmoused` **3,287,848 B**, `omctl` 2,206,120 B (not stripped) | debug GUI is 897,833,600 B (unstripped debug) |
| Runtime deps | Node+esbuild at build (`gpui/build.rs`), embedded **QuickJS** (`rquickjs`), GPUI, **runtime `curl` shell-outs** (`gpui/src/hid.rs:218,1115` …) | Rust-only daemon/cli: `hidapi, interprocess, serde, ureq, sha2, signal-hook`; no Node/QuickJS/esbuild/curl anywhere in manifests | `rune/wgpu/winit` confined to `openmouse-ui` |
| Zero-GPU daemon | n/a (monolithic GPUI app) | **PASS**: 262-line `cargo tree -p openmouse-daemon`, 0 matches for wgpu/winit/gpui/rune/wayland/x11 | caveat: `ksni/zbus/tokio` tray deps ride along via platform |
| Build | v1 build not timed (out of scope) | incremental no-op **0.169 s**; isolated clean release (daemon+cli) **32.936 s** into `/tmp/openmouse-eval/sub2/target` | `MBX_DISPLAY=plain`, exit 0 |

Architectural wins (quantified where possible): daemon/GUI split with bounded RPC (8192-byte lines, 32 clients, cap-64 subscriber channels — S3), typed `HidTransport` trait + `ProtocolError` enum replacing string errors (S4), 1 bundled TOML device spec + importer vs upstream-npm-only driver additions (S5), WireTap packet tap with daemon consumers (S4/S5).

Caveats (S2): RSS are single-point samples; v2 daemon number is a debug binary in mock mode; GUI peak is a headless snap, not an interactive session. No v1 build was timed.

---

## 3. Full Feature Parity Matrix

74 rows (S5). Counts: **Parity 8 · Improved 2 · Partial 35 · Missing 15 · Intentionally Cut 0 · New in v2 14.** Full evidence citations per row are in `/tmp/openmouse-eval/sub5-findings.md`; key cites kept inline here. `v2/` prefix = `openmouse-v2/`.

| # | Capability | v1.3.1 | v2 | Status |
|---|---|---|---|---|
| 1 | Driver / device coverage breadth | 109+ mouse drivers via `@openmouse/protocol 0.68.1` + keyboard-protocol (`README.md:25`, `package.json:9-10`) | 7 registered drivers (Logitech, Razer, VIA-kb, MCHOSE-kb, Wuque-kb, compx, generic RO); exactly 1 bundled TOML spec (`registry.rs:26-32`) | **Missing** |
| 2 | HID transport (groups/splits, routing, route cache, readers) | Full transport crate; `hid_close` log-only no-op | Same lineage/routing; real close path; adds WireTap | **Improved** |
| 3 | DPI stages | Stage tiles + picked-stage editor, 48 writable drivers; Logitech onboard stages (`stage_panel.rs:34-188`) | Only compx exposes `DpiStages`; others single numeric `dpi` (`logitech.rs:116`, `razer.rs:101`) | Partial |
| 4 | DPI X/Y split, per-stage colour/count | X+Y sliders, presets, colour, count control | `DpiStage.x/y/lod` always `None` from compx; X/Y UI toggle flips a local bool, writes nothing (`dpi_curve.rs`) | Partial |
| 5 | Polling rate set/read | Staged write in every driver profile | Choice in compx/Logitech/Razer/keyboards; VIA write-only fake; generic RO | Parity |
| 6 | Lift-off distance (LOD) | `lod` field → driver write (`profiles.rs:96-98`) | No driver exposes LOD (grep: only unused `DpiStage.lod`) | **Missing** |
| 7 | Gaming surface mode | `surface` → `gamingSurfaceMode` | No surface control anywhere (grep exit 1) | **Missing** |
| 8 | Motion sync | `adv.motionSync` round-trips | No control (compx has different angle-snap/ripple) | **Missing** |
| 9 | Debounce (device setting) | `perf.debounce` + per-button across drivers | compx + MCHOSE/Wuque keyboard only | Partial |
| 10 | Angle snapping / ripple | Per-driver where supported | compx toggles read+written | Parity |
| 11 | LED / lighting editor | Full model: mode/colour×2/speed, staged, per-profile | Razer `led` on/off only | Partial |
| 12 | Sleep / deep-sleep / low-power | Sleep timeouts + thresholds as controls | compx `x.shark.deep_sleep` only; `sleep_seconds` parsed, never exposed | Partial |
| 13 | Primary-button (L/R) swap | `perf.primaryButton` + dedicated confirmation | Warning rule exists; writable only via Logitech `button.0` map | Partial |
| 14 | Macros | Macro editor panel (record, delays, per-brand limits) | None; ARCH: compx macro reports "not exposed" (`ARCHITECTURE.md:370`) | **Missing** |
| 15 | Magnetic buttons / travel / rapid trigger | Magnetic panel + live press-depth graph | Scalar `actuation` (keyboard driver) only | **Missing** |
| 16 | Keyboard remapping / VIA layers / per-key lighting | Keyboard panel: layout, assignments, actuation+RT, lighting | VIA: version + `reset_eeprom` + fake polling; MCHOSE/Wuque: polling/actuation/debounce/profile | Partial |
| 17 | Onboard (stored) profile management | Onboard list/read/write, Logitech stored stages+buttons | Keyboard `profile` choice; `profile_name` validates+discards; no mouse onboard | Partial |
| 18 | Receiver panel (Keychron) | Dedicated page: picture buttons, colour light | No receiver driver registered | **Missing** |
| 19 | Sensitivity (acceleration) curve editor | Curve graph + speed/gain table (Keychron/WALLHACK) | None (grep exit 1); v2 DPI plot is a different feature | **Missing** |
| 20 | Generic control-kind rendering | Driver descriptors rendered generically (choice/toggle/number/info/text/stepped/button/openImage) | Typed `ControlKind` enum rendered generically; Button/OpenImage share one arm (`types.rs:20-31`, `device.rs`) | Parity |
| 21 | Write queue (1 in-flight, dedup, rescue bypass) | `Queued` enum + invariants (`safety.rs:32-92`) | `WriteQueue` same invariants (`write_queue.rs:37-60`) | Parity |
| 22 | 11 confirmation rules | 11-rule ordered `warning()`; rule 6 `omni.pair==1` warns; host rule requires value≠current (`gpui/src/write_safety.rs:59-154`) | Same skeleton, narrowed: `omni.pair==1` exempt; host/channel warns on no-ops; brand-specific ids dropped (`write_safety.rs:28-65`) | Partial |
| 23 | Friendly write-error text `problem()` | Parses multi-driver "Tried:" lists + keyword branches, 160-char cap | Substring branches + cap; no unsupported-attempt filtering | Partial |
| 24 | 800 ms read-back verification | Async settle, abort guards, busy retries (`safety.rs:182-221`) | Synchronous sleep+re-read, same tolerance/skips — but a failed re-read silently counts as success (`engine.rs:624-635`) | Partial |
| 25 | Staged writes | Typed staged fields, sequential, stop-at-first-failure | Generic list for all controls; batch pre-flight (first warning blocks all) — **Improved**, caveat: daemon `WriteBatch` just loops writes, atomicity is UI-only | **Improved** |
| 26 | Game-profile persistence format | `game-profiles.json`, typed fields (`profiles.rs:15-37`) | `profiles.json`, generic values map; different filename+schema, **no converter** | Partial |
| 27 | Legacy `"*"` shared-profile migration | Per-game flat → `"*"` heir, adopted on first edit | Only whole-file flat shape (v1 never wrote it) migrates; adoption only for game `"*"` which the name-keyed watcher never applies (`engine.rs:345`) | Partial |
| 28 | Profile apply/restore on launch/exit | All running games × all devices, snapshot incl. controls/lighting | Selected device only; sequential writes stop at first error (earlier writes landed) | Partial |
| 29 | Orphaned-restore handling at boot | Persisted restores re-applied on connect (`device_io.rs:1093`) | `take_orphaned_restores` on Refresh, cleared only on success | Parity |
| 30 | Locked-edit rerouting | Override ⇒ `perf.*` refused+toast; edit-mode ⇒ reroute into profile | All writes silently rerouted into profile *before* warning gate; banner says "locked" but controls stay enabled | Partial |
| 31 | PollingLayers (focus/game/battery composition) | Absent (grep exit 1) | `desired=min(game‖baseline, focus, battery)`, anti-ping-pong tested (`rules.rs:46-91`) | **New in v2** |
| 32 | Battery-saver polling | Alerts only | Caps polling ≤1000 Hz when unplugged+low (`rules.rs:23-44`) | **New in v2** |
| 33 | Hyprland focus integration (socket2) | Absent | Unix-socket watcher, 500→5000ms reconnect (`focus.rs:35-74`) | **New in v2** |
| 34 | Game watcher (install scan + transitions) | Catalog-id keyed, multi-exe, macOS bundles | Name-keyed, single `exe_rel`, scan once at start, Linux `/proc` only | Partial |
| 35 | Conflict-app detection | 5-rule sysinfo scan, reported on alert/brand match | Same names + helper, **no caller**; toggle persists, nothing consumes it | Partial |
| 36 | Omarchy live theme sync | Absent (grep exit 1) | `colors.toml` + alacritty fallback, 1s poll watcher in UI (`omarchy.rs:162-179`) | **New in v2** |
| 37 | Headless daemon + JSON-RPC socket | Monolithic GPUI app, in-process JS/HID | `openmoused`: bounded NDJSON RPC, SIGTERM restore ≤2s (`daemon/src/main.rs:526-541`) | **New in v2** |
| 38 | CLI client (`omctl`) | None (`--list-supported` only) | `list/status/set/profile/sniff` over daemon socket (see §4 for sharp edges) | **New in v2** |
| 39 | Waybar module | Absent | `omctl status --waybar` JSON + shipped snippet | **New in v2** |
| 40 | Quickshell widgets | Absent | Service singleton on `omctl status --watch` + pill + OSD QML | **New in v2** |
| 41 | System tray | ksni tray, live battery icon, pin/promote, Show/Quit/Battery | Show-only menu, callback `|| {}` — clicking Show does nothing (`ui/main.rs:206`) | Partial |
| 42 | Autostart | Full enable/disable/is_enabled, 3 OSes | Library exists; `enable/disable` never called; toggle only persists bool | Partial |
| 43 | Updater | Default GitHub `latest.json`, curl+SHA256, per-OS install | Env-var URL only (no default); `download_and_verify` has no caller; UI button = toast | Partial |
| 44 | Single-instance + legacy status socket | File-lock + `show/status/subscribe` (8 clients) | Same protocol/caps; `create_new` lock w/ stale recovery | Parity |
| 45 | Hotplug | Windows notification (700ms debounce) else 3s/15s poll | Debounced signature poll everywhere; Windows watcher constant-only | Partial |
| 46 | Installer / packaging | 807-line `install-linux.sh`: distro deps, SHA tarball, mouse-only udev+helper, `--system`; Win/mac installers | Linux-only `packaging/`: `~/.local/bin`, systemd user unit, desktop file, all-hidraw udev; no Win/mac packaging | Partial |
| 47 | Logging / redaction / crash dumps | Redacting rotating log (1MiB), crash-10, `.seen.txt` | Same core design; no seen/export UI | Parity |
| 48 | Lab: polling oscilloscope | Absent | **Real in daemon mode** (WireTap→aggregator→`LabSample`); **synthetic in mock**; **dead in embedded mode** (no emitter) — see §6 | **New in v2** |
| 49 | Lab: switch-debounce histogram | Absent | Same mode split: daemon-macro… daemon real (mask-change intervals, pooled), mock synthetic, embedded empty | **New in v2** |
| 50 | Lab: DPI calibrator | Absent | Same split: daemon `Σ\|dx\|+\|dy\|` real, mock `dpi/60`/tick synthetic, embedded empty | **New in v2** |
| 51 | Lab: USB contention radar | Absent as lab tool (see #52) | **Real `/sys/bus/usb/devices` scan in every mode incl. mock**, Linux-only | Partial |
| 52 | USB routing-map page | Full animated map, grades, swap plan (`usb_map_page.rs`) | No equivalent page | **Missing** |
| 53 | Mouse-map / remapping UI | Driver-driven Buttons tab + Logitech onboard remapper | Fixed 6-zone map writing `button.0..4`/`dpi_active` — but only Logitech exposes `button.0`; compx exposes no buttons, most zones hit `Unsupported` | Partial |
| 54 | DPI stage-curve editor | Tiles, X/Y sliders, presets, colour, count | Log plot + drag + pills; `+` writes `dpi_stage.{len}` compx rejects unless enabled; no colour/count | Partial |
| 55 | Opacity / blur / vibrancy | All three sliders, all consumed | Same clamps; opacity+blur consumed; **vibrancy persisted, no slider, never read** | Partial |
| 56 | Compact density | Absent | Toggle shrinks disclosure metrics | **New in v2** |
| 57 | Theme choice / custom CSS / accent / wallpaper | System/Dark/OLED/Light/Dynamic enum, CSS install, picked accent | Omarchy seed or mocha/latte fallback by OS dark only | **Missing** |
| 58 | Settings surface breadth | ~40 persisted fields | 13 fields; field names differ (`window_opacity` vs `opacity`) so v1 settings load as defaults | Partial |
| 59 | Marketplace + Theme Studio + Worker | Catalog/themes/plugins, CSS studio, Discord OAuth, Cloudflare Worker+R2 | Only a `marketplace_session` string field | **Missing** |
| 60 | Discord Rich Presence | Presence crate + toggles | `openmouse-extras` presence exists, feature-gated off, **no binary depends on it** | Partial |
| 61 | OBS loopback overlay server | Live (when enabled) at 127.0.0.1:47850 (`gpui/src/obs.rs:82`) | Same port/routes in extras, feature-gated, unwired — no shipped binary serves it | Partial |
| 62 | Game overlay toast + chimes | Always-on-top click-through pill + synthesized chimes | In-app toasts only; no overlay window, no audio | **Missing** |
| 63 | Rescue hotkey (Ctrl+Alt+Shift+L) | Portal-backed global hotkey restores left click | Queue-level `is_rescue` concept only; no hotkey registered | **Missing** |
| 64 | Battery history graph + low alerts | Session graph (~20h), alert toggle+threshold | % KPI + Waybar warning class only | Partial |
| 65 | Custom device names / artwork | Persisted per-device overrides | Absent (grep no matches) | **Missing** |
| 66 | Games library + custom-games editor + app picker | Full games page | No games page; `custom-games.json` read by scanner only | Partial |
| 67 | About / credits / changelog | About page, sponsors/credits, What's-New | Absent (grep no matches); version string only | **Missing** |
| 68 | `--list-supported` report | Writes *currently plugged-in* devices (JSON) | Writes hardcoded 6-row table, no enumeration (`ui/main.rs:14-27`) | Partial |
| 69 | Device lifecycle (scan/reconnect/last-device/quiet-refresh) | Tiles rebuilt per scan; last-device-first reconnect; quiet-refresh preserves Connected | `refresh()` only inserts (never prunes), `quiet` ignored, errors swallowed, no last-device persistence | Partial |
| 70 | Mock devices (`OPENMOUSE_MOCK`) | `slx/ulx/mag/kb/mchose/x3`, `!` suppresses real | Same tokens, native fixtures | Parity |
| 71 | TOML device specs + protocol importer | JS registry only (upstream npm to add device) | TOML `DeviceSpec` (user specs win), `tools/import-protocols`, `omctl sniff --emit-toml` | **New in v2** |
| 72 | WireTap / packet sniff | None (text `applog!` only) | Global tap → daemon `sniff` diffs + Lab aggregator | **New in v2** |
| 73 | Extras crate (presence/obs/themes libraries) | Features built into app | Optional gated libraries, **no shipped binary enables them** | Partial |
| 74 | Windows / macOS support | First-class installers/tray/hotplug/OS update handoff | `cfg` paths exist but "never compiled" (ARCH admission); game list/focus/USB scan Linux-only | Partial |

### 3.1 HID transport claim verdicts (S4, abridged)

| Claim | Verdict |
|---|---|
| `hid_close` real teardown | **Different** — v1 explicit no-op (`crates/openmouse-hid/src/lib.rs:1510-1525`); v2 removes registry entry + stops/unparks readers (`lib.rs:244-247,351-354`), handles drop via last `Arc` (no explicit device `close()` call exists) |
| Split dedup | Present both, different — v1 path-set in `hid_open` + Linux DJ virtual-device skip (no v2 counterpart); v2 path-string retain after ranking |
| Backoff + 100ms idle park | Present both, different — same 50→2000ms schedule; v1 park opt-in (only GPUI enables), v2 unconditional per-reader |
| 50ms HID++ dup suppression | Present both, ported (`routing.rs:66-78` ≡ v1 semantics) |
| Silent-echo route cache | Present both, different keying (v1 split index; v2 split path string) |
| WireTap | **v2 only** (v1: zero matches; S4 §6) |
| Transport abstraction | Different — v1 direct hidapi free functions `Result<T,String>` via QuickJS bridge; v2 adds `trait HidTransport` + typed `ProtocolError` |
| R1 `1d57:fa60` | **v2: verified Compx** (`write_verified=true`, `attack_shark_r1.toml:3-13`, gate `compx.rs:678-681`); **v1: absent from repo** (external `@openmouse/protocol` package, not vendored) |
| Provisional drivers | Only Compx gates writes on verified; Logitech/Razer/VIA/MCHOSE/Wuque set `values_verified` from reads but write ungated (S4 table) |

Live enumerate (exit 0): **17 splits** — Keychron Link `3434:d030` ×8 hidraw0-3 (collapses to 4 splits), **R1 `1d57:fa60` ×7 hidraw4-7**, POROSVOC `1d6b:a4a7` ×2; both closes `registry_contains=false`, reopen OK (`/tmp/openmouse-eval/sub4/enumerate-stdout.txt`).

---

## 4. Test & Stress Results

All commands run inside `/home/marvin/codes/Desktop/openmouse-v2` with `MBX_DISPLAY=plain` unless noted. Full logs: `/tmp/openmouse-eval/sub3-findings.md`, `/tmp/openmouse-eval/sub3/logs/`.

### 4.1 Gate (S3 Task A)

| Command | Exit | Result |
|---|---|---|
| `mise run check` (`cargo check --workspace --all-targets`) | **0** | Finished, no errors |
| `mise run test` (`cargo nextest run --workspace --all-features`) | **0** | **182 run, 182 passed, 0 skipped** (incl. daemon RPC roundtrips: ping/list/subscribe, oversized-reject, confirmed-write, slow-subscriber) |
| `mise run lint` (clippy `-D warnings` + `cargo deny check` + `cargo machete` + `scripts/guardrails.sh`) | **0** | clippy clean, deny ok (advisories/bans/licenses/sources), machete clean, guardrails ok |

### 4.2 Live daemon + omctl battery (S3 Task B, isolated mock `slx,kb!`)

- `omctl list` → `046d:c547 Logitech G Pro X Superlight 82% 1600 DPI 1000 Hz` + `feed:0001 VIA Keyboard 1000 Hz`, exit 0. `status --json`/`--waybar` correct (waybar: `connected`, 82%).
- `omctl status --watch` → single initial `{"op":"state",…}` NDJSON line in 3 s (event-driven, no ticks; timeout exit 124 as expected).
- Safe writes work via `list` read-back (`set polling 2000`, `set dpi 800`) — **but `status --json` never reflected them** (stale 1600/1000 indefinitely), and a `dpi` write reset polling to 1000 in `list`.
- Dangerous write (`button.0 → "Right click"`): via omctl it **exits 0 silently and is blocked** — the only evidence is a `{"op":"warning",…}` broadcast to a concurrent subscriber. `--confirmed` is silently ignored (no such flag; `openmouse-cli/src/main.rs:344` hardcodes `confirmed:false`). Via raw socket: unconfirmed → `{"op":"ok"}` *then* warning (daemon ack precedes engine decision); `confirmed:true` → `write_finished ok:true "written"`; restore to `"Left click"` verified in rescan snapshot.
- Restart recovery: SIGTERM → dead-daemon status `{"connected":false}`; respawn → status/list/watch all healthy; stale socket files overwritten on bind.
- `omctl --help` → `omctl: unknown command: --help`, exit 2. No help surface exists.

### 4.3 Adversarial socket suite (S3 Task C, python3 stdlib vs isolated daemon)

| Case | Outcome |
|---|---|
| Malformed JSON (`{not json`) | `{"op":"error","message":"key must be a string at line 1 column 2"}`; same connection then answers ping→pong. Daemon unharmed. |
| Non-brace garbage line | Silently dropped, no reply (only `{`-prefixed failures get errors) |
| Bogus op | Verbose error listing valid ops; connection survives |
| 9000-byte line (>8192 cap) | Exactly `{"op":"error","message":"request too large"}`, then EOF/close; fresh connection pings fine |
| Slow subscriber (unread) + 120 rescans + 4 sets | Fast client unaffected (ping 0.000 s, sets 0.00 s); per-client writer thread + cap-64 `try_send` drop. Honest limit: broadcasts coalesce async, deep backpressure only lightly stressed (repo test `daemon_slow_subscriber_does_not_block_broadcast` passes) |
| SIGTERM (python-owned daemon) | **exit 0, instant**; zero log lines (no shutdown/restore logging) |

### 4.4 Corruption quarantine (S3 Task D)

Garbage `settings.json`/`profiles.json`/`game-restores.json` in temp config → daemon start produced `profiles.json.bad` + `game-restores.json.bad` (originals preserved, settings untouched since daemon never loads settings); GUI `--snap` then quarantined `settings.json.bad` too and rendered with defaults. Verified by file listing + rendered snap/tree artifacts.

**Sharp edges (numbered):** (1) omctl set silent fire-and-forget, dangerous writes impossible via omctl alone; (2) status snapshot staleness after writes; (3) dpi-write resets polling in mock readout; (4) daemon `{"op":"ok"}` precedes engine decision — `ok` ≠ written; (5) no `--help`; (6) SIGTERM produces no logs; (7) non-`{` garbage silently dropped.

---

## 5. Visual & UX Critique

Method (S1): v1 captured live via cua-driver per-window screenshot (`/tmp/openmouse-eval/v1/v1-live.png`, 2536×1386; v1 sits on inactive workspace 5 — no focus change, no input, no workspace switch; an earlier `grim` region attempt honestly captured ws1 pixels and is kept as failure evidence). v2: 14 fresh 2× renders in `/tmp/openmouse-eval/v2/` (2160×1400 + tree JSONs), every PNG inspected. v1 sub-views (Configure/USB Routing/Games/Marketplace/Settings) were **not** captured — they require clicks in the live app; no claims are made about them.

**Reference grade (S6): B — approaching Rune class, not at it.** Graded against `anomalyco/opencode-rune`'s own screenshots (browser relay was disconnected; S6 used webfetch + downloaded the repo's actual hero/appearance PNGs): surface restraint, hairlines, single accent, and Settings-row grammar genuinely match; lost on hero-numeral hierarchy, mouse-map legibility, dead canvas, and no reduce-motion control (proxied via grep: none exists).

| Axis | v1.3.1 (live capture) | v2 (captures) |
|---|---|---|
| Hierarchy | Flat small sans everywhere; loudest elements are the white Configure buttons + R1 product photo | Instant scan order: 20pt device title, mono subline, hero numerals; consistent 3-tier type across all 14 captures |
| Color/contrast | Neutral `#0D0D0F`, cards `#1B1B1D`, deep-green selected pill `#1A2F23`, green badges; sidebar grey-on-black is the weakest text in either product | Obsidian `#14141B` + blue accent single voice; complete light theme (02) with high contrast; v1 has no light surface visible |
| Density | ~60% of window empty; content hugs top-left; Updates card text truncates (`Update available · v1…`); Keychron card shows nonsense `0 Hz` | ~45% empty on most screens (01/03/04/05/06/08) — inherited dead canvas, less severe |
| Imagery/support | **Real R1 product photo**; persistent Updates card + About/Help/Settings in footer | No device imagery anywhere (glyph icons only); palette has no About/Help/Version entry |
| Keyboard | No visible hints; AT-SPI exposes **3 elements total** | `Ctrl+K` hint, sidebar numerals 1–4, working palette; scripted `2` demonstrably navigates (08) — but xy_toggle + polling combobox are unnamed for screen readers (render log) |
| Charts | None visible in Overview (Configure page uncaptured — no claim) | DPI curve is the best chart in either product (log axis, area fill, callout pill); lab suite has nothing comparable in v1 capture |
| Safety UX | No staged/confirm surface visible | Staged pill (Discard/Apply) + `Confirm write` modal naming the exact change — but destructive actions are red-text ghosts in both modal (11) and Delete (08) |

**Remaining v2 defects (S1, with PNG refs):** hover nearly invisible (01 vs 14 = 157 differing px of 3.0M); `Apply Compensated DPI` enabled at 0 counts (06); DPI axis tops at 12800 while S6=22000 (01); switches x-axis silently non-linear (05); polling axis inversion unexplained on-chart (04); USB speeds mislabeled `MB/s` for bit-rates 480/10000 (07); palette has no selected-row highlight (12); M4/M5 labels clipped by outline + unexplained `-` cells (03).

---

## 6. Honest Remaining Gaps & Next Priorities (ranked)

1. **Device coverage is the blocker.** 109+ v1 JS drivers → 7 native drivers, 1 bundled spec, only R1 hardware-verified (matrix #1, #71; S4). Until coverage (or a JS-driver bridge) lands, v2 cannot replace v1 for most hardware. Provisional drivers also write ungated — only Compx checks `write_verified` (S4).
2. **Wire up the library-complete platform pieces.** Autostart `enable()` (toggle currently persists a bool that does nothing), updater default URL + download caller, tray Show callback (`|| {}`), conflict-app consumer, and either ship or delete the unwired `openmouse-extras` (presence/OBS/themes) — S5 "surprises", matrix #35/#41–43/#60/#61/#73.
3. **Fix the CLI contract.** `omctl set` must surface blocked/warning outcomes + support confirmation (or document raw-socket-only confirmation); `status` snapshot must reflect writes (stale 1600/1000 observed live, §4.2); add `--help`. These are user-visible correctness bugs, not polish.
4. **Fix profile migration.** Convert v1 `game-profiles.json` typed schema → v2 map, fix `"*"` adoption so migrated profiles actually apply (currently lands under game `"*"` where the watcher never looks), and decide settings-key carry-over (`window_opacity`→`opacity` etc.) — matrix #26/#27/#58.
5. **Restore core controls or explicitly scope them out on-device.** LOD, gaming surface, motion sync, macros, magnetic/rapid-trigger, sensitivity curve, receiver panel, full lighting (matrix #6–8/#11/#14/#15/#18/#19). Zero features are tagged Intentionally Cut — if any of these are cut by decision, document it.
6. **Lab fidelity honesty.** In daemon mode data is real but stats are computed over ~100ms batch *means* (not per-report), switch intervals pool all buttons/devices, calibrator counts are Manhattan length; in embedded mode three instruments are permanently empty; the polling caption says "(simulated jitter feed)" even on live data; USB speeds mislabel Mb/s as MB/s (matrix #48–51; S5 surprises).
7. **Mouse-map/DPI-editor honesty.** Map zones write controls most drivers don't expose (`Unsupported`); compx button/macro reports unexposed; DPI `+` stage and X/Y toggle are rejected/inert in compx (matrix #53/#54).
8. **Packaging defects (S6).** Udev rule grants all hidraw (legacy was mouse-filtered) with no documented justification; installer hardcodes the rule in a heredoc instead of installing `99-openmouse.rules` (drift hazard — legacy pinned equality with a unit test); README "no other side effects" is contradicted by `sudo` udev write + `enable --now`; QML hardcoded colors ignore theme sync, `|| 20` clobbers threshold 0; no uninstall script; shellcheck unverified (absent); `systemd-analyze verify` exit 1 is solely the not-yet-installed binary (expected false positive).
9. **Visual/UX nits (S1/S6).** Near-invisible hover; unnamed switch/combobox a11y; palette no selected row; DPI axis max ≠ S6; dead lower ~45% canvas; no About/Help surface; no reduce-motion control (Rune reference has one); `Apply Compensated DPI` enabled pre-measurement.
10. **Platform maturity.** Windows/macOS paths exist but are admitted "never compiled" (ARCHITECTURE); game process list, focus watcher, USB scan are Linux-only no-ops elsewhere (matrix #74). No CI compile-check for non-Linux targets exists by policy.

**Bottom line:** keep v1.3.1 as the daily driver. v2's engine, transport, daemon, safety model, and UI craft are demonstrably sound (182/182 tests, adversarial suite clean, live enumerate working on the real R1 dongle) — the remaining work is breadth (drivers/controls), wiring (platform features), CLI contract fixes, and migration correctness, in that order.

---

*Evidence appendix: `/tmp/openmouse-eval/sub{1..6}-findings.md` (full commands/outputs), captures in `/tmp/openmouse-eval/v1/` + `/tmp/openmouse-eval/v2/`, benchmark raw outputs in `/tmp/openmouse-eval/sub2/`, test logs in `/tmp/openmouse-eval/sub3/logs/`, enumerate capture `/tmp/openmouse-eval/sub4/enumerate-stdout.txt`, reference screenshots `/tmp/openmouse-eval/sub6/rune-*.png`.*
