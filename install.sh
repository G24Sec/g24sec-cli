#!/bin/sh
# g24 installer: download the latest release binary from the public repo.
#
#   curl -fsSL https://g24sec.tech/cli.sh | sh
#
# Re-run the same command to update an existing install.
# Overrides: G24_VERSION (e.g. v0.4.0), G24_INSTALL_DIR (default ~/.local/bin).

set -eu

REPO="G24Sec/g24sec-cli"
BIN="g24"
VERSION="${G24_VERSION:-latest}"
INSTALL_DIR="${G24_INSTALL_DIR:-$HOME/.local/bin}"

os=$(uname -s)
case "$os" in
  Linux) os=linux ;;
  Darwin) os=macos ;;
  *) echo "g24: unsupported operating system: $os" >&2; exit 1 ;;
esac

arch=$(uname -m)
case "$arch" in
  x86_64|amd64) arch=x86_64 ;;
  aarch64|arm64) arch=aarch64 ;;
  *) echo "g24: unsupported architecture: $arch" >&2; exit 1 ;;
esac

asset="$BIN-$arch-$os"
if [ "$VERSION" = latest ]; then
  base="https://github.com/$REPO/releases/latest/download"
else
  base="https://github.com/$REPO/releases/download/$VERSION"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "g24: downloading $asset ..."
curl --proto '=https' --tlsv1.2 -fsSL "$base/$asset" -o "$tmp/$asset"

if curl --proto '=https' --tlsv1.2 -fsSL "$base/$asset.sha256" -o "$tmp/$asset.sha256" 2>/dev/null; then
  if command -v sha256sum >/dev/null 2>&1; then
    ( cd "$tmp" && sha256sum -c "$asset.sha256" >/dev/null )
  else
    ( cd "$tmp" && shasum -a 256 -c "$asset.sha256" >/dev/null )
  fi
  echo "g24: checksum verified"
else
  echo "g24: warning: no checksum published for this release" >&2
fi

mkdir -p "$INSTALL_DIR"
install -m 0755 "$tmp/$asset" "$INSTALL_DIR/$BIN"
echo "g24: installed $INSTALL_DIR/$BIN"

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) echo "g24: add it to your PATH: export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac

"$INSTALL_DIR/$BIN" --version
