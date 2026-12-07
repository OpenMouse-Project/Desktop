# OpenMouse Settings Page (`/settings`) Specification & Parity Analysis

This specification document covers the Settings Page (`/settings`) of the original OpenMouse web app (`https://control.openmouse.app/`), paired with an exhaustive feature-parity gap analysis against `openmouse-v2` (`rune` / `rune-kit`).

---

## 1. Page Overview & Entry Points

- **Entry Point**: The Settings page is accessed via the sidebar footer `Settings` button (with a gear icon).
- **Header & Subtitle**: Displays the title **`Settings`** and exact subtitle:
  > `"How OpenMouse looks and behaves in this browser."`
- **Architecture & Build Observations**:
  - Original app (v1): React SPA (`InterfaceSettings.tsx`) backed by `localStorage` (`openmouse-interface-settings-v1`) supporting 13 manual visual themes, 12 localized interface languages, instant flashing toggles, profile key export/import (`OMK1:` Base64 JSON payload), audio feedback chimes, and analytics integration.
  - Local `v2.0.0` source (`openmouse-v2`): Implemented in `crates/openmouse-ui/src/view/settings.rs` using `rune` / `rune-kit` immediate-mode primitives. It structures preferences into `Appearance`, `System`, and `About` groups, leveraging Omarchy live theme synchronization alongside native dark/light modes and font-smoothing options.

---

## 2. Visual Layout & Hierarchy

The page is laid out as a centered vertical stack (max width ~680px) comprising distinct surface cards (panels) with rounded corners, subtle hair-line borders, and structured rows.

### Anatomy of Sections (Original App v1)
1. **Appearance**:
   - **Theme Grid**: A responsive grid of 13 visual theme swatches (`Emerald`, `Matt`, `Violet`, `Ice`, `Ember`, `Mono`, `OLED`, `Miku`, `Catppuccin Mocha`, `Catppuccin Macchiato`, `Catppuccin Frappé`, `NieR: Automata`, `Light`). Each tile displays an abstract mini-preview of the UI and the translated theme name.
   - **Language Dropdown**: Globe icon paired with an `OptionMenu` listing all 12 supported locales (`en`, `pt`, `es`, `fr`, `de`, `zh`, `ja`, `ko`, `ru`, `vi`, `ar`, `tr`).
   - **Animations Toggle**: Switch for reduced motion / interface animations (`Animations`).
2. **Behaviour**:
   - **`Instant flash`**: Switch to bypass the staged PendingBar and write device settings immediately upon change.
   - **`Sound`**: Switch for UI audio feedback chimes on connections and alerts.
   - **`Advanced editors`**: Switch to expand CPI, button mapping, and experimental sections by default.
   - **`Experimental controls`**: Switch to show or hide experimental hardware features.
   - **`Share anonymous diagnostics`**: PostHog telemetry opt-in/out switch (rendered dynamically when analytics is ready).
3. **Profile key (`Profile key`)**:
   - **Your key**: Read-only textarea containing the Base64-encoded JSON payload (`OMK1:...`) representing the connected mouse's active profile and settings, with a `Copy key` button (showing temporary `Copied` confirmation).
   - **Import a key**: Textarea with placeholder `"Paste a profile key here…"` and an `Import` button (staging imported preferences/profiles into the editor).
4. **About**:
   - Version badge (`v2.0.052` or build label).
   - External links row: Supported devices, Support the project, Discord, X (Twitter), GitHub.
   - Reset preferences button (`Reset` with rotation icon): Restores all page preferences to factory defaults.

