#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
mac=out/Build/Products/Release/KotoBar.app
sim=out/Build/Products/Release-iphonesimulator/KotoBar.app
lipo "$mac/Contents/MacOS/KotoBar" -verify_arch arm64 x86_64
for key in NSMicrophoneUsageDescription NSSpeechRecognitionUsageDescription; do
  plutil -extract "$key" raw "$mac/Contents/Info.plist"
  plutil -extract "$key" raw "$sim/Info.plist"
done
check() {
  for i in {1..45}; do
    if grep -qs passed "$1/kotobar-test-ok" || grep -qs passed "$1/app.kotobar.reader/kotobar-test-ok"; then echo "PASS $2 Japanese reader"; return; fi
    sleep 1
  done
  echo "Failed to launch or read Japanese on $2"
  exit 1
}
"$mac/Contents/MacOS/KotoBar" --kotobar-smoke-test &
pid=$!
check "$HOME/Library/Caches" Mac
kill "$pid"
for device in iPhone iPad; do
  id=$(xcrun simctl list devices available -j | python3 -c "import json,sys; print(next(d['udid'] for k,v in json.load(sys.stdin)['devices'].items() if 'iOS' in k for d in v if '$device' in d['name']))")
  xcrun simctl bootstatus "$id" -b
  xcrun simctl install "$id" "$sim"
  xcrun simctl launch "$id" app.kotobar.reader --kotobar-smoke-test
  container=$(xcrun simctl get_app_container "$id" app.kotobar.reader data)
  check "$container/Library/Caches" "$device"
  xcrun simctl io "$id" screenshot "$device.png"
  xcrun simctl shutdown "$id"
done
