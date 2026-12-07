# OpenMouse Original App Specification: Games & Apps Page (`/games`) & Profile Management

> **Document Version**: 1.0.0  
> **Source Target**: Original OpenMouse Web App (`https://control.openmouse.app/` · `v2.0.052`)  
> **Corresponding v2 Target**: `openmouse-v2/crates/openmouse-ui/src/view/profiles.rs` & `openmouse-core` engine game profiles

---

## 1. Page Overview & Entry Points

The **Games & Apps** page (`/games`) in the original OpenMouse web application serves as the user-facing hub for per-game profile automation, local application management, and game preset inspection. 

### Architectural Relationship
Unlike device settings (which communicate directly via WebHID to connected mice), per-game profile management relies entirely on **OpenMouse Bridge** (`openmouse-bridge`), a background companion daemon running locally on the user's host machine. The browser frontend cannot inspect running processes or detect when a game launches; therefore, all process-watching, automatic profile switching (`useBridgeProfileApplier.ts`), and local application storage are mediated through Bridge HTTP and WebSocket APIs (`/v1/games`, `/v1/local-apps`, `/v1/profiles`).

### Live `v2.0.052` Observations
- **Header & Bridge Indicator**: Displays the title `Games & apps` with subtitle `"Choose a preset or add your own games and apps, saved locally in Bridge."` Alongside the header, a live Bridge status pill (`Bridge · Connected · v1.0.4` or `Bridge · Not running`) reflects daemon connectivity.
- **Bridge-Required Banner**: When Bridge is stopped or unreachable, a prominent callout banner appears: `"Game profiles need OpenMouse Bridge"` with a description and `"Download Bridge"` action button. Action buttons for adding local apps are disabled (`disabled={!active}`).
- **15 Built-in Presets**: Fetched dynamically from `https://cdn.jsdelivr.net/gh/OpenMouse-Project/Desktop@main/public/games.json` (`games-catalog.ts`), covering top esports and AAA titles with Steam cover artwork (`library_600x900_2x.jpg`) or fallback icons.
- **Profiles Section (`Profiles.tsx`)**: Manages onboard hardware memory profiles (sectors 1–N) and Logitech/OpenMouse profile disclosure, allowing users to switch active onboard sectors, rename profiles, toggle visibility, and assign button macros or keyboard shortcuts.

---

## 2. Visual Layout & Hierarchy

```
+-------------------------------------------------------------------------------------------------+
| OpenMouse BETA · v2.0.052                                        [Devices] [Games] [Settings]   |
+-------------------------------------------------------------------------------------------------+
| Games & apps                                                     Bridge · Connected · v1.0.4    |
| Choose a preset or add your own games and apps, saved locally in Bridge.                        |
+-------------------------------------------------------------------------------------------------+
| [!] Game profiles need OpenMouse Bridge                                                         |
|     Bridge runs next to your browser, notices when a game starts...       [ Download Bridge ]   |
+-------------------------------------------------------------------------------------------------+
| Your apps                                                            [ + Add game or app ]      |
| [ Custom Executable Tile 1 ]     [ Custom Executable Tile 2 ]                                   |
+-------------------------------------------------------------------------------------------------+
| OpenMouse presets (15 built-in catalog cards with cover art & auto-apply badges)                |
| [ Counter-Strike 2 ]   [ VALORANT ]   [ League of Legends ]   [ Apex Legends ]   [ Overwatch 2 ]|
| [ Fortnite ]           [ Rainbow Six ] [ Battlefield 6 ]      [ Marvel Rivals ]  [ Rust ]       |
| [ Deadlock ]           [ The Finals ]  [ Risk of Rain 2 ]     [ Destiny 2 ]      [ WARDOGS ]    |
+-------------------------------------------------------------------------------------------------+
```

### Component Breakdown
1. **GamesPage Header (`GamesPage.tsx`)**:
   - Title & Subtitle.
   - Bridge status badge (green `is-ok` when active, grey/red when offline).
2. **Bridge Callout Banner (`games-needs-bridge`)**:
   - Appears conditionally when `!active` or `loadState === "unsupported"`. Contains an icon (`Gamepad2`), heading, descriptive text, and a external download link (`BRIDGE_RELEASES_URL`).
3. **Your Apps Section (`local-apps-heading`)**:
   - Header with section title `"Your apps"` and primary `"Add game or app"` button (`+`).
   - Grid of custom user-added executables (`games-local-target`), showing tile artwork/icon, local badge, executable path, and `Edit` / `Remove` action buttons.
4. **OpenMouse Presets Grid (`games-presets-heading`)**:
   - Grid of preset game cards (`games-tile`). When Bridge is active, clicking a tile opens the `GameProfilePanel` for that preset. When locked/offline (`is-locked`), tiles are non-interactive.