### ASCII Layout Diagram
```
+-----------------------------------------------------------------+
| Settings                                                        |
| How OpenMouse looks and behaves in this browser.                |
|                                                                 |
| [ Appearance ]                                                  |
|   Theme                                                         |
|   +---------------------------------------------------------+   |
|   | [Emerald]  [Matt]  [Violet]  [Ice]  [Ember]  [Mono] ... |   |
|   +---------------------------------------------------------+   |
|   Language                             [ Globe | English v ]    |
|   Animations                           [ Switch: On ]           |
|                                                                 |
| [ Behaviour ]                                                   |
|   Instant flash                        [ Switch: Off ]          |
|   Sound                                [ Switch: On ]           |
|   Advanced editors                     [ Switch: Off ]          |
|   Experimental controls                [ Switch: On ]           |
|   Share anonymous diagnostics          [ Switch: On ]           |
|                                                                 |
| [ Profile key ]                                                 |
|   A copy-paste key that carries settings to another unit...     |
|   Your key                             [ Read-only Textarea ]   |
|                                        [ Copy key ]             |
|   Import a key                         [ Textarea Placeholder ] |
|                                        [ Import ]               |
|                                                                 |
| [ About ]                                                       |
|   Version                              [ v2.0.052 ]             |
|   Support the project                  [Supported] [Donate] [X] |
|   Reset interface settings             [ Reset ]                |
+-----------------------------------------------------------------+
```

---

## 3. Complete Controls & Interactions Inventory

| Control Name / ID | Type | Default Value | Description / Helper Copy | Immediate Side Effect / Action |
| :--- | :--- | :--- | :--- | :--- |
| `interface-theme` | Grid of Theme Buttons | `Emerald` | `"Each tile shows the app in that theme."` | Updates `preferences.theme`, sets `data-interface-theme` attribute on root, persists to `localStorage`. |
| `interface-locale` | Dropdown (`OptionMenu`) | `en` (Auto-detected via `navigator.language`) | `"Choose the interface language. Device messages stay English for now."` | Updates UI localization strings across the entire app immediately. |
| `interface-reduced-motion` | Switch Button | `false` (or OS `prefers-reduced-motion`) | `"Enable interface transitions and dynamic state changes."` | Toggles CSS animations and transitions via `data-reduced-motion`. |
| `interface-instant-flash` | Switch Button | `false` | `"Write to the mouse immediately on every change instead of staging them to the writing bar."` | Bypasses staging buffer; fires HID write instantly on control adjustment. |
| `interface-sounds` | Switch Button | `true` | `"Play a chime for new connections and alerts."` | Enables or disables audio feedback manager chimes. |
| `interface-expand-sections` | Switch Button | `false` | `"Choose whether CPI, button mapping, and experimental sections start expanded."` | Adjusts accordion default state across editing panels. |
| `interface-show-experimental` | Switch Button | `true` | `"Show or fully hide controls that may vary by firmware version."` | Toggles visibility of experimental hardware toggles. |
| `interface-analytics` | Switch Button | `Enabled` (when ready) | `"Send anonymous usage and device error reports to help improve supported devices faster..."` | Toggles PostHog analytics data collection. |
| `ProfileKeyFields` (Export) | Textarea & Button | `null` (or `OMK1:...`) | `"A copy-paste key that carries this mouse's settings to another unit..."` | Selects text on focus; copies Base64 payload to clipboard with 1.5s `Copied` feedback. |
| `ProfileKeyFields` (Import) | Textarea & Button | `""` | `"Imported settings are staged like any other edit — nothing is written until you flash them."` | Parses and stages imported profile JSON into editor state. |
| `reset-interface-settings` | Danger Button | N/A | `"Restore the theme, language and switches on this page to their defaults. Device settings are not touched."` | Resets all interface preferences in `localStorage` to factory defaults and reloads UI. |

---

## 4. Modals, Popovers & Sub-Flows

- **Profile Key Handling (`OMK1:` Encoding / Decoding)**:
  - Export: Serializes active device configuration (polling rate, DPI stages, debounce, lift-off distance, lighting, key bindings) into a JSON object, compresses/stringifies it, and prefixes with `OMK1:` followed by Base64 encoding.
  - Import: Validates the `OMK1:` header prefix, decodes Base64, parses JSON, and validates schema before staging changes into the active device config. Invalid keys display a inline error toast.
- **Reset Preferences Confirmation**: Clicking `Reset` instantly resets preferences to defaults. (In v1, resetting interface preferences does not touch device flash memory; in v2, settings mutations are managed via `AppState::mutate_settings`).
- **Sound Effect Previews**: Toggling the `Sound` switch plays a subtle confirmation chime via `sound-manager.ts` to verify audio output.

