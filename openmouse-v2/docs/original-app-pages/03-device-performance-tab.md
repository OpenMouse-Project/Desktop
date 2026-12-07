# Device Workspace: Performance Tab (DPI, Polling, Sensor & Superstrike) — Comprehensive Specification & Parity Gap Analysis

> **Target File Path:** `/home/marvin/codes/Desktop/openmouse-v2/docs/original-app-pages/03-device-performance-tab.md`
> **Source Baseline:** OpenMouse v1 (`https://control.openmouse.app/`)
> **Comparison Target:** OpenMouse v2 (`openmouse-v2`)

---

## 1. Page Overview & Entry Points

The **Performance Tab** (`/device/performance`) is the primary hardware configuration hub in the original OpenMouse web application (`https://control.openmouse.app/`). It is designed to configure precision sensors, reporting frequencies, lift-off distances, advanced sensor filtering (Angle Snapping, Motion Sync, Ripple Control), productivity scrolling enhancements (MxMaster), and competitive actuation mechanics (such as Logitech Superstrike HITS).

### Entry Points & Capability Gates
- **Main Navigation:** Reached via the Device Workspace sub-navigation bar when a mouse device is connected and selected.
- **Hardware & Capability Discovery:** Cards and controls dynamically appear, hide, or disable based on the connected device's reported `capabilities` and `traits` object (e.g. `snapshot.capabilities`, `snapshot.traits`, `status.transportIds`).
- **Standard Mice (e.g., Attack Shark R1 / generic PAW3395/3311 mice in `v2.0.052`):** Displays standard DPI stage management (`DpiCard`) and Polling Rate selector (`PerformanceCards`), while advanced sensor toggles (Angle Snapping, Motion Sync) and niche cards (MxMaster, Superstrike) are hidden or grayed out.
- **High-End & Sensor-Rich Mice (e.g., Logitech Superlight / Superstrike, MX Master series, high-polling 8kHz wireless dongles):** Unlocks full multi-stage DPI tables with custom stage colors, X/Y axis decoupling, 125Hz–8000Hz polling rate selectors with battery warnings, Lift-Off Distance (LOD) selectors, Angle Dial rotation, SmartShift/Free-Spin scroll wheels, and Haptic Inductive Trigger System (HITS) calibration suites.

---

## 2. Visual Layout & Hierarchy

The Performance tab is structured as a responsive vertical stack of modular setting cards (`setting-card`), grouped logically into DPI configuration, core sensor performance, productivity scrolling, and competitive actuation.

### ASCII Layout Diagram

```text
+-----------------------------------------------------------------------------------+
| Device Workspace > Performance Tab                                                 |
+-----------------------------------------------------------------------------------+
| [DpiCard]                                                                         |
|  - Header: DPI Settings [Stage / Single Mode Toggle] [Active DPI Readout: 1600 DPI] |
|  - Mode Selector: Stages (1–6+) vs Single Mode                                    |
|  - X/Y Axis Independent Split Toggle ([Link2] / [Unlink2])                        |
|  - Stage Table / Slider Rows (Stage 1..N):                                         |
|    [Color] [Stage 1] [ 400 DPI ] [ Spinbutton + Slider ] [X/Y Split] [LOD] [Del]    |
|    [Color] [Stage 2] [ 800 DPI ] [ Spinbutton + Slider ] [X/Y Split] [LOD] [Del]    |
|    [Color] [Stage 3] [1600 DPI ] [ Spinbutton + Slider ] [X/Y Split] [LOD] [Del]    |
|    [Color] [Stage 4] [3200 DPI ] [ Spinbutton + Slider ] [X/Y Split] [LOD] [Del]    |
|  - Add Stage Button [+] / Reset Defaults Button                                    |
+-----------------------------------------------------------------------------------+
| [PerformanceCards]                                                                |
|  - Report Frequency / Polling Rate (125Hz - 8000Hz Slider/Segmented Controls)     |
|  - Lift-Off Distance (LOD): [Low] [Medium] [High]                                 |
|  - Motion Sync [Switch] | Angle Snapping [Switch] | Ripple Control [Switch]       |
|  - Sensor Angle / Rotation (`AngleDial` widget: -30° to +30°)                      |
|  - Sensor Mode / High-Speed / Competitive Gaming Mode                             |
+-----------------------------------------------------------------------------------+
| [MxMasterCards] (Conditional: MX Master / Productivity Mice)                      |
|  - SmartShift [Switch] | Ratchet / Free-Spin Mode Selector                        |
|  - Thumb Wheel Sensitivity & Direction Invert                                     |
|  - Haptic Feedback Level                                                          |
+-----------------------------------------------------------------------------------+
| [Superstrike] & [ActuationGauge] (Conditional: Superstrike / HITS Mice)           |
|  - Actuation Point Slider & Gauge (0.1mm - 4.0mm)                                 |
|  - Rapid Trigger / Dynamic Reset Toggle                                           |
|  - HITS Interactive Test Dialog Trigger Button (`[Launch HITS Test]`)              |
|  - Presets Manager: Save Preset / Delete Preset Dropdowns                         |
+-----------------------------------------------------------------------------------+
| [PageReset]                                                                       |
|  - Restore Factory Performance Defaults (with confirmation modal)                 |
+-----------------------------------------------------------------------------------+
```

