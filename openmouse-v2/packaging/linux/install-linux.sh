#!/usr/bin/env bash
set -euo pipefail

# OpenMouse v2 installer: packaged tarball, local repo build, or remote
# `curl | bash` download (SHA-256 verified before anything is touched).

SOURCE_FILE="${BASH_SOURCE[0]:-}"
if [ -n "$SOURCE_FILE" ] && [ -f "$SOURCE_FILE" ]; then
  SCRIPT_DIR="$(cd "$(dirname "$SOURCE_FILE")" && pwd)"
else
  SCRIPT_DIR="$(pwd)"
fi
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." 2>/dev/null && pwd || pwd)"

SKIP_UDEV=0
DRY_RUN=0
NO_RESTART=0
QUICK=0
FROM_RELEASE=0
VERSION_TAG=""
CHANNEL=""
SRC_BIN_ARG=""

usage() {
  cat <<'EOF'
usage: install-linux.sh [options] [src_bin_dir]

Modes (auto-detected):
  packaged   running from an extracted release tarball (./bin/openmoused)
  local repo running from a git checkout; builds missing binaries with cargo
  remote     --from-release (or no local bundle/repo): download + verify

Options:
  --from-release     force remote download mode
  --version <tag>    remote: release tag to install (e.g. v2.1.0)
  --channel <name>   remote: named channel (only "dev" is published)
  --quick            local repo: build --profile release-quick
  --skip-udev        do not install the udev rules file
  --no-restart       install files without restarting openmoused.service
  --dry-run          print the planned actions and exit
  -h, --help         show this help
EOF
}

PASS_ARGS=()
while [ $# -gt 0 ]; do
  case "$1" in
    --skip-udev) SKIP_UDEV=1; PASS_ARGS+=("$1") ;;
    --dry-run) DRY_RUN=1; PASS_ARGS+=("$1") ;;
    --no-restart) NO_RESTART=1; PASS_ARGS+=("$1") ;;
    --quick) QUICK=1; PASS_ARGS+=("$1") ;;
    --from-release) FROM_RELEASE=1 ;;
    --version)
      [ $# -ge 2 ] || { echo "--version needs a tag" >&2; exit 2; }
      VERSION_TAG="$2"; shift ;;
    --channel)
      [ $# -ge 2 ] || { echo "--channel needs a name" >&2; exit 2; }
      CHANNEL="$2"; shift ;;
    -h|--help) usage; exit 0 ;;
    --*) echo "unknown option: $1" >&2; usage >&2; exit 2 ;;
    *) SRC_BIN_ARG="$1" ;;
  esac
  shift
done

USER_BIN="$HOME/.local/bin"
RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/openmouse"
GH_REPO="https://github.com/OpenMouse-Project/Desktop"

remote_mode() {
  local latest_url
  if [ -n "$VERSION_TAG" ]; then
    latest_url="$GH_REPO/releases/download/$VERSION_TAG/latest.json"
  elif [ -n "$CHANNEL" ]; then
    latest_url="$GH_REPO/releases/download/$CHANNEL/latest.json"
  else
    latest_url="${OPENMOUSE_UPDATE_URL:-$GH_REPO/releases/latest/download/latest.json}"
  fi
  command -v python3 >/dev/null || { echo "python3 is required for remote installs" >&2; exit 1; }
  local tmp
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  echo "downloading release metadata: $latest_url"
  curl -fsSL "$latest_url" -o "$tmp/latest.json"
  local arch platform url sha file
  arch="$(uname -m)"
  platform="linux-$arch"
  eval "$(python3 - "$tmp/latest.json" "$platform" <<'PY'
import json, shlex, sys
data = json.load(open(sys.argv[1]))
asset = data.get("platforms", {}).get(sys.argv[2]) or {}
url = asset.get("url", "")
print("url=" + shlex.quote(url))
print("sha=" + shlex.quote(asset.get("sha256", "")))
print("file=" + shlex.quote(url.rsplit("/", 1)[-1] if url else ""))
PY
)"  [ -n "$url" ] && [ -n "$sha" ] || { echo "no release asset for $platform in latest.json" >&2; exit 1; }
  echo "downloading $file"
  curl -fsSL "$url" -o "$tmp/$file"
  (cd "$tmp" && echo "$sha  $file" | sha256sum -c -)
  mkdir -p "$tmp/bundle"
  tar --no-same-owner --no-same-permissions -xzf "$tmp/$file" -C "$tmp/bundle"
  local bundle="$tmp/bundle/openmouse"
  [ -f "$bundle/install-linux.sh" ] || { echo "verified bundle is missing its installer" >&2; exit 1; }
  if [ "$DRY_RUN" -eq 1 ]; then
    echo "dry-run: would install from verified bundle $url"
    echo "+ $bundle/install-linux.sh ${PASS_ARGS[*]:-}"
    exit 0
  fi
  bash "$bundle/install-linux.sh" "${PASS_ARGS[@]}"
}

