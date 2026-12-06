# OpenMouse v2 vs. the Bridge dongle manual: exhaustive static comparison

Comparison of the operating rules documented in
`OpenMouse-Bridge/docs/2-4g-dongle-facts.md` against the current
`openmouse-v2` tree, from a full-workspace static audit (two passes;
every claim below is a verified code fact with `file:line` citations,
or an explicitly labelled absence with the search that backs it).

Labels:

- **Same** — v2 code contains the documented mechanism.
- **Different** — v2 code contains a mechanism behaving differently in
  the stated respect.
- **Not present** — no such mechanism was found (scope stated).

`[derived]` marks arithmetic from cited constants. Paths are relative
to `openmouse-v2/` unless prefixed `Bridge:`.

---

## 0. Architecture of this tree

Seven crates (`crates/`): `openmouse-ui` (Rune UI),
`openmouse-daemon` (socket service), `openmouse-core` (engine worker,
profiles, write queue), `openmouse-protocol` (drivers/engines),
`openmouse-hid` (hidapi layer), `openmouse-platform` (hotplug, games,
focus, single-instance), `openmouse-cli` (`omctl` RPC client).

- One `DeviceWorker` thread per process runs a blocking command loop
  (`crates/openmouse-core/src/engine.rs:283,286-295`).
- The UI normally reaches that worker over a daemon socket
  (`crates/openmouse-ui/src/client.rs:158-268`); on bridge failure it
  spawns its own embedded worker (§2).
- HID access is confined to `openmouse-hid`: the only production
  `hidapi::` surface in the workspace is `HidApi::new()`
  (`crates/openmouse-hid/src/lib.rs:79,91`, test at `:361`) and one
  `open_path` (`:282`). `evdev` and `/dev/input`: zero hits in `crates/`.
- WireTap/Lab: one global tap slot (`crates/openmouse-hid/src/lib.rs:41-46`),
  invoked synchronously under its mutex (`:61-72`); the only production
  subscriber is the daemon's (`crates/openmouse-daemon/src/main.rs:472-478`),
  which opens no HID and issues no reads/writes. The UI registers no tap
  (`register_wire_tap` in `openmouse-ui/src`: zero hits).

## 1. Trigger graph: what can start a HID read/write barrage

### 1.1 Every Refresh/Rescan sender

`EngineCmd::Rescan` is rewritten to `Refresh{quiet:false}` before the
engine match (`crates/openmouse-core/src/engine.rs:296`); the
`Rescan => {}` arm (`:298`) is unreachable. `quiet` changes only tile
retention (`:144-153`), never whether `collect_readouts` runs (`:378`).

| Sender | Trigger | Can repeat back-to-back? |
| --- | --- | --- |
| `crates/openmouse-daemon/src/main.rs:550` | daemon startup | once per daemon start |
| `crates/openmouse-ui/src/main.rs:187` | UI startup (unconditional) | once per UI launch; in bridge mode becomes one RPC Rescan, so a UI-spawned daemon runs **two** startup Refreshes (daemon `:550` + this) |
| `crates/openmouse-daemon/src/main.rs:611`, `crates/openmouse-ui/src/main.rs:222` (embedded only) | poll hotplug thread, `sleep(poll_interval(true))` = 3 s (`crates/openmouse-platform/src/hotplug.rs:10-12`; the 15 s inactive interval at `:5` is never used by these callers), gated by ≥700 ms signature stability (`hotplug.rs:8,54-72`) | one per stable change; the monitor starts empty, so a stable non-empty set also emits ~6 s after startup |
| `crates/openmouse-daemon/src/main.rs:579`, `crates/openmouse-ui/src/main.rs:263` (embedded only) | game watcher, 2 s poll (`crates/openmouse-platform/src/game_watcher.rs:6`), one Refresh per Launched/Exited transition (set-diff, `game_watcher.rs:102-114`) | yes — multiple transitions in one poll queue multiple Refreshes |
| `crates/openmouse-daemon/src/main.rs:267` | RPC `Rescan`: unconditional send + immediate `Ok`, no wait | **unlimited** — one per request line; up to 32 parallel client threads (`main.rs:23,662-665,671-677`). In-tree test fires 30 back-to-back (`crates/openmouse-daemon/tests/rpc_roundtrip.rs:183-185`) |
| `crates/openmouse-ui/src/client.rs:94` | bridge maps any Refresh/Rescan to one RPC line | one-for-one |
| `crates/openmouse-ui/src/app.rs:28`, `src/state.rs:470`, `src/view/shell.rs:210`, `src/view/mod.rs:230` | Ctrl/Cmd+R, palette "Rescan Devices", sidebar/empty-state buttons | every activation, no guard |
| `crates/openmouse-ui/src/client.rs:163,184-213` | bridge writer thread drains the unbounded command channel one RPC line per command | commands queued while disconnected flush N-for-N on reconnect |

### 1.2 What each Refresh does

Sole production caller of `collect_readouts` is the Refresh arm
(`crates/openmouse-core/src/engine.rs:377-378`). Per run
(`engine.rs:454-492`): `enumerate_devices()` (`:466`) →
`fresh_driver_for` per VID:PID (`:470`; candidates `:438-452`) →
`hid_open` (`:471`) → `driver.connect_and_read` (`:479`) → session
insert (`:482`). Sole production caller of `hid_open` is `engine.rs:471`
(definition `crates/openmouse-hid/src/lib.rs:263-349`); other callers
are examples (`crates/openmouse-hid/examples/enumerate.rs:17,27`,
`crates/openmouse-protocol/examples/compx_probe.rs:40`).

