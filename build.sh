#!/bin/sh
# Builds and installs Pinch.app.
# Each rebuild changes the app's signature, so macOS asks for Accessibility permission again.
set -e
cd "$(dirname "$0")"
APP="/Applications/Pinch.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
rustc --edition 2021 -O main.rs -o "$APP/Contents/MacOS/Pinch"
cp Info.plist "$APP/Contents/"
cp AppIcon.icns MenuIcon.png "$APP/Contents/Resources/"
codesign --force --sign - "$APP"
echo "Installed $APP"
