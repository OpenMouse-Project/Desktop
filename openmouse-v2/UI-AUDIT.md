# OpenMouse v2 — UI Ground-Truth Audit (`crates/openmouse-ui/`)

Read-only visual & structural audit. No source code was modified for this pass.
Date: 2026-12-06. Captures: `/tmp/openmouse-ui-audit/` (14 PNGs + 14 `--tree` JSONs).
Reviewer note: you can understand the whole UI from this document alone. Every claim below is
either visible in a named PNG, present with a rect/fill in that PNG's `.json` tree, or cited as
`file:line`.

---

## 0. How this was captured (repro)

Binary: `openmouse-v2/target/debug/openmouse-ui` (Rune framework, not GPUI). Headless flags are
Rune tooling flags (`--help`): `--snap`, `--tree`, `--scene`, `--script`, `--scale`, `--theme`,
`--settle`, `--at`.

Environment used for every shot (isolated so your live settings/Omarchy theme do **not** leak in):

```
mkdir -p /tmp/openmouse-ui-audit/{home/.config,home/.local/state,xdg,scripts}
HOME=/tmp/openmouse-ui-audit/home \
XDG_CONFIG_HOME=/tmp/openmouse-ui-audit/home/.config \
XDG_STATE_HOME=/tmp/openmouse-ui-audit/home/.local/state \
XDG_RUNTIME_DIR=/tmp/openmouse-ui-audit/xdg \
OPENMOUSE_MOCK='slx,kb!' \
./openmouse-v2/target/debug/openmouse-ui \
  --snap /tmp/openmouse-ui-audit/NN-name.png --tree /tmp/openmouse-ui-audit/NN-name.json \
  --scale 2 --settle --at 1.0 [--theme dark|light] [--scene NAME] [--script FILE]
```

1840×1240 px PNGs (920×620pt @2×). Mock devices: `slx` = Logitech G Pro X Superlight
(`046d:c547`, 82%, DPI stages, polling choice, `button.0` choice, battery Info) and
`kb` = VIA Keyboard (`feed:0001`, wired), `crates/openmouse-protocol/src/mock.rs:43-86`.

Gotchas found while capturing (all audit-relevant):

- **The single-instance guard eats headless runs silently.** `main.rs` calls `acquire()` before
  `rune::run_windows`, so with a live instance (stale `$XDG_RUNTIME_DIR/openmouse/instance.lock`)
  `--snap` exits 0 and writes nothing. A fresh `XDG_RUNTIME_DIR` is mandatory. `lib.rs:16-72`
  scenes list is the only map from requested screen → capture state.
- **Requested names ≠ app names.** There is no "Performance" tab and no "Power / Info" tab.
  Device tabs are `Sensor | Buttons | Device` (mock control tabs, `mock.rs:47-56`). Capture 01 is
  the Sensor tab; capture 04 is the Device tab (one Info row: battery).
- **Capture 12 is two files.** A single PNG cannot show the confirm dialog and the command
  palette without one occluding the other, so `12-overlays.png` = Confirm write and
  `12b-overlays-palette.png` = Ctrl+K palette (scene `palette`).
- **Capture 13** uses `OPENMOUSE_MOCK='bogus!'` — empty token list + `!` suppresses real HID
  (`mock.rs:12-25`), giving a true zero-device state.
- **Capture 08 (USB) is real data**, not mock: `fill_lab_samples` scans Linux sysfs even under
  mock (`state.rs`, `usb_topology::scan()`), so controller names/buses are this machine's.
- Scenes used: `mouse-map` (03), `omarchy-light` (02), `lab` (05), `lab-usb` (08), `locked` +
  scripted key `2` (09), `settings` (10), `staged` (11), `confirm` (12), `palette` (12b).
  Scripted taps (in `/tmp/openmouse-ui-audit/scripts/`): `segment2` → Device tab (04),
  `segment1`/`segment2` → Lab Switches/DPI Cal (06/07).

---

## 1. Global visual system (ground truth)

### 1.1 Window, font, material

| Fact | Value | Source |
|---|---|---|
| Window size | **920×620 pt** (1840×1240 px @2×) | `lib.rs:73` `AppSpec::new("OpenMouse", (920.0, 620.0), …)` |
| Min size | **760×500 pt** | `lib.rs:15` |
| Font smoothing | **Windfoil**, set explicitly; nothing else on the WindowSpec | `main.rs:253-255` |
| Font family everywhere | **Inter** (from `--tree` `textStyle.family` on every text node; never set by openmouse code — it is the Rune/kit default) | all `.json` trees |
| `system_material` / native blur | **Not used anywhere.** Zero hits for `system_material` in `crates/openmouse-ui/src/`. No native window material is requested in `main.rs`. | grep |
| Blur setting (Settings → Blur, default 20) | Only effect: `kit.metrics.popup_backdrop = PopupBackdrop::frosted(16.0, 0.82)` when `blur > 0` (`theme.rs:40-42`). The slider *value* is otherwise ignored (20 and 80 render identically). | `theme.rs:40-42`, `settings.rs:84-86` |
| Dialog backdrop blur | **None in practice.** In `12-overlays.json` the scrim is `#0000004d` (black @30%) with `backdropBlur: 0.0`; every element in every tree has `backdropBlur 0.0 / blur 0.0`. The frosted backdrop token feeds popovers/menus in rune-kit; the Dialog scrim does not consume it. | `12-overlays.json` |
| Opacity setting (40–100, default 100) | **Dead control.** Nothing in `theme.rs`/`app.rs`/`main.rs` reads `settings.opacity` or `settings.vibrancy`. The Settings sliders mutate+save a number that changes no pixels. | grep: zero readers |
| Compact density (default on) | Only effect: `disclosure_header_height = 26` (`theme.rs:43-45`). | `theme.rs:43-45` |

### 1.2 Color system — and the bug that washes everything out

