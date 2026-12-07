#!/usr/bin/env bash
set -euo pipefail

# Build the canonical OpenMouse v2 release bundle:
#   openmouse-v2-linux-x86_64.tar.gz (+ .sha256) and latest.json
# Usage: package-v2-linux.sh [--quick] [--arch] [tag]
# Defaults to target/release; --quick packages target/release-quick.

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"

QUICK=0
ARCH=0
TAG=""
for arg in "$@"; do
  case "$arg" in
    --quick) QUICK=1 ;;
    --arch) ARCH=1 ;;
    -h|--help)
      echo "usage: $0 [--quick] [--arch] [tag]"; exit 0 ;;
    *) TAG="$arg" ;;
  esac
done
[ -n "$TAG" ] || TAG="${GITHUB_REF_NAME:-}"
VERSION="${TAG#v}"
[ -n "$VERSION" ] || VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
[ -n "$TAG" ] || TAG="v$VERSION"

if [ "$QUICK" -eq 1 ]; then SRC_BIN="$ROOT/target/release-quick"; else SRC_BIN="$ROOT/target/release"; fi
for bin in openmoused omctl openmouse-ui; do
  [ -f "$SRC_BIN/$bin" ] || { echo "missing binary: $SRC_BIN/$bin (build first: cargo build --release)" >&2; exit 1; }
done

OUT="${OUT:-$ROOT/dist}"
mkdir -p "$OUT"
if [ "$ARCH" -eq 1 ]; then
  NAME="openmouse-v2-${TAG}-arch-x86_64.tar.gz"
else
  NAME="openmouse-v2-linux-x86_64.tar.gz"
fi
PLATFORM="linux-$(uname -m)"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
BUNDLE="$STAGE/openmouse"
mkdir -p "$BUNDLE/bin" "$BUNDLE/share"

install -Dm755 "$SRC_BIN/openmoused" "$BUNDLE/bin/openmoused"
install -Dm755 "$SRC_BIN/omctl" "$BUNDLE/bin/omctl"
install -Dm755 "$SRC_BIN/openmouse-ui" "$BUNDLE/bin/openmouse"

install -Dm644 "$SCRIPT_DIR/openmoused.service" "$BUNDLE/share/openmoused.service"
install -Dm644 "$ROOT/packaging/omarchy/openmouse.desktop" "$BUNDLE/share/openmouse.desktop"
install -Dm644 "$ROOT/packaging/omarchy/openmouse.svg" "$BUNDLE/share/openmouse.svg"
install -Dm644 "$SCRIPT_DIR/99-openmouse.rules" "$BUNDLE/share/99-openmouse.rules"
# Root copy too: install-linux.sh installs the rules from its own directory
# (packaging.rs invariant), in both repo and packaged layouts.
install -Dm644 "$SCRIPT_DIR/99-openmouse.rules" "$BUNDLE/99-openmouse.rules"
install -Dm755 "$SCRIPT_DIR/install-linux.sh" "$BUNDLE/install-linux.sh"
install -Dm755 "$SCRIPT_DIR/uninstall-linux.sh" "$BUNDLE/uninstall-linux.sh"
printf '%s\n' "$VERSION" > "$BUNDLE/VERSION"

tar --sort=name --owner=0 --group=0 --numeric-owner -czf "$OUT/$NAME" -C "$STAGE" openmouse
(cd "$OUT" && sha256sum "$NAME" > "$NAME.sha256")
SHA256="$(cut -d' ' -f1 "$OUT/$NAME.sha256")"
SIZE="$(stat -c%s "$OUT/$NAME")"
URL="https://github.com/OpenMouse-Project/Desktop/releases/download/$TAG/$NAME"

python3 - "$OUT/latest.json" "$VERSION" "$PLATFORM" "$URL" "$SHA256" "$SIZE" "${RELEASE_NOTES:-OpenMouse v$VERSION}" <<'PY'
import json, os, sys
path, version, platform, url, sha256, size, notes = sys.argv[1:8]
data = {"version": version, "notes": notes, "platforms": {}}
if os.path.exists(path):
    try:
        old = json.load(open(path))
        if isinstance(old.get("platforms"), dict):
            data["platforms"] = old["platforms"]
    except Exception:
        pass
data["platforms"][platform] = {"url": url, "sha256": sha256, "size": int(size)}
if not data.get("notes"):
    data["notes"] = notes
json.dump(data, open(path, "w"), indent=2)
print(json.dumps(data, indent=2))
PY
echo "wrote $OUT/$NAME (+ .sha256) and updated $OUT/latest.json"