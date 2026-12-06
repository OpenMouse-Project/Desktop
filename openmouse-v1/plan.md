# `RUNE-NATIVE-UI-CRAFT.md` — Exploiting Rune's Full Engine Suite for OpenMouse v2

This upgrades the previous spec from generic "good UI" into a **100% Rune-native blueprint**. Instead of fighting the engine or hand-rolling animations and widgets, every interaction in OpenMouse v2 maps directly onto an actual primitive in `crates/rune`.

---

## 1. The Rune Mental Model (3 Rules That Prevent 90% of Bugs)

Before touching a view, lock in how `rune` actually works:

1. **Views are pure target-state declarations; hover/press never re-run `view()`.**
* `fn view(s: &S, cx: &mut Cx<S>) -> El` declares where elements *should* end up. Handlers (`.on_press`, `.on_press_tx`, `.on_drag`) mutate `&mut S` between frames; Rune diffs keyed nodes and retargets analytic springs while preserving exact position and velocity.
* **Rule:** Put `.hover(...)` and `.press(...)` styles directly on elements so Rune retargets their tracks on the GPU with zero view re-execution. Never store `hovered_id` in app state unless another widget must react to it.


2. **Every key lives in one flat namespace.**
* `rune-kit` already keys internal parts like `"label"`, `"value"`, `"icon"`, `"control"`.
* **Rule:** Prefix every OpenMouse key by screen/section (`"device/dpi-card"`, `"device/mouse-map"`, `"palette/row-0"`) and target elements with key paths (e.g., `"device/dpi-card/value"`) when calling `Cx::layout`, `Tx::fly_text`, or `Tx::scroll_into_view`.


3. **Avoid the 3 Taffy 0.15 flexbox traps.**
* `.grow(g)` compiles to `flex: g 1 0` (flex-basis `0`). Inside an auto-height column, a grown `.scroll(..)` collapses to `0 pt`. **Fix:** Bound an ancestor with `.h_full()` or `.h(...)`.
* Nested flex columns default to `min-height: content`, overflowing instead of scrolling. **Fix:** Put `.min_h(0.0)` on every column between the bounded ancestor and the `.scroll(..)` viewport.
* `.virtualize(..)` only works on a growth stack. **Fix:** Always pair `.virtualize(..)` with `.growth(GrowthSpec)` on the exact same element, and make it the scroll viewport's first child.



---

## 2. Where to Use Every Rune Engine Superpower in OpenMouse v2

Use this table as your direct build map. Each Rune feature solves a specific OpenMouse v2 weakness.

| Rune Primitive | Exact API | Where to Use in OpenMouse v2 | Why It Elevates the App |
| --- | --- | --- | --- |
| **Zero-Atlas Vector Shapes** | `El::shape(Shape)` / `canvas(shape)` + `Path` (quadratic/cubic Béziers) | **1. Interactive Mouse Silhouette**<br>

<br>**2. Live DPI Curve & Lab Oscilloscope**<br>

