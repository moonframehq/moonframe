#!/bin/sh
# In the film's guest: a desktop with a look of its own, and Simple as on its
# first launch.
#   desktop.sh dark|light [WALLPAPER.heic]    without one, macOS's own
app=$(defaults read "$HOME/Apps/Simple.app/Contents/Info" CFBundleIdentifier)
pkill -f Simple.app/Contents/MacOS
if [ "$1" = light ]; then
	defaults write "$app" NSRequiresAquaSystemAppearance -bool YES
else
	defaults delete "$app" NSRequiresAquaSystemAppearance 2>/dev/null
fi
picture=/System/Library/CoreServices/DefaultDesktop.heic
[ -z "${2:-}" ] || picture="/System/Library/Desktop Pictures/$2"
osascript -l JavaScript - "$picture" <<'JS' >/dev/null
ObjC.import("AppKit")
function run(args) {
	const url = $.NSURL.fileURLWithPath(args[0])
	$.NSWorkspace.sharedWorkspace.setDesktopImageURLForScreenOptionsError(url, $.NSScreen.mainScreen, $(), null)
}
JS
sh "$HOME/film/reset.sh"