---

## 5. State, Data Model & Persistence

- **Source Files (v1)**:
  - `src/features/settings/InterfaceSettings.tsx`
  - `src/features/settings/interface-preferences.ts`
- **`localStorage` Key**: `"openmouse-interface-settings-v1"`
- **Default State Schema (`InterfacePreferences`)**:
  ```ts
  export interface InterfacePreferences {
    theme: InterfaceTheme;             // "Emerald" (default of 13 themes)
    colorMode: InterfaceColorMode;     // "Light" | "Dark" | "System"
    locale: InterfaceLocale;           // Auto-detected or "en"
    reducedMotion: boolean;            // systemPrefersReducedMotion()
    expandSections: boolean;           // false
    showExperimental: boolean;         // true
    instantFlash: boolean;             // false
    enabledSounds: boolean;            // true
    glassIntensity: number;            // 100 (clamped 0-100)
  }
  ```
- **CSS Variable Wiring**: Themes are applied via root HTML attributes (`data-interface-theme="..."`, `data-reduced-motion="..."`), mapping to CSS tokens defined in `tokens.css` and `settings.css`.
- **Supported Locales (12)**: English (`en`), Portuguese (`pt`), Spanish (`es`), French (`fr`), German (`de`), Chinese (`zh`), Japanese (`ja`), Korean (`ko`), Russian (`ru`), Vietnamese (`vi`), Arabic (`ar`), Turkish (`tr`).

---

## 6. OpenMouse v2 Feature Parity Gap Analysis

| Feature / Setting | v1 (Original Web App) | v2 (`openmouse-v2`) | Parity Status | Notes & Gap Analysis |
| :--- | :--- | :--- | :--- | :--- |
| **Visual Themes** | 13 manual static themes (Emerald, Matt, Violet, Ice, Ember, Mono, OLED, Miku, Catppuccin variants, NieR, Light) | Omarchy live theme sync (`sync_omarchy_theme`) + Dark/Light forced modes (`theme_force_dark`) | **Partial** | v2 introduces deep desktop integration via Omarchy live theme seeds, replacing static web themes with dynamic system theme inheritance. |
| **Interface Language** | 12 locales (`en`, `pt`, `es`, `fr`, `de`, `zh`, `ja`, `ko`, `ru`, `vi`, `ar`, `tr`) with full i18n dictionary | Hardcoded English strings in UI (`text(...)`) | **Missing** | v2 currently lacks multi-language i18n support. Needs localization infrastructure (`i18n` crate). |
| **Instant Flash** | `instantFlash` toggle (writes immediately, bypasses PendingBar) | `apply_instantly` setting in System group | **At Parity** | Both support instant commit mode without staging buffers. |
| **Profile Key (`OMK1:`)** | Base64 JSON import/export for cross-unit profile cloning | Not implemented in v2 UI | **Missing** | Critical feature for tournament play and mouse profile sharing. Needs serialization implementation in `openmouse-core`. |
| **Audio Feedback** | `enabledSounds` toggle with connection/alert chimes | Not implemented | **Missing** | v2 lacks audio feedback manager (`sound-manager.ts`). |
| **Diagnostics & Telemetry** | PostHog telemetry opt-in/out switch | Not implemented (local-first design) | **N/A** | v2 is strictly local-first with no telemetry tracking. |
| **Appearance Density & Glass** | Glass intensity slider (0-100) | Opacity (`40-100%`), Blur (`0-80px`), Compact density toggle | **At Parity** | v2 provides equivalent window translucency and density controls. |

### Prioritized v2 Implementation Checklist
1. **Profile Key Portability (`OMK1:`)**: Implement Base64 JSON export and import for device settings in `openmouse-core` and expose controls in `settings.rs`.
2. **Multi-Language i18n Framework**: Port the 12-locale translation maps from v1 to support localized UI rendering in v2.
3. **Theme Expansion / Fallback**: Bridge Omarchy live theme detection with a robust fallback palette mirroring v1's popular themes (e.g., Catppuccin, OLED, Emerald).
4. **Audio Feedback Manager**: Integrate lightweight UI sound effects for connection events and setting confirmations.