### Card Anatomy Details
1. **`DpiCard` (`src/features/devices/cards/DpiCard.tsx`):**
   - **Header & Mode Toggle:** Displays active DPI headline readout (`performance-figure`), supporting switching between Stage Mode (multi-stage DPI cycling via physical mouse button) and Single Mode (fixed override).
   - **Stage Rows:** Each row includes a color indicator (where supported by Noir/Logitech drivers), stage number badge, numeric spinbutton + slider representation of DPI value, independent X/Y axis split option (`supportsSeparateDpiAxes`), per-stage LOD dropdown or selector, and stage removal/addition controls.
   - **Validation & Clamping:** Clamped to device hardware capabilities (e.g. 50 DPI increments up to 26,000 / 30,000 DPI for PAW3395/3950).
2. **`PerformanceCards` (`src/features/devices/cards/PerformanceCards.tsx`):**
   - **Polling Rate Selector:** Segmented control or rate slider supporting 125Hz, 250Hz, 500Hz, 1000Hz, 2000Hz, 4000Hz, and 8000Hz. Includes battery impact estimators and high-frequency warnings (e.g., 4K/8K CPU usage note).
   - **Sensor Filtering Toggles:** Toggles for Motion Sync (synchronizes sensor data packets with USB micro-frames), Angle Snapping (prediction/line straightening), and Ripple Control (smoothing high-DPI jitter).
   - **Angle Dial:** Interactive circular angle adjustment widget (`AngleDial.tsx`) for sensor mounting rotation correction (-30° to +30°).
3. **`MxMasterCards` (`src/features/devices/cards/MxMasterCards.tsx`):**
   - Specialized productivity controls: SmartShift auto-shifting threshold, ratchet vs free-spin mode toggle, thumb wheel speed multiplier and scroll direction inversion.
4. **`Superstrike` & `ActuationGauge` (`src/features/superstrike/Superstrike.tsx`):**
   - High-precision analog optical/magnetic switch configuration. Features live `ActuationGauge` visualizer, actuation depth slider (0.1mm increments), rapid trigger sensitivity, and HITS test suite integration.

---

## 3. Complete Controls & Interactions Inventory

