#!/usr/bin/env python3
"""RUNE-CLASS-UI-SPEC \u00a76 verification gates.

Capture first (isolated HOME/XDG_RUNTIME_DIR, mock devices), e.g. from repo root:

  export HOME=/tmp/om-verify/home XDG_CONFIG_HOME=$HOME/.config \
    XDG_STATE_HOME=$HOME/.local/state XDG_RUNTIME_DIR=/tmp/om-verify/xdg \
    OPENMOUSE_MOCK='slx,kb!'
  BIN=./target/release/openmouse-ui
  $BIN --snap /tmp/opencode/om-verified/01-device.png --tree /tmp/opencode/om-verified/01-device.json --scale 2 --settle --at 1.0
  $BIN --snap .../03-lab.png --tree .../03-lab.json --scale 2 --settle --at 1.0 --scene lab
  ... scenes: profiles-locked, mouse-map, settings, staged, palette, confirm, omarchy-light, reduce-motion
  hover: --script hover.json ({"t":0.3,"type":"move","key":"..."}) --at 1.5

Then: python3 scripts/verify_rune_class.py [/tmp/opencode/om-verified]
Requires Pillow. Exits non-zero on any gate failure."""
import json, sys
from PIL import Image

import os
BASE = sys.argv[1] if len(sys.argv) > 1 else os.environ.get('OM_VERIFIED_DIR', '/tmp/opencode/om-verified')
fails = []
def check(name, ok, detail):
    print(f"{'PASS' if ok else 'FAIL'}  {name}: {detail}")
    if not ok: fails.append(name)

def load(n): return json.load(open(f'{BASE}/{n}.json'))

def a11y_walk(n, fn):
    def rec(node):
        fn(node)
        for c in node.get('children', []): rec(c)
    rec(n.get('accessibility', {}))

def find_key(tree, key):
    found = []
    a11y_walk(tree, lambda n: found.append(n) if n.get('key') == key else None)
    return found[0] if found else None

# ---- Gate 1: accessibility tree — zero unnamed interactive nodes + zero rune warnings
INTERACTIVE = {'button','switch','combobox', 'combo-box','slider','tab','option','textbox','checkbox'}
for name in ['01-device','02-profiles','03-lab','04-buttons','10-settings','11-staged','12-palette','12-confirm','13-light','14-reduce','16-usb-routing','17-usb-light','18-usb-reduce']:
    tree = load(name)
    bad = []
    def fn(n):
        if n.get('role') in INTERACTIVE and not (n.get('name') or '').strip():
            bad.append((n.get('role'), n.get('key')))
    a11y_walk(tree, fn)
    err = open(f'{BASE}/{name}.stderr').read()
    warn = err.count('has no name') + len(tree.get('warnings') or [])
    check(f'G1 a11y {name}', not bad and warn == 0, f'unnamed={bad} warnings={warn}')

# ---- Gate 2: hover/selection pixel diff inside element bbox >= 5%
def hover_diff(rest, hov, key):
    tree = load(rest)
    node = find_key(tree, key)
    if not node: return None, 'key not found'
    x, y, w, h = [int(v * 2) for v in node['bounds']]
    a = Image.open(f'{BASE}/{rest}.png').convert('RGB').crop((x, y, x + w, y + h))
    b = Image.open(f'{BASE}/{hov}.png').convert('RGB').crop((x, y, x + w, y + h))
    pa, pb = list(a.getdata()), list(b.getdata())
    changed = sum(1 for p, q in zip(pa, pb) if abs(p[0]-q[0]) > 8 or abs(p[1]-q[1]) > 8 or abs(p[2]-q[2]) > 8)
    return changed / max(1, len(pa)) * 100, f'bbox={node["bounds"]}'

for label, rest, hov, key in [
    ('primary button (DPI stage pill)', '01-device', 'hover-stage', 'om/dpi/stage_0'),
    ('sidebar device row', '01-device', 'hover-sidebar', 'om/sidebar/device_feed_0001'),
    ('palette row', '12-palette', 'hover-palette', 'om/palette/device_feed_0001'),
]:
    pct, detail = hover_diff(rest, hov, key)
    check(f'G2 hover {label}', pct is not None and pct >= 5.0, f'diff={pct if pct is None else round(pct,2)}% ({detail})')

# ---- Gate 3: dead canvas — content rows cover >=75% of main pane height (652pt, y24..676)
def hex_rgb(s):
    s = s.lstrip('#')
    return tuple(int(s[i:i+2], 16) for i in (0, 2, 4))

def page_bg(name):
    for e in load(name).get('elements', []):
        if e.get('key') == 'om/main' and e.get('fill') not in (None, '#00000000'):
            return hex_rgb(e['fill'])
    return (20, 20, 27)

def coverage(name):
    img = Image.open(f'{BASE}/{name}.png').convert('RGB')
    bg = page_bg(name)
    # main pane: x logical 248..1080, y 0..700 at scale 2
    last = 24.0; first = None
    region = img.crop((248*2, 0, 1080*2, 700*2))
    w, h = region.size
    px = region.load()
    for y in range(h):
        diff = 0
        step = 4
        for x in range(0, w, step):
            r, g, b = px[x, y]
            if abs(r-bg[0]) > 4 or abs(g-bg[1]) > 4 or abs(b-bg[2]) > 4: diff += 1
        if diff > w//step * 0.002:
            ly = y / 2.0
            if first is None: first = ly
            last = ly
    return (last - 24.0) / 652.0 * 100, first, last

