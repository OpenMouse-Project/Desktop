#!/usr/bin/env bash
set -euo pipefail

USER_BIN="$HOME/.local/bin"

systemctl --user disable --now openmoused.service 2>/dev/null || true
rm -f "$HOME/.config/systemd/user/openmoused.service"
rm -f "$HOME/.local/share/applications/openmouse.desktop"
rm -f "$USER_BIN/openmoused" "$USER_BIN/omctl" "$USER_BIN/openmouse"
systemctl --user daemon-reload 2>/dev/null || true

if [ -e /etc/udev/rules.d/99-openmouse.rules ]; then
  echo "removing udev rule (may prompt for sudo)..."
  sudo rm -f /etc/udev/rules.d/99-openmouse.rules
  sudo udevadm control --reload-rules || true
  sudo udevadm trigger --subsystem-match=hidraw || true
fi

echo "done. User config/state under ~/.config/openmouse and ~/.local/state/openmouse was kept."
