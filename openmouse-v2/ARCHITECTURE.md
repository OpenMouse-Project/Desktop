# OpenMouse v2 — Architecture

Source-verified description of the tree in this repository. Operator-facing
material lives in `README.md`; this document is the reviewer reference.

## 1. Workspace & crate graph

Cargo workspace, edition 2021, version 2.0.0. `unsafe_code = "forbid"` is a
workspace lint: there is no `unsafe` code in the tree (and therefore no
`SAFETY:` comments). `tools/import-protocols` is a standalone binary outside
the workspace (it scans a legacy protocol package directory read-only and
emits TOML specs). Patches pin winit/wgpu-stack crates to the Rune git rev so
the UI stack builds from one source.

| Crate | Binaries | Depends on | Responsibility |
|---|---|---|---|
| `openmouse-hid` | — (example: `enumerate`) | `hidapi`, `parking_lot`, `serde` | HID transport: group/split opening, descriptor parsing, feature routing + caching, reader threads, WireTap, `hid_close`. No protocol knowledge. |
| `openmouse-protocol` | — (example: `compx_probe`) | `openmouse-hid`, `toml`, `serde(-json)` | `HidTransport` trait, `DeviceDriver` trait + registry, brand drivers (Logitech HID++, Razer, VIA, MCHOSE/Wuque keyboards, generic), declarative TOML spec engine (`compx`), mock devices (`OPENMOUSE_MOCK`) and `ScriptedTransport` for tests. |
| `openmouse-core` | — | `openmouse-hid`, `openmouse-protocol` | Headless engine: single worker thread (`DeviceWorker`/`engine.rs`), RPC types, write queue + confirmation rules, polling rules, profiles, settings, persistence, redacting/rotating logging. |
| `openmouse-daemon` | `openmoused` | `openmouse-core`, `openmouse-platform`, `openmouse-hid`, `interprocess`, `signal-hook` | Process entrypoint: owns the core worker, serves RPC + legacy sockets, wires platform watchers (focus, game, hotplug), aggregates Lab telemetry from the WireTap, handles SIGTERM/SIGINT shutdown. `cargo tree -p openmouse-daemon` contains no `rune`/`wgpu`/`winit`. |
| `openmouse-cli` | `omctl` | `openmouse-core`, `openmouse-platform`, `interprocess` | CLI client; see README for the command reference. |
| `openmouse-ui` | `openmouse-ui` (installed as `openmouse`) | `openmouse-core`, `openmouse-platform`, `openmouse-protocol`, `rune`, `rune-kit`, `interprocess` | GPU desktop UI (Rune/wgpu). Two run modes: thin RPC client (default on Linux when a daemon is reachable/spawnable) and embedded worker (mock mode or daemon unreachable). Guardrail: UI sources must not mention `openmouse_hid` — all hardware access goes through core/protocol. |
| `openmouse-platform` | — | `openmouse-hid`, `interprocess`, `ksni` (Linux), `tray-icon` (Windows/macOS) | OS integration: single-instance + legacy status socket, autostart entries, hotplug polling, Hyprland focus watcher, game install scan + process watcher, tray, USB topology, Omarchy theme loader/watcher, capped HTTP client, updater helpers. |
| `openmouse-extras` | — | `openmouse-core`, `openmouse-platform` | Optional, feature-gated (`presence`, `obs`, `themes`; `default = []`): Discord Rich Presence over local IPC, loopback OBS state server, CSS theme fetcher/parser. |

Dependency direction is strictly downward: `hid` knows I/O only; `protocol`
knows wire formats; `core` knows lifecycle/safety; `daemon`/`cli`/`ui` are
process shells over core. The UI never opens HID devices directly.

## 2. Runtime topology & IPC

### Threads

`openmoused` process:

- **Core worker thread** — `DeviceWorker::spawn()` (`engine.rs`). Owns all
  device sessions, the write queue, profile state, polling layers. Every
  other thread reaches it only via `EngineCmd` mpsc commands; results return
  as `EngineEvent`s. This single-owner rule is the core concurrency model.
