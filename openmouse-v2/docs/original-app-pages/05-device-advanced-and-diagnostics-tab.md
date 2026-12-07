# Device Workspace: Advanced, Brand-Specific & Diagnostics Tab — Specification

## 1. Page Overview & Entry Points

In the original OpenMouse web application (`https://control.openmouse.app/`, observed live at `BETA · v2.0.052`), the device workspace organizes device controls across `WORKSPACE_TAB_ORDER` (`openmouse/src/device/types.ts`): `"overview"`, `"performance"`, `"buttons"`, `"macro"`, `"lighting"`, `"receiver"`, `"profiles"`, and `"advanced"`.

Although the **Advanced** tab (`#workspace-tab-advanced`) is always kept visible in `availableWorkspaceTabs` (`openmouse/src/features/devices/workspace-tabs.ts`), the controls inside it—and across the sibling tabs driven by `AdvancedCards.tsx`, `AtkCards.tsx`, `AsusCards.tsx`, `MchoseEditors.tsx`, and `Diagnostics.tsx`—are dynamically gated by a two-stage pipeline:

1. **Driver Trait Resolution (`traitsFor(status)` in `openmouse/src/device/traits.ts`)**:
   - Resolves `familyOf(status)` via `status.ui?.family ?? BY_BRAND[status.brand] ?? status.brand.toLowerCase()`, merging `BY_FAMILY[family]` into a `DriverTraits` object (`advancedSection`, `signal`, `sleep`, `debounce`, `eggControls`, `eggFamily`, `directMode`, `ninjutso`, `teevolution`, `finalmouse`, `logitech`).
   - Applies overrides:
     - `advancedSection`: `traits.advancedSection || egg || ui?.showAdvancedSection === true` (for example, Razer has no `BY_FAMILY` entry and enters via `ui.showAdvancedSection`).
     - `eggControls`: enabled if `"egg-op1"` or `status.brand === "Endgame Gear" && Array.isArray(status.eggCpiStages)`.
     - `signal`: suppressed if `ui?.hideSignalCard === true`.
     - `sleep`: suppressed if `ui?.hideSleepCard === true`.
     - `debounce`: also enabled when `family === "attackshark" && status.debounceMs != null`.
2. **Per-Card Availability (`computeCardAvailability(snapshot)` in `openmouse/src/features/devices/cards/availability.ts`)**:
   - Evaluates 60 boolean flags in `CardAvailability` against `snapshot.status`, `snapshot.traits`, `snapshot.capabilities`, `snapshot.preferences`, and `snapshot.devices`, memoized per snapshot reference in `lastAvailability = new WeakMap()`.
   - When `ui?.receiverOnly === true` (`mouseDisconnected`), mouse-resident controls (`debounce`, `sleep`, `processing`, `onboardProfiles`, `buttonMapping`, `asusButtons`) are hidden while receiver-only cards (`signal`, `dongleLed`, `incott`, `atkReceiver`, `atkF1Dongle`, `lunafuryReceiverLight`) remain eligible.
3. **Workspace Routing (`Workspace` in `openmouse/src/features/devices/OverviewPage.tsx`)**:
   - Mounts cards into tab-specific groups (`performance`, `macro`, `advanced`, `lighting`) plus dedicated panels (`showLogitechDetails`, `showMxMaster`, `showDiagnostics`, `testing-note`).
   - When `gameProfile === true` (editing a profile on the Games page), `device = false`, hiding hardware-management cards (`SignalCard`, `KeychronResetCard`, `KeychronPairingCard`, `PowerSettingsCard`, `SurfaceCalibrationCard`, `LunaFuryReceiverLightCard`, `DongleLedCard`, `AtkReceiverCard`, `LogitechDetails`, `Diagnostics`, and the `.testing-note` banner).
   - When `status.ui?.powerOverview === true`, `DpiLightingCard` and `SleepCard` move from `lighting` / `advanced` to `OverviewContent` (`#power-overview-settings`).

