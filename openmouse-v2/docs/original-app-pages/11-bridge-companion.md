# OpenMouse Bridge Status, Update & Companion Flows: Specification & v2 Parity Analysis

This specification document provides a comprehensive, implementation-ready breakdown of the **OpenMouse Bridge** companion subsystem from the original OpenMouse web application (`https://control.openmouse.app/`), paired with an architectural and UX feature-parity analysis against **`openmouse-v2`** (the native `openmoused` daemon + `rune`/`rune-kit` UI).

---

## 1. Page Overview & Entry Points

### Role of the Bridge Companion UI in the Web App
The original OpenMouse web application ran inside standard browser sandboxes (Chrome, Edge, Opera) communicating with connected mice via **WebHID** and **WebUSB**. However, browser security boundaries introduced severe restrictions:
1. **Blocked Vendor Interfaces:** Certain gaming mice (such as Razer, Attack Shark, and proprietary 2.4GHz USB dongles) enforce kernel-level or OS-level interface claims, or use HID report descriptors blocked by browser sandboxes for security/privilege escalation reasons.
2. **Foreground Process Watching:** Browsers cannot inspect active OS windows or background foreground application switching to automatically apply game-specific profiles.
3. **OS Tray & Background Services:** Browsers cannot run persistent OS system tray icons, low-battery OS desktop notifications, or automatic startup daemons when browser tabs are closed.

To overcome these limits, the **OpenMouse Bridge** was introduced as a lightweight local companion daemon (written in Go/Rust/Node) running on `http://127.0.0.1:17846`. The web app embeds a persistent footer status indicator (`BridgeStatusButton`) that links the web frontend to the local Bridge service.

### Primary Entry Points & Components
1. **`BridgeStatusButton` (`src/features/bridge/BridgeStatus.tsx`):**
   - Positioned in the sidebar footer across all app pages.
   - Renders as a status pill with a pulsing indicator dot (`.om-dot`) and localized text (`bridge.statusOn` / `bridge.statusOff`).
   - Clicking the pill opens the **`BridgeStatus` modal dialog**, displaying live connection metrics, running status, version information, and release notes / download triggers.
2. **`BridgeManualUpdate` Banner (`src/features/bridge/BridgeManualUpdate.tsx`):**
   - A warning banner (`news-banner news-banner-warning`) rendered at the top of pages when an outdated Bridge version requires manual re-download/upgrade.
3. **Local Network Permission Flow (`src/features/bridge/local-network-permission.ts`):**
   - Handles Chrome Private Network Access (PNA) / Local Network Access security prompts when HTTPS web frontends (`https://control.openmouse.app/`) attempt to fetch local `127.0.0.1` endpoints.

### Live Observation (`v2.0.052`)
- In standard test environments where `openmoused` or the legacy Bridge daemon is absent, the footer pill displays **`Not running`** with a grey indicator dot.
- When clicked, the modal reports `Status: Not running`, `Version: –`, and `Latest Release: 1.0.4` (fetched dynamically from `OpenMouse-Project/OpenMouse-Bridge` GitHub releases), providing a direct download button.

---

## 2. Visual Layout & Hierarchy

### Anatomy of the Sidebar Footer Status Pill
The footer pill (`.om-bridge-line`) adapts its visual style to 5 distinct connection states:
1. **`Not running`**: Grey dot (`.om-dot`), grey text "Bridge not running", no flags.
2. **`Connecting`**: Pulsing yellow dot, text "Connecting to Bridge...", disabled interactions.
3. **`Connected` (Up-to-date)**: Solid green dot (`.om-dot.is-ok`), text "Bridge running" (or localized equivalent), displaying version pill.
4. **`Update available`**: Solid green dot, text "Bridge running", accompanied by an inline orange `.om-bridge-line-flag` badge reading `Update` (`bridge.update`).
5. **`Permission required / Chrome Local Network Access blocked`**: Yellow/Red warning icon, prompting the user to grant local network access in browser settings or reload with HTTPS/HTTP allowances.

### `BridgeStatus` Modal Dialog (`role="dialog"`)
When clicked, the modal (`.om-bridge-pop`) appears as an elevated floating card anchored to the sidebar footer (respecting RTL and window resize bounds, closing on `Escape` key or outside `mousedown`).
- **Header (`.om-bridge-pop-head`)**:
  - Status dot (`.om-dot.is-ok` if active).
  - Title: `OpenMouse Bridge` (`bridge.title`).
  - Close button (`.om-icon-btn` with `X` icon).
