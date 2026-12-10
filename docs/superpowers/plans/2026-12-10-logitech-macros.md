# Logitech Macros Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Logitech macros in Desktop: onboard when the mouse can store them, otherwise (and in game profiles) Desktop takes the button over and plays the macro once, while held, or as a toggle.

**Architecture:** mouse-protocol gains 0x1B04 divert and its notifications plus a macro-storage probe. Desktop's JS layer holds a take-over session per mouse (like `depth-stream.ts`) that Rust drains; a Rust macro runner owns the macros, a pure player state machine, and a key injector copied from Bridge.

**Tech Stack:** TypeScript (mouse-protocol, Desktop `gpui/js`, QuickJS), Rust (Desktop `gpui`, gpui_kit, windows-sys/objc2/uinput).

**Spec:** `docs/superpowers/specs/2026-12-10-logitech-macros-design.md`

## Global Constraints

- No code comments (user preference); no em or en dashes anywhere.
- Temporary divert only (flag value 0x01, valid 0x02); never set persistent divert.
- Modes exactly: `"once"`, `"hold"`, `"toggle"`. Onboard macros have no mode.
- Take-over macros live in `<config_dir>/openmouse/logitech-macros.json`.
- Editor notes, exact copy: onboard `"Stored on the mouse."`, take-over `"Plays while OpenMouse is running."`, none `"This mouse can't run macros."`
- Host mode take-over offers only the side buttons (Host mode bits `0x08` back, `0x10` front).
- Work in C: worktrees (npm and cargo fail on the NAS); cargo uses `CARGO_TARGET_DIR=C:/Users/Sprey/openmouse-desktop-target`.
- No merge, no release, no pushed Desktop branch. The protocol branch is pushed only to the onyxhq-dev fork so Desktop can pin it.

## Review Focus

- Mouse disconnects while a macro holds a key down: every held key is released (Task 4 test `disconnect_releases_held_keys`).
- Desktop quits (tray Quit) mid toggle loop: loop stops, held keys released, buttons handed back (Task 6 test `shutdown_releases_everything`).
- A settings write to the same mouse while it is taken over: the write succeeds and the take-over resumes afterwards (Task 5 test `yields to a locked operation and resumes`).
- Diverting a button that is also remapped keeps its `mappedTo` (Task 1 test `divertButtons keeps the remap target`).
- The game exits while `hold` is repeating: playback stops and device tab macros come back (Task 8 test `game_exit_restores_device_macros`).

---

### Task 1: mouse-protocol divert, notifications, macro storage probe

Worktree: `git worktree add -b feat/logitech-divert C:/Users/Sprey/mp-logitech-divert origin/main` in `Z:/GitHub/openmouse-workspace/mouse-protocol`.

**Files:**
- Modify: `src/logitech/controls.ts` (next to `buildControlDiversionClearWrite`)
- Modify: `src/drivers/logitech/hidpp.ts` (input router at the `buttonListenerFeatureIndex` check near line 537; methods next to `clearButtonDiversion`)
- Test: `src/logitech/controls.test.ts`, `src/drivers/logitech/hidpp.test.ts` (existing files; use their fake device helpers)

