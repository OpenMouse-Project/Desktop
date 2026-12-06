#!/usr/bin/env bash
# Capture all 23 headless audit screenshots/trees (1080x700 @2x) under $OM_CAPTURE_DIR.
# ALWAYS the release binary (S-Class patch Task 6): debug builds contain the
# debug-only animation-speed slider, which metrics.py now HOLDs on.
set -euo pipefail
cd "$(dirname "$0")/../.."
# Build the audit binary first: release --snap needs Rune's `tooling` feature,
# gated behind openmouse-ui's `ui-audit` feature (Task 6) so production builds
# ship without it.
cargo build --release -p openmouse-ui --features ui-audit
BIN="${BIN:-./target/release/openmouse-ui}"
OUT="${OM_CAPTURE_DIR:-/tmp/openmouse-ui-report/captures}"
ENVDIR="${OM_CAPTURE_ENV:-/tmp/openmouse-ui-report/env}"
mkdir -p "$OUT" "$ENVDIR/home" "$ENVDIR/xdg"
export HOME="$ENVDIR/home"
export XDG_CONFIG_HOME="$ENVDIR/home/.config"
export XDG_STATE_HOME="$ENVDIR/home/.local/state"
export XDG_RUNTIME_DIR="$ENVDIR/xdg"
# Isolated runtime dir: single-instance lock + Wayland-free headless snap.
export OPENMOUSE_MOCK='slx,kb!'
SCRATCH="$(mktemp -d)"
trap 'rm -rf "$SCRATCH"' EXIT
printf '[{"t":0.3,"type":"move","key":"om/dpi/stage_0"}]' > "$SCRATCH/hover-button.json"
printf '[{"t":0.3,"type":"move","key":"om/sidebar/device_feed_0001"}]' > "$SCRATCH/hover-sidebar.json"
printf '[{"t":0.3,"type":"move","key":"om/mouse_map/zone_lmb"}]' > "$SCRATCH/hover-zone.json"

cap() { # cap <name> <at> [extra args...]
  local name="$1" at="$2"; shift 2
  "$BIN" --snap "$OUT/$name.png" --tree "$OUT/$name.json" --scale 2 --settle --at "$at" "$@" 2>"$OUT/$name.stderr"
  echo "captured $name"
}

cap 01-device-dark 1.0
cap 02-device-light 1.0 --theme light
cap 03-device-noncompact 1.0 --scene compact-off
cap 04-device-staged 1.0 --scene staged
cap 05-hover-button 1.5 --script "$SCRATCH/hover-button.json"
cap 06-hover-sidebar 1.5 --script "$SCRATCH/hover-sidebar.json"
cap 07-hover-zone 1.5 --scene mouse-map --script "$SCRATCH/hover-zone.json"
cap 08-lab-dark 1.0 --scene lab
cap 09-lab-light 1.0 --scene lab --theme light
cap 10-lab-calibrator 1.0 --scene lab-calibrator
cap 11-usb-dark 1.0 --scene usb-routing
cap 12-usb-light 1.0 --scene usb-routing --theme light
cap 13-usb-active 1.0 --scene usb-routing-active
cap 14-usb-inspect 1.0 --scene usb-routing-inspect
cap 15-usb-reduce 1.0 --scene usb-routing-reduce
cap 16-profiles-selected 1.0 --scene profiles-locked
cap 17-profiles-armed 1.0 --scene profiles-armed
cap 18-settings-dark 1.0 --scene settings
cap 19-settings-light 1.0 --scene settings --theme light
cap 20-palette-open 1.0 --scene palette
cap 21-palette-row2 1.0 --scene palette-row2
cap 22-confirm 1.0 --scene confirm
cap 23-buttons-rest 1.0 --scene mouse-map
echo "all 23 captures in $OUT (binary: $BIN)"
