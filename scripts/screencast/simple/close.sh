#!/bin/sh
# Ends the film on a closing screen: close.sh IN.mp4 OUT.mp4 ICON
# The last picture blurs and dims, the icon, the name and the address fade in
# over it, and everything fades to black.
set -eu
in=$1 out=$2 icon=$3
work=$(mktemp -d)
font=/System/Library/Fonts/SFNS.ttf
magick -size 1920x1080 xc:none \
	\( "$icon" -resize 200x200 \) -gravity center -geometry +0-150 -composite \
	-font "$font" -fill white -pointsize 84 -annotate +0+30 "Simple" \
	-fill "#ffffffb8" -pointsize 38 -annotate +0+120 "moonframe.dev/simple" \
	"PNG32:$work/card.png"
end=$(ffprobe -v error -select_streams v -show_entries stream=duration -of csv=p=0 "$in")
ffmpeg -v error -y -i "$in" -loop 1 -t 6 -framerate 60 -i "$work/card.png" -filter_complex "
	[0:v]split[film][tail];
	[tail]trim=start=$(echo "$end - 0.1" | bc),select='eq(n,0)',setpts=PTS-STARTPTS,
		loop=loop=-1:size=1,setpts=N/60/TB,fps=60,trim=duration=6,
		format=gbrp,gblur=sigma=130:steps=3,colorlevels=romax=0.62:gomax=0.62:bomax=0.62,noise=alls=3,format=yuv420p,setsar=1,settb=1/60[back];
	[1:v]format=rgba,fade=in:st=0.7:d=0.7:alpha=1[card];
	[back][card]overlay=shortest=1,fps=60,format=yuv420p,setsar=1,settb=1/60[closing];
	[film]fps=60,format=yuv420p,setsar=1,settb=1/60[film60];
	[film60][closing]xfade=transition=fade:duration=0.9:offset=$(echo "$end - 0.9" | bc),
		fade=out:st=$(echo "$end + 4.2" | bc):d=0.8[v];
	[0:a]apad=pad_dur=5.1[a]" \
	-map '[v]' -map '[a]' -t "$(echo "$end + 5.05" | bc)" \
	-c:v libx264 -preset medium -crf 18 -pix_fmt yuv420p -c:a aac -b:a 192k -movflags +faststart "$out"
