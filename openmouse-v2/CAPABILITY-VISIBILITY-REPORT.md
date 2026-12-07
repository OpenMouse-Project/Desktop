# Capability Visibility Report — Unsupported Tabs, Pages, and Settings Shown for Every Mouse

Date: 2026-12-07
Device in screenshot: Attack Shark R1, VID:PID 1d57:fa60, driver/protocol compx, wireless, Verified, Controls Exposed 8, Active Tabs Sensor / Buttons / Advanced, battery 100%, polling 1000 Hz, active DPI 3200.
Scope: openmouse-v2 only. Method: five read-only subagent investigations (UI tabs, capability model, ASUS calibration, settings gating, diagnostics panel), spot-verified by the coordinator with grep/read of the load-bearing lines. No code was changed, no build/test was run, no hardware was touched. Fix plan in section 7 is a proposal only.

## 0. TL;DR — what is that page, and why is it on your mouse?

The giant infinity loop is the "ASUS Surface Calibration Guide" card at the top of the Diagnostics tab. It is not a real calibration feature on any device in v2:

- There is no ASUS driver, no surface-calibration control, and no calibration command anywhere in the protocol or daemon code (crates/openmouse-protocol/src/drivers/mod.rs:1-5 lists only generic, keyboard, logitech, razer, via; a case-insensitive grep for asus across crates/ finds only the two hardcoded UI strings in diagnostics_tab.rs:92,112).
- Clicking "Start Calibration" sends nothing. It only cycles a local UI counter, surface_cal_step 0 -> 1 -> 2 -> 0 (crates/openmouse-ui/src/view/diagnostics_tab.rs:126-137; state field crates/openmouse-ui/src/state_extras.rs:341,369), ending in a fake "Calibrated & Verified" label. The lemniscate/infinity canvas (diagnostics_tab.rs:139-158) draws unconditionally whenever the page renders, even at step 0.
- It renders for your Attack Shark R1 because the card is constructed unconditionally and always added to the Diagnostics column (diagnostics_tab.rs:92-159, assembled at :225-231), and Diagnostics itself is force-appended to every mouse's tab bar (crates/openmouse-ui/src/view/device.rs:161-171). No brand, driver, or control check exists in that file.

Your instinct is exactly right and the codebase proves the data to do it already reaches the UI: "Controls Exposed = 8" and "Active Tabs = Sensor, Buttons, Advanced" on that same screen are honestly derived from the device readout (diagnostics_tab.rs:37-38; crates/openmouse-protocol/src/types.rs:109-116; crates/openmouse-protocol/src/engines/compx.rs:898-947). The tab bar and page bodies simply ignore that readout. And the calibration card is the visible tip: the same pattern shows a large set of settings that compx (and in most cases every driver) cannot write, several of which are clickable today and fail with "compx cannot write ..." errors.

Your proposal — keep the tab, but render it non-clickable and disabled where the connected mouse does not support it — is feasible and is the right direction, with one gap: there is currently no disabled-tab state to reuse (see section 5). There are disabled-button precedents, but underline_tabs cannot express a disabled tab yet.

## 1. Observed behaviour (from screenshot + code)

1. Diagnostics panel correctly reports the real device: 8 controls, 3 tabs.
2. The actual tab bar offers 7 clickable tabs (Sensor, Buttons, Advanced from the readout, plus Overview, Macros, Lighting, Diagnostics force-appended). The diagnostics "Active Tabs" row therefore understates what is clickable.
3. Opening Diagnostics shows an ASUS-branded surface-calibration guide with an always-drawn infinity canvas and an enabled "Start Calibration" Submit button on a compx Attack Shark.
4. The same panel shows a Logitech "HID++ Capture Sector Diff" button (diagnostics_tab.rs:73) on a compx mouse, and a "Live HID Reads & Packet Trace" accordion that can never fill in-app (see section 4.3).
5. Advanced and other pages (section 3) show enabled controls for features the R1 does not have — Finalmouse/ATK/Incott/Pulsar TMR sections, motion sync, RGB lighting, macros, 8K divider, etc.

## 2. Root cause

