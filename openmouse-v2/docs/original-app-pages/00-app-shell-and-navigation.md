# Specification: App Shell, Sidebar, Navigation & Global Overlays

> **Scope**: Original OpenMouse web app (`https://control.openmouse.app/`, v2.0.052) vs. OpenMouse v2 Rust/Rune native UI (`openmouse-v2`).
> **Target File**: `openmouse-v2/docs/original-app-pages/00-app-shell-and-navigation.md`

---

## 1. Page Overview & Entry Points

The OpenMouse App Shell (`OpenMouse BETA · v2.0.052`) is the overarching application container, layout engine, and global state orchestrator. It establishes the persistent instrument-like workspace surrounding all device configuration pages, hardware test suites, game profiles, and settings panels.

### Architecture & Routing State Machine
- **Routing Engine (`DesktopPage` & Hash Sync)**:
  - Managed via `App.tsx` routing state (`home`, `dashboard`, `hardware-test`, `games`, `settings`).
  - URL hash / state synchronization maps to controller functions (`control.showDeviceList()`, `control.openDeviceOverview(index)`, `control.openInterfaceSettings()`).
  - View resolution logic (`resolvedPage`) dynamically determines whether the active view is Settings, Hardware Test, Games, Active Device Dashboard, or Devices Home.
- **Global Status Chrome**:
  - Top banner strip (`NewsBanner`, `BridgeManualUpdate`).
  - Floating Bottom-Right Help Panel (`HelpPanel`).
  - Floating Bottom-Center Pending Changes Bar (`PendingBar`).
  - Toast Notification Host (`ToastHost`).
- **Live v2.0.052 vs. Local v2.0.0 Source Deltas**:
  - Live Web app: React 18 + Vite, CSS custom properties (`tokens.css`), lazy-loaded route boundaries (`Suspense`), internationalization (`i18n`), and WebHID integration.
  - v2.0.0 Native (`openmouse-v2`): Rust backend daemon (`openmoused`) + native UI renderer (`openmouse-ui` using `rune-kit` / immediate-mode primitives in `shell.rs`, `overlays.rs`, `control.rs`).

---

## 2. Visual Layout & Hierarchy

```
+---------------------------------------------------------------------------------+
| SIDEBAR (248px expanded / 68px collapsed) | MAIN CONTENT AREA (Max 1160px content)  |
|                                           |                                     |
| [Logo] OpenMouse BETA · v2.0.052          | [ News Banner / Bridge Update Bar ] |
| ----------------------------------------- |                                     |
| [icon] Devices           ( / )            | .om-content / .om-page              |
| [icon] Attack Shark R1   (100% · active)  |                                     |
| [icon] Hardware test     ( /test )        |  (Active Page Content / Inspector / |
| [icon] Games & apps      ( /games )       |   Device Hero / Settings Panels)    |
|                                           |                                     |
| ----------------------------------------- |                                     |
| [ext]  Docs ↗                             |                                     |
| [icon] What's new                         |                                     |
| [icon] Help & feedback (Discord)          |                                     |
| [icon] Settings          ( /settings )    |                                     |
|                                           |                                     |
| ----------------------------------------- |                                     |
| [pill] Bridge not running                 |                                     |
+-------------------------------------------+-------------------------------------+
| (Bottom-center) Pending Changes Bar       | (Bottom-right) Help Launcher (?)    |
+---------------------------------------------------------------------------------+
```

### Exact Anatomy
1. **Sidebar (`App.tsx`, `AppSidebar.tsx`)**:
   - **Width**: 248px expanded, collapsible to a 68px icon rail (persisted via `openmouse-sidebar-collapsed-v1` in `localStorage`).
   - **Brand Header**: OpenMouse mark (`/logo.png`, 14×21px), wordmark "OpenMouse", and live build label (`v2.0.052`), linking to `https://openmouse.app/`.
   - **Main Navigation**:
     - `Devices` (`/`, `LayoutGrid` icon)
     - `Attack Shark R1` (Active Connected Device row with thumbnail art, connection dot, live battery icon + percentage `100%`).
     - `Hardware test` (`/test`, `Activity` icon)
     - `Games & apps` (`/games`, `Gamepad2` icon)
   - **Footer Links & Actions**:
     - `Docs ↗` (`BookOpen` icon, external link)
     - `What's new` (`Megaphone` icon, opens `WhatsNewDialog`)
     - `Help & feedback` (`DiscordIcon`, external Discord link)
     - `Settings` (`SettingsIcon` icon, `/settings`)
  - **Bridge Status Pill**: Bottom bar indicator showing `Bridge not running` status or active bridge state, opening `BridgeStatus` modal on click.