5. **GameProfilePanel (`GameProfilePanel.tsx`)**:
   - Slide-over / detail view when a game tile is selected.
   - **Left column / Sidebar**: Game cover artwork or fallback icon, game name, local executable path (if local), changed settings counter (`n changes`), `"Apply now"` button, `"Clear"` button, target device selector list (`Select` / `Selected`), and `"Apply automatically"` toggle switch.
   - **Right side / Workspace**: Device settings workspace tabs (`Performance`, `Lighting`, `Buttons`, `Advanced`), allowing the user to tune per-game overrides (DPI stages, polling rate, LOD, etc.) which are debounced (`600 ms`) and saved directly to Bridge (`/v1/profiles`).
6. **Profiles Component (`Profiles.tsx`)**:
   - Accordion disclosure panel on active device pages (`logitech-onboard`).
   - Summary bar displaying active onboard profile name and details, reload button (`RefreshCw`), share button (`Share2`), setup button, and delete/reset button (`Trash2`).
   - Expanded body listing onboard sectors (`host` virtual profile + mouse hardware sectors 1–N), toggle eye icons (`Eye` / `EyeOff`), sector rename buttons (`Pencil`), and active indicator radio dots (`Circle` / `CircleDot`).
   - Button mapping grid (`G1` through `GN`) with layer tabs (`Normal` / `G-Shift`) and keyboard shortcut / macro recorder modal (`shortcut-dialog`).

---

## 3. Complete Controls & Interactions Inventory

| Component / File | Control / Element | Element Type | Enabled Condition | Action / Event Handler |
| :--- | :--- | :--- | :--- | :--- |
| **GamesPage** (`GamesPage.tsx`) | Bridge Status Pill | Badge / Indicator | Always | Reflects `active` state and Bridge version string. |
| | Download Bridge Button | Anchor (`<a>`) | When Bridge offline | Opens `BRIDGE_RELEASES_URL` in new tab (`target="_blank"`). |
| | Add Game or App Button | Button (`is-primary`) | `active && loadState === "ready" && apps.length < 256` | Opens `LocalApplicationDialog` in creation mode (`setDialog({})`). |
| | Preset Tile (1–15) | Button (`games-tile`) | `active` | Opens `GameProfilePanel` for the selected preset (`setSelectedGame(game)`). |
| | Local App Edit Button | Button (`is-sm is-ghost`) | `loadState === "ready"` | Opens `LocalApplicationDialog` pre-filled with application data. |
| | Local App Remove Button | Button (`is-sm is-ghost`) | `loadState === "ready"` | Opens `LocalApplicationDialog` in deletion confirmation mode (`remove: true`). |
| **GameProfilePanel** (`GameProfilePanel.tsx`) | Back Button (`nav.games`) | Button (`is-ghost`) | Always | Returns to `GamesPage` (`setSelectedGame(null)`). |
| | Apply Now Button | Button | `loaded && !applying && snapshot.gameProfileDraft && snapshot.pending.keys.length > 0` | Writes draft settings immediately to the physical mouse (`control.applyGameProfileDraftNow()`). |
| | Clear Profile Button | Button (`is-ghost`) | `loaded && !saving && !applying && (autoApply || changedCount > 0)` | Clears all overrides and disables auto-apply for this game/device. |
| | Device Select Button | Button (`is-sm`) | `loaded && !saving` | Switches target mouse for this game profile (`selectTarget(index)`). |
| | Auto-Apply Switch | Switch (`role="switch"`) | `loaded && !saving && targetIndex !== null` | Toggles automatic profile application when game launches (`toggleAutoApply()`). |
| | Workspace Tabs (`performance`, etc.) | Tab Buttons | `editing` | Switches active settings category in the profile draft workspace. |
| **Profiles** (`Profiles.tsx`) | Disclosure Toggle | Button | Always | Expands/collapses onboard profile accordion (`control.toggleProfilesExpanded`). |
| | Reload Onboard Profiles | Icon Button (`RefreshCw`) | Always | Re-reads onboard profile sectors from mouse hardware (`control.rereadOnboardProfiles()`). |
| | Share Profile Button | Icon Button (`Share2`) | Always | Triggers profile export dialog (`onShareProfile`). |
| | Setup Profiles Button | Button | `!settingInProgress` | Initializes / sets up default onboard profiles (`control.setUpLogitechProfiles()`). |
| | Reset Profiles Button | Icon Button (`Trash2`) | `!settingInProgress` | Restores default onboard memory sectors (`control.resetLogitechProfiles()`). |
| | Host Profile Open Button | Button (`profile-row-open`) | Always | Opens virtual host profile in editor (`control.openOnboardProfile("host")`). |
| | Host Mode Switch Button | Icon Button | `!hostRunning` | Switches active device mode to Host (`control.applyOnboardMode("Host")`). |
| | Onboard Sector Open Button | Button (`profile-row-open`) | `layoutVerified` | Opens specific onboard sector for editing (`control.openOnboardProfile(sector)`). |
| | Rename Profile Button | Icon Button (`Pencil`) | `!locked && nameable && contentsWritable` | Triggers inline/modal rename prompt (`control.renameOnboardProfile(sector)`). |
| | Switch Profile Button | Icon Button | `!locked && !running && profile.enabled` | Switches active mouse profile sector (`control.selectOnboardProfile(sector)`). |
| | Toggle Profile Enabled | Icon Button (`Eye`/`EyeOff`) | `!locked` | Enables/disables onboard profile sector (`control.toggleOnboardProfileEnabled`). |
| | Button Assignment Select | `<select>` | `!settingInProgress && !primaryLocked` | Remaps mouse button action or opens keyboard shortcut recorder. |
| | Shortcut Record Button | Button | Always | Starts/stops capturing physical keystrokes and timing delays for custom macros. |