- **RPC accept loop** (main thread) + one handler thread per client + one
  writer thread per subscriber (`spawn_writer`).
- **Event forwarder thread** — core events → RPC subscribers (bounded
  channels), legacy `subscribe` streams, sniff packet-diff lines, and the
  shared `StatusSnapshot` (Condvar-published for the legacy socket).
- **Lab aggregation thread** (`openmoused-lab`) — consumes WireTap packets
  from an mpsc channel, emits `RpcEvent::LabSample` broadcasts.
- **Game-watcher thread** (install scan + 2 s process poll), **hotplug
  poller thread** (debounced signature poll), **focus watcher** (spawned by
  `openmouse-platform::focus`, Hyprland socket2 with reconnect backoff
  500 ms → 1 s → 2 s → 5 s cap).
- **Signal thread** — SIGTERM/SIGINT (below).

`openmouse` UI process: main Rune thread, bridge supervisor thread
(reconnecting RPC client; respawns a sibling `openmoused` when the socket is
gone), embedded worker thread (fallback/mock mode only), plus platform
watchers (tray, hotplug, game, Omarchy theme) in embedded mode — in bridge
mode those live in the daemon.

`omctl status --watch`: single-threaded subscribe loop with reconnect
backoff 500 ms → 2 s cap.

### Sockets

Both sockets live in `$XDG_RUNTIME_DIR/openmouse/` (fallback: system temp
dir + `openmouse/`):

| Socket | Protocol | Used by |
|---|---|---|
| `openmouse-daemon.sock` | Newline-delimited JSON RPC (`RpcRequest` in, `RpcEvent` out) | UI bridge, `omctl` |
| `instance.sock` | Legacy plain-text lines for bars/widgets | Waybar/Quickshell snippets, `openmouse-ui status`, `omctl status` fallback |

RPC wire format (`openmouse-core/src/rpc.rs`): every message is one JSON
line, internally tagged `"op"` (snake_case). Requests:
`ping`, `list_devices`, `get_state`, `write{device_key,control_id,value,confirmed=false}`,
`write_batch{device_key,edits[],confirmed=false}`, `rescan`,
`apply_profile{game}`, `set_override{device_key,game|null}`, `save_settings`,
`subscribe`, `sniff{device_key}`, `select{device_key}`,
`set_profile{game,device_key,profile}`, `delete_profile{game,device_key}`,
`set_profile_override{game,device_key,overridden}`, `release_profile`.
(`confirmed` defaults to `false` when absent, so old clients stay valid.)
Events: `pong`, `ok`, `devices{devices[]}`, `state{snapshot}`,
`snapshot{tiles}`, `warning{warning}`, `write_finished{key,control_id,ok,message}`,
`toast{message}`, `profiles_changed{profiles}`, `omarchy_theme_changed{seed}`,
`active_game_changed{game}`, `error{message}`, `packet_diff{device_key,lines[]}`,
`lab_sample{interval_ms,switch_intervals[],motion_counts}`, `usb_topology_changed{}` (daemon/embedded udev watcher, debounced).

Daemon bounds (constants in `openmouse-daemon/src/main.rs`):
`MAX_LINE_BYTES = 8192` — request lines are read with a capped reader; an
over-cap line is answered `{"op":"error","message":"request too large"}` and
the connection is closed. `MAX_CLIENTS = 32` — accept loop drops connections
beyond the cap. `SUB_CHANNEL_CAP = 64` — each subscriber has a bounded
`sync_channel(64)` fed by `try_send` from the broadcast loop plus its own
writer thread; a slow subscriber drops queued events and can never stall
delivery to others (eviction is by drop, not by disconnect).

Legacy socket (`openmouse-platform::single_instance`, also embedded in the
daemon): caps are 8 clients / 64-byte lines. Lines: `show` → replies
`ok <pid>\n` then `ready\n` (wakes the primary UI); `status` → one
`StatusSnapshot` JSON line; `subscribe` → the snapshot line then a stream of
snapshot lines. Secondary `--autostart` invocations exit silently without
waking the primary. Client helpers: `query_status(timeout)` (500 ms used by
CLIs), `stream_status(on_line)`.