Two rendering architectures coexist, and the wrong one wins for tabs:

Architecture A — spec-driven (correct). Each driver builds a DeviceReadout with a controls list; generic rendering filters by control.tab / control id, so unsupported features simply do not appear. Sensor quick-controls (crates/openmouse-ui/src/view/bento.rs:115-122), mouse-map button zones (crates/openmouse-ui/src/view/mouse_map.rs:226-230,172-179), the X/Y toggle (dpi_curve.rs:327-339), the polling-impact callout (perf_extras.rs:103), and the wired-battery conditional (overview_bento.rs:265-273) all work this way.

Architecture B — hardcoded page templates (the bug). device.rs:161-171 appends Overview/Macros/Lighting/Advanced/Diagnostics to every mouse regardless of ro.tabs. Those page bodies ignore the readout: macros_view(s, kit, _ro) and lighting_view(s, kit, _ro) discard it by name (macro_lighting.rs:9,166); advanced_cards::view uses ro only for key/driver/brand and renders all five accordions unconditionally (advanced_cards.rs:78-89,104,131,170,219,263); the ASUS card is built with no readout check at all (diagnostics_tab.rs:92-159). Values are seeded from local AdvancedUiState defaults (state_extras.rs:346-374), not from the device, and writes send control IDs that exist in no driver, so they are rejected per-device instead of never being offered.

Compounding causes:

- No capability model to gate on. DeviceSpec (crates/openmouse-protocol/src/spec.rs:14-30) and DeviceReadout (types.rs:91-100) have no capabilities/features/supports field. "Capabilities" are only implicit: whichever ControlSpecs the driver pushed. The R1 TOML (devices/attack_shark_r1.toml:1-13) declares only DPI range/stages, polling rates, battery, write_verified. ProtocolFamily (spec.rs:3-11) has no ASUS variant; the only supports_* in the protocol crate is a private compx readback check (engines/compx.rs:477-482).
- No disabled-tab affordance. underline_tabs (view/mod.rs:136-173) hardcodes focusable(true) (:150) and on_press_tx on every label (:169); its signature has no enabled/disabled parameter. Grep for focusable(false) in openmouse-ui/src: no matches.
- The v1 gate was dropped in the port. In v1 the card rendered only when status.ui.surfaceCalibration === true (openmouse/src/features/devices/OverviewPage.tsx:470-471) and Start called a real calibrateSurface() (cards/AsusCards.tsx:358-369). V2 docs themselves list it under "Missing — requires protocol driver support" (docs/original-app-pages/05-device-advanced-and-diagnostics-tab.md:402). The placeholder was ported without its gate and without its action.
- A test enshrines the bug. tests/parity_pages.rs:254-262 asserts the surface canvas is presented and the Capture Diff modal opens (on the mock Logitech runtime, no capability setup). Any gating fix must update this test's assumptions.

## 3. Settings audit for the Attack Shark R1 (compx)

Ground truth — the 8 real controls (engines/compx.rs:898-947, verified path :1056-1064): dpi stages (Sensor), polling_rate (Sensor, if polled), angle_snap (Sensor, if verified), ripple_control (Sensor, if verified), debounce (Buttons, if power read), sleep_seconds (Advanced, if power read), x.shark.deep_sleep (Advanced, if power read), firmware info (Sensor, if version read). Spec: DPI 50–22000 step 50, max 6 stages, polling 125/250/500/1000 (attack_shark_r1.toml:6-13). Hardware reports are DPI/power/polling/version/query only — docs/hardware-quirks.md:12-18,27-30; there is no calibration, lighting, macro, LOD, or motion-sync report for 1d57:fa60. CompX write whitelist: dpi, dpi_active, dpi_stage.*, angle_snap, ripple_control, debounce, x.shark.deep_sleep, sleep_seconds, polling_rate; everything else returns Unsupported (compx.rs:1414-1423,1523-1579). Every UI write funnels through EngineCmd::Write (state.rs:525-535), so dangerous items below surface as failed writes, not silent no-ops.

