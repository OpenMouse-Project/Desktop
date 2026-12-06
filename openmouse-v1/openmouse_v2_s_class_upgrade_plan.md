# OpenMouse v2 — S-Class UI & Engineering Execution Plan

> **Purpose:** This document is a strict, step-by-step execution specification to upgrade OpenMouse v2 from a generic "AI-styled" UI to an S-Class native hardware utility.
> **Target Audience:** Automated coding agent (junior/low-autonomy).
> **Rule #1:** Follow every instruction literally. Do not improvise, do not skip verification steps, and do not mark a task complete until its verification command exits `0`.

---

## 0. Agent System Prompt (Copy-Paste to Implementing Agent)

```text
You are an execution-focused Rust/UI engineer working on OpenMouse v2.
Your job is to execute the tasks in OPENMOUSE-V2-S-CLASS-PLAN.md strictly in order (Phase 1 -> Phase 5).

OPERATING RULES:
1. Execute ONE task at a time. Do not combine tasks.
2. Before editing a file, read the exact lines referenced in the task.
3. NEVER invent new visual styles, colors, or copy outside what is specified.
4. NEVER leave TODOs, placeholder text, or debug UI controls visible in release builds.
5. After EVERY task, run the exact verification commands listed under "Verify".
6. If a command fails, fix the error before moving to the next task.
7. Never commit or run the final audit on a dirty working tree.
```

---

## 1. Global Guardrails ("DO NOT" Rules)

The implementing agent **MUST NOT**:
- **DO NOT** use Catppuccin periwinkle (`#89b4fa`) as the primary accent color.
- **DO NOT** add permanent multi-card "Quick Guides" or explanatory paragraphs to any screen.
- **DO NOT** render `Animation speed (debug)` in Settings unless `cfg!(debug_assertions)` is true.
- **DO NOT** allow any destructive button to have a WCAG contrast ratio below `4.5:1`.
- **DO NOT** stretch empty containers to 100% height just to pass a layout-utilization metric.
- **DO NOT** hardcode Intel-only PCI addresses (`0d.x`) without an AMD/generic fallback.
- **DO NOT** add `srgb_blend` opt-outs anywhere in `openmouse-ui/src/`.

---

## 2. Phase 1: Kill "Vibe-Coded AI Tells" (UI Cleanup & Copy Audit)

### Task 1.1 — Gate Debug Controls Behind `debug_assertions`
* **Target File:** `openmouse-ui/src/view/settings.rs`
* **Problem:** `Animation speed (debug)` is visible to end users in production builds.
* **Exact Action:**
  1. Locate the `Animation speed (debug)` slider row in the Appearance card.
  2. Wrap the entire slider row in `#[cfg(debug_assertions)]` (or `if cfg!(debug_assertions)`).
* **Verify:**
  ```bash
  cargo build --release -p openmouse-ui
  cargo test -p openmouse-ui --test headless_ui -- --test-threads=1
  ```
  *Confirm:* In a `--release` build, the string `"Animation speed (debug)"` does not appear in the accessibility tree.

### Task 1.2 — Collapse USB Routing "Quick Guide" to a Popover/Drawer
* **Target File:** `openmouse-ui/src/view/usb_routing.rs`
* **Problem:** The 4-card `QUICK GUIDE` permanently occupies the bottom 25% of the USB Routing viewport.
* **Exact Action:**
  1. Change the default state of the Quick Guide visibility flag to `false` (hidden by default).
  2. Replace the bottom `QUICK GUIDE` section with a compact `?` (Help) icon button in the USB Routing top header bar (next to `Rescan`).
  3. Clicking `?` toggles a clean overlay/popover containing the 4 concise definitions.
  4. Give the freed vertical space back to the `Live Port Map` so more ports are visible without scrolling.
* **Verify:**
  ```bash
  cargo test -p openmouse-ui --test headless_ui -- --test-threads=1
  ```
  *Confirm:* Capture `11-usb-dark.json` does not render `"1. CPU Direct"` or `"Audio & Webcam Contention"` in the resting state.

