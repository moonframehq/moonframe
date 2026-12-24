# M16 · A desktop that wears a look

Windows overlap, share frames as tabs, and live on screens that slide over
each other. How all of it looks comes from a folder of Luau. The first look
is **Low Tide**: Amiga screens and BeOS tabs, on warm paper and brass.

![Low Tide with a terminal and a note](screenshots/desk.png)

## Use it

- Click a window to raise it. Drag its tab to move it, its edges to resize.
- Drop a tab on another window's tabs and they share a frame. Drag a
  background tab away and it is a window again.
- The left gadget closes a tab, the right one zooms the window and back.
- Drag a screen's bar down to see the screen behind. It stays where you let
  go, and both take clicks and keys. The gadget at the right swaps them.
- The panel starts apps or brings them forward. Its power button closes
  every app, then turns the machine off.

| Keys | |
| --- | --- |
| **Alt+Tab**, **Alt+Shift+Tab** | next or previous window |
| **Alt+1** to **Alt+4** | go to a screen |
| **Alt+M** | send the front screen back |
| **Alt+Down** | split the screens, or close the split |
| **Alt+Q** | close the window |
| **Alt+L** | wear the next look |

![An app running on the screen behind](screenshots/screens.png)

## Run it

Use the [M10 prerequisites](../m10/README.md). From the repository root:

```sh
work=$(mktemp -d)
sh meridian/river/m09/build.sh --desktop "$work/image"
python3 -B meridian/river/m16/looks.py "$work/image" "$work/home"
python3 -B meridian/river/m16/check.py "$work/image" "$work/check"
```

The first Python command opens a window to use. The second drives the same
desktop with a real mouse and keyboard, checks what the screen shows, and
saves its pictures and log.

## Make a look

A look is a folder with a `look.luau`. In the guest they are in `~/Looks`,
copied there on the first boot and yours from then on. Save a file and the
desktop changes at once. A mistake is logged, and the last good look stays.

`look.luau` returns `name`, `frame` (the space around a window: `left`,
`top`, `right`, `bottom` and `shadow`), `bar` (height of a screen's bar),
`stack` (whether windows share frames) and four functions that return shapes:

| Function | Gets | Clickable names |
| --- | --- | --- |
| `window(w)` | `width`, `height`, `focused`, `tabs` | `tab:N`, `close:N`, `zoom`, `resize:s`, `resize:e`, `resize:se` |
| `screen(s)` | `width`, `height`, `name`, `index`, `front`, `apps` | `pull`, `depth`, `open:ID` |
| `panel(p)` | `time`, `screens`, `front`, `apps` | `app:ID`, `quit`, `look` |
| `cursor()` | nothing | none |

A shape is a `rect`, `ellipse`, `poly`, `text`, `image` or `shadow`. `hit`
gives it a clickable name. A plain list with `x` and `y` moves what it
holds. `use "part"` loads another file of the folder. A look only draws: it
runs in a sandbox, cannot read outside its folder, and is stopped after
250 ms. What a click does is the same in every look, and is in
[`src/looks`](../src/looks).

To see a look without booting anything:

```sh
cd meridian/river
cargo run --release -p meridian-look --example preview -- looks/low-tide out.png FONTS
```

## Scope and measurement

Moving, raising and pulling only place surfaces that are already drawn.
Nothing is painted unless the look returns another drawing, and an idle
desktop wakes once a minute for its clock.

Measured by `check.py` in the guest (2 CPUs, software rendering, Apple
Silicon host), over 264 steps of moves, stacking, tearing and pulls: a step
that only moves things takes the window manager under 0.4 ms. Tearing off a
tab paints two frames in one step and takes 9 to 15 ms, so it misses one
frame at 120 Hz. The check allows two such steps. These times leave out the
compositor's own work and say nothing about a real display.

The guest has one output. The clock is UTC. Windows start in the places
`session/desktop.json` gives, not where they were left. The apps are the
ones from earlier milestones and `foot`. Apps that draw their own title bar
keep it.