---

## 4. Modals, Popovers & Sub-Flows

### LocalApplicationDialog (`LocalApplicationDialog.tsx`)
- **Purpose**: Allows users to add custom local executables or applications (`.exe`, macOS bundles, Linux binaries) for profile auto-switching.
- **Fields**:
  - `Name`: Display name of the application (max 80 chars, validated against control characters).
  - `Kind`: Segmented toggle (`game` vs `app`).
  - `Activation`: Segmented toggle (`running` vs `focused`). `running` matches background processes; `focused` matches frontmost active window.
  - `Target`: File path to executable or bundle path (`gamereq-mono`).
- **Running Apps Finder**: When adding a new app while Bridge is active, users can click `"Pick from running apps"` to inspect currently running processes returned by `bridgeRunningApplications()`, filtering by search query and picking one to auto-fill the target path and name.
- **Validation**: `supportedLocalTarget()` ensures valid absolute paths and rejects script interpreters (`.sh`, `.py`, `.js`, `.bat`, etc.) or non-executable files. Prevents duplicate target paths (limit 256 custom apps).

### GameRequestDialog (`GameRequestDialog.tsx`)
- **Purpose**: Enables users to request missing games or applications to be added to the official OpenMouse catalog (`games-catalog.ts`).
- **Flow**:
  - Step 1 (`form`): Select kind (`game` or `app`), enter game name, executable path (with platform-specific copyable shell snippet helpers for PowerShell / Terminal), and Discord handle (`DISCORD_USERNAME` regex validation).
  - Step 2 (`preview`): Renders a rich Discord-style embed preview (`gamereq-embed`) with fields for Name, Executable, Platform, and Path.
- **Submission**: POSTs payload to `/api/feedback` with rate-limiting cooldown enforcement (`COOLDOWN_MS = 60,000 ms` stored in `localStorage`).

### ShareProfileDialog (`ShareProfileDialog.tsx`)
- **Purpose**: Export or import shareable profile codes or JSON payloads (`OMK1:...` Base64 key or TOML snapshots).
- **Interactions**: Copy to clipboard, validate imported keys, and apply configuration state.

### Auto-Switch Behavior (`useBridgeProfileApplier.ts`)
- **Mechanism**: Bridge continuously monitors the OS foreground window and running process list. When a registered game or custom application matches the foreground process name/path, Bridge pushes the corresponding per-game profile overrides to the connected mouse. Upon exit, Bridge restores the user's default settings.

---

## 5. State, Data Model & Persistence

### Exact Source Files & Symbols
- **Catalog & Fetching**: `src/features/games/games-catalog.ts` (`fetchGamesCatalog`, `gameArtwork`, `CatalogGame`)
- **Local Apps & Helpers**: `src/features/games/local-applications.ts` (`localGame`, `parseLocalTarget`, `supportedLocalTarget`, `runningTargets`, `matchesGame`, `profileApplication`, `replaceGameProfile`)
- **UI Pages**:
  - `src/features/games/GamesPage.tsx` (`GamesPage`, `useBridgeActive`, `useCatalog`)
  - `src/features/games/GameProfilePanel.tsx` (`GameProfilePanel`)
  - `src/features/games/LocalApplicationDialog.tsx` (`LocalApplicationDialog`)
  - `src/features/games/GameRequestDialog.tsx` (`GameRequestDialog`)
  - `src/features/profiles/Profiles.tsx` (`Profiles`)
- **Snapshots & Bridge**:
  - `src/device/game-profile-snapshot.ts` (`GameProfileSnapshot`, `snapshotKey`)
  - `src/features/bridge/bridge.ts` (`BridgeGame`, `BridgeProfile`, `LocalApplication`, `bridgeGames`, `bridgeProfiles`, `saveBridgeProfiles`)
  - `src/features/bridge/useBridgeProfileApplier.ts` (`profileTarget`)

