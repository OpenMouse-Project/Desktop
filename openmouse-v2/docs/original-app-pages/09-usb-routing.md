# OpenMouse Desktop USB Routing Page Specification (`v1.2.0`)

> [!NOTE]
> This document provides a comprehensive, implementation-ready specification for the **USB Routing** page of OpenMouse Desktop (`v1.2.0`), as showcased on the official [@openmouseapp X status 2128942463406817304](https://x.com/openmouseapp/status/2128942463406817304). It includes an exact feature-parity gap analysis against the current `openmouse-v2` codebase (`rune` / `rune-kit` UI + `openmouse-platform` Linux sysfs topology).

---

## 1. Page Overview & Entry Points

### Why USB Routing Exists
The USB Routing page is a high-performance diagnostic suite designed specifically for high-polling gaming mice (**1K, 2K, 4K, and 8K Hz**). 

Unlike web-based configuration tools (`control.openmouse.app`), which are strictly limited by WebHID API security and browser sandboxing (unable to inspect system PCI buses, host controller trees, DMA controllers, IRQ affinities, or system power-saving states), **OpenMouse Desktop** runs as a native system daemon (`openmoused`) with companion GUI client (`openmouse-ui`). It reads raw Linux `sysfs` USB topology (`/sys/bus/usb/devices/`), PCI device hierarchies, host controller vendor/device IDs, driver bindings, and power control files.

### Sidebar Placement & Navigation
- **Navigation Item**: Located in the primary desktop sidebar between **Device Tuning** and **Settings**.
- **Icon**: USB/Bus Topology icon.
- **Target Audience**: Enthusiasts and esports competitors diagnosing chipset detours, external hub bottlenecks, isochronous audio/webcam bus contention, and aggressive OS power-saving states that introduce micro-stutters or packet loss at 8K Hz.

---

## 2. Visual Layout & Hierarchy

Based on the 1920×1080 desktop application video frames, the page is structured into four primary vertical tiers:

```
+-----------------------------------------------------------------------------------------------------------------+
| Header: [USB Routing]                                            [Active ports] (Toggle) [Copy report] [?] [Rescan] |
+-----------------------------------------------------------------------------------------------------------------+
| Live Port Map (Hero Surface Card)                                                                               |
| Legend: ● CPU Direct   ● Chipset   ● Hub hop                                                                   |
|                                                                                                                 |
|  +--------------------+       +------------------------+       +---------------------------------------------+  |
|  | CPU Integrated     |       | Controller Card        |       | Root Ports & Devices                        |  |
|  | [Intel Core i9...] | ----> | ● CPU Direct           | ----> | P1: [Best Open]                             |  |
|  |                    |       |   0000:00:0d.0         |       | P2: [2.4G Wireless Mouse · Optimal]         |  |
|  +--------------------+       +------------------------+       | P3: [Audio / Stream · Hub Hop Warning]      |  |
|                                                                |   └─ H1: [USB 2.0 Hub]                      |  |
|                                                                |      └─ H1.1: [Webcam 4K]                   |  |
|                                                                +---------------------------------------------+  |
+-----------------------------------------------------------------------------------------------------------------+
| Mouse Health & Recommendations Card                                                                             |
| ● 2.4G Wireless Mouse · Root Port P2 · 4000 Hz · 12 Mb/s — Already on CPU Direct — leave it here.              |
| ● Logitech Pro X Superlight · Root Port P5 (Chipset) · 1000 Hz — Move directly to P1 (CPU Direct, 00:0d.0)    |
+-----------------------------------------------------------------------------------------------------------------+
| Quick Guide (4-Card Horizontal Strip)                                                                           |
| [1. CPU Direct Root Port]   [2. Chipset Root Port]   [3. External USB Hubs]   [4. Audio & Webcam Contention]   |
+-----------------------------------------------------------------------------------------------------------------+
```

### 1. Header Bar
- **Title**: `USB Routing` in large bold typography (`TITLE` style, text-base).
- **Active ports Toggle**: A native switch with label `Active ports` (`s.usb_active_only`), filtering out empty root ports when enabled.
- **Copy report Button**: Ghost button styled with clipboard state (`Copy report` -> `Copied ✓` with checkmark animation on trigger).
- **Quick Guide Trigger (`?`)**: Ghost button toggling the collapsible guide popover/banner.
- **Rescan Button**: Ghost button invoking immediate topology rediscovery (`rescan_usb()`).

### 2. Live Port Map (Hero Surface Card)
- **Header Row**: `Live Port Map` title on the left, right-aligned **Legend**:
  - `● CPU Direct` (Success green dot, e.g. `kit.c.success.fg`)
  - `● Chipset` (Accent blue dot, e.g. `kit.c.bg_accent`)
  - `● Hub hop` (Warning red/amber dot, e.g. `kit.c.warning.fg`)
- **3-Column Architecture**:
  1. **CPU Card (`cpu_col`, width 178px)**: Displays the host CPU model name (e.g., `Intel Core i9-14900K` or AMD Ryzen) with an integrated CPU silicon icon.
  2. **Controller Cards (`ctrls_col`, width 218px)**: Stacked host controller function cards (`CtrlGroup`), showing controller name (`CPU Direct` or `Chipset (PCIe xHCI)`), PCI address badge (e.g. `0000:00:0d.0`), and active device count / power draw.
  3. **Ports Column (`ports_scroll`)**: Scrollable list of physical root ports (`P1`..`P14`) and nested external hub child nodes (`H1`..`H3`, e.g., `3-6.1`), featuring color-coded status badges:
     - `Optimal` / `Best Open` (Green)
     - `Suboptimal` / `Audio / Stream` (Amber)
     - `Hub Hop` (Red badge/border warning)
- **Cubic Bézier Wires & Animated Pulses**: Smooth curved canvas lines connecting CPU -> xHCI Host Controllers -> Root Ports, traversed by animated pulse dots scaled to active polling rates (`pulse_speed(hz)`).

### 3. Mouse Health & Recommendations & Swap Plan
- **Mouse Health Card**: Lists every connected mouse-like device, its current physical root port, polling rate in Hz, speed in Mb/s, and a plain-language routing assessment.
- **Swap Plan Card (Actionable Green Banner)**: Concrete recommendation calculating optimal port swaps. For instance, when an isochronous USB webcam or audio interface occupies a precious CPU Direct root port while a 4K Hz gaming mouse is relegated to a Chipset (PCH) xHCI controller, the **Swap Plan** explicitly recommends:
  > *"Move webcam/audio device to Chipset Port P7 to free CPU Direct Port P1 for your 4000 Hz mouse."*
- **Power Saving Banner (Amber)**: Detects OS-level power management interfering with high-polling interrupt transfers:
  - **Windows**: `"Windows USB Selective Suspend is enabled"`
  - **Linux**: Equivalent `power/control=auto` USB autosuspend state across root hubs (`/sys/bus/usb/devices/usb*/power/control`).

### 4. Quick Guide (4-Card Grid)
Always-visible or collapsible 4-card educational strip explaining USB routing fundamentals:
1. **CPU Direct Root Port [Best]**: Connect high-polling mice (1K–8K Hz) here to eliminate DMI/chipset uplink latency and interrupt sharing.
2. **Chipset (PCH) Root Port [Good]**: Suitable for keyboards, storage, and peripherals where 1ms jitter is imperceptible.
3. **External USB Hubs [Avoid for mice]**: Introduces hub hops, transaction translator (TT) contention, and packet scheduling delays.
4. **Audio & Webcam Contention [Pro tip]**: Keep isochronous streaming devices (webcams, USB mics) off CPU Direct xHCI buses to prevent interrupt starvation for 4K/8K mice.

---

## 3. Complete Controls & Interactions Inventory

| UI Element | Type | Action / Interaction | State / Payload |
| :--- | :--- | :--- | :--- |
| `Active ports` Switch | Toggle Switch | Click | Toggles `s.usb_active_only`. Hides empty root ports when active. |
| `Copy report` Button | Ghost Button | Click | Copies structured Markdown report to clipboard; sets `s.usb_copied_at` to trigger temporary `Copied ✓` state. |
| `?` Guide Button | Ghost Button | Click | Toggles `s.usb_guide_open` state for the Quick Guide banner/popover. |
| `Rescan` Button | Ghost Button | Click | Invokes `st.rescan_usb()`, re-reading `/sys/bus/usb/devices/` and PCI topology. |
| Controller Card | Surface Card | Hover / Click | Highlights associated Bézier wires and root ports on canvas. |
| Port Card (Mouse) | Interactive Row | Hover / Click | Hover highlights route; Click selects node (`st.usb_inspect = Some(port_key)`), opening inline inspector. |
| Health Card Item | Interactive Row | Hover / Click | Hover highlights corresponding port; Click selects port for inspection. |
| Swap Plan Action | Button / Banner | Click | Automatically executes or guides user through recommended port swap. |
| Inline Inspector `Open device` | Button | Click | Navigates directly to the device's tuning/settings page. |
| Inline Inspector `Clear` | Button | Click | Clears `st.usb_inspect = None`, dismissing inspector bar. |

---

## 4. Modals, Banners & Sub-Flows

1. **Selected-Node Inline Inspector Bar**: When clicking any port card or health list item, an inspector bar appears at the bottom of the Live Port Map showing:
   - Device name, VID:PID, speed, power draw, bInterval, endpoint type.
   - **Hub Hop Warning** (if nested behind an external hub).
   - **`Open device`** button (jump to device control).
   - **`Clear`** button (dismiss inspection).
2. **Swap Plan Calculation Logic**: Scans all active controllers, identifies isochronous/high-bandwidth audio/video devices on CPU-direct controllers (`is_high_bandwidth == true && cpu_direct == true`), and pairs them with empty Chipset ports (`cpu_direct == false && device.is_none()`), generating a step-by-step relocation prompt.
3. **Power Saving Detection**: Reads kernel/OS power states. On Linux, inspects `/sys/bus/usb/devices/*/power/control`; if set to `auto`, surfaces the amber power warning banner.
4. **Clipboard Report Format (`build_report`)**:
   ```markdown
   # USB Routing Report
   CPU: Intel Core i9-14900K

   ## CPU Direct (0000:00:0d.0)
   - P1: Empty · Best Open
   - P2: 2.4G Wireless Mouse (1d57:fa60) · 12 Mb/s · 100 mA · 4000 Hz · Optimal

   ## Chipset (PCIe xHCI) (0000:00:14.0)
   - P1: USB 2.0 Hub (0451:8142) · 480 Mb/s · 500 mA · Connected
   - H1: Webcam 4K (046d:0892) · 480 Mb/s · 500 mA · Audio / Stream
   ```

---

## 5. State, Data Model & Platform Topology (`openmouse-v2`)

Verified symbols and structures from `openmouse-v2`:

- **`UsbDeviceInfo`** (`crates/openmouse-platform/src/usb_topology.rs`):
  ```rust
  pub struct UsbDeviceInfo {
      pub port_label: String,
      pub name: String,
      pub vid: u16,
      pub pid: u16,
      pub speed_mbps: u32,
      pub device_class: u8,
      pub is_mouse_like: bool,
      pub is_high_bandwidth: bool,
      pub usb_version: String,
      pub max_power_ma: u32,
      pub b_interval: Option<u32>,
      pub endpoint_type: String,
  }
  ```
- **`UsbController`**:
  ```rust
  pub struct UsbController {
      pub name: String,
      pub bus: u32,
      pub devices: Vec<UsbDeviceInfo>,
      pub contention: bool,
      pub pci_address: String,
      pub is_cpu_direct: bool,
      pub root_port_count: u32,
  }
  ```
- **`CtrlGroup` & Helpers** (`crates/openmouse-ui/src/view/usb_model.rs`):
  - `group_controllers(controllers: &[UsbController]) -> Vec<CtrlGroup>`
  - `group_ports(group: &CtrlGroup) -> Vec<PortCard>`
  - `best_open(groups: &[CtrlGroup]) -> Option<String>`
  - `port_pill(dev: Option<&UsbDeviceInfo>, cpu_direct: bool, is_best: bool) -> (String, PortPill)`
  - `polling_for(s: &AppState, dev: &UsbDeviceInfo) -> Option<f64>`
  - `build_report(s: &AppState) -> String`

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

| Feature / Component | Official v1.2.0 X Video Spec | Current `openmouse-v2` Implementation | Parity Status | Implementation Action / Delta |
| :--- | :--- | :--- | :--- | :--- |
| **Nested External Hubs (`H1..H3`)** | Displays tree nodes `H1`, `H1.1` for external hubs & hub-connected devices. | `usb_topology.rs` collects dot-separated labels (`3-6.1`), but UI card rendering lacks indented hub tree styling. | **Partial** | Enhance `port_card` rendering in `usb_cards.rs` to show nested tree connector lines for hub children. |
| **Audio / Stream Contention Detection** | Detects isochronous webcams/audio on CPU direct bus and flags contention. | `is_high_bandwidth` is defined in platform model, but dedicated contention banner logic is minimal. | **Partial** | Implement automated contention detection and warning pill for audio/video devices on CPU Direct. |
| **Green Swap Plan Card** | Actionable recommendation card proposing specific cross-port moves. | Basic recommendations exist in `health_card`, but lacks the distinct green Swap Plan container. | **Partial** | Add dedicated `swap_plan_card` component in `usb_cards.rs` when suboptimal mouse placement coincides with movable audio devices. |
| **Power Saving Warning Banner** | Amber banner warning of Windows Selective Suspend / Linux autosuspend. | Data model and UI currently lack USB autosuspend (`power/control`) state detection. | **Missing** | Extend `openmouse-platform` to read `/sys/bus/usb/devices/*/power/control` and add banner in `usb_routing.rs`. |
| **Selected-Node Inspector Bar** | Bottom inspector bar with `Open device` & `Clear` buttons upon node click. | Click sets `st.usb_inspect`, but inline bottom inspector bar is not fully rendered in `usb_routing.rs`. | **Partial** | Implement bottom inspector bar overlay in `usb_routing.rs` when `st.usb_inspect.is_some()`. |
| **Cubic Bézier Wires & Pulses** | Smooth cubic Bézier wires with polling-rate-scaled pulse dots (`1K..8K Hz`). | Implemented in `usb_wires.rs` and `usb_routing.rs` canvas. | **At Parity** | Fully functional. Verify performance and visual smoothness under Linux. |
| **Quick Guide Strip** | 4-card horizontal educational strip at bottom of page. | Currently wired via collapsible `?` popover button rather than always-visible strip. | **Linux Adapted** | Maintain collapsible `?` popover or offer toggle for clean desktop space usage. |

### Prioritized Implementation Checklist for `openmouse-v2`
1. **P1**: Implement the bottom selected-node inspector bar (`Open device` / `Clear`) in `usb_routing.rs`.
2. **P2**: Add the actionable green **Swap Plan** card in `usb_cards.rs` / `usb_routing.rs`.
3. **P3**: Add Linux USB autosuspend (`power/control`) detection in `openmouse-platform` and render the amber power warning banner.
4. **P4**: Enhance nested external hub tree rendering (`H1..H3`) in the ports list.