**Interfaces:**
- Produces: `buildControlDiversionSetWrite(controlId: number): number[]` returning `[hi, lo, 0x03, 0x00, 0x00]`.
- Produces: `LogitechHidppClient.divertButtons(controlIds: number[]): Promise<LogitechReprogrammableControl[]>` (refuses non-divertable controls, confirms `diverted` by read-back, throws if not).
- Produces: `LogitechHidppClient.onDivertedButtons(listener: (held: number[]) => void): () => void` fed by 0x1B04 event 0 (control ids as big-endian u16 pairs at report bytes 4..11, zeros dropped).
- Produces: `LogitechHidppClient.readOnboardMacroSupport(): Promise<{ sectorSize: number; buttonCount: number } | null>` (null when no onboard profiles or `macroFormatId === 0`; `buttonCount` from the active profile's decoded `buttonAssignments.length`).

- [ ] **Step 1: Write failing tests**
  - `buildControlDiversionSetWrite(0x00c3)` deep-equals `[0x00, 0xc3, 0x03, 0x00, 0x00]`.
  - `divertButtons diverts and confirms`: fake reports control 0x00c3 divertable, after write reports diverted; result has `diverted === true`.
  - `divertButtons refuses a non-divertable control`: rejects with `/cannot be taken over/`, no setReporting write sent.
  - `divertButtons keeps the remap target`: control remapped to 0x0053 stays `mappedTo === 0x0053` after divert.
  - `onDivertedButtons reports held controls`: feeding report `[devIdx, reprogIdx, 0x00, 0x00, 0x00, 0xc3, 0x00, 0x00, ...]` calls listener with `[0x00c3]`, then all-zero payload with `[]`.
  - `readOnboardMacroSupport returns null without macro storage` and returns `{ sectorSize, buttonCount }` on the G502 fixture used by existing onboard tests.
- [ ] **Step 2: Run** `npx tsx --test src/logitech/controls.test.ts src/drivers/logitech/hidpp.test.ts`; expect the new tests to FAIL.
- [ ] **Step 3: Implement** the four interfaces. Store the 0x1B04 feature index on `divertButtons` (like `buttonListenerFeatureIndex`) so the router can match event 0 for it.
- [ ] **Step 4: Run** `npm run check` and `npm audit --omit=dev --audit-level=high`; expect all tests pass, 0 vulnerabilities.
- [ ] **Step 5: Commit** `feat(logitech): divert buttons and report diverted presses`, push to `https://github.com/onyxhq-dev/mouse-protocol.git` branch `feat/logitech-divert`, note the commit sha for Task 2.

### Task 2: Desktop worktree pins the protocol

Worktree: `C:/Users/Sprey/desktop-logitech-macros` (branch `feat/logitech-macros`, already holds the spec).

**Files:** Modify `package.json`, `package-lock.json`.

- [ ] **Step 1:** Set `@openmouse/protocol` to `github:onyxhq-dev/mouse-protocol#<Task 1 sha>` in `package.json` and the lockfile root dependencies; lock entry `version` `0.1.0`, `resolved` `git+https://github.com/onyxhq-dev/mouse-protocol.git#<sha>`, no `integrity`.
- [ ] **Step 2: Run** `npm ci`; expect success and `grep -c divertButtons node_modules/@openmouse/protocol/dist/drivers/logitech/hidpp.js` >= 1.
- [ ] **Step 3: Commit** `chore(dev): pin mouse-protocol feat/logitech-divert`.

### Task 3: key injector copied from Bridge

**Files:**
- Create: `gpui/src/macro_runner/keymap.rs` (copy of Bridge `src/buttons/keymap.rs`)
- Create: `gpui/src/macro_runner/inject.rs` (Windows `SendInput` from Bridge `src/buttons.rs` `mod inject`), `inject_macos.rs`, `inject_linux.rs` (from Bridge `src/buttons/macos.rs`, `linux.rs`)
- Create: `gpui/src/macro_runner/mod.rs` (module root, `pub mod` lines only for now)
- Modify: `gpui/src/lib.rs` (`mod macro_runner;`), `gpui/Cargo.toml` (Linux uinput and macOS `objc2-core-graphics` lines as in Bridge `Cargo.toml`; Windows feature `Win32_UI_Input_KeyboardAndMouse` already present)

**Interfaces:**
- Produces: `pub struct KeyEvent { pub usage: u8, pub down: bool }` and `pub fn send(event: KeyEvent)` in `macro_runner::inject` (cfg-selected per OS), plus `keymap::virtual_key(usage: u8) -> Option<u16>`.

- [ ] **Step 1:** Copy the files and the Bridge keymap tests (`#[cfg(test)]` blocks) unchanged apart from paths.
- [ ] **Step 2: Run** `cargo test -p openmouse-gpui macro_runner::keymap` (from `gpui`); expect the copied tests PASS.
- [ ] **Step 3: Commit** `feat(macros): key injector from Bridge`.

### Task 4: player state machine

**Files:** Create `gpui/src/macro_runner/player.rs`; tests in the same file.

**Interfaces:**
- Produces: `#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)] #[serde(rename_all = "lowercase")] pub enum Mode { Once, Hold, Toggle }`.
- Produces: `#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)] pub struct Step { pub key: String, pub down: bool, pub delay: u32 }` (same shape as `macro_panel.rs` `Step`; key names as `js/keys.ts` `hidUsage` takes, converted to usages when a `Player` is built, using the keymap from Task 3).
- Produces: `pub struct Player` with `new(steps: Vec<(KeyEvent, u32)>, mode: Mode)`, `press(&mut self, now: Instant)`, `release(&mut self, now: Instant)`, `due(&mut self, now: Instant) -> Vec<KeyEvent>`, `next_deadline(&self) -> Option<Instant>`, `stop(&mut self) -> Vec<KeyEvent>` (key-ups for every key it holds down).

Behaviour: once plays one pass per press; hold loops passes while pressed, a release finishes the current pass then stops; toggle starts looping on a press and stops (finishing the pass) on the next press, releases ignored. A step's delay is waited before it. `stop` ends at once.

- [ ] **Step 1: Write failing tests:** `once_plays_one_pass`, `once_ignores_release`, `hold_repeats_until_release`, `hold_release_mid_pass_finishes_pass`, `toggle_starts_and_stops_on_presses`, `toggle_ignores_release`, `press_during_once_pass_queues_nothing_extra` (a second press while a pass runs does not start a parallel pass), `disconnect_releases_held_keys` (`stop` mid-pass returns ups for every down not yet released).
- [ ] **Step 2: Run** `cargo test -p openmouse-gpui macro_runner::player`; expect FAIL.
- [ ] **Step 3: Implement** with a step cursor plus a `looping` flag; no threads in this file.
- [ ] **Step 4: Run** the same; expect PASS.
- [ ] **Step 5: Commit** `feat(macros): playback modes`.

### Task 5: JS take-over session and Rust bindings

**Files:**
- Create: `gpui/js/logitech-takeover.ts`
- Modify: `gpui/js/native-hid/hid-open-lock.ts`, `gpui/js/entry.ts` (export three ops), `gpui/src/hid.rs` (three `HidService` methods)
- Test: `gpui/js/logitech-takeover.test.ts` (run with the repo's existing JS test runner; if none, `npx tsx --test gpui/js/logitech-takeover.test.ts`)

**Interfaces:**
- Produces in `hid-open-lock.ts`: `registerYielder(key: string, yielder: { suspend(): Promise<void>; resume(): Promise<void> }): () => void`; `withHidOpenLock` awaits `suspend()` of a registered yielder for `key` before running and calls `resume()` after (also on throw).
- Produces in `logitech-takeover.ts`: `takeoverSync(key: string, plan: { controls: number[]; hostButtons: number[] }): Promise<{ controls: number[]; hostButtons: number[] }>` (opens or updates the session: `divertButtons(controls)`; when `hostButtons` is non-empty `setOnboardMode("Host")` + `startButtonListener()`; returns what is active), `takeoverDrain(key: string): Promise<Array<{ control: number; down: boolean; ageMs: number }>>` (Host mode bits reported as `control` 0x08/0x10; diverted ids as their control id; waits up to 100 ms like `DepthStream.drain`), `takeoverStop(key: string): Promise<void>` (`clearButtonDiversion()`, `stopButtonListener()`, `setOnboardMode` back to the mode read at start, close).
- Produces in `hid.rs`: `takeover_sync(&self, key: &str, plan: Value) -> oneshot::Receiver<Result<Value, String>>`, `takeover_drain(&self, key: &str) -> oneshot::Receiver<Result<Vec<TakeoverEvent>, String>>`, `takeover_stop(&self, key: &str) -> oneshot::Receiver<Result<(), String>>`; `#[derive(Deserialize)] pub struct TakeoverEvent { pub control: u16, pub down: bool, #[serde(rename = "ageMs")] pub age_ms: u64 }`.

Press/release from `onDivertedButtons`: diff the held list against the previous one. Suspend closes the client without undoing diversion; resume reopens and re-applies `divertButtons` (a reconnect may have cleared it).

- [ ] **Step 1: Write failing tests:** `diverted presses become down and up events`, `host mode bits become control 0x08 and 0x10 events`, `yields to a locked operation and resumes` (a `withHidOpenLock(key, op)` during a session runs `op`, then the session re-diverts), `stop restores the starting onboard mode`.
- [ ] **Step 2: Run** them; expect FAIL.
- [ ] **Step 3: Implement**; wire the three ops into `entry.ts` the way `buttonDepth` is.
- [ ] **Step 4: Run** the JS tests and `cargo check` in `gpui`; expect PASS and no errors.
- [ ] **Step 5: Commit** `feat(macros): take-over session`.

### Task 6: macro store and runner

**Files:** Modify `gpui/src/macro_runner/mod.rs`; Modify `gpui/src/app.rs` (create runner at start, give it `HidService`), `gpui/src/tray.rs` (Quit calls `runner.shutdown()` before exit).

**Interfaces:**
- Produces: `#[derive(Serialize, Deserialize, Clone)] pub struct TakeoverMacro { pub steps: Vec<player::Step>, pub mode: player::Mode }`.
- Produces: `pub struct MacroStore` with `load() -> Self` (missing or corrupt file gives empty), `get(&self, device: &str) -> BTreeMap<u16, TakeoverMacro>`, `set(&mut self, device: &str, control: u16, m: Option<TakeoverMacro>)` (saves to `logitech-macros.json`).
- Produces: `pub struct MacroRunner` with `start(hid: HidService, store: MacroStore) -> Self`, `set_device_macro(&self, device: &str, control: u16, m: Option<TakeoverMacro>)`, `set_game_macros(&self, device: &str, macros: Option<BTreeMap<u16, TakeoverMacro>>)`, `device_macros(&self, device: &str) -> BTreeMap<u16, TakeoverMacro>`, `shutdown(&self)`.

Runner thread: for each device with effective macros (game macros override device macros per control), calls `takeover_sync`, loops `takeover_drain`, feeds `Player`s, sends `due` events through `inject::send`, sleeps until the earliest `next_deadline` or the next drain. Devices with no macros get `takeover_stop`. At start, for connected Logitech mice with no macros, call `takeover_stop` once (clears stale diversion and Host mode). Device gone (drain error): `stop` all its players and send the returned ups.

- [ ] **Step 1: Write failing tests** (with a fake drain source behind a small trait `Events { fn drain(&mut self, device: &str) -> Vec<TakeoverEvent> }`): `game_macros_override_device_macros`, `removing_last_macro_stops_takeover`, `shutdown_releases_everything` (held keys up, `takeover_stop` called for every active device), `store_round_trips_and_ignores_corrupt_file`.
- [ ] **Step 2: Run** `cargo test -p openmouse-gpui macro_runner`; expect FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** again; expect PASS.
- [ ] **Step 5: Commit** `feat(macros): macro runner`.

### Task 7: device tab editor for Logitech

**Files:** Modify `gpui/js/macros.ts` (Logitech brand), `gpui/js/entry.ts` (add `status.logitechMacroSupport` from `readOnboardMacroSupport()` next to the existing `logitechButtons` read near line 185), `gpui/src/app/macro_panel.rs` (mode picker, take-over save path), `gpui/src/hid.rs` (`MacroPanel` gains `takeover: bool`).
Test: `gpui/js/macros.test.ts` (create if absent), Rust tests in `macro_panel.rs`.

**Interfaces:**
- Consumes: `readOnboardMacroSupport`, `logitechButtons` (with `flags`, `divertable` = `flags & 0x20`), `MacroRunner::set_device_macro`.
- Produces in `macros.ts`: `stepsToChords(steps: MacroStep[]): LogitechMacroStep[]` (throws `"This macro holds a key across another key, which the mouse can't store."` for overlapping non-modifier keys and `"The mouse can't store mouse clicks in a macro."` for `Mouse *` keys); Logitech `panel()` returns onboard panel (`buttons` = `numbered(buttonCount, "Button")`, `maxSteps = Math.floor((sectorSize / 3 - 1) / 3) * 2`, note `"Stored on the mouse."`), else take-over panel (`buttons` = divertable controls by name, or Host side buttons `Back`/`Forward` as values 0x08/0x10, `takeover: true`, note `"Plays while OpenMouse is running."`), else a panel with note `"This mouse can't run macros."` and no buttons.
- Onboard save calls `writeActiveProfile({ buttonMacros: [{ layer: "primary", button, steps: stepsToChords(steps) }] })`. Take-over save does not touch the mouse: `macro_panel.rs` sends `{ steps, mode }` to `MacroRunner::set_device_macro`.

- [ ] **Step 1: Write failing tests:** `stepsToChords turns Ctrl+C into one chord with modifier 0x01`, `stepsToChords keeps the delay before each chord`, `stepsToChords refuses overlapping keys`, `stepsToChords refuses mouse clicks`, `panel prefers onboard storage`, `panel falls back to take-over buttons`, `panel says this mouse can't run macros`; Rust `mode_picker_only_for_takeover`.
- [ ] **Step 2: Run** them; expect FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** JS tests and `cargo test -p openmouse-gpui macro_panel`; expect PASS.
- [ ] **Step 5: Commit** `feat(macros): Logitech macros on the device tab`.

### Task 8: game profile macros

**Files:** Modify `gpui/src/profiles.rs` (`GameProfile.button_macros: BTreeMap<String, BTreeMap<u16, TakeoverMacro>>`, keyed by device key then control, `#[serde(default)]`), `gpui/js/lib/game-profiles.ts` (carry the field through untouched), `gpui/src/game_watcher.rs` (on activate call `set_game_macros(device, Some(..))`, on exit `set_game_macros(device, None)`), `gpui/src/app/profile_ui.rs` (show the same `MacroEditor` in the game profile panel, saving into the profile instead of the runner; take-over buttons only).

- [ ] **Step 1: Write failing tests:** `old_profiles_without_button_macros_still_load`, `game_exit_restores_device_macros` (runner with fake events: device macro on 0x00c3, game macro on 0x00c3, game exits, effective macro is the device one again).
- [ ] **Step 2: Run** `cargo test -p openmouse-gpui profiles macro_runner`; expect FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** again plus full `cargo test` in `gpui`; expect PASS.
- [ ] **Step 5: Commit** `feat(macros): macros in game profiles`.

### Task 9: local dev build on the user's PC

- [ ] **Step 1: Run** `cargo build --release` in `gpui` with `CARGO_TARGET_DIR=C:/Users/Sprey/openmouse-desktop-target`; expect `Finished`.
- [ ] **Step 2:** Check no other `openmouse-gpui.exe` runs, then launch `C:/Users/Sprey/openmouse-desktop-target/release/openmouse-gpui.exe`; confirm the process is up.
- [ ] **Step 3:** Tell the user what to try: a device tab macro on an onboard G mouse, a take-over macro in each mode on an MX-style mouse, quitting from the tray to confirm buttons come back, and the "restore buttons" control if anything sticks.
