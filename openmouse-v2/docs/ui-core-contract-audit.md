# UI ↔ Core ↔ Daemon contract audit (`openmouse-v2`)

Static audit of the exact types and state transitions between the Rune
UI (`crates/openmouse-ui`), the in-process/daemon engine worker
(`crates/openmouse-core`), the daemon RPC layer
(`crates/openmouse-daemon`, `crates/openmouse-core/src/rpc.rs`), and
disk persistence. No code was modified. Every claim cites `file:line`
(paths relative to `openmouse-v2/`). Verbatim Rust blocks are quoted
exactly as read.

---

## 1. Verbatim contract types

### 1.1 Core commands, events, tile state (`crates/openmouse-core/src/engine.rs`)

```rust
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TileState {
    Idle,
    Connecting,
    Connected(DeviceReadout),
    Failed(String),
}
```
(`engine.rs:63-69`; `readout()` returns `Some` only for `Connected`,
`:71-75`.)

```rust
#[derive(Debug, Clone)]
pub enum EngineCmd {
    Refresh { quiet: bool },
    Select { key: String },
    Write { key: String, control_id: String, value: Value, confirmed: bool },
    SaveSettings(crate::AppSettings),
    Rescan,
    ActiveGame(Option<String>),
    FocusActive(bool),
    ShutdownAndRestore(std::sync::mpsc::SyncSender<()>),
    SetProfile { game: String, device_key: String, profile: GameProfile },
    DeleteProfile { game: String, device_key: String },
    SetProfileOverride { game: String, device_key: String, overridden: bool },
    Shutdown,
    /// USB topology changed (sysfs enumeration may differ; emitted by the daemon/UI hotplug watcher).
    UsbTopologyChanged,
}
```
(`engine.rs:77-93`. There is no custom `Value` enum anywhere — all
values are `serde_json::Value`.)

```rust
#[derive(Debug, Clone)]
pub enum EngineEvent {
    Snapshot { tiles: Vec<(String, TileState)>, selected: Option<String> },
    Warning(PendingWarning),
    WriteFinished { key: String, control_id: String, ok: bool, message: String },
    Toast(String),
    ProfilesChanged(Profiles),
    OmarchyThemeChanged(Option<OmarchyThemeSeed>),
    ActiveGameChanged(Option<String>),
    PacketDiff { device_key: String, lines: Vec<String> },
    ConflictsChanged(Vec<String>),
    UsbTopologyChanged,
    DaemonDisconnected,
    LabSample { interval_ms: f64, switch_intervals: Vec<f64>, motion_counts: u32 },
}
```
(`engine.rs:95-109`.)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanOutcome { Queued, Rerouted }
```
(`engine.rs:111-112`.)

```rust
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StatusSnapshot {
    pub connected: bool,
    pub device_name: Option<String>,
    pub battery_pct: Option<u8>,
    pub charging: bool,
    pub dpi: Option<u32>,
    pub polling_hz: Option<u32>,
    pub active_game: Option<String>,
    pub low_battery_threshold: u8,
    pub event: Option<String>,
}

pub type SharedStatus = Arc<(StdMutex<StatusSnapshot>, Condvar)>;
```
(`engine.rs:19-32`.)

```rust
struct DeviceSession {
    driver: Box<dyn DeviceDriver>,
    transport: Option<GroupTransport>,
}

pub struct DeviceWorker {
    pub cmd_tx: Sender<EngineCmd>,
    pub event_rx: std::sync::Arc<std::sync::Mutex<Receiver<EngineEvent>>>,
    pub status: SharedStatus,
    handle: Option<std::thread::JoinHandle<()>>,
}
```
(`engine.rs:261-271`.)

Engine state (`engine.rs:114-130`, abridged to contract fields):
`tiles: BTreeMap<String, TileState>` (`:115`), `selected_key` (`:116`),
`queue: WriteQueue` (`:118`), `profiles: Profiles` (`:119`),
`active_game: Option<String>` (`:121`), `restores` (`:122`),
`last_device_id: Option<String>` (`:126`, "preferred on
startup/reconnect").

### 1.2 Protocol types (`crates/openmouse-protocol/src/types.rs`)

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceReadout {
    pub key: DeviceKey, pub name: String, pub brand: String, pub driver: String,
    pub is_keyboard: bool, pub battery_pct: Option<u8>, pub is_charging: Option<bool>,
    pub values_verified: bool, pub controls: Vec<ControlSpec>, pub tabs: Vec<String>,
    pub values: BTreeMap<String, Value>, pub written: BTreeMap<String, Value>,
}
```
(`types.rs:90-96`. No timestamp/age field exists.)

```rust
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlSpec {
    pub id: String, pub label: String, pub tab: String, pub kind: ControlKind,
    pub current: Value, pub options: Vec<ChoiceOption>,
    pub min: Option<f64>, pub max: Option<f64>, pub step: Option<f64>,
    pub stepped_values: Vec<f64>, pub unit: Option<String>, pub write_only: bool,
}
```
(`types.rs:44-50`; constructors `:52-88`. `ControlKind` at `:20-31`:
`Choice, Toggle, Number, Stepped, Info, Text, Button, OpenImage,
DpiStages{stages,active,min,max,step}`.)