<br>**3. Switch Debounce Histogram** | Draws analytic capsules (`KIND_SEGMENT`) and ear-clipped triangles (`KIND_TRIANGLE`) with **no atlas**—so paths can mutate at 120 Hz every frame with razor-sharp antialiased edges and zero seams. |
| **Per-Edge Spring Layout** | `.lead(lead, trail)`, `.width_leads()` | **Staged-Changes Bar**, **DPI Stage Pills**, **Sidebar Active Indicator** | Stationary edges never jitter; the leading edge pulls ahead (`0.78×` X speed) so expanding pills and drawers feel physical instead of mechanical. |
| **Trailing-Edge Anchoring** | `.ride_trailing()` + `RollingText` | **Hero KPI Readouts** (`1600 DPI`, `1000 Hz`, `82%`), **Live Lab Counters**, **Battery %** | Pins right-aligned numerals to their parent's right edge while row widths animate, so live numbers roll smoothly without sideways wobble. |
| **Text Flight** | `Tx::fly_text(from_key, to_key)` | **Active DPI Stage → Hero Numeral**, **Device Switcher Title → Page Header** | Flies text straight from GPU outlines (`Windfoil`) across the screen while magnifying/shrinking—staying razor-sharp mid-flight and landing pixel-exact on the resting atlas mask. |
| **Presence & Blur Replace** | `.transition(Transition::blur_replace())` | **Switching Device Tabs**, **Swapping `LIVE` / `MOCK` Lab Badges**, **Staged Footer Entrance/Exit** | Removed elements stay rendered until their exit settles at opacity `0` (with mid-flight revival if toggled back fast). No sudden pops. |
| **Instant Subtree Commits** | `El::instant_changes()` & `Tx::instant()` | **`Ctrl+K` Command Palette Results**, **DPI Node Dragging** (`.on_drag`) | Search filter results update instantaneously with zero layout-spring lag, while the palette modal's own entrance/exit and hover colors stay smoothly animated. |
| **OKLab Color Springs & Contrast Lead** | `Tx::color_motion(tok::CALM)` | **Omarchy Live Theme Sync**, **Dark ↔ Light Switch** | Colors interpolate in premultiplied OKLab and text color leads background color (`0.5×` duration), guaranteeing labels never lose legibility mid-transition. |
| **GPU Gradients (Animated Stops)** | `.radial_gradient(center, radius, stops)` & `.linear_gradient(angle, stops)` | **DPI Curve Area Fill**, **Active Sensor Glow**, **Subtle Elevated Card Rim** | Up to 8 stops, clipped to `.radius(..)`, and stop colors spring in OKLab automatically when the active DPI stage or accent changes—still inside Rune's single draw call. |
| **Analytic Gaussian Shadows & Dashed Rings** | `.box_shadow(Shadow)` (`blur = 2σ`) & `KIND_DASHED` | **Command Palette**, **Confirm Write Modal**, **Unbound Mouse-Map Drop Zones** | True analytic Gaussian shadows (outer and inset) and crisp dashed borders without extra render passes. |
| **Soft-Edge Scroll Clipping** | `clip_soft`, `clip_fade` | **Profiles List**, **Command Palette Scroll Area**, **USB Topology Tree** | Softly fades scrolling content at top/bottom edges instead of hard razor clips. |
| **Secondary Click & Local Coords** | `.on_secondary_press_local(|s, pt, tx| ..)` | **Mouse Map Zones** (quick-reset binding), **DPI Stage Nodes** (delete stage), **Profile Rows** (export/delete) | Gives instant power-user right-click actions in the element's own coordinate space without cluttering the canvas with extra buttons. |
| **Inert Subtrees** | `.inert()` | **Mouse Silhouette Base Layer** (underneath interactive button hit-zones), **Disabled Calibrator Overlay** | Draws and lays out cleanly while passing all clicks, hovers, cursors, and focus straight through to the layer beneath. |
| **Custom OS-Drawn Cursors** | `.cursor(Cursor::Pointer)` / `Cursor::Image(...)` | **DPI Curve Drag Handles**, **Calibrator Crosshair** | Drawn by the OS at 2× with zero 1-frame pointer lag and no window-edge clipping. |

---

## 3. Text & Blending Configuration (Zero-Blur Guarantee)

OpenMouse v2 runs on Linux (Omarchy/Wayland) with future Windows/macOS targets. Lock these two engine settings in `WindowSpec` / `App` so text looks identical to native macOS/Chromium across platforms:

* **Keep sRGB blending enabled (Rune default):** Do **not** opt into `.srgb_blend(false)` unless you have a specific linear-light compositor pass. If you render headless snapshots via `Runtime::with_text`, explicitly call both `Runtime::set_srgb_blend(true)` and `Renderer::set_srgb_blend(true)` so `--snap` PNGs match the live window pixel-for-pixel (including hover/press tints).
* **Use `Windfoil` / `WindfoilChromium` text rendering:**
* Default on Linux (`WindfoilChromium`) gives exact GPU box-filtered outline coverage with Skia gamma.
* Because `Windfoil` renders moving/scaling text straight from GPU outlines, any zooming hero numeral or `Tx::fly_text` stays crisp at 1× and 2× without atlas thrashing.
* Expose a subtle **Font Smoothing** selector (`Windfoil`, `WindfoilChromium`, `WindfoilRgb` for LCD subpixel) in Settings → Appearance powered by `Tx::set_font_smoothing(mode)`—switching is instant and caches per-mode atlas entries.



---

## 4. Motion Choreography Rules (Using `tok.rs` Motion Palette)

Never invent arbitrary durations. Map every OpenMouse interaction to Rune's built-in motion tokens:

