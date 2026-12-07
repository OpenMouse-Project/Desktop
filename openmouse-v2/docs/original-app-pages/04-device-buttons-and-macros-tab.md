# OpenMouse Original Web App Specification: Device Workspace — Buttons, Macros & Lighting Tabs

> **Document Version:** 1.0.0  
> **Target Scope:** Original OpenMouse Web App (`https://control.openmouse.app/`) vs. `openmouse-v2` (`rune` / `rune-kit` UI framework)  
> **Path:** `/home/marvin/codes/Desktop/openmouse-v2/docs/original-app-pages/04-device-buttons-and-macros-tab.md`

---

## 1. Page Overview & Entry Points

The **Device Workspace** in the original OpenMouse web application (`https://control.openmouse.app/`) serves as the primary device configuration hub. Specifically, the **Buttons**, **Macros**, and **Lighting** tabs provide deep hardware customization for connected mice, keyboards, and presentation devices.

### Capability Gates & Tab Visibility
Tab visibility and available configuration cards are dynamically gated by device capabilities reported via USB HID descriptors, vendor feature reports, and driver feature flags (`DeviceReadout.tabs`, `control("dpi")`, etc.):
- **Standard Mice (e.g., Attack Shark R1, generic HID):** Expose standard 3-button or 5-button layouts (`ButtonMap.tsx`). If the device driver does not advertise lighting or macro storage, the respective tabs/cards are hidden entirely (explaining why devices like the Attack Shark R1 in live v2.0.052 hide lighting/macro tabs).
- **Logitech G / MX Series (`logitech-commands.ts`, `LogitechOnboardAssignments.tsx`, `LogitechLightingEditor.tsx`):** Expose advanced onboard memory profiles, G-Shift secondary modifier layers, DPI cycling stages, and per-zone RGB lighting via vendor-specific feature reports.
- **ASUS ROG / Peripherals (`asus/ButtonMappingCard.tsx`, `asus/keyboard-layout.ts`):** Expose specialized keyboard/mouse layout remapping with ROG specific macro slots and aura sync lighting controls.
- **Magnetic / Hall-Effect Mice (`MagneticButtons.tsx`, `MagneticTravel.tsx`):** Expose sub-millimeter actuation distance tuning (0.1mm to 4.0mm) and Rapid Trigger configuration per individual button.
- **Keychron & Modular Numpad/Split Devices (`KeychronNapeLayers.tsx`):** Expose multi-layer switching (Layer 0 through Layer 3) and custom macro binding layers.

---

## 2. Visual Layout & Hierarchy

```
+-----------------------------------------------------------------------------------+
| [Hero Header: Device Name | VID:PID | Driver | Write-Only/Verified]               |
+-----------------------------------------------------------------------------------+
| [Tabs: Device | Buttons | Sensor | Lighting | Macros | Onboard]                 |
+-----------------------------------------------------------------------------------+
|                                                                                   |
|  +---------------------------+  +----------------------------------------------+  |
|  |                           |  | Selected Button: Side 4 (M4)                 |  |
|  |         ( SVG )           |  | Current Binding: [ Browser Forward        v] |  |
|  |     [LMB]       [RMB]     |  +----------------------------------------------+  |
|  |       [MMB]               |  | Action Category:                             |  |
|  |       [DPI]               |  | (•) Mouse  ( ) Keyboard  ( ) Macro  ( ) Media  |  |
|  |  [M4]                     |  +----------------------------------------------+  |
|  |  [M5]                     |  | Assigned Command / Keybind:                  |  |
|  |                           |  | [ Search commands...              ] (Ctrl+F) |  |
|  |                           |  | Recent: [Copy] [Paste] [Volume Up]           |  |
|  |                           |  +----------------------------------------------+  |
|  +---------------------------+  | Advanced Options                             |  |
|                                 | [X] Invert Scroll   [ ] Rapid Trigger        |  |
|  Interactive Mouse Map          | Actuation Travel: [=====|=========] 1.2 mm     |  |
|  (Click zone to inspect/remap)  |                                              |  |
|                                 +----------------------------------------------+  |
|                                                                                   |
+-----------------------------------------------------------------------------------+
```

### Key UI Components
1. **Interactive Button Map (`ButtonMap.tsx` / `mouse_map.rs`):**
   - Renders a sculpted mouse SVG silhouette (`mouse_shape`) with absolute-positioned interactive zones (`lmb`, `rmb`, `mmb`, `side4`, `side5`, `dpi`).
   - Visual states: Normal, Hover (accent stroke/fill glow), Selected (active focus ring with 1.5px accent stroke), Unbound (dashed border stroke).
   - Right-click secondary action: Resets zone to factory default instantly (e.g. LMB -> Left Click, Side4 -> Disabled).
