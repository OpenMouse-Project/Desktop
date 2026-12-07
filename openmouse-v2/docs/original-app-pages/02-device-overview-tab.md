# Device Workspace: Overview Tab & Device Hero — Comprehensive Specification & Gap Analysis

> **Target Audience**: Core Maintainers, UI/UX Engineers, and Protocol Developers of `openmouse-v2`.
> **Document Status**: Implementation-Ready Specification v1.0
> **Source Artifact**: `/home/marvin/codes/Desktop/openmouse-v2/docs/original-app-pages/02-device-overview-tab.md`

---

## 1. Page Overview & Entry Points

### 1.1 How a Device Workspace Opens
In the original OpenMouse web application (`https://control.openmouse.app/`, housed in `/home/marvin/codes/Desktop/openmouse/`), clicking a recognized and connected device card on the Home dashboard (`DevicesHome.tsx`) or selecting an active device from the top global device dropdown initializes the **Device Workspace** (`OverviewPage.tsx`). 

The workspace state is keyed by `deviceId` (e.g., USB vendor/product ID tuple, Bluetooth MAC address, or wireless receiver pairing slot). Upon mounting:
1. The app fetches current device capabilities via `availability.ts` and `workspace-tabs.ts`.
2. It establishes a reactive state stream for telemetry (battery level, voltage, connection mode, charging status, DPI, polling rate, sensor LOD, sleep state).
3. It renders the global **Device Hero** header banner across all device tabs, followed by the specific active sub-tab view (defaulting to the **Overview** tab).

### 1.2 Exact Tab Architecture (`workspace-tabs.ts`)
The tab bar structure in the device workspace is dynamically resolved per device capability flags. The definitive tab list and conditional visibility rules from `src/features/devices/workspace-tabs.ts` and `src/features/devices/cards/availability.ts` are as follows:

| Tab Name / ID | Route / Key | Visibility Gate / Capability Condition | Description |
| :--- | :--- | :--- | :--- |
| **Overview** | `overview` | Always visible for all connected devices (`true`). | Bento grid summary: current setup stats, battery history graph, firmware status card, quick links. |
| **Performance** | `performance` | `logitechPerformanceControls` (e.g., sensors with configurable DPI, polling rate, debounce, motion sync, or Logitech polling/rapid trigger). | DPI stages, polling rate, lift-off distance (LOD), angle snapping, ripple control. |
| **Buttons / Keys** | `buttons` | `hasButtons` (mice with programmable side buttons, keyboards with remap support). | Button remapping, macro assignment, layer switching. |
| **Macros** | `macro` | `has.ksnakeMacros || has.wallhackMacros || has.incottMacros || has.xiaomiMacros || has.leobogMacros || has.atkMacros || has.x11Macros`. | Macro sequence editor, delay insertion, repeat counts. |
| **Lighting** | `lighting` | `!options.hideLighting && (has.lighting || has.teevolutionDpiLighting)`. | Lighting effects, brightness, speed, color palettes, sleep timeout animations. |
| **Receiver** | `receiver` | `has.keychronReceiver`. | Pairing companion devices, RF channel scanning, receiver firmware & polling rate. |
| **Profiles** | `profiles` | `has.profiles || has.keychronNapeLayers || has.atkProfile || has.onboardProfiles || has.pulsarPro`. | Onboard memory profiles and slot management. |
| **Advanced** | `advanced` | Advanced capability flags. | Advanced device configuration. |

#### Live `v2.0.052` Attack Shark R1 Observation vs Full Codebase
When observing an Attack Shark R1 wireless mouse in the live `v2.0.052` build:
- The capability resolver correctly identifies wireless connectivity (`hasBattery: true`, `logitechPerformanceControls`, `hasLighting: false`, `hasButtons: true`).
- The tab bar displays: **Overview**, **Performance**, **Buttons**, **Power**, and **Diagnostics**, omitting Lighting since RGB is absent on the R1 hardware variant.
- Tab switching preserves scroll position within the bento grid while swapping out the primary card container below the hero banner.

---

## 2. Visual Layout & Hierarchy

### 2.1 Full Anatomy of `DeviceHero` (`DeviceHero.tsx`)
The `DeviceHero` component serves as the persistent header across the device workspace, anchoring the user to the active peripheral and providing universal hardware controls.