### Task 1.3 — Strip Verbose Explainer Copy
* **Target Files:**
  * `openmouse-ui/src/view/lab_polling.rs`
  * `openmouse-ui/src/view/lab_calibrator.rs`
  * `openmouse-ui/src/view/usb_routing.rs`
* **Problem:** Long tutorial sentences clutter the instrument panels.
* **Exact Action:**
  1. In `lab_polling.rs`: Remove the footer paragraph `"Inter-packet interval in ms; Y-axis labelled in Hz. Dashed line = nominal interval."` and `"Click-interval histogram (4 ms buckets, 0-120+ ms)..."`. Move these strings into hover tooltips on the chart header titles.
  2. In `usb_routing.rs`: Remove `"Click any port to inspect · Pulse speed reflects polling rate · Plug/unplug to watch live"`.
  3. In `lab_calibrator.rs`: Shorten `"Hold Start, swipe the mouse exactly 10 cm, then Stop. Measured DPI compares raw counts against true distance."` to `"Swipe 10 cm while holding Start to measure true DPI."`.
* **Verify:**
  ```bash
  cargo test -p openmouse-ui --test headless_ui -- --test-threads=1
  ```

### Task 1.4 — Clean Up Unsupported Rows on the Buttons Tab
* **Target File:** `openmouse-ui/src/view/device.rs` (Buttons tab view)
* **Problem:** Four out of six rows display `"Unsupported"`, wasting vertical space.
* **Exact Action:**
  1. Filter the primary button list to show **supported** remappable zones first.
  2. Group any `Unsupported` hardware zones into a single collapsed disclosure row at the bottom labeled `"Unsupported buttons (N)"` (default collapsed).
* **Verify:**
  ```bash
  cargo test -p openmouse-ui --test headless_ui -- --test-threads=1
  ```

---

## 3. Phase 2: Visual & Typographic Craft (De-SaaS the Interface)

### Task 2.1 — Fix Destructive Button Contrast (WCAG AA/AAA)
* **Target File:** `openmouse-ui/src/view/mod.rs`
* **Problem:** `DANGER_SOLID` (`#D94452`) with `#FFFFFF` text measures `4.29:1` (fails WCAG AA `4.5:1`).
* **Exact Action:**
  1. Change `DANGER_SOLID` from `#D94452` to `#C42B3B` (yields `~5.4:1` contrast with `#FFFFFF`).
  2. Update hover state to `#A82230`.
* **Verify:**
  ```bash
  grep -n "D94452" openmouse-ui/src/ -r
  ```
  *Confirm:* `grep` returns 0 matches. Re-running `metrics.py` reports destructive contrast $\ge 5.0:1$.

### Task 2.2 — Replace Generic Periwinkle Accent with Hardware-Grade Palette
* **Target File:** `openmouse-ui/src/view/mod.rs` (and theme token definitions)
* **Problem:** `#89b4fa` (Catppuccin blue) looks like a generic LLM template.
* **Exact Action:**
  1. Replace the primary accent token with a high-contrast hardware accent:
     * **Dark Mode Accent:** `#F97316` (Signal Orange) or `#10B981` (Laser Emerald) — *pick one and apply consistently across active pills, DPI curve stroke, focus rings, and toggles*.
     * **Light Mode Accent:** `#EA580C` (for Orange) or `#059669` (for Emerald) to maintain $\ge 4.5:1$ contrast on light surfaces.
  2. Ensure text *on top of* solid accent fills uses `#0B0D10` (dark ink) if using bright orange/emerald, or `#FFFFFF` if contrast $\ge 4.5:1$.
* **Verify:**
  Run `metrics.py` Gate 4 and confirm **every** text/background pair passes $\ge 4.5:1$ (and primary text $\ge 7.0:1$).