After the first successful open, repeated Refreshes hit the in-process
registry and do not re-`open_path` (`lib.rs:264-265`); a failed open is
never inserted, so the next Refresh retries it (`lib.rs:347` inserts
only on success). Every Refresh still re-runs `enumerate_devices()`
(fresh `HidApi::new()` at `lib.rs:91`) and the full `connect_and_read`
query sequence (§5).

### 1.3 Queueing vs. overlapping

- **Within one worker: sequential, never overlapping** — one thread,
  `while let Ok(cmd) = cmd_rx.recv()` (`engine.rs:286-295`); each arm
  runs to completion before the next command is received.
- **Queueing: unbounded and undeduplicated.** Channels are std unbounded
  `mpsc::channel` (`engine.rs:283`, `client.rs:163`). Negative searches
  over `crates/`: `throttle` 0 hits, `coalesc` 0 hits, `flock|lockf|
  FileLock|pidfile.*hid|hid.*lock` 0 hits; in `engine.rs` the only
  `try_recv` is a test (`:779`) — no production drain/dedup/in-progress
  state for Refresh.
- **Across processes: overlapping is possible** (§2) — per-process
  registry only (`lib.rs:256-259`), no cross-process exclusion.
- Debounce exists only at sources: udev watcher 150 ms trailing
  (`crates/openmouse-platform/src/usb_hotplug.rs:15,89`) — but it sends
  only `UsbTopologyChanged`, which triggers **no** HID work
  (`engine.rs:299-301`); poll hotplug 700 ms stability + 3 s poll
  (above); game watcher transition-only at 2 s. No global limiter
  across sources; manual/RPC Rescan is unlimited.
- UI reconnect itself sends no Refresh (only `GetState`+`Subscribe`,
  `client.rs:173-174`; handlers are cached reads,
  `daemon/main.rs:205-208,327-334`), but the backlog flush above can
  deliver many queued Refreshes at once. The UI poll callback sends no
  `EngineCmd` and opens no HID (`crates/openmouse-ui/src/state.rs:735-748,614-620`).

### 1.4 Other engine arms that touch hardware

- `ActiveGame` (`engine.rs:303-324`): restore + profile apply via
  `apply_values`, no collect/open.
- `FocusActive` (`engine.rs:324-331`): `apply_rules` when focus
  switching is on; the daemon focus watcher fires per Hyprland
  `activewindow` line with no dedup (`crates/openmouse-platform/src/focus.rs:58-63`,
  `daemon/main.rs:599`) — each event can reach an `apply_values`
  write+readback, never a Refresh.
- `Write` (`engine.rs:396-410`): `execute_next_write` (§7).
- `Select/SaveSettings/SetProfile*/UsbTopologyChanged/Shutdown`: no
  collect/open/read (`engine.rs:299-376`).
- CLI (`crates/openmouse-cli/src/main.rs`): no `Rescan`/`Refresh`/
  `EngineCmd` at all; `set`→one RPC `Write` (`:368`), `profile apply`→
  one `ApplyProfile` (`:404`), `sniff`→RPC subscribe reading ≤8 lines
  (`:445`). No HID opens in the CLI process.

**Verdict vs. manual:** Bridge has no Refresh-barrage concept — its
scan is gated by the session gate (§2) and single-slot workers that
skip rather than queue (§7 of the manual). Here, back-to-back full
Refresh executions are queueable by construction from at least six
independent automatic/manual sources. **Different.**

## 2. Cross-process ownership and the daemon fallback

### 2.1 Exact `spawn_bridge → None` conditions

`spawn_bridge` (`crates/openmouse-ui/src/client.rs:158-268`) returns
`None` in exactly two places:

1. `let initial = connect_or_spawn()?;` (`client.rs:162`) — initial
   connection eventually failed.
2. Thread-spawn failure: `Builder::new()…spawn(…).ok()?` (`client.rs:266`).

Later disconnects never return `None` to the caller: the spawned thread
reconnects with backoff 500/1000/2000/5000 ms (`client.rs:83-90,248-263`).

`connect_or_spawn` (`client.rs:69-81`): one immediate `connect_daemon()`
(logical socket path from `XDG_RUNTIME_DIR` or temp dir, `:11-19`;
Windows literal name `"openmouse-daemon"`, `:42-47`), then
`try_spawn_daemon()` (`:55-67`; binary from `OPENMOUSE_DAEMON_BIN` or
`current_exe()/openmoused`, spawn result discarded), then **30 retries
sleeping 100 ms before each** (`:74-79`) ≈ 3 s window.
`OPENMOUSE_MOCK` does not affect `spawn_bridge` internally (no read in
`client.rs` except `:13,:57`); the caller reads it
(`crates/openmouse-ui/src/main.rs:126`): mock → `spawn_bridge` never
called (`:130-137`).

### 2.2 UI arms and single-instance

- Bridged (`Some`): only `attach_cmd_tx` (`main.rs:139-142`). **No
  `acquire()`, no worker.**
- Fallback (`None`): `acquire(&default_dir(), autostart)` (`:144`),
  then `DeviceWorker::spawn()` (`:156`), `worker_keepalive` set
  (`:181`), `embedded=true` (`:185`). Second instance →
  `Secondary{..}` → `return` before spawning (`:146-148`); `acquire`
  error → `exit(1)` (`:149-153`).

