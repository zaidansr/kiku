#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
python3 ../prepare.py
mkdir -p lib/{ios,sim,mac} Assets.xcassets/AppIcon.appiconset
icons=Assets.xcassets/AppIcon.appiconset
for size in 16 32 64 128 256 512 1024; do
  sips -z "$size" "$size" ../../docs/app/icon-512.png --out "$icons/$size.png" >/dev/null
done
python3 - <<'PY'
import json
from pathlib import Path
p=Path("Assets.xcassets")
info={"author":"xcode","version":1}
(p/"Contents.json").write_text(json.dumps({"info":info}))
images=[{"idiom":"mac","size":f"{size}x{size}","scale":f"{scale}x","filename":f"{size*scale}.png"} for size in (16,32,128,256,512) for scale in (1,2)]
images.append({"platform":"ios","idiom":"universal","size":"1024x1024","filename":"1024.png"})
(p/"AppIcon.appiconset/Contents.json").write_text(json.dumps({"info":info,"images":images}))
PY
export CARGO_TARGET_DIR="$PWD/../target"
for target in aarch64-apple-darwin x86_64-apple-darwin aarch64-apple-ios aarch64-apple-ios-sim; do
  rustup target add "$target"
  cargo rustc --manifest-path ../Cargo.toml --locked --release --lib --target "$target" --crate-type staticlib
done
lib() { echo "$CARGO_TARGET_DIR/$1/release/libkiku_native.a"; }
lipo -create "$(lib aarch64-apple-darwin)" "$(lib x86_64-apple-darwin)" -output lib/mac/libkiku_native.a
cp "$(lib aarch64-apple-ios)" lib/ios/
cp "$(lib aarch64-apple-ios-sim)" lib/sim/
xcodegen generate
build() {
  xcodebuild -quiet -project Kiku.xcodeproj -scheme "$1" -configuration Release -derivedDataPath "$PWD/out" -destination "$2" CODE_SIGNING_ALLOWED=NO "${@:3}" build
}
build KikuMac 'generic/platform=macOS' 'ARCHS=arm64 x86_64' ONLY_ACTIVE_ARCH=NO
app=out/Build/Products/Release/Kiku.app
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --keepParent "$app" Kiku-Mac.zip
build KikuMobile 'generic/platform=iOS' ARCHS=arm64
build KikuMobile 'generic/platform=iOS Simulator' ARCHS=arm64
ditto -c -k --keepParent out/Build/Products/Release-iphonesimulator/Kiku.app Kiku-Simulator.zip
zip -qr Kiku-Xcode.zip Kiku.xcodeproj Mac-Info.plist Mobile-Info.plist Kiku.swift UI.swift Bridge.h credits.txt Assets.xcassets lib

