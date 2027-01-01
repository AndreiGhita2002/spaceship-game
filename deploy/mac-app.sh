#!/bin/sh
# Packs the client as a Mac app, with the floorplan editor next to it: mac-app.sh PROGRAM EDITOR APP
set -eu
contents="$3/Contents"
mkdir -p "$contents/MacOS"
cp "$1" "$contents/MacOS/spaceship"
cp "$2" "$contents/MacOS/editor"
plist="$contents/Info.plist"
plutil -create xml1 "$plist"
plutil -insert CFBundleExecutable -string spaceship "$plist"
plutil -insert CFBundleIdentifier -string io.github.andreighita2002.spaceship "$plist"
plutil -insert CFBundleName -string Spaceship "$plist"
plutil -insert CFBundlePackageType -string APPL "$plist"
plutil -insert CFBundleShortVersionString -string "$("$(dirname "$0")/version.sh" | tr -d v)" "$plist"
plutil -insert LSMinimumSystemVersion -string 11.0 "$plist"
plutil -insert NSHighResolutionCapable -bool true "$plist"
# Not a real signature, but Macs with ARM refuse programs without any.
codesign --force --sign - "$contents/MacOS/editor"
codesign --force --sign - "$3"
