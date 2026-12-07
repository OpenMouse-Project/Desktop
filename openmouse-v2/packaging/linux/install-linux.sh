#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SKIP_UDEV=0
SRC_BIN="$SCRIPT_DIR/../../target/release"

for arg in "$@"; do
  case "$arg" in
    --skip-udev) SKIP_UDEV=1 ;;
    -h|--help)
      echo "usage: $0 [src_bin_dir] [--skip-udev]"
      exit 0
      ;;
    *) SRC_BIN="$arg" ;;
  esac
done

USER_BIN="$HOME/.local/bin"
RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/openmouse"

install_one() {
  local src="$1" dst="$2"
  if [ ! -f "$src" ]; then
    echo "missing binary: $src (build first: cargo build --release)" >&2
    exit 1
  fi
  install -Dm755 "$src" "$dst"
  echo "installed $dst"
}

mkdir -p "$USER_BIN" "$HOME/.config/systemd/user" "$HOME/.local/share/applications"
install_one "$SRC_BIN/openmoused" "$USER_BIN/openmoused"
install_one "$SRC_BIN/omctl" "$USER_BIN/omctl"
install_one "$SRC_BIN/openmouse-ui" "$USER_BIN/openmouse"

install -Dm644 "$SCRIPT_DIR/openmoused.service" "$HOME/.config/systemd/user/openmoused.service"
install -Dm644 "$SCRIPT_DIR/../omarchy/openmouse.desktop" "$HOME/.local/share/applications/openmouse.desktop"

if [ "$SKIP_UDEV" -eq 0 ]; then
  if [ -f /etc/udev/rules.d/99-openmouse.rules ] && cmp -s "$SCRIPT_DIR/99-openmouse.rules" /etc/udev/rules.d/99-openmouse.rules; then
    echo "udev rule already up to date (skipping sudo)"
  else
    echo "installing udev rule (may prompt for sudo)..."
    sudo install -Dm644 "$SCRIPT_DIR/99-openmouse.rules" /etc/udev/rules.d/99-openmouse.rules
    sudo udevadm control --reload-rules || true
    sudo udevadm trigger --subsystem-match=hidraw || true
  fi
fi

# Stop any stray non-systemd dev openmoused holding hid-owner.lock before restarting the service.
if pkill -TERM -f 'target/.*/openmoused' 2>/dev/null; then
  echo "stopped stray dev openmoused process"
  sleep 0.5
fi
rm -f "$RUNTIME_DIR/instance.sock" "$RUNTIME_DIR/instance.lock"

systemctl --user daemon-reload || true
systemctl --user reset-failed openmoused.service 2>/dev/null || true
systemctl --user enable openmoused.service || true
if ! systemctl --user restart openmoused.service; then
  echo "warning: could not restart openmoused.service; inspect logs with:" >&2
  echo "  journalctl --user -u openmoused -n 20 --no-pager" >&2
  exit 1
fi

sleep 1.5
if systemctl --user is-active --quiet openmoused.service; then
  echo "openmoused.service is active"
  "$USER_BIN/omctl" status || true
else
  echo "warning: openmoused.service is not active after restart:" >&2
  journalctl --user -u openmoused -n 15 --no-pager >&2 || true
  exit 1
fi
