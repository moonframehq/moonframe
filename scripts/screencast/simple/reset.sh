#!/bin/sh
# In the film's guest: Simple as on its first launch, with no chats kept.
pkill -f Simple.app/Contents/MacOS; pkill -f film/peer.py; pkill -f 'http.server 8123'
killall Finder 2>/dev/null # with any window of its own
sleep 1
pkill -f Simple.app/Contents/MacOS # its scheduler, if it was just starting
rm -rf "$HOME/.config/moonframe" "$HOME/.local/state/moonframe" "$HOME/Projects/crumb" "$HOME/film/studio/.local"
/usr/bin/python3 "$HOME/film/logs.py"
mkdir -p "$HOME/Projects" "$HOME/.local/state/moonframe"
# As if it just looked for an update: it must not offer one while recording.
touch "$HOME/.local/state/moonframe/update-checked-simple"
logs=$HOME/film/logs
open --env CLAUDE_CONFIG_DIR="$logs/claude" --env CODEX_HOME="$logs/codex" --env PI_CODING_AGENT_DIR="$logs/pi" \
	"$HOME/Apps/Simple.app"
sleep 5
"$HOME/film/drag" release
