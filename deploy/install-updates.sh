#!/bin/sh
# Makes this Mac run update.sh every five minutes while you are logged in. Undo it with
#   launchctl bootout "gui/$(id -u)/spaceship.update"
#   rm ~/Library/LaunchAgents/spaceship.update.plist
set -eu
folder="$(cd "$(dirname "$0")" && pwd)"
plist="$HOME/Library/LaunchAgents/spaceship.update.plist"
mkdir -p "$HOME/Library/LaunchAgents"
rm -f "$plist"
plutil -create xml1 "$plist"
plutil -insert Label -string spaceship.update "$plist"
plutil -insert ProgramArguments -array "$plist"
plutil -insert ProgramArguments.0 -string "$folder/update.sh" "$plist"
plutil -insert StartInterval -integer 300 "$plist"
plutil -insert RunAtLoad -bool true "$plist"
plutil -insert StandardErrorPath -string "$HOME/Library/Logs/spaceship-update.log" "$plist"
launchctl bootout "gui/$(id -u)/spaceship.update" 2>/dev/null || true
launchctl bootstrap "gui/$(id -u)" "$plist"
echo "Checking for updates every 5 minutes. Errors go to ~/Library/Logs/spaceship-update.log"
