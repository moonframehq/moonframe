#!/bin/sh
# Makes a virtual Mac ready for the film, from the repository's root:
#   prepare.sh SKILL_DIR MACHINE Simple.app
# Safe to run again, as after a change to peer.py or windows/.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
skill=$1 machine=$2 app=$3
sheprd=${SHEPRD:-/Applications/Sheprd.app/Contents/MacOS/sheprd}
host=192.168.64.1 # this Mac, on the virtual Macs' network

# What a build says when a script is to answer in its chats and it can't.
if grep -rq "requires a Moonframe chat-recording build" "$app/Contents/MacOS"; then
	echo "$app was built without the chat-recording feature: see README.md" >&2
	exit 1
fi

server=
stage=$(mktemp -d)
trap '[ -z "$server" ] || kill "$server"; rm -rf "$stage"' EXIT

# In smaller pieces than the skill's, which Sheprd refuses.
python3 -B -c '
import sys
sys.path.insert(0, sys.argv.pop(1))
import prepare
prepare.CHUNK = 6_000
prepare.main()' "$skill/scripts/guest" --machine "$machine"

mkdir "$stage/film" "$stage/serve"
cp -R "$here/peer.py" "$here/logs.py" "$here/said.py" "$here/reset.sh" "$here/desktop.sh" "$here/sheprd-acp.sh" "$here/windows" "$here/site" \
	"$stage/film/"
clang -O2 -arch arm64 -o "$stage/film/drag" "$here/drag.c" -framework ApplicationServices
export COPYFILE_DISABLE=1
tar -C "$stage" -czf "$stage/serve/film.tgz" film
tar -C "$(dirname "$app")" -czf "$stage/serve/app.tgz" "$(basename "$app")"
gzip -c "$(dirname "$sheprd")/sheprd-acp" >"$stage/serve/acp.gz"

python3 -m http.server 8931 --bind "$host" -d "$stage/serve" >/dev/null 2>&1 &
server=$!
sleep 1
"$sheprd" machine exec "$machine" --timeout 300 -- sh -c '
set -eu
get() { curl -sSf --retry 5 --retry-connrefused -o "/tmp/$1" "http://$0:8931/$1"; }
get film.tgz; get app.tgz; get acp.gz
mkdir -p "$HOME/Apps" "$HOME/Projects"
tar -C "$HOME" -xzf /tmp/film.tgz

# Simple, with the scripted agent in place of Claude.
pkill -x moonframe || true
rm -rf "$HOME/Apps/Simple.app" # files an earlier build had would stay in it
tar -C "$HOME/Apps" -xzf /tmp/app.tgz
app=$HOME/Apps/Simple.app
chat=$app/Contents/Resources/bundle/app/providers/chat
if ! grep -q "^fixture" "$chat/provider.toml"; then
	sed -i "" "s/^agent = \"claude\"/agent = \"Mockup\"\\
fixture = \"film.json\"/" "$chat/provider.toml"
fi
echo "{}" >"$chat/film.json"
# "Studio", the other computer of the film, is a folder of this one: what would go
# over SSH is run with that folder as the home.
if ! grep -q "^machines" "$chat/provider.toml"; then
	echo "machines = [{ id = \"studio\", name = \"Studio\", command = [\"/usr/bin/env\", \"HOME=$HOME/film/studio\", \"/bin/sh\", \"-c\"] }]" >/tmp/machines
	sed -i "" "/^\[settings\]/r /tmp/machines" "$chat/provider.toml"
fi
codesign -f -s - "$app"
grep -q "^agent = \"Mockup\"" "$chat/provider.toml"

# The program Simple runs its chats in, and the stand-in that starts the peer.
acp=$HOME/Applications/Sheprd.app/Contents/MacOS
mkdir -p "$acp"
gunzip -c /tmp/acp.gz >"$acp/sheprd-acp-real"
cp "$HOME/film/sheprd-acp.sh" "$acp/sheprd-acp"
chmod +x "$acp/sheprd-acp" "$acp/sheprd-acp-real" "$HOME/film/peer.py" "$HOME/film/drag"
studio=$HOME/film/studio
mkdir -p "$studio/Applications/Sheprd.app/Contents"
ln -sfn "$acp" "$studio/Applications/Sheprd.app/Contents/MacOS"
echo "PS1=\"%1~ %# \"" >"$HOME/.zshrc"
echo "unsetopt PROMPT_SP" >>"$HOME/.zshrc" # its padding shows while a window is still opening

# The Dock and the menu bar show, so it reads as the real Mac it is. Their
# sizes place the window, and so every click in features/simple-tour.json.
defaults write com.apple.dock autohide -bool false
defaults write com.apple.dock tilesize -int 40
defaults write com.apple.dock show-recents -bool false
defaults write com.apple.dock magnification -bool false
defaults write NSGlobalDomain _HIHideMenuBar -bool false
killall Dock
# Once per copy of the app, macOS says that it runs in the background, which
# would be over the film: the first launch is here, and the notice swiped away.
sh "$HOME/film/reset.sh"
sleep 3
"$HOME/film/drag" 1330 90 1590 90 300
' "$host"
echo "$machine is ready"
