# OpenMouse Devices Home Page (`/`) — Specification & Parity Gap Analysis

> **Document Version:** 1.0.0  
> **Target Scope:** Original OpenMouse Web App (`https://control.openmouse.app/`) vs. `openmouse-v2` (`crates/openmouse-ui`, `openmouse-core`, `openmouse-daemon`)  
> **Assigned File Path:** `/home/marvin/codes/Desktop/openmouse-v2/docs/original-app-pages/01-devices-home.md`

---

## 1. Page Overview & Entry Points

### Purpose & Role in the Application
The **Devices Home Page** (`/`) serves as the primary landing page and device orchestration hub of the OpenMouse application. When a user launches the app or clicks the **Devices** navigation item in the shell sidebar/rail, they land on this view. Its core responsibilities are:
1. **Multi-Device Dashboard:** Displaying all connected, paired, or recently authorized physical mice and keyboards in a horizontal scrollable shelf (`.om-shelf`) or card grid.
2. **Device State Management:** Surfacing live connection statuses (`Connected`, `Not Connected`, `Sleeping`, `Reconnecting`), battery levels, transport types (USB, 2.4GHz Wireless, Bluetooth, Bridge), and quick hardware specs.
3. **Primary Entry Point for Configuration:** Providing direct navigation ("Configure" / "Open") into individual device control panels (Buttons, Sensor, Lighting, Advanced).
4. **Device Onboarding & Discovery:** Offering an explicit **Add Device** card and WebHID / Bridge picker flow for onboarding new peripherals.
5. **Maintenance & Removal:** Allowing users to rename, disconnect, or forget (revoke authorization for) paired devices via an action menu (`DeviceMenu`).

### Live `v2.0.052` vs. Local `v2.0.0` Observations
- **Original App (`v2.0.052`):** Built as a React SPA leveraging the browser's WebHID API directly, complemented by an optional OpenMouse Bridge sidecar for restricted vendor transports (e.g. Razer / Logitech proprietary HID++ reports blocked by Chrome's security sandbox). Features fluid touch/mouse horizontal shelf scrolling, dynamic mouse artwork fetched from Cloudflare R2 (`img.openmouse.app`), and live animated showcase renders on the Add Device placeholder.
- **`openmouse-v2` Local Architecture:** Built as an egui-inspired native desktop UI (`openmouse-ui`) communicating via IPC over Unix domain sockets / named pipes with `openmoused` (the background daemon holding exclusive OS `flock` and HID ownership). While native enumeration automatically populates `openmoused` hidraw devices without manual browser picker prompts, the UI needs robust multi-device home cards, options menus, high-fidelity artwork rendering, sleeping/offline badges, and preview/mock modes.

---

## 2. Visual Layout & Hierarchy

### Structural Breakdown
- **Page Header (`.om-page-head`):**
  - **Title:** `Devices` (`nav.devices` localization key, 24px bold font, tight letter spacing).
  - **Subtitle:** `Your devices` (`home.subtitle` when devices are present) or `Connect a mouse or keyboard to get started` (`empty.title` when 0 devices are connected).
- **Device Shelf (`.om-shelf`):**
  - Positioned relative, housing a horizontal scrolling track (`.om-shelf-track`) with `scroll-snap-type: x mandatory`.
  - Header controls (`.om-shelf-head`) featuring overflow navigation arrows (`ChevronLeft`, `ChevronRight`) and pagination dots (`.om-shelf-dots`) when cards exceed container width.
- **Device Cards (`.om-device-block`):**
  - Dimensions: `minmax(280px, 330px)` width, min-height `clamp(440px, 58vh, 560px)`.
  - Background styling: Deep gradient surface (`.surface-1` with radial tint glow `rgb(var(--tint-rgb) / 0.05)`). Live devices use an accent tint glow (`rgb(var(--accent-rgb) / 0.16)`) and subtle border ring (`inset 0 0 0 1px rgb(var(--accent-rgb) / 0.24)`).
  - Empty state (`.om-home.is-empty`): Expands card size (`minmax(300px, 420px)`, min-height up to 620px) with prominent primary call-to-action button.

### ASCII Layout Diagram
```
+-----------------------------------------------------------------------------------------+
| Devices                                                                        [<] [>]  |
| Manage connected peripherals and add new hardware.                                      |
+-----------------------------------------------------------------------------------------+
|                                                                                         |
|  +---------------------------+  +---------------------------+  +---------------------+  |
|  | Logitech G502 X Plus    [•]  |  | Razer Viper V3 Pro      [•]  | Add New Device      |  |
|  | Connected      [ ... ]    |  | Connected      [ ... ]    |  |                     |  |
|  | 98% · 1000Hz · Wireless   |  | 42% · 8000Hz · Bridge     |  | Connect via WebHID  |  |
|  |                           |  |                           |  | or native daemon.   |  |
|  |       [ MOUSE ART ]       |  |       [ MOUSE ART ]       |  |   [ ARTWORK SHOWCASE ]|  |
|  |                           |  |                           |  |                     |  |
|  | [      Configure      ]   |  | [      Configure      ]   |  | [   + Add Device    ] |  |
|  +---------------------------+  +---------------------------+  +---------------------+  |
|                                                                                         |
+-----------------------------------------------------------------------------------------+
```

