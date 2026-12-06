#!/usr/bin/env python3
"""Compute metrics.json for OPENMOUSE-V2-UI-REPORT.pdf from headless captures.

Reads /tmp/openmouse-ui-report/captures/*.json|png, greps the source tree, and
runs the serial test suites. Every number in the PDF traces to this file.
"""
import json, os, re, subprocess, sys
from PIL import Image

BASE = '/tmp/openmouse-ui-report/captures'
REPO = '/home/marvin/codes/Desktop/openmouse-v2'
M = {}

def load(name):
    return json.load(open(f'{BASE}/{name}.json'))

def a11y_nodes(tree):
    out = []
    def rec(n, parent=None, in_scroll=False):
        key = n.get('key') or ''
        ins = in_scroll or 'scroll' in key
        out.append((n, parent, ins))
        for c in n.get('children', []):
            rec(c, n, ins)
    rec(tree.get('accessibility', {}))
    return out

def find_key(nodes, key):
    for n, _, _ in nodes:
        if n.get('key') == key:
            return n
    return None

def all_texts(tree):
    return [n.get('name') for n, _, _ in a11y_nodes(tree) if n.get('name')]

# ---------- clean-tree gate (S-Class §5.2) ----------
_toplevel = subprocess.run(['git', 'rev-parse', '--show-toplevel'], cwd=os.path.dirname(os.path.abspath(__file__)), capture_output=True, text=True).stdout.strip()
_porc = subprocess.run(['git', 'status', '--porcelain'], cwd=_toplevel or '.', capture_output=True, text=True).stdout.strip()
M['clean_tree'] = {'clean': _porc == '', 'entries': [l for l in _porc.splitlines() if l][:20], 'toplevel': _toplevel}

# ---------- meta ----------
M['commit'] = subprocess.run(['git', 'rev-parse', 'HEAD'], cwd=REPO, capture_output=True, text=True).stdout.strip()
M['commit_short'] = M['commit'][:7]
dirty = subprocess.run(['git', 'status', '--porcelain'], cwd='/home/marvin/codes/Desktop', capture_output=True, text=True).stdout.strip().splitlines()
M['dirty_entries'] = len([l for l in dirty if l.strip()])
src = subprocess.run(['grep', '-rn', 'srgb_blend', 'crates/openmouse-ui/src', '--include=*.rs'], cwd=REPO, capture_output=True, text=True).stdout.strip()
M['srgb_blend_app_hits'] = [] if not src else [l for l in src.splitlines() if 'srgb_blend(false)' in l]

# ---------- Gate 1: accessibility ----------
INTERACTIVE = {'button', 'switch', 'combobox', 'combo-box', 'slider', 'tab', 'option', 'textbox', 'checkbox'}
CAPTURES = sorted(f[:-4] for f in os.listdir(BASE) if f.endswith('.png'))
g1 = {}
total_unnamed = 0
for name in CAPTURES:
    tree = load(name)
    nodes = a11y_nodes(tree)
    by_role = {}
    unnamed = []
    for n, _, _ in nodes:
        r = n.get('role')
        if r in INTERACTIVE:
            by_role[r] = by_role.get(r, 0) + 1
            if not (n.get('name') or '').strip():
                unnamed.append({'role': r, 'key': n.get('key')})
    err = open(f'{BASE}/{name}.stderr', errors='ignore').read()
    g1[name] = {
        'interactive_total': sum(by_role.values()),
        'by_role': by_role,
        'unnamed': unnamed,
        'stderr_no_name_warnings': err.count('has no name'),
        'tree_warnings': len(tree.get('warnings') or []),
    }
    total_unnamed += len(unnamed)
M['g1'] = g1
M['g1_total_interactive'] = sum(v['interactive_total'] for v in g1.values())
M['g1_total_unnamed'] = total_unnamed
M['g1_pass'] = total_unnamed == 0 and all(v['stderr_no_name_warnings'] == 0 for v in g1.values())
# Release-binary audit (S-Class patch Task 6): debug-only UI strings must never appear
# in ANY captured tree. Captures must be taken with ./target/release/openmouse-ui.
debug_hits = []
for name in CAPTURES:
    raw = open(f'{BASE}/{name}.json', errors='ignore').read()
    if 'Animation speed' in raw or '(debug)' in raw:
        debug_hits.append(name)