`acquire` (`crates/openmouse-platform/src/single_instance.rs:216-234`)
uses an `instance.lock` **file-existence token**: `create_new(true)`
(`:160-162`) held via a `File` for the primary's lifetime (`:47-51,188`);
**no flock/advisory lock call exists** (workspace grep
`flock|lockfile|pidfile|LOCK_EX|fs2|fd-lock`: zero hits in every crate;
no PID file anywhere). Stale takeover: if `try_wake` times out after
2 s × 100 ms retries (`:18-19,193,210`), lock + `instance.sock` are
removed (`:226-228`) and the newcomer becomes primary; an unexpected
wake reply is an error with no takeover (`:199-205,230`). No
`impl Drop` removes the lock (`:1-331` read whole).

### 2.3 Daemon side

- Worker spawned **before** single-instance check
  (`crates/openmouse-daemon/src/main.rs:400` vs `acquire` at `:406`);
  `Secondary` → return (`:408`), worker dropped → `Shutdown` sent
  (`engine.rs:423-426`).
- Socket bind: `try_overwrite(true).create_sync()` (`:651`) — the sole
  stale-socket handling; no explicit socket `remove_file` in the daemon.
- Client cap `MAX_CLIENTS = 32` (`:23,662-665`).
- **Versus the manual:** Bridge's session gate makes two owners
  impossible inside one service. Here the token excludes a second
  *embedded* UI and a second daemon, but a **bridged UI holds no token
  at all**: a mock-mode second UI therefore becomes primary in its own
  process, spawns a worker and reaches `hid_open` (`engine.rs:471`)
  while the daemon also has the device open — no cross-process HID
  exclusion exists (`lib.rs:256-265` registry is per-process;
  `set_open_exclusive(false)` is macOS-only, `lib.rs:80-81,92-93`).
  Two fully-bridged UIs never open HID (daemon caps at 32 clients).
  **Different.**

## 3. Interface selection and the `declaring_only` table

### 3.1 The table

The entire table is three Razer PIDs
(`crates/openmouse-hid/src/routing.rs:4`):
`(0x1532,0x0091), (0x1532,0x007d), (0x1532,0x0099)`, predicate at `:6`.
Uses: the three transport sites (`lib.rs:134,164,195`) plus Razer
scoring 90 vs 80 (`crates/openmouse-protocol/src/drivers/razer.rs:82-83`).
**The `1d57:fa60` family is not in the table** — `is_declaring_only`
returns `false` for it (negative test at `routing.rs:129`).

### 3.2 `hid_open` opens everything, regardless of usage page

Trace (`crates/openmouse-hid/src/lib.rs:263-295`): registry hit →
return (`:264-265`); enumerate all (`:266`); **filter is VID:PID only**
— no usage-page filter; `rank_splits(&raw, None)` only sorts
(exact-preferred → vendor `≥0xFF00` → consumer `0x000C`,
`routing.rs:18-25`); dedup by path only (`:273-275`); **every**
remaining split is opened via `open_path` (`:282`; CString/open errors
`continue`, `:281-282`). Descriptor parsing then fills `feature_lens`
from declared feature reports only (`:285-292`, buffer rule in
`descriptor.rs:12-15`); failures leave it empty, and the split is
**unconditionally kept** (`:293`) — including standard
mouse/keyboard/consumer splits (usage `<0xff00`).

**Versus the manual:** Bridge's native opener opens only vendor-defined
(`≥0xff00`) interfaces declaring the report and never standard ones
(`Bridge:src/hid.rs:1195-1197`). Here, standard interfaces are opened
and held; `declaring_only` affects only later routing, and only for the
three Razer PIDs. **Different.**

### 3.3 Split lifecycle

- Splits are only ever appended (`lib.rs:293`); workspace grep for
  `splits.(remove|retain|pop|clear|drain|truncate)`: zero hits.
- `hid_close` (`lib.rs:351-354`) removes the registry entry and calls
  `shutdown()` (stop flag + unpark, `:244-247`). Production callers in
  `crates/`: **none** — only the example binary
  (`examples/enumerate.rs:25,30`) and tests. No explicit
  `HidDevice::close` exists; handles live in
  `Mutex<HidDevice>` per split (`lib.rs:102`) until the `Arc<Group>`
  drops.
- One reader thread per split, unconditionally
  (`lib.rs:299-344`): 64-byte buffer (`:307`), `read_timeout(…,10)`
  (`:316`), 5 ms post-read sleep (`:322`), 50 ms cross-split duplicate
  suppression for reports `0x10/0x11` (`routing.rs:67-78`), ≥2 s without
  a successful read → `park_timeout(100ms)` loop (`:311-313`), error
  backoff 50→2000 ms (`:250-254,339`). `JoinHandle`s are dropped (only
  `Thread` handles kept, `:344`); readers are never joined.
- Reports go to a per-group `mpsc` channel (`:277,330`) that has **zero
  production consumers**: `try_recv_report` (`:239-242`) has exactly one
  workspace hit — its definition. The consumed path is the synchronous
  `read_report` (`:226-237`).

### 3.4 Routing: skip conditions, buffers, pinning

All three transports share the prologue: `declaring_only` flag,
`any_declaring` (any split with non-empty `feature_lens`), route-cache
hint (`lib.rs:134-138,164-168,195-199`). A non-declaring split is
skipped **only if all three hold**: table PID **and** some split
declares **and** this split declares none (`lib.rs:141,171,202`).
Consequences, as code facts:

