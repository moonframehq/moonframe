#!/bin/bash
set -eu
cd "$(dirname "$0")"
cc -Wall -Wextra -O2 -o isolate isolate.c -lseccomp
cc -Wall -Wextra -O2 -shared -fPIC -o display.so display.c -lX11 -lXdamage
cc -Wall -Wextra -O2 -shared -fPIC -o present.so present.c