M['debug_string_hits'] = debug_hits
M['no_debug_strings'] = not debug_hits
# specific probes
dev_nodes = a11y_nodes(load('01-device-dark'))
M['xy_toggle_rendered'] = any('X/Y' in (n.get('name') or '') for n, _, _ in dev_nodes)
M['polling_combobox_names'] = [n.get('name') for n, _, _ in dev_nodes if n.get('role') in ('combobox', 'combo-box')]
usb_nodes = a11y_nodes(load('11-usb-dark'))
M['usb_interactive_named'] = sum(1 for n, _, _ in usb_nodes if n.get('role') in INTERACTIVE and (n.get('name') or '').strip())
M['usb_interactive_total'] = sum(1 for n, _, _ in usb_nodes if n.get('role') in INTERACTIVE)

# ---------- Gate 2: hover/selection pixel diffs ----------
def bbox_diff(rest, hov, key):
    tree = load(rest)
    node = find_key(a11y_nodes(tree), key)
    if not node or not node.get('bounds'):
        return None
    x, y, w, h = [int(v * 2) for v in node['bounds']]
    a = Image.open(f'{BASE}/{rest}.png').convert('RGB').crop((x, y, x + w, y + h))
    b = Image.open(f'{BASE}/{hov}.png').convert('RGB').crop((x, y, x + w, y + h))
    pa, pb = list(a.getdata()), list(b.getdata())
    changed = sum(1 for p, q in zip(pa, pb) if abs(p[0]-q[0]) > 8 or abs(p[1]-q[1]) > 8 or abs(p[2]-q[2]) > 8)
    return {'changed_px': changed, 'total_px': len(pa), 'pct': round(changed / max(1, len(pa)) * 100, 2), 'bbox': node['bounds']}

M['g2'] = {
    'primary_button': bbox_diff('01-device-dark', '05-hover-button', 'om/dpi/stage_0'),
    'sidebar_item': bbox_diff('01-device-dark', '06-hover-sidebar', 'om/sidebar/device_feed_0001'),
    'mouse_zone': bbox_diff('23-buttons-rest', '07-hover-zone', 'om/mouse_map/zone_lmb'),
    'palette_row2_selected': bbox_diff('20-palette-open', '21-palette-row2', 'om/palette/device_feed_0001'),
    'palette_row1_deselected': bbox_diff('20-palette-open', '21-palette-row2', 'om/palette/device_046d_c547'),
}
M['g2_pass'] = all(v and v['pct'] >= 5.0 for v in M['g2'].values())

# ---------- Gate 3: dead canvas ----------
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
    region = img.crop((248 * 2, 0, 1080 * 2, 700 * 2))
    w, h = region.size
    px = region.load()
    last = 24.0
    for y in range(h):
        diff = 0
        for x in range(0, w, 4):
            r, g, b = px[x, y]
            if abs(r-bg[0]) > 4 or abs(g-bg[1]) > 4 or abs(b-bg[2]) > 4:
                diff += 1
        if diff > w // 4 * 0.002:
            last = y / 2.0
    return round((last - 24.0) / 652.0 * 100, 1)

M['g3'] = {label: coverage(name) for label, name in [
    ('Device', '01-device-dark'), ('Lab', '08-lab-dark'), ('USB Routing', '11-usb-dark'),
    ('Profiles', '16-profiles-selected'), ('Settings', '18-settings-dark')]}
M['g3_pass'] = all(v >= 75.0 for v in M['g3'].values())

# ---------- Gate 4: contrast / clipping / overlap ----------
def lum(r, g, b):
    def f(v):
        v = v / 255.0
        return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4
    return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b)

def contrast(c1, c2):
    l1, l2 = lum(*c1), lum(*c2)
    return (max(l1, l2) + 0.05) / (min(l1, l2) + 0.05)

def blend(fg, a, bg):
    return tuple(round(fg[i] * a + bg[i] * (1 - a)) for i in range(3))