- For every non-table VID:PID (including `1d57:fa60`), non-declaring
  splits are always tried.
- If no split declares anything (e.g. every descriptor parse failed,
  `:285-292`), the skip never fires for **any** VID:PID; all splits are
  tried in ranked order; the returned error is the last error or
  `BUSY_ERROR` (`lib.rs:159,188,213`).
- First `Ok(n>0)` reply / first successful SET returns immediately
  (`lib.rs:150-154,179-183,205-209`).
- Buffers: `send_feature` GET buffer = max declared length, else
  `max(payload.len(),64)` (`lib.rs:145-147`); `get_feature` =
  `max(caller len, declared max, 1)` (`:174-175`); `set_feature` sends
  the payload **unchanged** (`:205`) — no transport-level padding to
  declared size (workspace grep `resize|pad` in `openmouse-hid/src`:
  zero hits), unlike Bridge's pad-to-declared transport
  (`Bridge:native-hid/src/hid-device-adapter.mjs:431-448`).
- Attempt order (`routing.rs:40-50`): exact-length →
  hinted → declaring → non-silent. The cache is soft pinning only:
  `record_send` keys `(report_id, sent len)`, `record_reply` keys
  `(report_id, reply len)`; echo/all-zero replies mark the split
  silent and purge its entries, **after** the reply was already
  returned as success (`routing.rs:51-63`, `lib.rs:150-154`).
  Cache is per-`Group` in-memory only (`routing.rs:29-33`,
  `lib.rs:111,126`); no serialization/persistence (grep
  `Serialize|Deserialize|serde|persist|save(|load(` in `routing.rs`:
  zero hits).

## 4. Protocol engines and the shared transport

### 4.1 Inventory

- `crates/openmouse-protocol/src/engines/` contains exactly
  `compx.rs` and `mod.rs` (`pub mod compx;`, `engines/mod.rs:1`) —
  **one engine**, `CompxEngine` (`engines/compx.rs:592`).
- `DeviceDriver` impls: CompxEngine (`compx.rs:592`), Logitech
  (`drivers/logitech.rs:92`), Razer (`drivers/razer.rs:77`), Via
  (`drivers/via.rs:48`), Mchose + Wuque (`drivers/keyboard.rs:99,116`),
  Generic (`drivers/generic.rs:8`). Default registry order: Logitech,
  Razer, Via, Mchose, Wuque, Compx, Generic
  (`src/registry.rs:26-32`), matched score-descending (`:11-17`).
  Engine choice in core is the same score race per Refresh
  (`engine.rs:438-452`); compx scores 85 for its VID:PIDs
  (`compx.rs:595-597`).

### 4.2 Pacing, retries, sleep/wake — by driver

Workspace-baseline greps over `src/drivers/` for
`sleep|retry|attempt|Duration|settle|wait(|520|wake|asleep` and
`thread::sleep|Duration|Instant::now`: **zero hits**. `gap` appears
nowhere in `openmouse-protocol/src`; every `1000` hit in `drivers/` is
a polling-rate value/default. Per driver:

- **CompxEngine — the only engine with any timing code.** Defaults
  `query_wait_ms=100` (overridden to 520 wireless), `settle_ms=300`,
  `battery_wait_ms=1200` (`compx.rs:397-399,413-415`); `wait()` =
  thread sleep (`:449-453`); settle after every successful DPI/power/
  polling write (`:559-564,587,707-714`). `query_report`: 8 attempts
  wireless / 3 wired (`:472-473`), each SET staging → wait → GET
  readiness → GET report (`:474-486`); transport errors on SET/probe
  abort the query immediately (`.ok()?`, `:475,477`) — retries happen
  only on successful-but-not-ready probes. `connect_and_read` retries
  polling and version once each, DPI mandatory (`:609-615`). Battery:
  30 s in-driver cache, else poll input ≤1200 ms (`:513-535`).
  Sleep/wake: no wake command; the retry loop *is* the wake handling —
  comment "staging answers only once movement wakes the mouse" (`:472`),
  errors "wake the mouse and try again" / "mouse asleep or out of
  range" (`:542,610`). Report quirks: IDs `0xA0/0x04/0x05/0x06/0x0B`
  (`:13-17`), length map (`:84-93`), normalize accepts `len`/`len+2`
  and re-prepends missing ID (`:125-137`), DPI 56 B truncated to 52 B
  for wired-short PIDs (`:230-232,445-447`), power 15 B→13 B wired
  (`:337,362-364`).
- **Logitech/Razer/Via/keyboards/Generic:** single-attempt calls, no
  sleep/retry/pacing/wake. Logitech: one feature call + error check
  (`drivers/logitech.rs:43-49`), 20-byte HID++ frames, receiver
  `0xC500..` dev-index wrap (`:21-31`). Razer: one `output` + one
  `input(250)` per transact (`drivers/razer.rs:66-74`), fixed 90-byte
  reports with CRC (`:9,24-34`) — through `GroupTransport::input`'s
  64-byte buffer (`src/lib.rs:43`) a reply can never reach 90 bytes as
  coded. Via/keyboards: one feature call per op, 32-byte padded frames
  (`drivers/via.rs:6,14-20`, `drivers/keyboard.rs:33-39`). Generic:
  ignores transport, writes always `Unsupported`
  (`drivers/generic.rs:11-24`).

