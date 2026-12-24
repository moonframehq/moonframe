#!/bin/sh
# Makes the film, from the repository's root with ELEVENLABS_API_KEY set:
#   make.sh SKILL_DIR MACHINE                 records it and voices it
#   make.sh SKILL_DIR MACHINE --skip-record   voices the last take again
# SKILL_DIR is the feature-screencast skill. README.md says how to prepare
# MACHINE.
set -eu
here=$(dirname "$0")
skill=$1 machine=$2
shift 2
python3 "$here/film.py" "$skill" "$here/features/simple-tour.json" --machine "$machine" \
	--tts elevenlabs:eric --langs en "$@"
# The opening's other windows, unless they are kept from an earlier film.
[ -d target/film/windows ] || python3 "$here/windows.py" "$skill" "$machine"
out=target/screencasts/default/elevenlabs-eric/simple-tour
python3 "$here/screens.py" "$skill" "$out.en.mp4" "$out.mp4" examples/simple/icon.png
rm "$out.en.mp4" "$out.en.srt"
ffmpeg -v error -y -ss 122 -i "$out.mp4" -frames:v 1 -q:v 3 "$out.jpg"
echo "$out.mp4"