### Complete Catalog Games List (`games-catalog.ts` / `games.json`)
The 15 official built-in preset games:
1. `Counter-Strike 2` (`cs2.exe`)
2. `VALORANT` (`VALORANT-Win64-Shipping.exe`)
3. `League of Legends / TFT` (`League of Legends.exe`)
4. `Apex Legends` (`r5apex.exe`)
5. `Overwatch 2` (`Overwatch.exe`)
6. `Fortnite` (`FortniteClient-Win64-Shipping.exe`)
7. `Rainbow Six Siege` (`RainbowSix.exe`, `RainbowSix_Vulkan.exe`)
8. `Battlefield 6` (`BF6.exe`)
9. `Marvel Rivals` (`Marvel-Win64-Shipping.exe`)
10. `Rust` (`RustClient.exe`, `Rust.exe`)
11. `Deadlock` (`deadlock.exe`)
12. `The Finals` (`Discovery.exe`, `Discovery-d.exe`, `discovery-e.exe`)
13. `Risk of Rain 2` (`Risk Of Rain 2.exe`)
14. `Destiny 2` (`Destiny2.exe`)
15. `WARDOGS` (`WardogsClient-Win64-Shipping.exe`)

### Game Profile Snapshot Schema (`game-profile-snapshot.ts`)
A `GameProfileSnapshot` is a sparse key-value record mapping control IDs to target values (e.g., `dpi: 1600`, `pollingRateHz: 1000`, stage arrays). Only modified settings are stored as overrides.

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

### Side-by-Side Comparison (`openmouse-v2/crates/openmouse-ui/src/view/profiles.rs`)

| Capability / Feature | Original Web App (`src/features/games/`) | OpenMouse v2 (`crates/openmouse-ui/src/view/profiles.rs`) | Status | Notes |
| :--- | :--- | :--- | :--- | :--- |
| **Core Architecture & Daemon** | Relies on external `openmouse-bridge` companion process over HTTP/WebSocket. | Native integration into `openmoused` daemon & Rust engine core (`openmouse_core::GameProfile`). | **At Parity / Enhanced** | **v2 eliminates the Bridge dependency completely!** No "Bridge not running" dead-end. |
| **Game Profiles Master-Detail View** | Split view with preset catalog and custom local app manager (`GamesPage.tsx`). | Master-detail layout with searchable profile list (`profiles/search`) and inspector (`inspector()`). | **At Parity** | v2 provides instant search filtering and TOML export. |
| **Auto-Apply Toggle** | Per-game toggle switch saved to Bridge profile (`autoApply`). | `Switch::new(entry.profile.auto_apply)` synced with engine commands (`SetProfile`). | **At Parity** | Fully functional in v2 backend engine. |
| **Per-Game Overrides Inspector** | Full interactive settings workspace tabs (Performance, Lighting, Buttons, Advanced). | Displays summary strings and override key-value list (`value_row`), plus executable path input. | **Partial** | v2 lacks the full embedded device setting card workspace tabs inside the profile inspector. |
| **Custom Local Executable Management** | `LocalApplicationDialog` with running process picker, icon extraction, validation. | Executable path editing (`executable_input_row`) present in inspector, but lacks standalone process-picker modal. | **Partial** | v2 supports path assignment but lacks live process enumeration dialog. |
| **Game Catalog Presets (15 Built-in)** | Fetched from online `games.json` with Steam artwork (`library_600x900_2x.jpg`). | Managed via core game profile store; catalog fetching not bundled into UI. | **Missing** | v2 does not yet render the 15-game catalog grid with cover artwork. |
| **Game Request Dialog (`GameRequestDialog.tsx`)** | Dialog with OS-specific command snippets and Discord webhook submission (`/api/feedback`). | Not implemented in v2 UI. | **Missing** | Community game request flow absent in v2 desktop app. |
| **Profile Locking & Overrides** | Bridge-level exclusivity. | Explicit profile locking (`SetProfileOverride`, `locked`, warning badges). | **Enhanced** | v2 adds explicit override locking and TOML file export shortcuts. |

### v2 Implementation Checklist
1. **Catalog Integration**: Port `games-catalog.ts` logic into `openmouse-core` or UI state to display the 15 built-in game presets with artwork.
2. **Interactive Inspector Workspace**: Embed the full device settings card tabs inside `GameProfilePanel` equivalent in v2 so users can tune per-game DPI curves and polling rates directly.
3. **Process Picker Modal**: Implement a running process scanner dialog (`runningTargets`) in `openmouse-ui` to allow selecting active games/apps when creating profiles.
4. **Game Request Dialog**: Add a community game request modal with OS shell command copy helpers and feedback submission.