### Shutdown & reconnect

- **SIGTERM/SIGINT**: the daemon's signal thread sends
  `EngineCmd::ShutdownAndRestore(done)` (rendezvous channel) and waits up to
  **2 s** for the worker to synchronously restore active profile overrides,
  then exits `0`. If the worker does not answer in 2 s it exits anyway.
- **UI bridge**: on EOF/error the bridge emits `DaemonDisconnected`, backs
  off (500 ms → 1 s → 2 s → 5 s), tries to respawn a sibling `openmoused`,
  reconnects, and re-issues `GetState` + `Subscribe` so the UI resyncs.
- **omctl --watch**: reconnects on EOF with 500 ms → 2 s backoff; prints
  exactly one `{"connected":false}` line per disconnect episode.
- **Focus watcher**: on EOF (compositor restart) it reconnects with the
  500/1000/2000/5000 ms schedule above.

## 3. HID & protocols

### Transport (`openmouse-hid`)

- `hid_open(vid, pid)` groups every hidraw split of the device into one
  `Group` (registry key `vvvv:pppp`, deduplicated by path; re-open returns
  the cached group). Splits are ranked by
  `(Reverse(exact preferred usage), Reverse(usage_page >= 0xFF00), Reverse(usage_page == 0x000C))`
  (`routing::rank_splits`).
- Each split's declared feature-report lengths are parsed from its report
  descriptor (`descriptor.rs`; buffer length = `bits/8 + 1`, clamped
  2..4096).
- `Group::send_feature(payload)` = SET_FEATURE + paired GET_FEATURE;
  `get_feature(report_id, len)` = GET only; `set_feature(payload)` = SET
  only. hidapi requires `buf[0]` to carry the report id before a GET. All
  three try splits in `order_attempts` order
  `(!exact_len, !hinted, !declaring, silent)` and skip non-declaring splits
  entirely for the declaring-only Razer PIDs
  `(0x1532,0x0091) (0x1532,0x007d) (0x1532,0x0099)`
  (`RAZER_DECLARING_ONLY`) when any split declares features.
- Route cache (`routing::RouteState`): a split that returns a non-echo,
  non-all-zero reply is cached under `(report_id, reply_len)` and preferred
  on later transfers; echo/all-zero replies mark the split silent and evict
  it. `record_send` caches the split that accepted a SET.
