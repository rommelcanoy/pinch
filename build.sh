#!/bin/sh
# Builds and installs Scroll Zoom.app.
# Each rebuild changes the app's signature, so macOS asks for Accessibility permission again.
set -e
cd "$(dirname "$0")"
APP="/Applications/Scroll Zoom.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
rustc --edition 2021 -O main.rs -o "$APP/Contents/MacOS/ScrollZoom"
cp Info.plist "$APP/Contents/"
cp AppIcon.icns "$APP/Contents/Resources/"
codesign --force --sign - "$APP"
echo "Installed $APP"
