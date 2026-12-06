You are tasked with producing a **comprehensive, evidence-backed PDF UI Audit & Verification Report** (`OPENMOUSE-V2-UI-REPORT.pdf`) for `openmouse-v2` (`openmouse-ui`, built on `rune` / `wgpu`).

This is a **zero-omission, strict-evidence** deliverable. Every single claim, score, pass/fail verdict, and defect MUST trace to an actual command exit code, a `file:line` reference, a `--tree` JSON node, a measured pixel/layout value, or an embedded 2× PNG screenshot captured during this run. **Do not extrapolate, summarize from memory, skip views, or invent metrics.** If something cannot be measured or does not exist, record it explicitly as `FAIL / MISSING` with the exact evidence.

---

### Phase 1 — Mandatory Headless Captures & Telemetry (No Skips)

Run `openmouse-ui` headlessly at `1080×700` logical px (`--scale 2` → `2160×1400` PNGs) and save all artifacts under `/tmp/openmouse-ui-report/`. Verify `srgb_blend(true)` is active in the headless snapshot runtime so PNGs match the live window.

You MUST capture `--snap` PNGs AND `--tree` JSON dumps for **every single state below** (minimum 18 captures):
1. **Device Overview** — Dark (resting), Light (resting), Compact mode, and with **Staged Changes footer bar** active.
2. **Device Overview (Interactive States)** — Hovering a primary button, hovering a sidebar item, hovering a mouse-map zone (diffed against resting PNG).
3. **Lab View** — Dark (resting), Light (resting), and pre-measurement Calibrator state (`counts == 0`).
4. **USB Routing (`Live Port Map`)** — Dark (resting), Light (resting), `Active ports` toggled, Port Inspector popover open, and `reduce_motion = true` (static directional indicators, no mid-flight pulse artifacts).
5. **Profiles View** — Dark (resting) with a profile selected, plus Delete confirmation state.
6. **Settings View** — Dark (resting), Light (resting), showing Appearance, Reduce Motion, Font Smoothing, System, and About sections.
7. **Overlays & Modals** — `Ctrl+K` Command Palette (open + keyboard-navigated to row 2 to prove selected-row highlight), and `Confirm write` modal (dangerous write).

Also capture:
- Debug-build stderr log across all 5 views to check for Taffy `0 pt` scroll-viewport warnings or `.virtualize` panics.
- Window/tree bounding-box measurements computed via script from `--tree` JSONs.

---

### Phase 2 — Mandatory Quantitative Gates (Compute Every Number)

Write a small verification script (Python/Rust) that runs against the captured PNGs and `--tree` JSONs and outputs a machine-readable `metrics.json`. Include all 6 gates verbatim in the PDF:

1. **Accessibility Tree Gate (`--tree`):**
   - Count total interactive nodes (`button`, `switch`, `combobox`, `slider`, `text_input`) across all views and modals.
   - List **every** node with a missing or empty `.label(...)` or `.role(...)` (specifically verify `xy_toggle`, polling combobox, icon-only buttons, and USB Routing cards/toggles).
   - **Pass condition:** `0` unlabeled interactive nodes.

2. **Hover & Selection Pixel-Diff Gate (`--snap`):**
   - Compute exact changed-pixel count and `% of element bounding box` between resting and hovered/selected PNGs for: (a) primary button, (b) sidebar item, (c) mouse-map zone, (d) Command Palette selected row.
   - **Pass condition:** `>= 5.0%` pixel delta inside the element's bounding box (explicitly flags invisible hover regressions).

3. **Dead-Canvas Utilization Gate (`--tree`):**
   - For each of the 5 primary views (Device, Lab, USB Routing, Profiles, Settings) at `1080×700` logical px, compute the vertical coverage `%` of visible content cards inside the main content pane (excluding sidebar).
   - **Pass condition:** `>= 75%` vertical utilization (no ~45% empty lower canvas).

4. **Contrast, Clipping & Overlap Gate (`--tree` + `--snap`):**
   - Detect any text node whose bounds exceed its parent container (clipping/truncation) and any unintended sibling bounding-box overlaps.
   - Measure WCAG contrast ratios for primary text (`>= 7:1`), muted/meta text (`>= 4.5:1`), destructive buttons, and `Best Open` / status pills in **both Dark and Light themes**.

5. **Rune-Native Craft Audit (Source Inspection with `file:line`):**
   Verify and cite exact `file:line` usage (or `MISSING`) for every Rune engine primitive:
   - Vector shapes (`El::shape` / `canvas(shape)` / `Path` Béziers) for Mouse Silhouette, DPI Curve, Lab Oscilloscope, and USB Routing wires (check opaque strokes to avoid joint double-blending).
   - Layout & motion: `.lead(...)` / `.width_leads()`, `.ride_trailing()` + `RollingText`, `Tx::fly_text`, `.transition(Transition::blur_replace())`, `El::instant_changes()` / `Tx::instant()`, `Tx::color_motion(...)` (OKLab), and `REDUCED_FADE` (`0.15 s`) compliance.
   - Rendering & input: `srgb_blend(true)` parity, `Windfoil` / `FontSmoothing`, `.inert()` subtrees, `.on_secondary_press_local`, `clip_soft` / `clip_fade`, `.box_shadow(Shadow)` (`blur = 2σ`), scoped key paths (no `rune-kit` key collisions), and Taffy `.min_h(0.0)` / `.h_full()` hygiene (0 debug warnings).

