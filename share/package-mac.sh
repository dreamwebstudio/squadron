#!/bin/sh
# Makes dist/Squadron-Mac.zip, for both kinds of Mac. Run it on a Mac with Rust and Apple's command line tools.
set -e
cd "$(dirname "$0")/.."
root=$(pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MACOSX_DEPLOYMENT_TARGET=11.0
# Rust writes the path of its source files into the app. Shorten them, so your name is not in it.
export RUSTFLAGS="--remap-path-prefix=$HOME=home --remap-path-prefix=$root=squadron"
for target in aarch64-apple-darwin x86_64-apple-darwin; do
  cargo build --release --locked --features share --target "$target" --target-dir target/share
done

box=dist/mac
rm -rf "$box" dist/Squadron-Mac.zip
mkdir -p "$box/Squadron.app/Contents/MacOS" "$box/Squadron.app/Contents/Resources" "$box/logo.iconset"
lipo -create -output "$box/Squadron.app/Contents/MacOS/squadron" target/share/aarch64-apple-darwin/release/squadron target/share/x86_64-apple-darwin/release/squadron
for size in 16 32 128 256 512; do
  sips -z $size $size art/logo.png --out "$box/logo.iconset/icon_${size}x${size}.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) art/logo.png --out "$box/logo.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns -o "$box/Squadron.app/Contents/Resources/logo.icns" "$box/logo.iconset"
rm -r "$box/logo.iconset"
# LSUIElement: Squadron's window belongs to the browser, so it needs no place in the Dock of its own.
cat > "$box/Squadron.app/Contents/Info.plist" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Squadron</string>
  <key>CFBundleIdentifier</key><string>studio.dreamweb.squadron-monitor</string>
  <key>CFBundleExecutable</key><string>squadron</string>
  <key>CFBundleIconFile</key><string>logo</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
</dict></plist>
END
plutil -lint "$box/Squadron.app/Contents/Info.plist"
# Signed without a paid certificate: Apple's own chips refuse an app that has no signature at all.
codesign --force --sign - "$box/Squadron.app"
codesign --verify --strict "$box/Squadron.app"
if grep -q "/$(id -un)/" "$box/Squadron.app/Contents/MacOS/squadron"; then echo "Your name is in the app, so it was not packaged."; exit 1; fi
cp "share/Read me first (Mac).txt" "$box/Read me first.txt"
ditto -c -k "$box" dist/Squadron-Mac.zip
ls -l dist/Squadron-Mac.zip