| Control Name / Label | Card Source | Widget Type | Range / Options | Units / Step | Capability Gate | Write Behavior | Validation / Clamping |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **DPI Stage Mode** | `DpiCard.tsx` | Segmented / Toggle | `Stage` vs `Single` | N/A | `snapshot.capabilities.dpiStagesWritable` | Staged pending save | Must maintain $\ge 1$ active stage |
| **DPI Value (X / Y)** | `DpiCard.tsx` | Spinbutton + Slider | 50 – 30,000 DPI | 50 DPI steps | `status.dpiStages` present | Staged / Instant flash | Clamped to sensor max limit |
| **X/Y Axis Split** | `DpiCard.tsx` | Toggle Button (`Link2`/`Unlink2`) | Linked / Independent | N/A | `status.supportsSeparateDpiAxes` | Instant write | Forces `y = x` when linked |
| **DPI Stage Color** | `DpiCard.tsx` | Color Picker Popover | Hex / RGB Palette | N/A | `capabilities.dpiStageColorWritable` | Staged pending save | Valid CSS hex color code |
| **Report Frequency (Polling)** | `PerformanceCards.tsx` | Slider / Segmented | 125, 250, 500, 1000, 2000, 4000, 8000 | Hz | `status.supportedPollingRates` | Staged / Per-profile | Filtered by transport caps |
| **Lift-Off Distance (LOD)** | `PerformanceCards.tsx` | Segmented Buttons | `Low`, `Medium`, `High` | N/A | `hasLiftOff(status)` | Staged pending save | Valid enum value |
| **Motion Sync** | `PerformanceCards.tsx` | SwitchButton | On / Off | N/A | `capabilities.motionSyncWritable` | Instant write | Boolean state |
| **Angle Snapping** | `PerformanceCards.tsx` | SwitchButton | On / Off | N/A | `capabilities.angleSnappingWritable` | Instant write | Boolean state |
| **Ripple Control** | `PerformanceCards.tsx` | SwitchButton | On / Off | N/A | `capabilities.rippleControlWritable` | Instant write | Boolean state |
| **Sensor Angle (Rotation)** | `PerformanceCards.tsx` | `AngleDial` interactive wheel | -30 to +30 | Degrees (1°) | `capabilities.sensorAngleWritable` | Staged / Drag live | Clamped $[-30, 30]$ |
| **SmartShift** | `MxMasterCards.tsx` | Switch + Threshold Slider | Off / On (1–100) | Percent / Off | `traits.mxMaster` | Staged pending save | Integer $1 \le x \le 100$ |
| **Scroll Wheel Mode** | `MxMasterCards.tsx` | Segmented Buttons | Ratchet / Free-Spin | N/A | `traits.mxMaster` | Instant write | Enum selection |
| **Thumb Wheel Sensitivity** | `MxMasterCards.tsx` | Range Slider | 10% – 200% | 5% steps | `traits.mxMaster` | Staged pending save | Clamped $[10, 200]$ |
| **HITS Actuation Point** | `Superstrike.tsx` | Slider + Gauge | 0.1mm – 4.0mm | 0.05mm steps | `traits.superstrike` | Instant flash | Clamped $[0.1, 4.0]$ |
| **Rapid Trigger** | `Superstrike.tsx` | SwitchButton | On / Off | N/A | `traits.superstrike` | Instant flash | Boolean state |

---

## 4. Modals, Popovers & Sub-Flows

1. **`HitsTestDialog` (`src/features/superstrike/HitsTestDialog.tsx`):**
   - Interactive diagnostic modal launched from the Superstrike card. Provides real-time graphical oscilloscope tracing of trigger actuation depth, reset latency, and bounce suppression during rapid clicking tests.
2. **`SaveHitsPresetDialog` & `DeleteHitsPresetDialog` (`src/features/superstrike/SaveHitsPresetDialog.tsx`, `DeleteHitsPresetDialog.tsx`):**
   - Modal flows allowing users to name, export, and persist custom HITS actuation profiles to local storage or onboard memory, and safely delete existing presets with confirmation prompts.
3. **DPI Color Picker Popover (`src/shared/ColorPicker.tsx`):**
   - Floating swatch picker triggered by clicking a DPI stage color indicator. Supports preset stage colors (Noir/Logitech palette) and custom RGB hex inputs.
4. **4K / 8K Polling Rate Warning Banner:**
   - Displays an informational alert when selecting 4000Hz or 8000Hz polling rates, notifying the user of increased CPU utilization and reduced wireless battery longevity (`fullChargeHoursAt`).