2. **Main Content Area**:
   - **News Banner**: Promotional or release banner at top of content (`NewsBanner.tsx`).
   - **Content Box (`.om-content`)**: 28px top padding, 32px side padding around a content container max-width 1160px.
   - **AsciiField**: Atmospheric background accent decoration (`shared/AsciiField.tsx`).
3. **Floating Overlays & Floating Bars**:
   - **Pending Bar (`PendingBar.tsx`)**: Bottom-center floating bar (`apply-bar`) appearing when staged changes exist (`count > 0`).
   - **Help Launcher (`HelpPanel.tsx`)**: Bottom-right floating button (`om-help-launcher`) opening the expandable FAQ and community links panel.
   - **Toasts (`Toasts.tsx`)**: Stack of notification toasts in the bottom-right corner.

---

## 3. Complete Controls & Interactions Inventory

| UI Element / Selector | Target / Action | Keyboard Shortcut | Hover / Collapse Behavior | Dynamic Badges / States | Exact UI Copy / Text |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Brand Header** (`.om-brand`) | Opens `openmouse.app` in new tab | — | Opacity hover shift | — | `OpenMouse`, build label (`v2.0.052`) |
| **Devices Nav** (`.om-nav-item`) | Navigates to Devices home (`/`) | `1` (in v2 native) | Hover surface wash (`--hover`) | Active state left accent bar (`2px`) | `Devices` |
| **Sidebar Device Row** (`.om-side-device`) | Opens active device overview | — | Thumbnail scale, highlight | Green status dot, Battery icon + `100%` | Device name, battery/connection status |
| **Hardware Test Nav** | Navigates to `/test` | — | Hover surface wash | — | `Hardware test` |
| **Games Nav** | Navigates to `/games` | — | Hover surface wash | — | `Games & apps` |
| **Docs Link** | Opens external docs | — | External arrow indicator | `↗` | `Docs` |
| **What's New Nav** | Opens `WhatsNewDialog` | — | Hover surface wash | — | `What's new` |
| **Discord Help Link** | Opens Community Discord | — | Hover surface wash | Discord Icon | `Help & feedback` |
| **Settings Nav** | Opens Settings interface | `4` (in v2 native) | Hover surface wash | — | `Settings` |
| **Bridge Status Pill** | Opens Bridge Status modal | — | Hover highlight | Status color pill (`--warn` / `--ok`) | `Bridge not running` (or live version) |
| **Pending Bar Apply** (`#pending-flash`) | Flashes/applies staged changes | `Ctrl+Enter` | Solid hover state | Busy spinner when applying | `Apply changes` / `Applying…` |
| **Pending Bar Revert** (`#pending-revert`) | Discards staged changes | `Esc` | Solid hover state | Disabled when busy | `Revert` |
| **Help Launcher** (`.om-help-launcher`) | Toggles Help & FAQ panel | — | Rotates icon / scale | Open state (`.is-open`) | `?` icon / `X` icon |

---

## 4. Global Modals, Dialogs & Overlays

- **`WhatsNewDialog`**:
  - Mounts when `whatsNewOpen` is true. Displays OpenMouse Desktop App alpha announcement, release highlights, close/maybe-later buttons, and download link.
- **`HelpPanel`**:
  - Expandable accordion panel listing 5 core FAQ topics (`ai.topic1` through `ai.linuxTopic`), FAQ link (`https://openmouse.app/faq`), and Discord join button. Closes on `Escape` or outside pointer click.
- **`PendingBar` (`PendingBar.tsx`)**:
  - Floats at bottom center when `snapshot.pending.count > 0`. Displays change count, summary labels, `Revert` button, and `Apply` button.
- **`Toasts` (`Toasts.tsx`)**:
  - Toast stack displaying up to 3 recent notifications with severity indicators (`--ok`, `--bad`, `--warn`, `--info`), auto-dismiss timer, and action buttons.
- **`NewsBanner` (`NewsBanner.tsx`)**:
  - Top promotional banner for new releases or announcements, dismissible with local storage persistence.
