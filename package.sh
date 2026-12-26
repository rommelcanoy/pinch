#!/bin/sh
# Packs the installed Pinch.app into Pinch.dmg (open it, drag Pinch to Applications).
# Run ./build.sh first. It copies the installed app so your Accessibility grant is kept.
set -e
cd "$(dirname "$0")"
STAGE=$(mktemp -d)
cp -R /Applications/Pinch.app "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname Pinch -srcfolder "$STAGE" -ov -format UDZO Pinch.dmg
rm -rf "$STAGE"