| Motion Token | Spec (`duration / bounce`) | OpenMouse v2 Usage |
| --- | --- | --- |
| `SNAPPY` | `0.25 s / 0` | Button hover/press, sidebar tab indicator, DPI stage pill selection, toggle switches. |
| `DEFAULT` | `0.30 s / 0` | Card expansions, staged-changes footer bar sliding in, modal open/close. |
| `CALM` | `0.40 s / 0` | Theme switch (`Tx::color_motion(CALM)`), Omarchy `colors.toml` reload, device switching. |
| `LEAD` | `0.20 s / 0` | Leading edge on `.lead(LEAD, DEFAULT)` transitions. |
| `REDUCED_FADE` | `0.15 s` | Automatic fallback when Reduced Motion is enabled (spatial travel snaps; opacity, presence, and OKLab color still gently cross-fade). |

**Dev-speed check:** Wire a hidden/debug Animation Speed slider (driving Rune's animation clock time scale, just like `examples/settings`) at `0.2×` while developing so you can inspect every spring handoff, `.ride_trailing()`, and `Transition::blur_replace()` in slow motion.

---

## 5. Concrete Screen Upgrades Using Rune Primitives

### A. Device Overview — Vector Mouse Map + Live DPI Curve

* **Mouse Silhouette (`El::shape`):** Build the mouse outline with `Path` cubic Béziers in a normalized `view_box`. Render the body as an `.inert()` base layer (`KIND_TRIANGLE` fill + `1 px` `KIND_SEGMENT` outline), then overlay interactive button zones only for controls the active driver actually supports.


* Hovering a zone brightens its `radial_gradient` highlight and triggers `.on_secondary_press_local` for instant "Reset to Default".
* *Gotcha from Rune README:* Translucent strokes double-blend at joints—keep vector outline strokes opaque (e.g., solid muted gray) and put translucency on fills only.


* **DPI Curve (`canvas(shape)`):** Draw the curve polyline with `KIND_SEGMENT` (round caps) and the under-curve area with a `linear_gradient` (vertical accent fade).
* Dragging a stage node uses `.on_drag(|s, drag, tx| { tx.instant(); ... })` so the curve tracks the pointer with zero spring lag, while releasing lets the hero DPI `RollingText` snap and settle cleanly.
* Scale the Y-axis dynamically to `device.max_dpi`.




* PollingLayers Strip (kills the ~45% dead canvas): Place a compact 4-pill bar (`Baseline` / `Game` / `Focus` / `Battery`) directly below the curve. Use `.width_leads()` on the active owner pill and `Transition::blur_replace()` when the active owner changes (e.g., launching a game or unplugging into battery-saver mode).



### B. Lab View — 120 Hz Zero-Atlas Instruments

* **Oscilloscope & Debounce Histogram:** Render live waveforms directly via `canvas(shape)`—zero texture uploads, zero atlas churn, 1 draw call for the entire frame.
* **Source Badge & Units:** Use `Transition::blur_replace()` on the `LIVE` / `MOCK` pill, label USB speeds in `Mb/s` (never `MB/s`), and wrap the `Apply Compensated DPI` button in `.inert()` + `0.4` opacity until `measured_counts > 0`.



### C. Command Palette (`Ctrl+K`) & Confirm Write Modal

* **Palette list:** Wrap the filtered results container in `.instant_changes()` so typing filters instantaneously without bouncy rows, while the modal container itself animates in with `DEFAULT` spring + `box_shadow` (`blur = 2σ`).
* **Selection & Safety:** Selected row uses `accent` `16%` fill + `1 px` `accent` `40%` border; destructive confirm buttons (`Confirm write`, `Delete`) use solid `#D94452` fill with `#FFFFFF` text.



---

## 6. Foolproof Pre-Ship Checklist (Binary Pass/Fail)

Run these checks before calling the UI complete:

1. **Single-Draw-Call Discipline:** All cards, gradients, shadows, vector shapes, and text render through Rune's uber-quad + Windfoil pipeline with zero custom offscreen FBO bloat.
2. **sRGB Snapshot Parity:** Headless `--snap` calls `Runtime::set_srgb_blend(true)` + `Renderer::set_srgb_blend(true)` so CI captures match the live Wayland window.
3. **Zero Flexbox Warnings:** Run a debug build across all 4 views and verify zero Taffy `0 pt` scroll-viewport warnings and zero `.virtualize` panics.
4. **Hover & Focus Measurability:** Scripted `--snap` diff on hover/selection changes `>= 5%` of the target element's pixels (replacing the 157 px invisible hover).


5. **Reduced Motion & Theme Sweep:** Toggle Omarchy/Dark/Light and Reduced Motion (`REDUCED_FADE` `0.15 s`)—verify zero clipped text, zero layout jumps on `.ride_trailing()` numerals, and `>= 75%` vertical viewport utilization on every screen.