2. **Brand & Specialty Button Cards:**
   - `MagneticButtons.tsx` & `MagneticTravel.tsx`: Slider and numeric steppers for actuation depth and rapid trigger sensitivity.
   - `KeychronNapeLayers.tsx`: Tabbed strip for switching between Base, Fn1, Fn2, and Mac layers.
   - `asus/ButtonMappingCard.tsx`: ROG button matrix selector with macro toggle.
3. **Macro & Shortcut Editors (`IncottMacroCard.tsx`, `X11MacroCard.tsx`, `X11ShortcutCard.tsx`):**
   - Record button, event list table (Key Down, Key Up, Delay ms), step editing, delay insertion, loop count selector, and onboard slot capacity meter (e.g., bytes used / max bytes).
4. **Lighting Tab (`LightingCard.tsx`, `LogitechLightingEditor.tsx`, `ColorPicker.tsx`):**
   - Zone selectors (Logo, Scroll Wheel, Underglow, Strip), Effect dropdown (Static, Breathing, Spectrum Cycle, Wave, Reactive, Off), Brightness slider (0–100%), Speed slider (Slow/Medium/Fast), RGB Hex / HSV color picker popover, and power-saving idle dim timer.

---

## 3. Complete Controls & Interactions Inventory

| Control Name | Component Source | Type / Widget | Range / Options | Capability Gate | Write Behavior |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Button Assignment** | `ButtonMap.tsx` | Dropdown / Searchable Picker | Mouse, Keyboard, Macro, Media, DPI, Disabled | Any mouse with programmable buttons | Staged or Instant sync |
| **Command Search** | `command-search.ts` | Filterable List / Popover | Flat list of 200+ HID/system actions | Button remap modal open | Instant filter on keystroke |
| **Magnetic Actuation** | `MagneticTravel.tsx` | Slider + Numeric Input | `0.1 mm` to `4.0 mm` (0.05mm steps) | Hall-effect magnetic switches | Debounced write (`500ms`) |
| **Rapid Trigger** | `MagneticButtons.tsx` | Toggle (Checkbox) | `Enabled` / `Disabled` | Hall-effect magnetic switches | Instant write |
| **Lighting Mode** | `LightingCard.tsx` | Dropdown Select | Static, Breathing, Cycle, Wave, Reactive, Off | RGB-capable devices | Instant write |
| **RGB Color Picker** | `ColorPicker.tsx` | Color Wheel / Hex Input | `#000000` to `#FFFFFF` | When mode != Off & != Cycle | Instant write |
| **Lighting Brightness** | `LightingCard.tsx` | Slider | `0%` to `100%` | RGB-capable devices | Debounced write |
| **Macro Event Editor** | `IncottMacroCard.tsx` | Table + Toolbar | Add Key, Add Delay, Delete Step, Record | Macro-supported firmware | Staged in memory, explicit "Save to Device" |
| **Macro Loop Count** | `X11MacroCard.tsx` | Number Spinner / Infinite | `1` to `255` or `Infinite` | Macro-supported firmware | Staged |
| **Onboard Profile Slot** | `LogitechOnboardAssignments.tsx` | Tab Strip | Slot 1, Slot 2, Slot 3 | Logitech Onboard Memory devices | Instant write on switch |

---

## 4. Modals, Popovers & Sub-Flows

1. **Command Picker Popover:**
   - Triggered by clicking any button slot on the button map or command table.
   - Features category tabs (`All`, `Mouse`, `Keyboard`, `Media`, `Macros`, `System`) and a live search input (`command-search.ts`). Keyboard navigation (`ArrowUp`, `ArrowDown`, `Enter`) is fully supported.
2. **Keystroke Capture Modal:**
   - Allows users to press any physical key combination (e.g., `Ctrl+Shift+Alt+B`) to bind complex key sequences directly to a mouse button.
3. **Macro Recorder & Step Editor:**
   - Clicking "Record" starts capturing system/HID events. Recorded events populate a timeline table where delays can be double-clicked and edited, and individual key-up/key-down events can be reordered or deleted.
4. **Color Picker Popover (`ColorPicker.tsx`):**
   - Popover anchored to lighting color swatches offering a visual HSV/RGB spectrum plane, hex input box, and preset swatch palette.
5. **Reset-to-Defaults Confirmation:**
   - Triggered via right-clicking a button zone or clicking "Reset Profile to Default". Opens a modal confirming factory reset of bindings.