`build_kit` (`theme.rs:23-46`) picks a 3-color seed (bg/fg/accent):

1. If `settings.sync_omarchy_theme` (default **true**) and an Omarchy seed was loaded from
   `$XDG_STATE_HOME/omarchy/current/theme` or `$XDG_CONFIG_HOME/omarchy/current/theme`
   (`openmouse-platform/src/omarchy.rs:129-148`, watcher thread in `main.rs`), use it.
2. Else fall back by `system_dark`: Catppuccin Mocha dark / Latte light
   (`theme.rs:4-7`): Mocha bg `#1e1e2e` fg `#cdd6f4` accent `#89b4fa`;
   Latte bg `#eff1f5` fg `#4c4f69` accent `#1e66f5`.

It then calls `Kit::from_palette(PaletteSeed{bg,fg,accent})` (rune-kit
`tokens/palette.rs:110-111`), which derives the full semantic palette:

- `page / bg_base / bg_deep = seed bg` (flat — sidebar, page and deep are the *same* color);
- `layer_01..04` = seed bg lifted in OKLab L by +0.04/+0.07/+0.10/+0.13 (dark) or
  −0.02/−0.045/−0.065/−0.10 (light); dark floor L≥0.145;
- `text_base = seed fg`; `text_muted/faint` = OKLab mixes toward fg with 4.5:1 / 3:1 contrast
  floors against bg; borders/hover/press = fg at 8–20% alpha solved over bg;
- `bg_accent = seed accent` verbatim; focus ring = fixed neutral blue
  `oklch(0.70, 0.15, 264°)` dark / `oklch(0.58, …)` light (`PaletteFocus::Blue`, `palette.rs:145`);
- success/warning/danger/info keep neutral-theme hues (danger ≈ `oklch(0.75,0.15,25°)`), surfaces
  = 12% OKLab mix of state fg into page.

**The derivation never survives contact with `theme.rs:10-17`:**

```rust
fn color(c: [u8; 3]) -> Color {
    Color { r: c[0] as f32 / 255.0, g: c[1] as f32 / 255.0, b: c[2] as f32 / 255.0, a: 1.0 }
}
```

Rune `Color` channels are **linear-light**; this feeds raw sRGB bytes as if linear. The renderer
then encodes back to sRGB, gamma-lifting every seed color. Worked examples (verified against
tree fills):

- Mocha bg `#1e1e2e` → rendered page `#606076` (the flat grey-mauve filling 88% of `01-*.png`).
- Mocha fg `#cdd6f4` → rendered text `#e8ecfa`. Mocha accent `#89b4fa` → `#c2dbfd`.
- Latte fg `#4c4f69` → rendered text `#9497ac` (all 41 text nodes in `02-*.json`).
- Latte accent `#1e66f5` → `#60aafb`.

Contrast consequences (WCAG ratio, rendered vs intended):

| Pair | Intended | Rendered dark (01) | Rendered light (02) |
|---|---|---|---|
| text_base on page | 11.34:1 (Mocha) / 7.06:1 (Latte) | **5.19:1** | **2.74:1** |
| text_muted on page | ≥4.5:1 by construction | **3.01:1** | — |
| text_base on button fill | — | 4.34:1 | **2.56:1** |
| accent on page | — | 4.33:1 | **2.31:1** |

Light theme body text at 2.74:1 fails WCAG AA (4.5:1) by a wide margin; in `02-device-perf-light.png`
it genuinely looks washed-out lavender-grey on near-white. Dark muted text (sidebar subtitles,
captions) at 3.01:1 fails AA for normal text. This one 8-line function is responsible for the
entire "cheap grey soup" look of every dark capture and the unreadable light capture.

Rendered token values actually in the trees (dark fallback / light scene):

| Token (tree fill/color) | Dark rendered | Light rendered |
|---|---|---|
| page (`shell`, `main-pane`) | `#606076` | `#f8f9fb` |
| button/tabs track | `#6c6c82` | `#eef1ff` (buttons) / `#e5e8ff` |
| selected sidebar row | `#e8ecfa1a` (fg @10%) | `#9497ac14` |
| text_base | `#e8ecfa` | `#9497ac` |
| text_muted (subtitles) | `#b4b4cc` / `#dbdbf4` | `#9497ac` (same as base — light loses the muted step entirely in practice) |
| accent (canvas stroke, active node) | `#c2dbfd` | `#60aafb` |
| dialog surface | `#74748b` | — |
| scrim | `#0000004d` | — |
| danger fg (buttons/badges) | `#ff847d`-ish pink text | — |

Hardcoded colors in openmouse-ui itself: **none** beyond the seed conversion above and two alpha
uses of `bg_accent` in `mouse_map.rs:24,37-39` (0.22 fill, 0.35 selected zone, 0.0 otherwise).
Everything else is kit tokens — which is good design undermined by the conversion bug.

Elevation: there is effectively **one flat surface**. Page = sidebar = main pane fill; the only
separation is (a) the 1px-ish border ring around the main pane, (b) button fills one OKLab step
up, (c) shadows on buttons/dialogs (kit elevation: button drop 1/1.5, overlay drop 8/16, ring =
`border_base`). `Card` is **not a surface at all** — rune-kit `containers/card.rs:48-79` builds a
2pt left accent rule + padded column, no fill, no border, no shadow (radius.md is set but paints
nothing). Every "card" in this app (Settings sections, USB controllers, Number/Info controls,
override banner, device Info) therefore renders as a stray vertical bar with text beside it.
See PNGs 04, 08, 10.

### 1.3 Typography (complete inventory, from `--tree` textStyle on every node)

Inter throughout. Openmouse code never sets a font size — plain `text()` is Rune's default
13/400 lh16.25, and all other sizes come from rune-kit component styles (`tokens/neutral.rs:111-128`,
since `Kit::from_palette` starts from `Kit::neutral` and only replaces colors):