### 4.3 Shared transport

`HidTransport` has five methods, no pacing parameters
(`src/lib.rs:15-21`). `GroupTransport` delegates 1:1 to the group
(`:29-50`); grep `sleep|retry|Duration|settle|attempt` over the file:
zero hits. `input(timeout)` allocates 64 bytes, one `read_report`,
truncates (`:43-47`). **All pacing/retry in the system lives in
`CompxEngine` (above) and in core's write queue (§6).**
**Versus the manual:** Bridge has no per-engine timing freedom either —
its 1000/2000 ms gaps are enforced module-level across clients in the
protocol driver (`mouse-protocol:src/drivers/attackshark/hid.ts:441-450`).
Here no equivalent cross-client pacing exists at any layer. **Not present.**

## 5. Pacing summary (manual §6 vs. this tree)

| Quantity | Manual (Bridge/upstream measured) | This tree (verified) |
| --- | --- | --- |
| Gap between receiver writes | ≥1000 ms, all writes incl. read-back SETs, per-PID across clients | compx settle 300 ms after a write (`compx.rs:414,455-457`); queued-write path adds 800 ms settle before its read-back (`write_queue.rs:6`, `engine.rs:718`) — still <1000 ms between a write and the next transaction's first SET in the profile-apply path, which has no settle beyond compx's 300 ms |
| Gap between scans | ≥2000 ms; stop at first missing/invalid reply | no scan gap constant; Refresh executions are back-to-back queueable (§1); stop-at-first-missing exists only *inside* one query attempt loop via `.ok()?` aborts (`compx.rs:475,477`) |
| First readiness wait | ~520 ms documented (Windows capture) | 520 ms wireless per query attempt (`compx.rs:463`) — **Same** value, but repeated up to 8 attempts with a fresh SET each time (`:472-486`) |
| Answer-as-safe-signal | explicitly not a signal | readiness GET (`0xA0`) gates the paired GET within an attempt (`compx.rs:477-482`); no post-answer write gap beyond settle constants above |

## 6. Write queue (core)

Read in full (`crates/openmouse-core/src/write_queue.rs`, 164 lines):

- Constants: `SETTLE_MS=800`, `BUSY_RETRY_COUNT=10`, `BUSY_RETRY_MS=500`
  (`:6-8`).
- Structure: FIFO `VecDeque` + single `inflight` (`:22-26`); at most one
  edit in flight (`begin_next`, `:46-50`). The worker executes at most
  one queued edit per `EngineCmd::Write` (`engine.rs:404-405,632`) —
  further pending edits wait for later Write commands.
- Admission: `push` rejects non-selected-device edits unless they are
  "rescue" edits (left-button restore shapes, `write_safety.rs:21-26`)
  (`write_queue.rs:38-40`).
- Dedup: only *pending* entries, same `(key, control_id)` newest-wins
  and moves to back (`:41-42`). An edit duplicating the *inflight* one
  is accepted as a second pending copy.
- Failure semantics: `finish(false)` drops all non-rescue pending and
  requeues a failed rescue inflight at the front (`:52-60`);
  `finish(true)` just drops inflight. `clear_inflight` (`:62`) has zero
  callers.
- Caps: **none.** No queue-length check in `push` (`:37-44`); workspace
  grep for caps in `openmouse-core/src` finds only polling/log caps.
  The queue is memory-only (no persistence hits; `Engine.queue` built
  empty at `engine.rs:135`) — pending + inflight edits are lost on
  process exit.
- Mismatch helper skips unverified readouts, write-only controls, and
  Logitech polling; tolerance `≥0.005` (`:66-77`). Busy-retryable =
  `ProtocolError::Busy` only (`:79-81`).

`execute_next_write` (`engine.rs:626-731`): fail-closed
`values_verified` gate (env `OPENMOUSE_ALLOW_UNVERIFIED=1` bypass,
named in code) → busy loop `0..=10` (**11 attempts**, 500 ms sleep
after each Busy including the last → **[derived]** up to 5.5 s of sleeps
plus transport time) → 800 ms settle (`:718`) → full
`connect_and_read` + `check_readback` (`:720`): read error →
`UnverifiedReadback`, mismatch → error, both `finish(false)` **after
the hardware write already succeeded**; if no tile info exists,
verification is skipped and the write finishes `true` (`:719,730`).

## 7. Baseline, restore journal, and the SIGTERM race

### 7.1 Journal lifecycle (verified chain)

- Type/path: `Restores = BTreeMap<String, GameProfile>`
  (`crates/openmouse-core/src/profiles.rs:234`), key `"{game}|{device}"`
  (`:262-264`), file `<config>/openmouse/game-restores.json`
  (`$OPENMOUSE_RESTORES_FILE` override, `:236-243`). Saves are atomic
  (`.part` + `sync_all` + rename, `persistence.rs:23-32`), synchronous
  on the worker thread. Load at worker startup (`engine.rs:291`), no
  truncation. **No entry cap anywhere** (insert `engine.rs:207`, load
  `profiles.rs:253-255` — contrast Bridge's 64-entry refusal,
  `Bridge:src/drivers/automation.rs:253-257`).
- Created only in `begin_game` (`engine.rs:201-211`): if the key is
  absent **and** a connected tile readout exists, insert a snapshot of
  profile keys ∩ readout keys (`engine.rs:499-507`). If no readout
  exists, nothing is inserted **but the profile still applies**
  (`:202-211,308-310`). Sole production caller: `ActiveGame` (`:308`).