- **Body (`.om-bridge-pop-body`)**:
  - Explanatory copy (`bridge.body` or `bridge.bodyOn`), detailing the 4 core Bridge capabilities:
    1. **Device Reports & Raw HID Proxy:** Accessing restricted mouse report descriptors (e.g., Razer / proprietary 2.4GHz dongles).
    2. **Per-Game Profiles:** Background app watching and automatic profile switching.
    3. **Low-Battery Alerts:** OS desktop notifications and tray battery reporting.
    4. **Native Settings Writes:** Bypassing browser WebHID limits for hardware configuration channels.
- **Key-Value Facts Table (`.om-kv .om-bridge-pop-facts`)**:
  - `Status`: `Running` / `Not running`
  - `Version`: e.g., `1.0.4` (wrapped in `<bdi>`)
  - `Latest`: e.g., `1.0.4` or `…` (loading) or `–` (error)
- **Footer (`.om-bridge-pop-foot`)**:
  - Primary / Secondary Action Button (`.om-btn`):
    - When running and up-to-date: Secondary button with `ExternalLink` icon reading `Release notes` (`bridge.releaseNotes`).
    - When outdated or not running: Primary button (`.is-primary`) with `Download` icon reading `Update available` or `Download Bridge` (`bridge.download`).

### ASCII Layout Diagram

```text
+--------------------------------------------------------------------------+
| OPENMOUSE APP SIDEBAR                                                    |
|                                                                          |
| [Devices] [Performance] [Macros] [Settings]                              |
|                                                                          |
| ... (Spacer)                                                             |
|                                                                          |
| +----------------------------------------------------------------------+ |
| | (o) Bridge running                                        [Update]   | <--- BridgeStatusButton
| +----------------------------------------------------------------------+ |
+--------------------------------------------------------------------------+
       |
       | (Click)
       v
+---------------------------------------------------------+
| OpenMouse Bridge                            [ X ]       | <--- BridgeStatus Modal
+---------------------------------------------------------+
| Bridge runs in the background to access blocked devices,|
| switch game profiles automatically, and alert you on low|
| battery.                                                |
|                                                         |
|  Status              Running                            |
|  Version             1.0.3                              |
|  Latest              1.0.4                              |
|                                                         |
| [=================== Update Bridge ===================] | <--- Action Footer
+---------------------------------------------------------+
```

---

## 3. Complete Controls & Interactions Inventory

| Component / UI Element | Element Type | DOM / CSS Selector | State / Condition | Action / Event Handler | Target / Destination |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Sidebar Footer Pill** | Button | `button.om-bridge-line` | Always active | `onClick`: Toggles `open` state (`setOpen(!open)`) | Opens/closes `BridgeStatus` modal |
| **Status Dot (Pill)** | Indicator | `span.om-dot` | `active: true` vs `false` | Visual indicator (adds `.is-ok` when active) | None |
| **Update Badge** | Flag Badge | `span.om-bridge-line-flag` | `outdated: true` (`version !== latest`) | Displays localized `bridge.update` text | None |
| **Modal Close Button** | Icon Button | `button.om-icon-btn` | Modal open | `onClick`: Sets `open = false`, refocuses trigger | Closes modal |
| **Modal Release Notes Link** | Anchor Button | `a.om-btn` | `active && !outdated` | Opens GitHub releases in new tab | `https://github.com/OpenMouse-Project/OpenMouse-Bridge/releases/latest` |
| **Modal Download / Update Button** | Primary Button | `a.om-btn.is-primary` | `!active || outdated` | Opens GitHub releases in new tab | `https://github.com/OpenMouse-Project/OpenMouse-Bridge/releases/latest` |
| **Manual Update Banner** | Alert Banner | `div.news-banner-warning` | `needsManualBridgeUpdate(version)` is true | Displays platform-specific upgrade instructions | Dismiss button closes banner until reload |
| **Manual Update Command** | Code Block | `code.bridge-manual-update-cmd` | Linux platform | Displays shell command for package update | Copy / Read |

---

## 4. Background Companion Behaviors & Sub-Flows

1. **`useBridgeBatteryReporter.ts`**:
   - Periodically queries connected device battery levels from WebHID / Bridge and pushes telemetry (`/v1/battery`) to the Bridge service.
   - Enables OS-level tray icons and low-battery desktop notifications even when browser tabs are backgrounded.
2. **`useBridgeProfileApplier.ts`**:
   - Watches foreground application changes reported by Bridge (`/v1/status` or WebSocket event streams).
   - Automatically matches running executables against user-defined game profiles and triggers profile application (`dpi`, `pollingRateHz`, snapshot settings).
