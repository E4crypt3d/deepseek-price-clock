#!/usr/bin/env bash
# Download the latest release and install DeepSeek Price Clock on macOS.
set -euo pipefail

ASSET="DeepSeekPriceClock-macos-universal.zip"
URL="https://github.com/E4crypt3d/deepseek-price-clock/releases/latest/download/${ASSET}"
DEST="${HOME}/Applications"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

echo "Downloading ${ASSET}..."
curl -fsSL -o "$TMP/app.zip" "$URL"
mkdir -p "$DEST"
rm -rf "$DEST/DeepSeekPriceClock.app"
ditto -x -k "$TMP/app.zip" "$DEST"
# The build is ad-hoc signed, not notarised; clear the quarantine flag so the
# first launch does not need a trip through System Settings.
xattr -dr com.apple.quarantine "$DEST/DeepSeekPriceClock.app" 2>/dev/null || true
open "$DEST/DeepSeekPriceClock.app"
echo "Installed to $DEST/DeepSeekPriceClock.app"
echo "Enable Start at login from the whale card; Quit stops the clock."