for name in ['01-device', '03-lab', '02-profiles', '10-settings', '16-usb-routing']:
    pct, first, last = coverage(name)
    check(f'G3 dead-canvas {name}', pct >= 75.0, f'coverage={pct:.1f}% first={first} last={last} (need >=75%)')

# ---- Gate 4a: no element bounds outside the window; reduced-motion flag
for name in ['01-device', '03-lab', '02-profiles', '10-settings', '13-light', '14-reduce', '16-usb-routing', '17-usb-light', '18-usb-reduce']:
    tree = load(name)
    outside = []
    def rec(n, in_scroll=False):
        key = n.get('key') or ''
        in_scroll = in_scroll or 'scroll' in key
        b = n.get('bounds')
        if b and len(b) == 4:
            x, y, w, h = b
            if w > 0 and h > 0:
                horiz = x < -0.5 or x + w > 1080.5
                vert = (y < -0.5 or y + h > 700.5) and not in_scroll
                if horiz or vert:
                    outside.append((key, [round(v,1) for v in b]))
        for c in n.get('children', []): rec(c, in_scroll)
    rec(tree.get('accessibility', {}))
    check(f'G4 bounds {name}', not outside, f'outside={outside[:4]} count={len(outside)}')
check('G4 reduced_motion flag', load('14-reduce').get('reduced_motion') is True, f"reduced_motion={load('14-reduce').get('reduced_motion')}")

# ---- Gate 4b: text/background contrast >= 4.5:1 (danger-solid buttons exempt: spec-mandated #D94452)
def lum(r, g, b):
    def f(v):
        v = v / 255.0
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)

def contrast(c1, c2):
    l1, l2 = lum(*c1), lum(*c2)
    hi, lo = max(l1, l2), min(l1, l2)
    return (hi + 0.05) / (lo + 0.05)

def blend(fg, a, bg):
    return tuple(round(fg[i] * a + bg[i] * (1 - a)) for i in range(3))

def parse_color(s):
    if not s or s == '#00000000': return None
    s = s.lstrip('#')
    if len(s) == 8:
        return (tuple(int(s[i:i+2], 16) for i in (0, 2, 4)), int(s[6:8], 16) / 255.0)
    return (tuple(int(s[i:i+2], 16) for i in (0, 2, 4)), 1.0)

for name in ['01-device', '13-light', '03-lab', '04-buttons', '02-profiles']:
    tree = load(name)
    els = tree.get('elements', [])
    bg0 = page_bg(name)
    by_path = {e.get('path'): e for e in els if e.get('path')}
    fails_c = []
    for e in els:
        if not e.get('text') or not e.get('color'): continue
        fg = parse_color(e['color'])
        if not fg: continue
        # walk ancestors by path prefix, composite fills root→leaf over page bg
        path = e.get('path') or ''
        parts = path.split('/')
        bg = bg0
        danger = False
        for i in range(1, len(parts)):
            anc = by_path.get('/'.join(parts[:i+1]))
            if anc and anc.get('fill') and anc['fill'] != '#00000000':
                c = parse_color(anc['fill'])
                if c: bg = blend(c[0], c[1], bg)
                if (anc.get('key') or '').startswith(('om/confirm/confirm', 'profiles/delete')): danger = True
        if danger: continue
        # Disabled controls are WCAG-exempt (and spec-mandated dimmed, e.g. calibrator at 0.4 opacity).
        if e.get('opacity') is not None and e.get('opacity') < 0.99: continue
        disabled_anc = False
        for i in range(1, len(parts)):
            anc = by_path.get('/'.join(parts[:i+1]))
            if anc and anc.get('opacity') is not None and anc.get('opacity') < 0.99:
                disabled_anc = True
        if disabled_anc: continue
        ratio = contrast(fg[0], bg)
        if ratio < 4.5:
            fails_c.append((round(ratio, 2), e.get('text')[:28], e.get('color'), bg))
    check(f'G4 contrast {name}', not fails_c, f'failures={fails_c[:5]} count={len(fails_c)}')

# ---- Gate 5: zero flexbox warnings (spec \u00a76.3) + debug animation-clock scale
import glob as _glob
flex_hits = []
for f in _glob.glob(f'{BASE}/*.stderr'):
    txt = open(f, errors='ignore').read().lower()
    for needle in ('0 pt', 'virtualize', 'taffy'):
        if needle in txt:
            flex_hits.append((f, needle))
check('G5 flexbox warnings', not flex_hits, f'hits={flex_hits}')
try:
    ts = load('15-anim-speed').get('time_scale')
    check('G5 anim-speed time_scale', ts is not None and abs(ts - 0.2) < 0.01, f'time_scale={ts}')
except FileNotFoundError:
    check('G5 anim-speed time_scale', False, '15-anim-speed capture missing')

# ---- Gate 6: USB Routing Page — Best Open flagged in dark+light, reduce captured
for name in ['16-usb-routing', '17-usb-light']:
    try:
        txt = json.dumps(load(name).get('accessibility', {}))
        check(f'G6 best-open {name}', 'Best Open' in txt and 'CPU Direct' in txt and 'Mb/s' in txt, 'Best Open + CPU Direct + Mb/s present in tree')
    except FileNotFoundError:
        check(f'G6 best-open {name}', False, 'capture missing (real sysfs may have no empty CPU-direct port)')
try:
    check('G6 usb reduce_motion', load('18-usb-reduce').get('reduced_motion') is True, f"reduced_motion={load('18-usb-reduce').get('reduced_motion')}")
except FileNotFoundError:
    check('G6 usb reduce_motion', False, '18-usb-reduce capture missing')

print()
print('OVERALL:', 'PASS' if not fails else f'FAIL ({len(fails)}): {fails}')
sys.exit(1 if fails else 0)