| Size/weight/leading | Token | Used for (examples) |
|---|---|---|
| 11/400 lh12 | `small` | sidebar detail (`82%`, `Wired`) |
| 11/400 lh16 | `caption()` | sidebar subtitle (`1600 DPI · 1000 Hz`), slider labels (`Opacity`, `Blur`, …) |
| 11/500 lh11-12 | `small_medium` | badges (`1000 Hz`, `82%`, `Verified`), nav keycap digits (`1,2,4,3`), slider value badges (`100`, `20`, `25`) |
| 12/500 lh18 | section header (`text_xsmall_medium`-derived) | `OPENMOUSE`, `DEVICES`, `NAVIGATION` |
| 13/400 lh13 | segmented label | `Sensor/Buttons/Device`, Lab tabs |
| 13/400 lh16.25 | Rune `text()` default | ribbon (`Manual`), device name/subtitle in header, `stage 3 of 6`, profile rows, USB rows, settings status |
| 13/400 lh20 | `ui` | nav row labels (`Devices`, `Game Profiles`, …), `2 device(s)` |
| 13/500 lh16 | sidebar row title | device names in sidebar |
| 13/500 lh20 | `ui_medium` | **Toolbar title** (device name, centered), all Button labels (`Rescan`, stage pills, `Apply Compensated DPI (1600)`) |
| 14/500 lh21 | `body_medium` | Card titles (`Appearance & Omarchy`, `Hardware`, `Remap Left click`) — **the largest text in the entire app** |

There is no display/heading scale at all. Page titles are worse than body: the `Settings`
heading (`settings.rs`, plain `text("Settings")`) and `Game Profiles` heading are 13/400 — the
same style as a caption paragraph. The device name appears at 13/500 in the toolbar *and* again
at 13/400 in the device header (`device.rs:295-310`), plus as `Page` title — triplicated,
all tiny.

### 1.4 Spacing & chrome budget (920×620, rects from `01-device-perf-dark.json`)

```
y0    ┌ sidebar titlebar 48h ──────────────┐  ← toggle icon 24×24 @ (12,12), no label/tooltip
y48   │ sidebar header 36h (OPENMOUSE)     │ toolbar 48h: centered 13/500 title, Rescan/Palette/“2 device(s)” right
y84   │ DEVICES section …                  │
      │ NAVIGATION …                       │  main-pane inset: x228 w676 (16pt right margin,…)
y96   └────────────────────────────────────┘  ribbon 28h (“Manual”) — whole row is a press target to Profiles
y130    device header 64h (name, vid:pid·driver, badges)
y204    device tabs 28h, w232 fixed (Sensor/Buttons/Device)
y242    scroll viewport 676×362  ← first actual control starts here
y604  └ bottom margin 16
```

| Chrome element | Size | Source |
|---|---|---|
| Sidebar width | **220pt** (23.9% of window width), resizable via 6pt grip @x214; default `PaneState::new(220.0)` | `state.rs:115`, tree `sidebar-pane [0,0,220,620]` |
| Sidebar titlebar | 48h; toggle button 24×24 at (12,12) | tree `sidebar-titlebar`, `sidebar-toggle` |
| Toolbar | 48h; title **centered** (rect x480 w171 in a 220→912 span — center 566 = toolbar center) | tree; `shell.rs:172-185` |
| Ribbon (context strip) | 28h, full main width, gap 6 below | `shell.rs:136-148` |
| Device header | 64h, gap 10 | `device.rs:293-310` |
| Tabs (SegmentedControl) | 28h × **232w fixed** (kit default; no `.width()` set) | `device.rs` tabs build; tree `om/device/tabs [228,204,232,28]` |
| Main pane inset | x228…904 (676w), y96…604 (508h) | tree `main-pane [228,96,676,508]` |
| Vertical chrome before first control (Device) | **242pt = 39% of window height** (titlebar 48 + toolbar-through-ribbon 48 + header 64 + tabs 28 + gaps) | tree rects |
| Content actually visible (Device Sensor) | scroll viewport **676×362**; DPI canvas 560×170 fixed inside it | tree `om/device/scroll [228,242,676,362]` |
| Settings list | fixed **600w** column (`settings.rs:193`), scroll 600×447.75; slider fields only **180w** inside 578w rows | tree `om/settings/scroll`, `om/settings/opacity-field [238,273.5,180,44]` |
| Dialogs | fixed **480×368**, centered x220 y126, radius 6 | tree `confirm_write-dialog [220,126,480,368]` |
| Staged pill | 287×44 radius 16 @ (12,564) — bottom-**left**, over the sidebar | tree `om/staged-bar/pill`; `overlays.rs:151-183` |
| Buttons (kit regular) | 24h, padding-x 12, radius 6, label 13/500 | rune-kit `ButtonMetrics::kit` |
| DPI/Lab canvases | **560×170 fixed** (`dpi_curve.rs:7-8`, `lab_polling.rs:5-6`, `lab_switches.rs:5-6`) — never responsive | |
| Mouse map | **220×320 fixed** (`mouse_map.rs:7-8`) | |

Box-in-box anatomy (every screen): `SplitView` → sidebar pane + `Page` (fills `main-pane` with
page color + ring border) → column[ ribbon, content ] → content column[ header, tabs, scroll
viewport ] → scroll content → controls, several wrapped in rule-only `Card`s. So a Number control
reads: page box ⊃ scroll ⊃ tab list ⊃ wrap ⊃ Card(rule+padding) ⊃ inner column ⊃ slider row ⊃
slider + trailing badge. Five nested containers to show one slider.

Gap rhythm: ribbon→content 6, header→tabs 10, tabs→scroll 10, tab-list control gap 14
(`device.rs:220`), settings card gap 14 / inner 10 (`settings.rs`), lab gap 10, palette items
gap 6. There is a scale — it is just applied to chrome first and content last.

---

## 2. Screen-by-screen anatomy

