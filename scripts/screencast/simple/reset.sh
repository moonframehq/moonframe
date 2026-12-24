#!/bin/sh
# In the film's guest: Simple as on its first launch, with no chats kept.
pkill -f Simple.app/Contents/MacOS; pkill -f film/peer.py; pkill -f 'http.server 8123'
sleep 1
rm -rf "$HOME/.config/moonframe" "$HOME/.local/state/moonframe" "$HOME/Projects/crumb"
mkdir -p "$HOME/Projects"
# The plugin the film turns on: installed, and off.
app="$HOME/Apps/Simple.app/Contents/MacOS/moonframe"
"$app" mod link "$HOME/film/simple-threads" && "$app" mod disable simple-threads
open "$HOME/Apps/Simple.app"
sleep 5
"$HOME/film/drag" release
