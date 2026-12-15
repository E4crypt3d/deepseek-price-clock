#!/usr/bin/env bash
# Build the universal macOS app bundle. Run on macOS (GitHub's macOS runner
# does this); needs both Rust targets and the Xcode command line tools.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
CRATE="$ROOT/macos/rust"
DIST="$ROOT/macos/dist"
APP="$DIST/DeepSeekPriceClock.app"
VERSION="$(sed -n 's/.*"version": "\([^"]*\)".*/\1/p' "$ROOT/package.json" | head -1)"
VERSION="${VERSION:-1.1.1}"

rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
cargo build --release --locked --manifest-path "$CRATE/Cargo.toml" --target aarch64-apple-darwin
cargo build --release --locked --manifest-path "$CRATE/Cargo.toml" --target x86_64-apple-darwin

rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

lipo -create \
    "$CRATE/target/aarch64-apple-darwin/release/deepseek-price-clock" \
    "$CRATE/target/x86_64-apple-darwin/release/deepseek-price-clock" \
    -output "$APP/Contents/MacOS/DeepSeekPriceClock"
chmod 0755 "$APP/Contents/MacOS/DeepSeekPriceClock"

# Build the .icns from the generated 1024 px artwork.
ICONSET="$DIST/AppIcon.iconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET"
SRC="$CRATE/assets/app-icon-1024.png"
for spec in "16 16x16" "32 16x16@2x" "32 32x32" "64 32x32@2x" \
            "128 128x128" "256 128x128@2x" "256 256x256" \
            "512 256x256@2x" "512 512x512" "1024 512x512@2x"; do
    size="${spec%% *}"
    name="${spec#* }"
    sips -z "$size" "$size" "$SRC" --out "$ICONSET/icon_${name}.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>DeepSeek Price Clock</string>
    <key>CFBundleExecutable</key>
    <string>DeepSeekPriceClock</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.e4crypt3d.deepseek-price-clock</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>DeepSeek Price Clock</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSUIElement</key>
    <true/>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSHumanReadableCopyright</key>
    <string>MIT (c) 2026 E4crypt3d. Pricing rules (c) 2026 deepakness.</string>
</dict>
</plist>
PLIST

# Ad-hoc sign so Apple Silicon accepts the binary and Gatekeeper can show a
# normal "Open" prompt (notarisation needs a Developer ID, not shipped here).
if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$APP" >/dev/null
fi

ZIP="$DIST/DeepSeekPriceClock-macos-universal.zip"
rm -f "$ZIP"
(cd "$DIST" && ditto -c -k --sequesterRsrc --keepParent "DeepSeekPriceClock.app" "$ZIP")
echo "Built $APP"
echo "Packaged $ZIP ($(stat -f%z "$ZIP" 2>/dev/null || stat -c%s "$ZIP") bytes)"