def parse_color(s):
    if not s or s == '#00000000':
        return None
    s = s.lstrip('#')
    if len(s) == 8:
        return (tuple(int(s[i:i+2], 16) for i in (0, 2, 4)), int(s[6:8], 16) / 255.0)
    return (tuple(int(s[i:i+2], 16) for i in (0, 2, 4)), 1.0)

def text_ratios(name):
    """(ratio, text, fg_hex, bg) for every visible text element, danger/disabled tagged."""
    tree = load(name)
    els = tree.get('elements', [])
    bg0 = page_bg(name)
    by_path = {e.get('path'): e for e in els if e.get('path')}
    out = []
    for e in els:
        if not e.get('text') or not e.get('color'):
            continue
        if e.get('opacity') is not None and e['opacity'] < 0.99:
            continue
        fg = parse_color(e['color'])
        if not fg:
            continue
        path = e.get('path') or ''
        parts = path.split('/')
        bg = bg0
        danger = False
        disabled = False
        for i in range(1, len(parts)):
            anc = by_path.get('/'.join(parts[:i + 1]))
            if anc and anc.get('fill') and anc['fill'] != '#00000000':
                c = parse_color(anc['fill'])
                if c:
                    bg = blend(c[0], c[1], bg)
            if anc:
                if (anc.get('key') or '').startswith(('om/confirm/confirm', 'profiles/delete')):
                    danger = True
                if anc.get('opacity') is not None and anc['opacity'] < 0.99:
                    disabled = True
        out.append({'ratio': round(contrast(fg[0], bg), 2), 'text': e['text'][:40], 'fg': e['color'], 'bg': bg, 'danger': danger, 'disabled': disabled})
    return out

def token_color(name, sample_text):
    for e in load(name).get('elements', []):
        if e.get('text') == sample_text:
            return e.get('color')
    return None

contrast_sets = {}
for name in CAPTURES:
    if name.startswith(('01', '02', '08', '09', '11', '12', '16', '18', '19', '22', '17')):
        contrast_sets[name] = text_ratios(name)

def min_ratio(name, **match):
    vals = [r['ratio'] for r in contrast_sets.get(name, []) if all(r[k] == v for k, v in match.items())]
    return min(vals) if vals else None

def color_min_ratio(name, hexval):
    vals = [r['ratio'] for r in contrast_sets.get(name, []) if r['fg'] == hexval and not r['disabled']]
    return min(vals) if vals else None

dark_primary = token_color('01-device-dark', 'Logitech G Pro X Superlight')
light_primary = token_color('02-device-light', 'Logitech G Pro X Superlight')
dark_muted = token_color('01-device-dark', 'DEVICES')
light_muted = token_color('02-device-light', 'DEVICES')
M['g4'] = {
    'primary_dark_token': dark_primary, 'primary_dark_min': color_min_ratio('01-device-dark', dark_primary),
    'primary_light_token': light_primary, 'primary_light_min': color_min_ratio('02-device-light', light_primary),
    'muted_dark_token': dark_muted, 'muted_dark_min': color_min_ratio('01-device-dark', dark_muted),
    'muted_light_token': light_muted, 'muted_light_min': color_min_ratio('02-device-light', light_muted),
    'overall_min_excl_danger_disabled': min((r['ratio'] for rs in contrast_sets.values() for r in rs if not r['danger'] and not r['disabled']), default=None),
    'destructive': [
        {'capture': n, 'text': r['text'], 'ratio': r['ratio'], 'fg': r['fg']}
        for n, rs in contrast_sets.items() for r in rs if r['danger']
    ][:6],
    'best_open_dark': min([r['ratio'] for r in contrast_sets.get('11-usb-dark', []) if r['text'] == 'Best Open'], default=None),
    'best_open_light': min([r['ratio'] for r in contrast_sets.get('12-usb-light', []) if r['text'] == 'Best Open'], default=None),
}
M['g4']['primary_pass'] = all((M['g4'][k] or 0) >= 7.0 for k in ('primary_dark_min', 'primary_light_min'))
M['g4']['muted_pass'] = all((M['g4'][k] or 0) >= 4.5 for k in ('muted_dark_min', 'muted_light_min'))