### Task 2.3 — Fix the Profiles Inspector Empty Void
* **Target File:** `openmouse-ui/src/view/profiles.rs` (or equivalent profiles view file)
* **Problem:** The right-hand inspector card stretches to the bottom of the window, leaving ~300px of empty dark space between `Executable` and `Auto-apply`.
* **Exact Action:**
  1. Remove forced full-height stretching on the inner fields wrapper, OR anchor the `Auto-apply` + action bar (`Export TOML`, `Lock`, `Delete`) cleanly in a distinct bottom footer separated by a `1px` hairline border.
  2. Add a `"Process Match / Executable"` file-picker or text input row directly under `Executable` so the inspector is functionally useful rather than read-only `"Not recorded"`.
* **Verify:**
  Visual inspection of `16-profiles-selected.png` confirms no awkward 300px dead void.

### Task 2.4 — Fix DPI Curve Y-Axis Scale Honesty
* **Target File:** `openmouse-ui/src/view/dpi_curve.rs`
* **Problem:** The Y-axis labels (`400, 800, 1600, 3200, 6400, 12800, 22000`) are logarithmic/stepped, making the curve look like a straight diagonal line even when the jump from 12800 to 22000 is non-uniform.
* **Exact Action:**
  1. Compute Y-coordinates using true $\log_2(\text{dpi})$ mapping between `min_dpi` and `device.max_dpi`:
     $$y_{\text{norm}} = \frac{\log_2(\text{dpi}) - \log_2(\text{min\_dpi})}{\log_2(\text{max\_dpi}) - \log_2(\text{min\_dpi})}$$
  2. Place horizontal gridlines at the exact $\log_2$ positions of each label so the visual slope accurately reflects DPI jumps.
* **Verify:**
  ```bash
  cargo test -p openmouse-ui --test headless_ui -- --test-threads=1
  ```

---

## 4. Phase 3: Interaction & Motion Polish

### Task 3.1 — Fix Command Palette Auto-Scroll on Keyboard Navigation
* **Target File:** `openmouse-ui/src/view/overlays.rs`
* **Problem:** Pressing `Down` / `j` past the visible fold moves the selection index, but the scroll container does not scroll to keep the selected row visible.
* **Exact Action:**
  1. In the Command Palette keyboard handler (`Up`/`Down`/`j`/`k`), compute the selected row's vertical offset (`selected_index * row_height`).
  2. Update the list's scroll offset so the selected row is always within `[scroll_y, scroll_y + viewport_height - row_height]`.
  3. Add a unit test in `headless_ui.rs` that opens the palette, presses `Down` 10 times, and asserts `scroll_y > 0.0` and the selected row's bounding box is inside the palette viewport.
* **Verify:**
  ```bash
  cargo test -p openmouse-ui --test headless_ui -- --test-threads=1
  ```

### Task 3.2 — Upgrade Hardware Lab DPI Calibrator Visual Feedback
* **Target File:** `openmouse-ui/src/view/lab_calibrator.rs`
* **Problem:** The 10 cm ruler guide looks like a dead static horizontal line.
* **Exact Action:**
  1. Draw tick marks at `0 cm`, `2.5 cm`, `5 cm`, `7.5 cm`, and `10 cm` along the ruler track.
  2. When a swipe is active (`is_measuring == true`), render a live filled progress bar along the track proportional to `measured_distance_cm / 10.0` (clamped visually with an overflow indicator if $> 10\text{ cm}$).
* **Verify:**
  ```bash
  cargo test -p openmouse-ui --test headless_ui -- --test-threads=1
  ```

---

## 5. Phase 4: Engineering & Hardware Credibility (P1 Fixes)

### Task 4.1 — Replace 2-Second USB Sysfs Polling with Event-Driven Hotplug (`udev` Netlink)
* **Target Files:**
  * Daemon crate (netlink/udev watcher)
  * `openmouse-ui/src/state.rs` (remove 2s polling in `fill_lab_samples`)
