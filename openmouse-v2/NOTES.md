# Session notes — Rune-Class UI upgrade (Grade B → A)

Goal: implement `RUNE-CLASS-UI-SPEC.md` (tokens, bento Device screen, 2×2 Lab,
master-detail Profiles, settings cards, palette keyboard nav, AccessKit
completeness, Reduce Motion, staged footer diff) and pass its §6 gates headlessly.

## Verification status

- `cargo test -p openmouse-ui --test headless_ui -- --test-threads=1` → 18 passed.
  (Parallel runs flake on a pre-existing env race between
  `ui_lab_empty_state_no_panic` and `ui_lab_shows_mock_badge_under_mock_env`;
  verified identical/worse on the unmodified tree via stash.)
- Headless gates: `python3 scripts/verify_rune_class.py` → OVERALL PASS
  (a11y nameless=0 + zero rune warnings; hover diffs 89–97%; dead-canvas
  coverage device 92%, lab/profiles/settings ~100%, buttons 87%;
  bounds clean; contrast ≥4.5:1 dark+light except spec-mandated exemptions:
  `danger.solid` white-on-#D94452 and disabled controls).
- `bash scripts/guardrails.sh` → OK (view files ≤400 lines; bento/control
  extracted from device.rs, TOML helpers moved to view/mod.rs).

## Decisions / derivations (data the UI actually has)

- PollingLayers strip is derived in `view/bento.rs::polling_layers` from
  tile-visible state (core `PollingLayers` is not exposed over the snapshot):
  Baseline=reported rate, Game=active profile target, Focus=≤1000 Hz cap while
  a game is active, Battery=saver cap when below threshold. Owner priority
  Battery > Game > Baseline. Focus ownership is not determinable from UI state.
- Battery remaining-hours omitted: no discharge-rate source exists; bar + % only.
- Profiles "Executable" row shows `Not recorded` unless a profile value carries
  an executable/exe_path/path key (store has no exe-path field).
- Lab switch histogram has no per-button (M1–M5) sample data in the engine
  feed, so no filter pills were fabricated; 4 ms buckets + labelled axis kept.
- Rescue hotkey shown as "not registered" (global hotkey deferred, ARCH §7 #13).
- Esc discards staged writes only after palette/warning/inspector (footer
  button is labelled `Discard (Esc)` per spec).
- Light-theme muted/faint are darkened in `build_kit` until they hold 4.5:1 on
  accent-selected surfaces (kit only solves against the page).

## Open questions

- Expose core `PollingLayers` + per-button switch intervals + battery discharge
  rate over the tile/RPC snapshot so the bento strip, M1–M5 pills, and
  remaining-hours estimate become exact rather than derived/omitted.

## Next step

Review the diff (uncommitted), then commit as one `feat(v2-ui)` change.

## Session 2 — Rune-native craft (`RUNE-NATIVE-UI-CRAFT.md`, plan.md)

Implemented on top of the uncommitted Grade-B→A diff:

- Rule 1: mouse-zone hover is now GPU `hover_fill` (no view re-run); state
  `mouse_hover` remains only because the binding row must react (documented exception).
- Mouse silhouette: `.inert()` base canvas, radial-gradient glow that brightens
  on zone hover, dashed rings on unbound zones (`border_dash`), pointer cursors,
  right-click (`on_secondary_press_local`) resets zone to factory default.
- DPI curve area fill is a shape `fill_gradient` (vertical accent fade); nodes get
  grab cursor + right-click activates stage (no driver delete-stage write path exists);
  stage pills `fly_text` their label into the hero DPI numeral and `width_leads()`.
- `instant_changes()` on palette results; `blur_replace` presence on staged footer,
  LIVE/MOCK pill (keyed by provenance), and PollingLayers strip (keyed by owner);
  hero numerals `ride_trailing()`; `clip_fade` on palette/lab/profiles scrolls.
- Theme-source changes set `theme_changed_pending` in `mutate_settings` so colors
  tween CALM in OKLab (instant under Reduce Motion).
- Font smoothing: persisted `font_smoothing` setting, applied at launch in
  `main.rs` and live via `Tx::set_font_smoothing` from Settings segmented control
  (Windfoil / WindfoilChromium / WindfoilRgb, `.fit()` sizing).
- Debug animation-speed slider (20–100%, `Cx::time_scale`, not persisted);
  `--scene anim-speed` captures `time_scale=0.2` in `--tree` for the gate script.
- Calibrator Apply wrapped in `.inert()` + 0.4 opacity at zero counts; ruler bar
  uses crosshair cursor. Profile rows right-click export TOML.

Verification: headless_ui 21 passed (serial; parallel env-race flake is
pre-existing); `verify_rune_class.py` OVERALL PASS incl. new G5 (zero flexbox
warnings in capture stderrs, anim-speed time_scale); guardrails OK.
Not done by design: DPI-node stage *delete* (no driver write path — right-click
activates instead), lab RollingText counters (values change every sample;
rolling would churn), sidebar sliding indicator (per-row bar/fill design kept).

## Session 3 — USB Routing page (first-class view, sidebar key 5)

- New `Nav::UsbRouting` + `view/usb_routing.rs` (+ `usb_model.rs` data/report,
  `usb_cards.rs` widgets/inspector, `usb_wires.rs` wire layer; split for the
  400-line guardrail). Header (Active ports filter, Copy report with
  blur-replace Copied state, Rescan + `r` shortcut), Live Port Map hero
  (CPU → xHCI group → port cards, 3-dot legend), Mouse Health card with exact
  swap instructions + hover highlighting (current port amber / Best Open green),
  collapsible Quick Guide.
- Wires are one inert canvas of cubic Béziers under the cards. Anchor rects are
  learned via `El::on_layout` into `AppState.usb_rects` because
  `Cx::window_layout`/`layout` return `None` for scroll-content keys at this
  Rune rev (verified empirically; `on_layout` re-fires on scroll so wires follow).
  Polling pulses ride mouse wires (phase from sample tick × clamped polling
  speed); under Reduce Motion a static chevron replaces the dot.
- Platform scan extended: root-hub PCI address (`0000:00:0d.0` = CPU-direct
  heuristic, `...14.0` = chipset), `maxchild` root-port counts, zero-device hub
  buses emitted as controllers (carries empty Best Open ports), per-device
  version/bMaxPower/first interrupt endpoint (bInterval + type), CPU model name.
  Bug found via live capture: external hubs also report vid 1d6b and overwrote
  bus hub info — root hubs now matched by `usbN` entry name only.
- Lab's USB quadrant removed (2-over-1 layout, calibrator full-width);
  `lab_usb.rs` deleted; scenes `usb-routing` / `usb-routing-reduce` added
  (`lab-usb` kept as alias).
- Deferred (NOTES open question stands): daemon udev-netlink
  `UsbTopologyChanged` push — UI rescans sysfs every 2 s + on Rescan/`r` meanwhile.
  Polling Hz on port cards only when vid:pid matches a connected readout.

Verification: headless_ui 22 passed (serial), workspace serial green,
`verify_rune_class.py` OVERALL PASS incl. new G6 (Best Open present dark+light
on this machine's real sysfs: usb1 P1 @ 0000:00:0d.0).

## Session 4 — PDF UI Audit & Verification Report (`plan-pdf.md`)

- 23 headless captures (1080×700 @2×) under `/tmp/openmouse-ui-report/captures/`
  covering every Phase-1 state; new capture scenes: `compact-off`, `palette-row2`,
  `profiles-armed`, `usb-routing-active`, `usb-routing-inspect`.
- `metrics.py` computes Gates 1–6 into `metrics.json` (477 interactive nodes,
  0 unnamed; hover diffs 85–97%; coverage 92.3–99.9%; contrast primary ≥10.4:1,
  muted ≥5.26:1, Best Open 5.38/6.7:1, destructive 4.29:1 token-mandated;
  zero Taffy/virtualize stderr). Overall min non-exempt text ratio 4.55:1 after
  raising the dark `text_faint` floor to hold on card surfaces, and light pill
  ink darkened in `pill_el` (Best Open was 3.56:1). Also fixed: `+ New Profile`
  button overflowed its row by 23px (input 150→124pt).
- Report generated by `gen_report.py` → Typst → `OPENMOUSE-V2-UI-REPORT.pdf`
  (10 pages, Grade A / SHIP). Self-verified: `pdfinfo` + `pdftoppm` every page
  inspected; literal-`text()` Typst rendering bugs and an orphan final page
  found and fixed; text-layer scan shows no TBD/TODO/literal artifacts.
- Deliverable copied to `/home/marvin/codes/Desktop/OPENMOUSE-V2-UI-REPORT.pdf`;
  generator/metrics/artifacts remain in `/tmp/openmouse-ui-report/`.

## Session 5 — S-Class upgrade plan (`openmouse_v2_s_class_upgrade_plan.md`)

Executed strictly Phase 1 -> 5, each task verified before moving on:

- 1.1 Animation-speed slider now `#[cfg(debug_assertions)]`-only (release binary
  contains zero "Animation speed (debug)" strings; debug binary has it).
- 1.2 Quick Guide is a `?`-button popover, hidden by default; map reclaims the space.
- 1.3 Explainer paragraphs removed (chart help moved to title tooltips, USB footer
  hint deleted, calibrator copy shortened to the specified sentence).
- 1.4 Buttons tab: supported zones first; unsupported collapsed into one
  `Unsupported buttons (N)` disclosure (default collapsed).
- 2.1 Destructive token `#C42B3B` (5.59:1 with white), hover `#A82230`, pressed `#8E1B27`.
- 2.2 Fallback accent is Signal Orange (`#F97316` dark / `#EA580C` light) with
  contrast-picked submit ink; synced Omarchy themes still supply their own accent.
- 2.3 Profiles inspector: functional Executable text input (persists via SetProfile),
  Auto-apply/actions remain in the hairline-anchored bottom footer.
- 2.4 DPI Y-axis is literal log2 between device min/max (+ unit test).
- 3.1 Palette auto-scroll via `Tx::scroll_into_view` (+ j/k); Down×10 visibility test.
- 3.2 Calibrator ruler ticks at 0/2.5/5/7.5/10 cm + `10 cm +` overflow indicator.
- 4.1 Event-driven USB hotplug: `udevadm monitor` watcher (150 ms debounce, safe
  subprocess — no unsafe/netlink) in daemon + embedded UI -> `EngineCmd`/`EngineEvent`
  `UsbTopologyChanged` -> RPC -> UI rescan. UI 2 s sysfs poll removed (initial scan +
  events + manual Rescan only). ARCHITECTURE.md updated.
- 4.2 `classify_cpu_direct(pci, parent)`: Intel 0d.x = CPU, Intel 14.0 = chipset,
  AMD directly under host bridge = CPU, behind chipset bridges = chipset (+ tests).
- 5.1 Mock SLX stages expose X/Y from S3 up; `xy_toggle` now renders and is captured.
- 5.2 `metrics.py` moved to `scripts/ui_audit/metrics.py` with clean-tree gate
  (verdict HOLD on dirty tree) and Gate 4 now requiring destructive >= 4.5:1.
- 5.3 Sign-off on a clean tree (commits d0ea6d5 + fe7be9f): git status empty,
  workspace tests 206 passed serial, release workspace build OK (0 debug strings),
  repo metrics exit 0 — grade A / SHIP, destructive min 5.59:1, overall min 4.85:1.

## Session 6 — Ruthless S-Class simplification & bugfix patch

- 1. Palette: bare `j`/`k` type into the filter again; navigation is ArrowUp/Down
  + Ctrl+N/P (preview handler when focused, `app.rs` otherwise). Regression test
  types "key" and asserts VIA Keyboard is top match.
- 2. USB: companion USB2/USB3 root hubs deduped by physical port number
  (`group_ports` BTreeMap, `port_count` = max across buses); `0 active` controllers
  omit `0 mA · max 0 Mb/s`; Mouse Health omits the Hz segment when polling is
  unknown (no `- Hz`); page subtitle deleted.
- 3. Sensor: BUTTON MAP card and always-on Polling Layers card removed from the
  Sensor tab (DPI curve is the full-width hero; an Active Layer strip renders in
  Sensor & Power only when an override is configured). Device header KPI block
  removed (values live in sidebar + controls). Mouse silhouette fill is neutral
  `#E5E7EB`/`#18181B` with a 1pt border; orange only on hover/selected zones.
- 4. Profiles: inspector hugs content (grow spacer void removed, 12pt gap above
  the Auto-apply divider). Locked state consolidated to one header badge + a
  subtle list-row dot; locked ribbon banner and sidebar-footer line removed.
- 5. Calibrator: five 1.5pt×10pt muted ticks at 0/25/50/75/100% with labels
  `0 cm, 2.5, 5, 7.5, 10 cm` (guide label removed). Oscilloscope MOCK pill
  removed; the Lab header Mock/Live badge is the single indicator.
- 6. Settings: Omarchy sync switch renders OFF + `disabled` with `Not detected`
  when undetected (segmented control likewise unselected); self-explanatory
  subtitles removed. Captures now always use `./target/release/openmouse-ui`
  (`scripts/ui_audit/capture.sh`, `verify_rune_class.py`); `metrics.py` Gate 7
  HOLDs if `Animation speed`/`(debug)` appears in any captured tree.

Verification: workspace tests serial, release build, 23 release captures,
metrics Grade A / SHIP on a clean tree (see sign-off rerun). Release captures
required enabling Rune's `tooling` feature: without
it a release binary ignores `--snap` entirely (debug builds always have
tooling), and captures silently went to the GUI/single-instance path.

## Session 7 — Final S-Class polish pass (6 surgical fixes)

- 1. Settings Theme source: undetected-Omarchy now highlights the rendering
  fallback (Dark in dark, Light in light) — never zero selections.
- 2. DPI zone moved to spine y156 (below LMB/RMB bottom y148, 8pt clearance);
  `zone_lmb`/`zone_dpi` bbox overlap = 0 in 07/23 trees.
- 3. USB: CPU 190→178pt, controllers 230→218pt, gaps 48→40pt (ports +40pt);
  `· 0 mA` omitted at 0 mA; mouse pills compacted to `Optimal`/`Suboptimal`;
  PCI subheader + speeds render untruncated (11/13 verified visually).
- 4. Profiles right card: `h_full()` removed + `self_start()` — card hugs
  content (342pt vs 614pt body), no internal void.
- 5. Lab: `Polling|Switches|Calibrator` tab bar removed; single `Hardware Lab`
  title header + Mock/Live Signal status. All instruments were always visible.
- 6. `rune/tooling` feature-gated behind `openmouse-ui`'s `ui-audit` feature;
  `capture.sh` builds `--features ui-audit`; plain release build ships without
  tooling (verified: `WITHOUT_TOOLING` string present, build exit 0).

Verification: workspace tests 207 serial exit 0, plain release build exit 0,
23 `ui-audit` captures exit 0, metrics Grade A / SHIP on clean tree.