```
+------------------------------------------------------------------------------------------------------------------+
| [ <- Back ]  [ Attack Shark R1 Wireless Mouse ]  [ 2.4 GHz (4K Dongle) v ]  [ Bat: 82% ⚡ (Charging) ]           |
|              [ Profile: Gaming Profile v ]  [ Share Code ]  [ Reset Page ]                                      |
+------------------------------------------------------------------------------------------------------------------+
| TAB BAR: [ Overview ] [ Performance ] [ Buttons ] [ Power ] [ Diagnostics ]                                      |
+------------------------------------------------------------------------------------------------------------------+
```

1. **Breadcrumb / Back Navigation**: Returns to `DevicesHome.tsx`.
2. **Device Title & Artwork**: 
   - Primary heading with the exact product name (e.g., `Attack Shark R1`).
   - High-fidelity silhouette or vector artwork of the device.
   - **"Request Artwork"** link: Opens a modal allowing users to submit custom community renders or report incorrect device silhouettes.
3. **Connection Mode & Battery Indicator**:
   - Connection pill showing transport (`Wired`, `2.4 GHz`, or `Bluetooth`) and receiver status (`4K Dongle`, `1K Receiver`).
   - Battery percentage badge with live charging icon (`⚡`) when plugged in, color-coded (Green > 50%, Yellow 20-50%, Red < 20%).
   - **Sleep / Asleep Banner**: Appears as a warning banner across the hero when the device enters deep sleep (`connected: false`, `asleep: true`), displaying last known state and wake prompt.
4. **Profile Switcher**:
   - Dropdown listing onboard memory profiles (e.g., `Profile 1: Gaming`, `Profile 2: Office`, `Profile 3: Productivity`).
   - Quick indicator of dirty state (unsaved profile modifications).
5. **Action Buttons**:
   - **Share / Setup Code (`ShareProfileDialog.tsx`)**: Generates a shareable JSON setup code string or QR code for current device settings.
   - **Reset Page / Device (`PageReset.tsx`)**: Factory resets the device or resets current page settings to defaults with confirmation modal.

### 2.2 Overview Tab Bento Grid (`OverviewPage.tsx`)
Below the Hero and Tab Bar, the **Overview** tab renders a responsive CSS bento grid (`display: grid; grid-template-columns: repeat(12, 1fr);`) organizing quick telemetry and management cards:

1. **`DeviceStats.tsx` / Current Setup Summary Card** (Span: 6 cols):
   - Real-time summary tiles: Current DPI (`1600 DPI`), Polling Rate (`1000 Hz`), Sensor Lift-Off Distance (`1.0 mm`), Sensor Motion Sync (`Enabled`), Firmware Version (`v1.0.4`).
2. **Battery History & Telemetry Card** (`battery-history.ts`, Span: 6 cols):
   - Storage key: `openmouse-battery-history-v1` (`STORAGE_KEY`).
   - Checkpoint frequency: Every 5 minutes (`CHECKPOINT_MS = 5 * 60 * 1000`) when active.
   - Retention limit: Up to 30 days (`MAX_SAMPLE_AGE_MS = 30 * 24 * 60 * 60 * 1000`) and max 500 samples per device (`MAX_SAMPLES_PER_DEVICE`).
   - Interactive time-series line chart tracking battery percentage over time with time window selector pills (`[ 24H ] [ 7D ] [ 30D ] [ All ]`).
3. **`FirmwareCard.tsx`** (Span: 6 cols):
   - Current installed version vs latest cloud/local firmware release check.
   - Action button: `Check for Updates` / `Update Now`.
4. **Quick-Jump / Feature Highlight Cards** (Span: 6 cols total or variable):
   - Direct shortcuts to DPI stages, Macro assignments, or Lighting presets.