5. **Page Reset Flow (`PageReset.tsx`):**
   - Global reset button at the base of the Performance tab prompting a confirmation dialog to restore default factory performance parameters.

---

## 5. State, Data Model & Persistence

- **Core State Store:** Managed via `controller.ts` and React state hooks within individual card components (`DpiCard.tsx`, `PerformanceCards.tsx`, `Superstrike.tsx`).
- **DPI Presets & Clamping Math:** Handled by `src/device/dpi-presets.ts` (`closestDpiOption`, `dpiOptionsForStage`, `storedDpiStages`), ensuring step alignment (e.g. 50 DPI increments).
- **Polling Rate Formatting:** Managed by `src/shared/polling-rate.ts` (`pollingRateText`), formatting frequencies into readable `Hz` or `kHz` strings (e.g. `1,000 Hz` vs `8 kHz`).
- **Pending vs Instant Writes:**
  - *Staged Changes:* DPI stages, profile report rates, and preset configurations require an explicit save action or utilize auto-saving state queues (`snapshot.settingsPending`).
  - *Instant-Flash Changes:* Toggle items (Motion Sync, Angle Snapping, Polling Rate where supported by direct USB HID feature reports) transmit immediately upon toggle interaction.

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

### Side-by-Side Comparison (`openmouse-v2` vs v1)

| Feature / Component | v1 Source File(s) | v2 Implementation (`openmouse-v2`) | Parity Status | Gap & Architectural Notes |
| :--- | :--- | :--- | :--- | :--- |
| **DPI Stage Table & Editor** | `DpiCard.tsx`, `dpi-presets.ts` | `crates/openmouse-ui/src/view/dpi_curve.rs` | **Partial** | v2's `dpi_curve.rs` introduces a rich graphical curve editor and stage list, but lacks full parity with v1's Noir/Logitech per-stage color pickers and complex slot-axis mapping. |
| **Polling Rate Selector** | `PerformanceCards.tsx`, `polling-rate.ts` | `crates/openmouse-ui/src/view/device.rs` (`Sensor` tab) | **At Parity** | v2 supports standard report frequency selections, though 4K/8K battery impact estimating needs integration. |
| **Lift-Off Distance (LOD)** | `PerformanceCards.tsx` | `crates/openmouse-ui/src/view/device.rs` | **Partial** | Low/Medium/High selectors are present in v2 UI models but lack complete backend HID command dispatch bindings for all vendor protocols. |
| **Motion Sync & Angle Snapping** | `PerformanceCards.tsx` | `crates/openmouse-ui/src/view/device.rs` | **At Parity** | Toggle switches for advanced sensor filtering are structured in v2 Bento grid layouts (`bento.rs`). |
| **Sensor Angle Dial (`AngleDial`)** | `AngleDial.tsx` | *Missing* | **Missing** | Circular angle rotation widget for sensor mounting correction is not yet ported to v2 (`rune` / `rune-kit`) framework. |
| **MX Master Productivity Cards** | `MxMasterCards.tsx` | *Missing* | **N/A / Missing** | Specific Logitech productivity scroll controls (SmartShift, thumb wheel) are absent in v2 (focused primarily on gaming mice). |
| **Superstrike HITS & Actuation** | `Superstrike.tsx`, `HitsTestDialog.tsx` | *Missing* | **Missing** | Advanced analog actuation and rapid trigger diagnostic test suites are not yet implemented in v2. |

### Prioritized v2 Parity Checklist
1. **Implement Sensor Angle Dial (`AngleDial`) in v2 (`rune` / `rune-kit`):** Port the interactive rotation widget into `crates/openmouse-ui/src/view/device.rs`.
2. **Complete DPI Stage Color Pickers:** Extend `dpi_curve.rs` to support per-stage RGB color assignments for supported mice.
3. **Add 4K/8K Polling Battery Estimator:** Integrate battery life impact warnings (`fullChargeHoursAt` equivalent) into the polling rate selector.
4. **Implement Superstrike HITS Diagnostic Modal:** Port `HitsTestDialog.tsx` and actuation calibration curves for high-end optical-magnetic triggers.