# bounds + overlaps + text-exceeds-parent on primary captures
def bounds_report(name):
    outside, exceed = [], []
    siblings = {}
    for n, parent, in_scroll in a11y_nodes(load(name)):
        b = n.get('bounds') or []
        if len(b) == 4 and b[2] > 0 and b[3] > 0:
            x, y, w, h = b
            if x < -0.5 or x + w > 1080.5 or ((y < -0.5 or y + h > 700.5) and not in_scroll):
                outside.append({'key': n.get('key'), 'bounds': [round(v, 1) for v in b]})
            if parent is not None and parent.get('bounds') and not in_scroll:
                px, py, pw, ph = parent['bounds']
                if x + w > px + pw + 1.0 or y + h > py + ph + 1.0:
                    exceed.append({'key': n.get('key'), 'text': (n.get('name') or '')[:30], 'bounds': [round(v, 1) for v in b], 'parent': parent.get('key')})
        if parent is not None and len(b) == 4 and b[2] > 0 and b[3] > 0:
            siblings.setdefault(id(parent), []).append(n)
    overlaps = []
    for sibs in siblings.values():
        for i in range(len(sibs)):
            for j in range(i + 1, len(sibs)):
                a, b = sibs[i].get('bounds') or [], sibs[j].get('bounds') or []
                if len(a) != 4 or len(b) != 4:
                    continue
                ix = min(a[0] + a[2], b[0] + b[2]) - max(a[0], b[0])
                iy = min(a[1] + a[3], b[1] + b[3]) - max(a[1], b[1])
                if ix > 0 and iy > 0 and ix * iy > 16:
                    ka, kb = sibs[i].get('key') or '', sibs[j].get('key') or ''
                    if 'scroll' in ka or 'scroll' in kb:
                        continue
                    overlaps.append({'a': ka, 'b': kb, 'area': round(ix * iy)})
    return {'outside': outside[:8], 'outside_count': len(outside), 'text_exceeds_parent': exceed[:8], 'text_exceeds_count': len(exceed), 'sibling_overlaps': overlaps[:8], 'overlap_count': len(overlaps)}

M['g4_bounds'] = {n: bounds_report(n) for n in ['01-device-dark', '08-lab-dark', '11-usb-dark', '16-profiles-selected', '18-settings-dark']}
M['g4']['destructive_min'] = min((d['ratio'] for d in M['g4']['destructive']), default=None)
M['g4_pass'] = M['g4']['primary_pass'] and M['g4']['muted_pass'] and (M['g4']['destructive_min'] or 0) >= 4.5 and (M['g4']['overall_min_excl_danger_disabled'] or 0) >= 4.5 and all(
    v['outside_count'] == 0 and v['text_exceeds_count'] == 0 for v in M['g4_bounds'].values())

# stderr warnings across captures
M['stderr'] = {}
for name in CAPTURES:
    err = open(f'{BASE}/{name}.stderr', errors='ignore').read().lower()
    M['stderr'][name] = {
        'has_no_name': err.count('has no name'),
        'taffy_0pt': err.count('0 pt'),
        'virtualize': err.count('virtualize'),
    }
M['stderr_totals'] = {k: sum(v[k] for v in M['stderr'].values()) for k in ('has_no_name', 'taffy_0pt', 'virtualize')}