- Persist-before-apply: caller persists restores (`engine.rs:309`)
  *before* `apply_values` (`:310`); persist errors are logged, not
  fatal (`:509-513`).
- Cleared only after success: `restore_active_profile`
  (`engine.rs:590-611`) clears + persists only if `apply_values`
  returns `true` (`:599-601`); Refresh orphan handling likewise
  (`:386-389`). `end_game` is a non-removing getter (`:213-215`);
  `take_orphaned_restores` does not mutate (`:221-233`).

### 7.2 `apply_values` vs. the manual's verification rules

`apply_values` (`engine.rs:515-551`), used by profile apply, orphan
restore, focus rules and shutdown restore:

- Write loop in BTreeMap (alphabetical) order; first error → immediate
  `return false` (`:540-543`): earlier values already written, **no
  rollback, no readback attempted** on that path.
- After all writes succeed: best-effort `connect_and_read`
  (`:545-548`). On error, on missing tile info, or on **mismatched**
  values, it still returns `true` (`:550`) — values are never compared
  in this function (grep: `check_readback`/`is_mismatch` appear only at
  their definition `:614-624` and in `execute_next_write:720`).
- No busy-retry, no settle sleep of its own, no `values_verified` gate
  at this layer (compx settles 300 ms internally, §4).

**Versus the manual:** Bridge records intended values before writing,
requires ack identity equality and setter-return equality, and re-reads
before restoring (`Bridge:src/drivers/automation.rs:37-40,306-352`).
Here the journal entry is destroyed (clear+persist) on an unverified
`true`. Journal/handle desync cases that follow from the code alone:

1. **Cleared after unverified write** — readback failed/mismatched/
   skipped but `true` → entry cleared+persisted (`engine.rs:545-550,600-601`).
2. **Retained after successful hardware restore** — exit lands between
   `apply_values` returning `true` and the persist (`:600-601`), or
   mid-readback: disk keeps the last pre-apply persist (`:309`), next
   boot loads it (`:291`) and Refresh re-applies the stale snapshot
   (`:384-390`).
3. **Absent journal, live hardware change** — no-tile `begin_game`
   applies with no snapshot (§7.1); later restore is a no-op `false`
   (`:598`).
4. **Partial snapshot cleared in full** — keys absent at capture are
   omitted (`:501-505`) yet the entry is removed on `true`.

### 7.3 Shutdown race (2 s budget vs. verified timings)

Signal thread (`crates/openmouse-daemon/src/main.rs:625-642`): log →
send `ShutdownAndRestore` → `recv_timeout(2s)` → **unconditional**
`process::exit(0)`. It saves nothing and joins nothing. The worker is a
single thread; `ShutdownAndRestore` is handled inline only after the
current command returns (`engine.rs:295-412,332-337` — the handler does
only restore + `done_tx.send` + break; no queue drain exists).

[derived] Timing, wireless receiver-family device:

- Queued-write verification minimum sleeps: settle 800 ms +
  4 queries × 520 ms (DPI/polling/power/version first attempt) =
  **≥2.88 s**, plus compx's own 300 ms write settle, transport time,
  and battery drain (up to +1200 ms). This exceeds the 2 s SIGTERM
  budget even when every query succeeds first-try.
- Restore path minimum: `connect_and_read` sleeps alone ≥4×520 ms =
  2.08 s — also over budget before write settles are counted.

Outcomes by worker state at SIGTERM (each step cited above):

- **Mid queued write:** process exits inside busy-loop/settle/readback;
  inflight edit (already popped, `write_queue.rs:48`) and all pending
  edits are lost (memory-only queue, §6); if exit lands after a
  transport-acked write but before readback, hardware holds the new
  value unverified and no `WriteFinished` is guaranteed
  (`engine.rs:681-690,704,718`).
- **Idle, restore in flight:** exit can land inside `apply_values`
  after hardware writes but before `clear_restore`+persist →
  case 7.2.2 (stale journal replay next boot). Only the no-active-game /
  no-snapshot / no-tile-info short-circuits (`engine.rs:596-598,545`)
  reliably finish inside 2 s.
- **Mid-Refresh orphan apply:** same split — partial multi-value write
  possible, disk journal = last completed persist.
- The only durable state at exit is whatever the worker already
  persisted synchronously (restores/profiles/settings via atomic
  rename, `persistence.rs:29-31`); the signal path itself persists
  nothing.

**Versus the manual:** Bridge journals intended values before writing
and finishes restorations before further writes
(`Bridge:src/drivers/automation.rs:224-226,306-311`). Here there is no
shutdown drain and no time guarantee. **Different.**

## 8. Remaining Bridge rules (manual §§1–3, README) vs. this tree

### 8.1 USB-layer facts (manual §3)

- Descriptor constants (bcdUSB/bcdDevice/MaxPower/serial) and the
  four-interface endpoint table for `1d57:fa60` are **not encoded
  anywhere in `crates/`** (searches for the constants/table: zero hits;
  only a generic sysfs topology reader exists,
  `crates/openmouse-platform/src/usb_topology.rs:19-22`). This tree
  opens by VID:PID and descriptor-parsed lengths instead (§3).
