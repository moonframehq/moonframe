#!/bin/sh
# wlroots supplies the listening sockets, WM fd and Wayland connection.
set -eu
test -f "${XAUTHORITY:?}"
exec /usr/bin/Xwayland "$@" -auth "$XAUTHORITY" -nolisten tcp