### Card Metadata & Content Inventory
Each connected device card displays:
1. **Header (`.om-device-block-top`):**
   - **Device Name:** E.g., `"Logitech G502 X Plus"` (truncated with ellipsis if too long).
   - **Status Badge:** Green glowing dot (`.om-dot.is-ok`) with `"Connected"` (`side.connected`) or grey badge with `"Not connected"` (`home.notConnected`).
   - **Device Menu Trigger (`.om-icon-btn`):** Three-dot menu (`MoreHorizontal`) for secondary actions.
2. **Metadata Subtitle (`.om-device-block-meta`):**
   - Dot-separated string: `[Brand] · [Kind (Mouse / Keyboard / Receiver)] · [Transport (Bridge / USB / Wireless)]`. E.g., `"Logitech · Mouse · Wireless"`.
3. **Device Stats / Quick Status (`.om-stats`):**
   - Battery percentage icon & level (e.g., `98%`), polling rate (`1000Hz`), or sleeping hint (`"Move mouse to wake"`).
4. **Product Artwork (`.om-device-block-art`):**
   - Centered product render (`.om-device-render`) with drop shadow and radial floor shadow (`.om-device-block-art::after`). Portrait aspect ratio adjustment for tall chassis (e.g. Noir S1, M2-NEX). Falls back to `unknown-device.png` or `unknown-keyboard.png` on error.
5. **Primary Action Button (`.om-device-block-action`):**
   - Full-width button labeled `"Configure"` (`home.configure`) for live/connected devices or `"Open"` (`home.open`) for offline/authorized devices.

---

## 3. Complete Controls & Interactions Inventory

| UI Element / Component | Trigger / Interaction | Preconditions | Side Effects & Actions |
| :--- | :--- | :--- | :--- |
| **Card Hitbox** (`.om-device-block-hit`) | Click / Tap anywhere on card body | Device card is rendered | Navigates to device control view (`control.openDeviceOverview(device.index)`). |
| **Configure Button** (`.om-device-block-action`) | Click / Tap | Card is focused/hovered | Triggers navigation to the device's feature tabs (Buttons, Sensor, Lighting). |
| **Device Menu Trigger** (`MoreHorizontal`) | Click / Tap | None | Opens dropdown menu (`.om-device-menu-pop`) with `Configure` and `Remove` options. |
| **Menu Item: Configure** | Click / Tap | Menu open | Calls `control.openDeviceOverview(device.index)`. Closes menu. |
| **Menu Item: Remove / Forget** (`Trash2`) | Click / Tap | Menu open | Switches menu mode to confirmation dialog (`is-confirm`) asking `"Remove [Device Name]?"`. |
| **Confirm Remove: Cancel** | Click / Tap | Confirmation dialog open | Aborts removal, resets menu state to closed. |
| **Confirm Remove: Delete** | Click / Tap | Confirmation dialog open, not busy | Calls `control.removeAuthorizedDevice(device.index)`, revokes authorization, closes menu. |
| **Add Device Button** (`+ Add Device`) | Click / Tap | Not currently connecting | Invokes WebHID browser picker (`control.connect()`), transitions button to `"Connecting..."` (`conn.connecting`). |
| **Shelf Pagination Dots** | Click / Tap | Overflow enabled (`state.overflow == true`) | Smooth-scrolls track to align selected card index into view. |
| **Shelf Arrow Buttons** | Click / Tap | Overflow enabled | Scrolls track left/right by one card step. |
| **Drag Scroll Track** | Mouse down, drag, release | Mouse pointer on track background | Enables grab cursor, updates `scrollLeft` dynamically; suppresses accidental click events on release. |

---

## 4. Modals, Popovers & Sub-Flows

### 1. `Device Options` Dropdown & Confirmation Dialog
- **Menu State Machine:** `"closed"` $\rightarrow$ `"menu"` $\rightarrow$ `"confirm"` (for dangerous removal) $\rightarrow$ `"closed"`.
- **Keyboard Navigation:** Pressing `Escape` closes the popover and returns focus to the trigger button (`.om-device-menu-trigger`). Clicking outside (`mousedown` event listener) dismisses the menu.
- **Confirmation Dialog (`.om-device-menu-pop.is-confirm`):** Modal-like popover card containing warning text (`tp(locale, "home.removeTitle", { name: device.name })`), descriptive body (`home.removeBody`), and action buttons (`Cancel` and solid red `Remove` button with trash icon).