- "Enumeration ≠ radio proof" has no code counterpart (searches for
  `radio|forwarding|link state`: zero hits). Closest behaviour: a
  device counts only after successful `connect_and_read`
  (`engine.rs:479-484`); failure text is "mouse asleep or out of range"
  (`compx.rs:610`).
- hidraw broadcast / no kernel arbitration (manual §3): no equivalent
  statement in code (searches: zero hits); behaviourally, §3.3's
  per-split reader threads plus §2's cross-process paths are the
  implementation facts.

### 8.2 System suspend/resume (Bridge `src/hid.rs`, `src/service.rs`)

Bridge: 2 s watcher steps, ≥15 s wall-clock gap = resume; forgets all
cached descriptions and bumps a generation (`Bridge:src/hid.rs:38-42,1900-1922`);
reopens each open device up to 8 attempts × 1 s (`:784-809`); ordinary
I/O errors starting `"could not "` trigger one re-enumerate+reopen+retry
(`:757-782`); battery polling resumes immediately on generation change
(`Bridge:src/service.rs:1575-1613`).

This tree: **Not present.** Workspace grep for
`RESUME|suspend|resume|wake|hibernate|generation` finds no system-suspend
handling (only the Rune waker, single-instance `try_wake`, and compx
mouse-wake comments). Handles are never reopened on any resume signal;
cached per-process groups persist (`lib.rs:264-265,347`) and
`hid_close` has no production callers (§3.3).

### 8.3 Device sleep/wake (mouse asleep)

Bridge: asleep mice rechecked every 60 s because "its receiver stays
plugged in, so the bus scan cannot tell" (`Bridge:src/service.rs:117-119`);
unanswered reads mark previously-read mice asleep, never-read mice left
alone, suppressed while hidraw is blocked (`:2190-2205`); asleep
retained only while its receiver is still detected (`:1589-1596`);
asleep fallbacks are not cached (`Bridge:src/hid.rs:1646-1651`).

This tree: compx relies on movement-wake retries (§4.2). No asleep set,
no 60 s recheck, no receiver-presence rule (grep `asleep` in `crates/`:
only compx strings at `compx.rs:472,542,610` and the `sleep_seconds`/
`deep_sleep` power fields). Each Refresh re-runs `connect_and_read` and
skips failures. **Not present.**

### 8.4 Battery reads

Bridge: status selection prefers an answer *with* a battery so
battery-less receiver interfaces never hide it, with a 4000 ms search
budget (`Bridge:native-hid/src/select-client.mjs:22-77`,
`Bridge:native-hid/README.md:59-61`); `read_through` records the sole
same-brand device a read went through (`Bridge:src/service.rs:2177-2188`);
readings older than 12 min are marked stale/last-known
(`Bridge:src/service.rs:121-122,960-975`), evicted at 24 h, capped at
64 entries; poll cadence 5 min, paused during a panel session.

This tree: compx drains battery input for up to 1200 ms with a 30 s
in-driver cache and returns the cached value on timeout with **no
age/stale flag** (`compx.rs:513-535`); readouts carry only
`battery_pct: Option<u8>` (`crates/openmouse-protocol/src/types.rs:93`).
No battery preference, no read-through identity, no stale marking
(greps `prefer.*battery|hasBattery`, `read_through`, battery-context
`stale`: zero hits). The 30 s cache also does not survive Refresh —
each Refresh builds a fresh driver (`engine.rs:470`). **Not present.**

### 8.5 Report padding

Bridge: send only on declaring collections, zero-padded to declared
size; read at declared size; undeclared report is an error
(`Bridge:native-hid/README.md:48-51`,
`Bridge:native-hid/src/hid-device-adapter.mjs:400-448`,
`Bridge:src/hid.rs:314-322,1106-1114`), with three documented
exceptions (fixed 91-byte and 2053-byte fallback buffers,
`Bridge:src/hid.rs:32-37,1075-1077`).

This tree: **Different** — transport sends payloads unchanged
(`lib.rs:144,205`), reads allocate at-least-declared buffers
(`lib.rs:145,174-175`), and non-declaring splits are skipped only for
the three table PIDs under the §3.4 conditions. Exact record sizes are
a compx-driver property (`report_len`, `compx.rs:84-93`), not a
transport guarantee.

### 8.6 Firmware-specific bans in Bridge, counterpart here

| Bridge rule (source) | This tree |
| --- | --- |
| Standard interfaces never opened by the native feature opener (`Bridge:src/hid.rs:1195-1213`) | **Opposite:** every enumerated split is opened and held (§3.2) |
| FIDO/security-key usage page `0xF1D0` never offered; security-key paths and receiver child nodes excluded (`Bridge:src/hid.rs:28-31,1602-1619`) | **Not present:** no usage-page blocklist (grep `FIDO\|0xF1D0\|security key`: zero hits); `hid_open` filters by VID:PID only (`lib.rs:266`) |
| Sibling-collection ban for one receiver family — opening siblings stops the config collection answering, so only it is opened (`Bridge:native-hid/README.md:77-80`) | **Not present:** no per-family single-collection mode (grep `0xff02\|Scyrox`: zero hits); readers spawn on every split (`lib.rs:299-306`) |
| macOS must open non-exclusively or the cursor stops (`Bridge:native-hid/src/hid-device-adapter.mjs:30-34`) | **Same:** `set_open_exclusive(false)` under `cfg(target_os="macos")` (`lib.rs:80-81,92-93`) |
| No input listener on feature-only paths (Windows handle give-up, `Bridge:native-hid/src/hid-device-adapter.mjs:367-373`) | **Not present:** reader spawned for every split without an input-declaration check (`lib.rs:299-316`) |
| No WinUSB/Zadig driver replacement for this family (`Bridge:native-hid/README.md:68-72`) | **Same in effect:** OS hidapi handles only (`lib.rs:78-82,282`); grep `WinUSB\|Zadig`: zero hits |
| Write-once per command at transport level (`Bridge:src/hid.rs:985-1005`) | **Partial:** `set_feature` returns on first successful split (`lib.rs:205-209`), but caller-layer retries (compx 8 attempts; core busy retries) re-send freely (§§4,6) |

