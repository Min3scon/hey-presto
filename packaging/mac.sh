#!/bin/bash
# Makes dist/Hey-Presto-Mac.zip, one app for both Apple and Intel Macs. Run it on a Mac.
set -euo pipefail
cd "$(dirname "$0")/.."
export MACOSX_DEPLOYMENT_TARGET=13.0
app="dist/Hey Presto.app"
in="$app/Contents"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)

rustup target add aarch64-apple-darwin x86_64-apple-darwin
for t in aarch64-apple-darwin x86_64-apple-darwin; do cargo build --release --locked --target $t; done

rm -rf dist
mkdir -p "$in/MacOS" "$in/Frameworks" "$in/Resources/speech"
exe="$in/MacOS/Hey Presto"
lipo -create -output "$exe" target/{aarch64,x86_64}-apple-darwin/release/hey-presto

# The speech engine, joined for both kinds of Mac.
arm=$(find target -type d -path '*osx-arm64-shared-lib/lib' | head -1)
intel=$(find target -type d -path '*osx-x64-shared-lib/lib' | head -1)
engine=libsherpa-onnx-c-api.dylib
runtime=$(otool -L "$arm/$engine" | sed -n 's|.*@rpath/\(libonnxruntime[^ ]*\).*|\1|p')
for l in "$engine" "$runtime"; do lipo -create -output "$in/Frameworks/$l" "$arm/$l" "$intel/$l"; done

# Look for libraries inside the app, and forget where they were on the machine that built it.
for f in "$exe" "$in/Frameworks/$engine"; do
  otool -l "$f" | sed -n 's/^ *path \(.*\) (offset.*/\1/p' | sort -u | while read -r p; do install_name_tool -delete_rpath "$p" "$f" 2>/dev/null; done || true
done
install_name_tool -add_rpath @executable_path/../Frameworks "$exe"
install_name_tool -add_rpath @loader_path "$in/Frameworks/$engine"

model=sherpa-onnx-nemo-parakeet_tdt_transducer_110m-en-36000-int8
[ -d "target/$model" ] || curl -fsSL "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/$model.tar.bz2" | tar xj -C target
vad=silero_vad_v5.onnx
[ -f "target/$vad" ] || curl -fsSL "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/$vad" -o "target/$vad"
# The model again with its weights in files of their own, so macOS reads them as needed and the app stays small in memory.
DYLD_LIBRARY_PATH="$arm:$intel" "target/$(uname -m | sed s/arm64/aarch64/)-apple-darwin/release/hey-presto" pack "target/$model" "$in/Resources/speech"
cp "target/$vad" "$in/Resources/speech/"
cp LICENSE CREDITS.md "$in/Resources/"
cp assets/bpe.vocab "$in/Resources/speech/"

mkdir -p target/icon.iconset
for s in 16 32 128 256 512; do
  sips -z $s $s assets/icon.png --out "target/icon.iconset/icon_${s}x$s.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) assets/icon.png --out "target/icon.iconset/icon_${s}x$s@2x.png" >/dev/null
done
iconutil -c icns -o "$in/Resources/icon.icns" target/icon.iconset

cat > "$in/Info.plist" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>com.heypresto.app</string>
  <key>CFBundleName</key><string>Hey Presto</string>
  <key>CFBundleExecutable</key><string>Hey Presto</string>
  <key>CFBundleIconFile</key><string>icon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>$MACOSX_DEPLOYMENT_TARGET</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSMicrophoneUsageDescription</key><string>Hey Presto listens for what you want done. Speech is turned into words on this Mac.</string>
  <key>NSAppleEventsUsageDescription</key><string>Hey Presto uses your other apps to do what you ask.</string>
</dict></plist>
END

# Signed without an Apple developer account, so the first open needs a yes in System Settings.
for l in "$in"/Frameworks/*; do codesign --force --sign - "$l"; done
codesign --force --sign - --entitlements packaging/mac.entitlements "$app"
codesign --verify --deep --strict "$app"
ditto -c -k --keepParent "$app" dist/Hey-Presto-Mac.zip
