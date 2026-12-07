# Device Workspace: Keyboard Workspaces — Specification

## 1. Page Overview & Entry Points

In the original OpenMouse web application (`openmouse/src/`), keyboards are strictly separated from mice rather than forced into `MouseStatus` (`openmouse/src/device/types.ts`). When a keyboard is active, `snapshot.status` remains `null` and `snapshot.keyboard` (`KeyboardView | null`) is populated by `buildKeyboardView()` in `openmouse/src/device/controller.ts`.

### Routing & Activation Pipeline
1. **Device Detection (`createKeyboardClient(device)` in `openmouse/src/device/device-clients.ts`)**:
   - Checks `SharedLightspeedDevice` (`device.kind === "keyboard"` -> `LogitechKeyboardClient`), then probes `isSupported(device)` in fixed priority order:
     1. `WootingKeyboardClient`
     2. `KochiKeyboardClient`
     3. `WuqueKeyboardClient`
     4. `RazerKeyboardClient`
     5. `LogitechKeyboardClient`
     6. `SteelSeriesKeyboardClient`
     7. `ArbiterKeyboardClient`
     8. `MchoseKeyboardClient`
     9. `KeychronKeyboardClient` (only when `keychronHallEffectEnabled()` is true: `localStorage.getItem("openmouse.keychronHallEffect") === "1"` in `openmouse/src/device/keychron-flag.ts`)
     10. `GloriousKeyboardClient` (ahead of VIA because GMMK Eternal stock firmware uses QMK's raw HID page)
     11. `ViaKeyboardClient`
   - `clientSupportScore(device)` scores keyboard command interfaces at `900` (unless `mouseReceiverRole(device) === "sibling"`, which returns `0` so a mouse receiver interface wins).
2. **Connection (`activateKeyboardClientNow(client)` & `loadKeyboardTrigger(client)` in `openmouse/src/device/controller.ts`)**:
   - Calls `client.open()`, `client.readIdentity()`, and optional `client.readPolling()`. If `readIdentity()` fails on a shared receiver (`"no supported keyboard paired"` or a sibling mouse interface exists), it closes the keyboard client and falls back to `activateClientNow(receiverMouse, ...)`.
   - Subscribes to `client.watchBrightness(...)` for `SharedLightspeedDevice` keyboards.
   - Runs `loadKeyboardTrigger(client)` in the background: calls `client.readTrigger()` (selecting the first key into `keyboardSelected` / `keyboardSelectedKeys` if present) followed by `client.command({ kind: "refresh" })` to hydrate `keyboardWorkspace`.
3. **Page & Tab Mounting (`OverviewPage` in `openmouse/src/features/devices/OverviewPage.tsx`, `availableKeyboardWorkspaceTabs` in `openmouse/src/features/devices/workspace-tabs.ts`, `DeviceHero` in `openmouse/src/features/devices/DeviceHero.tsx`, and `KeyboardPanel` in `openmouse/src/features/devices/cards/KeyboardPanel.tsx`)**:
   - In `OverviewPage`, when `showingDeviceDashboard` is true (`(status !== null || snapshot.keyboard !== null) && snapshot.deviceView === "device"`), `DeviceHero` renders the sidebar rail, keyboard placeholder/device artwork (`deviceImage(..., "keyboard")`), and tab bar (`#workspace-tab-<tab>`).
   - `OverviewPage` switches between `KeyboardPanel` (`status === null && snapshot.keyboard !== null`) and `Workspace` (mice, plus `KeychronNapeLayers` when `has.keychronNapeLayers` is true).
   - `KeyboardPanel` dispatches directly on `keyboard.family` (lazy-loading `KeychronKeyboardPanel`, `RazerKeyboardPanel`, `MchoseKeyboardPanel`, `ViaKeyboardPanel`, `GloriousKeyboardPanel`, and `SteelSeriesKeyboardPanel` via `React.lazy` + `Suspense`), falling through to its inline **Wuque** implementation (`KeyboardPanel.tsx` + `KeyboardWorkspaceCards.tsx`) when `family` is `"wuque"` (or any unmatched family).

### Verified Keyboard Families & Component Matrix

| Family (`KeyboardClient.family`) | Client Adapter (`openmouse/src/device/`) | Panel & Subcomponents (`openmouse/src/features/devices/cards/`) | Visible Workspace Tabs (`availableKeyboardWorkspaceTabs`) |
| :--- | :--- | :--- | :--- |
| `wuque` (Wuque Studio) | `WuqueKeyboardClient` (`wuque-keyboard.ts`) | `KeyboardPanel.tsx` (inline), `KeyboardWorkspaceCards.tsx` | `overview`, `performance`, `buttons`, `macro`, `lighting`, `receiver`, `profiles`, `advanced` (`WORKSPACE_TAB_ORDER`) |
| `kochi` (Kochi Hummingbird 68) | `KochiKeyboardClient` (`kochi-keyboard.ts`) | `KochiKeyboardPanel.tsx` | `overview` |
| `wooting` | `WootingKeyboardClient` (`wooting-keyboard.ts`) | `WootingKeyboardPanel.tsx`, `WootingKeyMap.tsx`, `wooting-layout.ts`, `wooting-rapid-trigger.ts` | `overview`, `performance`, `lighting`, `profiles`, `advanced` |
| `keychron` (Hall-Effect, gated by `openmouse.keychronHallEffect=1`) | `KeychronKeyboardClient` (`keychron-keyboard.ts`, `keychron-travel.ts`, `keychron-curve.ts`, `keychron-remap.ts`, `keychron-picker.ts`) | `KeychronKeyboardPanel.tsx`, `KeychronKeyMap.tsx`, `KeychronCurveGraph.tsx`, `KeychronRemapCard.tsx` (`src/styles/areas/keychron.css`) | `overview`, `performance`, `buttons`, `profiles`, `advanced` |
| `via` (VIA / QMK) | `ViaKeyboardClient` (`via-keyboard.ts`) | `ViaKeyboardPanel.tsx`, `ViaMacroEditor.tsx`, `ViaBackupCard.tsx` | `overview`, `buttons`, `macro`, `lighting`, `advanced` |
| `arbiter` (Arbiter Studio) | `ArbiterKeyboardClient` (`arbiter-keyboard.ts`, `arbiter-workspace.ts`, `arbiter-labels.ts`, `arbiter-deck.ts`) | `ArbiterKeyboardPanel.tsx` | `overview`, `performance`, `buttons`, `lighting` |
| `glorious` | `GloriousKeyboardClient` (`glorious-keyboard.ts`, `glorious-workspace.ts`) | `GloriousKeyboardPanel.tsx` | `overview`, `performance`, `buttons`, `macro` |
| `steelseries` | `SteelSeriesKeyboardClient` (`steelseries-keyboard.ts`) | `SteelSeriesKeyboardPanel.tsx` | `overview`, `performance`, `lighting`, `profiles` |
| `razer` | `RazerKeyboardClient` (`razer-keyboard.ts`) | `RazerKeyboardPanel.tsx` | `overview`, `performance`, `lighting` |
| `logitech` (HID++ & G915 X TKL) | `LogitechKeyboardClient` (`logitech-keyboard.ts`, `logitech-game-mode-storage.ts`) | `LogitechKeyboardPanel.tsx`, `LogitechGameModePanel.tsx`, `LogitechKeyTrail.tsx`, `LogitechLightingEditor.tsx`, `LogitechPerKeyEffects.tsx`, `LogitechOnboardPanel.tsx`, `LogitechOnboardAssignments.tsx`, `LogitechOnboardAnimations.tsx`, `logitech-g915-layout.ts`, `logitech-lighting-frames.ts` | `overview`, optional `performance`, `lighting`, optional `gameMode`, optional `profiles` |
| `mchose` | `MchoseKeyboardClient` (`mchose-keyboard.ts`, `mchose-workspace.ts`, `mchose-profile-file.ts`, `mchose-colors.ts`) | `MchoseKeyboardPanel.tsx`, `MchoseEditors.tsx` (`KeyDeck`, `ActionPicker`, `RemapCard`, `AdvancedCard`, `KeyTestCard`, `MacroCard`, `LightingCard`, `KeyColorCard`) | `overview`, `performance`, `buttons`, `macro`, `lighting`, `advanced` |

> [!NOTE]
> **Cross-reference — `KeychronNapeLayers.tsx` (`openmouse/src/features/devices/KeychronNapeLayers.tsx`)**: Although named `KeychronNapeLayers`, it is NOT a keyboard family. It mounts inside `Workspace` (`OverviewPage.tsx:504,544`) on the `profiles` tab when `has.keychronNapeLayers` is true (`status.napeLayerCount >= 1`, for the Keychron Nape Pro pointing/macro device), exposing layer disclosure, layer switching, `Orientation`, 6 key slots (`01`, `02`, `03`, `04`, `M1`, `M2`), and scroll wheel CW/CCW assignments via `control.applyNapeAssignment`, `control.applyNapeOrientation`, `control.openNapeLayer`, `control.reloadNapeLayers`, and `control.switchNapeLayer`.

---

## 2. Visual Layout & Hierarchy

### Shared Keyboard Chrome (`DeviceHero` + `.keyboard-panel`)
Every keyboard family shares the outer `DeviceHero` shell (`om-device-layout` -> `om-device-rail` + `om-device-workspace` with `nav.om-tabs[role="tablist"]`) and renders a single `<section className="keyboard-panel" data-workspace-host role="tabpanel" aria-labelledby="workspace-tab-<tab>">` inside `.om-device-body`.
At the top of `.keyboard-panel`, when `keyboard.trigger.statusText` is non-null, a live `<output className="keyboard-status" role="status">` displays transient progress or error feedback (`kb.reading`, `kb.applying`, `kb.updated`, `kb.sent`, `kb.writeOnly`, `common.done`, or thrown error message).

```
+-------------------------------------------------------------------------------------+
| om-device-rail (Left Rail)     | om-device-workspace (Main Workspace)               |
|  Devices > <Keyboard Name>     | [Overview][Performance][Buttons][Macro][Light]...  |
|  <h1>Keyboard Name</h1>        |----------------------------------------------------|
|  ● Connected                   | <output.keyboard-status role="status">             |
|  [Keyboard Artwork /           | (Optional fault / experimental warning banner)     |
|   Keyboard Placeholder]        |                                                    |
|                                | +------------------------------------------------+ |
|                                | | .setting-card.keyboard-workspace-card          | |
|                                | |  (Tab-gated via hidden={tab !== ...} or        | |
|                                | |   conditional render per family)               | |
|                                | +------------------------------------------------+ |
+-------------------------------------------------------------------------------------+
```

### Per-Brand Panel Architecture
1. **Wuque (`KeyboardPanel.tsx` + `KeyboardWorkspaceCards.tsx`)**:
   - Uses `hidden={snapshot.workspaceTab !== ...}` on core cards (`#keyboard-card`, `#keyboard-polling-card`, `#keyboard-trigger-card`) and conditional tab rendering inside `KeyboardWorkspaceCards`.
   - **Overview**: `#keyboard-card` (identity `<dl>`: firmware, app, PCB, serial, board ID, capability summary) + System card (`WIN`/`MAC`, sleep timer, shake optimization, Refresh).
   - **Performance**: `#keyboard-polling-card` (`RateSlider`) + `#keyboard-trigger-card` (6x21 `.keyboard-matrix` grid hiding empty padding rows and spanning `Space` and `L-Shift`, selection bar `Select all`/`Clear selection`, and 3 `.keyboard-tuning-group` sections: Actuation, Rapid trigger, Dead zones).
   - **Buttons**: `RemapCard` (4 layers, 6x21 matrix, keycode category `<select>`, optional layout style table `<details>`) + Advanced keys card (`HigherEditor` for `None`, `DKS`, `MPT`, `MT`, `TGL`, `END`, `SOCD`, `RS`).
   - **Lighting**: 6 stacked cards (`LightingCards`): base lighting + blackout, 8-color palette, RGB color correction, 135-LED paged custom editor (`9` pages x `15` LEDs) + direct-drive preview, shell color, Caps Lock color.
   - **Macro**: `MacroCard` -> `MacroEditor` (slot selector, valid switch, mode/repetitions, event list).
   - **Profiles**: `ProfileCard` (4 configuration slots + scoped flash save with inline confirmation).
   - **Advanced**: Sensor diagnostics card (per-key release travel, RT first touch, axis ID/range/coefficient, calibration, RT precision, live Hall ADC row readout).
2. **Kochi (`KochiKeyboardPanel.tsx`)**:
   - Single card on `overview`: device name, `kb.kochiModeNote`, `WIN`/`MAC` `Segmented` control (`#keyboard-system`), and `Refresh` button.
3. **Wooting (`WootingKeyboardPanel.tsx`, `WootingKeyMap.tsx`, `wooting-layout.ts`)**:
   - All cards use `hidden={snapshot.workspaceTab !== ...}`.
   - **Overview**: Identity card (firmware, serial, layout, active profile, profile count, Refresh) + Current setup summary card (default actuation mm, rapid trigger enabled, RT sensitivity mm, analog pressed keys count).
   - **Performance**: `WootingKeyMap` (60% ANSI `.wooting-map` with `--travel` live fill bar, `.has-override`, `.has-rt-custom`, `.has-rt-off`, `.is-selected` states) + selection actions (`Select all`, `Clear selection`) + `.wooting-key-editor` (per-key actuation slider + reset to profile default) + `.wooting-rt-card` (per-key RT mode `Follow profile`/`Off`/`Custom`, sensitivity slider, strict actuation range checkbox, unmapped matrix list).
   - **Lighting**: `.wooting-rgb-card` (ARM-only; master brightness `0..255`, stacked RGB effect layers up to `wootingRgbLayerLimit(productId)`, Add effect `OptionMenu`, All-keys static color override using `analogBomb` layer, Save to flash).
   - **Profiles**: `.wooting-profiles-card` (profile list with active indicator and Enable switch buttons).
   - **Advanced**: `.wooting-akc-card` (ARM-only; 4-layer `WootingAkcEditor` for `toggleKey`, `modTap`, `rappySnappy`, `socd`, `dks` + active combo list up to `AKC_LIMIT = 40`) + Global settings card (debounce filter, RGB dim/off minutes, RGB parts count).
4. **Keychron (`KeychronKeyboardPanel.tsx`, `KeychronKeyMap.tsx`, `KeychronCurveGraph.tsx`, `KeychronRemapCard.tsx`, `keychron.css`)**:
   - Displays persistent `.keychron-notice` warning banner (`kb.keychronCaveatUnverified`).
   - **Overview**: `IdentityCard` (HE command vN, matrix rows/cols, travel step mm, profile count, connection/raw caveats, Refresh).
   - **Performance**: `KeysCard` (color-coded `.keychron-map` positioned by physical `x/y/w/h/rotation` or matrix grid; static vs `.is-rapid` vs `.is-advanced` dashed outline; multi-select via Shift/Ctrl/Cmd; single-key detail `<dl>`) + `TravelCard` / `TravelForm` (All keys vs Selected keys scope, actuation + RT press/release sliders, two-step `Write to keyboard` then `Save profile`) + `LiveCard` (manual read or 500 ms `Follow` poll of `keychronKeyTravel`).
   - **Buttons**: `KeychronRemapCard` (layer `Segmented`, `KeychronKeyMap` with `showTravel={false}`, warning confirmation box if replacing sole layer key, restore-previous button, searchable categorized keycode grid).
   - **Profiles**: `ProfileCard` (blocked while `kc.unsaved !== null`; profile switcher, 14-char rename form, `Confirmed` clear-profile button).
   - **Advanced**: `CurveCard` (interactive SVG `KeychronCurveGraph` + 4-row numeric table + `Linear`/`Reset`/`Write curve`), `CalibrationCard` (`Idle`/`Started`/`Stopped` badge + `Confirmed` Start, Read state, Stop), `AxisCard` (max travel mm and raw axis type byte).
5. **VIA (`ViaKeyboardPanel.tsx`, `ViaMacroEditor.tsx`, `ViaBackupCard.tsx`)**:
   - **Overview**: Identity card (firmware, VIA protocol version, layer count, macro slots, definition name, matrix `rows×cols`, active key count, definition error notes, Refresh).
   - **Buttons**: Wide `.is-wide` Keymap card (layer `Segmented`, definition `labels` layout switches/menus, absolute-positioned VIA geometry board with OS `navigator.keyboard.getLayoutMap()` legend support, encoder CCW/CW buttons, keycode group `Segmented`, keycode buttons, custom hex `0000..FFFF` form, Compose key builder `layerTap`/`modTap`/`mods`) + `ViaBackupCard` (Save JSON backup, Save `.layout.json`, Load JSON with compatibility check and inline confirmation).
   - **Macro**: `ViaMacroEditor` (slot picker with `•` dirty markers, `List` / `Code` mode switcher, action rows with up/down/remove, live `Record` keystroke capture, byte-budget readout against `macros.bufferSize`, Discard/Save).
   - **Lighting**: Dynamic `ViaControl` menu sections driven by `via.menus` and `evaluateViaCondition(showIf, ...)`.
   - **Advanced**: Switch matrix Key Tester (`useHeldKeys` polling `control.probeKeyboardKeys()` every 60 ms).
6. **Arbiter Studio (`ArbiterKeyboardPanel.tsx`)**:
   - Shows unverified banner if `!arbiter.product.verified`; shows `.arbiter-fault` alert with `Reconnect` button when `keyboard.faulted` is true.
   - **Overview**: `IdentityCard` + `ProfileCard` (if `product.profiles >= 2`).
   - **Performance**: `TravelCard` (proportional flex `.arbiter-deck`, multi-select, raw-value `make`/`break` sliders displayed in `mm` via `arbiterTravelToMm`).
   - **Buttons**: `BindingsCard` (Main/FN layer switcher if `product.layers > 1`, `KeyDeck`, category + keycode `OptionMenu`, Restore key) + `SuperTapCard` (if `product.superTap`; enable switch + two-tile key pair selector swapping on collision).
   - **Lighting**: `LightCard` (on/off switch, effect dropdown, 0–255 brightness & speed sliders, multi-slot color palette + `ColorPicker`, explicit Apply button).
7. **Glorious (`GloriousKeyboardPanel.tsx`)**:
   - Shows `kb.glUnverified` banner and gates all mutating controls behind `workspace.unlocked` ("Allow changes" switch on Overview). All values are write-only and mirrored from `localStorage`.
   - **Overview**: `IdentityCard` (layout, USB VID:PID, `Allow changes` switch) + `ProfileCard` (3 profiles, 3 layers).
   - **Performance**: `SettingsCard` (polling `RateSlider`, per-profile or board-wide debounce `Segmented`, sleep `OptionMenu`) + `AnalogCard` (only when `model.protocol === "he"`: actuation slider, RT toggle, RT sensitivity slider).
   - **Buttons**: `KeysCard` (absolute-positioned `.glorious-deck`, fixed/locked key exclusion, action kind `OptionMenu`, key + 4 modifier switches / media / mouse / function / macro pickers, Apply + Reset layer).
   - **Macro**: `MacrosCard` + `MacroEditor` (up to 10 macros; name max 40 chars, `once`/`repeat`/`toggle`, keyboard press/release recorder, Save/Edit/Delete).
8. **SteelSeries (`SteelSeriesKeyboardPanel.tsx`)**:
   - **Overview**: Identity card (unverified note, firmware, profile slot, live vs persisted status, Refresh disabled while `profile.live === true`).
   - **Performance**: Trigger card (5-row 68-slot matrix `KEY_ROWS`, multi-select, Actuation `0.1..4.0 mm` dropdown, Release mode dropdown, raw RT sensitivity `0..255` form) + Rapid Tap card (`SwitchRow` or unavailable note).
   - **Lighting**: Direct lighting card (R/G/B `0..255` inputs, write-only `Send direct colour`).
   - **Profiles**: Save on-board profile card (slot picker + 2-step `Overwrite slot` / `Confirm overwrite` confirmation).
9. **Razer (`RazerKeyboardPanel.tsx`)**:
   - **Overview**: Identity card (firmware, optional serial, unverified note if `status.verified === false`, Refresh).
   - **Performance**: Polling `RateSlider` + optional Game mode LED `Segmented` (`Off`/`On`) when `RAZER_GAME_MODE_LED_SUPPORT.has(keyboard.productId)`.
   - **Lighting**: Brightness `StepperSlider` (`0..255`) + 7 write-only effect preset buttons.
10. **Logitech (`LogitechKeyboardPanel.tsx` + submodules)**:
    - **Overview**: Identity card (firmware, serial, battery % or level `critical`/`low`/`good`/`full`, Refresh).
    - **Performance**: Polling `Segmented`, optional Rapid Trigger `SwitchRow`, optional Key Priority `SwitchRow`.
    - **Lighting** (`.logitech-lighting-panel`): Active lighting card (brightness slider, `LogitechClusterEffects` for active target + optional G915 X TKL per-key effects `LogitechPerKeyEffects` [`trail`/`aurora`/`circle`], collapsible More controls with cluster mode buttons + raw RGB solid color form), Inactivity card (`LogitechClusterEffects` idle target + `LogitechInactivity` dim/off timers), `LogitechZoneEditor` (G915 X TKL keymap + auxiliary LEDs + numpad firmware LEDs + 9-swatch palette + color picker), `LogitechStartupEditor` (enable checkbox + primary/secondary colors).
    - **Game Mode** (`tab === "gameMode"`): `LogitechGameModePanel` (G915 X TKL layout + top media/wireless bar, factory-blocked keys with lock icon, browser-persisted selection, Apply / Clear / Refresh).
    - **Profiles** (`tab === "profiles"`): `LogitechOnboardPanel` (slot `Segmented`, profile name/lighting/timers/Game Mode copy editor, `LogitechOnboardAssignments` shortcut remapper, `LogitechOnboardAnimations` 2-slot animation builder `fixed`/`aurora`/`circle`, Activate slot / Reload / Leave onboard mode).
11. **MCHOSE (`MchoseKeyboardPanel.tsx` + `MchoseEditors.tsx`)**:
    - See doc [05-device-advanced-and-diagnostics-tab.md](file:///home/marvin/codes/Desktop/openmouse-v2/docs/original-app-pages/05-device-advanced-and-diagnostics-tab.md) for cross-reference on `MchoseEditors.tsx`; summarized here across all 6 tabs:
    - **Overview**: `IdentityCard` (firmware, controller chip, build date, Refresh, 2-step Factory reset for active profile or whole keyboard triggering `reconnectAfterReboot()`) + `ProfileCard` (profile `Segmented`, 40-char rename, JSON export/import, official travel presets `beginner`/`fps`/`extreme`/`office`/`moba`/`fpsBalanced`).
    - **Performance**: `TravelCard` (View switch `actuation`/`rapid`/`dead`, live travel depth fill via `watchKeyboardKeys(..., true)`, quick-select `Select all`/`WASD`/`Invert`/`Clear`/`Restore defaults`, actuation + switch type, RT enable/linked/per-direction precision/sensitivity sliders, dead-zone toggle + press/release sliders) + `ResponseCard` (Berserk/tachyon mode, Stability mode, Adaptive calibration, Debounce optimization, RT Smart toggle + level slider) + `PollingCard` + `LocksCard` (`lockWin`, `macMode`).
    - **Buttons**: `RemapCard` (4 layers: Win, Win Fn, Mac, Mac Fn; `ActionPicker` with 8 categories + modifier chips; Restore layer / Restore factory key) + `KeyTestCard` (browser keyboard event tester + 12-entry event log).
    - **Macro**: `MacroCard` (16 shared macros, mode selector, step list, live keystroke recorder, +0.1s wait & mouse button click helpers).
    - **Lighting**: `LightingCard` (Main backlight + optional side light box zone editors) + `KeyColorCard` (per-key color picker, Reset selected/all, interactive `GradientEditor` bar).
    - **Advanced**: `AdvancedCard` (DKS 4-point matrix, Mod-tap with 10–2550 ms hold slider, Toggle, Snap Tap, SOCD with 4 rules) + `KeyTestCard` + `CalibrationCard` (live `watchKeyboardKeys` feedback for `done`/`pending`/`down` states, Start / Start over / Finish calibration).

---

## 3. Complete Controls & Interactions Inventory

### 3.1 Wuque (`KeyboardPanel.tsx` & `KeyboardWorkspaceCards.tsx`)

| Tab | Control / Element | Type | Range / Options / Limits | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | System | `Segmented` (`#keyboard-system`) | `0` (`WIN`), `1` (`MAC`) | `applyKeyboardCommand({ kind: "system", value })`; read-back verified (`readSystemSetting`) |
| Overview | Sleep timer | Number input + Apply | `0..65535` seconds (`0` = off) | `applyKeyboardCommand({ kind: "sleep", value })`; read-back verified (`readSleepTime`) |
| Overview | Shake optimization | `SwitchRow` | boolean | `applyKeyboardCommand({ kind: "shake", value })`; read-back verified |
| Overview | Refresh | Button | — | `applyKeyboardCommand({ kind: "refresh" })`; invalidates read cache and re-reads global/lighting/custom/shell |
| Performance | Polling rate | `RateSlider` (`#keyboard-polling`) | `polling.supportedHz` (`125..8000` Hz) | `applyKeyboardPolling(hz)` -> `setPollingRate(hz)` + toast confirmation |
| Performance | Key matrix & Selection | Matrix buttons + `Select all` / `Clear selection` | 6x21 matrix (`WUQUE_MATRIX_ROWS` x `WUQUE_MATRIX_COLS`) | `toggleKeyboardKey`, `selectAllKeyboardKeys`, `clearKeyboardSelection` |
| Performance | Actuation travel | `StepperSlider` (`#keyboard-travel`) | `0.1..4.0 mm`, step `precision` (`>= 0.001` else `0.1` mm) | `applyKeyboardTrigger({ travelMm })`; read-modify-write per selected key, verified within `0.002 mm` |
| Performance | Rapid trigger press / release | `StepperSlider` (`#keyboard-rt-press`, `#keyboard-rt-release`) | `0.1..2.0 mm`, step `precision` | `applyKeyboardTrigger({ rapidTriggerPressMm / rapidTriggerReleaseMm })`; read-back verified |
| Performance | Dead band press / release | `StepperSlider` (`#keyboard-dead-press`, `#keyboard-dead-release`) | `0..3.9 mm`, step `precision` | `applyKeyboardTrigger({ deadBandPressMm / deadBandReleaseMm })`; read-back verified |
| Buttons | Layer / Remap keycode | `Segmented` (`0..3`) + Matrix + `<select>` (`WUQUE_KEYCODE_CATEGORIES`) | Layers `1..4`, keycode `0..65535`, row `0..5`, col `0..20` | `layer` reads 6 rows of styles/defaults + keymap; `keycode` writes & re-reads layer (and re-reads trigger if layer `0`) |
| Buttons | Advanced keys (`HigherEditor`) | Mode `<select>` + dynamic fields | `0` None, `1` DKS (4 keys, 4 travel points `0..255`, 2 dead zones `0..4 mm` step `0.001`), `2` MPT (3 keys, 3 dead zones), `3` MT (2 keys, time `0..65535`), `4` TGL (1 key, time), `5` END (2 keys, delay), `6` SOCD (2 keys, partner key, delay, `socdMode` `0..3`), `7` RS (2 keys, partner key, delay) | `higherRead` then `higherWrite`; verifies replies and re-reads primary (and partner if paired) |
| Lighting | Base lighting & Blackout | `SwitchRow` + numeric form + 2 `StepperSlider`s + `SwitchRow` | `mode` `0..255`, `direction` `0..255`, `selectStaticColor` `0..7`, `luminance` `0..100%` (step `1`), `speed` `0..100` (step `1`), `blackout` bool | `lighting` / `blackout`; read-back verified |
| Lighting | Palette | `Segmented` (`1..8`) + `ColorPicker` | `8` RGB entries (`0..255`) | `palette`; verifies length 8 & exact color + `h` read-back |
| Lighting | Color correction / Shell / Caps | Numeric R/G/B (`0..100`) & `ColorPicker` (`0..255`) | Correction `0..100`; Shell & Caps RGB `0..255` | `correction` & `shell` read-back verified; `caps` write-only (`kb.sent`) |
| Lighting | Custom LEDs & Direct preview | Page (`1..9`) x LED (`1..15`) selects + `ColorPicker` + `isCustom` switch | `135` LEDs (`9 * 15`) | `custom` verifies all 135 LEDs & `isCustom` flags; `direct` write-only (`kb.sent`) |
| Macro | Macro slot & event list | Slot `<select>` + valid switch + mode (`0..255`) + repetitions (`0..65535`) + events | Up to `16` slots (`0..15`), gated by `macroSpace.macroCount` & shared `macroNumber`; event `status` (`0`/`1`), `delay` (`0..32767`), `keyCode` (`0..65535`) | `macroRead` then `macroWrite`; checks shared space across all valid slots and verifies exact read-back |
| Profiles | Configuration slot & Flash save | `Segmented` (`1..4`) + Scope `<select>` + 2-step Save | Slots `0..3`; scopes: `all` (`0`), `performance` (`2`), `lighting` (`3`), `layout` (`4`), `higherKey` (`5`), `macro` (`6`) | `slot` switches slot + reloads polling/trigger/workspace; `save` writes RAM scope to flash |
| Advanced | Sensor diagnostics | Read-only `<dl>` + `Read hall sensor` button | Displays release travel, RT first touch, axis ID/range/coef, calibration flag, RT precision, ADC count | `adc` reads `readAxisAdc(key.row)` |

### 3.2 Kochi (`KochiKeyboardPanel.tsx`)

| Tab | Control / Element | Type | Range / Options | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | System mode | `Segmented` (`#keyboard-system`) | `0` (`WIN`), `1` (`MAC`) | `applyKeyboardCommand({ kind: "system", value })` -> `setSystemMode("win" \| "mac")`, read-back verified |
| Overview | Refresh | Button | — | `applyKeyboardCommand({ kind: "refresh" })` -> `readSystemMode()` |

### 3.3 Wooting (`WootingKeyboardPanel.tsx` & `WootingKeyMap.tsx`)

| Tab | Control / Element | Type | Range / Options / Limits | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Refresh | Button | — | `applyKeyboardCommand({ kind: "refresh" })` -> reopens `WootingHidClient` if post-initial, reads status + RGB view |
| Performance | 60% Key Map (`WootingKeyMap`) | Interactive key buttons + `Select all` / `Clear selection` | 60% ANSI layout (`WOOTING_60_LAYOUT`), multi-select by key `id`; ambiguous matrix IDs mapped to `null` (disabled) | Local selection state (`selectedIds`); overlays live `analogSnapshot` travel `--travel` (`0..4 mm`) |
| Performance | Per-key actuation | `SliderField` (`#wooting-key-actuation`) + `Use profile default` button | `0..4.00 mm`, step `0.05 mm`; gated by `capabilities.perKeyActuation` | `wootingKeyActuation` (`keys`, `actuationMm` or `null` to reset); read-back verified per key (with reopen fallback on ARM `0x15`/`0x31` race) |
| Performance | Per-key rapid trigger | `Segmented` (`Follow profile`, `Off`, `Custom`) + `SliderField` + Strict checkbox | Mode `"base" \| "off" \| "custom"` (`"custom"` requires `perKeyRapidTrigger === "full"`); Sensitivity `0..4.00 mm`, step `0.05 mm`; Strict toggles `continuous: !checked` | `wootingKeyRapidTrigger` (`keys`, `target: null \| { enabled: false } \| { sensitivityMm, secondarySensitivityMm?, continuous }`); read-back verified |
| Lighting | Master brightness | `StepperSlider` (`#wooting-rgb-brightness`) | `0..255`, step `1` (ARM transport + `rgbLimit > 0` only) | `wootingRgbApply` (`save: false`) stages `core` to RAM, then reopens and re-reads |
| Lighting | RGB effect layers | Stacked effect cards + Add effect `OptionMenu` + Remove button | Up to `wootingRgbLayerLimit(productId)` layers; 15 effect kinds (`wave`, `scan`, `breath`, `cycle`, `keyRipple`, `keyTrail`, `analogTouch`, `analogJelly`, `analogBomb`, `analogMixing`, `rapidTrigger`, `snake`, `heatmap`, `noise`, `spiral`) with dynamic boolean/enum/color/number fields | `wootingRgbApply` (`save: false`) stages modified layers to RAM |
| Lighting | All-keys static color & Save to flash | `<input type="color">` + `Apply to all keys` + `Save to flash` | Hex color converted to RGB565; `Apply to all keys` sets `analogBomb` base layer + fills `colors1` and `colors2` matrices | `wootingRgbApply` (`save: false` for static, `save: true` calls `saveProfile(0x08, activeProfile, true)` to persist to flash) |
| Profiles | Profile list | List + `Enable` buttons | `0..profileCount - 1` | `wootingProfileSwitch` -> `switchProfile(slot)`, reopens and refreshes status + RGB |
| Advanced | Advanced keys (AKC) | Layer `OptionMenu` (`1..4`) + `WootingAkcEditor` + combo list + Remove buttons | ARM-only; max `AKC_LIMIT = 40` combos across 4 layers; 5 kinds: `toggleKey`, `modTap` (`jitActivation` `0..3`), `rappySnappy` (`socdMode` `0..4`), `socd` (`0..4` + bottom-out), `dks` (4 actions x 4 transition points `0..3` + optional secondary actuation) | `wootingAkcItem` (`keyIndex`, `layer`, `payload` or `null` to remove); read-back verified |
| Advanced | Global settings | Read-only `<dl>` | Debounce filter, RGB dim/off minutes, RGB parts count | Read-only from `analogProfile.global` and `status.rgb` |

### 3.4 Keychron (`KeychronKeyboardPanel.tsx`, `KeychronKeyMap.tsx`, `KeychronCurveGraph.tsx`, `KeychronRemapCard.tsx`)

| Tab | Control / Element | Type | Range / Options / Limits | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Refresh | Button | — | `refresh` -> reads status, profile, optional curve/axis, layout, and VIA remap layer 0 |
| Performance | Key Map (`KeychronKeyMap`) | Physical/grid buttons + `Select all keys` / `Clear selection` | Single click selects; Shift/Ctrl/Cmd click multi-selects | Local `selection` + `primary`; single selection displays actuation, RT press/release, and `advanceMode` (`None`, `DKS`, `Analog`, `Toggle`, `DKR`, `Turbo`, or `Mode N`) |
| Performance | Travel form | `Segmented` (`All keys` / `Selected keys (n)`) + 3 `StepperSlider`s + `SwitchRow` + `Write to keyboard` + `Save profile` | Bounds from `travelBounds(state)`: `minMm..maxMm` (extends by `deadzone`), step `state.unit`; max steps `0x3f` (`heVersion < 5`) or `0x3fff` (`heVersion >= 5`) | `keychronSetTravel` sends unverified RAM write & sets `kc.unsaved`; `keychronSave` calls `saveProfile()`, clears `unsaved`, and refreshes |
| Performance | Live key travel | `Read travel` button + `Follow` `SwitchRow` | Requires 1 `primary` key selected; `Follow` polls every `500 ms` when not `busy` | `keychronKeyTravel` -> `readKeyTravel(row, col)`, updates `kc.keyTravel` |
| Buttons | Remap (`KeychronRemapCard`) | Layer `Segmented` + `KeychronKeyMap` + Search input + Category chips + Keycode grid + Restore button | `0..layerCount - 1`; searchable `keychronKeycodeCatalog` | `keychronSelectLayer` reads layer keymap; `keychronRemap` checks `remapWarnings()` (holding if sole layer key until confirmed), writes via `setKeycode` (reads key back) & re-reads layer |
| Profiles | Profile management | `Segmented` + Rename form + `Confirmed` Clear profile | Slots `0..profileCount - 1`; name `maxLength={14}`; all blocked if `kc.unsaved !== null` | `keychronSelectProfile`, `keychronRename`, `keychronClear` (`confirmed: true`) -> each runs `refreshAfterWrite()` |
| Advanced | Response curve | `KeychronCurveGraph` (SVG 4-point) + numeric table + `Linear` / `Reset` / `Write curve` | 4 points `[x, y]`, `x` in `0.1 mm` steps (`0..maxX`, non-decreasing left-to-right), `y` `0..127`; read-only when `analogKeyCount(profile) === 0` | `keychronWriteCurve` writes and reads back curve (`sameCurve` verified) |
| Advanced | Calibration | `Confirmed` Start + `Read state` + `Stop calibration` | Phases: `idle`, `started`, `stopped` | `keychronCalibration` (`start` / `read` / `stop`); `stop` returns no reply and sets phase `stopped` |
| Advanced | Switch axis | Read-only display | Max travel mm + raw axis byte | Read-only from `kc.axis` |

### 3.5 VIA (`ViaKeyboardPanel.tsx`, `ViaMacroEditor.tsx`, `ViaBackupCard.tsx`)

| Tab | Control / Element | Type | Range / Options / Limits | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Refresh | Button | — | `refresh` -> reads status, VIA definition (`usevia.app` v3/v2 + `localStorage`), layout choices, keymap, custom menus, macros, encoders |
| Buttons | Layer & Layout options | Layer `Segmented` + `definition.labels` switches / `OptionMenu`s | Layers `0..layerCount - 1`; layout options packed into bitfield | `viaSetLayout` packs choices and reads back confirmed layout choices |
| Buttons | Keymap & Encoders | Absolute-positioned `.keyboard-matrix` + Encoder CCW/CW buttons + Group `Segmented` + Keycode buttons | 13 `ViaKeycodeGroupId` groups (`letters`, `numbers`, `symbols`, `function`, `navigation`, `keypad`, `modifiers`, `media`, `special`, `layers`, `macros`, `lighting`, `custom`) | `viaSetKey` / `viaSetEncoder` writes single slot and updates from read-back |
| Buttons | Custom Hex & Compose | Hex `<input>` + Compose (`layerTap`, `modTap`, `mods`) | Hex `0000..FFFF`; Layer `0..min(layerCount, 16) - 1`; Mods (`Ctrl`, `Shift`, `Alt`, `Win`, `R`) + basic key `<= 0xff` | Calls `viaSetKey` / `viaSetEncoder` with parsed or `viaComposeKeycode` output |
| Buttons | Backup & Restore (`ViaBackupCard`) | `Save to file`, `Save as VIA layout`, `Load from file` + inline confirm | Max file size `1,000,000` bytes; validates `openmouse-via-backup` v1 or VIA `.layout.json`, VID:PID, matrix, layer count (`<= 32`), macro count (`<= 64`), encoders (`<= 16`) | `viaRestore` writes keymap, layout options, macros, and encoders, then reloads full VIA workspace |
| Macro | Macro Editor (`ViaMacroEditor`) | Slot `Segmented` + `List`/`Code` mode + action list + `Record` + `Save macros`/`Discard` | Slots `0..macroCount - 1`; actions `text`, `tap`, `down`, `up`, `delay` (`0..VIA_MACRO_MAX_DELAY_MS`, requires protocol `>= VIA_MACRO_DELAY_PROTOCOL`); shared `macros.bufferSize` | `viaWriteMacros` rewrites entire shared macro buffer and re-reads all macros |
| Lighting | Dynamic custom menus | `ViaControl` (`range`, `toggle`, `dropdown`, `color`, `button`) | Driven by `via.menus` and `showIf` conditions (`evaluateViaCondition`); color debounced `300 ms` (2 bytes hue/sat `0..255`) | `viaSetValue` writes custom channel value (retrying once on `exact: true` sliders if board rounds down) and calls `saveCustomChannel` |
| Advanced | Key tester | Read-only live matrix board | Polls `control.probeKeyboardKeys()` every `60 ms` while `workspaceTab === "advanced"` | Read-only switch matrix scan (`readSwitchMatrix`); no busy flag or status text |

### 3.6 Arbiter Studio (`ArbiterKeyboardPanel.tsx`)

| Tab | Control / Element | Type | Range / Options | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Refresh & Reconnect | Buttons | Reconnect shown when `keyboard.faulted === true` | `refresh` / `control.reconnectKeyboard()` |
| Overview | Board profile | `Segmented` (`#arbiter-profile`) | `1..product.profiles` (shown if `product.profiles >= 2`) | `arbiterProfile` (write-only ack; board does not report active profile) |
| Performance | Key travel (`TravelCard`) | `KeyDeck` + `Select all`/`Clear` + 2 `StepperSlider`s | Actuation (`make`) `ARBITER_ACTUATION_RANGE`; Rapid trigger (`break`) `ARBITER_RAPID_TRIGGER_RANGE`; step `0.1 mm` | `arbiterTravel` writes updates and updates state from read-back |
| Buttons | Key bindings (`BindingsCard`) | Layer `Segmented` (Main/FN if `product.layers > 1`) + `KeyDeck` + Category & Keycode `OptionMenu`s + Restore button | 9 `ArbiterKeyCategory` categories (`letters`, `numbers`, `function`, `punctuation`, `navigation`, `modifiers`, `media`, `special`, `onboard`) | `arbiterBindings` writes and updates state from read-back |
| Buttons | SuperTap (`SuperTapCard`) | `SwitchRow` + 2-tile pair picker + `KeyDeck` | Shown when `product.superTap` is true; picking same key swaps the pair | `arbiterUserMode` writes `{ checkFlag }` / `{ keyIndex: [a, b] }` and confirms via read-back |
| Lighting | Lighting (`LightCard`) | `SwitchRow` + Effect `OptionMenu` + Brightness/Speed `StepperSlider`s + Color slot `Segmented` + `ColorPicker` + Apply | `ARBITER_LIGHT_EFFECTS`; Brightness & Speed `0..255` step `1`; color slots from `light.colors` | `arbiterLight` writes on explicit Apply click and confirms via read-back |

### 3.7 Glorious (`GloriousKeyboardPanel.tsx`)

| Tab | Control / Element | Type | Range / Options / Limits | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Allow changes (`#glorious-unlock`) | `SwitchRow` | boolean (persisted in `localStorage`) | `gloriousUnlock`; gates all other controls (`disabled = busy \|\| !workspace.unlocked`) |
| Overview | Profile & Layer | 2 `Segmented` controls | `GLORIOUS_PROFILES` (`3`), `GLORIOUS_LAYERS` (`3`) | `gloriousProfile`, `gloriousLayer` (write-only; updates `localStorage`) |
| Performance | Polling / Debounce / Sleep | `RateSlider` + `Segmented` + `OptionMenu` | Model-specific `gloriousPollingChoices`, `gloriousDebounceChoices` (`ms`), `gloriousSleepChoices` (`minutes`, `255` = Never) | `gloriousPolling`, `gloriousDebounce`, `gloriousSleep` (write-only) |
| Performance | Analog (`model.protocol === "he"`) | `StepperSlider` + `SwitchRow` + `StepperSlider` | Actuation `GLORIOUS_HE_ACTUATION_MM` step `0.1 mm`; Rapid trigger bool; Sensitivity `GLORIOUS_HE_SENSITIVITY_MM` step `0.1 mm` | `gloriousAnalog` (write-only; applies to all keys on active profile/layer) |
| Buttons | Key assignments | Absolute `.glorious-deck` + Action kind `OptionMenu` + sub-pickers + Apply + Reset layer | Kinds: `default`, `disabled`, `key` (+ `Ctrl`/`Shift`/`Alt`/`Win` switches), `media`, `mouse`, `function`, `macro` (if `model.macros`) | `gloriousKeys` (write-only; Fn and knob are locked out) |
| Macro | Macros (`MacrosCard`) | List + Edit/Delete + `New macro` + `MacroEditor` | Max `10` macros (`GLORIOUS_MAX_MACROS`), name max `40` chars, modes `once`/`repeat`/`toggle`, keyboard press/release recorder (`delay` clamped `1..0x7fff ms`) | `gloriousMacroSave`, `gloriousMacroDelete` (write-only; stored in `localStorage`, written to board when assigned to a key) |

### 3.8 SteelSeries (`SteelSeriesKeyboardPanel.tsx`)

| Tab | Control / Element | Type | Range / Options | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Refresh | Button | Disabled while `profile.live === true` | `steelseriesRefresh` -> `readStatus()` (skipped if `profile.live` to preserve live cache) |
| Performance | Key matrix & Trigger | 5-row 68-slot matrix + `Select all`/`Clear` + Actuation `OptionMenu` + Release `OptionMenu` + Sensitivity `<input>` | Actuation `1..40` tenths (`0.1..4.0 mm`); Release mode `0` Off, `2` Rapid Trigger, `3` Key Guard, `4` Raw; Sensitivity `0..255` int | `steelseriesActuation`, `steelseriesRelease`, `steelseriesSensitivity`; updates profile from setter result (`live: true`) |
| Performance | Rapid Tap | `SwitchRow` | boolean (or unavailable message) | `steelseriesRapidTap`; sets `profile.live = true` |
| Lighting | Direct lighting | R, G, B number inputs + Submit | Each channel `0..255` integer | `steelseriesColor` -> `setSolidLighting(r, g, b)` (write-only, `kb.sent`, not saved in profile Save) |
| Profiles | Save on-board profile | Slot `OptionMenu` + 2-step Overwrite/Confirm | Slots `0..profileCount - 1` | `steelseriesSave`: calls `readAnalogProfile(slot)` then `saveProfile()`, overwriting slot |

### 3.9 Razer (`RazerKeyboardPanel.tsx`)

| Tab | Control / Element | Type | Range / Options | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Refresh | Button | — | `razerRefresh` -> `readStatus()` + `readGameModeLed()` |
| Performance | Polling rate | `RateSlider` (`#razer-keyboard-polling`) | `polling.supportedHz` (`RAZER_POLLING_RATE_STANDARD` or `RAZER_POLLING_RATE_EXTENDED`) | `applyKeyboardPolling(hz)` -> `setPollingRate(hz)` + `readPolling()` |
| Performance | Game mode indicator | `Segmented` (`#razer-game-led`) | `0` (`Off`), `1` (`On`); shown if `RAZER_GAME_MODE_LED_SUPPORT.has(productId)` | `razerGameMode` -> `setGameModeLed(enabled)` |
| Lighting | Brightness & Presets | `StepperSlider` (`0..255`, step `1`) + 7 effect buttons | Presets: Off, Spectrum, Wave left (`1`), Wave right (`2`), Breathing, Static white (`255,255,255`), Reactive white (`speed: 1`) | `razerBrightness` re-reads status; `razerEffect` is write-only (`kb.writeOnly`) |

### 3.10 Logitech (`LogitechKeyboardPanel.tsx`, `LogitechGameModePanel.tsx`, `LogitechKeyTrail.tsx`, `LogitechLightingEditor.tsx`, `LogitechOnboardPanel.tsx`)

| Tab | Control / Element | Type | Range / Options / Limits | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Refresh | Button | — | `logitechRefresh` -> `readStatus({ refreshFeatures: true })` |
| Performance | Polling / RT / Key priority | `Segmented` + 2 `SwitchRow`s | `polling.rates` Hz; `rapidTrigger` bool; `keyPriority` bool | `logitechPolling`, `logitechRapidTrigger`, `logitechKeyPriority` -> each re-reads `readStatus()` |
| Lighting | Active lighting & Clusters | `StepperSlider` (brightness) + `LogitechClusterEffects` + `<details>` (cluster presets + RGB `0..255` solid form) | Modes filtered to cluster-supported subset (`Off`, `Static`, `Cycling`, `Wave`, `Breathing single`, `Ripple`); period `1..65535` (`2..200` for Ripple); wave direction (`1`, `3`, `8`, `2`); G915 X TKL per-key effects (`trail`, `aurora`, `circle`) | `logitechBrightness`, `logitechRgbEffect`, `logitechSolidColor`, `logitechZoneColors`, `logitechLiveZones` (streamed) |
| Lighting | Inactivity (`LogitechInactivity`) | Idle cluster editor (`0..100` idle intensity) + `dim`/`off` number inputs | `0..65534` seconds (empty = Never) | `logitechRgbTimers` -> `setRgbTimers` + `readStatus()` |
| Lighting | Zone editor (`LogitechZoneEditor`) | G915 X TKL key grid + aux/numpad LEDs + 9 swatches + `<input type="color">` | Zones `1..254` in `lighting.zones` | `logitechZoneColors` -> `setZoneColors` + `readStatus()` |
| Lighting | Startup (`LogitechStartupEditor`) | Enable checkbox + Primary/Secondary `<input type="color">` | boolean + 2 RGB colors | `logitechStartupLighting` -> `setStartupLighting` + `readStatus()` |
| Game Mode | Disabled keys (`LogitechGameModePanel`) | Interactive G915 TKL + top bar deck + Apply / Clear / Refresh | Factory-blocked keys (`G915_X_TKL_FACTORY_BLOCKS`) locked; selection mirrored in `localStorage` | `logitechGameModeKeys` -> `setGameModeDisabledKeys`, saves browser list on success |
| Profiles | Onboard Memory (`LogitechOnboardPanel`) | Slot `Segmented` + Profile editor + `LogitechOnboardAssignments` + `LogitechOnboardAnimations` + `Activate slot` / `Reload` / `Leave onboard mode` | Profile name max `12` chars; dim/off `0\|1..65534` (`off >= dim`); 4 lighting targets (`keys`, `logo`, `idleKeys`, `idleLogo`); animation slots `0..1` (name ASCII `1..31` chars, circular period `1000..10000 ms`, `LOGITECH_RAINBOW_STEPS` frames); base-layer key remap + 4 modifiers (`Ctrl`/`Shift`/`Alt`/`Meta`) | `logitechOnboardRead`, `logitechOnboardSave` (verifies `revision` read-back & re-activates if active), `logitechOnboardActivate`, `logitechOnboardLeave`, `logitechOnboardAnimationSave` |

### 3.11 MCHOSE (`MchoseKeyboardPanel.tsx` & `MchoseEditors.tsx`)

| Tab | Control / Element | Type | Range / Options / Limits | Write / Read-back Behavior |
| :--- | :--- | :--- | :--- | :--- |
| Overview | Refresh & Factory reset | Refresh button + Scope `Segmented` (`Profile` / `Keyboard`) + 2-step confirm | Resets active profile or entire keyboard | `refresh`; `mchoseReset` followed by `control.reconnectAfterReboot()` (polls `navigator.hid.getDevices()` up to 24 x 500 ms) |
| Overview | Profile, Rename, Export/Import & Presets | `Segmented` + 40-char input + JSON Export/Import + Preset `OptionMenu` (`window.confirm`) | Export requires `128` travel/colors, `4x128` keymap, `32` DKS/ModTap/Toggle slots; Import max `1,000,000` bytes & matching `productId`; 6 presets (`beginner`, `fps`, `extreme`, `office`, `moba`, `fpsBalanced`) | `mchoseProfile`, `mchoseProfileName`, `mchoseImport`; presets call `mchoseTravel` and disable `tachyonMode` if active |
| Performance | Travel & Live Depth (`TravelCard`) | View `Segmented` (`actuation`/`rapid`/`dead`) + `KeyDeck` + quick-select (`All`/`WASD`/`Invert`/`Clear`/`Restore defaults`) + Sliders + Switches | Actuation `MCHOSE_ACTUATION_RANGE` (`MCHOSE_TRAVEL_STEP_MM`); RT `0.01`/`0.005`/`0.001 mm` (`0.005`/`0.001` require `settings.tachyonMode`); Deadzone `MCHOSE_DEADZONE_RANGE`; `watchKeyboardKeys(..., true)` streams depth | `mchoseTravel` (confirmed by read-back); defaults `1.50 mm` act, `0.30 mm` RT, `0.15 mm` deadzones |
| Performance | Response, Polling & Locks | `SwitchRow`s + RT Smart `StepperSlider` + `RateSlider` | `tachyonMode` (disabling resets precision to `0`), `bottomRapidTrigger`, `travelCheck`, `debounce`, `rtSmart` (`MCHOSE_RT_SMART_RANGE`), `pollingRatesHz`, `lockWin`, `macMode` | `mchoseSettings`, `mchosePolling` |
| Buttons | Remap & Key Tester | 4-layer `LayerSwitch` + `KeyDeck` + `ActionPicker` + `Restore layer` (`window.confirm`) + `KeyTestCard` | Layers `0..3` (Win, Win Fn, Mac, Mac Fn); 8 categories (`key`, `shortcut`, `mouse`, `media`, `system`, `special`, `macro`, `disabled`) | `mchoseKeymap`, `mchoseAdvancedClear`; `KeyTestCard` is browser-only (`window` `keydown`/`keyup`) |
| Macro | Macros (`MacroCard`) | Slot/mode `OptionMenu`s + step editor + keystroke recorder + `+ Wait` & mouse click buttons | `MCHOSE_MACRO_COUNT` (`16` shared slots); modes `whileHeld`/`once`/`toggle`; delay `0..65535 ms` | `mchoseMacros` writes all 16 macros and reads back |
| Lighting | Backlight, Side light & Per-key / Gradient | `ZoneEditor` (main + optional side) + `KeyDeck` + `ColorPicker` + `GradientEditor` | Brightness `0..MCHOSE_BRIGHTNESS_MAX` (`%`), Speed `0..MCHOSE_SPEED_MAX`; gradient stops draggable & arrow-nudgeable (`0.01`), angles `0°/90°/45°/315°` | `mchoseLighting`, `mchoseKeyColors` (painting a gradient also switches `main.effect` to `0` Custom if inactive) |
| Advanced | Advanced keys & Calibration | `AdvancedCard` (DKS/Mod-tap/Toggle/Snap Tap/SOCD) + `CalibrationCard` | DKS 4 points `0.1..3.4 mm` step `0.1`; Mod-tap hold `10..2550 ms` step `10`; SOCD rules `0..3`; `32` slots per advanced table | `mchoseAdvanced`, `mchoseAdvancedClear`, `mchosePair`, `mchoseCalibrate` (`start`/`restart`/`end` + `watchKeyboardKeys` progress) |

---

## 4. Modals, Popovers & Sub-Flows

The keyboard workspaces avoid modal dialogs in favor of inline disclosures, two-step confirmation strips, `<details>` panels, and browser file/confirm prompts:

1. **Keycode & Action Pickers**:
   - **Wuque (`KeyboardWorkspaceCards.tsx`)**: Native `<select>` grouped by `WUQUE_KEYCODE_CATEGORIES` (filtering out `triMode`) + `0x`-hex fallback for unrecognized codes.
   - **Keychron (`KeychronRemapCard.tsx`)**: Live text search (`Search keys by name`, space-separated all-words match on `label` + `title`) paired with category filter chips (`pickerCategories`) and a grid of `.keychron-pick` buttons; replacing the sole layer-switching key on a layer halts the write and opens an inline `.keychron-confirm` warning (`Replace anyway` / `Cancel`).
   - **VIA (`ViaKeyboardPanel.tsx`)**: 13-group `Segmented` bar + button grid, custom 16-bit hex `<form>` (`0000..FFFF`), and inline `Combine keys` (`layerTap`, `modTap`, `mods`) builder using `viaComposeKeycode`.
   - **Arbiter (`ArbiterKeyboardPanel.tsx`)**: Cascading Category `OptionMenu` (9 categories) + Keycode `OptionMenu`.
   - **Glorious (`GloriousKeyboardPanel.tsx`)**: Action kind `OptionMenu` + conditional sub-menus (HID usage + 4 modifier `SwitchRow`s, Media, Mouse, Function, or Macro slot).
   - **MCHOSE (`MchoseEditors.tsx`)**: Cascading `ActionPicker` (Category `OptionMenu` + Action `OptionMenu` + 4 modifier toggle chips `Ctrl`/`Shift`/`Alt`/`Win`, dynamically Mac-labeled as `Command`/`Option` on layers `> 1`).
2. **VIA Macro Editor (`ViaMacroEditor.tsx`) & JSON Backup/Restore (`ViaBackupCard.tsx`)**:
   - **Macro List vs Code Mode**: Users can switch between `List` (typed action rows: `text`, `tap`, `down`, `up`, `delay`, plus raw unparsed byte preservation) and `Code` (`<textarea>` parsed live via `parseViaMacroExpression` / serialized via `viaMacroToExpression` with syntax help and QMK docs link).
   - **Live Keystroke Recording**: Captures `window` `keydown`/`keyup` in capture phase (`true`), inserts delays `>= 100 ms` (`RECORD_MIN_GAP_MS`) when protocol `>= VIA_MACRO_DELAY_PROTOCOL`, folds press+immediate release via `viaTidyRecording`, and auto-stops if leaving `list` mode or the `macro` tab.
   - **Backup/Restore Flow**: Export produces `<slug>-keymap.json` (`openmouse-via-backup` v1) or `<name>.layout.json` (VIA format). Import reads `.json` up to `1_000_000` bytes, tries `parseViaBackup` then `viaBackupFromLayoutFile`, validates board VID:PID, matrix dimensions, layer count, and macro slot count (`viaBackupProblem`), and requires clicking `Restore` in `.keyboard-save-confirm` before writing EEPROM.
3. **Keychron Curve Editor, Travel Staging & Calibration (`KeychronKeyboardPanel.tsx`, `KeychronCurveGraph.tsx`)**:
   - **Two-Stage Travel Persistence**: `Write to keyboard` sends RAM travel (`keychronSetTravel`) and displays a warning banner (`kb.keychronUnsaved`) while blocking profile switch/rename until `Save profile` (`keychronSave`) commits to flash.
   - **Interactive SVG Response Curve**: 4 draggable `<circle role="slider">` points in `326x238` SVG coordinates (`LEFT=34, PLOT_W=280, TOP=12, PLOT_H=200`); supports pointer capture drag and keyboard arrow nudge (`1` step, `Shift` = `10` steps), synchronized bidirectionally with the 4-row numeric table and constrained monotonic via `setCurvePoint`.
   - **Calibration**: Inline `Confirmed` prompt (`Start calibration` -> confirm `Start`) transitions phase badge `Not started` -> `Started`; `Read state` / `Stop calibration` control board state.
4. **Logitech Game Mode, Key Trail & Onboard Sub-Flows**:
   - **Game Mode (`LogitechGameModePanel.tsx`)**: Toggles selectable keys (factory blocks remain locked), writes via `logitechGameModeKeys`, and mirrors selection to `localStorage` (`openmouse:logitech:game-mode:<deviceId>`).
   - **Per-Key Live Effects (`LogitechPerKeyEffects.tsx`, `LogitechKeyTrail.tsx`)**:
     - `KeyTrail`: Initializes base zone colors, focuses a hidden `readOnly` capture `<input>`, intercepts `keydown` (excluding `Escape`, `Tab`, `repeat`, or `Ctrl/Meta` chords), maps `event.code` via `g915TrailZoneForCode`, paints `color` via `paintLogitechZones`, and schedules per-zone `setTimeout(duration)` (`50..2000 ms`) to restore `base`. Cleans up all timers and restores base colors on `blur`, `Escape`, or unmount.
     - `CircularRainbow`: Streams `LOGITECH_RAINBOW_STEPS` frames on a timer (`Math.max(100, period / LOGITECH_RAINBOW_STEPS)`) with `wake = false`.
   - **Onboard Memory (`LogitechOnboardPanel.tsx`)**: Inline `<details>` panels for `LogitechOnboardAssignments` (per-key shortcut remapping) and `LogitechOnboardAnimations` (2 onboard slots with fixed per-key paint, Aurora gradient, or Circular Rainbow frames; requires explicit overwrite checkbox if slot already has a name).
5. **MCHOSE Calibration, Factory Reset & Profile Import (`MchoseKeyboardPanel.tsx`)**:
   - **Calibration**: Live `watchKeyboardKeys` subscription renders per-key progress (`done` selected, `down` muted, `pending` swatch). Unmounting mid-calibration automatically runs `endCalibration(session)` (up to 20 retries every `250 ms` if the device is busy).
   - **Factory Reset**: Inline 2-step confirmation followed by `control.reconnectAfterReboot()` polling `navigator.hid.getDevices()` up to `24` times at `500 ms` intervals.
   - **Profile Import**: Inline `.keyboard-save-confirm` after `parseMchoseProfileFile` validates format `openmouse.mchose-profile` v1, matching `productId`, and exact array lengths (`128` travel/colors, `4x128` keymap, `32` DKS/ModTap/Toggle).

---

## 5. State, Data Model & Persistence

### Real TypeScript State & Snapshot Types (`openmouse/src/device/types.ts` & `openmouse/src/device/keyboard-workspace.ts`)

`ControlSnapshot` (`openmouse/src/device/types.ts:245-385`) holds the active keyboard in a single nullable field:
```ts
keyboard: KeyboardView | null; // Populated only while a keyboard device is active; mouse `status` stays null then.
```

Verified types in `openmouse/src/device/types.ts`:
- `KeyboardView` (`types.ts:232-243`):
  ```ts
  export interface KeyboardView {
    family?: "wuque" | "kochi" | "wooting" | "razer" | "logitech" | "steelseries" | "keychron" | "arbiter" | "glorious" | "mchose" | "via";
    faulted?: boolean;
    name: string;
    vendorId: number;
    productId: number;
    identity: KeyboardIdentityView;
    polling: KeyboardPollingView;
    trigger: KeyboardTriggerView;
    workspace: KeyboardWorkspace;
  }
  ```
- `KeyboardIdentityView` (`types.ts:174-183`): `{ boardId: number | null; capabilities: WuqueDeviceFeature | null; brand: string; name: string; firmwareVersion: string | null; appVersion: string | null; pcbVersion: string | null; serial: string | null }`
- `KeyboardPollingView` (`types.ts:185-188`): `{ currentHz: number | null; supportedHz: number[] }`
- `KeyboardTriggerView` (`types.ts:221-230`): `{ matrix: readonly (readonly number[])[]; keys: readonly KeyboardTriggerKey[]; selected: KeyboardKeyRef | null; selectedKeys: readonly KeyboardKeyRef[]; busy: boolean; statusText: string | null }`
- `KeyboardTriggerKey` (`types.ts:199-205`): extends `KeyboardTriggerSettings` (`travelMm`, `rtFirstTouchMm`, `rapidTriggerPressMm`, `rapidTriggerReleaseMm`, `deadBandPressMm`, `deadBandReleaseMm`) with `performance: WuquePerformanceBlock`, `row`, `col`, `keycode`, `keycodeName: string | null`.
- `KeyboardTriggerPatch` (`types.ts:208-214`): `{ travelMm?: number; rapidTriggerPressMm?: number; rapidTriggerReleaseMm?: number; deadBandPressMm?: number; deadBandReleaseMm?: number }`

Verified workspace & adapter contracts:
- `KeyboardWorkspace` (`openmouse/src/device/keyboard-workspace.ts:22-48`):
  - Brand-specific sub-workspaces: `wooting?: KeyboardStatus | null`, `vendorStatus?: KeyboardStatus | null` (Razer, Logitech, SteelSeries, VIA), `logitechOnboard?: LogitechOnboardMemory`, `razerGameModeLed?: boolean | null`, `wootingRgb?: WootingRgbView | null`, `keychron?: KeychronWorkspace | null`, `via?: ViaWorkspace | null`, `systemMode?: "win" | "mac"`, `arbiter?: ArbiterWorkspace | null`, `glorious?: GloriousWorkspace | null`, `mchose?: MchoseWorkspace | null`.
  - Wuque fields: `global: WuqueGlobalState | null`, `lighting: WuqueLightingState | null`, `custom: readonly WuqueLightingLed[]`, `shell: WuqueRgb | null`, `layer: WuqueKeyState | null`, `styles: readonly (WuqueKeyLayoutStyle | null)[]`, `defaults: readonly (WuqueKeyLayoutDefault | null)[]`, `macro: WuqueMacroRead | null`, `higher: WuqueHigherKey | null`, `adc: WuqueAxisReading | null`.
- `KeyboardClient` (`openmouse/src/device/keyboard-client.ts:12-34`):
  - `open()`, `close()`, `readIdentity()`, `command(command: KeyboardCommand): Promise<Partial<KeyboardWorkspace>>`, optional `recoveredWorkspace?()`, `probeKeys?()`, `watchKeys?(listener, depth?)`, `watchBrightness?(listener)`, `readPolling?()`, `setPollingRate?(hz)`, `readTrigger?()`, `writeTrigger?(row, col, patch)`.
- `KeyboardCommand` (`keyboard-workspace.ts:50-78`): Discriminated union of `RazerKeyboardCommand`, `LogitechKeyboardCommand`, `SteelSeriesKeyboardCommand`, `KeychronKeyboardCommand`, `ViaKeyboardCommand`, `ArbiterCommand`, `GloriousCommand`, `MchoseCommand`, Wuque commands (`refresh`, `system`, `sleep`, `shake`, `slot`, `save`, `layer`, `keycode`, `lighting`, `palette`, `correction`, `shell`, `caps`, `custom`, `direct`, `blackout`, `macroRead`, `macroWrite`, `higherRead`, `higherWrite`, `adc`), and Wooting commands (`wootingKeyActuation`, `wootingKeyRapidTrigger`, `wootingRgbApply`, `wootingProfileSwitch`, `wootingAkcItem`, `wootingAnalog`).

### Real Controller Functions (`openmouse/src/device/controller.ts:3905-4128`)
All keyboard UI actions go through these verified exports in `controller.ts`:
- `toggleKeyboardKey(row: number, col: number): void`
- `selectKeyboardKey(row: number, col: number): void`
- `selectAllKeyboardKeys(): void`
- `clearKeyboardSelection(): void`
- `applyKeyboardCommand(command: KeyboardCommand): Promise<void>` (delegates to `runKeyboardCommand(command)`)
- `runKeyboardCommand(command: KeyboardCommand, session?: unknown): Promise<boolean>` (serializes behind `keyboardBusy`, merges `Partial<KeyboardWorkspace>`, handles `recoveredWorkspace?.()`, refreshes trigger/polling on Wuque `slot` or layer-0 `keycode`)
- `paintLogitechZones(session: unknown, colors, wake?: boolean): Promise<void>`
- `keyboardSession(): unknown`
- `reconnectKeyboard(): Promise<void>`
- `reconnectAfterReboot(): Promise<void>`
- `watchKeyboardKeys(listener: (report: KeyboardKeyReport) => void, depth?: boolean): () => void`
- `probeKeyboardKeys(): Promise<readonly number[] | null>`
- `applyKeyboardPolling(hz: number): Promise<void>`
- `applyKeyboardTrigger(patch: KeyboardTriggerPatch): Promise<void>`

### Persistence & Storage Flows
- **Device Flash / EEPROM**:
  - **Immediate / read-back verified**: Wuque `keycode`/`higherWrite`/`macroWrite` (in RAM until `saveScope` flashes `all`/`performance`/`lighting`/`layout`/`higherKey`/`macro`), Wooting per-key/AKC/analog (plus `saveProfile(0x08, active, true)` for RGB), Keychron `keychronSave` / `keychronRemap` / `keychronWriteCurve`, VIA `setKeycode` / `setEncoder` / `setLayoutOptions` / `writeMacros` / `saveCustomChannel`, Arbiter writes, Logitech onboard save, MCHOSE writes.
  - **Staged in RAM then explicitly flushed**: Keychron travel (`keychronSetTravel` -> `keychronSave`), SteelSeries analog edits (`live: true` -> `steelseriesSave`), Wooting RGB (`save: false` -> `save: true`).
  - **Write-only (no hardware read-back)**: Glorious (all settings except unlock), Razer matrix effects, SteelSeries solid color, Logitech live RGB effect / solid color / zone colors, Arbiter profile switch.
- **Browser `localStorage` Keys**:
  - `openmouse.keychronHallEffect` (`"1"` enables experimental Keychron HE detection; `keychron-flag.ts:8`).
  - `openmouse.via-definition.<vendorProductId>` (caches downloaded `usevia.app` v3/v2 JSON definitions for offline fallback; `via-keyboard.ts:21`).
  - `openmouse.glorious.<vidHex>:<pidHex>` (persists `{ unlocked, state }` for write-only Glorious keyboards; `glorious-keyboard.ts:43-44`).
  - `openmouse:logitech:game-mode:<deviceId>` (remembers disabled Game Mode key IDs per Logitech keyboard; `logitech-game-mode-storage.ts:4`).
  - `openmouse.active-device` (shared active device recall; `controller.ts:222`).

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

### Verified Current State in `openmouse-v2`
1. **Protocol Drivers (`openmouse-v2/crates/openmouse-protocol/src/drivers/`)**:
   - `keyboard.rs`: Implements `MchoseKeyboardDriver` (`0x373B` / `"mchose"`, `mchose-keyboard`) and `WuqueKeyboardDriver` (`0x4653` / `"wuque"`, `wuque-keyboard`) over a shared 33-byte placeholder report (`CMD_GET_POLLING = 0x40`, `CMD_GET_ACTUATION = 0x41`, `CMD_GET_PROFILE_COUNT = 0x42`, `CMD_GET_DEBOUNCE = 0x43`, `CMD_SET_* = 0x50..0x53`), exposing only 5 flat controls: `polling_rate`, `actuation` (`0.1..4.0 mm`), `debounce` (`0..20 ms`), `profile` (`0, 1, 2, -1`), and `profile_name` (read-only/unsupported write). Writes are blocked unless `OPENMOUSE_ALLOW_PROVISIONAL=1`. Also includes `validate_keyboard_profile_name` and `validate_profile_json` (`MAX_PROFILE_JSON_BYTES = 1_000_000`).
   - `via.rs`: Implements `ViaKeyboardDriver` (`0xFEED`, `via-keyboard`) with 33-byte VIA raw HID framing (`CMD_GET_PROTOCOL_VERSION = 0x01`, `CMD_GET_KEYCODE = 0x02`, `CMD_SET_KEYCODE = 0x03`, `CMD_RESET_EEPROM = 0x04`, `CMD_GET_KEYMAP_BUFFER = 0x05`, `CMD_SET_KEYMAP_BUFFER = 0x06`). Exposes only `protocol_version` (info) and `reset_eeprom` (button, gated by `OPENMOUSE_ALLOW_PROVISIONAL=1`). Keymap reading/writing, custom UI menus, macros, encoders, and layout options are not exposed in `connect_and_read` / `write_control`.
   - `razer.rs` & `logitech.rs`: Exist for Razer (`0x1532`) and Logitech (`0x046D`), but both are mouse-focused (`is_keyboard()` defaults to `false`, exposing `dpi`, `polling_rate`, `led` / `button.0`). Neither implements keyboard actuation, Game Mode, G915 lighting zones, or Logitech keyboard onboard profiles.
   - **Missing keyboard drivers entirely in v2**: Wooting, Keychron Hall-Effect, Arbiter Studio, Glorious, SteelSeries, Kochi.
2. **Engine & Profiles (`openmouse-v2/crates/openmouse-core/src/`)**:
   - `engine.rs` registers `ViaKeyboardDriver`, `MchoseKeyboardDriver`, and `WuqueKeyboardDriver` in `fresh_driver_for()`, and propagates `DeviceReadout.is_keyboard` through `rpc.rs` (`DeviceSummary`).
   - `profiles.rs:71` explicitly skips keyboards (`if dev.is_keyboard { continue; }`) during automatic game-profile switching.
   - `mock.rs` includes mock `mchose-keyboard` and `via-keyboard` readouts (`OPENMOUSE_MOCK` support).
3. **Desktop UI (`openmouse-v2/crates/openmouse-ui/src/` — built with `rune` and `rune-kit`)**:
   - `shell.rs:97-98` renders `icon_keyboard(...)` in the sidebar device row when `ro.is_keyboard` is true.
   - `device.rs:194` suppresses the mouse `bento_view` when `ro.is_keyboard` is true (`else if tab == "Sensor" && has_dpi_stages && !ro.is_keyboard`).
   - All keyboard controls fall through to the generic `control.rs::render_control(...)` inspector list (`Choice`, `Toggle`, `Number`, `Stepped`, `Info`, `Text`, `Button`), which renders flat 48pt `inspector_row` widgets.
   - **Zero specialized keyboard UI exists in `openmouse-ui`**: there is no interactive keycap matrix/physical deck view, no multi-key selection, no live analog depth/switch-matrix tester, no SVG response curve graph, no per-key RGB/gradient canvas, no macro step/code editor, and no JSON backup/import UI.

### Parity Gap Matrix

| Capability | Original Web App (`openmouse`) | OpenMouse v2 (`openmouse-v2`) | Gap Severity |
| :--- | :--- | :--- | :--- |
| Supported keyboard families | 11 families (`wuque`, `kochi`, `wooting`, `keychron`, `via`, `arbiter`, `glorious`, `steelseries`, `razer`, `logitech`, `mchose`) | 3 provisional drivers (`mchose-keyboard`, `wuque-keyboard`, `via-keyboard`); `razer`/`logitech` are mouse-only | **Critical** |
| Physical / Matrix Keycap Map | Interactive keycap decks for Wuque, Wooting, Keychron, VIA, Arbiter, Glorious, SteelSeries, Logitech, MCHOSE (with multi-select, Shift/Ctrl/Cmd click, WASD/Invert) | None (flat `ControlSpec` rows only) | **Critical** |
| Per-key Hall-Effect Tuning | Actuation, RT press/release, deadzones, precision (`0.001 mm`–`0.1 mm`), strict/continuous RT, switch types, live depth bars | Only single global `actuation` (`0.1..4.0 mm`) & `debounce` on provisional MCHOSE/Wuque drivers | **Critical** |
| Keymap Remapping & Layer Switching | 2–4 layer keymap read/write with categorized pickers, hex/compose, encoder slots, OS `getLayoutMap()` legends, sole-layer-key warnings | `get_keycode`/`set_keycode` helpers exist in `via.rs`, unexposed in UI/controls | **High** |
| Advanced Keys (DKS / Mod-Tap / Toggle / SOCD / Snap Tap / RS) | Full editors on Wuque, Wooting (ARM, 40 slots), MCHOSE (32 slots/table), Arbiter (SuperTap) | None | **High** |
| Macros (Onboard & Code/Recorder) | Wuque (16 slots), VIA (List + QMK Code + Recorder), Glorious (10 slots), MCHOSE (16 shared slots + Recorder) | None | **High** |
| Keyboard Lighting & Per-Key RGB | Wuque 135-LED/palette/direct, Wooting multi-layer ARM RGB, VIA dynamic menus, Logitech clusters/G915 zones/KeyTrail, MCHOSE zones + gradient editor | None | **Medium** |
| Backup / Import / Calibration / Diagnostics | VIA `.json`/`.layout.json` backup/restore, MCHOSE profile JSON export/import, Keychron SVG curve & calibration, Wuque Hall ADC, VIA switch tester | `validate_profile_json` helper in `keyboard.rs`; no UI or HID calibration/ADC flow | **Medium** |

### Phased Implementation Blueprint (All New v2 Modules Marked `(proposed)`)

1. **Phase 1 — Protocol Foundation & Safe VIA / Keyboard Readouts (`openmouse-protocol`)**:
   - Extend `via.rs` and add `openmouse-protocol/src/keyboard/` `(proposed)` submodules for VIA keymap/encoder/macro/custom-UI buffer RPCs and definition schema loading (cached locally under XDG data/config dir rather than `localStorage`).
   - Replace provisional `CMD_GET_*` placeholders in `keyboard.rs` with hardware-verified Wuque (`wuque.rs` `(proposed)`) and MCHOSE (`mchose.rs` `(proposed)`) sub-protocols, keeping `OPENMOUSE_ALLOW_PROVISIONAL` guards for unverified families (`keychron.rs` `(proposed)`, `glorious.rs` `(proposed)`, `steelseries.rs` `(proposed)`).
   - Add keyboard capability detection to `razer.rs` and `logitech.rs` (`is_keyboard()` when matching keyboard PIDs / HID++ features) plus dedicated `wooting.rs` `(proposed)`, `arbiter.rs` `(proposed)`, and `kochi.rs` `(proposed)`.
2. **Phase 2 — Daemon & IPC Extensions (`openmouse-core` / `openmouse-daemon`)**:
   - Extend `ControlKind` / `DeviceReadout` or add a typed keyboard workspace payload in `openmouse-core/src/rpc.rs` (`KeyboardWorkspaceState` `(proposed)`) for matrix dimensions, physical layout geometry, multi-layer keymaps, per-key travel arrays, macros, and live key-depth/matrix streaming events.
   - Add mock keyboard fixtures in `openmouse-protocol/src/mock.rs` covering matrix, keymap, travel, and fault/disconnected negative states so `cargo test --workspace` verifies keyboard IPC end-to-end.
3. **Phase 3 — `rune` / `rune-kit` Keyboard Workspace Views (`openmouse-ui`)**:
   - Add `openmouse-ui/src/view/keyboard_panel.rs` `(proposed)` routed from `device.rs` when `ro.is_keyboard` is true, organizing tabs (`Device`, `Performance`, `Buttons`, `Macros`, `Lighting`, `Profiles`, `Lab`).
   - Build reusable `rune` primitives: `keyboard_deck.rs` `(proposed)` (interactive layout/matrix renderer with multi-select, depth overlay, and per-key badges), `key_picker.rs` `(proposed)` (searchable/categorized QMK/HID keycode + modifier/layer-tap composer), `curve_plot.rs` `(proposed)` (4-point Keychron response curve reusing `dpi_curve.rs` patterns), and `macro_editor.rs` `(proposed)` (step list + code/expression editor + live capture).
4. **Phase 4 — Brand Specialized Panels, Diagnostics & Backup Flows (`openmouse-ui`)**:
   - Implement per-family views inside `openmouse-ui/src/view/keyboard/` `(proposed)`: `wooting.rs`, `keychron.rs`, `via.rs`, `mchose.rs`, `logitech.rs` (Game Mode + onboard slots + zone painter), `arbiter.rs`, `glorious.rs`, `steelseries.rs`, `razer.rs`, and `kochi.rs`.
   - Wire native file dialogs / JSON import-export for VIA keymaps (`.json` / `.layout.json`) and MCHOSE profiles (`validate_profile_json`), plus live calibration / Hall ADC / switch-matrix tester panels in Hardware Lab (`lab.rs`).