Common shell in every shot: flat page color; left sidebar (220) with a lone toggle icon top-left,
`OPENMOUSE` header, `DEVICES` (device rows: name 13/500, subtitle 11/400 caption, right-aligned
detail 11/400, selected row = fg@10% fill), `NAVIGATION` rows with circled digit badges
(1/2/4/3 — deliberately out of order, see §3); centered toolbar title at 13/500; right-aligned
`Rescan` + `Palette` buttons + bare `N device(s)` text. The device name is truncated in the
sidebar (`Logitech G Pro X Super…`, `textCut: true`) with no tooltip in the capture.

### 01 — `01-device-perf-dark.png` (Device → Sensor, Mocha fallback seed, dark)
Skeleton: ribbon `Manual` (28h) → header (name + `046d:c547 · logitech` muted + badges
`1000 Hz`/`82%`/`Verified`) → tabs (232w track, `Sensor` raised) → scroll[ DPI curve (560×170)
+ readout row (badge `1600 DPI`, muted `stage 3 of 6`, `X/Y split: off` button) + stage pills
(`S1 400`…`S6 22000`, `Add stage`) ] → polling Select row (`1000 Hz ⌄`, **no visible label** —
the control label `Polling rate` exists only as a11y text, `device.rs:57-70`).
PNG reality: ~55% of the scroll viewport below the polling row is empty page color. The DPI
curve is the only graphic and it has **no axis labels, no gridline values, no title** — a lone
accent polyline with 6 dots (active = accent fill, others = layer_02 grey, `dpi_curve.rs:36-76`).
Gridlines are 1pt `border_base` horizontal rules at 400/800/1600/3200/6400/12800/25600 *only if
within stage min/max* (`dpi_curve.rs:41-49`) — in the shot you see ~6 unlabeled rules floating
in space. Node drag targets are 18×18 circles (`dpi_curve.rs:109-124`) drawn *over* canvas dots
r=6/8 — two competing circles at each stage. The stage pill row and the curve say the same thing
twice; `Add stage` is a pill button among selectable pills with identical styling.
Polling as a full-width (676pt) borderless Select trigger showing only its value reads as stray
text, not a control.

### 02 — `02-device-perf-light.png` (Device → Sensor, Latte scene)
Identical layout (scene `omarchy-light`, `lib.rs:28-37`: sync on + Latte seed). This is the worst
capture in the set: 13pt text at 2.74:1, buttons `#eef1ff` on `#f8f9fb` page are nearly invisible
(2.56:1), badges are pale lavender smudges, the accent polyline is the only thing that reads
clearly. The selected tab (`Sensor`) is a white pill on a lavender track — legible by shape, not
by contrast. Sidebar selected row is `#9497ac14` — effectively invisible. Nothing here would pass
a contrast check; it looks like a faded printout.

### 03 — `03-device-buttons.png` (Device → Buttons / Mouse Map)
Skeleton: header + tabs (`Buttons` selected) → scroll[ row[ mouse-map stack (220×320 canvas +
6 absolute zone rects), side column[ `Click a button zone to remap.` muted text, Remap Card ] ]
+ below: the `button.0` Choice as Select (`Left click ⌄`) ].
PNG reality — the mouse map is broken-looking:
- The SVG body (`mouse_map.rs:21-27`) is a generic egg/U-shape (single cubic path, accent @22%
  fill, 2pt muted stroke), tip at top-center. It does not resemble the selected device (a
  Superlight) or any mouse in particular: no scroll wheel, no side-button bumps, no split lines.
- **Zones misalign with the body.** LMB zone (38,24,64×96) starts left of the outline and its
  rounded rect visibly overhangs the silhouette top-left; side zones at x22 w22 sit *outside*
  the body (body edge x42 at widest, narrower above y140) — in the PNG they are two faint
  rectangles floating in reach of nothing, left of the mouse. DPI zone (88,12,44×22) straddles
  the top outline. MMB (98,70,24×56) draws as a thin empty pill over the center. Only the selected
  zone (LMB, accent @35%) is clearly visible; unselected zones are `alpha(0.0)` fill + 1pt
  `border_base` (`mouse_map.rs:37-55`) — near-invisible outlines.
- No zone labels on the graphic itself. The remap panel (Card = left rule + `Remap Left click`
  14/500 title + 5 action buttons in two rows) floats to the right, disconnected from the zone it
  edits. The same `button.0` choice then reappears below the map as a Select — three competing
  editors for one setting.

### 04 — `04-device-power-info.png` (Device → Device tab)
Skeleton: header + tabs (`Device` selected) → scroll[ Info control = Card(rule) ⊃
`Battery: 82%` single text row (`device.rs:141-152`) ].
PNG reality: a 676×362 viewport containing one line of 13pt text and a 2pt vertical rule at its
left edge (the Card “accent”). ~95% empty. There is no battery bar, no charging state, no
threshold, no driver/firmware info beyond the header subtitle — the mock’s only Device-tab
control is the battery Info, and it renders as a sentence fragment. This is the emptiest screen
in the set after 13.

### 05 — `05-lab-polling.png` (Hardware Lab → Scope)
Skeleton: ribbon → lab tabs (232w) + `Mock Signal` badge → scroll[ canvas 560×170 + KPI badge
row (`Peak 997 Hz`, `Avg 935 Hz`, `p99 1.11 ms`, `Drops 0`) + muted caption ].
PNG reality: **tab labels truncate** — `Sc…`, `Swi…`, `DPI…`, `USB`. Four segments share the
kit’s fixed 232pt track (~58pt each); `segments_fit_labels` is off (kit default,
`neutral.rs:142`), so long labels ellipsis-cut. Same bug class will hit any localized/long tab set.
The oscilloscope (`lab_polling.rs:44-68`) auto-scales to sample min/max, so 1ms±jitter fills the
full height as a violent full-height waveform — it *looks* like a failing device when the KPIs
say 997Hz peak. No axis, no units, no threshold line at 1.00ms, 3 faint gridlines. KPI badges
are good; everything else about the chart is decoration that misleads.