Legend: OK = correctly gated and backed. DANGEROUS = enabled, sends a write compx rejects. FAKE = enabled-looking but local-only (no write; may present invented state/data). HIDDEN-SUPPORTED = driver supports it, UI never shows it (inverse bug).

### 3.1 Tabs

- Tab assembly device.rs:161-176: extras Overview/Macros/Lighting/Advanced/Diagnostics appended to ro.tabs for every mouse, no capability check. Always clickable via underline_tabs (mod.rs:136-173, focusable(true) :150, on_press_tx :169); actions built for every tab (device.rs:193-200). No disabled state exists.
- Content dispatch device.rs:206-256 is by string match; only the fallback branch (:252-254) actually filters by c.tab == tab.
- Keyboard [/] cycling iterates ro.tabs only (state.rs:518-524), i.e. a different list from the rendered bar — cycling and clicking disagree today.

### 3.2 Per-control findings

Supported and correctly shown (OK):
- DPI stages curve/pills/nudge (dpi_curve.rs:170-296): rendered only with has_dpi_stages (device.rs:202-205,230), real compx writes.
- Polling rate, angle snapping, debounce, sleep timeout (seconds): spec-filtered quick-controls (bento.rs:115-122, control.rs:72-132), real writes, correct ranges from spec.
- X/Y-split toggle: correctly hidden (dpi_curve.rs:327-339) — but note the toggle itself is local-only even where shown.
- Polling impact callout: correctly hidden at 1000 Hz (perf_extras.rs:102-121).
- Supported button zones on the mouse map: correctly filtered by zone_present (mouse_map.rs:172-179,226-230,268-351). For R1 only the DPI zone exists; button.0–4 specs are absent for compx.
- Firmware Flash button: correctly disabled on all real hardware (overlays_tools.rs:65-76, .disabled(!is_mock ...)) — the one capability-style disabled precedent.

Enabled but unsupported and write-rejecting (DANGEROUS) — clicking these on the R1 produces an error instead of a setting:
- Advanced tab, all five accordions (advanced_cards.rs): dongle_led (:111-115), motion_sync (:138-142), competitive_mode (:153-157), long_range (:158-162), multiclick_filter (:181-184), egg_spdt (:195-204), left_handed (:206-210), reverse_scroll (:211-215), tmr_actuation (:226-229), egg_8k_divider (:243-262, gated only by the global show_experimental app setting, and R1 maxes at 1000 Hz). No driver implements any of these IDs (UI-only grep hits in protocol crate).
- Advanced debounce slider (:177-180): enabled, range 0–20 ms, but compx requires even 4–50 ms (compx.rs:359-376) — most slider values are rejected. Wrong range where the feature is real.
- Angle tuning dial −30°…+30° (perf_extras.rs:123-203, sends angle_tuning) and DPI stage colors (perf_extras.rs:12-100, sends dpi_color.*): appended unconditionally to the Sensor tab (device.rs:242-243), no readout parameter, no driver implements them. Stage colors also clamp count to 1–5 while R1 has 6 stages.
- Macros "Write to Device" (macro_lighting.rs:88-99, sends macro_slot): no driver implements macro_slot. Macros editing itself is local-only until that write.
- Lighting/RGB zone/effect/brightness/speed/idle-dim/color (macro_lighting.rs:166-227, sends led_effect :173, led_brightness :179, led_speed :185, led_idle_dim :191, led_color :205): no driver implements any led_* ID.
- Command Picker + Shortcut Recorder atop the Buttons tab (device.rs:219-229; overlays_tools.rs:17,329-346): always enabled, defaults target to button.0 even when absent; compx rejects button.* writes. Includes a "Sniper DPI" entry the R1 cannot store.
- Overview "Reset" Buttons scope (state.rs:1079-1097,1079-1090): sends button.0/1/2; rejected on compx. (Sensor scope is fine.)
- Overview quick-jump buttons (overview_bento.rs:89-111): always render all six destinations and set active_tab directly — a second door into every dangerous tab above, bypassing even the tab bar.