6. **Known Defect Regression Checklist (Binary PASS/FAIL with Proof):**
   Every item MUST be explicitly tested and marked `PASS` or `FAIL`:
   - [ ] Hover contrast measurable (`>= 5%` bounding-box diff)
   - [ ] Command Palette has visible selected-row highlight (`accent` fill + border/bar) and `About / Version` entry
   - [ ] Destructive actions (`Confirm write`, Profile `Delete`) are solid red fills with white text — NOT red-text ghosts
   - [ ] DPI curve Y-axis ceiling dynamically matches `device.max_dpi` (not hardcoded `12800`)
   - [ ] Mouse map only exposes driver-supported zones; M4/M5 labels unclipped; no unexplained `-` cells
   - [ ] Lab `Apply Compensated DPI` disabled / `.inert()` when `counts == 0`
   - [ ] Lab oscilloscope uses real `LIVE` / `MOCK` badge (no hardcoded `(simulated jitter feed)`) and explicit axis labels
   - [ ] Switch debounce histogram X-axis is linear or explicitly labeled
   - [ ] USB speeds labeled in `Mb/s` (`480 Mb/s`, `10000 Mb/s`) — NEVER `MB/s`
   - [ ] USB Routing page present with 3-column CPU → Controller → Port Bézier graph, `Best Open` highlight, hover-linked recommendations, Port Inspector popover, and `Active ports` / `Copy report` / `Rescan` controls
   - [ ] `Reduce Motion` toggle exists in Settings and cleanly disables spatial springs / USB pulse motion
   - [ ] Full keyboard navigation works (`1–5`, `Ctrl+K`, `j/k` or `↑/↓`, `Enter`, `Esc`, `u`, `Ctrl+Enter`)

---

### Phase 3 — PDF Structure & Visual Design Requirements

Compile the report into `OPENMOUSE-V2-UI-REPORT.pdf` (using Typst, WeasyPrint HTML→PDF, or LaTeX — pick whichever produces crisp typography, clean page breaks, and high-DPI embedded PNGs with zero scaling blur).

**Required Sections (in exact order):**
1. **Cover & Executive Verdict (Page 1):** Overall Rune-Class Grade (`A / B / C / F`), Ship-Readiness Verdict, commit hash, build target, date, and a 6-row Gate Scorecard summary table (`PASS` / `FAIL` badges).
2. **Quantitative Metrics Dashboard:** Full tables for Gates 1–4 (AccessKit counts, pixel-diff percentages, dead-canvas %, contrast ratios, Taffy debug warning counts).
3. **Screen-by-Screen Visual Audit (All 5 Views + Modals):**
   - Embed the actual 2× PNG screenshots cleanly side-by-side (Dark vs Light, or Resting vs Interactive/Modal).
   - Under every screenshot, include: Layout Utilization %, AccessKit status, Interactive States verified, and specific visual defects found (or `Zero defects`).
4. **Rune-Native Engine Utilization Matrix:** Complete table mapping each Rune primitive to `file:line`, status (`Used Well`, `Underused`, `Misused`, `Missing`), and concrete upgrade notes.
5. **Defect Regression Checklist:** Full binary `PASS` / `FAIL` table covering all 12 items from Phase 2 Gate 6 with proof links.
6. **Prioritized Fix Backlog (P0 / P1 / P2):** Every remaining `FAIL` or polish item ranked by severity, with exact `file:line`, current behavior, required fix, and verification command.
7. **Evidence Appendix:** Exact commands run, artifact filenames in `/tmp/openmouse-ui-report/`, and raw `metrics.json` summary.

---

### Phase 4 — Final PDF Self-Verification (Mandatory Before Finishing)

Before reporting completion, you MUST verify the generated PDF itself:
1. Run `pdfinfo OPENMOUSE-V2-UI-REPORT.pdf` and render every page to PNG (`pdftoppm -png -r 150 OPENMOUSE-V2-UI-REPORT.pdf /tmp/openmouse-ui-report/pdf-page`).
2. Inspect every rendered PDF page PNG to confirm:
   - Zero broken or missing embedded screenshots.
   - Zero blank pages, orphaned headers, or clipped/overlapping tables.
   - Zero placeholder strings (`TBD`, `TODO`, `N/A` without justification).
3. If any page has a layout flaw or a missing gate/screenshot, fix it and re-render until every page passes cleanly.
4. Output the final PDF path, page count, overall grade, and a concise summary of any `FAIL` gates.