### 8.7 Permissions

Bridge: `uaccess` rule scoped to USB devices with a mouse interface,
applied without replug, missing rule surfaced in UI/status
(`Bridge:README.md:351-365`). This tree: the Linux installer ships its
own `packaging/linux/99-openmouse.rules`, reloads rules and triggers
hidraw at install time (commands recorded in the system journal,
2026-12-06 22:48 IST); no in-app permission-repair path was found in
the UI code searched. **Different mechanism.**

## 9. Prioritized core risks (code-evidenced, ranked)

Ranked by likelihood of producing a dongle lockup, corrupted/silent
write state, or a race, based solely on the mechanisms cited above.
This is a ranking of code conditions, not a claim about any past
incident.

1. **No receiver pacing + queueable Refresh barrages.** Upstream
   measurements freeze the link at 0.4–0.5 s write gaps (manual §6);
   this tree's compx layer settles 300 ms per write and stages queries
   520 ms apart with up to 8 attempts (`compx.rs:414,459-486`), while
   §1 shows at least six independent senders can queue unlimited full
   Refreshes (each = ≥4 staged queries, worst case 48 stagings,
   `connect_and_read` `compx.rs:609-615` + retries `:612,614`) with
   zero dedup/throttle (negative greps §1.3). Conditions for <1 s
   receiver-write spacing are reachable by ordinary events (hotplug
   poll 3 s + game transitions + startup double Refresh).
2. **Cross-process dual ownership.** A bridged UI holds no instance
   token (§2.2); a mock/embedded UI therefore runs its own worker and
   `hid_open`/`connect_and_read` traffic concurrently with a live
   daemon, with per-process-only dedup (`lib.rs:256-265`) and no Linux
   exclusive open (`lib.rs:80-93`). Two independent staged-query
   state machines against one receiver pending-query slot
   (`compx.rs:469-486`) is the interleaving shape the manual's
   session gate exists to prevent.
3. **Unverified-success profile/restore applies.** `apply_values`
   returns `true` on readback error/mismatch/skip
   (`engine.rs:545-550`), and callers then clear+persist the restore
   journal (`:600-601,387-388`): hardware state and journal can
   diverge silently, including partial multi-value writes with no
   rollback (`:540-543`).
4. **Hard 2 s SIGTERM exit inside verified operations.** [derived]
   Minimum readback sleeps (≥2.88 s queued-write verify; ≥2.08 s
   restore readback) exceed the unconditional `exit(0)` budget
   (`daemon/main.rs:638-639`); queued edits are memory-only and lost
   (§6), and a restore cut between hardware write and journal persist
   replays a stale snapshot on next boot (§7.2 case 2).
5. **All-splits opening with narrow declaring-only protection.**
   Every interface is opened and held for the process lifetime
   (§§3.2–3.3); for `1d57:fa60` the non-declaring skip never fires, and
   if no split declares anything it fires for no VID:PID at all
   (`lib.rs:136,141`). First-`Ok` routing then pins by (report,len)
   soft cache, including recording echo/zero replies that return as
   success before being marked silent (`lib.rs:150-154`,
   `routing.rs:54-62`).
6. **Restore snapshot gaps.** No-tile `begin_game` applies a profile
   with no snapshot (§7.1); capture-time-missing keys are omitted yet
   the entry clears in full on `true` (§7.2 case 4); the journal is
   uncapped (§7.1).
7. **Unconditional per-split reader threads.** Spawned for every split
   including feature-only paths (`lib.rs:299-316`), never joined,
   reports consumed by nobody in production (`try_recv_report` zero
   callers), contending on per-split locks with synchronous transport
   reads. Handles are never closed in production (§3.3).
8. **No suspend/resume or asleep handling.** Cached groups/handles
   persist across system suspend with no reopen/forget (§8.2); device
   sleep is handled only by compx's movement-wake retry loop (§8.3).
9. **Battery state without staleness or preference.** Timeout returns
   cached values unflagged (`compx.rs:534`); no battery-preference
   selection or read-through identity (§8.4) — display correctness
   risk rather than link risk.

## 10. Method and negative-evidence index

Static reads/greps only; nothing was built or executed. Key negative
searches (zero hits unless stated): `throttle`, `coalesc`, `evdev`,
`/dev/input`, `flock|lockfile|pidfile|LOCK_EX|fs2|fd-lock`, `WinUSB|Zadig`,
`0xff02|Scyrox` (as a mode), `FIDO|0xF1D0`, `resize|pad` in
`openmouse-hid/src`, `bulk` in `crates/`, `RESUME|suspend|hibernate`
(system sense) in `crates/`, `prefer.*battery|hasBattery|read_through`
in `crates/`. Demand-side searches that *did* hit are cited inline at
each claim. Line numbers are from the tree as of 2026-12-06 and will
drift.