### 06 — `06-lab-switches.png` (Hardware Lab → Switches)
Skeleton: tabs (`Swi…` selected) → canvas 560×170 (25 buckets, `lab_switches.rs:22-48`) + KPI
badges (`Bounces <15ms: 6`, `Recommended safe debounce: 18 ms`) + caption.
PNG reality: the histogram is two tiny red stubs (buckets <8, `<15ms` zone) at the baseline and
**one giant accent bar** at the far right — every sample ≥48ms clamps into bucket 24
(`idx = min(v/2, 24)`), so 42 of 48 mock samples pile into the last bar. No axes, no bucket
labels, no “15ms” marker line; the caption explains a red zone the chart barely draws. As a
diagnostic it reads as “one bar” — the single most misleading graphic in the app.

### 07 — `07-lab-calibrator.png` (Hardware Lab → DPI Cal)
Skeleton: tabs (`DPI…`) → title text, instruction text (muted), button row
(`Start 10 cm swipe` Contrast + `Apply Compensated DPI (1600)`), KPI badges
(`Counts 0`, `Measured 0 DPI`, `Deviation +0.0%`).
PNG reality: the instruction line **clips at the right edge** (`…against true distan—`) — plain
`text()` in a row with no wrap/width, inside a horizontal scroll-free column (`lab_calibrator.rs:58-76`).
Same clipping pattern as the USB caption in 08. The `Start` button is the big cream Contrast
variant — the most prominent element on the screen, for a destructive-ish measurement start.
Zero state (`Counts 0 / Measured 0 DPI`) is presented with the same confidence as a real result;
`Apply Compensated DPI (1600)` is enabled before any swipe. No progress, no distance guide, no
result chart — three badge chips and two buttons in a 676pt-wide void.

### 08 — `08-lab-usb.png` (Hardware Lab → USB)
Skeleton: tabs (`USB`) → title `USB Root-Hub Contention Radar` + muted paragraph (`.w(560)`,
`lab_usb.rs:38`) → per-controller `Card`(s): title `USB Host Controller 3 · bus 3` (with a faint
dash glyph where an icon would go) + one `text()` line per device
(`port  name  vid:pid  speed MB/s  tags`, `lab_usb.rs:20-30`).
PNG reality: **the paragraph clips** (`…at 4K/8K pol—`) despite the explicit 560 width — the
text is wider than its box and nothing wraps it. Device rows are proportional-font sentences
with double spaces that collapse unevenly; columns don’t align (`3-6  2.4G Wireless Device
1d57:fa60 12 MB/s mouse` vs `3-10 USB device 8087:0036 12 MB/s`). No contention badge appears
(buses 3/4 clean on this machine) so there is no “radar” anything — no hub hierarchy, no
highlighting of the mouse dongle, no visual encoding. Cards again render as a left rule + title;
the two controller groups are separated only by whitespace. It is a `lsusb` dump in a proportional
font.

### 09 — `09-profiles.png` (Game Profiles, VALORANT override locked)
Skeleton (scene `locked` + key `2`): ribbon now `● VALORANT · Focus Active · 1000 Hz` →
`Game Profiles` (13/400 heading) → `Device: Logitech G Pro X Superlight (046d:c547)` →
capture row (280×28 `Game name` TextInput + Contrast `Capture Current Device`) → profile row:
`VALORANT: dpi=1600` + Switch labelled `Auto-apply (VALORANT)` + `Release` + `Delete`
(Danger, disabled while locked) + badges `Locked`, `● Running`. Sidebar footer also shows
`● VALORANT · Locked` badge (`shell.rs:100-110`).
PNG reality: the row is a single 24pt-high line cramming 7 elements; the summary is raw
`key=value` debug text (`dpi=1600`, `profiles.rs:19-25`). The disabled `Delete` renders pink
danger text on the button fill at ~2:1 — disabled *and* alarming. The switch is the tiny
cream-on-cyan pill (Switch `.flat()` on accel fill) with its label to the left, taking 171pt.
Override state is communicated four times (ribbon, sidebar footer, `Locked` badge, disabled
Delete) and the actual consequence — hardware edits locked (banner in Device view,
`device.rs:230-262`) — is not visible on this screen at all. Below the one profile: 400pt of
empty pane. `Capture Current Device` (Contrast, cream) outweighs everything else on the page.

### 10 — `10-settings.png` (Settings)
Skeleton: `Settings` 13/400 heading → scroll[ 600w column of 4 rule-only Cards, gap 14:
Appearance & Omarchy (Sync switch, status text, Compact switch, Opacity slider, Blur slider),
Hardware (Low-battery slider, Battery-adaptive polling switch, Battery-saver-below slider),
System (partially below fold: Launch at login, Conflict alerts, Apply instantly, Focus-aware),
Updates & Diagnostics (below fold) ] + toasts appended *inside* the scroll list.
PNG reality: the Cards are left rules with 14/500 titles and a dash glyph; no boxes anywhere.
Slider rows are structurally broken: the slider field is **180pt wide** in a 578pt row and its
value badge `ride_trailing()`s to the far right edge — label at left, 180pt track, then ~380pt
of void, badge. In the PNG the `100`/`20`/`25` chips float disconnected at x≈850px. Switch rows
are label-then-tiny-switch with no description text. Status line reads `Not detected — using
fallback` (isolated env) at the same 13/400 as everything else. Two of the featured controls
(Opacity, Blur) **do nothing** (§1.1). The list is fixed 600w, so at 920pt window there is a
76pt dead strip on the right even before the scroll area’s own margins. `System` title is cut
mid-glyph at the fold in the capture — scroll position preserved exactly as-is.