- Locking: reader threads `try_lock` the device mutex and hold it only
  across a 10 ms `read_timeout`; transfer paths take a **blocking** lock
  (`lock_dev`, safe because the hold time is bounded). Contention that still
  cannot be served surfaces as `BUSY_ERROR` ("This device is already busy
  with another request. Try again in a moment."), mapped by
  `GroupTransport` to `ProtocolError::Busy`.
- Reader threads: on `n > 0` they emit a WireTap `In` packet and forward a
  `Report` on the group channel, with 50 ms duplicate suppression for
  byte-identical report `0x10`/`0x11` payloads arriving on different splits
  within 50 ms. After 2 s without a successful read the thread parks
  100 ms/iteration (idle park). Read errors back off
  `[50, 100, 200, 400, 800, 1600, 2000]` ms.
- `hid_close` is real: stop flag + unpark readers + remove from the registry
  (readers are never joined; a later `hid_open` builds fresh handles).
- WireTap: one global sink (`register_wire_tap(Arc<dyn Fn(WirePacket)>)`)
  receives `WirePacket{timestamp_ms, device_key, direction, report_id,
  bytes}` for FeatureOut/FeatureIn/Out/In traffic. The daemon registers one
  tap feeding both `sniff` (packet diffs from real wire bytes) and the Lab
  aggregator. `omctl sniff` therefore shows real daemon-mediated traffic
  only — traffic from other processes is invisible to it.

Driver-facing trait (`openmouse-protocol`): `HidTransport::{feature,
get_feature, set_feature, output, input}`. `feature()` (SET+GET) is kept for
drivers whose firmware expects the paired read; SET-only writes must use
`set_feature` + read-back (the 0x1d57 receiver times out a GET issued right
after a write).

### Declarative spec engine (`spec.rs`, `engines/compx.rs`)

`DeviceSpec` (TOML): `name, brand, vid, pids[], family, dpi_min, dpi_max,
dpi_step, max_stages, polling_rates[], has_battery, write_verified=false,
quirks[]`. Bundled specs: exactly one file ships in-tree,
`devices/attack_shark_r1.toml`. User specs in
`~/.config/openmouse/devices/*.toml` (XDG_CONFIG_HOME-aware) **win** on
`(vid,pid)` overlap (`specs_with_overrides`). `tools/import-protocols` can
generate starter specs from a legacy package (sniff `--emit-toml` does the
same from live data).

Compx engine (0x1d57 Attack Shark platform), verified framing:

- Reads require the `0xA0` query handshake (SET staging request, wait, GET
  `0xA0` until ready byte 1, GET the report) — a bare GET returns stale
  control-buffer contents. Receiver wait 520 ms, wired 100 ms; wireless
  queries retry staging up to 8 times because the mouse must be awake over
  the radio link to answer.
- DPI **report 0x04**: 6 stages through a 320-entry hardware byte map
  (50-step to 10000, 100-step above; values repeat across register pages —
  mask bit in bytes 6/7 selects the >12000 page, per-stage high flag bytes
  16..21 select 10100..12000 / 20100..22000 pages); BE u16 checksum over
  bytes 3..49 at bytes 50-51. Writes resend the full table built on the
  last read-back base (56 bytes over the receiver, 52-byte short form for
  wired PIDs fa55/fa61).
- Polling **report 0x06**: `[len=09, 01, code, ~code, 0...]`, codes
  `0x08/0x04/0x02/0x01` = 125/250/500/1000 Hz; decode requires
  `code ^ ~code == 0xFF`.
- Power **report 0x05**: u16 checksum over bytes 3..11; debounce =
  byte10 × 2 ms (even 4..50), sleep = byte9 × 30 s, deep-sleep minutes split
  across the high nibbles of bytes 4-5.
- Battery: unsolicited receiver input report `0x03`
  `[03, model, 0x40, 01, value]`; models `0x10` (R1) and `0x85` report
  tenths, others percent. The engine drains `input()` for up to 1.2 s at
  connect when its 30 s-TTL cache is stale.
- Length-byte quirk: hidraw returns the report length byte as `len + 2`
  (id + length counted in); the decoder accepts both forms — the checksum
  is the gate.
- Write gate: writes are refused
  (`Unsupported("Provisional protocol…")`) unless the spec has
  `write_verified = true` or `OPENMOUSE_ALLOW_PROVISIONAL=1`.

### Device support matrix

Status key: **Verified** = read+write+read-back exercised on real hardware
in this tree. **Provisional** = implemented and unit-tested against scripted
transports, never verified on hardware here (writes allowed; treat with
care). **Read-only** = no write path by construction. **Mock** = fixture
data only (`OPENMOUSE_MOCK`).

| Driver / spec | IDs | Status | Notes |
|---|---|---|---|
| Compx spec `attack_shark_r1.toml`, receiver | `1d57:fa60` | **Verified** | Full cycle on an R1 (receiver model byte 0x10, firmware 1.11): DPI table read/write/read-back (1600→1700→1600), polling 500↔1000, power read. `write_verified = true`. |
| Compx spec, wired PIDs | `1d57:fa55`, `1d57:fa61` | Provisional | Same engine, 52-byte short DPI/power forms implemented but never run on wired hardware. |
| Logitech HID++ (`drivers/logitech.rs`, score 30–70) | `046d:*` | Provisional | HID++ 1.0/2.0 framing ([0x11]/[0x10] packets); scripted tests only. |
| Razer (`drivers/razer.rs`, score 80/90) | `1532:*` | Provisional | 90-byte framing; declaring-only PIDs get score 90 and skip non-declaring splits. |
| VIA keyboards (`drivers/via.rs`, score 65–70) | `feed:*`, product contains "via" | Provisional | 32-byte raw-HID frames. |
| MCHOSE / Wuque keyboards (`drivers/keyboard.rs`, score 80) | `373b:*`/product, `4653:*`/product | Provisional | 32-byte custom frames; profile `-1` sentinel travels as `0xFF`. |
| Generic fallback (`drivers/generic.rs`, score 10) | anything | **Read-only** | Identity readout only; `write_control` always returns `Unsupported`. |
| Mock fixtures (`mock.rs`) | `slx ulx mag kb mchose x3` tokens | **Mock** | In-memory readouts for UI/tests; `!` suffix token suppresses real HID. |

## 4. State machines & safety

### Write queue (`write_queue.rs`, executed by the worker)

One in-flight write at a time. `push` drops edits for non-selected devices
unless they are *rescue* edits (restore-left-click, below), and dedups by
`(device, control)` keeping the newest at the back. `finish(ok)`: on failure
**all non-rescue pending edits are drained**; a failed rescue edit returns to
the front of the queue. Execution (`engine.rs` exec path): `Busy` errors
retry up to `BUSY_RETRY_COUNT = 10` times at `BUSY_RETRY_MS = 500` ms; after
a successful write the worker settles **`SETTLE_MS = 800` ms** then re-reads
the device and compares (`is_mismatch`): skipped when the readout is
unverified, the control is write-only, the control is absent, or it is
Logitech `polling_rate` (firmware normalizes it); numeric tolerance is
`< 0.005`. Friendly error text comes from `write_safety::problem()` —
branch order: runtime-stopped → timeout → busy → disconnected/not-open →
generic (truncated to 160 chars).

### Confirmation rules (`write_safety::warning`, order contractual)

Called before dispatch with `(control_id, new, current, brand)`; `Some(msg)`
blocks the write and raises `PendingWarning` unless the caller resends with
`confirmed: true`. Numeric equality is exact or `|Δ| < 0.005`.

| # | Condition | Result |
|---|---|---|
| 1 | `button.reset` / `buttons.reset` / `button.reset_map` | Warn: resets entire button map. |
| 2 | Brand `MCHOSE` and `profile == -1` | Warn: clears onboard profile. |
| 3 | Control contains `calibrate` and value `0` or `2` | Warn: can move the sensor. |
| 4 | Control contains `reset` | Warn. (Fires before rule 7 — a no-op reset still warns.) |
| 5 | Control contains `host` or `channel` | Warn: disconnects current connection. |
| 6 | `omni.pair == 1` | Allow (exempt). |
| 7 | New value equals current | Allow (exempt). |
| 8 | Control starts with `x.map.` | Warn: may break bound macros. |
| 9 | `primary_button` or contains `primary` | Warn: swaps left/right behavior. |
| 10 | `button.0` / `logi.remap.80` | Allow only for the restore value (`"Left click"` / `80`); otherwise warn. Restore edits are *rescue* edits in the queue. |
| 11 | Default | Allow. |

### Atomic staged batches (UI)

With *Apply instantly* off, the UI stages edits locally. `apply_staged()`
pre-flights **every** staged edit through the same warning rules before
dispatching anything: the first warning stops the batch with zero writes sent
and staging intact; confirming sends the whole batch `confirmed: true`.
Confirmed writes clear staging immediately; `WriteFinished{ok:false}` moves
the edit back to staging from the in-flight set. (`RpcRequest::WriteBatch`
carries the same atomicity contract daemon-side for API clients.)

### Layered polling (`rules.rs::PollingLayers`)

`desired = min(game_target.or(user_baseline), focus_away_cap, battery_cap)`;
`next_write()` returns `Some(hz)` only when `desired != last_applied`.
`observe_baseline` seeds baseline+applied from the first observed hardware
rate; `user_set` moves only the baseline; profile apply/restore sets/clears
`game_target`. Because caps compose by `min`, battery-saver and focus-loss
can never ping-pong writes (regression-tested: 10 ticks at low battery →
exactly one write). The older pure evaluator `evaluate()` (focus-loss
step-down to `DESKTOP_POLLING = 1000`, restore of `saved_polling`, battery
saver step-down) is retained with its tests but has no production caller.

### Game profiles (`profiles.rs`, `engine.rs`)

Store shape: `BTreeMap<game, BTreeMap<device_key, GameProfile>>`, persisted
at `openmouse/profiles.json` (env override `OPENMOUSE_PROFILES_FILE`).
`Profiles::loaded()` loads the store at engine boot;
`set()` refuses to store profiles that are neither `is_meaningful()` (a
dpi/polling/lod/surface key present) nor `auto_apply` — such writes remove
the entry instead. Legacy flat files (`{"dpi":…}` scalars at top level)
migrate to a `"*"`/`"*"` wildcard entry; `adopt_legacy_for_first(game,
devices)` retargets it to the first matching device at startup.

Apply/restore lifecycle: applying a profile first snapshots the device's
current values into the **restores store** (`openmouse/game-restores.json`,
key `"<game>|<device>"`, itself persisted) and writes the profile values
through the normal queue; a double-apply guard (`try_begin_apply` in-flight
set) prevents overlap. Release/focus-return/game-exit writes the snapshot
back and clears the restore entry. If the process dies with restores
outstanding, `take_orphaned_restores(connected_keys)` at the next device
connect applies each orphaned snapshot once and clears it. While an override
is active, user writes to that device are redirected into the profile object,
never to hardware; locked overrides (`set_profile_override`) additionally
block UI edits.

## 5. Persistence, logging & security

| File | Path (default) | Written by |
|---|---|---|
| Settings | `$XDG_CONFIG_HOME/openmouse/settings.json` (`OPENMOUSE_SETTINGS_FILE`) | UI `SaveSettings` → `save_settings` (clamped first) |
| Profiles | `$XDG_CONFIG_HOME/openmouse/profiles.json` (`OPENMOUSE_PROFILES_FILE`) | engine on profile mutations |
| Restores | `$XDG_CONFIG_HOME/openmouse/game-restores.json` (`OPENMOUSE_RESTORES_FILE`) | engine on apply/release |
| Log | `$XDG_STATE_HOME/openmouse/` (`OPENMOUSE_LOG_DIR`), file + `.old.log` rotation | `logging::init` (daemon and UI) |
| Crash dumps | `<log dir>/crash-<millis>.txt`, newest 10 retained | panic hook |

Atomic writes (`persistence::write_json_atomic`): serialize pretty JSON to
`<path>.part`, `sync_all`, `rename` over the target; parent directories are
created; the `.part` file is removed on **every** error branch. Reads
(`read_json_quarantine`): missing file → default; parse error → the corrupt
file is renamed to `<path>.bad` (best-effort) and defaults are used.

Settings clamps (`AppSettings::clamp_on_load`, applied on both load and
save): opacity 40–100, blur 0–80, vibrancy 0–200, low-battery threshold
5–50, battery-saver threshold 10–50. Defaults: opacity 100, blur 20,
vibrancy 80, low-battery 20, saver threshold 25, sync-Omarchy-theme and
compact-density on, apply-instantly off, focus-switching and battery-saver
on. `marketplace_session` is serialized only when present.

Logging: rotating writer, cap `MAX_LOG_BYTES = 1 MiB` (rename to
`<log>.old.log` before exceeding), consecutive identical lines collapse into
one line with an `(xN)` suffix, panic hook writes `crash-<millis>.txt`
(retaining the newest 10), poisoned-mutex recovery via `into_inner`. Every
line passes `logging::redact` in this exact order: (1) home dir → `~`
(including the backslash-spelled variant), (2) other `/home/<user>` prefixes
→ `<user>`, (3) device paths (`/dev/hidrawN` etc.) → `<device>`,
(4) serial values → `<redacted>`, (5) hex dumps (separated pairs and
contiguous `60+`-char runs) → `[bytes]`.

Network caps: the platform HTTP client (`ureq` v3) defaults to a 32 MiB
response cap (`DEFAULT_MAX_BYTES`), 15 s connect timeout, 120 s global
timeout — bodies are never read unbounded. Theme downloads tighten this to
256 KiB (`MAX_THEME_BYTES`); CSS text is parsed for metadata/custom-property
names only and never executed. The extras OBS server binds loopback
`127.0.0.1:47850`, caps request headers at 2048 bytes with a 2 s read
timeout, serves `/`, `/state`, `/logo`, `/art`, and deliberately sends no
CORS headers. The updater verifies SHA-256 before activating a download and
reuses an already-verified file without re-requesting.

Socket security posture: both sockets are filesystem-permission local
sockets under the per-user runtime dir; the RPC socket additionally enforces
the 8192-byte line cap and 32-client cap above, and subscriber fan-out
cannot be stalled by a slow client. No network listener exists in the daemon
or UI; the only TCP server in the tree is the opt-in loopback extras server.

## 6. Known limitations & uncompiled stubs

| Area | Status |
|---|---|
| Logitech HID++, Razer, VIA, MCHOSE/Wuque keyboard drivers | Implemented + scripted-transport unit tests; **never verified on hardware** in this tree. Writes are allowed — use `omctl sniff` before trusting them. |
| Wired 0x1d57 (fa55/fa61) | Engine supports the 52-byte short report forms; only the fa60 receiver form is hardware-verified. |
| Battery percentage (compx) | Parser is faithful to the captured protocol and unit-tested, but no `0x40` battery packet was observed during live probes (model byte 0x10 was). Battery may read `None` until a push lands in the drain window. |
| Mouse-asleep staging | While a 2.4 GHz mouse sleeps, connect/read can take seconds (8 staging attempts/report) or fail; move the mouse to wake it. Same physics as the reference drivers. |
| Compx buttons/macros | Reports 0x08/0x09 (button map, macros) are not exposed; only DPI/polling/power/battery are driven. |
| LabSample for non-1d57 devices | Assumes numbered boot-mouse layout `[id, buttons, dx i8, dy i8]`; only the 1d57 layout `[buttons, dx i16 LE, dy i16 LE]` is hardware-verified. |
| Generic driver | Read-only by design (writes return `Unsupported`). |
| Windows/macOS code paths | `cfg`-gated code (tray-icon tray, registry/LaunchAgent autostart, namespaced sockets) exists but was **never compiled** in this Linux-only development environment — no CI compile-check exists by policy. Expect first-build fixes there. |
| Focus watcher off Hyprland/Linux | No-op stub (documented in code); no Windows `SetWinEventHook` (would require the `windows` crate, intentionally absent). |
| Hotplug on Windows | Real `CM_Register_Notification` watcher not implemented; the debounced signature poll is the portable fallback used everywhere. |
| Extras (`presence`/`obs`/`themes`) | Feature-gated off by default; enabling them is a build-time choice, not runtime config. |
| `evaluate()` in `rules.rs` | Pure legacy evaluator retained for tests; production polling goes through `PollingLayers`. |
| `omctl sniff` default device | `--device` defaults to `046d:c547` (a Logitech key) — pass `--device 1d57:fa60` for the R1. |

## 7. v2.0 Scope Decisions

Frozen before the v1.3.1 -> v2 daily-driver waves (see `COMPARISON-REPORT.md` for the
evidence base: 15 Missing, 0 Intentionally Cut at freeze time). Every row carries an
explicit **KEEP** (ships in v2.0), **DEFER** (v2.x or later), or **DELETE** decision.
Wave numbers refer to the execution playbook waves that implement the decision.

### Keep for v2.0 — 2026 FPS Mouse META surface

| Capability | Decision | Notes |
|---|---|---|
| DPI stages | KEEP | Compx stages + curve editor exist; hardened in Waves 2/5 (fail-closed writes, honest add-stage/X-Y). |
| Polling rate (device-dependent, up to 8 kHz where hardware exposes it) | KEEP | Compx spec lists 125–1000 Hz today; higher rates ride along wherever a spec/driver exposes them. |
| Lift-Off Distance (LOD, 1–2 mm) | KEEP, Wave 2 finding | Reference driver (`@openmouse/protocol@0.68.1`) exposes LOD/motion-sync only on the X3 burst protocol (`requireX3`, receiver model 0x4d/0x4e; byte 3 = lod, byte 7 = motionSync, with its own DPI encoding) — the verified R1/X11 DPI report has no such bytes. Adding them to the R1 report would corrupt a hardware-verified protocol, so LOD/motion-sync ride with a future X3 engine path, not Wave 2 compx. |
| Motion Sync | KEEP, Wave 2 finding | Same X3-only evidence as LOD above; not present in the R1/X11 compx report. |
| Debounce | KEEP | Compx + MCHOSE/Wuque keyboard debounce already exposed. |
| Angle Snapping / Ripple | KEEP | Compx toggles already read+written. |
| Sleep Timeout | KEEP | `sleep_seconds` already parsed in compx; exposed as a control in Wave 2. |
| Basic LED toggle | KEEP | Razer `led` on/off exists; no colour/mode editor in v2.0. |

### The 15 Missing items from the parity matrix — explicit fate

| # | Missing capability (COMPARISON-REPORT.md §3) | Decision | Rationale / wave |
|---|---|---|---|
| 1 | Driver / device coverage breadth (109+ JS drivers → 7 native) | KEEP (expand) | Wave 2 bundles imported TOML specs for top mice, `write_verified=false` until hardware-tested; full 109+ parity remains v2.x work. |
| 2 | Lift-Off Distance (LOD) | KEEP | X3-protocol only in the reference (model-gated); deferred to an X3 engine path — see Wave 2 finding above. |
| 3 | Gaming surface mode | DEFER to v2.x | No protocol bytes in tree for any driver; not in the 2026 META keep-list. |
| 4 | Motion Sync | KEEP | X3-protocol only in the reference (model-gated); deferred with LOD — see above. |
| 5 | Macros (record/store) | DEFER (cut from v2.0) | Compx macro reports exist but are unexposed; recorder is v2.x scope. |
| 6 | Magnetic / travel / rapid-trigger | DEFER (cut from v2.0) | No driver support in tree; live graph explicitly out of v2.0. |
| 7 | Receiver panel (Keychron) | DEFER (cut from v2.0) | No receiver driver registered. |
| 8 | Sensitivity acceleration curves | DEFER (cut from v2.0) | No editor; Wave 5 DPI-curve honesty fixes do not add this feature. |
| 9 | USB routing-map page | DEFER to v2.x | Lab USB radar (sysfs, real) ships in v2.0; the guided routing page does not. |
| 10 | Theme choice / custom CSS themes / accent picker | DEFER to v2.x | v2.0 themes = live Omarchy seed or Catppuccin fallback only. |
| 11 | Marketplace + Theme Studio + Worker backend | DEFER (cut from v2.0) | No catalog/studio/worker in tree; `marketplace_session` string field only. |
| 12 | Game overlay toast + chimes | DEFER (cut from v2.0) | In-app toasts remain; no overlay window or audio in v2.0. |
| 13 | Rescue hotkey (global Ctrl+Alt+Shift+L) | DEFER to v2.x | Queue-level rescue edits exist; global hotkey registration does not. |
| 14 | Custom device names / artwork overrides | DEFER (artwork cut from v2.0) | Settings surface stays at the v2 13 fields for v2.0 (see §3 row 58 of the report). |
| 15 | About / credits / changelog pages | KEEP (minimal) | Wave 5 adds an About/Version entry to Ctrl+K and keeps the Settings version row; full credits/changelog pages DEFER to v2.x. |

### Dead-code fates

| Item | Decision | Rationale / wave |
|---|---|---|
| `openmouse-extras` crate (Discord Rich Presence + OBS loopback server `127.0.0.1:47850` + themes) | DELETE in Wave 4 | Feature-gated with no dependent binary today (COMPARISON-REPORT §3 rows 60/61/73). Shipping dead libraries misleads; re-add in v2.x only behind a real consumer. |
| `vibrancy` setting field | DELETE in Wave 4 | Persisted but never read by any UI code (no slider). Opacity and blur stay (both consumed). |

Gate for this freeze: this section names an explicit KEEP / DEFER / DELETE decision for
all 15 Missing items, for `openmouse-extras`, and for `vibrancy`, before any Wave 1+ code.