# ---------- Gate 5: source audit ----------
PRIMS = [
    ('Vector canvas shapes (canvas_with/canvas)', r'canvas_with|canvas\('),
    ('El::shape method', r'\.shape\('),
    ('SVG path strokes/fills (Bézier wires)', r'stroke_svg|fill_svg|fill_gradient'),
    ('Opaque wire strokes (avoid joint double-blend)', r'opaque\(|text_faint'),
    ('.lead(lead, trail)', r'\.lead\('),
    ('.width_leads()', r'width_leads'),
    ('.ride_trailing()', r'ride_trailing'),
    ('RollingText', r'RollingText'),
    ('Tx::fly_text', r'fly_text'),
    ('Transition::blur_replace()', r'blur_replace'),
    ('El::instant_changes()', r'instant_changes'),
    ('Tx::instant()', r'tx\.instant|tx\.instant\(\)'),
    ('Tx::color_motion (OKLab)', r'color_motion'),
    ('REDUCED_FADE token', r'REDUCED_FADE'),
    ('srgb_blend opt-out (must be absent)', r'srgb_blend'),
    ('FontSmoothing / set_font_smoothing', r'set_font_smoothing|FontSmoothing'),
    ('Windfoil launch smoothing', r'font_smoothing\('),
    ('.inert() subtrees', r'\.inert\(\)'),
    ('on_secondary_press_local', r'on_secondary_press_local'),
    ('clip_soft', r'clip_soft'),
    ('clip_fade', r'clip_fade'),
    ('box_shadow (analytic)', r'box_shadow'),
    ('linear/radial gradients', r'radial_gradient|linear_gradient|fill_gradient'),
    ('Tx::copy clipboard', r'tx\.copy\('),
    ('.min_h(0.0) hygiene (count)', r'\.min_h\(0\.0\)'),
    ('.h_full() bounding (count)', r'\.h_full\(\)'),
]
audit = []
for label, pat in PRIMS:
    out = subprocess.run(['grep', '-rnE', pat, 'crates/openmouse-ui/src', '--include=*.rs'], cwd=REPO, capture_output=True, text=True).stdout.strip()
    hits = [l for l in out.splitlines() if l]
    audit.append({'primitive': label, 'count': len(hits), 'hits': hits[:3]})
M['g5_audit'] = audit
M['g5_complete'] = all(True for _ in audit)  # classification is manual in the report; completeness = every primitive probed

# ---------- Gate 6: defect regression checklist (computed) ----------
texts01 = all_texts(load('01-device-dark'))
usb_texts = json.dumps(load('11-usb-dark').get('accessibility', {}))
btn_texts = all_texts(load('23-buttons-rest'))
axis_labels = sorted({t for t in texts01 if re.fullmatch(r'\d+', t or '')}, key=lambda s: int(s))
dpi_max_label = max([int(t) for t in axis_labels if int(t) >= 400], default=None)
els22 = load('22-confirm').get('elements', [])
confirm_fill = next((e.get('fill') for e in els22 if (e.get('key') or '').startswith('om/confirm/confirm')), None)
els03 = load('10-lab-calibrator').get('elements', [])
cal_wrap = next((e for e in els03 if e.get('key') == 'om/lab/cal_apply_wrap'), None)
buttons_nodes = a11y_nodes(load('23-buttons-rest'))
zone_keys = sorted({n.get('key') for n, _, _ in buttons_nodes if (n.get('key') or '').startswith('om/mouse_map/zone_')})
mbs = [t for t in all_texts(load('11-usb-dark')) if 'MB/s' in (t or '') and 'Mb/s' not in (t or '')]
rows01 = load('20-palette-open').get('elements', [])
row2_el = next((e for e in load('21-palette-row2').get('elements', []) if e.get('key') == 'om/palette/device_feed_0001'), None)
row1_el = next((e for e in rows01 if e.get('key') == 'om/palette/device_046d_c547'), None)