### 11 — `11-staged-bar.png` (Floating staged-writes bar)
Skeleton: Device→Sensor with scene `staged` (apply_instantly=false, two staged writes pushed,
`lib.rs:60-68`) + overlay pill: `el` radius16 fill `layer_03` ⊃ row[ `2 unsaved changes`,
`Discard`, `Apply`(Contrast) ], inside a full-window absolute layer (`overlays.rs:151-183`).
PNG reality: the pill (287×44) sits at **bottom-left (12,564), overlapping the sidebar’s lower
void** — despite `justify_end().items_center()` in code, the layer root alignment left-anchors it.
It covers the sidebar footer area and the main pane’s bottom-left corner, i.e. it floats over
chrome, not over the content it belongs to. It does not name *what* changed (dpi→3200,
polling→500 are invisible), has no count of devices, no undo affordance beyond Discard-all.
Otherwise it is the cleanest overlay in the app: one pill, two buttons, readable.

### 12 — `12-overlays.png` (Confirm write dialog) + `12b-overlays-palette.png` (palette)
Confirm (scene `confirm`, `lib.rs:20-27`): dim scrim (black @30%, no blur) → 480×368 dialog,
radius 6, fill one layer up, shadow+ring. Title `Confirm write`, description (muted→base blend),
one content row `button.0 → "Right click"` (raw control_id + JSON-quoted value), footer
`Cancel` + Danger `Confirm write`. PNG reality: the dialog is **mostly empty tan box** — content
occupies the top ~35%, footer pinned bottom-right, ~180pt of void between. The Danger button is
pink *text* on the dialog fill (no filled danger surface), visually weaker than the Contrast
cream used elsewhere, and `Cancel`/Confirm are 24pt buttons floating in the void. Buttons do
not read as a pair (no primary emphasis). Focus starts on the dialog **Close (×)** button
(tree: `focused: ['close']`), not on Cancel — Enter would… close. There is no icon, no device
name, no “restore edit” action shown despite the copy promising one.
Palette (scene `palette`): same 480×368 dialog, `Command Palette` title, `Type a command…`
TextInput (**280w only**, left-aligned, `overlays.rs:111-118`), then 7 commands rendered as
**hug-content Buttons of wildly different widths** (`Device: Logitech G Pro X Superlight` long
pill vs `Go to Devices` short pill), left-aligned, no icons, no shortcut hints, no selected
state, no grouping. Focus is again on Close, **not** the input (tree `12b`: focused=`close`) —
the one field you must type into is not focused on open. No keyboard navigation affordance is
visible: no ↑↓ hints, no ↵ hint, no `Ctrl+K` hint anywhere. It looks like a settings dialog,
not a palette. Neither overlay shows the `⌘K`/`Ctrl+K` shortcut that opened it.

### 13 — `13-empty-state.png` (No devices)
`OPENMOUSE_MOCK='bogus!'`: toolbar title falls back to `OpenMouse`, count `0 device(s)`,
sidebar `DEVICES` section header with **zero rows under it**, main pane shows the single line
`Select a device.` at top-left (`device.rs:265-273`) — impossible, since there is nothing to
select — and ~500pt of empty pane. No illustration, no `Rescan` emphasis (the button is there,
unadorned), no “connect a dongle / check permissions” hint, no distinction between
“none found yet” (Connecting) and “none will come” (Failed). The ribbon still says `Manual` as
if a device were loaded. This is the thinnest empty state possible: one text node in a bordered
void.

---

## 3. Interaction & polish inventory

### 3.1 Motion — what is actually wired

Openmouse code (`crates/openmouse-ui/src/`) contains **zero** uses of `RollingText`,
`Transition`, or `clip_fade` (grep: no hits). What exists:

| Mechanism | Where | Effect |
|---|---|---|
| Kit default springs | `Kit::neutral` → Motion: control SNAPPY, overlay SNAPPY, disclosure DEFAULT (`neutral.rs:136-141`); hover = runtime default (instant enter, 0.1s ease-out exit), press = instant down / SNAPPY-POP up | Buttons/switches/selects animate state colors; dialogs/sidebar sections get kit overlay/disclosure springs. Inherited, not tuned. |
| `tx.instant()` on slider change | `device.rs:107` | Slider emissions skip animation — drags are 1:1, no smoothing lag. |
| `tx.instant()` on DPI node drag | `dpi_curve.rs:116` | Node writes fire instantly with `(-dy/90).exp2()` factor, snapped to 50. |
| `tx.color_motion(CALM)` on Omarchy theme change | `state.rs:372` (in `poll()` when `theme_changed_pending`) | Palette colors tween calmly instead of snapping on theme swap. The *only* deliberate motion choice in the app. |
| `RollingText` / number transitions / `clip_fade` | — | **Absent.** KPI badges, DPI readouts, ribbon text all hard-swap. Number changes (polling 1000→500) pop with no transition. |

Static snaps therefore *overstate* polish in one way (kit hover/press springs exist but are
untouched defaults) and understate it in another (color_motion CALM on theme change is invisible
in a still). Nothing in openmouse-ui sets `.hover_motion()`, `.press_motion()`, or any custom
`Anim`/`Curve`.

### 3.2 Keyboard & focus

All handling is one function, `app.rs:13-97` (`on_key`):