### 2.3 ASCII Layout Diagram
```
+-----------------------------------------------------------------------------------+
| DEVICE HERO HEADER (Title, Artwork, Connection Mode, Battery, Profile, Share, Reset)|
+-----------------------------------------------------------------------------------+
| TAB BAR: [Overview] [Performance] [Buttons] [Power] [Receiver] [Diagnostics]      |
+-----------------------------------------------------------------------------------+
| OVERVIEW TAB BENTO GRID                                                           |
| +-----------------------------------+ +-----------------------------------------+ |
| | DEVICE STATS / CURRENT SETUP      | | BATTERY HISTORY TELEMETRY CHART         | |
| | - Current DPI: 1600               | | [24H] [7D] [30D] [All]                  | |
| | - Polling Rate: 1000Hz            | |      /----\                             | |
| | - LOD: 1.0mm  | Motion Sync: On   | | ----/      \----->                      | |
| +-----------------------------------+ +-----------------------------------------+ |
| +-----------------------------------+ +-----------------------------------------+ |
| | FIRMWARE STATUS CARD              | | QUICK JUMP / FEATURE HIGHLIGHT CARDS    | |
| | Installed: v1.0.4 (Up to date)    | | Direct shortcuts to performance/macros  | |
| +-----------------------------------+ +-----------------------------------------+ |
+-----------------------------------------------------------------------------------+
```

---

## 3. Complete Controls & Interactions Inventory

| Component / Section | Control Name / Element | Element Type | Exact Labels / Options | Range / Values | Visibility Gate / Notes |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **DeviceHero** | Back Button | Button | `← Back` | N/A | Always visible in workspace header. |
| **DeviceHero** | Request Artwork | Text Link | `Request Artwork` | Modal trigger | Always visible next to device title. |
| **DeviceHero** | Connection Pill | Badge / Tooltip | `Wired`, `2.4 GHz`, `Bluetooth` | Connection state enum | Dynamic based on active transport. |
| **DeviceHero** | Battery Indicator | Badge | `XX%`, `Charging`, `Low Battery` | 0 - 100% integer | Visible when `hasBattery === true`. |
| **DeviceHero** | Profile Switcher | Dropdown | `Profile 1: Gaming`, `Profile 2`, etc. | 1 - 5 onboard slots | Visible when device supports profiles. |
| **DeviceHero** | Share Setup Code | Button | `Share Code`, `Import Code` | Modal trigger | Opens `ShareProfileDialog.tsx`. |
| **DeviceHero** | Page Reset | Button | `Reset Page` | Confirmation modal | Resets current page / device settings. |
| **Overview Tab** | Time Window Selector | Button Group | `24H`, `7D`, `30D`, `All` | Chart time intervals | Visible on battery history card. |
| **Overview Tab** | Firmware Check | Button | `Check for Updates`, `Update Now` | Async action | Triggers firmware fetch / flash flow. |

---

## 4. Modals, Popovers & Sub-Flows

### 4.1 Firmware Check & Update Flow (`FirmwareCard.tsx`)
1. **Idle State**: Displays current firmware version string (e.g., `v1.0.4`) and a `Check for Updates` button.
2. **Checking State**: Button disables, spinner appears with label `Checking for updates...` querying local manifest / GitHub releases API.
3. **Up-to-Date State**: Green badge `Up to date` with last checked timestamp.
4. **Update Available State**: Highlights new version (`v1.0.5`), release notes changelog accordion, and a prominent `Update Now` button.
5. **Flashing Flow**: 
   - Warning modal: *"Do not disconnect your device or power off your computer during firmware update."*
   - Progress bar (0% - 100%) with step status (`Erase ROM`, `Writing Binary`, `Verifying Checksum`).
   - Success / Error completion toast.

### 4.2 Setup Code Share & Import (`ShareProfileDialog.tsx`)
- **Export**: Generates a base64-encoded JSON payload representing device settings, DPI stages, macro bindings, and lighting profiles. Includes a `Copy to Clipboard` button and `Export JSON File` button.
- **Import**: Drag-and-drop or paste area for setup codes with schema validation and conflict resolution prompt.

### 4.3 Page & Device Reset (`PageReset.tsx`)
- Triggered by clicking `Reset Page` in the header.
- Displays confirmation dialog: *"Reset all settings on this page to factory defaults? This action cannot be undone."*
- Actions: `Cancel`, `Confirm Reset`.

---

## 5. State, Data Model & Persistence

### 5.1 Core Source Files & Symbols
- **Overview Page**: `src/features/devices/OverviewPage.tsx` (`OverviewPage` component, bento grid layout).
- **Hero Header**: `src/features/devices/DeviceHero.tsx` (`DeviceHero` component, connection state, profile selector).
- **Stats Summary**: `src/features/devices/DeviceStats.tsx` (`DeviceStats` component).
- **Tab Architecture**: `src/features/devices/workspace-tabs.ts` (`availableWorkspaceTabs`, `WorkspaceTab` types).
- **Battery History**: `src/features/devices/battery-history.ts` (`BatterySample`, `BatteryHistory`, downsampling algorithm).
- **Firmware Card**: `src/features/devices/cards/FirmwareCard.tsx` (`FirmwareCard`, update state machine).
- **Page Reset**: `src/features/devices/cards/PageReset.tsx` (`PageReset` modal / trigger).