### Live `Attack Shark R1` (`v2.0.052`) vs Feature-Rich & Brand Mice
- **Live `Attack Shark R1` (screenshot `02-device-tab-advanced.png` & `live-walkthrough.md`)**: On the live connected wireless `Attack Shark R1`, the **Advanced** tab renders only:
  1. The `.testing-note` banner: **"Development testing"** — *"Record the device identifier, protocol version, and any failing setting in the issue or pull request. Do not use factory reset during initial testing."*
  2. The collapsed `Diagnostics` section (`DEVELOPMENT / Diagnostics`), containing `overview` metadata, `Download diagnostics`, `Reads`, and `Raw snapshot`.
  (Any `SleepCard` or `SignalCard` is absent when `hideSleepCard` / `signal` trait flags are unset or false for that unit's `ui` configuration, and `Attack Shark R1` has no brand-specific `AdvancedCards` / `AtkCards` fields populated.)
- **Feature-Rich & Brand-Specific Mice / Keyboards**: Unlock dedicated card families across `advanced`, `performance`, `buttons`, `macro`, `lighting`, and `profiles` tabs (e.g., Endgame Gear OP1/XM2 v1/v2, Finalmouse ULX/SLX, Razer Viper V3/Mini, Logitech HID++ & MX Master, Ninjutso, Incott, Teevolution, Pulsar Pro, LunaFury, ATK/VXE R1/F1, ASUS Harpe Ace Mini, K-snake/Noir M2-NEX, Xiaomi, WALLHACK M-001, LEOBOG GM3, Keychron Nape/8K, and MCHOSE keyboards via `MchoseEditors.tsx`).

### Global Settings Toggles Affecting These Views (`openmouse/src/features/settings/interface-preferences.ts` & `InterfaceSettings.tsx`)
- **Advanced editors** (`preferences.expandSections`, default `false`): Controls whether `Collapsible` containers begin expanded on load for `LogitechDetails` (`Diagnostics.tsx`), `EggPollingCard`, `EggCpiCard`, and `EggButtonCard` (`AdvancedCards.tsx`).
- **Experimental controls** (`preferences.showExperimental`, default `true`): Gates `has.eggPolling` (`EggPollingCard` in `availability.ts:263`), showing or hiding the raw 8K polling divider (`1..255`).
- **Instant flash** (`preferences.instantFlash`, default `false`): When enabled (and not overridden by `manualFlashBatch` or `gameProfileDraft`), `stageChange()` in `controller.ts` queues an automatic `flashPendingChanges()` instead of holding edits in the staged Apply bar.

---

## 2. Visual Layout & Hierarchy

### Advanced Tab Layout (`OverviewPage.tsx`)

```
+-----------------------------------------------------------------------------------+
| DeviceHero: Model Name · Connected · Wireless/Wired · Battery %                   |
| Workspace Tabs: [Overview] [Performance] [Buttons] [Macro] [Lighting] [Advanced]  |
+-----------------------------------------------------------------------------------+
| (Logitech only, !gameProfile)                                                     |
| +-------------------------------------------------------------------------------+ |
| | #logitech-device-details (Collapsible: "LOGITECH HID++ / Device details")     | |
| | Mode | Active profile | Profile format | Model ID | Unit ID | Transport IDs.. | |
| +-------------------------------------------------------------------------------+ |
|                                                                                   |
| (MX Master / Haptic / MagSpeed / Easy-Switch devices)                             |
| +-------------------------------------------------------------------------------+ |
| | #logitech-mx-master-settings (.settings-grid.card-flow)                       | |
| | [HapticsCard] [WheelCard] [DeviceNameCard] [EasySwitchCard]                   | |
| +-------------------------------------------------------------------------------+ |
|                                                                                   |
| (All eligible advanced cards, wrapped in slotCards(advanced))                     |
| +-------------------------------------------------------------------------------+ |
| | #pulsar-advanced (.device-data.card-flow[.egg-advanced-layout])               | |
| | [SignalCard] [SleepCard] [LightingCard(advanced)] [KeychronResetCard]         | |
| | [KeychronPairingCard] [LowPowerCard] [PowerSettingsCard]                      | |
| | [SurfaceCalibrationCard] [PerfectPollingCard] [FinalmouseCard]                | |
| | [FinalmouseProfilesCard] [IncottCard] [LunaFuryReceiverLightCard]             | |
| | [DongleLedCard] [AtkReceiverCard] [AtkDongleCard]                             | |
| +-------------------------------------------------------------------------------+ |
|                                                                                   |
| (!gameProfile)                                                                    |
| +-------------------------------------------------------------------------------+ |
| | aside.testing-note: "Development testing — Record the device identifier..."   | |
| +-------------------------------------------------------------------------------+ |
|                                                                                   |
| (!gameProfile)                                                                    |
| +-------------------------------------------------------------------------------+ |
| | #device-debug-details (Collapsible: "DEVELOPMENT / Diagnostics")              | |
| | Driver | VID / PID | Build | Last command | Last error                        | |
| | [Download diagnostics]  [Verify profile format (Logitech only)]  Status       | |
| | > Reads (collapsible <pre>)                                                   | |
| | > Raw snapshot (collapsible <pre>)                                            | |
| +-------------------------------------------------------------------------------+ |
+-----------------------------------------------------------------------------------+
```

### Complete Exported Component & Card Catalog

#### A. `AdvancedCards.tsx` — All 31 Exported Functions
Every exported function in `openmouse/src/features/devices/cards/AdvancedCards.tsx` is listed below, grouped by subsystem and mapped to its mounted workspace tab:

| # | Exported Function | Mounted Tab (`OverviewPage.tsx`) | Subsystem / Brand | Purpose |
| :--- | :--- | :--- | :--- | :--- |
| 1 | `SignalCard` | `advanced` | Receiver / RF | Read-only wireless signal strength (`0..4` -> `"/4"` + quality word or unavailable). |
| 2 | `DongleLedCard` | `advanced` | Receiver / RF | Generic boolean switch toggling the wireless receiver LED (`dongle-led`). |
| 3 | `SleepCard` | `advanced` (or `overview` if `powerOverview`) | Power / Sleep | Auto-sleep timeout (`OptionMenu` or Keychron `hh:mm:ss` picker), optional off switch, plus `Deep sleep` (`1..60` min) when `deepSleepMinutes != null`. |
| 4 | `LowPowerCard` | `advanced` | Power / Sleep (Razer) | Low-battery power-saving threshold `%`, disabled above `lowPowerPollingCeiling` Hz. |
| 5 | `PowerModeCard` | `performance` | Power / Sleep | Segmented selector for device `powerModes` (e.g. LP / HP / Corded). |
| 6 | `DebounceCard` | `buttons` | Switch / Debounce | Switch debounce (`0..20` ms slider + on/off toggle for ATK F1; `OptionMenu` for other drivers). |
| 7 | `ProcessingCard` | `performance` | Sensor Processing | Teevolution/generic sensor mode (`Eco`/`High`/`Ultra`), Motion Sync, Angle Snapping, Ripple Control, ATK scroll anti-mistouch, Performance/Competitive mode, Hyper/High-speed mode, Turbo mode, Button combos, Ultra long range, Angle tuning (`-30°..+30°` or locked ATK rotation), Teevolution performance duration. |
| 8 | `KsnakeScrollCard` | `buttons` | Scroll / Wheel | Wheel scroll direction (`Forward` / `Reverse`) for K-snake, Noir, and Keychron 8K + OS mouse settings link. |
| 9 | `DpiLightingCard` | `lighting` (or `overview` if `powerOverview`) | Lighting / Indicator | Teevolution / `ui.dpiLighting` DPI indicator LED effect (`Off`/`Steady`/`Breathing`), brightness slider, speed slider, and indicator auto-sleep timeout. |
| 10 | `NinjutsoSensorCard` | `performance` | Brand: Ninjutso | System mode segmented control (`ninjutsoSystemModes`) and Optical Engine (`Standard` / `Burst`). |
| 11 | `NinjutsoClickCard` | `performance` | Brand: Ninjutso | `HyperClick` toggle and `Slam-Click` (`Low` / `Medium` / `High`) segmented selector. |
| 12 | `IncottCard` | `advanced` | Brand: Incott | Receiver LED mode (`0..2`) and hardware rapid-fire (`incottFireKeyTimes`: Hold/`1`/`2`/`3` + `incottFireKeyIntervalMs`: `0..255` ms). |
| 13 | `FinalmouseCard` | `advanced` | Brand: Finalmouse | Dongle LED mode, Tournament scroll lock mode, and Passthrough window (`100` ms – `1.5` s). |
| 14 | `TmrDsCard` | `buttons` | Brand: Finalmouse SLX | Starlight X TMR-DS actuation editor: Both/Independent mode, Mechanical vs TMR Analog click mode, release point (`Normal`/`Early`/`Late`), actuation (`0.01..0.40 mm`), rapid-trigger sensitivity (`µm`), Smart Rapid Trigger status. |
| 15 | `PerfectPollingCard` | `advanced` | Brand: Finalmouse SLX | Display-only status card confirming fixed `250 µs (.25 ms)` end-to-end PerfectPolling pipeline. |
| 16 | `FinalmouseProfilesCard` | `advanced` | Brand: Finalmouse SLX | Onboard profile switcher, per-profile enable/disable switches (bitmask), and inline profile rename (`maxLength={31}`). |
| 17 | `EggFilterCard` | `performance` | Brand: Endgame Gear | Slamclick filter, Motion-jitter filter, and Sensor glass mode switches. |
| 18 | `EggSpdtCard` | `buttons` | Brand: Endgame Gear | Left/Right GX switch SPDT mode (`Off`, `GX Safe`, `GX Speed`). |
| 19 | `EggV2SensorCard` | `performance` | Brand: Endgame Gear v2 | Raw signed byte angle tuning (`-127..+127` + Apply), Force max sensor FPS switch, Disable LED on lift-off switch. |
| 20 | `EggHandedCard` | `buttons` | Brand: Endgame Gear | Left-handed mode toggle (swaps primary left/right buttons and resets custom mapping on them). |
| 21 | `EggPollingCard` | `performance` (Experimental) | Brand: Endgame Gear | Collapsible `EXPERIMENTAL` raw 8K polling divider (`1..255`, displays `8000 / divider Hz`). |
| 22 | `EggCpiCard` | `performance` | Brand: Endgame Gear | Collapsible `SENSOR / CPI stages` editor: active stage count (`1..4`), per-stage X/Y CPI with `Separate X/Y` checkbox and Apply button. |
| 23 | `EggButtonCard` | `buttons` | Brand: Endgame Gear | Collapsible `BUTTONS / Multiclick and mapping`: per-button multiclick debounce (`0..25` ms, disabled when GX SPDT active) and action mapping dropdown. |
| 24 | `RazerButtonCard` | `buttons` | Brand: Razer | Normal / Hypershift layer toggle, per-control action dropdowns, toggle controls (`Hypershift`/`DPI` enable/disable), and live keyboard shortcut capture (`Keyboard shortcut…`). |
| 25 | `PulsarProCard` | `profiles` | Brand: Pulsar Pro | Wheel acceleration toggle, Angle tuning (`-30°..+30°`), and Onboard profile (`1..6`). |
| 26 | `OnboardProfileCard` | `profiles` | Profiles (Shared) | Brand-agnostic onboard profile selector (`1..profileCount`, with optional `profileNames`), hosting `ProfileOperationsSection` as `children` for ASUS. |
| 27 | `KsnakeMacroCard` | `macro` | Macros (K-snake / Noir) | 32-slot macro builder with live keyboard+mouse recorder, `Fast`/`Recorded`/`Fixed` timing modes, manual step table, and Clear/Save. |
| 28 | `XiaomiMacroCard` | `macro` | Macros (Xiaomi) | Per-button (8 buttons) editor switching between `Custom combo` (8-modifier bitmask + HID key) and `Macro` (live keyboard recorder, `No delay`/`With delay`, manual event list). |
| 29 | `WallhackMacroCard` | `macro` | Macros (WALLHACK M-001) | 4-slot onboard macro editor (up to 30 steps/slot; `keyDown`, `keyUp`, `buttonDown`, `buttonUp`, `wheel`, `wheelReset`, `move` X/Y delta). |
| 30 | `LeobogMacroCard` | `macro` | Macros (LEOBOG GM3) | Write-only macro builder with slot naming (`maxLength={16}`), live keyboard+mouse recorder, manual step table, and per-slot draft memory. |
| 31 | `ButtonMappingCard` | `buttons` | Buttons (Shared) | Generic `buttonMappings` -> `buttonOptions` mapper with Rival 650 diagram/key groups, Keychron left-click lock switch, M2-NEX profile buffering, and factory default reset. |

#### B. `AtkCards.tsx` — All 6 Exported Cards (`openmouse/src/features/devices/cards/AtkCards.tsx`)
1. `AtkProfileCard` (`profiles` tab): Segmented bank selector (`1..atkProfileCount`) with immediate readback.
2. `AtkButtonCard` (`buttons` tab): Per-button onboard assignments (`ATK_R1_BUTTON_ACTIONS` + `Macro 1..N` bindings) with EEPROM address tooltips and checksum validation.
3. `AtkMacroCard` (`macro` tab): VXE R1 macro editor with button selector, slot selector, start mode (`Stop immediately`, `Repeat until any key press`, `Repeat until same key press`), live keyboard/mouse/wheel recorder, manual step rows, `Read from mouse`, `Clear slot`, and `Save macro`.
4. `AtkReceiverCard` (`advanced` tab): Displays receiver online status, model, `RF identifier`, `Pairing state`, and a two-step pairing flow for VXE R1 SE+ (`atkR1SePlusPairingAvailable`).
5. `AtkSensorCard` (`performance` tab): `Sensor Sampling Rate` segmented control (`Basic Mode`, `ATK Shard Competitive Firmware`, `ATK Shard Competitive Firmware MAX`, gated by `noAthleticsMax`).
6. `AtkDongleCard` (`advanced` tab): Write-only 8K receiver `Dongle LED` effect segmented control (`Off`, `Connection & polling rate`, `Battery status`, `Battery warning`).

#### C. `AsusCards.tsx` — All 8 Exports (`openmouse/src/features/devices/cards/AsusCards.tsx`)
1. `PowerSettingsCard` (`advanced` tab): ASUS `Battery` card with `Battery warning` (`Off`, `10%`–`50%`), `Sleep mode` (`sleepMinutes` + `Never`), `Full charge lighting` toggle, and optional inline `ResetButton`/`ResetConfirm`.
2. `SurfaceCalibrationCard` (`advanced` tab): Manual figure-eight SVG calibration guide (`10 cm`), browser-local calibration record timestamp + `Clear record`, `Copy calibration data` JSON button, `Developer details` raw hex bytes, `Calibration notes` modal trigger, `Start calibration`, and embedded `LiftOffDistance` selector.
3. `ProfileOperationsSection` (embedded in `OnboardProfileCard` on `profiles` tab): `Copy profile X to Y`, `Restore profile`, `Restore all profiles` with inline `ResetConfirm` panels, Aura Sync notice, and `ProfileScopeLegend` (`Per profile` vs `Device-wide` breakdown).
4. `asusLightingExtras`: Injects `powerSwitch: true`, `rememberEffect: true`, `profileLightingDefaults`, `presets`, and `customSlots` into `LightingCard` for Harpe Ace Mini.
5. `resetAsusPerformancePage`: Restores Harpe Ace Mini DPI stages, active stage (`3`), polling rate, angle snapping (`false`), and angle tuning (`0`).
6. `resetAsusPowerPage`: Restores Harpe Ace Mini sleep minutes, low-battery warning, and full-charge lighting.
7. `firmwareManifestEntries`: Supplies `HARPE_ACE_MINI_FIRMWARE` manifest entry.
8. `hasAsusPageDefaults`: Returns `isHarpeAceMini(snapshot)` to enable page reset buttons.

#### D. `MchoseEditors.tsx` — All 11 Exports (`openmouse/src/features/devices/cards/MchoseEditors.tsx`)
> **Scope Note**: Unlike the mouse cards above, `MchoseEditors.tsx` is rendered inside the **keyboard workspace** (`KeyboardPanel.tsx`), not the mouse `Workspace` in `OverviewPage.tsx`.

- **Top-level Editor Cards (6)**:
  1. `RemapCard`: 4-layer (`Win`, `Win Fn`, `Mac`, `Mac Fn`) visual key remap editor with `Restore this layer` and `Restore key`.
  2. `AdvancedCard`: Per-key analog/advanced binding editor supporting `DKS` (`DksEditor` 4-point actuation/zone hold matrix `0.1–3.4 mm`), `Mod-tap` (`10–2550 ms`), `Toggle`, `Rapid Snap` (`snapTap`), and `SOCD` (4 priority rules: Last/First/Second/Cancel).
  3. `KeyTestCard`: Browser-local live keyboard tester lighting up `KeyDeck` keys by active layer usage and logging last 12 key-down/up events.
  4. `MacroCard`: Multi-slot keyboard macro editor (`While held`, `Once`, `Toggle`) with live key recorder, `Add delay` (`100 ms`), quick mouse click insertion (`Left`/`Right`/`Middle`), and `Apply`.
  5. `LightingCard`: Dual-zone (`Backlight` and optional `Side light`) effect, brightness (`0..MCHOSE_BRIGHTNESS_MAX`), speed (`0..MCHOSE_SPEED_MAX`), reverse direction, rainbow toggle, and `ColorPicker`.
  6. `KeyColorCard`: Per-key RGB painter with `Select all`, `Clear selection`, `Reset selected`, `Reset all`, `ColorPicker`, and multi-stop `GradientEditor` (`0°`/`90°`/`45°`/`315°` angles).
- **Reusable UI Subcomponents (2)**: `KeyDeck` (renders physical keyboard rows with depth fill and RGB swatch dots) and `ActionPicker` (category + action + modifier chip selector).
- **Layout & Label Helpers (3)**: `keyRows`, `keycapLabel`, `deckLabel`.

#### E. `Diagnostics.tsx` — All 2 Exported Components (`openmouse/src/features/devices/Diagnostics.tsx`)
1. `LogitechDetails`: Collapsible `"LOGITECH HID++ / Device details"` card listing 8 read-only device attributes (`Mode`, `Active profile`, `Profile format`, `Model ID`, `Unit ID`, `Transport IDs`, `Advertised polling`, `DPI axes`).
2. `Diagnostics`: Collapsible `"DEVELOPMENT / Diagnostics"` card displaying overview key-value pairs, `Download diagnostics`, `Verify profile format` (when `snapshot.captureAvailable`), download status, expandable `Reads` trace, and expandable `Raw snapshot` JSON viewer.

#### F. Sibling Cards Mounted on the `advanced` Tab by `OverviewPage.tsx`
In addition to the files above, `Workspace` in `OverviewPage.tsx` mounts these cards into the `advanced` tab when their device traits/fields are present:
- `LightingCard` (`variant="advanced"`, gated by `has.lightingAdvanced`).
- `KeychronResetCard` and `KeychronPairingCard` (`KeychronMouseCards.tsx`).
- `LunaFuryReceiverLightCard` (`LunaFuryCards.tsx`, gated by `has.lunafuryReceiverLight`).
- `MxMasterCards` (`MxMasterCards.tsx`: `HapticsCard`, `WheelCard`, `DeviceNameCard`, `EasySwitchCard`).

---

## 3. Complete Controls & Interactions Inventory

> **Write Behavior Note**: In `controller.ts`, controls calling `stageChange()` are **Staged** (added to `pendingChanges`, highlighted with `.is-staged` / `data-pending-key`, and committed when the user clicks Flash/Apply—or written on the next event-loop tick if `Settings -> Instant flash` is enabled). Controls calling `async` client methods directly are **Immediate**.

### 3.1 Power, Sleep & Low-Power

| Card (`Component`) | Control Label / ID | Type / Range / Options | Capability Gate (`availability.ts` / `OverviewPage.tsx`) | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `SleepCard` | `Auto sleep` switch (`#sleep-toggle`) | Toggle (`On` / `Off`, writes `lastSleepSeconds` or `WLMOUSE_SLEEP_NEVER`) | `has.sleep` AND `traits.directMode && capabilities?.canDisableSleep === true` | Staged (`sleep`) |
| `SleepCard` | `Auto sleep timeout` (`#sleep-select`) | `OptionMenu`: `PULSAR_SLEEP_OPTIONS` (`10s`–`30m`), or `capabilities.sleepOptions` (default `[10, 30, 60, 300, 600, 1800]`), or `capabilities.razerSleepOptions`, or `teevolutionProfile.sleepOptions` | `has.sleep` (`!powerOverview` for `advanced` tab; `powerOverview` moves to Overview) | Staged (`sleep`) |
| `SleepCard` | Keychron Nape time picker (`#sleep-hours`, `#sleep-minutes`, `#sleep-seconds`) | Numeric inputs (`h`: `0..KEYCHRON_SLEEP_MAX_HOURS`, `m`: `0..59`, `s`: `0..59`; min total `KEYCHRON_SLEEP_MIN_SECONDS` = 60s) | `has.sleep` AND `status.ui?.family === "keychron-nape"` | Staged on blur/Enter (`sleep`) |
| `SleepCard` | `Deep sleep` (`#deep-sleep-select`) | `OptionMenu`: `1`–`60` minutes (`sleepLabel((i + 1) * 60)`) | `has.sleep` AND `status.deepSleepMinutes != null` | Staged (`deep-sleep`) |
| `LowPowerCard` | `Low power mode` (`#low-power-select`) | `OptionMenu`: `capabilities.razerLowPowerOptions` (`%`); disabled if `pollingRateHz > lowPowerPollingCeiling` | `has.lowPower` (`host && razerLowPower`) | Staged (`low-power`) |
| `PowerModeCard` | `Performance mode` (`#power-mode-settings`) | `Segmented`: `status.powerModes` | `has.powerMode` (`host && Boolean(status.powerModes?.length)`) | Staged (`applyPowerMode`) |
| `PowerSettingsCard` (`AsusCards.tsx`) | `Reset` (`ResetButton` + `#power-reset-confirm`) | Inline confirmation resetting sleep, low-battery warning, and full-charge lighting | `status.ui?.powerSettings != null` AND `hasAsusPageDefaults` (Harpe Ace Mini) | Staged (`power-config`) |
| `PowerSettingsCard` | `Battery warning` (`#power-low-battery-select`) | `OptionMenu`: `settings.lowBatteryWarnings` (`0` = `"Off"`, else `${value}%`) | `status.ui?.powerSettings != null` (`!gameProfile`) | Staged (`power-config`) |
| `PowerSettingsCard` | `Sleep mode` (`#power-sleep-select`) | `OptionMenu`: `settings.sleepMinutes` (minutes) + `0` (`"Never"`) | `status.ui?.powerSettings != null` (`!gameProfile`) | Staged (`power-config`) |
| `PowerSettingsCard` | `Full charge lighting` (`#power-full-charge-toggle`) | `SwitchButton` (`boolean`) | `status.ui?.powerSettings != null` (`!gameProfile`) | Staged (`power-config`) |
| `KeychronResetCard` (`KeychronMouseCards.tsx`) | `Factory reset` | Danger button (`om-btn is-danger`) | `status.keychronMouse?.factoryReset === true` (`!gameProfile`) | Staged (`keychron-reset`) |

### 3.2 Receiver, RF, Dongle LED & Pairing

| Card (`Component`) | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `SignalCard` | `Signal strength` (`#signal-output`, `#signal-detail`) | Read-only `<output>`: `"—"` or `"${strength}/4"` (`Very weak`..`Excellent`) | `has.signal` (`host && traits.signal && !hideSignalCard`) | Read-only |
| `DongleLedCard` | `Dongle LED` (`#dongle-led-toggle`) | `SwitchButton` (`boolean`) | `has.dongleLed` (`typeof status.dongleLedEnabled === "boolean"`, `!gameProfile`) | Staged (`dongle-led`) |
| `AtkReceiverCard` (`AtkCards.tsx`) | `Receiver` info rows + Pairing flow (`#atk-receiver-status`) | Read-only `Mouse online`/`Mouse offline`, Model, `RF identifier`, `Pairing state`; 2-step inline pairing prompt (`Ready, start pairing` / `Cancel`) | `has.atkReceiver` (`status.atkReceiver !== undefined`, `!gameProfile`; pairing button gated on `atkR1SePlusPairingAvailable`) | Immediate (`pairAtkR1SePlusReceiver()`) |
| `AtkDongleCard` (`AtkCards.tsx`) | `Dongle LED` (`#atk-dongle-light`) | `Segmented`: `0` (`Off`), `1` (`Connection & polling rate`), `2` (`Battery status`, default), `3` (`Battery warning`) | `has.atkF1Dongle` (`status.atkSensorMode != null`) | Staged (`selectAtkDongleLight`) |
| `KeychronPairingCard` (`KeychronMouseCards.tsx`) | `Pairing shortcut` | 5 `SwitchRow` toggles (`Left`, `Middle`, `Right`, `Forward`, `Back`; enforces `1..3` buttons selected) | `status.keychronMouse?.pairing != null` (`!gameProfile`) | Staged (`keychron-pairing`) |
| `LunaFuryReceiverLightCard` (`LunaFuryCards.tsx`) | `Receiver lighting` (`#lunafury-receiver-light-select`) | `OptionMenu`: `2` (`Mixed mode`), `6` (`Battery mode`), `11` (`DPI mode`), `0` (`Off`) | `has.lunafuryReceiverLight` (`!gameProfile`, `!gameProfileDraft`) | Staged (`lunafury-receiver-light`) |

### 3.3 Debounce, Switch, Scroll, Calibration & Sensor Processing

| Card (`Component`) | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `DebounceCard` | ATK F1 `Key debounce` (`#atk-debounce-toggle`) + `Debounce delay` (`#atk-debounce-slider`) | `SwitchRow` (`ms > 0`, sets `1`/`0`) + `StepperSlider` (`0..20 ms`, step `1`) | `has.debounce` AND `status.atkSensorMode != null` | Staged (`debounce`) |
| `DebounceCard` | Standard `Debounce` (`#debounce-select`) | `OptionMenu`: `capabilities.debounceOptions` (disables unsupported) or `0..max` ms (`max` defaults to `20`, or `teevolutionProfile.debounce.max`) | `has.debounce` (`host && !mouseDisconnected && traits.debounce && debounceMs != null && lunafury left/right == null`) | Staged (`debounce`) |
| `ProcessingCard` | `Sensor mode` (`#teevolution-sensor-mode`) | `OptionMenu`: `Eco`, `High`, `Ultra` (disabled when locked by polling/connection) | `has.processing` AND `traits.teevolution && teevolutionProfile && connectionType` | Staged (`applyTeevolutionSensorMode`) |
| `ProcessingCard` | `Sensor sampling mode` (`#sensor-mode`) | `OptionMenu`: `Eco`, `High`, `Ultra` (disabled if `sensorModeEditable === false`) | `has.processing` AND `status.sensorMode != null && !traits.teevolution` | Staged (`applySensorMode`) |
| `ProcessingCard` | `Motion Sync` (`#motion-sync-toggle`) | `SwitchRow` (disabled for 8K EGG when `eggMotionSyncAt8k === false && pollingRateHz >= 8000`) | `has.processing` AND `ui?.hideMotionSync !== true` | Staged (`motionSync`) |
| `ProcessingCard` | `Angle snapping` / `Straight-line correction` (`#angle-snapping-toggle`) | `SwitchRow` | `has.processing` AND `ui?.hideAngleSnapping !== true && !traits.finalmouse` | Staged (`angleSnapping`) |
| `ProcessingCard` | `Ripple control` (`#ripple-control-toggle`) | `SwitchRow` | `has.processing` AND `ui?.hideRippleControl !== true && !traits.finalmouse` | Staged (`rippleControl`) |
| `ProcessingCard` | `Scroll Wheel Anti-Mistouch Mode` (`#atk-anti-mistouch-toggle` + `#atk-anti-mistouch-slider`) | `SwitchRow` (`> 0`, sets `100`/`0`) + `StepperSlider` (`100..1000 ms`, step `50`) | `has.processing` AND `status.atkAntiMistouchMs != null` | Staged (`atk-anti-mistouch`) |
| `ProcessingCard` | `Performance mode` / `Competitive mode` / `Highest performance` (`#performance-mode-toggle`) | `SwitchRow` | `has.processing` AND `performanceMode != null && !traits.eggFamily && !traits.finalmouse && lunafuryTrackingVisible` | Staged (`performanceMode`) |
| `ProcessingCard` | `Hyper mode` / `High-speed mode` (`#hyper-mode-toggle`) | `SwitchRow` | `has.processing` AND `status.hyperMode != null` | Staged (`hyperMode`) |
| `ProcessingCard` | `Turbo mode` (`#turbo-mode-toggle`) | `SwitchRow` (disabled if `hyperMode === false`) | `has.processing` AND `status.turboMode != null` | Staged (`turboMode`) |
| `ProcessingCard` | `Button combinations` (`#button-combination-toggle`) | `SwitchRow` | `has.processing` AND `status.buttonCombination != null` | Staged (`buttonCombination`) |
| `ProcessingCard` | `Ultra long range` (`#long-range-mode-toggle`) | `SwitchRow` | `has.processing` AND `status.longRangeMode != null` | Staged (`longRangeMode`) |
| `ProcessingCard` | `Angle tune` / `Sensor angle` (`#angle-tune-slider`) or `Sensor rotation` (`#atk-rotation-slider`) | `StepperSlider` (`-30°..+30°`, step `1`; disabled read-only if `!angleTuningWritable`; locked at `0°` step `15` for ATK) | `has.processing` AND `angleTuning != null && !isPulsarProProtocol && !hideAdvancedAngleTuning` | Staged (`angle-tuning`) or Locked |
| `ProcessingCard` | `Duration` (`#teevolution-performance-duration`) | `OptionMenu`: `teevolutionProfile.performanceTimeOptions` (×10s; disabled unless `performanceMode === true`) | `has.processing` AND `traits.teevolution && teevolutionProfile` | Staged (`applyTeevolutionPerformanceDuration`) |
| `KsnakeScrollCard` | `Scroll direction` (`#ksnake-scroll-direction`) + OS link | `<select>`: `Forward`, `Reverse`; OS mouse-settings link on Keychron (Win/macOS) | `has.ksnakeScroll` | Staged (`ksnake-scroll-direction`) |
| `DpiLightingCard` | `Effect` (`#teevolution-dpi-light-mode`), `Brightness` (`#teevolution-dpi-light-brightness`), `Speed` (`#teevolution-dpi-light-speed`), `Auto sleep` (`#dpi-light-sleep-timeout`) | Effect (`Off`/`Steady`/`Breathing`), Brightness range (`hint.brightness`), Speed range (`hint.speed`, enabled only in Breathing mode `2`), optional sleep `OptionMenu` | `has.teevolutionDpiLighting` (`lighting` tab, or `overview` if `powerOverview`) | Staged (`teevolution-dpi-light-*`, `dpi-light-sleep`) |
| `SurfaceCalibrationCard` (`AsusCards.tsx`) | `Clear record`, `Copy calibration data` (`#surface-calibration-copy`), `Calibration notes`, `Start calibration` (`#surface-calibration-start`), `LiftOffDistance` | Figure-8 SVG prompt, inline `ResetConfirm` for browser record, JSON clipboard export, modal help dialog, firmware calibration trigger, embedded LOD selector | `status.ui?.surfaceCalibration === true` (`!gameProfile`; calibration blocked if `pending.count > 0`) | Calibration: Immediate (`calibrateSurface()`); LOD: Staged |

### 3.4 Brand-Specific Families

#### Ninjutso (`NinjutsoSensorCard`, `NinjutsoClickCard` — `performance` tab)
| Card | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `NinjutsoSensorCard` | `System mode` (`#ninjutso-system-options`) | `Segmented`: `status.ninjutsoSystemModes` (disabled if 2 modes & `pollingRateHz > 1000` or `Wired`) | `has.ninjutsoSensor` (`ninjutsoSystemMode \|\| ninjutsoOpticalEngine`) | Staged (`ninjutso-system`) |
| `NinjutsoSensorCard` | `Optical Engine` (`#ninjutso-optical-options`) | `Segmented`: `Standard`, `Burst` (disabled when `ninjutsoSystemMode === "Ultra"`) | `has.ninjutsoSensor` AND `status.ninjutsoOpticalEngine != null` | Staged (`ninjutso-optical`) |
| `NinjutsoClickCard` | `HyperClick` (`#ninjutso-hyper-toggle`) | `SwitchRow` (`boolean`) | `has.ninjutsoClick` AND `ninjutsoHyperClick != null` | Staged (`ninjutso-hyper`) |
| `NinjutsoClickCard` | `Slam-Click` (`#ninjutso-slam-options`) | `Segmented`: `Low`, `Medium`, `High` | `has.ninjutsoClick` AND `ninjutsoSlamClick != null` | Staged (`ninjutso-slam`) |

#### Incott (`IncottCard` — `advanced` tab)
| Card | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `IncottCard` | `Dongle LED` (`#incott-receiver-led`) | `OptionMenu`: `0` (`Connection & polling rate`), `1` (`Battery status`), `2` (`Battery warning`) | `has.incott` AND `incottReceiverLedMode != null` (absent over cable) | Staged (`incott-receiver-led`) |
| `IncottCard` | `Clicks per press` (`#incott-fire-key-times`) | `OptionMenu`: `0` (`Hold to fire`), `1`, `2`, `3` | `has.incott` AND `incottFireKeyTimes != null` | Staged (`incott-fire-key`) |
| `IncottCard` | `Interval (ms)` (`#incott-fire-key-interval`) | Number input (`0..255`, step `1`) | `has.incott` AND `incottFireKeyTimes != null` | Staged (`incott-fire-key`) |

#### Finalmouse ULX / SLX (`FinalmouseCard`, `TmrDsCard`, `PerfectPollingCard`, `FinalmouseProfilesCard`)
| Card | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `FinalmouseCard` | `Dongle LED` (`#finalmouse-dongle-led`) | `OptionMenu`: `0` (`Off`), `1` (`Battery indicator`), `2` (`Solid white`) | `has.finalmouse` (`advanced` tab) | Staged (`finalmouse-dongle-led`) |
| `FinalmouseCard` | `Tournament scroll` (`#finalmouse-tournament-scroll`) | `OptionMenu`: `0` (`Off`), `1` (`Scroll up`), `2` (`Scroll down`), `3` (`Both directions`) | `has.finalmouse` (`advanced` tab) | Staged (`finalmouse-tournament-scroll`) |
| `FinalmouseCard` | `Passthrough window` (`#finalmouse-tournament-timeout`) | `OptionMenu`: `100 ms`, `500 ms`, `1 second` (`1000`), `1.5 seconds` (`1500`) | `has.finalmouse` (`advanced` tab) | Staged (`finalmouse-tournament-timeout`) |
| `TmrDsCard` | `Both` / `Independent` mode | `Segmented` (`auto` defaults to `independent` if L/R differ) | `has.tmrDs` (`isSlxStatus && slxTmr !== null`, `buttons` tab) | Local UI mode |
| `TmrDsCard` | `Left click` / `Right click` / `Both` click mode (`#finalmouse-click-mode-*`) | `OptionMenu`: `SLX_CLICK_MECHANICAL` (`Mechanical`), `SLX_CLICK_ANALOG` (`TMR Analog`) | `has.tmrDs` | Staged (`finalmouse-click-mode`) |
| `TmrDsCard` | `Release point` (`#finalmouse-release-*`) | `OptionMenu`: `Normal`, `Early`, `Late` | `has.tmrDs` | Staged (`finalmouse-tmr`) |
| `TmrDsCard` | `Actuation point` (`#finalmouse-actuation-*`) | `StepperSlider`: `SLX_TMR.actuationMinSteps..MaxSteps` (`0.01 mm..0.40 mm`, converted via `tmrStepsToMm`) | `has.tmrDs` (`thr !== null`) | Staged (`finalmouse-tmr`) |
| `TmrDsCard` | `Rapid trigger sensitivity` (`#finalmouse-rt-*`) | `StepperSlider`: `SLX_TMR.rtMinUm..rtMaxUm` (`µm`, step `rtStepUm`, rec `220 µm`) | `has.tmrDs` (`hyst !== null`) | Staged (`finalmouse-tmr`) |
| `TmrDsCard` | `Smart Rapid Trigger` (`#finalmouse-srt-*`) | Read-only `<output>`: `Enabled` (when Analog) / `Disabled` (when Mechanical) | `has.tmrDs` | Read-only |
| `PerfectPollingCard` | `PerfectPolling` / `Total end-to-end latency` | Read-only: `Enabled`, `250 µs (.25 ms)` | `has.perfectPolling` (`isSlxStatus`, `advanced` tab) | Read-only |
| `FinalmouseProfilesCard` | `Active profile` (`#finalmouse-profile-active`) | `OptionMenu`: `0..roster.count - 1` | `has.finalmouseProfiles` (`slxProfiles !== null`, `advanced` tab) | Staged (`finalmouse-profile`) |
| `FinalmouseProfilesCard` | Per-profile enable (`#finalmouse-profile-enable-{i}`) & Rename (`#finalmouse-profile-name-{i}`) | `SwitchButton` (`enabledMask` bit) + inline text input (`maxLength={31}`) + `Rename` button | `has.finalmouseProfiles` | Staged (`finalmouse-profile`) |

#### Endgame Gear (`EggFilterCard`, `EggSpdtCard`, `EggV2SensorCard`, `EggHandedCard`, `EggPollingCard`, `EggCpiCard`, `EggButtonCard`)
| Card | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `EggFilterCard` | `Slamclick filter`, `Motion-jitter filter`, `Sensor glass mode` | 3 `SwitchRow` toggles (`motionJitter` hidden if null; `glassMode` hidden unless `eggSupportsGlassMode === true`) | `has.eggFilter` (`performance` tab) | Staged (`applyEggFilter` / `applyEggGlassMode`) |
| `EggSpdtCard` | `GX switch mode` (`#left-spdt-select`, `#right-spdt-select`) | `OptionMenu` per side: `Off`, `GX Safe`, `GX Speed` | `has.eggSpdt` (`buttons` tab) | Staged (`applyEggSpdtMode`) |
| `EggV2SensorCard` | `Sensor angle tuning` (`#egg-angle-tuning`, `#apply-egg-angle-tuning`) | Number input (`-127..127`, step `1`) + `Apply` button | `has.eggV2Sensor` (`performance` tab) | Staged (`applyEggAngleTuning`) |
| `EggV2SensorCard` | `Force max sensor FPS` (`#egg-force-max-fps-toggle`), `Disable LED on lift-off` (`#egg-led-lift-off-toggle`) | 2 `SwitchRow` toggles | `has.eggV2Sensor` | Staged (`applyEggForceMaxFps` / `applyEggLedLiftOff`) |
| `EggHandedCard` | `Left-handed mode` (`#egg-handed-toggle`) | `SwitchRow` (`boolean`; warns primary custom mappings are reset) | `has.eggHanded` (`buttons` tab) | Staged (`applyEggLeftHanded`) |
| `EggPollingCard` | `Custom divider` / `8K divider` (`#egg-polling-divider`, `#apply-egg-polling`) | Collapsible (`open={expandSections}`); Number input (`1..255`, shows `8000 / divider Hz`) + `Apply divider` button | `has.eggPolling` (`eggs && preferences.showExperimental && eggPollingDivider != null`, `performance` tab) | Staged (`applyEggPollingDivider`) |
| `EggCpiCard` | `Enabled stages` (`#egg-cpi-levels`) & Stage X/Y rows | Collapsible (`open={expandSections}`); `OptionMenu` (`1..4 stages`); per-stage `Separate X/Y` checkbox + X/Y number inputs (`min..max`, `stepLow`, snapped via `snapCpiToDevice`) + `Apply stage` | `has.eggCpi` (`performance` tab) | Staged (`applyEggCpiLevels` / `applyEggCpiStage`) |
| `EggButtonCard` | `Multiclick and mapping` (`#egg-button-settings`) | Collapsible (`open={expandSections}`); per button (`EGG_BUTTON_NAMES`): `Multiclick filter` (`0..25` ms, disabled if GX SPDT active; omitted on wheel rows) + `Mapping` `OptionMenu` (`EGG_BUTTON_MAPPINGS`) | `has.eggButtons` (`buttons` tab) | Staged (`applyEggMulticlick` / `applyEggButtonMapping`) |

#### Razer (`RazerButtonCard` — `buttons` tab)
| Card | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `RazerButtonCard` | `Button layer` (`#razer-button-layer`) | `Segmented`: `0` (`Normal`), `1` (`Hypershift`) | `has.razerButtons` AND `razerHypershiftWritable === true` | Local layer view |
| `RazerButtonCard` | Control mapping rows (`#razer-button-{con}`, `#razer-toggle-{con}`) | `OptionMenu` (`razerButtonOptions` / `RAZER_BUTTON_MAPPINGS`, plus `Keyboard shortcut…` key capture if `supportsRazerKeyMapping()`). `leftClick` locked on Normal layer. Toggle controls (`RAZER_TOGGLE_CONTROLS`) offer `[enabledLabel, "Disabled"]` on Normal layer. | `has.razerButtons` (`status.razerButtonMappings != null`) | Staged (`applyRazerButtonMapping`, `applyRazerKeyMapping`, `applyRazerToggleControl`) |

#### Pulsar Pro (`PulsarProCard` — `profiles` tab)
| Card | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `PulsarProCard` | `Wheel acceleration` (`#wheel-acceleration-toggle`), `Angle tuning` (`#angle-tuning-select`), `Onboard profile` (`#profile-select`) | `SwitchRow`, `OptionMenu` (`-30°..+30°`, step `1°`), `OptionMenu` (`Profile 1`..`Profile 6`) | `has.pulsarPro` (`host && isPulsarProProtocol(status)`) | Staged (`applyProSetting`) |

#### ATK / VXE (`AtkCards.tsx`)
| Card | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `AtkProfileCard` (`profiles` tab) | `Configuration bank` (`#atk-profile-status`) | `Segmented`: `1..atkProfileCount` (blocked if staged changes exist) | `has.atkProfile` | Immediate (`selectAtkR1Profile`) |
| `AtkButtonCard` (`buttons` tab) | `Onboard assignments` (`#atk-button-status`) | `<select>` per visible button (`ATK_R1_BUTTON_ACTIONS` + `Macro 1..N` if `atkSupportsMacroBindings`) | `has.atkButtons` | Immediate (`applyAtkR1ButtonAction` / `applyAtkR1ButtonMacroSlot`) |
| `AtkMacroCard` (`macro` tab) | Button, `Macro slot`, `Start mode`, Recorder, Step table, `Read from mouse`, `Clear slot`, `Save macro` | Supports `key-down`, `key-up`, `mouse-down`, `mouse-up`, `wheel-up`, `wheel-down`, `holdTime` (`0..65535 ms`), up to `ATK_R1_MACRO_MAX_ACTIONS` | `has.atkMacros` (`atkSupportsMacroBindings(status)`) | Immediate (`readAtkR1Macro`, `clearAtkR1Macro`, `applyAtkR1Macro`) |
| `AtkSensorCard` (`performance` tab) | `Sensor Sampling Rate` (`#atk-sensor-mode`) | `Segmented`: `Basic Mode` (`0`), `ATK Shard Competitive Firmware` (`1`), `ATK Shard Competitive Firmware MAX` (`2`, omitted if `noAthleticsMax`) | `has.atkF1Sensor` (`status.atkSensorMode != null`) | Staged (`selectAtkSensorMode`) |

#### Multi-Brand Remap & Macro Cards (`ButtonMappingCard`, `KsnakeMacroCard`, `XiaomiMacroCard`, `WallhackMacroCard`, `LeobogMacroCard`)
| Card | Tab | Key Controls / Limits / Notes | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `ButtonMappingCard` | `buttons` | Per-button `<select>` (`buttonOptions`); Rival 650 SVG layout + `RIVAL650_ACTION_LABELS`/keys; Keychron `Lock left click remapping` toggle; M2-NEX buffers to active profile; `Reset to default` footer button | `has.buttonMapping && !traits.teevolution` | Staged (`applyDeviceButtonMapping`, `stageRival650Button`, `restoreDefaultButtonMappings`, `resetKsnakeButtonMappings`); M2-NEX local draft until Apply |
| `KsnakeMacroCard` | `macro` | 32 slots (`loadKsnakeMacros`); live key+mouse recorder (`Esc` stops); `Timing` (`Fast · no delay` / `Recorded timing` / `Fixed delay` `0..65535 ms`); manual step rows (`Modifier`/`Keyboard`/`Mouse`, `Press`/`Release`, `code` `0..255`, `delayMs` `0..65535`); `Save macro` / `Clear slot` | `has.ksnakeMacros` (`family === "ksnake"` or Noir K-snake) | Staged (`applyKsnakeMacro`) |
| `XiaomiMacroCard` | `macro` | 8 buttons (`XIAOMI_BUTTON_NAMES`); `Custom combo` (8 `XIAOMI_MODIFIER_BITS` checkboxes + `XIAOMI_KEY_CODES` select) or `Macro` (`No delay`/`With delay`, live keyboard recorder, `Press`/`Release`, key select, `Delay before` `0..65535 ms`, `Save combo`/`Save macro`/`Clear macro`) | `has.xiaomiMacros` (`family === "xiaomi"`) | Staged (`applyXiaomiCustomCombo`, `applyXiaomiMacro`, `clearXiaomiMacro`) |
| `WallhackMacroCard` | `macro` | 4 onboard slots, max 30 steps/slot; manual step builder (`keyDown`, `keyUp`, `buttonDown`, `buttonUp`, `wheel`, `wheelReset`, `move` X/Y delta `-255..255`, `delayMs` `0..65535`); `Add step`, `Save macro`, `Clear slot` | `has.wallhackMacros` (`family === "wallhack-mouse"`) | Staged (`applyWallhackMacroSlot`, `clearWallhackMacroSlot`) |
| `LeobogMacroCard` | `macro` | Write-only slots (session cache); `Macro name` (`maxLength={16}`), live key+mouse recorder (`LEOBOG_GM3_MACRO_MAX_STEPS`), manual rows (`Press`/`Release`, HID key + mouse optgroups, `Delay after` `0..65535`); `Add step`, `Clear slot`, `Save macro` | `has.leobogMacros` (`family === "leobog-gm3"`) | Staged (`applyLeobogMacro`) |

#### MCHOSE Keyboard Editors (`MchoseEditors.tsx` — Keyboard Workspace)
| Card | Key Controls / Ranges / Options | Write Behavior |
| :--- | :--- | :--- |
| `RemapCard` | 4 layers (`Win`, `Win Fn`, `Mac`, `Mac Fn`), `Restore this layer` (`window.confirm`), interactive `KeyDeck`, `ActionPicker` (8 categories + 4 modifier chips), `Restore key` | Immediate (`applyKeyboardCommand({ kind: "mchoseKeymap" / "mchoseAdvancedClear" })`) |
| `AdvancedCard` | 4 layers (`baseOnly` greys out Fn layers), binding list, `Segmented` kind (`DKS`, `Mod-tap`, `Toggle`, `Rapid Snap`, `SOCD`), `DksEditor` (`0.1–3.4 mm` 4-point actuation + 4×4 zone hold matrix), `Mod-tap` (`10–2550 ms` step `10`), `Pair` + 4 `SOCD` rules, `Remove` / `Apply` | Immediate (`mchosePair` / `mchoseAdvanced` / `mchoseAdvancedClear`) |
| `KeyTestCard` | Browser-only live key tester lighting `KeyDeck` + 12-entry key event log | Read-only (no device write) |
| `MacroCard` | Slot picker (`MCHOSE_MACRO_COUNT`), playback mode (`While held`, `Once`, `Toggle`), live keyboard recorder, `Add delay` (`100 ms`), `+ Left/Right/Middle` click buttons, per-step `Down`/`Up` + `Delay` (`0..65535 ms`), `Apply` | Immediate (`mchoseMacros`) |
| `LightingCard` | `Backlight` + optional `Side light` `ZoneEditor` (Effect select, Brightness `0..MCHOSE_BRIGHTNESS_MAX` %, Speed `0..MCHOSE_SPEED_MAX`, Reverse direction toggle, Rainbow toggle, `ColorPicker`), `Apply` | Immediate (`mchoseLighting`) |
| `KeyColorCard` | `KeyDeck` multi-select (`Select all`, `Clear selection`, `Reset selected`, `Reset all` with `window.confirm`), `ColorPicker`, `GradientEditor` (draggable stops + `0°`/`90°`/`45°`/`315°` angle + `Paint`) | Immediate (`mchoseKeyColors` + switches main effect to Custom `0` if needed) |

### 3.5 Onboard Profiles, ASUS Profile Ops & Diagnostics

| Card (`Component`) | Control Label / ID | Type / Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- |
| `OnboardProfileCard` | `Active profile` (`#onboard-profile-select`) | `OptionMenu`: `1..status.profileCount` (uses `profileNames[i]` or `"Profile {n}"`) | `has.onboardProfiles && !traits.teevolution` (`profiles` tab) | Staged (`applyProfileSelection`) |
| `ProfileOperationsSection` (`AsusCards.tsx`) | `Copy profile {from} to` (`#profile-copy-target` + `Copy`), `Restore profile`, `Restore all profiles` | Target `OptionMenu` + inline `ResetConfirm` panels; blocked if `pending.count > 0` or `busy`; includes `ProfileScopeLegend` | `snapshot.asus?.profileOperations` (mounted as child of `OnboardProfileCard`) | Immediate (`copyAsusProfileTo`, `resetAsusProfileDefaults`, `factoryResetAsusProfiles`) |
| `LogitechDetails` (`Diagnostics.tsx`) | `LOGITECH HID++ / Device details` (`#logitech-device-details`) | Collapsible (`open={expandSections}`); 8 read-only rows: `Mode`, `Active profile`, `Profile format`, `Model ID`, `Unit ID`, `Transport IDs`, `Advertised polling`, `DPI axes` | `has.logitechDetails` (`traits.logitech`, `!gameProfile`, `advanced` tab) | Read-only |
| `Diagnostics` (`Diagnostics.tsx`) | `DEVELOPMENT / Diagnostics` (`#device-debug-details`) | Collapsible (`open={diagnosticsOpen}`, persists via `control.setDiagnosticsOpen`); overview rows (`Driver`, `VID / PID`, `Build`, `Last command`, optional `Last error`), `Download diagnostics` (`#download-diagnostics`), `Verify profile format` (`#capture-open`), `<details id="device-debug-readlog">` (`Reads`), `<details id="device-debug-raw">` (`Raw snapshot`) | Always on `advanced` tab when `!gameProfile`; `Verify profile format` gated on `snapshot.captureAvailable` | Local UI / Export / Opens `CaptureDialog` |

---

## 4. Modals, Popovers & Sub-Flows

### 4.1 `CaptureDialog` (`openmouse/src/features/capture/CaptureDialog.tsx`)
Opened from the **`Verify profile format`** button (`#capture-open`) inside `Diagnostics` when `snapshot.captureAvailable` is true (`logitechClient() !== null && latestDeviceStatus?.brand === "Logitech"`). Note: this dialog is **NOT** a live USB packet sniffer; it reads, diffs, and verifies **Logitech HID++ onboard profile flash sectors** against vendor apps (G HUB / Onboard Memory Manager).

- **Modal Chrome**: Native `<dialog id="capture-dialog">` with header `HID++ capture`, Close button (`#capture-close`), backdrop click-to-close, single-operation concurrency lock (`busyOp` + `runRef` stale-run guard), and live status (`#capture-status`).
- **Action Buttons (`.capture-actions`)**:
  1. **`Copy verification data`** (`#capture-verification`): Calls `context.profiles.readVerification()` read-only, formats Markdown via `formatProfileVerificationMarkdown()`, and copies to clipboard.
  2. **`Verify profile writes`** (`#capture-write-probe`, danger button, shown when `context.writeProbe` is present):
     - Calls `probe.prepare()`, copies the recovery backup Markdown (`formatProfileWriteProbeBackupMarkdown()`) to clipboard, then prompts **`window.confirm(...)`** warning that it performs **six profile-sector erase/write cycles** (temporarily changing profile name, DPI, and polling rate before restoring originals).
     - On confirm, runs `probe.run(backup)` and copies the pass/fail report (`formatProfileWriteProbeReportMarkdown()`) to clipboard.
  3. **`Snapshot profiles`** (`#capture-snapshot`): Reads all profile sectors via `context.profiles.read()` into `Map<number, Uint8Array>`.
  4. **`Compare`** (`#capture-compare`): Re-reads sectors, diffs bytes via `diffSectors(before, after, describeOffset)`, and runs `context.profiles.reproduce(before, after)` to check whether OpenMouse reproduces the vendor write byte-for-byte.
  5. **`Clear`** (`#capture-reset`): Resets `snapshot`, `diffs`, `sectors`, and `selectedActions`.
  6. **`Copy comparison`** (`#capture-copy`): Generates Markdown via `formatCaptureMarkdown()` and copies to clipboard.
- **Diff Viewer (`#capture-diff`)**: Lists each changed sector with `✓ write path verified` or `✗ N byte(s) not reproducible`, and per-byte rows (`0xOFFSET`, `BB → AA`, field name or `"unknown"`, highlighting `"checksum"`).
- **Change Tag Chips (`#capture-action-list`, `CAPTURE_ACTIONS` in `capture-format.ts`)**: 11 toggleable tags (`dpi`, `lod`, `polling`, `surface`, `lightforce`, `profile`, `onboard`, `buttons`, `lighting`, `name`, `other`) + free-text **`#capture-notes`** `<textarea>`.

### 4.2 `Download diagnostics` & Redaction (`controller.ts`)
- Clicking **`Download diagnostics`** (`#download-diagnostics`, disabled until `diagnostics.downloadReady`) builds a JSON blob via `downloadDiagnostics()` and downloads `openmouse-<vid>-<pid>-<yyyy-mm-dd-hh-mm-ss>.json`.
- **Redaction Rules**:
  - `status.unitId` is replaced with `"(masked)"` inside `collectDiagnosticsSnapshot()`.
  - `maskBytes(bytes)` in `controller.ts` scans HID byte payloads for runs of `>= 6` consecutive printable ASCII bytes (`0x20..0x7E`, e.g., device serials or profile names) and replaces them with `"**"`, trimming trailing zero padding past byte 8 and appending `(${bytes.length}B)`.

### 4.3 `Reads` Trace & `Raw snapshot` Viewer (`Diagnostics.tsx`, `controller.ts`, `hid-diagnostics.ts`)
- **`Reads` (`#device-debug-readlog` -> `<pre id="device-debug-reads">`)**: Rendered by `renderReadTable()` when `diagnosticsOpen` is true. Groups `hidTraffic(activeDevice)` entries under `HidMark` headers, filters out `"Background refresh"` groups unless they contain an error, and displays the **last 15 groups** with relative timestamps (`t+X.Xs`), direction (`OUT`/`SET`/`GET`/`IN`), report ID, round-trip `ms`, and `maskBytes()` payload or `FAILED <error>`.
- **`Raw snapshot` (`#device-debug-raw` -> `<pre id="device-debug-snapshot">`)**: Pretty-printed JSON (`JSON.stringify(bundle.snapshot, null, 2)`) or `"Connect a mouse to collect diagnostics."`.

### 4.4 Inline Pairing, Calibration, Host-Switch & Reset Flows
- **ASUS Inline `ResetConfirm` (`PageReset.tsx`, `AsusCards.tsx`)**: `PowerSettingsCard`, `SurfaceCalibrationCard` (`Clear record`), and `ProfileOperationsSection` (`Copy`, `Restore profile`, `Restore all profiles`) replace browser alerts with an inline `.card-reset-confirm` banner containing a focused danger confirm button and `Cancel`.
- **ASUS Surface Calibration Modal & Workflow (`SurfaceCalibrationCard`)**: Clicking `Calibration notes` opens an in-card modal dialog (`role="dialog"`, Escape/backdrop-dismissible) explaining write-only browser persistence and figure-8 movement. `Start calibration` requires `pending.count === 0` and writes a local `{ result: hex, at: ISO8601 }` record via `writeCalibrationRecord()`.
- **ATK R1 SE+ Pairing (`AtkReceiverCard`)**: Clicking `Pair receiver` opens an inline instruction step (*"Unplug the mouse cable and select 2.4 GHz mode. After starting, hold left click, wheel click, and right click until the indicator flashes, then release."*) with `Ready, start pairing` and `Cancel`.
- **MX Master Easy-Switch Confirm (`EasySwitchCard`)**: Selecting an inactive paired host slot opens an inline confirmation prompt before calling `requestHostSwitch(slot)`.
- **MCHOSE `window.confirm`**: `RemapCard` (`Restore this layer`) and `KeyColorCard` (`Reset all`) use `window.confirm(...)`.

---

## 5. State, Data Model & Persistence

### 5.1 Core Types & Source Symbols
- `ControlSnapshot` (`openmouse/src/device/types.ts`): Central UI state emitted by `controller.ts`, including `status`, `keyboard`, `asus`, `traits: DriverTraits`, `capabilities: DeviceCapabilities | null`, `settingsPending`, `diagnostics: DiagnosticsView`, `diagnosticsOpen: boolean`, `captureAvailable: boolean`, `pending: PendingView`, `preferences: InterfacePreferences`.
- `DriverTraits` (`openmouse/src/device/traits.ts`): Computed by `traitsFor(status)` using `BY_FAMILY` and `BY_BRAND`.
- `CardAvailability` (`openmouse/src/features/devices/cards/availability.ts`): 60-flag interface computed by `computeCardAvailability(snapshot)` and memoized via `cardAvailability(snapshot)` (`WeakMap<ControlSnapshot, CardAvailability>`).
- `CaptureContext` (`openmouse/src/features/capture/capture-context.ts`): Module singleton populated by `configureProfileCapture(status)` in `controller.ts`, holding `device`, `profileFormat`, `profiles: CaptureProfileSource | null`, and `writeProbe: CaptureWriteProbe | null`.

### 5.2 Diagnostic & Capture Schemas
- **Downloaded Diagnostics JSON (`collectDiagnosticsSnapshot` + `downloadDiagnostics` in `controller.ts`)**:
  ```json
  {
    "app": { "build": "...", "userAgent": "..." },
    "driver": { "brand": "...", "family": "...", "readOk": true, "description": "..." },
    "webhid": { "productName": "...", "vendorId": "0x...", "productId": "0x...", "opened": true, "collections": [...] },
    "status": { "...MouseStatus with unitId: '(masked)'" },
    "diagnostics": { "lastCommand": "...", "lastError": "..." },
    "logStart": "ISO-8601 or null",
    "log": [{ "at": 0.123, "kind": "event|report", "..." }]
  }
  ```
- **Capture Export Interfaces (`openmouse/src/features/capture/capture-format.ts`)**:
  - `ByteChange`: `{ offset, before, after, field: string | null }`
  - `SectorDiff`: `{ sector, changes: ByteChange[], unreproduced?: number[] }`
  - `CaptureExport`: `{ device, profileFormat, actions: string[], notes, diffs: SectorDiff[], sectors?: SectorBytes[] }`
  - `ProfileVerificationExport`: `{ device, profileFormat, info: { memoryModelId, profileFormatId, profileCount, sectorCount, sectorSize }, infoReply, mode, modeValue, modeReply, currentSector, currentProfileReply, directory, directoryCrcValid, profiles: ProfileVerificationProfile[], dpiCapabilities?, reportRateCapabilities? }`

### 5.3 Reads Trace Lifecycle (`openmouse/src/device/hid-diagnostics.ts`)
- `startHidCapture()` wraps `HIDDevice.prototype` (`open`, `close`, `sendReport`, `sendFeatureReport`, `receiveFeatureReport`), attaches `"inputreport"` listeners per opened device, and wraps `navigator.hid.requestDevice` / `getDevices` plus `connect` / `disconnect` events.
- Stores up to `MAX_ENTRIES = 10_000` `HidLogEntry` (`HidTrafficEntry | HidMark`) items in a ring array; `markHidActivity()` with `transient: true` prunes trailing transient success marks so idle polling does not crowd the buffer.
- `renderDeviceDiagnostics(status)` in `controller.ts` skips rebuilding `diagnosticsView` while `diagnosticsOpen === false`, though `collectDiagnosticsSnapshot()` caches `latestDiagnosticsSnapshot` on demand for support uploads.

### 5.4 Browser-Local Persistence
- `InterfacePreferences` (`expandSections`, `showExperimental`, `instantFlash`, etc.) persists in `localStorage` under `"openmouse-interface-settings-v1"`.
- Write-only hardware records (ASUS surface calibration hex/timestamp via `calibrationRecordKey(deviceKey, mouseName)`, Aura Sync flag via `readLightingSyncRecord`, and Harpe Ace Mini button mappings) persist in browser storage via `openmouse/src/device/write-only-records.ts`, keyed by `activeDeviceRecordKey` (stable device path when Bridge provides one) with legacy `activeDeviceKey` fallback.

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

OpenMouse v2 (`openmouse-v2`) is a native Rust desktop workspace rendered with **`rune` / `rune-kit`** (`openmouse-ui`), backed by `openmouse-core` and `openmouse-protocol` over `openmoused` IPC. Instead of hardcoded per-brand React cards, `device.rs` renders a dynamic `DeviceReadout` composed of `SpecStrip` + `ControlSpec` rows (`control.rs`), complemented by a `Packet Inspector` modal (`overlays.rs`) and USB port diagnostics (`usb_cards.rs`).

| Original Feature / Card Family | OpenMouse v2 Status (`device.rs`, `control.rs`, `overlays.rs`, `protocol`) | Gap Category | Notes |
| :--- | :--- | :--- | :--- |
| **Device Spec Header & Hero** | `hero()` + `spec_strip()` in `device.rs` / `mod.rs` (`VID:PID`, `Driver / Protocol`, `Connection`, `Verification`, `Firmware / Model`) | `At Parity` | Covers core device identity & verification state (`Verified` vs `Write-only`). |
| **Basic Power / Sleep Controls** (`SleepCard`, `Deep sleep`) | `compx.rs` emits `sleep_seconds` (`30–1800s`) and `x.shark.deep_sleep` (`1–60 min`) under `"Advanced"` tab via `ControlSpec::number` | `Partial` | Generic slider works via `control.rs`, but lacks Keychron `hh:mm:ss` picker, Razer low-power ceiling logic, `canDisableSleep` toggle, and ASUS `PowerSettingsCard`. |
| **Debounce & Basic Processing** (`DebounceCard`, `ProcessingCard`) | `compx.rs` emits `debounce` (`Buttons`), `angle_snap`, `ripple_control` (`Sensor`); `write_safety.rs` enforces confirmation on destructive/primary edits (`overlays.rs:confirm_dialog`) | `Partial` | Missing `Motion Sync` (and EGG 8K guard), `Hyper/Turbo/Performance` modes, `Angle tuning` (`-30°..+30°`), `ATK anti-mistouch`, `Teevolution` sensor modes, and `KsnakeScrollCard`. |
| **Receiver / RF / Dongle LED** (`SignalCard`, `DongleLedCard`, `AtkReceiverCard`, `AtkDongleCard`, `KeychronPairingCard`, `LunaFuryReceiverLightCard`) | `usb_routing` / `usb_cards.rs` inspects host USB controller topology & port diagnostics; `write_safety.rs` has `omni.pair` rule, but no wireless RSSI, dongle LED, or receiver pairing UI in `device.rs` | `Missing` | Need RF signal readout, receiver LED controls, and guided wireless pairing UI. |
| **Brand-Specific Mouse Cards** (Ninjutso, Incott, Finalmouse ULX/SLX `TmrDsCard`/`PerfectPollingCard`/`FinalmouseProfilesCard`, EGG `EggFilterCard`/`EggSpdtCard`/`EggV2SensorCard`/`EggHandedCard`/`EggPollingCard`/`EggCpiCard`/`EggButtonCard`, Razer `RazerButtonCard`, Pulsar Pro, ATK `AtkSensorCard`/`AtkProfileCard`/`AtkButtonCard`/`AtkMacroCard`, ASUS `SurfaceCalibrationCard`/`ProfileOperationsSection`, MX Master `MxMasterCards`) | Not implemented as dedicated `rune` views (`compx.rs`, `logitech.rs`, `razer.rs`, `via.rs`, `keyboard.rs` expose only basic `ControlSpec` primitives) | `Missing` | Largest functional gap; requires protocol driver support + custom `rune-kit` components for analog/TMR sliders, multi-layer remaps, and onboard profile ops. |
| **Onboard Macro Editors** (`KsnakeMacroCard`, `XiaomiMacroCard`, `WallhackMacroCard`, `LeobogMacroCard`, `AtkMacroCard`) | No macro recorder or step-table editor in `openmouse-ui` | `Missing` | Needs keyboard/mouse event capture + timed step-table `rune` widget. |
| **MCHOSE Keyboard Editors** (`MchoseEditors.tsx`: `RemapCard`, `AdvancedCard`, `KeyTestCard`, `MacroCard`, `LightingCard`, `KeyColorCard`) | `keyboard.rs` only emits `polling_rate`, `profile`, `profile_name`; `via.rs` emits `protocol_version` and `reset_eeprom` | `Missing` | No visual `KeyDeck`, DKS/SOCD/Mod-tap editor, key tester, or per-key RGB/gradient painter in v2. |
| **Live Packet Trace / Inspector** (`Diagnostics` `Reads`) | `overlays.rs:inspector_dialog` (`Ctrl+I` / `Ctrl+Tab` in `app.rs`) shows last 15 `sniff_lines` from `RpcEvent::PacketDiff` (`omctl sniff`) | `Partial` | Shows live packet diff lines in a modal, but lacks WebHID-style lifecycle marks, report-direction/latency columns, and inline Device-tab `Reads` collapsible. |
| **Diagnostics Snapshot & JSON Export** (`Diagnostics` `Raw snapshot` + `Download diagnostics`) | `usb_cards.rs` copies per-port Markdown diagnostics (`port_diagnostics`), but `device.rs` / `overlays.rs` has no full device/protocol JSON snapshot viewer or anonymized diagnostics export | `Missing` | Needs redacted JSON bundle export (`openmouse-<vid>-<pid>-<ts>.json`) from daemon + UI. |
| **HID++ Profile Verification & Write Probe** (`CaptureDialog` + `LogitechDetails`) | Not implemented in v2 (`logitech.rs` does not expose `CaptureDialog` sector diffing, verification bundles, or guarded write probes) | `Missing` | Needed for verifying new Logitech HID++ onboard profile formats in v2. |
| **Browser-Specific WebHID Shims** (`startHidCapture` monkey-patching `navigator.hid`, browser-local `localStorage` fallback for write-only calibration) | `openmoused` owns real HID natively over `hidapi` and stores state in native daemon/profile files | `N/A` | Native daemon architecture replaces browser WebHID hooks and `localStorage` workarounds. |

### Prioritized `openmouse-v2` Implementation Checklist
1. **Priority 1 — Core Device Tab & Safety Parity (`device.rs`, `control.rs`, `compx.rs`)**:
   - Add `Advanced` tab grouping / `Power & Maintenance` controls for `SleepCard` disable-toggle, `LowPowerCard` ceiling awareness, `Motion Sync`, `Angle tuning`, `PowerModeCard`, and `DongleLedCard` via `ControlSpec` extensions.
   - Surface hardware sleep/wake status banners (already started with `asleep_banner` in `device.rs`) alongside wireless `SignalCard` RSSI readouts.
2. **Priority 2 — Diagnostics & Packet Inspector Parity (`overlays.rs`, `device.rs`, `openmoused`)**:
   - Expand `inspector_dialog` (`Ctrl+I`) or add a `Diagnostics` section in `device.rs` with full redacted `DeviceReadout` + protocol snapshot viewer, latency/direction columns for `sniff_lines`, and one-click JSON diagnostics bundle export.
3. **Priority 3 — Cross-Brand Profile, Button Layer & Calibration Flows**:
   - Port `OnboardProfileCard` + ASUS `ProfileOperationsSection` (copy/restore profile with inline confirm) and `SurfaceCalibrationCard` native calibration workflow.
   - Port multi-layer button remapping (`RazerButtonCard` Normal/Hypershift, `AtkButtonCard`, `ButtonMappingCard`) into `mouse_map.rs` / `device.rs`.
4. **Priority 4 — Macro Editors & Enthusiast Hardware Suites**:
   - Build a reusable `rune` macro recorder & step-table component covering `AtkMacroCard`, `KsnakeMacroCard`, `WallhackMacroCard`, `LeobogMacroCard`, and `XiaomiMacroCard`.
   - Port specialized sensor/switch cards (`TmrDsCard`, `EggFilterCard`/`EggSpdtCard`/`EggCpiCard`/`EggV2SensorCard`/`EggPollingCard`, `NinjutsoSensorCard`/`NinjutsoClickCard`, `IncottCard`, `FinalmouseCard`, `AtkSensorCard`, `MxMasterCards`).
5. **Priority 5 — MCHOSE Keyboard Workspace & HID++ Verification (`CaptureDialog`)**:
   - Implement `KeyDeck`, `DksEditor`, `KeyTestCard`, and per-key `KeyColorCard` in `rune` for `MchoseEditors.tsx` parity.
   - Add Logitech HID++ onboard-profile sector verification & guarded write-probe tooling (either in `overlays.rs` or `omctl`).