3. **`bridge-hid.ts` / WebSocket Proxy**:
   - Establishes a local WebSocket connection (`ws://127.0.0.1:17846/ws`) or HTTP fallback (`/v1/hid/...`) to proxy raw HID packets for devices blocked by browser security sandboxes (e.g., Razer mice with restricted report descriptors).
4. **Update Check Polling (`updates.ts`)**:
   - Queries GitHub API (`https://api.github.com/repos/OpenMouse-Project/OpenMouse-Bridge/releases/latest`) with an `AbortController` timeout to compare installed Bridge version strings against the latest release.
5. **Private Network Access (PNA) / Local Network Permission**:
   - Handles Chrome security errors when an HTTPS origin (`https://control.openmouse.app`) attempts to communicate with `127.0.0.1`. Guides the user through browser permission prompts or manual fallback configurations.

---

## 5. State, Data Model & Persistence

### Source Files & Symbols
- **`src/features/bridge/bridge.ts`**: Core API client (`BRIDGE_URL = "http://127.0.0.1:17846"`, `BRIDGE_TIMEOUT_MS = 1500`, `BRIDGE_NATIVE_TIMEOUT_MS = 12000`, `BridgeStatus`, `BridgeApplication`, `BridgeProfile`, `BridgeGame`, `LocalApplication`).
- **`src/features/bridge/bridge-status-store.ts`**: Polling subscription manager for `/v1/status`.
- **`src/features/bridge/updates.ts`**: GitHub release version fetcher.
- **`src/features/bridge/local-network-permission.ts`**: PNA / CORS error handling.

### HTTP Endpoints Summary
- `GET /v1/status`: Returns `BridgeStatus` (version, platform, uptime, active games, battery threshold, foreground application, client connection state).
- `PUT /v1/handshake`: Establishes connection session with frontend client.
- `GET /v1/applications` / `GET /v1/running-applications`: Retrieves running OS processes for game profile matching.
- `GET /v1/profiles` / `PUT /v1/profiles`: Synchronizes per-game profile settings.
- `PUT /v1/battery`: Submits battery readings for OS tray reporting.
- `PUT /v1/native/settings`: Applies hardware configuration via native USB/HID claims (bypassing browser WebHID).

---

## 6. OpenMouse v2 Architectural Translation & Parity Analysis

### Intentionally Retired Bridge UI Flows in v2
Because `openmouse-v2` is built on a native architecture (`openmoused` system daemon + `rune`/`rune-kit` desktop UI), several legacy Bridge complexities are **retired**:
1. **No Separate Bridge Installer / Companion App:** The native `openmoused` daemon runs directly as a system service (systemd user unit on Linux, launchd on macOS, Windows Service), eliminating standalone Bridge companion downloads.
2. **No Chrome Local Network Access (PNA) Walls:** Since the UI communicates with `openmoused` over a local Unix domain socket (`/run/openmouse/openmoused.sock`) or local TCP loopback without browser CORS restrictions, browser PNA permission prompts are eliminated.
3. **No WebHID Vendor Blocking Proxies:** Native OS drivers and direct libusb/hidraw access in `openmoused` natively handle Razer and proprietary 2.4GHz dongles without browser WebHID limitations.

### Required User-Facing Capabilities for v2 Parity
To ensure feature parity, `openmouse-v2` must implement or maintain equivalents for the following capabilities:
1. **Daemon Health & Reconnection UX (`crates/openmouse-ui`):**
   - A sidebar footer health pill indicating daemon connection status (`Running`, `Connecting`, `Disconnected`, `Version Mismatch`).
   - One-click service restart guidance or manual reconnect triggers.
2. **Low-Battery Desktop Notifications & Tray Indicator:**
   - Background battery monitoring within `openmoused` triggering OS desktop notifications and tray status updates.
3. **Foreground Game Auto-Profile Switching:**
   - Active window inspection in `openmoused` matching running game executables against user profiles for automatic DPI and polling rate switching.
4. **Daemon Version Mismatch Warnings:**
   - Clear UI warnings when the UI binary version differs incompatibly from the running `openmoused` daemon version.

### Prioritized v2 Parity Checklist
- [ ] **Task 1:** Implement daemon connection health indicator in `openmouse-ui` shell footer (replacing legacy `BridgeStatusButton`).
- [ ] **Task 2:** Build daemon status modal in `openmouse-ui` displaying version, uptime, active device count, and service restart controls.
- [ ] **Task 3:** Ensure `openmoused` process watcher handles foreground game detection and profile switching parity.
- [ ] **Task 4:** Implement low-battery background notification hooks in `openmoused` for OS tray integration.