```rust
#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("device busy: {0}")] Busy(String),
    #[error("device disconnected or not open: {0}")] Disconnected(String),
    #[error("timeout: {0}")] Timeout(String),
    #[error("unsupported: {0}")] Unsupported(String),
    #[error("transport error: {0}")] Transport(String),
    #[error("protocol parse/state error: {0}")] Protocol(String),
}
```
(`types.rs:117-125`.)

There is **no `WriteStatus` enum**. Write outcomes are stringly-typed:
`WriteFinished{ok:bool, message:String}` (`engine.rs:99`), plus string
literals `"UnverifiedReadback: …"` (`engine.rs:619`), `"read-back
mismatch"` (`engine.rs:621`), `"UnverifiedDevice: …"` (`engine.rs:653`),
mapped for display by `write_safety::problem()` (`write_safety.rs:67-83`).

```rust
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PendingWarning {
    pub key: String,
    pub control_id: String,
    pub value: Value,
    pub message: String,
}
```
(`crates/openmouse-core/src/write_safety.rs:5-11`.)

### 1.3 Daemon RPC wire types (`crates/openmouse-core/src/rpc.rs`)

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RpcRequest {
    Ping,
    ListDevices,
    GetState,
    Write { device_key: String, control_id: String, value: serde_json::Value, #[serde(default)] confirmed: bool },
    WriteBatch { device_key: String, edits: Vec<(String, serde_json::Value)>, #[serde(default)] confirmed: bool },
    Rescan,
    ApplyProfile { game: String },
    SetOverride { device_key: String, game: Option<String> },
    SaveSettings { settings: crate::settings::AppSettings },
    Subscribe,
    Sniff { device_key: String },
    Select { device_key: String },
    SetProfile { game: String, device_key: String, profile: crate::profiles::GameProfile },
    DeleteProfile { game: String, device_key: String },
    SetProfileOverride { game: String, device_key: String, overridden: bool },
    ReleaseProfile,
}
```
(`rpc.rs:6-25`.)

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum RpcEvent {
    Pong,
    Ok,
    Devices { devices: Vec<DeviceSummary> },
    State { snapshot: StatusSnapshot },
    Snapshot { tiles: Vec<(String, TileState)> },
    Warning { warning: PendingWarning },
    WriteResult { status: String, #[serde(default, skip_serializing_if = "Option::is_none")] message: Option<String> },
    WriteFinished { key: String, control_id: String, ok: bool, message: String },
    Toast { message: String },
    ProfilesChanged { profiles: Profiles },
    OmarchyThemeChanged { seed: Option<OmarchyThemeSeed> },
    ActiveGameChanged { game: Option<String> },
    Error { message: String },
    PacketDiff { device_key: String, lines: Vec<String> },
    LabSample { interval_ms: f64, switch_intervals: Vec<f64>, motion_counts: u32 },
    UsbTopologyChanged,
}
```
(`rpc.rs:54-73`. Note `Snapshot` carries **no `selected`** — the
daemon drops it, `crates/openmouse-daemon/src/main.rs:497-503`.)

Wire facts: newline-delimited JSON over an `interprocess` local socket;
no length prefix, no version field, no `deny_unknown_fields` (greps:
zero hits); daemon read cap 8192 bytes/line
(`crates/openmouse-daemon/src/main.rs:22,81-103`); unknown `op` parse
error → `RpcEvent::Error` reply (`main.rs:368-372`); **no `RpcResponse`
type exists** (grep: zero hits) — replies reuse `RpcEvent`, and
`WriteResult` is hand-built JSON (`daemon/main.rs:149-155`).

### 1.4 Persistence types (`crates/openmouse-core/src/`)

```rust
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    #[serde(default)]
    pub auto_apply: bool,
}
```
(`profiles.rs:6-12`.)

```rust
pub type ProfileStore = BTreeMap<String, BTreeMap<String, GameProfile>>;
```
(`profiles.rs:30` — this map alone is `profiles.json`, `:230-232`.)

```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profiles {
    #[serde(default)]
    pub store: ProfileStore,
    #[serde(skip)]
    pub inflight: HashSet<String>,
    #[serde(skip)]
    pub overrides: HashSet<String>,
}
```
(`profiles.rs:32-40` — `inflight`/`overrides` are **not persisted**.)

```rust
pub type Restores = BTreeMap<String, GameProfile>;
```
(`profiles.rs:234`; key `"{game}|{device_key}"`, `:262-264`.)

`AppSettings` verbatim (`settings.rs:4-44`):

```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_opacity", alias = "window_opacity", deserialize_with = "de_u8_lenient")]
    pub opacity: u8,
    #[serde(default = "default_blur", alias = "panel_blur", deserialize_with = "de_u8_lenient")]
    pub blur: u8,
    #[serde(default = "default_20")]
    pub low_battery_threshold: u8,
    #[serde(default, alias = "launch_on_startup")]
    pub autostart: bool,
    #[serde(default = "default_true")]
    pub always_alert_conflicts: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marketplace_session: Option<String>,
    /// Last-used device key (persisted on Select; preferred on startup/reconnect).
    #[serde(default, skip_serializing_if = "Option::is_none", alias = "last_device")]
    pub last_device_id: Option<String>,
    #[serde(default = "default_true")]
    pub sync_omarchy_theme: bool,
    /// Theme source override: `Some(true)` forces dark, `Some(false)` forces light,
    /// `None` follows the system. Only consulted when no Omarchy seed is active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme_force_dark: Option<bool>,
    /// Text rasterisation mode (`windfoil` / `windfoil-chromium` / `windfoil-rgb`),
    /// applied at launch and live via `Tx::set_font_smoothing`.
    #[serde(default = "default_font_smoothing")]
    pub font_smoothing: String,
    #[serde(default = "default_true")]
    pub compact_density: bool,
    #[serde(default, alias = "instant_apply")]
    pub apply_instantly: bool,
    #[serde(default = "default_true")]
    pub focus_switching: bool,
    #[serde(default)]
    pub reduce_motion: bool,
    #[serde(default = "default_true")]
    pub battery_saver_polling: bool,
    #[serde(default = "default_25")]
    pub battery_saver_threshold: u8,
}
```
(Default impl `settings.rs:46-55` — note `apply_instantly: false`;
clamp ranges `:58-63` applied on load/save.)

Atomic persistence helpers, verbatim (`persistence.rs:17-46`):

```rust
pub fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
        }
    }
    let part = part_path(path);
    let attempt = (|| -> Result<(), String> {
        let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
        let mut f = fs::File::create(&part).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.write_all(b"\n").map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        drop(f);
        fs::rename(&part, path).map_err(|e| e.to_string())
    })();
    if attempt.is_err() { let _ = fs::remove_file(&part); }
    attempt
}

pub fn read_json_quarantine<T: DeserializeOwned + Default>(path: &Path) -> T {
    let text = match fs::read_to_string(path) { Ok(t) => t, Err(_) => return T::default() };
    match serde_json::from_str::<T>(&text) {
        Ok(v) => v,
        Err(_) => {
            let _ = fs::rename(path, bad_path(path));
            T::default()
        }
    }
}
```
(No parent-dir fsync; corrupt files are renamed to `<path>.bad` silently.)

### 1.5 UI state struct (key fields; full definition `crates/openmouse-ui/src/state.rs:123-189`)

Contract-relevant fields verbatim:

```rust
pub struct AppState {
    pub tiles: Vec<(String, TileState)>,
    pub selected_key: Option<String>,
    pub active_nav: Nav,
    pub active_tab: String,
    pub pending_warning: Option<PendingWarning>,
    pub toasts: Vec<String>,
    pub cmd_tx: Option<std::sync::mpsc::Sender<EngineCmd>>,
    pub event_rx: Option<Arc<Mutex<Receiver<EngineEvent>>>>,
    pub event_queue: Arc<Mutex<VecDeque<EngineEvent>>>,
    // … (palette, hover, lab, usb-map fields omitted) …
    pub active_game: Option<String>,
    pub staged_writes: Vec<(String, String, Value)>,
    pub staged_inflight: Vec<(String, String, Value)>,
    pub settings: AppSettings,
    pub profiles: Profiles,
    pub sidebar_pane: PaneState,
    pub conflicting_apps: Vec<String>,
    pub conflict_dismissed: bool,
}
```
There is **no `writing`/`busy`/`syncing` field** anywhere in
`AppState` (`state.rs:123-189`). Defaults in `AppState::new()`
(`state.rs:196-271`): `tiles: Vec::new()` (`:199`), `selected_key: None`
(`:200`), `profiles: Profiles::default()` — empty (`:246`),
`settings: load_settings()` (`:245`), staged vecs empty (`:222-223`).
Mock env is the only path that seeds tiles synchronously (`:261-269`).

## 2. Core push model

- **Full snapshots only; no delta type exists.** `EngineEvent::Snapshot`
  clones every tile (`engine.rs:141-143,434-436`); `StatusSnapshot` is
  derived from the selected tile only (`engine.rs:41-62`).
- **No coalescing in core:** `publish_status` overwrites
  unconditionally and notifies (`engine.rs:34-39`); `send_snapshot`
  does no comparison (`:434-436`). Greps in core for
  `throttl|coalesc|debounc|last_sent|prev_snapshot`: zero hits.
- **Channels:** unbounded std mpsc for commands and events
  (`engine.rs:283-284`); no `sync_channel`/`broadcast` in core (zero
  hits). The `Condvar` in `SharedStatus` is notified (`:38`) but
  **never waited on** anywhere in the workspace (zero hits).
- **Per-command emission** (worker loop `engine.rs:295-412`): startup =
  `ProfilesChanged` (`:292`) + default status publish (`:294`), **no
  initial Snapshot**. Refresh = publish + Snapshot +
  `ProfilesChanged` (unconditional) (`:392-394`). Write: `Warning` only
  on plan error (`:398`); Rerouted = `ProfilesChanged` + Snapshot, **no
  `WriteFinished`, no publish** (`:399-403`); Queued = execute +
  publish + Snapshot (`:404-408`).
- **Daemon side:** forwards every mapped `EngineEvent` to all RPC
  subscribers unconditionally (`daemon/main.rs:483-548`); per-client
  writers use cap-64 `sync_channel` with `try_send`+retain-drop —
  a slow/full subscriber is **silently removed** (`daemon/main.rs:24,36-43`).
  Legacy bare-snapshot subscribers are the only deduped path
  (`daemon/main.rs:540-544`). `GetState`/`ListDevices` answer from
  caches (`shared.0`, `hub.tiles`) without touching the engine
  (`daemon/main.rs:201-208`).
- **Tile lifecycle:** `Idle`/`Connecting` are never constructed
  (declarations only, `engine.rs:65-66`); `Failed` is unreachable in
  production (`apply_failure` `engine.rs:173-184` has zero production
  callers — definition + tests only). Quiet refresh retains a missing
  `Connected` tile **stale, verbatim** (`engine.rs:146-149`); full
  refresh prunes all missing tiles (`:150-153`).

## 3. Daemon RPC and the UI bridge

### 3.1 Daemon request map (`daemon/main.rs:189-343`, condensed)

| Request | Behaviour |
| --- | --- |
| `Ping` / `ListDevices` / `GetState` | direct reply from caches (`:198-208`) |
| `Rescan` | `EngineCmd::Rescan` → `Ok` (`:266-269`) |
| `Write` | unverified gate → warning gate → `EngineCmd::Write` → `write_result "written"` / `Error` (`:209-227`) |
| `WriteBatch` | same gates (first warning only), then one `EngineCmd::Write` per edit in order, break on first send failure, **earlier sends not rolled back** (`:228-265`) |
| `ApplyProfile`/`ReleaseProfile` | `ActiveGame(Some/None)` → `Ok` (`:270-273,323-326`) |
| `Subscribe` | register writer, reply with direct `State` snapshot (not `Ok`) (`:327-334`) |
| `Sniff` | register sniff client → `Ok` (`:335-341`) |
| `Select/SaveSettings/SetProfile/DeleteProfile/SetProfileOverride/SetOverride` | forwarded / expanded → `Ok` (`:274-322`) |

`Write` pre-checks (daemon-side, duplicating core gates): unverified
device/readout → `Error`, **no engine send** (`daemon/main.rs:172-187,210-213`,
bypass only `OPENMOUSE_ALLOW_UNVERIFIED=1` at `:173`); warning →
broadcast `Warning` + direct `warning_required`, return (`:214-221`).

Legacy bare-text lines (`show`/`status`/`subscribe`) exist on the
daemon socket (`daemon/main.rs:374-394`, only the integration test
sends them) and on the separate single-instance socket
(`crates/openmouse-platform/src/single_instance.rs:126-156`, used by
`status` CLI paths). Neither UI bridge nor CLI sends bare text to the
daemon socket.

### 3.2 Bridge translation (`crates/openmouse-ui/src/client.rs`)

`cmd_to_rpc` (`:92-125`): Refresh/Rescan→`Rescan` (**quiet flag
dropped**), Write→`Write` (never `WriteBatch`), Select/SaveSettings/
SetProfile/DeleteProfile/SetProfileOverride 1:1, ActiveGame→
Apply/Release. **Dropped (consumed, discarded):** `FocusActive`,
`ShutdownAndRestore`, `UsbTopologyChanged` (`:123`); `Shutdown` breaks
the writer (`:195-197`).

`event_to_engine` (`:127-148`): Snapshot→Snapshot with
`selected: None` (`:129`), Warning/WriteFinished/Toast/ProfilesChanged/
OmarchyThemeChanged/ActiveGameChanged/PacketDiff/LabSample/
UsbTopologyChanged 1:1, `Error{message}`→`Toast(message)` (lossy,
`:145`), and **`Pong|Ok|WriteResult|Devices|State → None` (dropped)**
(`:146`).

Reconnect (`spawn_bridge`, `:158-268`): loop-top writes `GetState` then
`Subscribe` (`:173-176`) — but both daemon replies are `RpcEvent::State`,
which maps to `None`, so **the initial sync is discarded**; first real
tiles arrive only via a later broadcast `Snapshot`. On disconnect:
reader breaks, writer joined, `DaemonDisconnected` pushed
(`:239-246`), backoff 500/1000/2000/5000 ms (`:83-90,248-263`).
Commands queued in the shared channel during disconnect flush FIFO on
reconnect (`:163-164,184-213`); a command whose write fails is lost
without requeue (`:198-204`). **Code-as-written hazard:** at loop top
`stream.as_ref().expect("stream present at loop top")` (`:172`) runs
after `stream.take()` (`:218`) on the previous iteration; the
double-failure `continue` path (`:256-260`) reaches the top with
`stream == None`.

## 4. Edit lifecycle (UI)

### 4.1 Entry points and commit semantics

All controls funnel through `send()` → `send_write(…, confirmed:false)`
(`crates/openmouse-ui/src/view/control.rs:24-26`,
`state.rs:322-329`):

```rust
pub fn send_write(&mut self, key: &str, control_id: &str, value: Value, confirmed: bool) {
    if !confirmed && !self.settings.apply_instantly {
        self.staged_writes.retain(|(k, c, _)| !(k == key && c == control_id));
        self.staged_writes.push((key.to_string(), control_id.to_string(), value));
        return;
    }
    self.send(EngineCmd::Write { key: key.into(), control_id: control_id.into(), value, confirmed });
}
```
(`state.rs:322-329`, verbatim.)

| Control | Fires |
| --- | --- |
| DPI stage drag nodes | **per drag event** (`view/dpi_curve.rs:188-195`), no release flag |
| DPI active stage (pills/right-click/palette) | per click (`dpi_curve.rs:185-187,234-236`, `state.rs:485-489`) |
| Choice/Select/Toggle/Stepped presets (polling etc.) | per pick/click (`view/control.rs:65-101,104-122,162-168`) |
| Generic Number/Stepped sliders (incl. `sleep_seconds` 30–1800 step 30, `engines/compx.rs:661`) | **on release only** — `finished` gate (`view/control.rs:139-144`) |
| Settings sliders | on release → `SaveSettings` (`view/settings.rs:23-27`) |

### 4.2 Staging, apply, confirm

- Default (`apply_instantly=false`, `settings.rs:51`): edits accumulate
  in `staged_writes` (per-control replace via retain, `state.rs:324`);
  sticky footer shows old→new diffs (`view/overlays.rs:157-200`).
- Apply (`apply_staged`, `state.rs:338-352`): **any** warning over the
  batch blocks the whole batch (nothing sent); otherwise
  `staged_inflight = staged.clone()` and each edit is sent as
  `Write{confirmed:false}`.
- Confirm dialog (`confirm_pending`, `state.rs:531-539`): discards the
  warning object (`let _ = w;`) and sends the **current**
  `staged_writes` with `confirmed:true`. In instant mode
  `staged_writes` is empty, so confirming a daemon-raised warning
  dialog **silently drops the edit**.
- Instant mode: every callback sends immediately. No timer debounce or
  coalescing exists in `ui/src` (greps `throttle|pending_edit|Timer|
  coalesce|optimistic`: zero hits; `debounce` hits are the device
  control id and Lab labels only).

### 4.3 Optimism, pending UI, failure rendering

- **Optimistic updates: none.** `send_write` never mutates `tiles`;
  views render from the last Snapshot (`view/dpi_curve.rs:100-103`,
  `view/control.rs:148`). Tile values change only when a `Snapshot`
  event is processed (`state.rs:656-657`).
- **Pending/syncing UI: none.** No spinner/busy/syncing strings or
  fields in `ui/src` (zero hits; `writing` = one comment,
  `dpi_curve.rs:242`); `staged_inflight` is assigned (`state.rs:348,535`)
  but **read by no view** (footer checks only `staged_writes`,
  `view/overlays.rs:158`). Controls are never disabled during writes.
- **Failure:** `WriteFinished{ok:false}` re-stages the edit (staged
  mode only) and toasts `"{control_id}: {message}"`
  (`state.rs:695-704`) — visually identical to success (same pill, no
  error styling/dismiss/expiry; newest 3 of max-5 retained,
  `view/overlays.rs:137-155`, `state.rs:720`).
- **Unverified/mismatch:** zero hits for
  `Unverified|mismatch|readback|read-back` in `ui/src`; engine strings
  (`UnverifiedReadback…`, `read-back mismatch`, `UnverifiedDevice…` —
  `engine.rs:619-622,653`, mapped by `problem()` in
  `write_safety.rs:67-83`) arrive only as toast text. On readback
  failure the engine does **not** insert the fresh tile
  (`engine.rs:724-727`) yet still emits a Snapshot of the old tile
  (`:407`) — hardware already written, UI shows old values until a
  later Refresh.
- **Rerouted writes emit no `WriteFinished`** (ProfilesChanged +
  Snapshot only, `engine.rs:399-403`) — no per-edit acknowledgement.

## 5. State-transition traces

### (a) Cold boot

1. Worker spawn loads settings `last_device_id` only (`engine.rs:290`),
   restores (`:291`), emits `ProfilesChanged` (`:292`), default status
   (`:294`). Tiles empty.
2. UI `AppState::new`: tiles empty, profiles empty (`state.rs:199-200,246`);
   settings + theme seed loaded (`:245,209-211`).
3. Startup `Refresh{quiet:false}` sent before the window
   (`ui/main.rs:187`). Embedded: worker `collect_readouts` →
   `Snapshot` → UI tiles (selection falls back to first Connected,
   `state.rs:658-666`). Bridged: Refresh → RPC Rescan → daemon Refresh
   → broadcast Snapshot → UI tiles; the `GetState`/`Subscribe` initial
   `State` replies are dropped (`client.rs:146`, §3.2), and engine
   `selected` is dropped on the wire (`daemon/main.rs:497-503`).
4. Until the first Snapshot the UI renders the **same** empty state as
   a genuine no-device launch: rail "No devices"/"Offline"
   (`view/shell.rs:179-197`), main pane "No supported devices detected"
   (`view/device.rs:80-82`). Loading and no-device are indistinguishable
   (greps `loading|skeleton`: zero hits in `ui/src/view`).

### (b) Single setting edit (staged default)

1. Widget → `send_write(…, false)` → `staged_writes` only (`state.rs:323-326`).
2. Footer Apply (`view/overlays.rs:166-170`) / Ctrl+Enter (`app.rs:46-51`)
   → `apply_staged` preflight: any `warning_for` hit (UI-local, from
   current tile) blocks the batch into `pending_warning` (`state.rs:341-346`).
3. Dialog Confirm → `confirm_pending` resends the whole staged list
   with `confirmed:true` (`state.rs:534-538`); Cancel/Esc clears
   (`view/overlays.rs:8-37`, `app.rs:59-62`).
4. Per edit: daemon pre-checks (§3.1) → engine `plan_write`
   (reroute/warning/queue, `engine.rs:234-248`) → `execute_next_write`
   (verified gate → write+buses → 800 ms settle → full readback)
   → `WriteFinished` → Snapshot → UI `poll_events` drains in order:
   toast/re-stage first, tile replacement second (`state.rs:642-670`).

Instant mode replaces steps 1–3 with an immediate `EngineCmd::Write`
per callback (no staging, no footer).

### (c) Rapid multi-setting edit

- Staged: same-control edits replace in place; different controls
  accumulate in arrival order; nothing leaves the UI until Apply.
  [derived] time: each applied edit then costs one serialized
  write+settle+readback on the worker (readback minimum sleeps
  800 ms + 4×520 ms on the wireless family, §6 of the comparison doc).
- Instant: each callback (incl. **every DPI drag tick**,
  `dpi_curve.rs:188-195`) becomes an `EngineCmd::Write` and serializes
  through the channel/bridge with no UI coalescing. Core
  `WriteQueue` dedups only *pending* duplicates (`write_queue.rs:41-42`)
  — rarely accumulated because the worker executes synchronously per
  command (`engine.rs:404-405`) — and `finish(false)` drops all
  pending non-rescue edits (`write_queue.rs:52-59`).
- Second Apply overwrites `staged_inflight` wholesale
  (`state.rs:348,535`); warned edits in a batch never produce
  `WriteFinished`, orphaning their inflight entries (§4.3).

### (d) Write failure / mismatch

1. Busy exhausted (11 attempts × 500 ms, `engine.rs:702-717`) →
   `problem()` string (busy branch `write_safety.rs:75-76`) →
   `WriteFinished{ok:false}` → UI toast + re-stage (staged mode).
2. Readback error/mismatch: hardware write already succeeded;
   `check_readback` fails (`engine.rs:619-622`) → `finish(false)` →
   same toast path; tile not updated (old Snapshot follows); UI and
   device disagree until next Refresh. Mismatch detection itself skips
   unverified readouts, write-only controls, and Logitech polling
   (`write_queue.rs:66-77`), so those mismatches are invisible.
3. Unverified gate: device/readout unverified → daemon rejects before
   the engine (`daemon/main.rs:172-187`) or core gate finishes false
   (`engine.rs:647-656`) — rendered as a generic toast.
4. Rerouted (active-game override): **no `WriteFinished` at all** —
   `ProfilesChanged` + Snapshot only (`engine.rs:399-403`).

### (e) Device sleep / disconnect

- **Device asleep:** staged queries retry (compx §4.2 of comparison
  doc); persistent failure → `connect_and_read` error logged +
  device skipped (`engine.rs:479-488`). Full refresh prunes the tile;
  quiet refresh **retains the stale Connected tile indefinitely**
  (`engine.rs:146-149`). No asleep state exists in any enum
  (`TileState` has no such variant; `asleep` grep in `ui/src`: zero hits).
- **Dongle unplugged:** poll hotplug (3 s + 700 ms stability) queues a
  quiet Refresh; same retain/prune behaviour as above. udev topology
  events alone (`UsbTopologyChanged`) trigger no HID work
  (`engine.rs:299-301`).
- **Daemon disconnect (bridged UI):** reader break → writer joined →
  `EngineEvent::DaemonDisconnected` queued (`client.rs:239-246`);
  command channel persists across reconnects (§3.2).

## 6. Startup/empty/asleep/permission/battery/profile states

| Situation | UI representation (evidence) |
| --- | --- |
| Pre-Snapshot / loading | Identical to no-device empty state (`view/shell.rs:179-197`, `view/device.rs:80-82`); no skeleton/spinner exists |
| No devices | Same empty state, static hint "Plug in a mouse or check udev permissions" (`view/mod.rs:216-234`) |
| Device asleep / out of range | No state: device absent from tiles (full refresh) or stale Connected tile (quiet refresh); core string is log-only (`engines/compx.rs:610`) |
| hidraw permission denied | **Collapses to the same empty state.** Per-path open errors are discarded (`openmouse-hid/src/lib.rs:282`), engine logs + skips (`engine.rs:471-476`); no tile/event/toast distinguishes it. Only surface is the static udev hint above |
| `TileState::Failed` | Rendering exists (verbatim message, danger dot, `view/shell.rs:27,45,57`) but is **unreachable in production** (`apply_failure` zero prod callers) |
| Battery | `None` renders "Wired" everywhere (`view/mod.rs:162`, `view/shell.rs:55`, `view/bento.rs:83-111`); no age/stale field (`types.rs:91-96`; greps `stale|battery_at|updated_at`: zero hits in `ui/src`); quiet-refresh retention can keep values stale indefinitely |
| Active game / restore | `active_game` ribbon/pills only (`view/shell.rs:280-287`, `view/bento.rs:30-63`); **restore-pending has no UI representation at all** (no field; `restore` grep in `ui/src` = RPC-drop mapping + a demo string) |

## 7. Persistence inventory

Common base: `config_base_dir()` = `$XDG_CONFIG_HOME` if non-empty
else `$HOME/.config` (`settings.rs:90-96`). All JSON stores are
pretty-printed via `write_json_atomic` (§1.4); corrupt files are
renamed to `<path>.bad` silently (`persistence.rs:41-44`), missing =
default.

| File | Read | Written by | Schema / notes |
| --- | --- | --- | --- |
| `openmouse/settings.json` | worker startup (`engine.rs:290`), Select handler (`:367`), UI new (`state.rs:245`) | SaveSettings cmd (`engine.rs:338-345`), Select (`:367-371`) | `AppSettings` (§1.4); clamped load+save (`settings.rs:58-63,107-114`); override `OPENMOUSE_SETTINGS_FILE` (`settings.rs:99-101`) |
| `openmouse/profiles.json` | `Profiles::loaded()` at `Engine::new` (`profiles.rs:56-58,183-190`) | Set/DeleteProfile, legacy adoption, rerouted writes (`engine.rs:348-402`) | bare `ProfileStore` map (§1.4); override `OPENMOUSE_PROFILES_FILE` (`profiles.rs:112-114`); valid-JSON-non-object → empty, *not* quarantined (`:154,192-196`) |
| `openmouse/game-profiles.json` (legacy) | only if v2 missing (`profiles.rs:187-188,208-228`) | migrated copy written to v2 path, original renamed `game-profiles.json.v1.bak` (`:216-219`) | v1 typed/flat shapes converted by `convert_profile`/`parse_store` (`:122-181`) |
| `openmouse/game-restores.json` | worker startup (`engine.rs:291`) | begin-game (`engine.rs:309`), orphan apply (`:388`), restore success (`:601`) | `Restores` map (§1.4); override `OPENMOUSE_RESTORES_FILE` (`profiles.rs:241-243`); **uncapped** |
| `openmouse/settings.json.bad` etc. | — | quarantine rename on parse failure (`persistence.rs:42`, `profiles.rs:198-203`) | silent; no log line |
| `<state>/openmouse/app.log` (+`.old.log`) | size metadata only | `log_line` appends, deduped consecutive repeats buffered until next distinct line/flush (`logging.rs:182-213`); rotate at 1 MiB (`:9,177-184`) | dir: `OPENMOUSE_LOG_DIR` else `$XDG_STATE_HOME/openmouse` else `$HOME/.local/state/openmouse` (`logging.rs:254-261`) |
| `crash-<millis>.txt`, `.seen.txt` | dir listing for prune | panic hook + crash writer (`logging.rs:220-242,273-285`); keep newest 10 (`:10,237-240`); `.seen.txt` never pruned | direct non-atomic writes |
| `openmouse/custom-games.json` | once at watcher-thread start (`install_scan.rs:135-143`, via `scan_all`), **not per poll** | **no production writer** (test fixture only) | `Vec<CustomGame{name,path,exe}>` (`install_scan.rs:14-21`); path built from `$HOME` directly, not `config_base_dir` (`daemon/main.rs:561-565`, `ui/main.rs:230-234`) |
| `openmouse/devices/*.toml` | `CompxEngine::default` via `specs_with_overrides` (`spec.rs:204-216`, `compx.rs:411`) | **no production writer** | `DeviceSpec{name,brand,vid,pids,family,dpi_min/max/step,max_stages,polling_rates,has_battery,write_verified,quirks}` (`spec.rs:13-30`); dir `$XDG_CONFIG_HOME/openmouse/devices` else `$HOME/.config/...` (`spec.rs:191-202`) |
| `openmouse/profiles-export/<game>.toml` | — | on-demand UI export only, non-atomic (`view/mod.rs:344-352`) | `[profile] auto_apply`, `[overrides]` |
| autostart entry (`~/.config/autostart/openmouse.desktop` / LaunchAgent / HKCU Run) | existence check (`autostart.rs:108-118`) | UI settings toggle (`state.rs:549-559`), non-atomic `fs::write` (`autostart.rs:56-82`) | ignores `XDG_CONFIG_HOME` |
| runtime sockets/files | — | `instance.lock` (empty token), `instance.sock`, `openmouse-daemon.sock` under `$XDG_RUNTIME_DIR/openmouse` else temp (`single_instance.rs:236-241`, `daemon/main.rs:644-657`) | §2 of comparison doc for lifecycle |

**No tile/readout disk cache exists** (greps
`save_tiles|persist_tiles|tile_cache|tiles.json|last-known`: zero hits).
The only device-selection state surviving restart is
`AppSettings.last_device_id`, written only by the core Select handler
(`engine.rs:363-371`; no UI-direct write), read at worker startup
(`engine.rs:290`) and applied in `Engine::refresh` **only if that
device is Connected** (`engine.rs:164-171`). In bridged mode the UI
loses engine `selected` on the wire (`daemon/main.rs:497-503`) and
falls back to first-Connected (`state.rs:656-666`).

Load-at-startup summary: worker loads profiles (with migration side
effects), restores, and `last_device_id` only — other engine fields
stay at `Engine::new` defaults (`engine.rs:134-139`) until a
`SaveSettings` command arrives. UI loads settings + theme seed only;
its `profiles` start empty and fill via `ProfilesChanged` events
(initial emit at `engine.rs:292`, re-emitted unconditionally on every
Refresh at `:394`).

## 8. Contract gaps blocking the hardening/UX goals

For: **optimistic batching**, **debounced batching**, **cached boot**,
**explicit sleep states**, **in-app permission surfacing**. Each gap is
a verified code fact above.

1. **No optimistic seam.** Tiles mutate only on `Snapshot`
   (`state.rs:656-657`); `WriteFinished` carries no value/readout
   (`engine.rs:99`); views derive everything from tiles. `staged_inflight`
   exists but is read by no view. Optimistic edits need either a new
   overlay map in UI state or a value-carrying event that does not
   exist today.
2. **No per-edit lifecycle correlation.** No writing/pending field,
   no request IDs anywhere in `EngineCmd`/`RpcRequest` (quoted §1);
   terminal signal is `WriteFinished{key,control_id,ok,message}` only.
   Rerouted writes emit **none** (`engine.rs:399-403`); warned writes
   emit `Warning` instead. Debounced batching cannot tell "queued /
   in-flight / done" per edit from existing events.
3. **Confirm path discards identity.** `confirm_pending` throws the
   warning away and resends the *current* staged list
   (`state.rs:531-539`); in instant mode that list is empty and the
   edit vanishes. Any batching redesign must carry the warned edit
   itself.
4. **`WriteBatch` exists but is unreachable from the UI.** Daemon
   implements it with first-warning-only and partial-send semantics
   (`daemon/main.rs:228-265`); the bridge never emits it
   (`client.rs:96-101`). Batching at the RPC layer is a dead seam.
5. **No coalescing anywhere on the edit path.** Instant-mode DPI drag
   fires per drag event (`dpi_curve.rs:188-195`); the bridge forwards
   one RPC per command (`client.rs:193-206`); the engine executes
   synchronously per command and Refreshes are undeduplicated
   (§2). Debounce would be entirely new machinery.
6. **Cached boot is blocked at three seams:** (a) no tile/readout disk
   cache (§7); (b) the initial `State` sync reply is dropped
   (`client.rs:146`) and `selected` is dropped on the wire
   (`daemon/main.rs:497-503`), so a reconnecting UI cannot even adopt
   engine selection — it falls back to first Connected
   (`state.rs:658-666`); (c) UI profiles start empty and depend on a
   `ProfilesChanged` broadcast (`state.rs:246`, `engine.rs:292,394`).
7. **Sleep/asleep has no representation.** `TileState` lacks an asleep
   variant (`engine.rs:64-69`); `Failed` is prod-unreachable;
   asleep = absent tile (full refresh) or indefinitely stale Connected
   tile (quiet refresh, `engine.rs:146-149`); `DeviceReadout` has no
   timestamp (`types.rs:91-96`), so "stale since when" is inexpressible.
   Explicit sleep states require new enum variants + a core producer.
8. **Permission errors are log-only.** `hid_open` discards per-path
   errors (`openmouse-hid/src/lib.rs:282`), engine logs and skips
   (`engine.rs:471-476`); the UI empty state is identical for
   unplugged/asleep/denied (§6). No `blockedDevices`-style field exists
   in `StatusSnapshot`/`GetState` (quoted §1.1/§1.3) to surface it.
9. **Battery conflation.** `battery_pct: None` renders "Wired"
   (`view/mod.rs:162` et al.); no age/staleness anywhere (§6).
10. **Stringly-typed outcomes.** Busy/unverified/mismatch exist only as
    message strings (`engine.rs:619-622,653`; `problem()` truncates to
    160 chars, `write_safety.rs:81-82`); `Error` RPCs collapse to
    toasts (`client.rs:145`). Typed write-status enums would be new
    wire surface (RpcEvent is `tag="op"` with no version field, §1.3).
11. **Silent subscriber drops.** Cap-64 `try_send`+retain removes slow
    clients with no log or resync signal (`daemon/main.rs:36-43`);
    there are no sequence numbers in any event type (§1) to detect a
    missed Snapshot.
12. **`plan_write` ignores queue admission.** `WriteQueue::push`
    returning `false` (unselected, non-rescue) still reports `Queued`
    (`engine.rs:246` vs `write_queue.rs:37-44`) — a pending-state UI
    built on today's outcomes would show false confidence.

## Appendix A. `AppState` full field list

Verbatim field names/types, `crates/openmouse-ui/src/state.rs:123-189`:
`tiles`, `selected_key`, `active_nav`, `active_tab`, `pending_warning`,
`toasts`, `cmd_tx`, `event_rx`, `event_queue`, `text_edits`,
`omarchy_theme`, `palette_open`, `palette_query`, `palette_sel`,
`mouse_hover`, `mouse_show_unsupported`, `profile_sel`,
`profile_delete_arm`, `anim_speed`, `theme_changed_pending`,
`active_game`, `staged_writes`, `staged_inflight`, `sniff_lines`,
`inspector_open`, `lab_tab`, `mouse_zone`, `dpi_xy_split`, `dpi_plot_w`,
`poll_samples`, `switch_samples`, `cal_running`, `cal_counts`,
`usb_controllers`, `usb_scanned_at`, `usb_active_only`, `usb_inspect`,
`usb_copied_at`, `usb_guide_open`, `usb_hover_mouse`, `usb_cpu_name`,
`usb_rects`, `sample_tick`, `waker`, `settings`, `profiles`,
`sidebar_pane`, `conflicting_apps`, `conflict_dismissed`.
(See §1.5 for the contract-relevant excerpt quoted in place.)

## Appendix B. Method

Static reads/greps only; nothing built or run. Spot-verified in this
pass by direct reads: type blocks in §1, the reconnect loop
(`client.rs:166-270`), `send_write`/`apply_staged`/`confirm_pending`
(`state.rs:322-352,531-539`). Remaining claims rest on the four
parallel area audits, each citation-checked against the tree during
writing. Key zero-hit searches are listed inline (§§2, 4.2, 6, 7).
