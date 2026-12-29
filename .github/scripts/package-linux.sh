#!/usr/bin/env bash
#
# Packs the Linux release tarball (and its .sha256) that install-linux.sh
# installs. Shared by release.yml (portable stable build) and
# dev-release-arch.yml (Arch dev prerelease) so both ship the same layout.
#
# Usage (from anywhere):
#   package-linux.sh <openmouse-gpui binary> <out .tar.gz>
#
# The tarball holds one folder, openmouse-desktop/, with the binary, the icon,
# a README and the GoXLR licence notice. The .sha256 is written next to it in
# `sha256sum` format.
set -euo pipefail

binary="${1:?usage: package-linux.sh <binary> <out .tar.gz>}"
out="${2:?usage: package-linux.sh <binary> <out .tar.gz>}"
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/openmouse-desktop" "$(dirname "$out")"
install -m 0755 "$binary" "$stage/openmouse-desktop/openmouse-desktop"
cp "$root/gpui/assets/logo.png" "$stage/openmouse-desktop/openmouse-app-icon.png"
cp "$root/gpui/assets/goxlr/LICENSE-goxlr-utility.txt" "$stage/openmouse-desktop/"

cat >"$stage/openmouse-desktop/README-LINUX.txt" <<'EOF'
OpenMouse Desktop for Linux (x86_64)
====================================

Easiest: run the installer, which also installs the libraries below and the
udev rule:

  curl -fsSL https://raw.githubusercontent.com/OpenMouse-Project/Desktop/main/install-linux.sh | bash

By hand, install the runtime libraries first:

  Debian / Ubuntu:
    sudo apt install libudev1 libxkbcommon0 libxkbcommon-x11-0 libxcb1 \
      libxcb-xkb1 libwayland-client0 libvulkan1 policykit-1 libpulse0 curl
  Fedora:
    sudo dnf install systemd-libs libxkbcommon libxkbcommon-x11 libxcb \
      libwayland-client vulkan-loader polkit pulseaudio-libs curl
  Arch:
    sudo pacman -S --needed systemd-libs libxkbcommon libxkbcommon-x11 libxcb \
      wayland vulkan-icd-loader polkit libpulse curl
  (curl is for update checks; polkit's pkexec is for the udev "Fix permissions"
  button; a GPU with a Vulkan driver is needed to draw the window.)

Run:
  ./openmouse-desktop

HID permissions (udev rules):
  If your mouse's or keyboard's /dev/hidraw* node is root-only, OpenMouse
  Desktop shows a "Device access is blocked" banner with a one-click
  "Fix permissions" button (using pkexec) that installs
  /etc/udev/rules.d/69-openmouse-desktop.rules and its helpers
  /etc/udev/openmouse-desktop-is-mouse and
  /etc/udev/openmouse-desktop-is-keyboard. Without a polkit agent it offers
  a "Copy command" fallback for your terminal.

Logs are written to:
  ~/.local/share/openmouse/logs/openmouse-<version>.log
EOF

tar -C "$stage" -czf "$out" openmouse-desktop
(cd "$(dirname "$out")" && sha256sum "$(basename "$out")" >"$(basename "$out").sha256")
echo "wrote $out and $out.sha256"