PACKAGED=0
[ -f "$SCRIPT_DIR/bin/openmoused" ] && PACKAGED=1
IS_REPO=0
[ -f "$REPO_ROOT/Cargo.toml" ] && [ -f "$SCRIPT_DIR/99-openmouse.rules" ] && IS_REPO=1

if [ "$FROM_RELEASE" -eq 1 ] || { [ "$PACKAGED" -eq 0 ] && [ "$IS_REPO" -eq 0 ] && [ -z "$SRC_BIN_ARG" ]; }; then
  remote_mode
  exit 0
fi

# Resolve sources.
if [ "$PACKAGED" -eq 1 ]; then
  SRC_BIN="$SCRIPT_DIR/bin"
  SERVICE_SRC="$SCRIPT_DIR/share/openmoused.service"
  DESKTOP_SRC="$SCRIPT_DIR/share/openmouse.desktop"
  ICON_SRC="$SCRIPT_DIR/share/openmouse.svg"
else
  if [ -n "$SRC_BIN_ARG" ]; then
    SRC_BIN="$SRC_BIN_ARG"
  elif [ "$QUICK" -eq 1 ]; then
    SRC_BIN="$REPO_ROOT/target/release-quick"
  else
    SRC_BIN="$REPO_ROOT/target/release"
  fi
  SERVICE_SRC="$SCRIPT_DIR/openmoused.service"
  DESKTOP_SRC="$SCRIPT_DIR/../omarchy/openmouse.desktop"
  ICON_SRC="$SCRIPT_DIR/../omarchy/openmouse.svg"
  if [ ! -f "$SRC_BIN/openmoused" ] || [ ! -f "$SRC_BIN/omctl" ] || [ ! -f "$SRC_BIN/openmouse-ui" ]; then
    if [ "$DRY_RUN" -eq 1 ]; then
      echo "dry-run: would build binaries in $SRC_BIN (cargo build)"
    else
      echo "building missing binaries in $SRC_BIN ..."
      if [ "$QUICK" -eq 1 ]; then profile_args="--profile release-quick"; else profile_args="--release"; fi
      # shellcheck disable=SC2086
      (cd "$REPO_ROOT" && cargo build $profile_args --bin openmoused --bin omctl --bin openmouse-ui)
    fi
  fi
fi

# bin/openmouse is the packaged name for the openmouse-ui binary.
UI_SRC_NAME="openmouse-ui"
[ -f "$SRC_BIN/openmouse" ] && [ ! -f "$SRC_BIN/openmouse-ui" ] && UI_SRC_NAME="openmouse"

for bin in openmoused omctl; do
  [ -f "$SRC_BIN/$bin" ] || { echo "missing binary: $SRC_BIN/$bin (build first: cargo build --release)" >&2; exit 1; }
done
[ -f "$SRC_BIN/$UI_SRC_NAME" ] || { echo "missing binary: $SRC_BIN/$UI_SRC_NAME (build first: cargo build --release)" >&2; exit 1; }

if [ "$DRY_RUN" -eq 1 ]; then
  echo "dry-run: install $SRC_BIN/{openmoused,omctl,$UI_SRC_NAME} -> $USER_BIN/{openmoused,omctl,openmouse} (atomic .new/.prev swap)"
  echo "dry-run: install systemd unit, desktop entry, icon; udev rule unless --skip-udev"
  [ "$NO_RESTART" -eq 0 ] && echo "dry-run: restart openmoused.service and verify with omctl status"
  exit 0
fi

mkdir -p "$USER_BIN" "$HOME/.config/systemd/user" "$HOME/.local/share/applications" \
  "$HOME/.local/share/icons/hicolor/scalable/apps"