Enabled-looking but fake/local-only (FAKE) — no hardware effect, but presented as real:
- ASUS Surface Calibration (diagnostics_tab.rs:92-159): the screenshot bug. Local counter only, fake "Calibrated & Verified", unconditional infinity canvas. Harmless to hardware, maximally confusing.
- Superstrike slider + "Launch HITS Test" (perf_extras.rs:205-238): local state only; HITS modal shows hardcoded fake samples [0.2, 0.9, 1.8, 0.4, 2.3, 0.6]. Invented measurements.
- SmartShift/MX scroll card (perf_extras.rs:240-263): mutates local state only, no write.
- HID++ Capture Sector Diff (diagnostics_tab.rs:72-88; modal overlays_tools.rs:162-189 "Logitech HID++ Sector Diff"): on compx it byte-diffs the generic values JSON against itself. No HID++ transaction exists. Wrong-protocol branding.
- Firmware "Check Firmware" (overview_bento.rs:194-207): always enabled, hardcoded target_version 2.4.1, local-only check. (Flash itself is correctly disabled, above.)
- Fabricated readouts: "RF Signal: 4/4" badge for every device (advanced_cards.rs:88); Overview LOD shown as 1.0 mm via unwrap_or(1.0) when no lift_off value exists (overview_bento.rs:82,141) — R1 has no LOD spec; "Onboard Profile #1" and "USB Full-Speed" badges unconditional (overview_bento.rs:155,187).

Correctly hidden/inert today (keep/beautify, do not regress):
- Mouse-map "Unsupported buttons (n)" collapsed disclosure (mouse_map.rs:353-380, rows 232-249): visible as a collapsed count, text-only "Unsupported" when expanded, no send_write. This is the closest existing match to your "keep it, make it non-clickable" preference.
- Battery row/history conditionals (bento.rs:83-111; overview_bento.rs:265-273) — correct for wired vs battery devices.

Supported by the driver but invisible (inverse bugs found by the audit — gating work should fix these too, or the "honest" UI will still lie by omission):
- ripple_control: spec toggle exists (compx.rs:916) but the QUICK list contains "ripple" (bento.rs:116), which never matches — hidden in Sensor, reachable only via the broken Advanced page.
- x.shark.deep_sleep: real spec (compx.rs:927-938), not in QUICK, and Advanced sends the wrong ID (deep_sleep) — never reachable as its real self.
- firmware Info spec and the 6th DPI stage color: no rendering path / clamped out.
- Advanced-page ID drift where features are real: angle_snapping vs angle_snap, sleep_timeout (minutes) vs sleep_seconds, deep_sleep vs x.shark.deep_sleep, debounce 0–20 vs even 4–50. These prove the hardcoded pages were never wired to ro.controls.

### 3.3 Diagnostics panel specifics

- "Device Details & Protocol Matrix" (diagnostics_tab.rs:17-90, title :26) is not a matrix and not static: 11 rows computed from the readout (:10-15,31-41). Content is accurate for compx. Caveats: Transport is a battery-presence heuristic (Wireless iff battery_pct.is_some(), :11) ignoring ro.is_wireless; "Active Tabs" prints ro.tabs (:38), not the augmented bar; "Copy Diagnostics JSON" copies values only (:50-61), not controls/tabs/metadata. Verification row is honest: values_verified from 0xA0 read-back (compx.rs:897,1056-1064).
- Packet Inspector + "Live HID Reads & Packet Trace" are dead in-app for every device: the UI never sends RpcRequest::Sniff (client.rs:318-319 sends only Hello+Subscribe; Hub::sniff delivers only to sniff_clients, daemon main.rs:82-94,469-475), and EngineEvent::PacketDiff (core engine.rs:172) has no emitter anywhere in crates/ — only forwarding plumbing (daemon main.rs:664-675,732-743; ui state.rs:1223-1231). The daemon wire tap itself is protocol-agnostic and works for compx via omctl sniff, but the in-app labels promise a live feed that cannot arrive ("No HID packet traces captured yet", diagnostics_tab.rs:162-171; inspector empty state overlays.rs:205-210, also not filtered to the selected device).
- Raw Device Snapshot (JSON) (diagnostics_tab.rs:173-218): values-derived, protocol-agnostic, fine.
- Prior notes: UI-AUDIT.md and NOTES.md contain no entry flagging this panel, the ASUS/HID++ elements, or tab visibility (NOTES.md:141-142 does record the mouse-map unsupported-buttons precedent). docs/hardware-quirks.md has no diagnostics/calibration entries.

