#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SRC_BIN="${1:-$SCRIPT_DIR/../../target/release}"
USER_BIN="$HOME/.local/bin"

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

echo "installing udev rule (may prompt for sudo)..."
sudo install -Dm644 "$SCRIPT_DIR/99-openmouse.rules" /etc/udev/rules.d/99-openmouse.rules
sudo udevadm control --reload-rules || true
sudo udevadm trigger --subsystem-match=hidraw || true

systemctl --user daemon-reload || true
systemctl --user enable --now openmoused.service || {
  echo "warning: could not enable openmoused.service; start it manually with:" >&2
  echo "  systemctl --user enable --now openmoused" >&2
}
echo "done. log in again (or replug devices) for the udev rule to apply."