---

## 5. State, Data Model & Persistence

### Key Source Files & Symbols
- `src/features/buttons/ButtonMap.tsx`: Main interactive SVG button map component.
- `src/features/buttons/logitech-commands.ts`: Logitech G-Hub compatible command enumeration and mapping dictionary.
- `src/features/buttons/command-search.ts`: Fuzzy search index over HID keycodes and system shortcuts.
- `src/shared/hid-keys.ts`: Standard USB HID usage page tables (`0x07` keyboard/keypad page, `0x09` button page).
- `src/features/devices/MagneticTravel.tsx`: Actuation distance calibration state machine.
- `src/features/devices/cards/LightingCard.tsx`: Lighting control state and effect bindings.

### Data Model Structures (TypeScript / Rust Equivalent)
```ts
export type ActionType = 
  | { type: 'mouse'; button: number }
  | { type: 'keyboard'; keycode: number; modifiers: number }
  | { type: 'macro'; macroId: string }
  | { type: 'media'; command: string }
  | { type: 'dpi'; action: 'cycle' | 'up' | 'down' | 'sniper' }
  | { type: 'disabled' };

export interface ButtonBinding {
  zoneId: string;
  action: ActionType;
  secondaryAction?: ActionType; // e.g. G-Shift layer
}

export interface MacroStep {
  type: 'keydown' | 'keyup' | 'delay';
  value: number; // hid keycode or delay ms
}

export interface MacroDefinition {
  id: string;
  name: string;
  repeatMode: 'once' | 'repeat' | 'hold';
  repeatCount: number;
  steps: MacroStep[];
}
```

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

The `openmouse-v2` architecture (`crates/openmouse-ui/` built with `rune` and `rune-kit`, not React/TypeScript) implements a high-performance immediate-mode UI framework. Below is the capability matrix comparing original web app features against `openmouse-v2`:

| Capability / Feature | Original Web App | OpenMouse v2 (`rune` / `rune-kit`) | Parity Status | Notes & Implementation Gaps |
| :--- | :--- | :--- | :--- | :--- |
| **Interactive Mouse Map** | SVG silhouette with hover/select zones (`ButtonMap.tsx`) | `mouse_map.rs` with `mouse_shape`, zones (`lmb`, `rmb`, `mmb`, `side4`, `side5`, `dpi`) | **At Parity** | Fully implemented in `mouse_map.rs` using `rune::Shape` and canvas rendering. |
| **Button Remap Dropdown** | Searchable command picker & category tabs | Basic preset action list (`ACTIONS`) | **Partial** | v2 lacks full 200+ command search popover (`command-search.ts`) and keystroke recorder. |
| **Magnetic Actuation / Travel** | Sliders for 0.1–4.0mm and rapid trigger | Not implemented in base UI view | **Missing** | Requires adding `MagneticTravel` card widget to `device.rs` or bento layout for Hall-effect mice. |
| **Lighting Tab & Editor** | Full RGB picker, breathing, cycle, wave, brightness | Tab structure present, inner controls minimal | **Partial** | `ColorPicker.tsx` and advanced lighting animation editors need porting to `rune-kit`. |
| **Macro Recorder & Steps** | Full step editor, delay editing, loop counts | Not implemented | **Missing** | Macro recording state machine and step editing table missing in v2 protocol client. |
| **Onboard Memory Profiles** | Logitech / Incott onboard profile slot manager | Profile store overrides banner present | **Partial** | Profile switching works, but vendor onboard memory slot programming is stubbed. |
| **Keyboard Layers (Nape/ROG)** | Multi-layer tabs (Base, Fn1, Fn2, Mac) | Not implemented | **Missing** | Required for Keychron/ROG split and keyboard devices in v2. |

### Prioritized Implementation Checklist for OpenMouse v2 (`rune` / `rune-kit`)
1. **Expand `mouse_map.rs` Command Picker:** Implement a popup modal/overlay for searching and binding full HID keycodes and media keys beyond the basic 5 actions.
2. **Implement Magnetic Actuation Card:** Add UI sliders for actuation travel (`0.1mm - 4.0mm`) and Rapid Trigger toggles for supported hall-effect devices.
3. **Port Lighting Control & Color Picker:** Build an RGB color wheel / hex input component in `rune-kit` for the Lighting tab.
4. **Add Macro Step Editor View:** Create a table view in `device.rs` supporting macro step recording, delay insertion, and loop count configuration.
5. **Multi-Layer Support for Keyboards:** Add layer tab strips to support Keychron/ROG layer remapping.