| Key | Action | Notes / quirks |
|---|---|---|
| ⌘/Ctrl+K | Toggle palette | Focus lands on dialog Close, not the input (12b tree). |
| ⌘/Ctrl+R | Rescan | — |
| ⌘/Ctrl+I or Ctrl+Tab | Toggle Packet Inspector dialog | Inspector has **no Escape handler** in `app.rs` — Escape returns `false` when only the inspector is open (relies on Dialog’s own close button/scrim). |
| Esc | Close palette → else clear confirm warning → else nothing | Priority order in code; inspector/drawers not covered. In 12 the confirm dialog’s Close button is focused, so Esc handling is app-level *and* widget-level. |
| ↑ / ↓ | Cycle device — **only if nothing is focused** (`tx.focused().is_none()`) | Once any control grabs focus, arrows silently stop cycling devices (they go to the control). No visible focus ring appears in any capture (`focusVisible: false` everywhere) so users can’t tell which mode they’re in. |
| j / k | Cycle device ±1 (when unfocused) | `k` also is… fine, but conflicts with vim habits in text fields only when unfocused. |
| 1 / 2 / 4 / 3 | Nav: Devices / Profiles / **Lab(4)** / **Settings(3)** | Matches sidebar badges `1,2,4,3` — the digits intentionally skip (Lab was added later?). Settings being `3` after Lab `4` reads as a bug to every new user. |
| [ / ] | Cycle device tabs | Same focus gate. |
| Text input focus | All single-letter shortcuts disabled while focused | Correct, but again invisible — no focus ring in captures to signal it. |

Focus visuals: kit focus ring = neutral blue (`border_focus`, §1.2) applied by components when
`focusVisible`. In all 14 trees `focusVisible` is false for every element (nothing was focused
by capture setup except dialog Close), so **the focus ring’s appearance cannot be verified from
this audit’s captures** — honest gap, noted. Dialogs do steal/show focus on Close (`focused:
['close']` in both 12 and 12b), which is the wrong first target for both dialogs.

### 3.3 Every `ControlKind` and how it renders (`device.rs:39-210`, enum `types.rs:21-31`)

| Kind | Renders as | Visible in |
|---|---|---|
| `Choice` (≤4 options, labels ≤10 chars) | `SegmentedControl` with label; pick = immediate write | (none in mock captures — DPI pills are custom buttons) |
| `Choice` (otherwise, e.g. polling 7×`N Hz`, button.0 4×long labels) | Kit `Select`, width **220** (`device.rs:62`), but as a form row it stretches full-width; collapsed trigger shows **value only, no label** | 01 polling row, 03 `Left click ⌄` |
| `Toggle` | Bare `row[label text, Switch.flat()]` — no card, no description | Profiles auto-apply (labelled externally), Settings switches (via own helper) |
| `Number` | Rule-only `Card` ⊃ `row[Slider(label+value_text), trailing Badge]`; slider fires only on `finished` | Settings sliders (180w fields — see §2.10) |
| `Stepped` | `Number` + preset `Button`s row under the slider | (not in mock captures) |
| `Info` | Rule-only `Card` ⊃ single `Label: value` text | 04 (`Battery: 82%`) |
| `Text` | `Field(label)` + `TextInput`; writes on change **and** blur (double-send) | Profiles `Game name` (280w) |
| `Button` | `Button(label)`; Danger variant iff `write_safety` warns on current value | — |
| `OpenImage` | **Identical to `Button`** — no image, no thumbnail, same code path (`device.rs:188`) | — |
| `DpiStages{stages,active,min,max,step}` | Custom `dpi_curve::view`: fixed 560×170 canvas (log-scale y, gridlines only within stage range, 2pt accent polyline, r6/r8 dots) + 18pt draggable node circles + badge/`stage N of M`/X-Y toggle row + stage pill buttons + `Add stage`. `min/max/step` from spec are **ignored** in the curve math (hardcoded 50/25600, `dpi_curve.rs:118-121`, grid 400…25600) — the editor lies about its own range if a device reports different bounds. | 01 |

---

## 4. Ruthless defect ranking (“why it looks bad”)

Ordered by impact on first impressions. Each cites `file:line` + PNG.

1. **Gamma-shifted seeds wash out the entire app.** `theme.rs:10-17` feeds sRGB bytes as linear
   light. Intended 11.3:1/7.1:1 text contrast renders at 5.2:1 dark / **2.7:1 light**; the dark
   theme is flat mauve-grey `#606076` instead of near-black `#1e1e2e`; buttons are tan/lavender
   smudges. Every capture. This is defect #1 by an enormous margin — fix the conversion
   (use `Color::from_srgb`-equivalent) and half this document’s color complaints evaporate.
2. **Light theme is effectively illegible.** Latte fg `#4c4f69` → `#9497ac` on `#f8f9fb`:
   2.74:1 body text, 2.56:1 buttons, 2.31:1 accent (`02-device-perf-light.png`). Fails WCAG AA
   everywhere, including large text. Same root cause as #1.
3. **There is no surface hierarchy.** `page = bg_base = bg_deep = layer_00`, sidebar fills
   transparent, and `Card` paints only a 2pt rule (`card.rs:48-79`). Settings sections, USB
   controllers, Info rows and the override banner all look like text with a stray vertical bar
   (`04`, `08`, `10`). The app reads as one flat sheet with buttons floating on it.
4. **39% of window height is chrome before content** (§1.4): 48 titlebar + 48 toolbar + 28
   ribbon + 64 device header + 28 tabs + gaps = first control at y242/620. The device name is
   said three times (toolbar centered, header left, Page title) in ≤13pt. Ribbon `Manual` is a
   pressable row that looks like static text.
5. **Dead settings.** Opacity and Vibrancy sliders change nothing; Blur’s value is ignored
   beyond >0 (`theme.rs:40-42`, `settings.rs:84-86`). Settings also has the worst slider rows in
   the app: 180pt fields with value badges exiled ~380pt away by `ride_trailing()` (`10`).
6. **Mouse map doesn’t align with the mouse.** Zones overhang/outside the SVG silhouette,
   unselected zones are invisible outlines, the body is a generic egg with no wheel/buttons
   (`mouse_map.rs:10-27`, `03`). The same setting is then edited again below as a Select.
7. **Lab tabs truncate to `Sc… Swi… DPI…`** — 4 segments in the kit’s fixed 232pt track
   (`05`,`06`,`07`). The primary navigation of a whole section is unreadable.
