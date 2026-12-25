#!/bin/sh
# Builds and signs dist/Headroom.app. HEADROOM_SIGN names a certificate; without one it is signed for this Mac only.
set -eu
cd "$(dirname "$0")/.."
sign=${HEADROOM_SIGN:--}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=dist/Headroom.app
export RUSTFLAGS="--remap-path-prefix=$HOME=~"
cargo build --release
rm -rf "$app" && mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/headroom "$app/Contents/MacOS/headroom"
set=$(mktemp -d)/icon.iconset && mkdir "$set"
for size in 16 32 128 256 512; do
  sips -s format png -Z $size assets/icon.svg --out "$set/icon_${size}x$size.png" >/dev/null
  sips -s format png -Z $((size * 2)) assets/icon.svg --out "$set/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns "$set" -o "$app/Contents/Resources/icon.icns"
rm -rf "$(dirname "$set")"
cat >"$app/Contents/Info.plist" <<P
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>headroom</string>
<key>CFBundleIdentifier</key><string>app.headroom.mac</string>
<key>CFBundleName</key><string>Headroom</string>
<key>CFBundleDisplayName</key><string>Headroom</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>LSUIElement</key><true/>
<key>NSHighResolutionCapable</key><true/>
<key>NSDownloadsFolderUsageDescription</key><string>Headroom measures what is in Downloads, to show what takes space.</string>
</dict></plist>
P
codesign --force --options runtime -s "$sign" "$app"
codesign --verify --strict "$app"
echo "$app $version, $(du -sh "$app" | cut -f1 | tr -d ' ')"