## 4. Severity summary

- Confusing/misleading (the reported bug): ASUS calibration card + infinity canvas, HID++ button on compx, fake "Calibrated & Verified", fake HITS measurements, fabricated RF/LOD/profile badges, "Active Tabs" understating the bar, dead "Live" inspector.
- Broken-on-click (enabled controls that error): most of Advanced, angle dial, DPI colors, macro write, all lighting sends, command picker/recorder, Buttons-scope reset. These waste user trust and support time; none write garbage to hardware (drivers reject unknown IDs, and compx pacing/whitelist protects the device), so hardware risk is low — the risk is UX integrity.
- Missing-but-supported: ripple_control hidden by ID typo, deep_sleep mis-wired, firmware info unrendered. A capability-honest UI must surface these, not just hide the fakes.

No safety-critical issue found: clicked unsupported writes are rejected by driver whitelists (Unsupported errors), and the calibration button performs no I/O at all. This is a correctness/honesty defect, not a hardware-safety defect. (Per workspace rules, any eventual fix touching HID writes still needs the >=1000 ms CompX pacing invariant and live gates respected — out of scope here since nothing was changed.)

## 5. Assessment of your proposed direction

Proposal: show features available for the connected mouse; keep the tab where unsupported but non-clickable and disabled.

Verdict: correct direction, small missing primitive.

- Precedents for disabled affordances exist for buttons: Button.disabled(bool) used at lab_verification.rs:27-31, lab_calibrator.rs:92, settings_updates.rs:166,174, overlays_tools.rs:67; Switch takes a disabled param (settings.rs:54-80); danger_button (view/mod.rs:83-112) omits on_press when disabled, uses State::Disabled, opacity 0.45, focusable(!disabled) — the natural template for a disabled tab.
- But no disabled tab exists: underline_tabs (mod.rs:136-173) always sets focusable(true) (:150) and on_press_tx (:169), with no enabled parameter in the signature (:136-142) or TabAction (mod.rs:42-43). "Visible-but-disabled by capability" therefore does not exist anywhere today; the only capability-based visible-but-inert pattern is the mouse-map unsupported-buttons disclosure.
- Tabs alone are not enough. If only the tab bar dims, users still reach dangerous/marked-fake controls via Overview quick-jumps (overview_bento.rs:89-111), the always-appended Sensor extras (device.rs:242-244: DPI colors, angle dial, Superstrike/MX), the Buttons-tab picker (device.rs:219-229), and page bodies that ignore the readout. Each page body needs its own gate (or the tab-disable must also disable its content route — decide explicitly).
- Source of truth decision needed before implementation: (a) gate on control presence in ro.controls/ro.tabs (already crosses IPC in RpcEvent::Snapshot, core rpc.rs:69-73; UI already receives full DeviceReadout via state.rs selected_readout) — no protocol change, matches Architecture A; or (b) add an explicit capability field to DeviceReadout/DeviceSpec — cleaner long-term for features not representable as controls (surface calibration, HID++ capture), but touches protocol + IPC + summaries (DeviceSummary::from_readout, rpc.rs:34-57, currently drops controls/tabs). The audit recommends (a) now, with (b) only if calibration-style features need a non-control signal. Note transient risk for (a): during connect_fast/enrich_step the readout carries fewer controls (compx.rs:1099-1107,1134-1173), so gates must not flicker tabs disabled during the enrich window — gate on verified/stable readout or tolerate absence pre-enrichment.
- Preserve headless keys (workspace invariant; do not rename): om/device/tabs + tab_{i} (device.rs:200, mod.rs:147), om/device/tab/{tab} (device.rs:246), om/diag/* rows and om/diag/surface_cal{,_btn,/canvas} (diagnostics_tab.rs:105,136,155), om/adv_tab, om/macros_tab, om/lighting_tab, om/overview/quick_jump/{tab}, om/kb/subtabs. Harness: crates/openmouse-ui/tests/headless_ui.rs.

## 6. Acceptance criteria for the eventual fix (proposed, not done)

For an Attack Shark R1 (and equivalently, any compx device) connected and verified:
1. Tab bar shows Sensors/Buttons/Advanced enabled; Overview/Macros/Lighting/Diagnostics either absent or present-but-disabled per the decided UX — and "Active Tabs" in Diagnostics matches what the bar renders (including disabled state annotation).
2. No enabled control exists whose ID the connected driver will reject. Advanced shows only sections backed by ro.controls (for R1: real debounce with even 4–50 range, real sleep_seconds, real x.shark.deep_sleep); motion sync/TMR/EGG/8K/left-handed/reverse-scroll sections are absent or disabled.
3. The ASUS surface-calibration card does not render enabled on compx (absent, or the whole Diagnostics tab disabled). It may only render enabled for a device/driver that emits a real calibration control — none exists in v2 today, so default state is off everywhere.
4. "HID++ Capture Sector Diff" is absent/disabled on non-Logitech drivers (or retitled to a generic values-diff). Packet Inspector/Live Reads either work in-app (UI sends Sniff) or are relabelled to point at omctl sniff.
5. Lighting and Macros tabs/writes are absent/disabled unless the driver emits led_*/macro_slot specs; Command Picker/Recorder disabled when no button.* spec exists; Buttons-scope reset does not send button.* to compx.
6. Inverse bugs fixed in the same pass: ripple_control visible in Sensor, deep_sleep reachable under its real ID, firmware info rendered somewhere sensible, DPI stage colors count matches spec.max_stages (6 for R1) where shown.
7. No fabricated values: no hardcoded RF 4/4, no 1.0 mm LOD fallback, no fake HITS samples, no hardcoded firmware target version presented as a check result.
8. Tests: parity_pages.rs expectations updated (no unconditional surface canvas / capture-diff on mock compx), plus a compx-fixture UI test asserting disabled tabs are presented but not activatable, and [/] cycling skips disabled tabs (state.rs cycle_tab must share the same list as the bar).
9. Negative states retested per workspace rules: asleep, disconnected (connected: false), write-only/unverified readout (fewer controls), and enriching transient — tabs must not enable unsupported writes in any of them.

