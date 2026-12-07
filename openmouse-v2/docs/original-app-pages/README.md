# OpenMouse v2: Master Index & Cross-Page Feature-Parity Roadmap

This master index synthesizes all 12 completed page specification and feature-parity documents in [`./`](./) for the `openmouse-v2` Rust workspace (`crates/openmouse-ui` built on `rune` / `rune-kit`, backed by the native `openmoused` daemon, `openmouse-core`, `openmouse-protocol`, and `openmouse-platform`).

---

## 1. Overview & Ground-Truth Sources

The specifications in this directory are derived from four rigorous ground-truth sources:
1. **Live Web App (`v2.0.052`)**: `https://control.openmouse.app/` (Verified live in Helium browser with Attack Shark R1 receiver connected via WebHID).
2. **Original Web App Source (`v2.0.0`)**: Located at `/home/marvin/codes/Desktop/openmouse/` (Preact/Vite single-page application with Tailwind CSS, Lucide icons, and browser storage persistence).
3. **Official OpenMouse Desktop `v1.2.0` USB Routing Showcase**: Released via [@openmouseapp on X](https://x.com/openmouseapp/status/2128942463406817304) (6 video frames analyzed for canvas wiring, port maps, and mouse health recommendations).
4. **Current `openmouse-v2` Rust Workspace**: The target native desktop rewrite (`crates/openmouse-ui` using `rune`/`rune-kit`, `openmoused` daemon enforcing single HID ownership via `flock`, `openmouse-core` engine, and IPC transport).

### Cross-References to Sibling Architectural Docs
- [`../hardware-quirks.md`](../hardware-quirks.md): CompX report descriptors, `0xA0` handshakes, pacing policy (`1000 ms` for `SET_FEATURE`), and sensor quirks.
- [`../bridge-dongle-comparison.md`](../bridge-dongle-comparison.md): Wireless receiver protocols, dual-device pairing, and battery telemetry.
- [`../ui-core-contract-audit.md`](../ui-core-contract-audit.md): UI component contracts, rune-kit bindings, and headless test harness requirements.

---

## 2. Page Documentation Index

| # | Spec Document | Original Route / Entry Point | Current `openmouse-v2` Module(s) | Parity Status | Primary Remaining Gaps |
|---|---|---|---|---|---|
| **00** | [`00-app-shell-and-navigation.md`](./00-app-shell-and-navigation.md) | `/*` (Global layout, sidebar, headers) | `openmouse-ui` (`shell.rs`, `sidebar.rs`) | **Partial** | Toast notifications stack, global command palette (`Ctrl+K`), pending changes floating bar |
| **01** | [`01-devices-home.md`](./01-devices-home.md) | `/` (Devices grid & connection hub) | `openmouse-ui` (`views/devices.rs`) | **At Parity** | Multi-device grid layout, WebHID permission flow replaced by daemon auto-discovery |
| **02** | [`02-device-overview-tab.md`](./02-device-overview-tab.md) | `/device/:id/overview` (Device hero & bento) | `openmouse-ui` (`views/overview.rs`) | **Partial** | Battery history sparkline chart (`battery-history.ts`), firmware OTA update flow |
| **03** | [`03-device-performance-tab.md`](./03-device-performance-tab.md) | `/device/:id/performance` (DPI, polling, lift-off) | `openmouse-ui` (`views/performance.rs`) | **Partial** | DPI stage sliders with color chips, MotionSync toggle, angle snapping graph |
| **04** | [`04-device-buttons-and-macros-tab.md`](./04-device-buttons-and-macros-tab.md) | `/device/:id/buttons` (Key remapping & lighting) | `openmouse-ui` (`views/buttons.rs`) | **Partial** | Visual mouse interactive mapper SVG, macro step builder, RGB zone lighting picker |
| **05** | [`05-device-advanced-and-diagnostics-tab.md`](./05-device-advanced-and-diagnostics-tab.md) | `/device/:id/advanced` (31 advanced cards) | `openmouse-ui` (`views/advanced.rs`) | **Missing** | 31 modular `AdvancedCards`, sensor ripple tests, HID++ sector hex dump viewer |
| **06** | [`06-device-keyboard-workspaces.md`](./06-device-keyboard-workspaces.md) | `/device/:id/keyboard` (Matrix & actuation) | `openmouse-ui` (`views/keyboard.rs`) | **Missing** | Hall-effect actuation curve editor, Rapid Trigger sensitivity, Keychron latency graph |
| **07** | [`07-games-and-profiles.md`](./07-games-and-profiles.md) | `/games` (Profile auto-switching catalog) | `openmouse-ui` (`views/games.rs`) | **Partial** | Executable path process matcher (`/proc` scanner), cloud profile export/import sync |
| **08** | [`08-hardware-test.md`](./08-hardware-test.md) | `/test` (Sensor tracking & jitter lab) | `openmouse-ui` (`views/test.rs`) | **Partial** | Polling rate stability histogram (`hz-stats`), surface calibration jitter test canvas |
| **09** | [`09-usb-routing.md`](./09-usb-routing.md) | `/usb-routing` (Desktop topological wire map) | `openmouse-ui` (`views/usb_routing.rs`) | **Missing** | Cubic Bézier wire canvas, USB hub port occupancy map, health recommendation engine |
| **10** | [`10-settings.md`](./10-settings.md) | `/settings` (App preferences & daemon config) | `openmouse-ui` (`views/settings.rs`) | **Partial** | Glass blur density slider, instant flash toggle, daemon log level switcher |
| **11** | [`11-bridge-companion.md`](./11-bridge-companion.md) | Global Bridge Status pill & modal popup | `openmouse-ui` (`components/bridge_pill.rs`) | **Intentionally Retired** (Native Daemon) | Replaced by native `openmoused` IPC service status indicator (no web bridge HTTP polling needed) |

---

## 3. Cross-Page Feature Parity Matrix

| Capability Category | Original Web App (`openmouse`) | OpenMouse v2 (`openmouse-ui` + `openmoused`) | Parity Classification |
|---|---|---|---|
| **HID Transport & Ownership** | Browser WebHID API (`navigator.hid`) requiring per-session permissions | Native OS HID access via `openmoused` daemon holding exclusive `flock` | **Beyond Original (v2 Advantage)** |
| **Navigation & Shell** | Preact Router with Tailwind CSS sidebar and floating status pill | `rune` / `rune-kit` reactive shell with native layout and IPC event subscriptions | **At Parity** |
| **Devices Hub** | Card grid with WebHID device picker modal and battery badges | Daemon-managed device inventory with real-time USB hotplug detection | **At Parity** |
| **Performance Controls** | DPI stages, polling rate selector, Lift-Off Distance (LOD) | Core performance registry bindings with rate-limited `SET_FEATURE` pacing | **Partial** |
| **Button Remapping & Macros** | Graphical mouse button mapper with macro recorder and key store | Basic button profile config; macro recorder and interactive SVG mapping pending | **Partial** |
| **Advanced Settings & 31 Cards**| 31 modular feature cards (debounce, ripple control, motion sync) | Registry structure ready; individual advanced card UIs pending implementation | **Missing** |
| **Keyboard Workspaces (HE)** | Hall-effect actuation depth sliders, Rapid Trigger, Keychron curves | Keyboard layout renderer present; actuation curve and Rapid Trigger graphs pending | **Missing** |
| **Games & Profiles Catalog** | Game executable matcher with auto-profile switching | Profile storage in daemon JSON; `/proc` executable monitoring integration pending | **Partial** |
| **Hardware Test Lab** | Sensor tracking jitter canvas, polling rate stability graphs | Basic sensor polling stats; full visual jitter canvas and test suite pending | **Partial** |
| **USB Routing Topological Map** | Canvas wire simulator showing receiver-to-mouse latency paths | Architectural spec defined; interactive Bézier canvas and hub mapper pending | **Missing** |
| **Settings & Preferences** | Theme toggle, instant flash, cloud sync settings | Theme settings and daemon connection config; glass slider & instant flash pending | **Partial** |
| **Bridge Companion / Update** | HTTP client polling Python Bridge service (`localhost:8000`) | Native `openmoused` IPC socket (eliminates Python Bridge sidecar entirely) | **Intentionally Retired (Native Replaced)** |

---

## 4. Prioritized Page-by-Page Parity Roadmap for `openmouse-v2`

### Wave P0: Core Mouse & Daily UX Parity
*Focus: Stabilizing daily-driver mouse configuration without requiring browser WebHID.*
1. **App Shell & Navigation (`00`)**: Complete toast notification stack, pending changes floating bar (`Revert` / `Apply`), and keyboard shortcut navigation.
2. **Devices Home (`01`)**: Ensure flawless hotplug enumeration, battery percentage indicators, and clean connection state transitions.
3. **Overview Tab (`02`)**: Finalize device hero card, profile switcher, and battery state persistence.
4. **Performance Tab (`03`)**: Implement DPI stage sliders (1-5 levels with custom colors), polling rate selectors (125Hz-8000Hz), and LOD controls with rate-limited `SET_FEATURE` pacing.
5. **Settings (`10`)**: Implement daemon connection management, log level toggles, and UI theme preferences.

### Wave P1: USB Routing, Games/Profiles, Buttons/Macros, Hardware Verification & Daemon UX
*Focus: Bringing high-value differentiating features and diagnostics to parity.*
1. **Games & Profiles (`07`)**: Connect executable process monitoring (`/proc` scanner in `openmoused`) for automatic game profile switching.
2. **Buttons & Macros (`04`)**: Build interactive SVG mouse button click targets and macro sequence builder.
3. **Hardware Test (`08`)**: Implement sensor tracking jitter canvas, frequency distribution histogram, and latency benchmarking.
4. **USB Routing (`09`)**: Implement the official v1.2.0 topological wire map canvas with cubic Bézier curves, polling rate badges, and health recommendations.
5. **Daemon UX (`11`)**: Replace old Python bridge modal with clean native `openmoused` connection status indicator and auto-reconnect logic.

### Wave P2: Advanced Cards & Brand-Specific Diagnostics
*Focus: Implementing the deep feature catalog for enthusiast mice.*
1. **Advanced & Diagnostics Tab (`05`)**: Systematically implement all 31 modular `AdvancedCards` (sensor ripple control, angle snapping, sleep timeout, debounce latency, debounce filter, motion sync, ripple test canvas, and HID++ sector hex dump viewer).
2. **Brand-Specific Extensions**: Add specialized parameter panels for Logitech (HID++ 2.0/4.0), Razer, Attack Shark, Keychron, and custom OEM sensors (PixArt PAW3395/3950).

### Wave P3: Keyboard Workspaces & Hall-Effect Actuation
*Focus: Advanced magnetic switch tuning and macro capabilities.*
1. **Keyboard Workspaces (`06`)**: Full mechanical & magnetic keyboard matrix renderer, per-key Hall-effect actuation depth sliders (0.1mm - 4.0mm), Rapid Trigger sensitivity tuning, Keychron force-displacement curve graph, and VIA-compatible macro backup/restore.

---

## 5. How to Use These Docs

Each specification document in [`./`](./) adheres to a strict **6-section uniform contract** designed for engineers and AI coding agents:
1. **Page Overview & Entry Points**: Routing, URL structure, purpose, and live vs. local observations.
2. **Visual Layout & Hierarchy**: Structural breakdown, component nesting, and ASCII layout diagrams.
3. **Complete Controls & Interactions Inventory**: Comprehensive table of every button, slider, toggle, and input with DOM selectors, interaction events, and reactive bindings.
4. **Global Modals, Dialogs & Sub-Flows**: Step-by-step state machines for popovers, permission flows, and confirmation dialogs.
5. **State, Data Model & Persistence**: Core Rust structs, TypeScript/Preact counterparts, storage keys, and background polling loops.
6. **Feature Parity Gap Analysis & Implementation Checklist**: Side-by-side comparison tables (`openmouse` vs `openmouse-v2`) and actionable itemized checkboxes for implementation.

When tackling a specific view in `crates/openmouse-ui`, read the corresponding markdown spec first to ensure 100% fidelity with the original app design and robust error/edge-case handling.