### 2. WebHID Chooser & Permission Flows
- **Browser WebHID Picker:** Triggered by `control.connect()`. Invokes `navigator.hid.requestDevice({ filters: [...] })`.
- **Permission Denied / Cancelled:** If the user cancels the browser picker or permission is denied, the promise rejects, busy state clears, and the UI remains on the Devices Home page without crashing.
- **Bridge-Only Discovery:** For devices whose raw HID reports are intercepted by OS drivers or blocked by Chrome (e.g. certain Razer wireless dongles), OpenMouse falls back to WebSocket communication with the OpenMouse Bridge background service (`transport === "bridge"`).

### 3. Sleeping, Offline & Reconnecting States
- **Sleeping State:** When a wireless mouse enters low-power sleep mode, the device card displays a sleeping badge or hint (`"Mouse is sleeping — move to wake"`). Clicking sync or moving the physical mouse wakes the controller and triggers automatic readout refresh.
- **Offline / Not Connected:** Authorized devices that are currently unplugged or powered off show the `"Not connected"` badge and `"Open"` action button, allowing users to inspect cached settings or configure profiles offline.

---

## 5. State, Data Model & Persistence

### Core Data Structures & Source Files
- **React Components & View:**
  - `src/features/devices/DevicesHome.tsx`: Main shelf, card layout, showcase animation, device menu, and connect hooks.
  - `src/styles/home.css`: Layout grid, shelf scrolling, card hover glow, and mobile responsiveness.
  - `src/shared/device-images.ts`: Device image resolution engine (`resolveDeviceImageFilename`) matching display names to Cloudflare R2 assets or local overrides (`LOCAL_OVERRIDES`).
- **OpenMouse v2 Parity Equivalents:**
  - `crates/openmouse-ui/src/view/device.rs`: Native UI device readout, hero header, asleep banners, and tab navigation.
  - `crates/openmouse-ui/src/state.rs`: AppState managing device tiles, connection states, and active selection.

### Artwork Resolution (`device-images.ts`)
- Device artwork is resolved by inspecting the **reported product name** (`displayName`), rather than strict VID:PID mapping (since many wireless receivers share standard PIDs across multiple product lines).
- Fallback chain: Exact regex match on display name $\rightarrow$ specific product render filename $\rightarrow$ `unknown-device.png` or `unknown-keyboard.png`.

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

| Capability / Feature | Status | Parity Notes & Required Implementation in `openmouse-v2` |
| :--- | :--- | :--- |
| **Multi-Device Shelf / Card Grid** | **Partial** | `openmouse-v2` currently focuses on a single selected device readout in sidebar/tabs. Needs a dedicated Devices Home root view (`/`) displaying cards for all connected/paired devices. |
| **Device Connection Status & Transport Badges** | **At Parity** | `openmouse-v2` tracks `TileState::Connected`, `Asleep`, etc., but needs visual badge parity (green connected dot, transport tags like USB/Wireless/Bridge). |
| **Device Artwork & R2 / Local Render Fallbacks** | **Missing** | `openmouse-v2` currently lacks product artwork rendering in UI cards. Needs integration of device image lookup based on readout name and fallback to placeholders. |
| **Add Device Flow & Native Enumeration** | **Partial** | WebHID browser picker is replaced natively by `openmoused` hidraw enumeration. However, UI needs an explicit "Scan / Add Device" action or status indicator. |
| **Device Options Menu (Configure / Forget / Rename)** | **Missing** | `openmouse-v2` lacks the three-dot options menu (`DeviceMenu`) on cards for renaming, configuring, or revoking/forgetting paired devices. |
| **Sleeping / Offline State Handling** | **At Parity** | `openmouse-v2` implements `asleep_banner` and `asleep_empty_state` in `device.rs`, matching original app behavior. |
| **Interactive Showcase Animation** | **N/A (Native Replaced)** | Browser rotation animation of showcase mice is replaced by native desktop UI patterns. |

### Prioritized v2 Implementation Checklist
1. **[High]** Implement the Devices Home grid view in `openmouse-ui` (`view/device.rs` or new `view/home.rs`) when `selected_key` is null or Devices nav is selected.
2. **[High]** Add device options popover menu (Configure, Rename, Forget/Remove) to device cards.
3. **[Medium]** Integrate device product artwork rendering with fallback placeholders.
4. **[Medium]** Ensure robust handling and visual representation of multi-device switching directly from home cards.

---
*Specification successfully generated and written to `/home/marvin/codes/Desktop/openmouse-v2/docs/original-app-pages/01-devices-home.md`.*