* **Problem:** Polling sysfs every 2 seconds wastes CPU and feels sluggish when plugging/unplugging a dongle.
* **Exact Action:**
  1. Add a `udev` netlink monitor in the daemon listening for `usb` subsystem `add`/`remove`/`bind`/`unbind` events.
  2. Debounce bursts by `150ms`, then emit a `UsbTopologyChanged` RPC event to connected UI clients.
  3. In `openmouse-ui/src/state.rs`, subscribe to `UsbTopologyChanged` to refresh the USB port map immediately. Remove the 2-second timer poll. Keep the manual `Rescan` button as a fallback.
* **Verify:**
  ```bash
  cargo test -p openmouse-platform usb -- --test-threads=1
  cargo test --workspace -- --test-threads=1
  ```

### Task 4.2 — Fix Intel-Only `is_cpu_direct` USB Topology Heuristic
* **Target File:** `openmouse-platform` (`usb_topology.rs`)
* **Problem:** `is_cpu_direct` currently hardcodes Intel PCI function `0d.x`, which misclassifies AMD Ryzen CPU-direct USB controllers.
* **Exact Action:**
  1. Inspect the PCIe parent device chain in sysfs (`/sys/bus/pci/devices/<addr>/../`).
  2. Classify a controller as **CPU Direct** if:
     * Its PCI root port / parent bridge is a CPU Root Complex (e.g., Intel `00:0d.x`, or AMD xHCI controllers attached directly to the CPU root bus `0000:00` or CPU-integrated PCIe root ports rather than behind a Promontory/FCH chipset bridge).
     * Add unit tests with mocked sysfs paths for both **Intel** and **AMD** topologies.
* **Verify:**
  ```bash
  cargo test -p openmouse-platform usb -- --test-threads=1
  ```

---

## 6. Phase 5: Honest Audit Pipeline & Final Verification

### Task 5.1 — Add X/Y DPI Stage Coverage to Mock Device
* **Target File:** Mock device definition (`OPENMOUSE_MOCK`)
* **Problem:** `xy_toggle` was never rendered or tested in the previous audit.
* **Exact Action:**
  1. Update the mock `slx` device (or add a `slx_xy` mock flag) so at least one DPI stage exposes independent X/Y values.
  2. Add a capture state verifying `xy_toggle` is mounted, labeled in AccessKit, and passes contrast checks.

### Task 5.2 — Enforce Clean-Tree CI Gate in `metrics.py`
* **Target File:** `/tmp/openmouse-ui-report/metrics.py` (move this script into the repo under `scripts/ui_audit/metrics.py`)
* **Exact Action:**
  1. Add a check at the start of `metrics.py`: run `git status --porcelain`.
  2. If the output is non-empty, **FAIL** the ship-readiness gate (`verdict = "HOLD (dirty tree)"`).
  3. Update Gate 4 to **FAIL** if *any* non-disabled interactive control (including destructive buttons) has contrast $< 4.5:1$.

### Task 5.3 — Final Sign-Off Checklist
Run these exact commands in order. Every single command must exit `0`:

```bash
# 1. Clean working tree check
git status --porcelain  # MUST be empty

# 2. Full workspace test suite
cargo test --workspace -- --test-threads=1

# 3. Release build check (ensures debug controls are stripped)
cargo build --release --workspace

# 4. Run updated headless captures & metrics
python3 scripts/ui_audit/metrics.py
```

**Definition of S-Class Done:**
- [ ] Zero uncommitted files at audit time.
- [ ] Zero debug controls in `--release` builds.
- [ ] All contrast ratios (including destructive buttons) $\ge 4.5:1$.
- [ ] USB hotplug is event-driven (no 2s sysfs polling) and supports AMD + Intel.
- [ ] Command Palette auto-scrolls on keyboard navigation.
- [ ] All 23+ captures pass with 0 unnamed nodes, 0 Taffy collapses, and 0 `virtualize` panics.