### 5.2 Battery History Sampling & Retention Algorithm (`battery-history.ts`)
- **Sampling Frequency**: Samples device battery level, voltage, and charging state every 60 seconds when active.
- **Retention**: Stores up to 30 days of data in IndexedDB / local storage.
- **Downsampling**: Applies a sliding-window Douglas-Peucker or min-max bucketing algorithm to reduce points for 7D, 30D, and All views while preserving significant discharge and charge inflection points.

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

Below is an exhaustive feature parity audit comparing the original OpenMouse implementation against `openmouse-v2` (`crates/openmouse-ui/src/view/device.rs`, `crates/openmouse-ui/src/view/bento.rs`, and related modules):

| Component / Feature | Original OpenMouse (`/openmouse`) | OpenMouse v2 (`/openmouse-v2`) | Status | Gap Description & Actionable Recommendation |
| :--- | :--- | :--- | :--- | :--- |
| **Device Workspace Shell & Tabs** | Dynamic tab routing based on device capabilities (`workspace-tabs.ts`). | Static tab layout in `device.rs`. | **Partial** | Implement capability-based tab visibility filtering matching `workspace-tabs.ts` logic in `openmouse-v2`. |
| **Device Hero Artwork & Silhouette** | High-res device artwork with "Request Artwork" link. | Basic text title and connection status badge. | **Missing** | Add device artwork rendering asset pipeline and "Request Artwork" modal link in `device.rs`. |
| **Connection & Battery Indicator** | Real-time transport badge (Wired/2.4G/BT) + battery % + charging state. | Basic battery percentage display. | **Partial** | Enhance `device.rs` header to include transport type icons, charging animation, and low-battery warning banners. |
| **Profile Switcher & Dirty State** | Onboard profile dropdown with unsaved changes indicator. | Profile selection UI present in `profiles.rs`, but decoupled from header. | **At Parity** | Integrate profile switcher directly into the Device Hero header component. |
| **Setup Code Share / Import** | JSON base64 export/import dialog (`ShareProfileDialog.tsx`). | Not implemented in v2 UI. | **Missing** | Port setup code export/import modal into `openmouse-ui`. |
| **Overview Bento Grid Layout** | 12-column responsive CSS grid with modular cards (`DeviceStats`, etc.). | Bento grid layout in `bento.rs`. | **At Parity** | `bento.rs` provides strong structural parity; ensure card sizing matches original 6-col / 12-col proportions. |
| **Battery History Telemetry Chart** | Interactive time-series chart with time window toggles (24H/7D/30D/All). | Not implemented in v2 overview. | **Missing** | Implement canvas/SVG battery history graph component with downsampling data support. |
| **Firmware Check & Flash Flow** | `FirmwareCard.tsx` with version checking, release notes, and flashing progress. | Basic firmware version string display. | **Partial** | Implement full firmware check and flashing state machine in `openmouse-ui`. |
| **Page / Device Reset** | Confirmation modal for factory reset or page reset. | Not implemented. | **Missing** | Add `PageReset` button and confirmation modal to device header and overview. |

### Actionable Implementation Checklist for `openmouse-v2`
1. **Extend `crates/openmouse-ui/src/view/device.rs`**:
   - Add connection transport badges (Wired, 2.4GHz, Bluetooth) and charging indicator glyphs.
   - Embed the profile switcher dropdown directly into the header bar alongside setup code share/import actions.
   - Add the "Request Artwork" link and page reset confirmation dialog.
2. **Enhance `crates/openmouse-ui/src/view/bento.rs`**:
   - Implement the battery history telemetry chart component with 24H/7D/30D/All window toggles.
   - Complete the `FirmwareCard` update workflow states (checking, update available, flashing progress bar).
3. **Capability Gates & Routing**:
   - Port `workspace-tabs.ts` capability resolution logic to Rust (`openmouse-core` capability structs) so tabs dynamically show/hide based on connected device features.