BACKED_UP=0
install_bin() {
  local src="$1" name="$2"
  local tmp="$USER_BIN/$name.new" prev="$USER_BIN/$name.prev" dst="$USER_BIN/$name"
  install -Dm755 "$src" "$tmp"
  if [ -f "$dst" ]; then
    mv -f "$dst" "$prev"
    BACKED_UP=1
  fi
  mv -f "$tmp" "$dst"
  echo "installed $dst"
}

rollback_binaries() {
  local name
  for name in openmoused omctl openmouse; do
    if [ -f "$USER_BIN/$name.prev" ]; then
      rm -f "$USER_BIN/$name"
      mv -f "$USER_BIN/$name.prev" "$USER_BIN/$name"
      echo "rolled back $USER_BIN/$name"
    fi
  done
}

install_bin "$SRC_BIN/openmoused" openmoused
install_bin "$SRC_BIN/omctl" omctl
install_bin "$SRC_BIN/$UI_SRC_NAME" openmouse

[ -f "$SERVICE_SRC" ] && install -Dm644 "$SERVICE_SRC" "$HOME/.config/systemd/user/openmoused.service"
[ -f "$DESKTOP_SRC" ] && install -Dm644 "$DESKTOP_SRC" "$HOME/.local/share/applications/openmouse.desktop"
[ -f "$ICON_SRC" ] && install -Dm644 "$ICON_SRC" "$HOME/.local/share/icons/hicolor/scalable/apps/openmouse.svg"
command -v update-desktop-database >/dev/null && update-desktop-database "$HOME/.local/share/applications" >/dev/null 2>&1 || true
command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache "$HOME/.local/share/icons/hicolor" >/dev/null 2>&1 || true

case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) echo "note: $HOME/.local/bin is not on your PATH. Add:"
     echo "  echo 'export PATH=\"\$HOME/.local/bin:\$PATH\"' >> ~/.bashrc" ;;
esac

if [ "$SKIP_UDEV" -eq 0 ]; then
  if [ -f /etc/udev/rules.d/99-openmouse.rules ] && cmp -s "$SCRIPT_DIR/99-openmouse.rules" /etc/udev/rules.d/99-openmouse.rules; then
    echo "udev rule already up to date (skipping elevation)"
  else
    ELEV=""
    if [ -t 0 ] && command -v sudo >/dev/null; then
      ELEV="sudo"
    elif { [ -n "${WAYLAND_DISPLAY:-}" ] || [ -n "${DISPLAY:-}" ]; } && command -v pkexec >/dev/null; then
      ELEV="pkexec"
    elif command -v sudo >/dev/null; then
      ELEV="sudo"
    fi
    if [ -n "$ELEV" ]; then
      echo "installing udev rule via $ELEV..."
      # shellcheck disable=SC2086
      $ELEV install -Dm644 "$SCRIPT_DIR/99-openmouse.rules" /etc/udev/rules.d/99-openmouse.rules
      $ELEV udevadm control --reload-rules || true
      $ELEV udevadm trigger --subsystem-match=hidraw || true
    else
      echo "warning: no elevation helper (sudo/pkexec) available; user install continues." >&2
      echo "install the udev rule manually:" >&2
      echo "  sudo install -Dm644 \"$SCRIPT_DIR/99-openmouse.rules\" /etc/udev/rules.d/99-openmouse.rules" >&2
    fi
  fi
fi

if [ "$NO_RESTART" -eq 1 ]; then
  echo "installed without restarting openmoused.service (--no-restart)"
  exit 0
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
healthy=0
if systemctl --user restart openmoused.service; then
  sleep 1.5
  if systemctl --user is-active --quiet openmoused.service && "$USER_BIN/omctl" status >/dev/null 2>&1; then
    healthy=1
  fi
fi

if [ "$healthy" -eq 1 ]; then
  echo "openmoused.service is active"
  "$USER_BIN/omctl" status || true
else
  echo "error: openmoused.service failed its post-install health check" >&2
  journalctl --user -u openmoused -n 20 --no-pager >&2 || true
  if [ "$BACKED_UP" -eq 1 ]; then
    echo "rolling back to previous binaries..." >&2
    rollback_binaries
    systemctl --user restart openmoused.service || true
  fi
  exit 1
fi