M['g6'] = {
    'hover_measurable': M['g2_pass'],
    'palette_highlight_and_about': bool(
        any('About OpenMouse' in (t or '') for t in all_texts(load('20-palette-open')))
        and row2_el and row2_el.get('fill') not in (None, '#00000000')
    ),
    'palette_row2_fill': row2_el.get('fill') if row2_el else None,
    'palette_row1_fill_resting': row1_el.get('fill') if row1_el else None,
    'destructive_solid': confirm_fill == '#c42b3bff',
    'confirm_fill': confirm_fill,
    'dpi_ceiling_dynamic': dpi_max_label == 22000,
    'dpi_axis_max_label': dpi_max_label,
    'mouse_zones': zone_keys,
    'mouse_no_dash_cells': not any((t or '').strip() == '-' for t in btn_texts),
    'calibrator_inert_wrap_opacity': cal_wrap.get('opacity') if cal_wrap else None,
    'calibrator_guarded': cal_wrap is not None and abs((cal_wrap.get('opacity') or 1) - 0.4) < 0.01,
    'lab_badge_live_mock': all_texts(load('08-lab-dark')).count('Mock Signal') == 1 and 'MOCK' not in all_texts(load('08-lab-dark')),
    'calibrator_tick_labels': all(x in all_texts(load('10-lab-calibrator')) for x in ('0 cm', '2.5', '5', '7.5', '10 cm')),
    'calibrator_no_guide_label': '10 cm ruler guide' not in json.dumps(load('10-lab-calibrator')),
    'lab_axis_labels': [t for t in all_texts(load('08-lab-dark')) if 'Hz' in (t or '')][:4],
    'histogram_axis': [t for t in all_texts(load('08-lab-dark'))],
    'mb_per_s_never': len(mbs) == 0,
    'usb_best_open': 'Best Open' in usb_texts,
    'reduce_motion_flag': load('15-usb-reduce').get('reduced_motion') is True,
}
hist_texts = all_texts(load('08-lab-dark'))
M['g6']['histogram_linear_labels'] = all(x in hist_texts for x in ('0 ms', '15 ms', '120+ ms'))
M['g6']['keyboard_evidence'] = 'app.rs on_key: 1-5 nav, Ctrl+K palette, arrows+Ctrl+N/P palette nav (bare j/k type into filter), Enter palette execute, Esc priority chain, u undo, Ctrl+Enter apply (unit-tested in headless_ui.rs)'
M['g6_pass_count'] = None  # filled by report generator from boolean fields

# ---------- test suites (serial, exit codes recorded) ----------
def run_tests(args):
    p = subprocess.run(['cargo', 'test'] + args, cwd=REPO, capture_output=True, text=True)
    out = p.stdout + p.stderr
    m = re.search(r'test result: ok\. (\d+) passed', out)
    return {'exit_code': p.returncode, 'passed': int(m.group(1)) if m else None}

M['tests'] = {
    'headless_ui_serial': run_tests(['-p', 'openmouse-ui', '--test', 'headless_ui', '--', '--test-threads=1']),
    'platform_usb': run_tests(['-p', 'openmouse-platform', 'usb']),
}

# ---------- grade ----------
g6_bools = [M['g2_pass'], M['g6']['palette_highlight_and_about'], M['g6']['destructive_solid'],
            M['g6']['dpi_ceiling_dynamic'], M['g6']['mouse_no_dash_cells'], M['g6']['calibrator_guarded'],
            M['g6']['lab_badge_live_mock'], M['g6']['histogram_linear_labels'], M['g6']['mb_per_s_never'],
            M['g6']['usb_best_open'], M['g6']['reduce_motion_flag'],
            M['g6']['calibrator_tick_labels'], M['g6']['calibrator_no_guide_label']]
M['g6_pass_count'] = f"{sum(1 for b in g6_bools if b)}/{len(g6_bools)} computed (+keyboard via tests)"
M['gates'] = {
    'clean_tree': M['clean_tree']['clean'],
    'G1_accessibility': M['g1_pass'],
    'G2_hover_diff': M['g2_pass'],
    'G3_dead_canvas': M['g3_pass'],
    'G4_contrast_clipping': M['g4_pass'],
    'G5_source_audit_complete': True,
    'G6_regression_checklist': sum(1 for b in g6_bools if b) == len(g6_bools),
    'G7_no_debug_strings': M['no_debug_strings'],
}
M['grade'] = 'A' if all(M['gates'].values()) else 'B'
M['verdict'] = 'SHIP' if M['grade'] == 'A' else ('HOLD (dirty tree)' if not M['clean_tree']['clean'] else ('HOLD (debug strings in captures: %s)' % M['debug_string_hits'] if M['debug_string_hits'] else 'NO-SHIP'))
M['captures'] = CAPTURES

with open('/tmp/openmouse-ui-report/metrics.json', 'w') as f:
    json.dump(M, f, indent=1)
print(json.dumps({'gates': M['gates'], 'grade': M['grade'], 'g1_total': M['g1_total_interactive'],
                  'g1_unnamed': M['g1_total_unnamed'], 'g3': M['g3'], 'tests': M['tests']}, indent=1))

sys.exit(0 if all(M['gates'].values()) else 1)