## 7. Proposed fix plan (NOT implemented — for review)

Phase 1 — tab primitive. view/mod.rs underline_tabs + TabAction: add per-tab enabled flag; disabled renders muted/non-focusable with no press action (template: danger_button mod.rs:83-112). view/device.rs:161-201: compute tab list with enabled flags from ro.tabs/ro.controls instead of unconditional extras; keep tab_{i} keys. state.rs cycle_tab (:518-524) and ro.tabs.first() defaults (:334,355,513,670): skip disabled. overview_bento.rs quick-jumps (:89-111): share the same enabled computation.

Phase 2 — page-body gates. advanced_cards.rs: gate each sw_row/sl_row on ro.control(id); fix ID/unit/range drift (angle_snap, sleep_seconds, x.shark.deep_sleep, debounce even 4–50; compx.rs:359-376,898-947). macro_lighting.rs: gate macro write and led_* sends on spec presence (macros_view/lighting_view must stop discarding _ro). perf_extras.rs: gate dpi_stage_colors_card, angle_dial_card, superstrike_and_mx_cards on specs or remove per-device. diagnostics_tab.rs: gate surface card (:92-159,230) and HID++ button (:72-88) on driver/capability; fix Transport to use ro.is_wireless (:11) and Active Tabs to reflect rendered bar (:38); decide Packet Inspector fate (client.rs send Sniff vs relabel). mouse_map/Buttons header (device.rs:219-229) and overlays_tools picker (:329-346): disable when no button.* spec. bento.rs QUICK (:116): ripple -> ripple_control; surface x.shark.deep_sleep + firmware.

