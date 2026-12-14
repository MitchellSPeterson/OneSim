#!/usr/bin/env bash
# Install a prebuilt OneSim release archive into ${ONESIM_INSTALL_DIR:-$HOME/.local}.
#
# Usage: curl -fsSL https://raw.githubusercontent.com/MitchellSPeterson/OneSim/main/scripts/install.sh | bash
set -euo pipefail

REPO="${ONESIM_REPO:-MitchellSPeterson/OneSim}"
INSTALL_DIR="${ONESIM_INSTALL_DIR:-$HOME/.local}"
VERSION="${ONESIM_VERSION:-latest}"

OS="$(uname -s)"
ARCH="$(uname -m)"
case "$OS" in
  Darwin)
    case "$ARCH" in
      arm64|aarch64) SLUG="darwin-arm64" ;;
      x86_64|amd64) SLUG="darwin-x64" ;;
      *) echo "unsupported macOS architecture: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  Linux)
    case "$ARCH" in
      arm64|aarch64) SLUG="linux-arm64" ;;
      x86_64|amd64) SLUG="linux-x64" ;;
      *) echo "unsupported Linux architecture: $ARCH" >&2; exit 1 ;;
    esac
    ;;
  *)
    echo "install.sh supports macOS and Linux; download the Windows zip from https://github.com/$REPO/releases" >&2
    exit 1
    ;;
esac

if [ "$VERSION" = "latest" ]; then
  TAG="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" \
    | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -1)"
  [ -n "$TAG" ] || { echo "could not resolve latest release tag for $REPO" >&2; exit 1; }
else
  TAG="$VERSION"
fi

VER_NUM="${TAG#v}"
ARCHIVE="onesim-${VER_NUM}-${SLUG}.tar.gz"
BASE_URL="https://github.com/$REPO/releases/download/$TAG"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "Downloading OneSim $TAG ($SLUG)..." >&2
curl -fsSL -o "$TMP/$ARCHIVE" "$BASE_URL/$ARCHIVE"
curl -fsSL -o "$TMP/$ARCHIVE.sha256" "$BASE_URL/$ARCHIVE.sha256"

if command -v sha256sum >/dev/null 2>&1; then
  (cd "$TMP" && sha256sum -c "$ARCHIVE.sha256")
else
  (cd "$TMP" && shasum -a 256 -c "$ARCHIVE.sha256")
fi

tar -C "$TMP" -xzf "$TMP/$ARCHIVE"
SRC="$TMP/onesim-${VER_NUM}-${SLUG}"

mkdir -p "$INSTALL_DIR/bin" "$INSTALL_DIR/share"
cp "$SRC/bin/onesim" "$INSTALL_DIR/bin/onesim"
chmod +x "$INSTALL_DIR/bin/onesim"
rm -rf "$INSTALL_DIR/share/onesim"
cp -R "$SRC/share/onesim" "$INSTALL_DIR/share/onesim"

echo "Installed OneSim to $INSTALL_DIR/bin/onesim" >&2
case ":$PATH:" in
  *":$INSTALL_DIR/bin:"*) ;;
  *) echo "Add $INSTALL_DIR/bin to your PATH, then run: onesim open /path/to/app" >&2 ;;
esac