- **`UnsupportedNotice` & `ViewportTooSmall`**:
  - Fallback overlays guarding against unsupported browsers (missing WebHID) or viewports below minimum dimensions.
- **Global Modals (`CaptureDialog`, `BridgeStatus`, `ShareProfileDialog`, `SetupCodeDialog`)**:
  - Mounted via lazy portals with backdrop blur, centered cards, close button (`X`), and Escape key dismissal.

---

## 5. State, Data Model & Persistence

### Source Files & Line Count Inventory (Original vs. v2)
- **Original (`openmouse/src/app/`)**:
  - `App.tsx` (236 lines): Root shell, theme application, locale sync, navigation state.
  - `AppSidebar.tsx` (284 lines): Sidebar layout, collapsible state, device rows, battery integration.
  - `PendingBar.tsx` (55 lines): Staged changes apply/revert bar.
  - `HelpPanel.tsx` (103 lines): Floating FAQ accordion and links.
  - `Toasts.tsx`: Toast notification host.
  - `UnsupportedNotice.tsx`, `useControl.ts`, `useViewportTooSmall.ts`.
- **OpenMouse v2 (`openmouse-v2/crates/openmouse-ui/src/`)**:
  - `view/shell.rs` (377 lines): Native sidebar, device rows, nav items rendering.
  - `view/overlays.rs` (304 lines): Confirm modal, palette dialog, toasts.
  - `view/control.rs` (162 lines): Control inspector row rendering & binding.
  - `app.rs`: Root app orchestrator and event loop.

### Persistence & Storage Keys
- `openmouse-sidebar-collapsed-v1`: Stores `"1"` or `"0"` for sidebar collapse state.
- `openmouse-news-dismissed-v1`: Dismissed news banner version.
- `openmouse-whats-new-seen-v1`: Seen What's New dialog version.
- Theme preference (`data-interface-theme` set on `<html>` and `.control-shell`).
- Document title format: `100% - Attack Shark R1 - OpenMouse Control` (reflecting active battery and device name).

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

| Feature / Component | Original Web App (`openmouse`) | OpenMouse v2 (`openmouse-v2`) | Parity Status | Implementation Notes & Priority |
| :--- | :--- | :--- | :--- | :--- |
| **Sidebar Collapse & Persistence** | Collapsible to 68px icon rail, stored in localStorage | Basic layout structure present in `shell.rs` | **Partial** | Wire up collapsible icon rail persistence in v2 UI state. |
| **Live Battery & Status Badges** | Custom `BatteryIcon` with fill level, charging state, percentage | Numeric percentage display (`{b}%`) | **Partial** | Implement exact `BatteryIcon` component in `openmouse-ui` with charging state colors. |
| **News Banner & WhatsNew Dialog** | Lazy dialog with release notes & Desktop App alpha announcement | Not present in native UI | **Missing** | Add `WhatsNewDialog` and `NewsBanner` equivalents in `openmouse-v2/crates/openmouse-ui/src/view/overlays.rs`. |
| **Help & FAQ Floating Panel** | Expandable accordion with 5 topics + FAQ/Discord links | Not present in native UI | **Missing** | Implement `HelpPanel` overlay in `openmouse-ui`. |
| **Pending Changes Bar** | Floating bottom-center bar with count, revert, and apply | Handled via command engine & confirm modal | **At Parity** | Confirm bar and staging semantics function correctly in v2 engine. |
| **Toasts & Notifications** | Severity-colored toast stack with auto-dismiss | Toast stack implemented in `overlays.rs` | **At Parity** | Fully functional in v2. |
| **Command Palette (`Ctrl+K`)** | Web-based command launcher | Implemented via `palette_dialog` in `overlays.rs` | **At Parity** | High fidelity implementation in v2. |
| **Internationalization (i18n)** | Full 12-language translation support | English fallback / basic strings | **Partial** | Expand v2 i18n support for non-English locales. |

### Prioritized Implementation Checklist for v2
1. **P1**: Implement collapsible sidebar icon rail persistence (`openmouse-sidebar-collapsed-v1`) in `shell.rs`.
2. **P2**: Port the graphical `BatteryIcon` component with charging and low-battery threshold coloring.
3. **P3**: Add `WhatsNewDialog` and `HelpPanel` modal overlays to `openmouse-v2/crates/openmouse-ui/src/view/overlays.rs`.
4. **P4**: Verify document title updating (`Battery % - Device Name - OpenMouse Control`).