Phase 3 — tests. parity_pages.rs:254-262 and headless_ui.rs: update/add compx-fixture cases (disabled-but-present tabs, no surface canvas, no HID++ on compx), keep mock-Logitech cases for HID++ where legitimately gated on Logitech.

Optional Phase 4 — explicit capability field on DeviceReadout (types.rs:91-100) / DeviceSpec (spec.rs:14-30) if control-presence proves insufficient (e.g. a future real ASUS driver). Not required for the R1 fix.

Files this would touch (names only): crates/openmouse-ui/src/view/mod.rs, device.rs, diagnostics_tab.rs, advanced_cards.rs, macro_lighting.rs, perf_extras.rs, overview_bento.rs, bento.rs, mouse_map.rs, overlays_tools.rs; crates/openmouse-ui/src/state.rs, state_extras.rs (only if surface_cal_step is removed/retained), client.rs (only for Sniff liveness); crates/openmouse-ui/tests/parity_pages.rs, headless_ui.rs. Protocol/daemon changes: none needed for control-presence gating (readout already crosses IPC); daemon/client.rs only if fixing live sniff.

## 8. Open questions for the owner

1. UX: unsupported tabs absent, or present-but-disabled (your stated preference)? Per-tab or per-section granularity inside Advanced (recommended: per-section, since Advanced is partially real for R1)?
2. Diagnostics tab itself: it is mostly legitimate (details, raw JSON) — keep it enabled for R1 and only gate its foreign cards, rather than disabling the whole tab? (Audit recommendation: keep tab, gate cards.)
3. Fake-local features (Superstrike/HITS, SmartShift, angle dial, DPI colors): hide per-device, or keep as clearly-labelled local previews? HITS fake samples should go either way.
4. Packet Inspector: wire the UI Sniff subscription (client.rs + daemon Hub) or relabel to omctl sniff only?
5. Mock device: should OPENMOUSE_MOCK keep showing all tabs as enabled demo chrome? (Workspace invariant: mock UI test mode is the one non-single-owner exception — keep changes intentional there.)

## Appendix A — fleet evidence map

- UI tabs/routing: view/device.rs:161-256; view/mod.rs:136-173; state.rs:139,334,355,513,518-524,670; keys om/device/tabs/tab_{i}.
- Capability model: protocol spec.rs:3-30,227-240; types.rs:45-50,65-68,91-117; devices/attack_shark_r1.toml:1-13; engines/compx.rs:477-482,872-949,984-1028,1056-1064,1099-1173; core rpc.rs:34-73, engine.rs:28-98; docs/hardware-quirks.md:12-30.
- ASUS calibration: diagnostics_tab.rs:92-159,225-231; state_extras.rs:341,369; core write_safety.rs:35-41 (only other calibrat hit); v1 contrast openmouse/src/features/devices/OverviewPage.tsx:470-471, cards/AsusCards.tsx:306-369, device/controller.ts:6855-6869.
- Settings gating: bento.rs:83-122; control.rs:50-249; dpi_curve.rs:170-339; perf_extras.rs:12-263; advanced_cards.rs:78-270; macro_lighting.rs:9-227; mouse_map.rs:172-380; overview_bento.rs:63-273; overlays_tools.rs:8-38,65-76,162-218,329-346; state.rs:525-535,1079-1097; compx.rs:359-376,1414-1423,1523-1579.
- Diagnostics/sniff: diagnostics_tab.rs:9-242; overlays.rs:200-218; client.rs:164-166,318-319; state.rs:1223-1231; daemon main.rs:82-94,444-475,664-675,732-743; core engine.rs:124-172, rpc.rs:82.

## Appendix B — what was NOT done

No source files were modified by this investigation (this report file is the only new file). No cargo build/test/clippy was run (read-only mandate + user instruction "dont start to fix shit"). No live hardware verification: "rejected on compx" claims rest on driver whitelist code (compx.rs:1414-1423,1523-1579) and UI-only grep for the invented IDs across crates/, not on clicking through a physical R1. Legacy openmouse/ (v1) was consulted only for the calibration-gate contrast. If a driver outside crates/ implements any audited ID, the DANGEROUS classification for that row would need revisiting.
