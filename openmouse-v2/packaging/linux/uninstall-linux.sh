#!/usr/bin/env bash
set -euo pipefail

# OpenMouse v2 uninstaller. User config/state is kept unless --purge.

PURGE=0
for arg in "$@"; do
  case "$arg" in
    --purge) PURGE=1 ;;
    -h|--help)
      echo "usage: $0 [--purge]"
      echo "  --purge   also delete ~/.config/openmouse and ~/.local/state/openmouse"
      exit 0 ;;
    *) echo "unknown option: $arg" >&2; exit 2 ;;
  esac
done

USER_BIN="$HOME/.local/bin"

systemctl --user disable --now openmoused.service 2>/dev/null || true
rm -f "$HOME/.config/systemd/user/openmoused.service"
rm -f "$HOME/.local/share/applications/openmouse.desktop"
rm -f "$HOME/.local/share/icons/hicolor/scalable/apps/openmouse.svg"
rm -f "$USER_BIN/openmoused" "$USER_BIN/omctl" "$USER_BIN/openmouse"
rm -f "$USER_BIN/openmoused.new" "$USER_BIN/omctl.new" "$USER_BIN/openmouse.new"
rm -f "$USER_BIN/openmoused.prev" "$USER_BIN/omctl.prev" "$USER_BIN/openmouse.prev"
systemctl --user daemon-reload 2>/dev/null || true
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true

if [ -e /etc/udev/rules.d/99-openmouse.rules ]; then
  ELEV=""
  if [ -t 0 ] && command -v sudo >/dev/null; then
    ELEV="sudo"
  elif { [ -n "${WAYLAND_DISPLAY:-}" ] || [ -n "${DISPLAY:-}" ]; } && command -v pkexec >/dev/null; then
    ELEV="pkexec"
  elif command -v sudo >/dev/null; then
    ELEV="sudo"
  fi
  if [ -n "$ELEV" ]; then
    echo "removing udev rule via $ELEV..."
    # shellcheck disable=SC2086
    $ELEV rm -f /etc/udev/rules.d/99-openmouse.rules
    $ELEV udevadm control --reload-rules || true
    $ELEV udevadm trigger --subsystem-match=hidraw || true
  else
    echo "warning: remove the udev rule manually:" >&2
    echo "  sudo rm -f /etc/udev/rules.d/99-openmouse.rules" >&2
  fi
fi

if [ "$PURGE" -eq 1 ]; then
  rm -rf "$HOME/.config/openmouse" "$HOME/.local/state/openmouse"
  echo "purged ~/.config/openmouse and ~/.local/state/openmouse"
else
  echo "done. User config/state under ~/.config/openmouse and ~/.local/state/openmouse was kept (use --purge to delete)."
fi