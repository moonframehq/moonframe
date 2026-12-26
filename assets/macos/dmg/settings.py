# dmgbuild settings for every release disk image (scripts/release/make-dmg.sh
# passes app, icon and background with -D). A 660x420 view with no toolbar or
# sidebar: the app on the left, the Applications shortcut on the right, over
# the background scripts/draw-dmg-background.swift draws for exactly these
# positions.
# ruff: noqa: F821 (dmgbuild provides `defines`)
import os.path

app = defines["app"]
# LZMA, about a quarter smaller than zlib; needs macOS 10.15.
format = "ULMO"
filesystem = "HFS+"
files = [app]
symlinks = {"Applications": "/Applications"}
icon = defines["icon"]
background = defines["background"]

# The height counts the title bar.
window_rect = ((200, 120), (660, 448))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
sidebar_width = 0
show_icon_preview = False
arrange_by = None
icon_size = 128
text_size = 13
label_pos = "bottom"
icon_locations = {
    os.path.basename(app): (170, 212),
    "Applications": (540, 212),
}