8. **Charts mislead.** Polling scope auto-scales jitter to full height (looks broken when
   healthy, `lab_polling.rs:54-65`, `05`); switch histogram dumps 88% of samples into one
   clamped edge bucket with no axes (`lab_switches.rs:28-36`, `06`); DPI curve has gridlines
   with no values and duplicate node circles (`01`); DPI editor ignores spec min/max/step
   (`dpi_curve.rs` vs `types.rs:30`).
9. **Text clips instead of wrapping.** Calibrator instructions and USB paragraph run off the
   right edge mid-word (`07`, `08`: `lab_calibrator.rs:66`, `lab_usb.rs:38` sets `.w(560)` on a
   `text()` that doesn’t wrap). Sidebar device name ellipsizes with no tooltip.
10. **Dialogs are big empty boxes with the wrong focus.** Fixed 480×368, ~180pt void, Danger =
    pink text not a filled button, focus on Close (×) for both dialogs, palette input unfocused
    and only 280w, commands as ragged hug-width buttons with no hints/selection (`12`, `12b`).
11. **Staged bar anchors to the wrong place.** Code asks for bottom-center (`overlays.rs:166-183`);
    render puts it bottom-left over the sidebar (`11`, rect [12,564,287,44]). It also doesn’t say
    what changed.
12. **Empty states are single text nodes in voids.** `13`: “Select a device.” with zero devices
    and an empty DEVICES header. `04`: one `Battery: 82%` line in a 676×362 pane. `09`: one
    profile line then 400pt of nothing.
13. **Profiles row is debug output.** `VALORANT: dpi=1600` raw `key=value` join
    (`profiles.rs:19-25`), 7 controls on one 24pt line, disabled Delete in alarming pink-on-tan
    (`09`). Override state is repeated 4× while its actual effect (locked edits) is invisible here.
14. **Keyboard model is invisible and slightly wrong.** Shortcuts depend on an invisible focus
    state (arrows/j/k/`[`/`]` die when anything is focused, `app.rs:38-57`); nav digits run
    1/2/4/3 (`app.rs:59-73`); Escape doesn’t close the inspector (`app.rs:27-37` vs `overlays.rs`
    inspector dialog); palette opens unfocused. No capture shows a focus ring — unverifiable and
    suspicious.
15. **Control rendering is inconsistent.** Choice becomes segmented *or* select *or* (for DPI)
    a custom canvas+pills, by label length/count heuristics (`device.rs:39-70`); polling Select
    hides its label; Toggle has no card while Number/Info get rule-cards; `OpenImage` is a
    Button; `Text` double-writes on change+blur. Same-kind-kindred controls look unrelated.
16. **Headless/tooling friction.** Single-instance guard silently swallows `--snap` when a
    primary exists (§0) — the exact workflow this audit needed. Scenes exist (`lib.rs:16-72`)
    but several required states (Device tab, Lab tabs 1–2, Profiles+locked) still need scripted
    taps/keys.

What is *not* broken: layout does not overlap or overflow its panes in any capture (scroll
viewports contain their content; the only clipping is text-level, defects #7/#9); button/badge/
switch kit components are clean and consistently sized (24h regular, radius 6); the staged pill
and dialog chrome (radius, ring, shadow) are presentable; keyboard coverage itself (palette,
rescan, inspector, nav digits, tab cycling) is genuinely thoughtful — it’s the invisibility of
its state that hurts.

---

## Appendix A — Capture inventory (`/tmp/openmouse-ui-audit/`)

| File | Scene / script | Theme flag | Mock |
|---|---|---|---|
| `01-device-perf-dark.png` (+`.json`) | default (Sensor tab) | `--theme dark` | `slx,kb!` |
| `02-device-perf-light.png` | `--scene omarchy-light` | `--theme light` | `slx,kb!` |
| `03-device-buttons.png` | `--scene mouse-map` | dark | `slx,kb!` |
| `04-device-power-info.png` | script tap `segment2` | dark | `slx,kb!` |
| `05-lab-polling.png` | `--scene lab` | dark | `slx,kb!` |
| `06-lab-switches.png` | `--scene lab` + tap `segment1` | dark | `slx,kb!` |
| `07-lab-calibrator.png` | `--scene lab` + tap `segment2` | dark | `slx,kb!` |
| `08-lab-usb.png` | `--scene lab-usb` | dark | `slx,kb!` (USB = real sysfs) |
| `09-profiles.png` | `--scene locked` + key `2` | dark | `slx,kb!` |
| `10-settings.png` | `--scene settings` | dark | `slx,kb!` |
| `11-staged-bar.png` | `--scene staged` | dark | `slx,kb!` |
| `12-overlays.png` | `--scene confirm` | dark | `slx,kb!` |
| `12b-overlays-palette.png` | `--scene palette` | dark | `slx,kb!` |
| `13-empty-state.png` | default | dark | `bogus!` |

All `--scale 2 --settle --at 1.0`, isolated HOME/XDG (§0). Scripts in `scripts/*.json`.

## Appendix B — Source files inspected

`crates/openmouse-ui/src/`: `main.rs`, `lib.rs`, `app.rs`, `theme.rs`, `state.rs`, `client.rs`
(bridge only), and every file in `view/`: `mod.rs`, `shell.rs`, `device.rs`, `dpi_curve.rs`,
`mouse_map.rs`, `lab.rs`, `lab_polling.rs`, `lab_switches.rs`, `lab_calibrator.rs`, `lab_usb.rs`,
`profiles.rs`, `settings.rs`, `overlays.rs`; plus `tests/headless_ui.rs` (Runtime harness and
scene expectations), `openmouse-protocol/src/mock.rs` + `types.rs` (ControlKind), and the
rune-kit sources the UI actually inherits its look from (`tokens/palette.rs`, `tokens/neutral.rs`,
`tokens/kit.rs`, `tokens/metrics.rs`, `containers/card.rs`). No source was modified.