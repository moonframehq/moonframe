-- Types for Moonframe modules: the `ui`, `mod`, `style`, and `log`
-- globals the host gives every script. `just types` checks app/ against
-- them in strict mode; editors with luau-lsp read them for completion.
-- They need Luau's new type solver (luau-lsp's `--flag:LuauSolverV2=true`,
-- or the editor's "new solver" setting): `use` is typed by a type function.
--
-- These mirror what the host accepts (crates/moonframe-core). The host still
-- checks every value at run time; types catch mistakes before it runs.

-- Values that cross between a module and the host: messages and state.
export type Data = nil | boolean | number | string | { [any]: any }

export type Space = "none" | "small" | "normal" | "large"
export type Tone = "normal" | "muted" | "accent" | "success" | "warning" | "danger"
export type TextSize = "small" | "normal" | "large" | "title" | "headline" | "display" | "hero"
-- A step on the theme's scale, or pixels from 6 to 96 at 100% zoom (both
-- grow with the page zoom): `size = 15` for text that must match a design.
export type FontSize = TextSize | number
export type Weight = "light" | "normal" | "medium" | "semibold" | "bold"
export type Align = "stretch" | "start" | "center" | "end"
export type Justify = "start" | "center" | "end" | "between"
export type Surface = "background" | "sidebar" | "muted" | "secondary"
export type Edge = "none" | "all" | "top" | "bottom" | "left" | "right"
export type Border = boolean | Edge
export type Direction = "row" | "column"
export type Variant = "normal" | "primary" | "ghost" | "outline" | "danger"
export type Command = "quit" | "relaunch" | "reload" | "toggle-theme" | "show-plugins" | "show-themes" | "inspect" | "pick-element" | "inspect-layout" | "minimize" | "maximize" | "toggle-fullscreen" | "close-window" | "check-for-updates" | "forget-sign-ins" | "new-window" | "activate" | BrowserCommand
-- Run on the `ui.browser` the control's `browser` key names.
export type BrowserCommand = "browser-back" | "browser-forward" | "browser-reload" | "browser-stop" | "browser-open"

-- `#rrggbb`, a palette name, or a theme color, optionally `name/NN`.
export type Color = string
-- A space name or pixels.
export type Spacing = Space | number
-- One spacing, `{ y, x }`, `{ top, right, bottom, left }`, or named edges.
-- The list and the named edges share one table type: Luau's new solver
-- cannot match a table literal against a union of two table types.
export type Sides = Spacing | {
	[number]: Spacing,
	x: Spacing?,
	y: Spacing?,
	top: Spacing?,
	right: Spacing?,
	bottom: Spacing?,
	left: Spacing?,
}
export type ShadowLayer = {
	x: number?,
	y: number?,
	blur: number?,
	spread: number?,
	color: Color?,
	inset: boolean?,
}
-- A preset (`"small"`), a CSS string (`"0 4px 12px #0003"`), a layer, or layers.
export type Shadow = string | ShadowLayer | { string | ShadowLayer }
export type TransitionKind = "slide" | "fade" | "slide-fade" | "rise" | "pop" | "none"
-- `"slide 220ms ease-out"`, or a table; durations are ms, `"220ms"`, or a speed.
export type Transition = string | {
	kind: TransitionKind?,
	duration: (number | string)?,
	curve: string?,
	-- Wait before moving, as CSS's transition-delay.
	delay: (number | string)?,
}

export type Style = {
	background: Color?,
	-- A linear gradient over the background: `"180deg, #ffa53a, #ff6200"`
	-- (0 runs up, 90 right, 180 down, the default), or `{ from, to, angle }`.
	gradient: (string | { from: Color, to: Color, angle: number? })?,
	color: Color?,
	border: Border?,
	border_color: Color?,
	-- One radius, or each corner's clockwise from the top left as in CSS:
	-- { 8, 8, 0, 0 } rounds the top only.
	radius: (number | { number })?,
	padding: Sides?,
	gap: Spacing?,
	margin: Sides?,
	shadow: Shadow?,
	-- A step, or pixels from 6 to 96 (`size = 15`); children inherit it.
	size: FontSize?,
	-- The older spelling of `size` in pixels (6 to 64); it wins over `size`
	-- in the same table.
	font_size: number?,
	-- A line's height as a multiple of the text's size, 0.8 to 3 (1.7 for
	-- a page meant for reading); children inherit it.
	line_height: number?,
	weight: Weight?,
	font: ("sans" | "mono")?,
	-- Letter case of a text: `upper` for headings.
	case: ("upper" | "lower" | "none")?,
	opacity: number?,
	-- Pixels, under the element's own `width` and `height`: what a named
	-- state's rule can change (`[".drawer:closed"] = { width = 48 }`).
	width: number?,
	height: number?,
	-- How a pane, popover or overlay shows and hides, a keyed child arrives
	-- and goes, and an element with a `state` moves to its next state's look
	-- (colors, opacity, width and height ease between the two).
	transition: Transition?,
	-- Replaces the transition's delay (ms, or "40ms"): set from an item's
	-- index so a list's items move one after another (a staggered fade).
	delay: (number | string)?,
	-- Hide what overflows the box instead of drawing it outside.
	clip: boolean?,
}

-- What a `ui` function returns; the host reads its fields.
export type Element = { type: string }
-- A child: an element, a string (plain text), or false/nil (skipped).
export type Child = Element | string | false | nil
-- Class names: `"a b"` or `{ "a", "b" }`.
export type Class = string | { string }

-- Where `float` pins an element over its parent.
export type FloatAt =
	"top-left"
	| "top-right"
	| "bottom-left"
	| "bottom-right"
	| "top"
	| "bottom"
	| "left"
	| "right"
	| "fill"
-- Out of the flow, over the parent: pinned to an edge or corner
-- (`"top-right"`), set in from it (`{ at = "top-right", inset = 4 }`), or at
-- pixel offsets from its edges (`{ top = -4, right = -4 }`, negative overhangs).
-- One table type for both tables, as for `Sides`; `at` takes no offsets.
export type Float = FloatAt | {
	at: FloatAt?,
	inset: number?,
	top: number?,
	right: number?,
	bottom: number?,
	left: number?,
}

-- Out of the flow, over the parent at fractions of its size: `{ left =
-- 0.1, top = 0.2, width = 0.5, height = 0.3 }`. A crop frame over a
-- picture (in a `ui.image`'s `overlay`, fractions of the picture), a
-- marker on a track.
export type Area = {
	left: number?,
	top: number?,
	width: number?,
	height: number?,
}

-- The pointer's shape over a row or column.
export type Cursor =
	"default"
	| "pointer"
	| "text"
	| "crosshair"
	| "grab"
	| "grabbing"
	| "move"
	| "ew-resize"
	| "ns-resize"
	| "nwse-resize"
	| "nesw-resize"
	| "col-resize"
	| "row-resize"
	| "not-allowed"

-- Turns a drag into a `value` in `pointer` messages. Without `speed` the
-- value is where the pointer is along `axis` (a slider: `min` at the left
-- or bottom, `max` at the right or top); with it, `value` plus pixels
-- dragged times `speed` (a number scrubbed by dragging its label). It
-- snaps to `step` and stays between `min` and `max`.
export type Range = {
	min: number,
	max: number,
	step: number?,
	value: number?,
	speed: number?,
	axis: ("x" | "y")?,
}

-- What a `pointer` message carries, added to its `msg` (a table gets the
-- fields; anything else arrives as `{ msg = msg, ... }`). `x` and `y` are
-- fractions of the box as it was when the button went down (0 to 1 inside,
-- beyond while dragging outside); `dx` and `dy` pixels since then.
export type PointerMsg = {
	phase: "down" | "move" | "up" | "hover" | "leave",
	-- With `pointer = { cancel_on_loss = true, ... }`, an interrupted
	-- press gets an up with cancelled set. Discard the operation.
	cancelled: boolean?,
	x: number,
	y: number,
	dx: number,
	dy: number,
	width: number,
	height: number,
	button: ("left" | "middle" | "right")?,
	clicks: number?,
	-- With `range`: the value the drag sets.
	value: number?,
	shift: boolean?,
	alt: boolean?,
	ctrl: boolean?,
	cmd: boolean?,
	secondary: boolean?,
}

-- What a `rotate` message carries: `angle` the degrees two fingers turned
-- since the last message, clockwise, how far through the turn it is, and
-- where over the box (`x`, `y`), with the keys held. On macOS.
export type RotateMsg = {
	x: number,
	y: number,
	width: number,
	height: number,
	angle: number,
	phase: "start" | "move" | "end",
	shift: boolean?,
	alt: boolean?,
	ctrl: boolean?,
	cmd: boolean?,
	secondary: boolean?,
}

-- What a `swipe` message carries: which way it went, as a browser reads it.
export type SwipeMsg = {
	x: number,
	y: number,
	width: number,
	height: number,
	direction: "back" | "forward" | "up" | "down",
	shift: boolean?,
	alt: boolean?,
	ctrl: boolean?,
	cmd: boolean?,
	secondary: boolean?,
}

-- What a `force` message carries: how hard the press is, from 0 to 1.
export type ForceMsg = {
	x: number,
	y: number,
	width: number,
	height: number,
	pressure: number,
	shift: boolean?,
	alt: boolean?,
	ctrl: boolean?,
	cmd: boolean?,
	secondary: boolean?,
}

-- What a `wheel` message carries: `dx`, `dy` the pixels scrolled, `zoom`
-- a trackpad pinch's change (0.1 is 10 % larger, 0 for a scroll), and
-- where over the box (`x`, `y`), with the keys held.
export type WheelMsg = {
	x: number,
	y: number,
	dx: number,
	dy: number,
	zoom: number,
	width: number,
	height: number,
	shift: boolean?,
	alt: boolean?,
	ctrl: boolean?,
	cmd: boolean?,
	secondary: boolean?,
}

-- Each props type is spelled out rather than combined with `&`, so string
-- literals such as `variant = "ghost"` check against their unions.

-- A stack with `msg` or `command` is clickable as a whole, like a button.
-- Public metadata for a click. The pair must be unique within the drawing
-- instance. Use a logical target independent of order or translated label.
export type SemanticAction = { id: string, action: string }

-- Immutable result of ui.width_decision. A fixed decision needs no measurement.
export type WidthDecision = { read shown: boolean, read fixed: boolean }
export type WidthSpec = {
	feature: string,
	minimum: number,
	-- Optional local constant name for a source hint in the loaded module.
	constant: string?,
	-- Publish this decision and its width to authorized inspectors. Default private.
	public: boolean?,
	prop: number?,
	band: boolean?,
	measured: number?,
	-- Result pending a usable width or band. Defaults to false.
	unknown_shown: boolean?,
}

export type SelectionPredicate = "keyboard_cursor" | "selected_item" | "open_item"
export type RowSelection = { predicate: SelectionPredicate, selected: boolean }

-- Developer explanations use a closed vocabulary, never editor values.
export type ActionAvailability<T> = (state: T) -> (boolean, "available" | "clean" | "dirty" | "no_text" | "saving" | "unavailable")
export type ActionSpec<T> = {
	action: string,
	id: string,
	available: ActionAvailability<T>,
	-- Name the boolean passed to available for an explicitly authorized explanation.
	-- Omit for private arguments. ASCII identifier, at most 64 bytes.
	guard_input: string?,
	effects: { "reload" | "send" | "write" },
}
export type DeclaredAction<T> = {
	read target: SemanticAction,
	read available: ActionAvailability<T>,
	read matches: (msg: unknown) -> boolean,
	read button: (state: T, control: Element) -> Element,
	read row: (state: T, control: Element) -> Element,
}

export type StackProps = {
	class: Class?,
	style: Style?,
	-- A state of the view's own naming, which `:<state>` rules match.
	state: string?,
	msg: Data,
	to: string?,
	command: Command?,
	-- With a browser command: the `id` of the `ui.browser` (of the mod `to`, else this one).
	browser: string?,
	gap: Space?,
	padding: Space?,
	grow: boolean?,
	width: number?,
	height: number?,
	surface: Surface?,
	border: Border?,
	-- `true` scrolls along its axis; or "x", "y", "both".
	scroll: (boolean | "x" | "y" | "both")?,
	-- Reveal this direct child (one-based) when the index changes; or the
	-- first row or column with this `key`, however deep, when the key (or
	-- `seq`, to ask again) changes; or scroll to the `y` (and `x`) its
	-- `measure` told, as far as the content goes: with a `seq`, only a new
	-- `seq` asks again, so `measure`'s `y` can be kept as it comes.
	scroll_to: (number | string | { key: string?, x: number?, y: number?, seq: any? })?,
	-- With `scroll`: sent with `width`, `height`, `content_width`,
	-- `content_height`, `x`, `y`, `fit`, `first` and `last` as they change.
	measure: Data,
	-- Sent (to `to`, else this mod) when a click begins and ends outside its
	-- box and outside the popovers and overlays inside it; the click still
	-- reaches what it landed on. A floating panel that minimizes on a click
	-- elsewhere. The GPUI window only; Rune does not send it yet.
	outside: Data,
	-- While scrolled to its end, stay there as the content grows (a chat).
	follow: boolean?,
	-- With `scroll`: sent with `at_end = true|false` as it first lays out
	-- and each time it reaches or leaves its end.
	at_end: Data,
	-- With `scroll`: scroll to the end each time this value changes.
	scroll_end: Data,
	-- With `scroll`: sent (to `to`, else this mod) once its end comes within
	-- `reach_end_within` pixels, and again only after its content grew or
	-- the reader scrolled out of reach and back; content shorter than the
	-- box asks at once. Load older entries as the reader scrolls down. The
	-- GPUI window only; Rune does not send it yet.
	reach_end: Data,
	-- How near the end `reach_end` asks, in pixels; default: a screenful
	-- (the box's own height, or width for a row).
	reach_end_within: number?,
	-- false scrolls with no scrollbar drawn (the GPUI backend; Rune follows
	-- the system's setting).
	scrollbar: boolean?,
	-- false keeps the content's size when the parent is short of space;
	-- the default in a row or column that scrolls along its axis.
	shrink: boolean?,
	-- Where it sits across the parent's axis, over the parent's `align`.
	self_align: Align?,
	-- Keep its own width in a column; follow a row's `align` as usual.
	hug: boolean?,
	max_width: number?,
	max_height: number?,
	-- Out of the flow, over the parent: see `Float`.
	float: Float?,
	-- Out of the flow, at fractions of the parent: see `Area`.
	area: Area?,
	align: Align?,
	justify: Justify?,
	wrap: boolean?,
	-- As a mod's whole view in a row region, each child is a member of it:
	-- it fits or leaves the row by itself.
	spread: boolean?,
	-- A row that keeps to the room it has, so nothing in it overlaps:
	-- "one" draws the first of its children that fits, versions of one
	-- thing from the widest to the narrowest (the last when none does);
	-- "all" draws them side by side, the last giving way first, to the
	-- narrower versions in it, then the one before it, and what still does
	-- not fit is left out whole, from the last. It neither wraps nor
	-- scrolls. Rune draws the widest and clips.
	fit: ("one" | "all")?,
	-- Matches `:selected` rules, as on an item: tabs, segments, tiles.
	selected: boolean?,
	-- Use instead of selected to declare the comparison that determined it.
	selection: RowSelection?,
	-- Extras: shown under the pointer, lines after the first quieter; sent on a right-click; copied on a click.
	tooltip: string?,
	context: Data,
	copy: string?,
	-- With `msg`, `command` or `copy`: what a screen reader calls it, over
	-- its tooltip, else the words inside it.
	accessibility_label: string?,
	-- What the app asks the user before an agent clicks it. `false`: nothing,
	-- even in a mod whose `agents` say `view = "ask"`.
	asks: (string | false)?,
	semantic: SemanticAction?,
	-- Attach the same decision that controls the optional content.
	layout: WidthDecision?,
	-- With `msg`: the click's message says which keys were held (`shift`,
	-- `alt`, `ctrl`, `cmd`, `secondary`, each `true` when it was; a
	-- non-table message arrives as `{ msg = ... }`), for a ⌘- or ⇧-click
	-- selection; a `carry` around it still drags.
	held: boolean?,
	-- Moves the window when dragged and zooms it on a double click, like a
	-- title bar; buttons and clickable stacks inside still take clicks.
	drag: boolean?,
	-- Names it among its siblings (1 to 64 of a-z, 0-9, - and _), so it stays
	-- itself as they come and go: with a `transition` rule it grows in when
	-- it appears and shrinks away when it goes, as tabs open and close.
	-- A `ui.list` row with one eases to its new place when the rows change
	-- order.
	key: string?,
	-- Names it in all the mod draws (as `key`, but not only among siblings):
	-- drawn in another container, or at another position among its siblings,
	-- it travels there from where it was as its `transition` says (duration,
	-- curve and `delay`) instead of jumping, over what is between. A card
	-- that changes columns, an avatar that goes from a list to a card. Lifted
	-- by a `carry`, it follows the pointer itself and flies from there. A
	-- size that changes around it moves it at once. The GPUI window only;
	-- Rune draws it in its new place.
	fly: string?,
	-- With `fly`: sent (to `to`, else this mod) once it has had the time to
	-- arrive in each new place, its first included, seen to move or not, so
	-- one move can start the next. GPUI only.
	landed: Data,
	-- Keys it takes while focus is inside it (a click in it gives it focus)
	-- and no text field has it, ahead of the mod's own `keys`. A letter or
	-- symbol (`j`, `/`) too, while no terminal has it either.
	keys: Keys?,
	-- Of `keys`, those that act once per press: a held key's repeats send
	-- nothing (macOS so far). `once = { "enter" }`.
	once: { string }?,
	-- Opens the mod named this in a window of its own (or raises it) when
	-- clicked: a tool that stays open beside the main window. Takes no `msg`;
	-- to open it on a page, send `app:window` `{ open = "<mod>", send = ... }`.
	window: string?,
	-- Sent as a button goes down on it, as the pointer moves while held
	-- (wherever it goes), and as it comes up, with a `PointerMsg`'s fields
	-- added: drags, sliders, handles, canvases. The innermost stack with
	-- `pointer` takes the press. To `to` if given.
	pointer: Data,
	-- Also send `phase = "hover"` moves with no button held, and `"leave"`.
	hover: boolean?,
	-- Adds the `value` a drag sets to `pointer` messages: see `Range`.
	range: Range?,
	-- Sent as the wheel or trackpad scrolls or pinches over it, with a
	-- `WheelMsg`'s fields; what is around it does not scroll. A map with
	-- `pinch_only = true` sends pinches alone, no message per scroll.
	wheel: Data,
	-- Sent as two fingers turn over it, with a `RotateMsg`'s fields. This
	-- and the next three come from a Mac trackpad; elsewhere never.
	rotate: Data,
	-- Sent on a two-finger double tap over it, with `x`, `y`, `width`,
	-- `height` and the keys held.
	smart_zoom: Data,
	-- Sent when a swipe over it ends, with a `SwipeMsg`'s fields: three
	-- fingers where the system leaves those to apps, or two across, which
	-- also scroll.
	swipe: Data,
	-- Sent once when a press over it goes on to a force click, with a
	-- `ForceMsg`'s fields.
	force: Data,
	-- Sent once a press has stayed on it for 400 ms, the button still down.
	-- Its release is then no click (`msg`). Not on Rune, and hidden: offer
	-- the same on a right-click (`context`).
	hold: Data,
	-- Sent when files are dropped on it from another app, with `paths`
	-- (and `x`, `y`). Dropped pictures may then show in this mod's `ui.image`.
	-- The reserved { desktop_command = "audio.play-object" } target instead
	-- keeps paths native. Only the configured Player root can use it, without
	-- `to`, when app.desktop.features.drop_playback is true.
	drop: Data,
	-- Dragging it carries this data to a row or column with `accept`: a
	-- card to another column, a row to another place in its list. A box of
	-- its size (the `carry` rule) follows the pointer while it dims, or a
	-- compact chip when `carry_label` is given; with `fly` on it or around
	-- it, the thing itself does. Not with `pointer` or `drag`.
	carry: Data,
	-- Only lift `carry` while this modifier key is held ("cmd", "secondary",
	-- "alt", "ctrl" or "shift"): lets a whole pane (holding a terminal,
	-- chat or editor) be moved without fighting text selection.
	carry_on: CarryModifier?,
	-- Short text shown on a compact chip under the pointer while carried,
	-- instead of a box of the element's full size.
	carry_label: string?,
	-- Sent to this mod (or `to`) when a drag lifted from this stack ends,
	-- with a `CarryEndMsg`'s fields added: landed on an `accept` target
	-- ("drop"), released with none ("outside"), or cancelled ("cancel").
	carry_end: Data,
	-- Sent as something carried moves over it, leaves it and is dropped on
	-- it, with a `CarryMsg`'s fields added. The innermost target under the
	-- pointer takes the drop. To `to` if given.
	accept: Data,
	cursor: Cursor?,
	[number]: Child,
}

export type CarryModifier = "shift" | "alt" | "ctrl" | "cmd" | "secondary"

-- What `accept` adds. `phase` is `"over"` as the carried thing moves over
-- the target, `"leave"` as it moves off, and `"drop"` when it lands, after
-- which nothing follows: clear what `over` showed then. `x` and `y` are
-- where the pointer is, as fractions of the target's box (before or after
-- a row's middle, say), `from` is the mod that drew what is carried.
export type CarryMsg = {
	phase: "over" | "leave" | "drop",
	carry: Data,
	from: string,
	x: number,
	y: number,
	width: number,
	height: number,
	-- True when the carried element was lifted from another window.
	other_window: boolean?,
	shift: boolean?,
	alt: boolean?,
	ctrl: boolean?,
	cmd: boolean?,
	secondary: boolean?,
}

-- What `carry_end` adds when a drag lifted from a stack ends. `x` and `y`
-- are where the pointer was, in window points.
export type CarryEndMsg = {
	phase: "drop" | "outside" | "cancel",
	carry: Data,
	x: number,
	y: number,
	shift: boolean?,
	alt: boolean?,
	ctrl: boolean?,
	cmd: boolean?,
	secondary: boolean?,
}

export type PanelProps = {
	class: Class?,
	style: Style?,
	state: string?,
	gap: Space?,
	padding: Space?,
	grow: boolean?,
	width: number?,
	height: number?,
	surface: Surface?,
	border: Border?,
	-- `true` scrolls along its axis; or "x", "y", "both".
	scroll: (boolean | "x" | "y" | "both")?,
	-- While scrolled to its end, stay there as the content grows (a chat).
	follow: boolean?,
	-- false scrolls with no scrollbar drawn (the GPUI backend; Rune follows
	-- the system's setting).
	scrollbar: boolean?,
	-- false keeps the content's size when the parent is short of space;
	-- the default in a row or column that scrolls along its axis.
	shrink: boolean?,
	-- Where it sits across the parent's axis, over the parent's `align`.
	self_align: Align?,
	-- Keep its own width in a column; follow a row's `align` as usual.
	hug: boolean?,
	max_width: number?,
	max_height: number?,
	-- Out of the flow, over the parent: see `Float`.
	float: Float?,
	-- Out of the flow, at fractions of the parent: see `Area`.
	area: Area?,
	title: string?,
	actions: { Child }?,
	[number]: Child,
}

export type PaneProps = {
	class: Class?,
	style: Style?,
	state: string?,
	size: number?,
	-- The size a double-click on its divider puts it back to; default: the
	-- size it started with. The app's default when `size` is the user's kept one.
	reset: number?,
	min: number?,
	max: number?,
	fixed: boolean?,
	visible: boolean?,
	-- Start what it mounts only once it first shows, and keep it asleep
	-- (neither drawn nor run) while it is hidden.
	lazy: boolean?,
	gap: Space?,
	padding: Space?,
	surface: Surface?,
	-- `true` scrolls along its axis; or "x", "y", "both".
	scroll: (boolean | "x" | "y" | "both")?,
	-- While scrolled to its end, stay there as the content grows (a chat).
	follow: boolean?,
	-- false scrolls with no scrollbar drawn (the GPUI backend; Rune follows
	-- the system's setting).
	scrollbar: boolean?,
	-- With `scroll`: sent (to `to`, else this mod) once its end comes within
	-- `reach_end_within` pixels (default: its height), and again only after
	-- its content grew or the reader scrolled out of reach and back; as on
	-- a column. The GPUI window only.
	reach_end: Data,
	reach_end_within: number?,
	-- The mod `reach_end` goes to, if not the drawing one.
	to: string?,
	[number]: Child,
}

export type SplitProps = {
	id: string?,
	-- false: no hairline between panes; a handle shows only when hovered.
	divider: boolean?,
	-- Sent once the user lets go of a divider (or moves one by key or a
	-- double-click), with `sizes`: each pane's
	-- whole pixels, in order, 0 for a hidden one. Keep them in state (it
	-- outlives the app) and pass them back as the panes' `size`.
	resize: Data,
	-- The mod `resize` goes to; this one when unset.
	to: string?,
	[number]: Element | false | nil,
}

export type ReasonDisplay = "disabled_reason_prefix"

export type TextProps = {
	-- Tag the text that displays the enclosing declared action's disabled reason.
	reason_display: ReasonDisplay?,
	class: Class?,
	style: Style?,
	state: string?,
	text: string?,
	tone: Tone?,
	size: FontSize?,
	weight: Weight?,
	truncate: boolean?,
	-- Wrap to at most this many lines, then an ellipsis.
	lines: number?,
	-- false keeps each line whole (code in a container that scrolls sideways).
	wrap: boolean?,
	-- A line through it: a task done.
	strike: boolean?,
	-- Color it as code in this language, a line at a time.
	syntax: string?,
	-- Spans drawn marked (the `text-mark` part: the warning color, light, by
	-- default), such as what a search matched: `{ start, end }` character
	-- positions, 1-based and inclusive as `string.sub` takes them (and as
	-- `string.find` gives them for plain ASCII); up to 256, joined where they
	-- overlap, cut at the text's end.
	marks: { { number } }?,
	-- Shown under the pointer; sent on a right-click (to the mod `to`, else
	-- this one); copied on a click.
	tooltip: string?,
	context: Data,
	copy: string?,
	to: string?,
	[number]: string,
}

-- Clicking sends `msg` to an `update` (to the mod `to`, else its own), or
-- runs an app `command`.
export type ButtonProps = {
	class: Class?,
	style: Style?,
	state: string?,
	msg: Data,
	to: string?,
	command: Command?,
	-- With a browser command: the `id` of the `ui.browser` (of the mod `to`, else this one).
	browser: string?,
	label: string?,
	-- Drawn before the label; with no label, an icon-only button.
	icon: IconName?,
	variant: Variant?,
	small: boolean?,
	disabled: boolean?,
	tooltip: string?,
	context: Data,
	copy: string?,
	-- What a screen reader calls it, over its label, else its tooltip, else
	-- its icon's name.
	accessibility_label: string?,
	-- What the app asks the user before an agent clicks it. `false`: nothing,
	-- even in a mod whose `agents` say `view = "ask"`.
	asks: (string | false)?,
	semantic: SemanticAction?,
	-- Attach the same decision that controls the optional content.
	layout: WidthDecision?,
	-- With `msg`: the click's message says which keys were held (`shift`,
	-- `alt`, `ctrl`, `cmd`, `secondary`, each `true` when it was; a
	-- non-table message arrives as `{ msg = ... }`), for a ⌘- or ⇧-click
	-- selection; a `carry` around it still drags.
	held: boolean?,
	[number]: string,
}

export type ItemProps = {
	class: Class?,
	style: Style?,
	state: string?,
	msg: Data,
	to: string?,
	command: Command?,
	-- With a browser command: the `id` of the `ui.browser` (of the mod `to`, else this one).
	browser: string?,
	label: string?,
	detail: string?,
	badge: string?,
	selected: boolean?,
	selection: RowSelection?,
	tooltip: string?,
	context: Data,
	copy: string?,
	-- What a screen reader calls it, over its label.
	accessibility_label: string?,
	-- What the app asks the user before an agent clicks it. `false`: nothing,
	-- even in a mod whose `agents` say `view = "ask"`.
	asks: (string | false)?,
	semantic: SemanticAction?,
	-- Attach the same decision that controls the optional content.
	layout: WidthDecision?,
	-- With `msg`: the click's message says which keys were held (`shift`,
	-- `alt`, `ctrl`, `cmd`, `secondary`, each `true` when it was; a
	-- non-table message arrives as `{ msg = ... }`), for a ⌘- or ⇧-click
	-- selection; a `carry` around it still drags.
	held: boolean?,
	[number]: string,
}

export type BadgeProps = {
	class: Class?,
	style: Style?,
	state: string?,
	text: string?,
	tone: Tone?,
	-- Shown under the pointer; sent on a right-click (to the mod `to`, else
	-- this one); copied on a click.
	tooltip: string?,
	context: Data,
	copy: string?,
	to: string?,
	[number]: string,
}

-- The bundled icons (Lucide); the host refuses any other name, except an
-- app's own, `app-NAME` (its `icons/app-NAME.svg`, in the host's assets or
-- in one of the app's folders beside its Luau), which a mod passes as a
-- string from its data: `ui.icon(name :: any)`. One the app lacks draws a
-- dashed circle, a placeholder, and `--check` names it.
type IconNameA =
	| "a-arrow-down"
	| "a-arrow-up"
	| "a-large-small"
	| "accessibility"
	| "activity"
	| "ad"
	| "agent-amp"
	| "agent-antigravity"
	| "agent-claude"
	| "agent-codex"
	| "agent-copilot"
	| "agent-cursor"
	| "agent-droid"
	| "agent-gemini"
	| "agent-grok"
	| "agent-kimi"
	| "agent-kiro"
	| "agent-muse"
	| "agent-omp"
	| "agent-opencode"
	| "agent-pi"
	| "agent-qwen"
	| "air-vent"
	| "airplay"
	| "alarm-clock"
	| "alarm-clock-check"
	| "alarm-clock-minus"
	| "alarm-clock-off"
	| "alarm-clock-plus"
	| "alarm-smoke"
	| "album"
	| "align-center-horizontal"
	| "align-center-vertical"
	| "align-end-horizontal"
	| "align-end-vertical"
	| "align-horizontal-distribute-center"
	| "align-horizontal-distribute-end"
	| "align-horizontal-distribute-start"
	| "align-horizontal-justify-center"
	| "align-horizontal-justify-end"
	| "align-horizontal-justify-start"
	| "align-horizontal-space-around"
	| "align-horizontal-space-between"
	| "align-start-horizontal"
	| "align-start-vertical"
	| "align-vertical-distribute-center"
	| "align-vertical-distribute-end"
	| "align-vertical-distribute-start"
	| "align-vertical-justify-center"
	| "align-vertical-justify-end"
	| "align-vertical-justify-start"
	| "align-vertical-space-around"
	| "align-vertical-space-between"
	| "ambulance"
	| "ampersand"
	| "ampersands"
	| "amphora"
	| "anchor"
	| "angle"
	| "antenna"
	| "anvil"
	| "aperture"
	| "app-window"
	| "app-window-mac"
	| "apple"
	| "archive"
	| "archive-restore"
	| "archive-x"
	| "armchair"
	| "arrow-big-down"
	| "arrow-big-down-dash"
	| "arrow-big-left"
	| "arrow-big-left-dash"
	| "arrow-big-right"
	| "arrow-big-right-dash"
	| "arrow-big-up"
	| "arrow-big-up-dash"
	| "arrow-down"
	| "arrow-down-0-1"
	| "arrow-down-1-0"
	| "arrow-down-a-z"
	| "arrow-down-from-line"
	| "arrow-down-left"
	| "arrow-down-narrow-wide"
	| "arrow-down-right"
	| "arrow-down-to-dot"
	| "arrow-down-to-line"
	| "arrow-down-up"
	| "arrow-down-wide-narrow"
	| "arrow-down-z-a"
	| "arrow-left"
	| "arrow-left-from-line"
	| "arrow-left-right"
	| "arrow-left-to-line"
	| "arrow-right"
	| "arrow-right-from-line"
	| "arrow-right-left"
	| "arrow-right-to-line"
	| "arrow-up"
	| "arrow-up-0-1"
	| "arrow-up-1-0"
	| "arrow-up-a-z"
	| "arrow-up-down"
	| "arrow-up-from-dot"
	| "arrow-up-from-line"
	| "arrow-up-left"
	| "arrow-up-narrow-wide"
	| "arrow-up-right"
	| "arrow-up-to-line"
	| "arrow-up-wide-narrow"
	| "arrow-up-z-a"
	| "arrows-up-from-line"
	| "asterisk"
	| "astroid"
	| "at-sign"
	| "atom"
	| "audio-lines"
	| "audio-lines-off"
	| "audio-lines-x"
	| "audio-waveform"
	| "award"
	| "axe"
	| "axis-3d"

type IconNameB =
	| "baby"
	| "backpack"
	| "badge"
	| "badge-alert"
	| "badge-cent"
	| "badge-check"
	| "badge-dollar-sign"
	| "badge-euro"
	| "badge-indian-rupee"
	| "badge-info"
	| "badge-japanese-yen"
	| "badge-minus"
	| "badge-percent"
	| "badge-plus"
	| "badge-pound-sterling"
	| "badge-question-mark"
	| "badge-russian-ruble"
	| "badge-swiss-franc"
	| "badge-turkish-lira"
	| "badge-x"
	| "baggage-claim"
	| "balloon"
	| "ban"
	| "banana"
	| "bandage"
	| "banknote"
	| "banknote-arrow-down"
	| "banknote-arrow-up"
	| "banknote-check"
	| "banknote-x"
	| "barcode"
	| "barrel"
	| "baseline"
	| "bath"
	| "battery"
	| "battery-charging"
	| "battery-full"
	| "battery-low"
	| "battery-medium"
	| "battery-plus"
	| "battery-warning"
	| "beaker"
	| "bean"
	| "bean-off"
	| "bed"
	| "bed-double"
	| "bed-single"
	| "beef"
	| "beef-off"
	| "beer"
	| "beer-off"
	| "bell"
	| "bell-check"
	| "bell-dot"
	| "bell-electric"
	| "bell-minus"
	| "bell-off"
	| "bell-plus"
	| "bell-ring"
	| "between-horizontal-end"
	| "between-horizontal-start"
	| "between-vertical-end"
	| "between-vertical-start"
	| "biceps-flexed"
	| "bike"
	| "binary"
	| "binoculars"
	| "biohazard"
	| "bird"
	| "birdhouse"
	| "bitcoin"
	| "blend"
	| "blender"
	| "blinds"
	| "blocks"
	| "bluetooth"
	| "bluetooth-connected"
	| "bluetooth-off"
	| "bluetooth-searching"
	| "bold"
	| "bolt"
	| "bomb"
	| "bone"
	| "bone-fracture"
	| "book"
	| "book-a"
	| "book-alert"
	| "book-audio"
	| "book-check"
	| "book-copy"
	| "book-dashed"
	| "book-down"
	| "book-headphones"
	| "book-heart"
	| "book-image"
	| "book-key"
	| "book-lock"
	| "book-marked"
	| "book-minus"
	| "book-open"
	| "book-open-check"
	| "book-open-text"
	| "book-plus"
	| "book-search"
	| "book-text"
	| "book-type"
	| "book-up"
	| "book-up-2"
	| "book-user"
	| "book-x"
	| "bookmark"
	| "bookmark-check"
	| "bookmark-minus"
	| "bookmark-off"
	| "bookmark-plus"
	| "bookmark-x"
	| "boom-box"
	| "bot"
	| "bot-message-square"
	| "bot-off"
	| "bottle-wine"
	| "bow-arrow"
	| "box"
	| "boxes"
	| "braces"
	| "brackets"
	| "brain"
	| "brain-circuit"
	| "brain-cog"
	| "brand-anthropic"
	| "brand-github"
	| "brand-gitlab"
	| "brand-google-scholar"
	| "brand-linkedin"
	| "brand-mistral"
	| "brand-ollama"
	| "brand-openai"
	| "brand-slack"
	| "brand-wikipedia"
	| "brand-x"
	| "brick-wall"
	| "brick-wall-fire"
	| "brick-wall-shield"
	| "bridge"
	| "briefcase"
	| "briefcase-business"
	| "briefcase-conveyor-belt"
	| "briefcase-medical"
	| "bring-to-front"
	| "broccoli"
	| "broom"
	| "broom-sparkles"
	| "brush"
	| "brush-cleaning"
	| "bubbles"
	| "bug"
	| "bug-off"
	| "bug-play"
	| "building"
	| "building-2"
	| "bus"
	| "bus-front"

type IconNameC =
	| "cable"
	| "cable-car"
	| "cake"
	| "cake-slice"
	| "calculator"
	| "calendar"
	| "calendar-1"
	| "calendar-arrow-down"
	| "calendar-arrow-up"
	| "calendar-check"
	| "calendar-check-2"
	| "calendar-clock"
	| "calendar-cog"
	| "calendar-days"
	| "calendar-fold"
	| "calendar-heart"
	| "calendar-minus"
	| "calendar-minus-2"
	| "calendar-off"
	| "calendar-plus"
	| "calendar-plus-2"
	| "calendar-range"
	| "calendar-search"
	| "calendar-sync"
	| "calendar-x"
	| "calendar-x-2"
	| "calendars"
	| "camera"
	| "camera-off"
	| "can"
	| "can-soda"
	| "candy"
	| "candy-cane"
	| "candy-off"
	| "cannabis"
	| "cannabis-off"
	| "captions"
	| "captions-off"
	| "car"
	| "car-battery"
	| "car-front"
	| "car-taxi-front"
	| "caravan"
	| "card-sim"
	| "carrot"
	| "carton"
	| "carton-off"
	| "case-lower"
	| "case-sensitive"
	| "case-upper"
	| "cassette-tape"
	| "cast"
	| "castle"
	| "cat"
	| "cctv"
	| "cctv-off"
	| "chart-area"
	| "chart-bar"
	| "chart-bar-big"
	| "chart-bar-decreasing"
	| "chart-bar-increasing"
	| "chart-bar-stacked"
	| "chart-candlestick"
	| "chart-column"
	| "chart-column-big"
	| "chart-column-decreasing"
	| "chart-column-increasing"
	| "chart-column-stacked"
	| "chart-gantt"
	| "chart-line"
	| "chart-network"
	| "chart-no-axes-column"
	| "chart-no-axes-column-decreasing"
	| "chart-no-axes-column-increasing"
	| "chart-no-axes-combined"
	| "chart-no-axes-gantt"
	| "chart-pie"
	| "chart-scatter"
	| "chart-spline"
	| "check"
	| "check-check"
	| "check-line"
	| "chef-hat"
	| "cherry"
	| "chess-bishop"
	| "chess-king"
	| "chess-knight"
	| "chess-pawn"
	| "chess-queen"
	| "chess-rook"
	| "chevron-down"
	| "chevron-first"
	| "chevron-last"
	| "chevron-left"
	| "chevron-right"
	| "chevron-up"
	| "chevrons-down"
	| "chevrons-down-up"
	| "chevrons-left"
	| "chevrons-left-right"
	| "chevrons-left-right-ellipsis"
	| "chevrons-right"
	| "chevrons-right-left"
	| "chevrons-up"
	| "chevrons-up-down"
	| "church"
	| "cigarette"
	| "cigarette-off"
	| "circle"
	| "circle-alert"
	| "circle-arrow-down"
	| "circle-arrow-left"
	| "circle-arrow-out-down-left"
	| "circle-arrow-out-down-right"
	| "circle-arrow-out-up-left"
	| "circle-arrow-out-up-right"
	| "circle-arrow-right"
	| "circle-arrow-up"
	| "circle-check"
	| "circle-check-big"
	| "circle-chevron-down"
	| "circle-chevron-left"
	| "circle-chevron-right"
	| "circle-chevron-up"
	| "circle-dashed"
	| "circle-dashed-check"
	| "circle-divide"
	| "circle-dollar-sign"
	| "circle-dot"
	| "circle-dot-dashed"
	| "circle-ellipsis"
	| "circle-equal"
	| "circle-euro"
	| "circle-fading-arrow-up"
	| "circle-fading-plus"
	| "circle-gauge"
	| "circle-help"
	| "circle-minus"
	| "circle-off"
	| "circle-parking"
	| "circle-parking-off"
	| "circle-pause"
	| "circle-percent"
	| "circle-pile"
	| "circle-play"
	| "circle-plus"
	| "circle-pound-sterling"
	| "circle-power"
	| "circle-question-mark"
	| "circle-slash"
	| "circle-slash-2"
	| "circle-small"
	| "circle-star"
	| "circle-stop"
	| "circle-user"
	| "circle-user-round"
	| "circle-x"
	| "circuit-board"
	| "citrus"
	| "clapperboard"
	| "clipboard"
	| "clipboard-check"
	| "clipboard-clock"
	| "clipboard-copy"
	| "clipboard-list"
	| "clipboard-minus"
	| "clipboard-paste"
	| "clipboard-pen"
	| "clipboard-pen-line"
	| "clipboard-plus"
	| "clipboard-type"
	| "clipboard-x"
	| "clock"
	| "clock-1"
	| "clock-10"
	| "clock-11"
	| "clock-12"
	| "clock-2"
	| "clock-3"
	| "clock-4"
	| "clock-5"
	| "clock-6"
	| "clock-7"
	| "clock-8"
	| "clock-9"
	| "clock-alert"
	| "clock-arrow-down"
	| "clock-arrow-left"
	| "clock-arrow-right"
	| "clock-arrow-up"
	| "clock-check"
	| "clock-fading"
	| "clock-plus"
	| "close"
	| "closed-caption"
	| "cloud"
	| "cloud-alert"
	| "cloud-backup"
	| "cloud-check"
	| "cloud-cog"
	| "cloud-download"
	| "cloud-drizzle"
	| "cloud-fog"
	| "cloud-hail"
	| "cloud-lightning"
	| "cloud-moon"
	| "cloud-moon-rain"
	| "cloud-off"
	| "cloud-rain"
	| "cloud-rain-wind"
	| "cloud-snow"
	| "cloud-sun"
	| "cloud-sun-rain"
	| "cloud-sync"
	| "cloud-upload"
	| "cloudy"
	| "clover"
	| "club"
	| "code"
	| "code-xml"
	| "coffee"
	| "cog"
	| "coins"
	| "columns-2"
	| "columns-3"
	| "columns-3-cog"
	| "columns-4"
	| "combine"
	| "command"
	| "compass"
	| "component"
	| "computer"
	| "concierge-bell"
	| "cone"
	| "construction"
	| "contact"
	| "contact-round"
	| "container"
	| "contrast"
	| "cookie"
	| "cooking-pot"
	| "copy"
	| "copy-check"
	| "copy-minus"
	| "copy-plus"
	| "copy-slash"
	| "copy-x"
	| "copyleft"
	| "copyright"
	| "corner-down-left"
	| "corner-down-right"
	| "corner-left-down"
	| "corner-left-up"
	| "corner-right-down"
	| "corner-right-up"
	| "corner-up-left"
	| "corner-up-right"
	| "cpu"
	| "creative-commons"
	| "credit-card"
	| "credit-card-check"
	| "credit-card-minus"
	| "credit-card-plus"
	| "credit-card-reader"
	| "credit-card-x"
	| "croissant"
	| "crop"
	| "cross"
	| "crosshair"
	| "crown"
	| "cuboid"
	| "cup-soda"
	| "currency"
	| "cylinder"

type IconNameD =
	| "dam"
	| "dash"
	| "database"
	| "database-arrow-down"
	| "database-arrow-up"
	| "database-backup"
	| "database-check"
	| "database-minus"
	| "database-plus"
	| "database-search"
	| "database-x"
	| "database-zap"
	| "decimals-arrow-left"
	| "decimals-arrow-right"
	| "delete"
	| "dessert"
	| "diameter"
	| "diamond"
	| "diamond-minus"
	| "diamond-percent"
	| "diamond-plus"
	| "dice-1"
	| "dice-2"
	| "dice-3"
	| "dice-4"
	| "dice-5"
	| "dice-6"
	| "dices"
	| "diff"
	| "disc"
	| "disc-2"
	| "disc-3"
	| "disc-album"
	| "divide"
	| "dna"
	| "dna-off"
	| "dock"
	| "dog"
	| "dollar-sign"
	| "dome"
	| "donut"
	| "door-closed"
	| "door-closed-locked"
	| "door-open"
	| "door-stairwell"
	| "dot"
	| "download"
	| "drafting-compass"
	| "drama"
	| "drill"
	| "drone"
	| "droplet"
	| "droplet-off"
	| "droplets"
	| "drum"
	| "drumstick"
	| "dumbbell"

type IconNameE =
	| "ear"
	| "ear-off"
	| "earth"
	| "earth-lock"
	| "eclipse"
	| "egg"
	| "egg-fried"
	| "egg-off"
	| "eject"
	| "ellipse"
	| "ellipsis"
	| "ellipsis-vertical"
	| "engine"
	| "equal"
	| "equal-approximately"
	| "equal-approximately-not"
	| "equal-not"
	| "eraser"
	| "ethernet-port"
	| "euro"
	| "ev-charger"
	| "expand"
	| "external-link"
	| "eye"
	| "eye-closed"
	| "eye-dashed"
	| "eye-off"

type IconNameF =
	| "face-angry"
	| "face-expressionless"
	| "face-grinning"
	| "face-neutral"
	| "face-slightly-frowning"
	| "face-slightly-smiling"
	| "face-slightly-smiling-plus"
	| "factory"
	| "fan"
	| "fast-forward"
	| "feather"
	| "fence"
	| "ferris-wheel"
	| "file"
	| "file-archive"
	| "file-axis-3d"
	| "file-badge"
	| "file-box"
	| "file-braces"
	| "file-braces-corner"
	| "file-chart-column"
	| "file-chart-column-increasing"
	| "file-chart-line"
	| "file-chart-pie"
	| "file-check"
	| "file-check-corner"
	| "file-clock"
	| "file-code"
	| "file-code-corner"
	| "file-cog"
	| "file-diff"
	| "file-digit"
	| "file-down"
	| "file-exclamation-point"
	| "file-headphone"
	| "file-heart"
	| "file-image"
	| "file-input"
	| "file-key"
	| "file-lock"
	| "file-minus"
	| "file-minus-corner"
	| "file-music"
	| "file-output"
	| "file-pen"
	| "file-pen-line"
	| "file-play"
	| "file-plus"
	| "file-plus-corner"
	| "file-question-mark"
	| "file-scan"
	| "file-search"
	| "file-search-corner"
	| "file-signal"
	| "file-sliders"
	| "file-spreadsheet"
	| "file-stack"
	| "file-symlink"
	| "file-terminal"
	| "file-text"
	| "file-type"
	| "file-type-corner"
	| "file-up"
	| "file-user"
	| "file-video-camera"
	| "file-volume"
	| "file-x"
	| "file-x-corner"
	| "files"
	| "film"
	| "filter"
	| "fingerprint-pattern"
	| "fire-extinguisher"
	| "fish"
	| "fish-off"
	| "fish-symbol"
	| "fishing-hook"
	| "fishing-rod"
	| "flag"
	| "flag-off"
	| "flag-triangle-left"
	| "flag-triangle-right"
	| "flame"
	| "flame-kindling"
	| "flashlight"
	| "flashlight-off"
	| "flask-conical"
	| "flask-conical-off"
	| "flask-round"
	| "flip-horizontal-2"
	| "flip-vertical-2"
	| "flower"
	| "flower-2"
	| "focus"
	| "fold-horizontal"
	| "fold-vertical"
	| "folder"
	| "folder-archive"
	| "folder-bookmark"
	| "folder-check"
	| "folder-clock"
	| "folder-closed"
	| "folder-code"
	| "folder-cog"
	| "folder-dot"
	| "folder-down"
	| "folder-git"
	| "folder-git-2"
	| "folder-heart"
	| "folder-input"
	| "folder-kanban"
	| "folder-key"
	| "folder-lock"
	| "folder-minus"
	| "folder-open"
	| "folder-open-dot"
	| "folder-output"
	| "folder-pen"
	| "folder-plus"
	| "folder-root"
	| "folder-search"
	| "folder-search-2"
	| "folder-symlink"
	| "folder-sync"
	| "folder-tree"
	| "folder-up"
	| "folder-x"
	| "folders"
	| "footprints"
	| "forklift"
	| "form"
	| "forward"
	| "frame"
	| "fuel"
	| "fullscreen"
	| "funnel"
	| "funnel-plus"
	| "funnel-x"

type IconNameG =
	| "galaxy"
	| "gallery-horizontal"
	| "gallery-horizontal-end"
	| "gallery-thumbnails"
	| "gallery-vertical"
	| "gallery-vertical-end"
	| "gamepad"
	| "gamepad-2"
	| "gamepad-directional"
	| "gap-horizontal"
	| "gap-vertical"
	| "gauge"
	| "gavel"
	| "gem"
	| "georgian-lari"
	| "germ"
	| "germ-off"
	| "ghost"
	| "gift"
	| "git-branch"
	| "git-branch-minus"
	| "git-branch-plus"
	| "git-commit-horizontal"
	| "git-commit-vertical"
	| "git-compare"
	| "git-compare-arrows"
	| "git-fork"
	| "git-graph"
	| "git-merge"
	| "git-merge-conflict"
	| "git-pull-request"
	| "git-pull-request-arrow"
	| "git-pull-request-closed"
	| "git-pull-request-create"
	| "git-pull-request-create-arrow"
	| "git-pull-request-draft"
	| "github"
	| "gitlab"
	| "glass-water"
	| "glasses"
	| "globe"
	| "globe-check"
	| "globe-lock"
	| "globe-off"
	| "globe-x"
	| "goal"
	| "gpu"
	| "graduation-cap"
	| "grape"
	| "grid-2x2"
	| "grid-2x2-check"
	| "grid-2x2-plus"
	| "grid-2x2-x"
	| "grid-3x2"
	| "grid-3x3"
	| "grip"
	| "grip-horizontal"
	| "grip-vertical"
	| "group"
	| "guitar"

type IconNameH =
	| "ham"
	| "hamburger"
	| "hammer"
	| "hand"
	| "hand-coins"
	| "hand-fist"
	| "hand-grab"
	| "hand-heart"
	| "hand-helping"
	| "hand-metal"
	| "hand-platter"
	| "handbag"
	| "handshake"
	| "hard-drive"
	| "hard-drive-download"
	| "hard-drive-upload"
	| "hard-hat"
	| "hash"
	| "hat-glasses"
	| "haze"
	| "hd"
	| "hdmi-port"
	| "heading"
	| "heading-1"
	| "heading-2"
	| "heading-3"
	| "heading-4"
	| "heading-5"
	| "heading-6"
	| "headphone-off"
	| "headphones"
	| "headset"
	| "heart"
	| "heart-crack"
	| "heart-handshake"
	| "heart-minus"
	| "heart-off"
	| "heart-plus"
	| "heart-pulse"
	| "heart-x"
	| "heater"
	| "helicopter"
	| "hexagon"
	| "highlighter"
	| "history"
	| "hop"
	| "hop-off"
	| "hospital"
	| "hotel"
	| "hourglass"
	| "house"
	| "house-heart"
	| "house-plug"
	| "house-plus"
	| "house-wifi"

type IconNameI =
	| "ice-cream-bowl"
	| "ice-cream-cone"
	| "id-card"
	| "id-card-lanyard"
	| "image"
	| "image-down"
	| "image-minus"
	| "image-off"
	| "image-play"
	| "image-plus"
	| "image-up"
	| "image-upscale"
	| "images"
	| "import"
	| "inbox"
	| "indian-rupee"
	| "infinity"
	| "info"
	| "inspection-panel"
	| "inspector"
	| "italic"
	| "iteration-ccw"
	| "iteration-cw"

type IconNameJ =
	| "japanese-yen"
	| "joystick"

type IconNameK =
	| "kanban"
	| "kayak"
	| "key"
	| "key-round"
	| "key-square"
	| "keyboard"
	| "keyboard-music"
	| "keyboard-off"

type IconNameL =
	| "lamp"
	| "lamp-ceiling"
	| "lamp-desk"
	| "lamp-floor"
	| "lamp-wall-down"
	| "lamp-wall-up"
	| "land-plot"
	| "landmark"
	| "languages"
	| "laptop"
	| "laptop-minimal"
	| "laptop-minimal-check"
	| "lasso"
	| "lasso-select"
	| "layer-arrow-down"
	| "layer-arrow-up"
	| "layers"
	| "layers-2"
	| "layers-arrow-down"
	| "layers-arrow-up"
	| "layers-minus"
	| "layers-plus"
	| "layout-dashboard"
	| "layout-freeform"
	| "layout-grid"
	| "layout-list"
	| "layout-panel-left"
	| "layout-panel-top"
	| "layout-template"
	| "leaf"
	| "leafy-green"
	| "lectern"
	| "lens-concave"
	| "lens-convex"
	| "library"
	| "library-big"
	| "life-buoy"
	| "ligature"
	| "lightbulb"
	| "lightbulb-off"
	| "lighthouse"
	| "line-dot-right-horizontal"
	| "line-squiggle"
	| "line-style"
	| "link"
	| "link-2"
	| "link-2-off"
	| "list"
	| "list-check"
	| "list-checks"
	| "list-chevrons-down-up"
	| "list-chevrons-up-down"
	| "list-clock"
	| "list-collapse"
	| "list-end"
	| "list-filter"
	| "list-filter-plus"
	| "list-indent-decrease"
	| "list-indent-increase"
	| "list-minus"
	| "list-music"
	| "list-ordered"
	| "list-plus"
	| "list-restart"
	| "list-sort-ascending"
	| "list-sort-descending"
	| "list-start"
	| "list-todo"
	| "list-tree"
	| "list-video"
	| "list-x"
	| "loader"
	| "loader-circle"
	| "loader-pinwheel"
	| "locate"
	| "locate-fixed"
	| "locate-off"
	| "lock"
	| "lock-keyhole"
	| "lock-keyhole-open"
	| "lock-open"
	| "log-in"
	| "log-out"
	| "logs"
	| "lollipop"
	| "luggage"

type IconNameM =
	| "magnet"
	| "mail"
	| "mail-badge"
	| "mail-check"
	| "mail-clock"
	| "mail-minus"
	| "mail-open"
	| "mail-pen"
	| "mail-plus"
	| "mail-question-mark"
	| "mail-search"
	| "mail-warning"
	| "mail-x"
	| "mailbox"
	| "mails"
	| "map"
	| "map-minus"
	| "map-pin"
	| "map-pin-check"
	| "map-pin-check-inside"
	| "map-pin-house"
	| "map-pin-minus"
	| "map-pin-minus-inside"
	| "map-pin-off"
	| "map-pin-pen"
	| "map-pin-plus"
	| "map-pin-plus-inside"
	| "map-pin-search"
	| "map-pin-x"
	| "map-pin-x-inside"
	| "map-pinned"
	| "map-plus"
	| "mars"
	| "mars-stroke"
	| "martini"
	| "maximize"
	| "maximize-2"
	| "medal"
	| "megaphone"
	| "megaphone-off"
	| "memory-stick"
	| "menu"
	| "merge"
	| "message-circle"
	| "message-circle-check"
	| "message-circle-code"
	| "message-circle-dashed"
	| "message-circle-dashed-check"
	| "message-circle-heart"
	| "message-circle-more"
	| "message-circle-off"
	| "message-circle-plus"
	| "message-circle-question-mark"
	| "message-circle-reply"
	| "message-circle-warning"
	| "message-circle-x"
	| "message-square"
	| "message-square-check"
	| "message-square-code"
	| "message-square-dashed"
	| "message-square-diff"
	| "message-square-dot"
	| "message-square-heart"
	| "message-square-lock"
	| "message-square-more"
	| "message-square-off"
	| "message-square-plus"
	| "message-square-quote"
	| "message-square-reply"
	| "message-square-share"
	| "message-square-text"
	| "message-square-warning"
	| "message-square-x"
	| "messages-square"
	| "metronome"
	| "mic"
	| "mic-audio-lines"
	| "mic-off"
	| "mic-signal"
	| "mic-vocal"
	| "microchip"
	| "microscope"
	| "microwave"
	| "midi-port"
	| "milestone"
	| "milk"
	| "milk-off"
	| "minimize"
	| "minimize-2"
	| "minus"
	| "mirror-rectangular"
	| "mirror-round"
	| "monitor"
	| "monitor-check"
	| "monitor-cloud"
	| "monitor-cog"
	| "monitor-dot"
	| "monitor-down"
	| "monitor-off"
	| "monitor-pause"
	| "monitor-play"
	| "monitor-smartphone"
	| "monitor-speaker"
	| "monitor-stop"
	| "monitor-up"
	| "monitor-x"
	| "moon"
	| "moon-star"
	| "mop"
	| "mop-sparkles"
	| "mosque"
	| "motorbike"
	| "mountain"
	| "mountain-snow"
	| "mouse"
	| "mouse-left"
	| "mouse-off"
	| "mouse-pointer"
	| "mouse-pointer-2"
	| "mouse-pointer-2-off"
	| "mouse-pointer-ban"
	| "mouse-pointer-click"
	| "mouse-right"
	| "move"
	| "move-3d"
	| "move-diagonal"
	| "move-diagonal-2"
	| "move-down"
	| "move-down-left"
	| "move-down-right"
	| "move-horizontal"
	| "move-left"
	| "move-right"
	| "move-up"
	| "move-up-left"
	| "move-up-right"
	| "move-vertical"
	| "music"
	| "music-2"
	| "music-3"
	| "music-4"

type IconNameN =
	| "navigation"
	| "navigation-2"
	| "navigation-2-off"
	| "navigation-off"
	| "network"
	| "newspaper"
	| "nfc"
	| "non-binary"
	| "notebook"
	| "notebook-pen"
	| "notebook-tabs"
	| "notebook-text"
	| "notepad-text"
	| "notepad-text-dashed"
	| "nut"
	| "nut-off"

type IconNameO =
	| "octagon"
	| "octagon-alert"
	| "octagon-minus"
	| "octagon-pause"
	| "octagon-x"
	| "omega"
	| "option"
	| "orbit"
	| "origami"

type IconNameP =
	| "package"
	| "package-2"
	| "package-check"
	| "package-minus"
	| "package-open"
	| "package-plus"
	| "package-search"
	| "package-x"
	| "paint-bucket"
	| "paint-roller"
	| "paintbrush"
	| "paintbrush-vertical"
	| "palette"
	| "panda"
	| "panel-bottom"
	| "panel-bottom-close"
	| "panel-bottom-dashed"
	| "panel-bottom-open"
	| "panel-left"
	| "panel-left-close"
	| "panel-left-dashed"
	| "panel-left-open"
	| "panel-left-right-dashed"
	| "panel-right"
	| "panel-right-close"
	| "panel-right-dashed"
	| "panel-right-open"
	| "panel-top"
	| "panel-top-bottom-dashed"
	| "panel-top-close"
	| "panel-top-dashed"
	| "panel-top-open"
	| "panels-left-bottom"
	| "panels-right-bottom"
	| "panels-top-left"
	| "paper-bag"
	| "paperclip"
	| "parasol"
	| "parentheses"
	| "parking-meter"
	| "party-popper"
	| "pause"
	| "paw-print"
	| "pc-case"
	| "pen"
	| "pen-line"
	| "pen-off"
	| "pen-tool"
	| "pencil"
	| "pencil-line"
	| "pencil-off"
	| "pencil-ruler"
	| "pencil-sparkles"
	| "pentagon"
	| "percent"
	| "person-standing"
	| "phi"
	| "philippine-peso"
	| "phone"
	| "phone-call"
	| "phone-forwarded"
	| "phone-incoming"
	| "phone-missed"
	| "phone-off"
	| "phone-outgoing"
	| "pi"
	| "piano"
	| "pickaxe"
	| "picture-in-picture"
	| "picture-in-picture-2"
	| "piggy-bank"
	| "pilcrow"
	| "pilcrow-left"
	| "pilcrow-right"
	| "pill"
	| "pill-bottle"
	| "pin"
	| "pin-off"
	| "pipette"
	| "pizza"
	| "plane"
	| "plane-landing"
	| "plane-takeoff"
	| "play"
	| "play-off"
	| "playing-card"
	| "playing-cards"
	| "playing-cards-fan"
	| "plug"
	| "plug-2"
	| "plug-zap"
	| "plus"
	| "pocket-knife"
	| "podium"
	| "pointer"
	| "pointer-off"
	| "popcorn"
	| "popsicle"
	| "pound-sterling"
	| "power"
	| "power-off"
	| "presentation"
	| "printer"
	| "printer-check"
	| "printer-x"
	| "projector"
	| "proportions"
	| "puzzle"
	| "pyramid"

type IconNameQ =
	| "qr-code"
	| "quote"

type IconNameR =
	| "rabbit"
	| "radar"
	| "radiation"
	| "radical"
	| "radio"
	| "radio-off"
	| "radio-receiver"
	| "radio-tower"
	| "radius"
	| "rainbow"
	| "rat"
	| "ratio"
	| "receipt"
	| "receipt-cent"
	| "receipt-euro"
	| "receipt-indian-rupee"
	| "receipt-japanese-yen"
	| "receipt-pound-sterling"
	| "receipt-russian-ruble"
	| "receipt-swiss-franc"
	| "receipt-text"
	| "receipt-turkish-lira"
	| "rectangle-circle"
	| "rectangle-ellipsis"
	| "rectangle-goggles"
	| "rectangle-horizontal"
	| "rectangle-vertical"
	| "recycle"
	| "redo"
	| "redo-2"
	| "redo-dot"
	| "refresh-ccw"
	| "refresh-ccw-dot"
	| "refresh-cw"
	| "refresh-cw-off"
	| "refrigerator"
	| "regex"
	| "remove-formatting"
	| "repeat"
	| "repeat-1"
	| "repeat-2"
	| "repeat-off"
	| "replace"
	| "replace-all"
	| "reply"
	| "reply-all"
	| "resize-corner"
	| "rewind"
	| "ribbon"
	| "road"
	| "robot-arm"
	| "robot-vacuum"
	| "rocket"
	| "rocking-chair"
	| "roller-coaster"
	| "rose"
	| "rotate-3d"
	| "rotate-ccw"
	| "rotate-ccw-clock"
	| "rotate-ccw-key"
	| "rotate-ccw-square"
	| "rotate-cw"
	| "rotate-cw-fading-clock"
	| "rotate-cw-square"
	| "route"
	| "route-off"
	| "router"
	| "rows-2"
	| "rows-3"
	| "rows-4"
	| "rss"
	| "ruler"
	| "ruler-dimension-line"
	| "russian-ruble"

type IconNameS =
	| "sailboat"
	| "salad"
	| "sandwich"
	| "satellite"
	| "satellite-dish"
	| "saudi-riyal"
	| "save"
	| "save-all"
	| "save-check"
	| "save-off"
	| "save-pen"
	| "save-plus"
	| "scale"
	| "scale-3d"
	| "scaling"
	| "scan"
	| "scan-barcode"
	| "scan-box"
	| "scan-eye"
	| "scan-face"
	| "scan-heart"
	| "scan-line"
	| "scan-qr-code"
	| "scan-search"
	| "scan-square"
	| "scan-text"
	| "school"
	| "scissors"
	| "scissors-line-dashed"
	| "scooter"
	| "screen-share"
	| "screen-share-off"
	| "scroll"
	| "scroll-text"
	| "search"
	| "search-alert"
	| "search-check"
	| "search-code"
	| "search-slash"
	| "search-x"
	| "section"
	| "send"
	| "send-horizontal"
	| "send-to-back"
	| "separator-horizontal"
	| "separator-vertical"
	| "server"
	| "server-cog"
	| "server-crash"
	| "server-off"
	| "server-plus"
	| "settings"
	| "settings-2"
	| "shapes"
	| "share"
	| "share-2"
	| "sheet"
	| "shell"
	| "shelving-unit"
	| "shield"
	| "shield-alert"
	| "shield-ban"
	| "shield-check"
	| "shield-cog"
	| "shield-cog-corner"
	| "shield-ellipsis"
	| "shield-half"
	| "shield-keyhole"
	| "shield-lock"
	| "shield-minus"
	| "shield-off"
	| "shield-plus"
	| "shield-question-mark"
	| "shield-user"
	| "shield-x"
	| "ship"
	| "ship-cargo"
	| "ship-wheel"
	| "shirt"
	| "shopping-bag"
	| "shopping-basket"
	| "shopping-cart"
	| "shopping-cart-minus"
	| "shopping-cart-plus"
	| "shovel"
	| "shower-head"
	| "shredder"
	| "shrimp"
	| "shrimp-off"
	| "shrink"
	| "shrub"
	| "shuffle"
	| "sigma"
	| "signal"
	| "signal-high"
	| "signal-low"
	| "signal-medium"
	| "signal-zero"
	| "signature"
	| "signpost"
	| "signpost-big"
	| "siren"
	| "skip-back"
	| "skip-forward"
	| "skull"
	| "slash"
	| "slice"
	| "sliders-horizontal"
	| "sliders-vertical"
	| "smartphone"
	| "smartphone-charging"
	| "smartphone-nfc"
	| "smile"
	| "smile-plus"
	| "snail"
	| "snowflake"
	| "soap-dispenser-droplet"
	| "sofa"
	| "solar-panel"
	| "sort-ascending"
	| "sort-descending"
	| "soup"
	| "space"
	| "spade"
	| "sparkle"
	| "sparkles"
	| "speaker"
	| "speech"
	| "spell-check"
	| "spell-check-2"
	| "spline"
	| "spline-pointer"
	| "split"
	| "split-square-horizontal"
	| "split-square-vertical"
	| "spool"
	| "sport-shoe"
	| "spotlight"
	| "spray-can"
	| "sprout"
	| "square"
	| "square-activity"
	| "square-arrow-down"
	| "square-arrow-down-left"
	| "square-arrow-down-right"
	| "square-arrow-left"
	| "square-arrow-out-down-left"
	| "square-arrow-out-down-right"
	| "square-arrow-out-up-left"
	| "square-arrow-out-up-right"
	| "square-arrow-right"
	| "square-arrow-right-enter"
	| "square-arrow-right-exit"
	| "square-arrow-up"
	| "square-arrow-up-left"
	| "square-arrow-up-right"
	| "square-asterisk"
	| "square-bottom-dashed-scissors"
	| "square-centerline-dashed-horizontal"
	| "square-centerline-dashed-vertical"
	| "square-chart-gantt"
	| "square-check"
	| "square-check-big"
	| "square-chevron-down"
	| "square-chevron-left"
	| "square-chevron-right"
	| "square-chevron-up"
	| "square-code"
	| "square-dashed"
	| "square-dashed-bottom"
	| "square-dashed-bottom-code"
	| "square-dashed-kanban"
	| "square-dashed-mouse-pointer"
	| "square-dashed-text"
	| "square-dashed-top-solid"
	| "square-dimensions"
	| "square-divide"
	| "square-dot"
	| "square-equal"
	| "square-exclamation-point"
	| "square-function"
	| "square-kanban"
	| "square-library"
	| "square-m"
	| "square-menu"
	| "square-minus"
	| "square-mouse-pointer"
	| "square-off"
	| "square-parking"
	| "square-parking-off"
	| "square-pause"
	| "square-pen"
	| "square-percent"
	| "square-pi"
	| "square-pilcrow"
	| "square-play"
	| "square-plus"
	| "square-power"
	| "square-radical"
	| "square-round-corner"
	| "square-scissors"
	| "square-sigma"
	| "square-slash"
	| "square-split-horizontal"
	| "square-split-vertical"
	| "square-square"
	| "square-stack"
	| "square-star"
	| "square-stop"
	| "square-terminal"
	| "square-text"
	| "square-user"
	| "square-user-round"
	| "square-x"
	| "squares-exclude"
	| "squares-intersect"
	| "squares-subtract"
	| "squares-unite"
	| "squircle"
	| "squircle-dashed"
	| "squirrel"
	| "stamp"
	| "star"
	| "star-check"
	| "star-fill"
	| "star-half"
	| "star-minus"
	| "star-off"
	| "star-plus"
	| "star-x"
	| "step-back"
	| "step-forward"
	| "stethoscope"
	| "sticker"
	| "sticky-note"
	| "sticky-note-check"
	| "sticky-note-minus"
	| "sticky-note-off"
	| "sticky-note-plus"
	| "sticky-note-x"
	| "sticky-notes"
	| "stone"
	| "store"
	| "stretch-horizontal"
	| "stretch-vertical"
	| "strikethrough"
	| "subscript"
	| "summary"
	| "sun"
	| "sun-dim"
	| "sun-medium"
	| "sun-moon"
	| "sun-snow"
	| "sunrise"
	| "sunset"
	| "superscript"
	| "swatch-book"
	| "swiss-franc"
	| "switch-camera"
	| "sword"
	| "swords"
	| "syringe"

type IconNameT =
	| "table"
	| "table-2"
	| "table-cells-merge"
	| "table-cells-split"
	| "table-columns-split"
	| "table-of-contents"
	| "table-properties"
	| "table-rows-split"
	| "tablet"
	| "tablet-smartphone"
	| "tablets"
	| "tag"
	| "tag-plus"
	| "tag-x"
	| "tags"
	| "tally-1"
	| "tally-2"
	| "tally-3"
	| "tally-4"
	| "tally-5"
	| "tangent"
	| "target"
	| "telescope"
	| "tent"
	| "tent-tree"
	| "terminal"
	| "test-tube"
	| "test-tube-diagonal"
	| "test-tubes"
	| "text-align-center"
	| "text-align-end"
	| "text-align-justify"
	| "text-align-start"
	| "text-cursor"
	| "text-cursor-input"
	| "text-initial"
	| "text-quote"
	| "text-search"
	| "text-wrap"
	| "theater"
	| "thermometer"
	| "thermometer-snowflake"
	| "thermometer-sun"
	| "thumbs-down"
	| "thumbs-up"
	| "tic-tac-toe"
	| "ticket"
	| "ticket-check"
	| "ticket-minus"
	| "ticket-percent"
	| "ticket-plus"
	| "ticket-slash"
	| "ticket-x"
	| "tickets"
	| "tickets-plane"
	| "timeline"
	| "timer"
	| "timer-off"
	| "timer-reset"
	| "toggle-left"
	| "toggle-right"
	| "toilet"
	| "tool-case"
	| "toolbox"
	| "tornado"
	| "torus"
	| "touchpad"
	| "touchpad-off"
	| "towel-rack"
	| "tower-control"
	| "toy-brick"
	| "tractor"
	| "traffic-cone"
	| "trailer"
	| "train-front"
	| "train-front-tunnel"
	| "train-track"
	| "tram-front"
	| "transgender"
	| "trash"
	| "trash-2"
	| "trash-off"
	| "tree-deciduous"
	| "tree-palm"
	| "tree-pine"
	| "trees"
	| "trending-down"
	| "trending-up"
	| "trending-up-down"
	| "triangle"
	| "triangle-alert"
	| "triangle-dashed"
	| "triangle-right"
	| "trophy"
	| "truck"
	| "truck-electric"
	| "turkish-lira"
	| "turntable"
	| "turtle"
	| "tv"
	| "tv-minimal"
	| "tv-minimal-play"
	| "type"
	| "type-outline"

type IconNameU =
	| "umbrella"
	| "umbrella-off"
	| "underline"
	| "undo"
	| "undo-2"
	| "undo-dot"
	| "unfold-horizontal"
	| "unfold-vertical"
	| "ungroup"
	| "university"
	| "unlink"
	| "unlink-2"
	| "unlock"
	| "unplug"
	| "upload"
	| "usb"
	| "usb-c-port"
	| "user"
	| "user-check"
	| "user-cog"
	| "user-group"
	| "user-key"
	| "user-lock"
	| "user-minus"
	| "user-pen"
	| "user-plus"
	| "user-round"
	| "user-round-arrow-left"
	| "user-round-check"
	| "user-round-cog"
	| "user-round-group"
	| "user-round-key"
	| "user-round-minus"
	| "user-round-pen"
	| "user-round-plus"
	| "user-round-search"
	| "user-round-x"
	| "user-search"
	| "user-shield"
	| "user-star"
	| "user-x"
	| "users"
	| "users-round"
	| "utensils"
	| "utensils-crossed"
	| "utility-pole"

type IconNameV =
	| "van"
	| "variable"
	| "vault"
	| "vector-polygon"
	| "vector-square"
	| "vegan"
	| "venetian-mask"
	| "venus"
	| "venus-and-mars"
	| "vibrate"
	| "vibrate-off"
	| "video"
	| "video-off"
	| "videotape"
	| "view"
	| "virus"
	| "virus-off"
	| "voicemail"
	| "volleyball"
	| "volume"
	| "volume-1"
	| "volume-2"
	| "volume-off"
	| "volume-x"
	| "vote"

type IconNameW =
	| "wallet"
	| "wallet-cards"
	| "wallet-minimal"
	| "wallpaper"
	| "wand"
	| "wand-sparkles"
	| "warehouse"
	| "washing-machine"
	| "watch"
	| "waves-arrow-down"
	| "waves-arrow-up"
	| "waves-horizontal"
	| "waves-ladder"
	| "waves-vertical"
	| "waypoints"
	| "webcam"
	| "webcam-off"
	| "webhook"
	| "webhook-off"
	| "weight"
	| "weight-tilde"
	| "wheat"
	| "wheat-off"
	| "whistle"
	| "whole-word"
	| "wifi"
	| "wifi-cog"
	| "wifi-high"
	| "wifi-low"
	| "wifi-off"
	| "wifi-pen"
	| "wifi-sync"
	| "wifi-zero"
	| "wind"
	| "wind-arrow-down"
	| "window-close"
	| "window-maximize"
	| "window-minimize"
	| "window-restore"
	| "wine"
	| "wine-off"
	| "workflow"
	| "worm"
	| "wrench"
	| "wrench-off"

type IconNameX =
	| "x"
	| "x-line-top"

type IconNameZ =
	| "zap"
	| "zap-off"
	| "zodiac-aquarius"
	| "zodiac-aries"
	| "zodiac-cancer"
	| "zodiac-capricorn"
	| "zodiac-gemini"
	| "zodiac-leo"
	| "zodiac-libra"
	| "zodiac-ophiuchus"
	| "zodiac-pisces"
	| "zodiac-sagittarius"
	| "zodiac-scorpio"
	| "zodiac-taurus"
	| "zodiac-virgo"
	| "zoom-in"
	| "zoom-out"

export type IconName =
	| IconNameA
	| IconNameB
	| IconNameC
	| IconNameD
	| IconNameE
	| IconNameF
	| IconNameG
	| IconNameH
	| IconNameI
	| IconNameJ
	| IconNameK
	| IconNameL
	| IconNameM
	| IconNameN
	| IconNameO
	| IconNameP
	| IconNameQ
	| IconNameR
	| IconNameS
	| IconNameT
	| IconNameU
	| IconNameV
	| IconNameW
	| IconNameX
	| IconNameZ

-- Drawn at the size and color of text, so `color` and `size` style it.
export type IconProps = {
	class: Class?,
	style: Style?,
	state: string?,
	name: IconName?,
	tone: Tone?,
	size: FontSize?,
	-- Turns without end, for a loader (`loader-circle`); `animation_speed`
	-- paces it and 0 stops it.
	spin: boolean?,
	-- Shown under the pointer; sent on a right-click (to the mod `to`, else
	-- this one); copied on a click.
	tooltip: string?,
	context: Data,
	copy: string?,
	to: string?,
	-- Luau doesn't check literals in list positions against a union, so
	-- write `name = "cpu"` (checked here) rather than `{ "cpu", ... }`.
	[number]: string,
}

export type Fit = "contain" | "cover" | "fill" | "scale-down" | "none"

-- A picture from a file: relative to the mod's folder, `~/...`, or absolute.
-- Not a URL: have a provider download it to a cache. A missing file leaves
-- an empty box of `width` x `height`. `radius` in a rule rounds it.
export type ImageProps = {
	class: Class?,
	style: Style?,
	state: string?,
	src: string?,
	width: number?,
	height: number?,
	fit: Fit?,
	-- Screen pixels per picture pixel (1 is 100 %), panned so `center` is
	-- in the middle: a viewer. Unset, it fits as `fit` says. Without a
	-- `width` or `height` it fills its parent that way.
	zoom: number?,
	-- The point of the picture in the middle while zoomed: `{ x, y }`
	-- fractions of the picture; `{ 0.5, 0.5 }` when unset.
	center: { number }?,
	-- Sent with `width`, `height` (the picture's own pixels), `box_width`,
	-- `box_height` and `fit` (the zoom that fits it) when they change.
	measure: Data,
	-- Drawn over the picture wherever it lands, so `area` there is in
	-- fractions of the picture: a crop frame, spots, a grid.
	overlay: { Child }?,
	-- Shown under the pointer; sent on a right-click (to the mod `to`, else
	-- this one); copied on a click.
	tooltip: string?,
	context: Data,
	copy: string?,
	to: string?,
	[number]: string,
}

-- A line through `points`, evenly spaced across its box. Its style's
-- `color` strokes it, `background` fills the area to the baseline, and
-- `border_color` draws the baseline, dashed.
export type LineProps = {
	class: Class?,
	style: Style?,
	points: { number },
	min: number?,
	max: number?,
	baseline: number?,
	area: boolean?,
	dots: ("last" | "all")?,
	stroke: number?,
	dashed: boolean?,
	width: number?,
	height: number?,
}

-- Time Machine-style vertical ruler, with native Dock-like magnification.
export type RevisionTimelineProps = {
	id: string?,
	entries: { { id: string, day: string?, label: string, summary: string? } },
	selected: string?,
	-- Sent with one-based index, revision (id), day and label added.
	select: any?,
	to: string?,
	width: number?,
	height: number?,
	grow: boolean?,
	disabled: boolean?,
	tick_width: number?,
	tick_height: number?,
	spacing: number?,
	-- Ordinary tick's peak width multiplier; 1 disables magnification.
	magnification: number?,
	-- Number of neighbours affected on either side; spread controls vertical expansion.
	radius: number?,
	spread: number?,
	side: ("left" | "right")?,
	labels: ("all" | "active" | "hover" | "none")?,
	dates: boolean?,
	preview: boolean?,
	-- Pixels above the first tick and below the last, for a card taller than the ticks.
	inset: number?,
	-- Width of the preview card, which may then reach past the timeline's box.
	card_width: number?,
	-- Lines of summary the preview card shows at most.
	summary_lines: number?,
	-- Which of the card's texts is drawn in the foreground color.
	emphasis: ("label" | "summary")?,
	class: Class?,
	style: Style?,
	state: string?,
}

-- Lines through points the view places itself, in pixels from the box's
-- top-left corner: arrows between dependent bars on a timeline, the
-- connectors of a diagram. Each line is stroked in its `color`, else the
-- style's `color`, else the border color. Without `width` and `height` it
-- fills its parent; it takes no clicks, so it can float over what it links.
export type PathsProps = {
	class: Class?,
	style: Style?,
	paths: { Polyline },
	width: number?,
	height: number?,
}

export type Polyline = {
	-- Corners in order, flat: { x1, y1, x2, y2, ... }, in pixels.
	points: { number },
	color: string?,
	-- Its width, 0.5 to 4096: a straight line may be as wide as a box, for a
	-- picture of many boxes in one element.
	stroke: number?,
	dashed: boolean?,
	-- Pixels drawn and left out, over and over, instead of `dashed`'s own
	-- { 4, 3 }: { 2, 4 } for dots, { 8, 5 } for long dashes; 1 to 64 each.
	dash: { number }?,
	-- Rounds each corner by this many pixels, as an elbow connector does.
	radius: number?,
	arrow: ("end" | "start" | "both")?,
}

-- Many small squares in rows as one element, a letter each: a fleet's
-- machines, jobs or sandboxes at a glance. It costs a fraction of a box per
-- square, so it can change several times a second. As large as its squares;
-- it takes no clicks.
export type CellsProps = {
	class: Class?,
	style: Style?,
	-- A letter (ASCII) per square, row by row, at most 10,000. One without a
	-- look, such as a space, leaves its place empty.
	cells: string,
	-- Squares in a row, 1 to 1,000.
	columns: number,
	-- A square's side, 1 to 256 pixels (default 14), the room between two, 0
	-- to 64 (default 3), and how round its corners are (default a quarter of
	-- the side).
	size: number?,
	gap: number?,
	radius: number?,
	-- By letter: a color, or `{ color, scale }` for a smaller square in the
	-- middle of its place (`scale` 0.05 to 1).
	looks: { read [string]: string | CellLook },
}

export type CellLook = { color: string, scale: number? }

-- A box of diagonal stripes in its style's `color` over its `background`.
export type HatchProps = {
	class: Class?,
	style: Style?,
	gap: number?,
	width: number?,
	height: number?,
	grow: boolean?,
}

-- A horizontal progress bar: filled smoothly to `value` (0 to 1), or a
-- continuous sweeping indicator when `busy` is true or `value` is unset.
-- Styled by `progress`: `background` is the track, `color` (or `gradient`)
-- the fill, `radius` the corner rounding, and `transition` the determinate
-- easing duration.
export type ProgressProps = {
	class: Class?,
	style: Style?,
	value: number?,
	busy: boolean?,
	tone: Tone?,
	width: number?,
	height: number?,
	grow: boolean?,
}

-- Markdown the host renders: headings, emphasis, lists, task lists, tables,
-- quotes, GitHub alerts, footnotes, frontmatter and highlighted code with a
-- copy button, up to 1 MiB; math too in a build with `math`. The `markdown`
-- rule styles the box, and its `color` (or an ancestor's, or `tone`) the
-- body text; `markdown-code` its code, `markdown-quote` its quotes,
-- `markdown-alert` its alerts, `markdown-link` its links (`color`, the
-- underline's `border_color`, `border = "none"` for none, and on `:hover`
-- `color`, `background`, `border_color`; GPUI takes only `color`),
-- `markdown-find` and `markdown-find-current` the matches of `find`. A
-- link never opens by itself: a click sends `link`, a table getting a `url`
-- field and anything else arriving as `{ msg = link, url = url }`; a
-- `#heading` link scrolls to its heading. A `[label](cite:source)` link
-- draws a source chip.
export type MarkdownProps = {
	class: Class?,
	style: Style?,
	state: string?,
	text: string?,
	-- The body's size, a step or pixels; headings and code scale from it.
	size: FontSize?,
	-- Its body text's color, as `ui.text`'s, over the stylesheet's.
	tone: Tone?,
	link: Data,
	-- With `link`: its click also says which keys were held (`shift`,
	-- `alt`, `ctrl`, `cmd`, `secondary`, each `true` when held, as a row's
	-- `held`) and `clicks`, 0 for a key press on a focused link, else the
	-- clicks in a row (Rune always says 1).
	held: boolean?,
	-- A link's tooltip by its address, over the link's own title
	-- (`[text](url "title")`, which shows when this names none and every
	-- link to that address has the same title).
	tooltips: { [string]: string }?,
	-- The mod its messages go to; this one when unset.
	to: string?,
	grow: boolean?,
	-- Scroll its own content; give it `grow` or a `height`.
	scroll: boolean?,
	width: number?,
	height: number?,
	max_width: number?,
	-- Show at most this many lines of text (not with `scroll`).
	lines: number?,
	-- Show pictures from files a `ui.image` could show, never from the web.
	images: boolean?,
	-- Sent when a picture on a line of its own is clicked, with `src` and
	-- `alt` added.
	image: Data,
	-- Sent as the headings change, with `headings` added:
	-- { level, text, at (bytes into the text), slug }.
	outline: Data,
	-- Sent as a scrolling document passes a heading, with `heading`, its
	-- index, added.
	section: Data,
	-- Scrolls there when it changes; a new `seq` goes to one place again.
	reveal: { at: number, seq: number? }?,
	-- Text to mark wherever it shows.
	find: string?,
	-- Which match is current, from 1: marked strongly and scrolled to.
	find_index: number?,
	-- Sent as the number of matches changes, with `count` added.
	found: Data,
	-- Fade in what is added to `text`, as an answer streams in.
	stream: boolean?,
	-- With `scroll`: sent as the reader scrolls, with `fraction` added, from
	-- 0 (the top) to 1 (the end at the bottom). Not sent for `scroll_at`.
	scrolled: Data,
	-- With `scroll`: scrolls to `fraction` (0 to 1) when it changes; a new
	-- `seq` goes to one place again. A source and its preview follow each
	-- other with `scrolled` and `scroll_at`.
	scroll_at: { fraction: number, seq: number? }?,
	[number]: string,
}

export type TerminalEngine = "alacritty" | "ghostty"
-- What keeps the shell running: `auto` (default) is herdr-core, else tmux,
-- else a pty. herdr-core and tmux keep it across launches; a pty ends with
-- the app. One that isn't installed falls back to the next.
export type TerminalBackend = "auto" | "herdr-core" | "tmux" | "pty"

-- A live shell (your login shell). The host keeps it by mod and `id`.
export type TerminalProps = {
	class: Class?,
	style: Style?,
	state: string?,
	id: string?,
	-- Where it starts: a path or `~/...`; the home folder when unset.
	cwd: string?,
	engine: TerminalEngine?,
	backend: TerminalBackend?,
	-- Typed at a new shell's first prompt and never run: the user reads it
	-- and presses Return. One line of visible characters, up to 500. Such a
	-- shell is always a `pty`.
	draft: string?,
	-- Sent once, with `exited = true` added, as the shell exits (Ctrl-D,
	-- `exit`). Without it the terminal says so and Enter starts another.
	exit: Data?,
	-- Sent, to this mod only, as the shell reports something, with `event`
	-- added: "prompt", "started" (`command?`), "finished" (`command?`,
	-- `status?`, `took_ms`), "folder" (`path`, `host?`), "title" (`title`)
	-- or "notice" (`title?`, `body`). A table is added to; anything else
	-- arrives as `msg`. Any program can print these, so show them, and
	-- never act on them.
	shell: Data?,
	[number]: string,
}

-- A web page in a native view, kept by mod and `id`. `url` navigates when
-- it changes from the last one given; the user's own navigation stands
-- until then. Only http, https and file addresses.
export type BrowserProps = {
	class: Class?,
	style: Style?,
	state: string?,
	id: string?,
	url: string?,
	-- Last http(s) address to restore when the host creates a view. Changing
	-- it leaves a live browser alone. Requires an http(s) url.
	resume_url: string?,
	-- A folder app, in place of `url`: an absolute folder whose
	-- `index.html` shows in an opaque origin with no network, its scripts
	-- and stylesheets from the folder only.
	folder: string?,
	-- With `folder`: the key its localStorage is kept under for the mod,
	-- across launches; without it, it lasts while the page is open.
	storage: string?,
	-- For a web page: the name its cookies and storage are kept under for
	-- the mod, apart from the sign-ins the app's other pages share: a page
	-- for an agent, or a second account. It starts signed out. Kept across
	-- launches on macOS 14 and later, but for sign-ins a site ends with the
	-- session, and deleted when the user agrees to `forget-sign-ins` or
	-- uninstalls the mod; past eight of a mod's, on older macOS and on
	-- Windows it lasts while the page is open. Another name is another page.
	-- Windows shows one profile at a time: a page with another waits, with an
	-- error in its place, until the first is on screen no longer.
	profile: string?,
	-- The page's zoom factor, 0.25 to 5.
	zoom: number?,
	-- Sent as the page navigates, its title changes or a load starts or
	-- ends, with `url`, `title` and `loading` added, and `back` and
	-- `forward` (whether it can go there) where the platform says (a
	-- non-table message arrives as `{ msg = ... }`).
	navigate: Data,
	-- Sent as a load starts and finishes, with `loading` and `url` added.
	loading: Data,
	-- Hosts (with their subdomains) its pages may open sign-in popups onto,
	-- besides the page's own: a `window.open` with a size opens a window of
	-- its own that shares the page's sign-ins and answers its opener (macOS).
	-- At most 64.
	popups: { string }?,
	-- Content blocking for a web page (macOS, so far): loads from these hosts
	-- and their subdomains are refused where they are a third party to the
	-- page (a listed site's own pages still load), and look to the page like empty
	-- successes (a script or picture loads empty, a fetch answers 200), which
	-- gets a reader past a simple ad-blocker wall; a page that looks harder
	-- can still tell, and probe which hosts are listed.
	-- `{ "doubleclick.net" }`; at most 20,000.
	block: { string }?,
	-- CSS selectors hidden, on every site (`["*"]`) or on a site and its
	-- subdomains: `{ ["*"] = { ".ad-slot" }, ["news.example"] = { "#cookie-dock" } }`.
	-- Each is a rule of its own: one WebKit cannot read hides nothing, the
	-- rest still do.
	hide: { [string]: { string } }?,
	-- Whether `block` and `hide` apply (default true); a change reloads the
	-- page, as a switch beside a reader's toolbar does.
	blocking: boolean?,
	[number]: string,
}

-- HTML shown sealed, kept by mod and `id`: its scripts never run and it
-- loads nothing but itself (pictures and fonts inline, as `data:`), and it
-- follows the app's light or dark look. Give `html` or `src`, a file named
-- as `ui.image` names pictures (the app's folders or the image cache, where
-- a provider writes a page too large to publish). Links are told, never followed; `#part`
-- scrolls to it. A table message gets the fields added; any other value
-- arrives as `{ msg = ... }`.
export type DocumentProps = {
	class: Class?,
	style: Style?,
	state: string?,
	id: string?,
	html: string?,
	src: string?,
	-- Sent as a link is clicked, with `url` (as written) and `text` added.
	link: Data,
	-- With `link`: its click also says which keys were held and `clicks`,
	-- as `MarkdownProps.held` does.
	held: boolean?,
	-- Sent as it scrolls, at most every 100 ms, with `y`, `height` and
	-- `content_height` (points) added.
	scroll: Data,
	-- When it changes (a new `seq` asks again): a `y` (points down, as
	-- `scroll` told) or an element's `id`, brought to the top.
	scroll_to: (number | string | { y: number?, id: string?, seq: any? })?,
	-- Sent as the selection changes, with `text` ("" once none) and its box
	-- `x`, `y`, `width`, `height`, in points from the box's top left as it
	-- shows.
	select: Data,
	-- Edited in place; a link then opens with cmd (ctrl) and a click.
	editable: boolean?,
	-- While editable: sent with `html`, the whole document, half a second
	-- after an edit; give it back as `html` and nothing reloads. Grown past
	-- the 8 MB `html` takes, it comes with `error` instead.
	change: Data,
	-- While editable: sent with `html` as the document loses the keyboard,
	-- and `edited`, whether it was typed into since the last `done` (or
	-- since it loaded): skip saving a blur that changed nothing.
	done: Data,
	-- Text to mark wherever it shows, ignoring case, as `ui.markdown`'s;
	-- up to 256 bytes.
	find: string?,
	-- Which match is current, from 1: marked strongly and scrolled to, a
	-- closed <details> holding it opened.
	find_index: number?,
	-- Sent as the number of matches changes, with `count` added.
	found: Data,
	-- Keys the document hands back to the app while it has the keyboard,
	-- named as a menu's `shortcut` (`"/"`, `"?"`, `"escape"`,
	-- `"alt-down"`): each reaches the window as if typed with nothing
	-- focused, never while typing in the document, and Escape not while a
	-- popover or modal dialog in it is open. No `ctrl`, `cmd` or
	-- `secondary`.
	app_keys: { string }?,
	[number]: string,
}

-- A view the app writes in Rust and registers by `name` (an app on the
-- Moonframe library; the starter has none). The host keeps it by mod and
-- `id`, so it lives across reloads and while hidden, and hands it `props`,
-- telling it when they change. What the user does in it comes back to this
-- mod's `update` as messages the view chooses.
-- One node of a `ui.diagram` document. With `x`, `y`, `w` and `h` it stays
-- where it is; without, the diagram is laid out.
export type DiagramNode = {
	id: string,
	label: string?,
	sublabel: string?,
	-- box rounded pill diamond circle (ellipse) cylinder note (sticky) text
	kind: string?,
	tone: Tone?,
	-- `#rrggbb`, over the card color.
	fill: string?,
	group: string?,
	x: number?,
	y: number?,
	w: number?,
	h: number?,
}

-- One edge of a `ui.diagram` document.
export type DiagramEdge = {
	id: string?,
	from: string,
	to: string,
	label: string?,
	kind: ("solid" | "dashed" | "dotted" | "thick" | "invisible")?,
	dashed: boolean?,
	-- none arrow open circle cross triangle diamond hollow-diamond
	start: string?,
	["end"]: string?,
	tone: Tone?,
}

-- A diagram the view lays out: a flow of nodes, edges and groups, or a
-- sequence of messages between participants (its `nodes`).
export type DiagramDocument = {
	kind: ("flow" | "sequence")?,
	direction: ("down" | "up" | "right" | "left")?,
	-- `DiagramNode`s and `DiagramEdge`s.
	nodes: { any }?,
	edges: { any }?,
	groups: { { id: string, label: string?, parent: string?, tone: Tone? } }?,
	messages: { { from: string, to: string, label: string?, kind: ("sync" | "async" | "reply")? } }?,
	notes: { { over: { string }, text: string, before: number? } }?,
}

-- `ui.diagram` (the `diagram` feature): a diagram drawn, laid out and
-- edited in Rust. The mod keeps the document and applies what it hears:
-- `selected`, `moved`, `resized`, `created`, `connected`, `deleted`,
-- `edited`, `opened`, `zoom`, `tool`, `pin`, `spots`.
export type DiagramProps = {
	id: string?,
	class: Class?,
	style: Style?,
	-- The Luau `diagram` component's document: every shape placed. Each
	-- is a `DiagramNode` and a `DiagramEdge` (typed `any`: a mod's own
	-- record types would not pass, as Luau's lists are invariant).
	shapes: { any }?,
	links: { any }?,
	-- Or a document to lay out.
	document: DiagramDocument?,
	-- Or Mermaid (flowchart, sequence, state, class, er) or Graphviz DOT
	-- text, laid out the same way; what does not parse shows why.
	mermaid: string?,
	dot: string?,
	-- "edit" changes it (the default with `shapes`), "view" only looks.
	mode: ("view" | "edit")?,
	-- select hand connector, or a node kind to draw.
	tool: string?,
	selected: { string }?,
	-- Nodes and edges drawn in the accent.
	highlight: { string }?,
	-- Numbered pins on the nodes something is said about, `tone` as a node's;
	-- a click tells `{ pin = id }`. While `pinned` names one, its nodes are
	-- brought into view and the mod hears where they are, for a card over the
	-- view: `{ spots = { id, x, y, w, h, width, height } }`, in pixels of a
	-- view that wide and high, and `{ spots = { id } }` while the view moves.
	pins: { { id: string, label: string?, tone: string?, about: { string } } }?,
	pinned: string?,
	-- A new one opens the same pin again: into view, and told anew.
	pinned_seq: number?,
	-- Asked again with each new `seq`.
	camera: { fit: boolean?, keep_fit: boolean?, zoom: number?, zoom_by: number?, seq: any }?,
	-- "focus": scrolling pans only after a click inside (in a page that
	-- scrolls, as a chat does).
	scroll: "focus"?,
	-- Writes the diagram, in the app's colors, to the share folder as
	-- `format` ("png" or "svg"), once per new `seq`; the mod hears
	-- `{ exported = { path, format, seq } | { error, format, seq } }` and may
	-- pass the path to `app:share`. With `to`, the path of a save panel's
	-- answer (`app:pick`), it is written there instead, once per answer.
	-- "mermaid" writes no file: the mod hears its `text`, for the `copy` of a
	-- control the user clicks. While it is asked for, each change of the
	-- diagram takes that back with an `error`, then tells the new `text`.
	export: { format: ("png" | "svg" | "mermaid")?, to: string?, seq: any }?,
	[string]: any,
}

-- `ui.agent_map` (the `agent-map` feature): agent sessions as bubbles, sized
-- by the time each worked, in a circle for each group, joined to the one that
-- started it, over a timeline to drag or play. It is laid out and drawn in
-- Rust: panning, zooming, scrubbing and playing run no Luau, so it takes
-- thousands. The mod hears `{ now = AgentMapNow }` (as the data, a pick or the
-- playhead change, at most five times a second while that moves), `{ selected
-- = id | false }`, `{ playing = boolean }` and what `film` came to.
-- With `show = "list"` it is what the agents, their sub-agents and the user
-- said to each other: a table, one chat as a sequence, filters, and a bar that
-- plays the day again. It takes `talk`, `hidden` and `stale` alone, and the
-- mod hears `{ hidden = { string } }` when the user changes the filters.
-- With `show = "flow"` it is who sent events to whom: publishers, their streams
-- and those that follow them, joined by links as wide as what went along them
-- by the playhead of the same bar, with a light for each event that passes. It
-- takes `flow` and `stale` alone.
export type AgentMapProps = {
	id: string?,
	class: Class?,
	style: Style?,
	-- "map" unless given.
	show: ("map" | "list" | "flow")?,
	-- For the list: what `provider:runs` answers to `{ look = true, talk =
	-- true }`, JSON text or its parts.
	talk: string | { string } | nil,
	-- The kinds the list leaves out: "talk", "control", "chats", "shared",
	-- "own" (an agent woken by its own command), and "you" for all that is
	-- from or to the user.
	hidden: { string }?,
	-- For the flow: JSON text or its parts, `{ from, at, streams, follows,
	-- events }`, its times in seconds since 1970. A stream is `{ name, by,
	-- package }`, `by` the mod that publishes on it. A follow is `{ stream,
	-- name, package, start, seen, aside }`: the mod `name` was told of the
	-- events of a stream numbered after `start` up to `seen`, and `aside` of
	-- them were set aside. An event is `[stream, number, time]`. Streams are
	-- counted from 0.
	flow: string | { string } | nil,
	-- JSON text, or its parts in a list when it is over 1 MiB: `{ from, at,
	-- agents, links }`. `from` and `at` are milliseconds since 1970, and all
	-- other times seconds after `from`. An agent is `{ id, parent, title,
	-- project, app, host, runs = { { start, end } } }`, `end` -1 while it
	-- works; a link is `{ from, to, time }`, `from` and `to` counted from 0.
	data: string | { string } | nil,
	-- "project" unless given.
	group: ("project" | "app" | "host")?,
	-- How many of the last days it shows, 1 to 90; 2 unless given.
	days: number?,
	-- One group's name: the others are faint.
	only: string?,
	-- A search: the sessions with each of the words in their title or project,
	-- and those `said` names (ids the mod found by what was said in them),
	-- stay bright and the others are faint. `AgentMapNow.found` lists them.
	find: { words: string, said: { string }? }?,
	-- A session's id.
	selected: string?,
	playing: boolean?,
	-- How many times faster than usual it plays; 1, all the days in a minute,
	-- unless given. It may change while it plays.
	speed: number?,
	-- For a provider that says when it has more: the map sends `{ look =
	-- stale }` once for each new one, and only while it is on screen.
	stale: any?,
	-- Each is done once per new `seq`: back to now, all in view, a zoom.
	camera: { live: boolean?, fit: boolean?, zoom_by: number?, seq: any }?,
	-- Saves the days shown as a video to share (macOS): an .mp4 of 1920 by
	-- 1080, played at `speed` but in at most 15 seconds, made once per new
	-- `seq` while the map goes on. `to` is the path of a save panel's answer
	-- (`app:pick`), good for one video. `names = false` leaves out what
	-- sessions, projects and computers are called. The mod hears `{ film = {
	-- progress, seq } }` from 0 to 1 as it goes, then `{ film = { path, seq }
	-- }`, a file it may pass to `app:share`, or `{ film = { error, seq } }`.
	-- Without `film`, or with another `seq`, the one being made stops.
	film: { to: string, seq: any, names: boolean? }?,
}

-- One session in what `ui.agent_map` tells.
export type AgentMapRow = {
	id: string,
	title: string,
	project: string,
	app: string,
	host: string,
	-- Its project's, as `#rrggbb`.
	color: string,
	working: boolean,
	-- How long it has been at work, or idle, in seconds.
	since: number,
	-- Messages, in `with`.
	count: number?,
}

export type AgentMapNow = {
	-- As the user's clock says it: `Thu 9:08 PM`.
	clock: string,
	live: boolean,
	working_count: number,
	working: { AgentMapRow },
	recent: { AgentMapRow },
	groups: { { key: string, color: string?, seconds: number, working: number } },
	-- What all of them worked, together.
	seconds: number,
	-- The one picked.
	detail: {
		row: AgentMapRow,
		seconds: number,
		started: string,
		messages: number,
		parent: AgentMapRow?,
		children: { AgentMapRow },
		children_count: number,
		with: { AgentMapRow },
	}?,
	-- With `find`: those found by title or project, then the others `said`
	-- names, newest first and at most 100 each, and how many there are.
	found: {
		titled: { AgentMapRow },
		titled_count: number,
		said: { AgentMapRow },
		said_count: number,
		-- The ids of those counted that are in neither list, which are cut short.
		unlisted: { string },
	}?,
}

-- `ui.web_view` (the `web-view` feature, macOS): a page this package brings,
-- sandboxed and without the network. What it sends with `moonframe.send`
-- arrives as `{ page = id, data = ... }` in `update`; what it keeps with
-- `moonframe.keep`, the host saves by the mod and `id`.
export type WebViewProps = {
	id: string?,
	class: Class?,
	style: Style?,
	-- The folder of its `index.html`, relative to this Luau file and inside
	-- the same package.
	folder: string,
	-- What the page hears with `moonframe.listen`, again when it changes.
	data: any,
	-- What it shows, in words: what an agent's `look` reads.
	outline: string?,
	-- Loads the page again, once per new value.
	reload: any,
}

-- `ui.html` (the `html` feature): an HTML document laid out by litehtml
-- off the UI thread. No JavaScript, no network (only `data:` images show),
-- no outside stylesheets; over 2 MiB or nested too deep it shows as plain
-- text. `http` and `https` links open in the browser; any other (`note:`,
-- `mailto:`, an app's own scheme) is the `link` message with `url` added.
export type HtmlProps = {
	id: string?,
	class: Class?,
	style: Style?,
	-- The document, or a fragment of one.
	html: string,
	-- A font family, else the theme's.
	font: string?,
	-- The text size in pixels, else 14.
	size: number?,
	-- Dark or light whatever the theme; the document's
	-- `prefers-color-scheme` follows it.
	dark: boolean?,
	-- Sent with `url` added when a link that is not a web page is clicked.
	link: Data,
}

-- An edit document for `ui.tracks` (moonframe-edit; the format is in
-- plans/cutaway.md). Times are seconds.
export type EditClip = {
	id: string,
	start: number,
	duration: number,
	media: string?,
	-- Where in its media it reads from.
	["in"]: number?,
	-- A title's or caption's words.
	text: string?,
	name: string?,
	-- Clips sharing a link move, trim and split together.
	link: string?,
	gain_db: number?,
	[string]: any,
}

export type EditTrack = {
	id: string,
	kind: ("video" | "audio" | "title" | "caption")?,
	name: string?,
	muted: boolean?,
	hidden: boolean?,
	locked: boolean?,
	clips: { EditClip },
	[string]: any,
}

export type EditDocument = {
	name: string?,
	fps: number?,
	width: number?,
	height: number?,
	media: { [string]: { path: string, name: string?, duration: number?, [string]: any } }?,
	tracks: { EditTrack },
	markers: { { id: string, at: number, label: string?, tone: string? } }?,
	[string]: any,
}

-- `ui.tracks` (the `tracks` feature): a multitrack timeline drawn in
-- Rust. It never changes the document: the mod hears `{ edit = { ops,
-- label } }` (operations to apply, e.g. by sending them to a provider
-- that keeps the document), `{ selected = ids }`, `{ seek = t }`,
-- `{ play = true }`, `{ open = id }`, `{ tool = name }`, `{ zoom = pps }`.
export type TracksProps = {
	id: string?,
	class: Class?,
	style: Style?,
	-- A table, or the same as JSON text, whole or in parts
	-- (`app.edit.document_json`).
	document: EditDocument | { [string]: any } | string | { string },
	playhead: number?,
	-- Clip ids, or the same as JSON text (`app.edit.selected_json`).
	selected: ({ string } | string)?,
	-- Loudness per media id, 0 to 1, `rate` values a second of it.
	peaks: { [string]: { rate: number, values: { number } } }?,
	tool: ("select" | "blade")?,
	-- Drags snap to edges, the playhead and markers (default true).
	snap: boolean?,
	-- Keep the playhead in sight as it moves (default true).
	follow: boolean?,
	-- Asked again with each new `seq`: fit the sequence or zoom to `zoom`
	-- pixels per second.
	camera: { fit: boolean?, zoom: number?, seq: any }?,
	scroll_needs_focus: boolean?,
	[string]: any,
}

export type ViewProps = {
	class: Class?,
	style: Style?,
	state: string?,
	name: string?,
	id: string?,
	props: Data,
	[number]: string,
}

-- A Luau component run from `source`, a mod's main chunk, on a worker
-- thread under tighter budgets, seeing no `app`. It shows as code with a
-- Run button until `trusted` or its hash (SHA-256 of `source`, hex) is in
-- `approved`; Run sends `run` with `hash` added. Its `send "parent" (data)`
-- reaches the mod as `send` with `data` added.
export type LuauProps = {
	class: Class?,
	style: Style?,
	state: string?,
	id: string?,
	source: string?,
	trusted: boolean?,
	approved: { string }?,
	run: Data?,
	send: Data?,
	[number]: string,
}

-- A text field. The host keeps its text by mod and `id` (else its place in
-- the tree); `value` replaces the text only when it differs from the last
-- `value` passed. Messages carry the text: a table `msg` gets a `value`
-- field, anything else arrives as `{ msg = msg, value = text }`.
export type InputProps = {
	class: Class?,
	style: Style?,
	state: string?,
	id: string?,
	value: string?,
	placeholder: string?,
	-- Sent on each edit, with `value` and `caret` (bytes before the caret:
	-- `string.sub(value, 1, caret)` is what comes before it) added.
	change: Data,
	-- Selection movement, with `value` and the caret's byte offset added.
	select: Data,
	-- Sent on Enter, or ⌘/Ctrl-Enter when `multiline` (and Enter too with
	-- `enter = "submit"`).
	submit: Data,
	-- What Enter does in a multiline field: `"newline"` (default; ⌘/Ctrl-Enter
	-- submits) or `"submit"`, where Shift-Enter makes a new line, as in a
	-- chat's composer.
	enter: ("submit" | "newline")?,
	-- What was sent before, oldest first: Up with the caret on the first
	-- line recalls the entry before the one shown, Down on the last line the
	-- one after, and Down past the newest puts back what was being written.
	-- Each recall replaces the text as an edit, so `change` is sent.
	history: { string }?,
	-- Sent with `value` when it loses keyboard focus: a title edited in
	-- place is saved as the user clicks away.
	blur: Data,
	-- While focused, these keys send their message instead of editing:
	-- `{ up = "prev", escape = "close", ["shift-tab"] = "back",
	-- ["secondary-k"] = "clear" }` (`secondary` is ⌘ on macOS, Ctrl elsewhere).
	keys: { [string]: any }?,
	-- Takes every chord pressed in it, sent with `keys` added ("cmd-shift-p"),
	-- instead of editing: a field that records a shortcut.
	capture: Data,
	-- The mod the messages go to; the drawing mod when unset.
	to: string?,
	multiline: boolean?,
	-- Visible lines of a multiline field (default 3); it scrolls past them.
	rows: number?,
	-- A multiline field grows from `rows` with its lines up to this many,
	-- then scrolls.
	max_rows: number?,
	disabled: boolean?,
	-- Take keyboard focus when it appears, or when this turns true.
	focus: boolean?,
	-- The monospace font.
	mono: boolean?,
	-- A password: drawn as bullets, never copied or cut; one line only.
	secret: boolean?,
	-- Shown as it is typed, but never kept in a recording of the window: a
	-- field to paste tokens into.
	private: boolean?,
	-- Sent with `files` (paths) and, for a picture, `image = { path, width,
	-- height }` when files or a picture are pasted into it; text pastes.
	paste: Data,
	-- With `paste`, a pasted text of 800 characters or 11 lines or more is
	-- saved as a `.txt` file and sent as one of `files`, not typed. The
	-- message comes at once with `long = true, saving = true` (hold what you
	-- send), and again with `long = true` and the file.
	paste_long: boolean?,
	-- Sent with `paths`, `value` and `caret` (bytes before the character they
	-- were let go at, where the caret now is) when files are dropped on it; a
	-- caret shows where while they are over it. The field takes the drop, not
	-- a row or column around it, and a drop inside one of its `marks` goes to
	-- the nearer edge of it. Answer with `app:edit { field, insert }` to
	-- write there. The mod's `ui.image` may show them once they are found on
	-- the disk, which can be after the message. GPUI only for now.
	drop: Data,
	width: number?,
	grow: boolean?,
	-- Make it the address bar of this mod's `ui.browser` with this id (or
	-- `to`'s): Enter loads the text (a host over https, words as a web
	-- search), focus selects it, and Escape puts back the page's address.
	browser: string?,
	-- A writing field (needs `multiline`): markdown is styled as it is
	-- typed (headings bold, emphasis slanted, markup faded).
	prose: boolean?,
	-- Focus mode (needs `multiline`): the sentence or paragraph the caret is
	-- in stays in full ink and the rest of the text fades.
	dim: ("sentence" | "paragraph")?,
	-- Keep the caret's line in the middle of the field (needs `multiline`).
	typewriter: boolean?,
	-- A code editor for this language (needs `multiline`): `"luau"`,
	-- `"rust"`, ...; colored as typed, with line numbers. With `disabled`
	-- it is read only, not dimmed: its text can be selected and copied.
	code: string?,
	-- A code editor's caret goes to this line (from 1), scrolled into view,
	-- when it changes or the field takes a new `value`.
	line: number?,
	-- Where the caret goes when the field takes a new `value`, or when this
	-- changes: "start", "end" (after a recalled line), or a byte offset, as
	-- `change` and `select` count `caret`; or `{ start, end }`, a range of
	-- bytes it selects.
	caret: ("start" | "end" | number | { number })?,
	-- Up to 32 other writers' carets, in bytes. Painted in GPUI without
	-- moving the local selection. Unavailable in a secret field.
	remote_carets: { number }?,
	-- Tab and shift-Tab select the next and previous `[…]` span in the text
	-- (Tab moves on as usual past the last), and a new `value` without a
	-- `caret` selects its first: a prompt's placeholders.
	placeholders: boolean?,
	-- Spans painted under the text in the `text-mark` look, as a `ui.text`'s
	-- `marks`: `{ start, end }` character positions, 1-based and inclusive,
	-- placed in the text the field holds (the @names a draft mentions). At
	-- most 256; not with `secret`. GPUI only for now.
	marks: { { number } }?,
	-- With `multiline`: sent as the text scrolls (the wheel, the scrollbar,
	-- the caret carrying it), with `fraction` added, from 0 (the top) to 1
	-- (the last line at the bottom). Not sent for `scroll_at`.
	scrolled: Data,
	-- With `multiline`: scrolls the text to `fraction` (0 to 1) when it
	-- changes; a new `seq` goes to one place again.
	scroll_at: { fraction: number, seq: number? }?,
}

export type RegionProps = {
	name: string,
	direction: Direction?,
	gap: Space?,
	justify: Justify?,
}

-- Which side of its anchor a popover opens on.
export type Side = "top" | "bottom" | "left" | "right"
-- The anchor's edge it lines up with: left or right above and below, top or
-- bottom beside.
export type Anchor = "start" | "end"

-- Keystrokes an open popover or overlay takes, to the message each sends
-- to this mod's `update`: `{ escape = "close", down = "next", ["cmd-k"] = "find" }`.
-- A name is modifiers then a key, joined by `-`: modifiers `ctrl`, `alt`,
-- `shift`, `cmd` (Super/Windows elsewhere) and `secondary` (cmd on macOS,
-- ctrl elsewhere); keys `a`-`z`, `0`-`9`, a symbol such as `/`, `f1`-`f24`,
-- `escape`, `enter`, `tab`, `space`, `backspace`, `delete`, `insert`, `up`,
-- `down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown`.
export type Keys = { [string]: Data }

-- Content floating beside its anchor (the list part). While `open`, a click
-- outside sends `dismiss`. A `popover` stylesheet rule styles and animates it.
export type PopoverProps = {
	class: Class?,
	style: Style?,
	state: string?,
	open: boolean?,
	dismiss: Data,
	-- The mod `dismiss` and `keys` messages go to, if not this one.
	to: string?,
	side: Side?,
	align: Anchor?,
	gap: number?,
	width: number?,
	keys: Keys?,
	once: { string }?,
	-- While open, a click on the anchor reaches it instead of sending
	-- `dismiss`: a field whose suggestions show under it.
	anchor_clicks: boolean?,
	content: Element,
	[number]: Child,
}

export type Placement =
	"center"
	| "top"
	| "bottom"
	| "left"
	| "right"
	| "top-start"
	| "top-end"
	| "bottom-start"
	| "bottom-end"

-- Content floating over the whole window: a dialog or palette (`center`,
-- `top`), a sheet along an edge (`bottom`, `left`, `right`), a toast in a
-- corner. Open overlays stack in tree order above popovers. A click on the
-- backdrop or outside the content sends `dismiss`, and so does Escape unless
-- `keys` takes it. An `overlay` rule styles and animates the content, an
-- `overlay-backdrop` rule the dimmed window behind.
export type OverlayProps = {
	class: Class?,
	style: Style?,
	state: string?,
	open: boolean?,
	dismiss: Data,
	-- The mod `dismiss` and `keys` messages go to, if not this one.
	to: string?,
	place: Placement?,
	backdrop: boolean?,
	width: number?,
	height: number?,
	keys: Keys?,
	-- Of `keys`, those that act once per press, as a row's `once`.
	once: { string }?,
	content: Element,
}

-- Rows, of one height, each its own, or as tall as what they hold, of which
-- only those showing are
-- built and drawn, so a list of any length costs a screenful. `row(i)`
-- builds row `i` (from 1) and is called again as the list scrolls; keep it
-- cheap and pure.
export type ListProps = {
	class: Class?,
	style: Style?,
	state: string?,
	-- Names it among this mod's lists (default "list"); two need two ids.
	id: string?,
	count: number,
	-- Every row's height in pixels, or a function giving row `i`'s own
	-- (called for every row each time the view runs; up to 100,000 rows),
	-- or `{ estimate = n }` for rows as tall as what they hold (wrapped
	-- text, a chat's messages): one counts as `n` pixels until it is drawn.
	row_height: number | ((index: number) -> number) | { estimate: number },
	row: (index: number) -> Child,
	-- Sent with `first` and `last`, the rows (from 1) any part of which
	-- shows, and `y`, the pixels it is scrolled down (0 at the top), as
	-- they change while it scrolls and resizes.
	range: Data,
	-- When it changes (a new `seq` asks again): reveal row n, scrolling
	-- only as far as needed (`n` or `{ row = n, seq = s }`), or go back to
	-- a `y` its `range` told (`{ y = px, seq = s }`).
	scroll_to: (number | { row: number?, y: number?, seq: any? })?,
	-- The mod `range` and `reach_end` go to, if not the drawing one.
	to: string?,
	-- While at the bottom, stay there as new rows arrive (chat timelines, logs).
	follow: boolean?,
	-- Sent with `at_end = true|false` as it first lays out and each time
	-- it reaches or leaves the bottom (within the 24 px `follow` keeps).
	at_end: Data,
	-- Scrolls to the bottom each time this value changes (e.g. `{ seq = n }`).
	scroll_end: Data,
	-- Sent (to `to`, else this mod) once the bottom comes within
	-- `reach_end_within` pixels, and again only after `count` grew or the
	-- reader scrolled out of reach and back; rows shorter than the list ask
	-- at once. Load older rows as the reader scrolls down (GPUI only).
	reach_end: Data,
	-- How near the bottom `reach_end` asks, in pixels; default: the list's
	-- height (a screenful).
	reach_end_within: number?,
	-- When the vertical scrollbar shows (the GPUI backend; Rune follows
	-- the system's setting): "scrolling" (default, fades after idle),
	-- "always", "hover", or "never" (false also hides it).
	scrollbar: ("always" | "scrolling" | "hover" | "never" | boolean)?,
	gap: Space?,
	padding: Space?,
	grow: boolean?,
	width: number?,
	height: number?,
	surface: Surface?,
	border: Border?,
	shrink: boolean?,
	self_align: Align?,
	max_width: number?,
	max_height: number?,
	float: Float?,
}

-- A rectangle or line the host draws in a `ui.video`, in fractions of the
-- picture; a line has no `width` or no `height`.
export type VideoGuide = {
	x: number,
	y: number,
	width: number?,
	height: number?,
	-- #rrggbb or #rrggbbaa.
	color: string?,
}

-- `ui.video { source = "camera" }`: frames from a ring in shared memory.
export type VideoProps = {
	class: Class?,
	style: Style?,
	state: string?,
	source: string,
	still: boolean?,
	id: string?,
	-- Device pixels per picture pixel, 1 being 100 %; nil fits it.
	zoom: number?,
	center: { number }?,
	filter: ("auto" | "nearest" | "linear")?,
	color: ("srgb" | "display-p3" | "rec709" | "rec2020" | "rec2100-pq" | "rec2100-hlg" | "linear-srgb" | "linear-p3" | "none")?,
	extended: boolean?,
	-- Code values, then what multiplies and encodes them, in this order.
	black: number?,
	white: number?,
	gain: number?,
	gamma: number?,
	guides: { VideoGuide }?,
	-- Reveal a floating sibling through the native surface. Match its left
	-- and right inset, bottom offset, height and radius. Keep the sibling
	-- mounted while changing visible so the panel can fade in and out.
	panel: { read inset: number?, read bottom: number?, read height: number, read radius: number?, read visible: boolean?,
        read preview: { read left: number?, read width: number, read height: number, read gap: number? }? }?,
	-- A point to read, in fractions of the box, as `pointer` gives it.
	probe: { number }?,
	-- Sent each second with `fps`, `shown`, `skipped`, `latency`, `live`,
	-- `width`, `height`, `format`, `frame`, `fit` and `density` added.
	stats: Data?,
	-- Sent with `x`, `y`, `source`, `display` and `channel`? added.
	probed: Data?,
	width: number?,
	height: number?,
	tooltip: string?,
	context: Data?,
	copy: string?,
	to: string?,
	[number]: string,
}

-- `ui.machine { name = "default" }`: a Sheprd virtual machine's screen,
-- live, captured only while it shows. With `control`, clicks, drags, the
-- wheel and (once clicked) keys and typed text go to the guest.
export type MachineProps = {
	class: Class?,
	style: Style?,
	state: string?,
	-- The Sheprd machine's name.
	name: string,
	-- Another computer's machine: its host id or label (`--host`).
	host: string?,
	control: boolean?,
	fit: ("contain" | "cover")?,
	-- Frames a second at most, 0.2 to 10 (default 10).
	fps: number?,
	-- Sent as the stream changes, with `state` ("connecting" | "live" |
	-- "unavailable") added, `reason` when unavailable, and `width` and
	-- `height` (guest pixels) when live.
	status: Data?,
	id: string?,
	width: number?,
	height: number?,
	grow: boolean?,
	tooltip: string?,
	context: Data?,
	copy: string?,
	to: string?,
	[number]: string,
}

-- Where a `ui.map` gets its tiles. `openstreetmap`, the `carto-*` maps and
-- the `vector-*` maps need no key; the others need the provider's API key in
-- `key`. The `vector-*` maps are OpenFreeMap vector tiles drawn on the GPU by
-- gpui-maps, in builds with the `map-vector` feature.
export type MapProvider =
	"openstreetmap"
	| "carto-light"
	| "carto-dark"
	| "carto-voyager"
	| "esri-streets"
	| "vector-liberty"
	| "vector-positron"
	| "vector-streets"
	| "vector-dark"
	| "vector-graphite"
	| "stadia-smooth"
	| "stadia-smooth-dark"
	| "maptiler-streets"
	| "mapbox-streets"
	| "thunderforest-transport"

-- A street map from a tile provider, with pins and routes over it. Drag to
-- pan; the wheel, a pinch, a two-finger double tap, a double click and its
-- buttons zoom; two fingers turn it. Without `center` and `zoom` it frames
-- the pins and routes. Its style's `color`
-- strokes routes without their own.
export type MapProps = {
	class: Class?,
	style: Style?,
	provider: MapProvider?,
	-- The provider's API key, for those that need one.
	key: string?,
	-- { lat, lon } at the middle.
	center: { number }?,
	-- 0 (the whole world) to about 20 (a street).
	zoom: number?,
	-- A new `center`, `zoom` or `bearing` eases the map there instead of jumping,
	-- unless it is many screens away or animations are off.
	glide: boolean?,
	-- The compass direction up the box, in degrees clockwise from north. A
	-- new one turns the map where it stands. To draw a compass, feed the
	-- `bearing` from `move` back in, show it while that is not 0, and set
	-- this to 0 on a click.
	bearing: number?,
	pins: { MapPin }?,
	routes: { MapRoute }?,
	-- Sent with `lat`, `lon`, `zoom` and `bearing` (0 up to 360) added as
	-- the user moves the map.
	move: any?,
	-- Sent with `pin` (its index, from 1) added when a pin is clicked.
	select: any?,
	-- Sent once a `via` route's way along streets is known, with `route`
	-- (its index, from 1), `seconds` and `meters` added.
	routed: any?,
	-- Draws a "Go to My Location" button under the zoom buttons, sent with
	-- the map's `zoom` added on a click. The mod finds the place (a provider
	-- does) and answers with `center`.
	locate: any?,
	to: string?,
	width: number?,
	height: number?,
	grow: boolean?,
}

export type MapPin = {
	lat: number,
	lon: number,
	-- Up to three characters, drawn in the pin: "1", "A".
	label: string?,
	-- Drawn in the pin instead of a label.
	icon: IconName?,
	color: string?,
	-- "dot" on the place, "disc" on it (the default with a label or
	-- icon), or "balloon" above it with its tip on the place.
	shape: ("dot" | "disc" | "balloon")?,
	-- Drawn larger, above the others.
	selected: boolean?,
	-- A halo breathes out from it without end, in its color: where the
	-- user is. A still glow while animations are off.
	pulse: boolean?,
	-- Sent when it is clicked, instead of the map's `select`.
	msg: any?,
}

-- Either `points`, drawn as they are, or `via` stops the host routes along
-- streets (OpenStreetMap data, through routing.openstreetmap.de) by `mode`;
-- straight and faint until the way is known.
export type MapRoute = {
	-- Corners in order, flat: { lat1, lon1, lat2, lon2, ... }.
	points: { number }?,
	-- Stops in order, flat, two to 25 of them.
	via: { number }?,
	mode: ("walk" | "bike" | "car")?,
	color: string?,
	stroke: number?,
	dashed: boolean?,
}

-- `ui.number`'s options: `decimals` fixes the digits after the point
-- (0 to 20); without it, up to three show and trailing zeros drop.
export type NumberOptions = {
	decimals: number?,
}

-- `ui.date`'s options: how long (`style`, default "medium"), whether the
-- date shows (default true), and the time of day (true or "minutes",
-- "seconds"; default none).
export type DateOptions = {
	style: ("short" | "medium" | "long")?,
	date: boolean?,
	time: (boolean | "minutes" | "seconds")?,
}

declare ui: {
	-- Bind a local click to its public target. update receives { action = name, id = id }.
	-- Pass a button, item, row or column with no other click. Keep private data out of the id.
	action: (name: string, id: string, control: Element) -> Element,
	-- Bind the same target to input keys and a button. Recheck available in update.
	declare_action: <T>(spec: ActionSpec<T>) -> DeclaredAction<T>,
	-- First valid prop width, precomputed band or measured width, in that order.
	-- Widths are in 0..100000 points. Unknown width hides the content.
	width_decision: (spec: WidthSpec) -> WidthDecision,
	-- Declare a row, column or item's selection without exposing the compared values.
	selection: (predicate: SelectionPredicate, selected: boolean) -> RowSelection,
	row: (props: StackProps) -> Element,
	column: (props: StackProps) -> Element,
	panel: (props: PanelProps) -> Element,
	hsplit: (props: SplitProps) -> Element,
	vsplit: (props: SplitProps) -> Element,
	pane: (props: PaneProps) -> Element,
	text: (props: string | TextProps) -> Element,
	button: (props: ButtonProps) -> Element,
	item: (props: ItemProps) -> Element,
	badge: (props: string | BadgeProps) -> Element,
	icon: (props: IconName | IconProps) -> Element,
	image: (props: string | ImageProps) -> Element,
	line: (props: LineProps) -> Element,
	paths: (props: PathsProps) -> Element,
	cells: (props: CellsProps) -> Element,
	revision_timeline: (props: RevisionTimelineProps) -> Element,
	hatch: (props: HatchProps) -> Element,
	progress: (props: ProgressProps) -> Element,
	map: (props: MapProps) -> Element,
	terminal: (props: string | TerminalProps) -> Element,
	browser: (props: string | BrowserProps) -> Element,
	document: (props: string | DocumentProps) -> Element,
	video: (props: string | VideoProps) -> Element,
	machine: (props: string | MachineProps) -> Element,
	view: (props: string | ViewProps) -> Element,
	luau: (props: string | LuauProps) -> Element,
	diagram: (props: DiagramProps) -> Element,
	web_view: (props: WebViewProps) -> Element,
	agent_map: (props: AgentMapProps) -> Element,
	html: (props: HtmlProps) -> Element,
	tracks: (props: TracksProps) -> Element,
	input: (props: InputProps) -> Element,
	markdown: (props: string | MarkdownProps) -> Element,
	divider: () -> Element,
	spacer: () -> Element,
	region: (props: string | RegionProps) -> Element,
	-- With an `id`, an instance of the mod with state of its own.
	mount: (name: string | MountProps) -> Element,
	popover: (props: PopoverProps) -> Element,
	overlay: (props: OverlayProps) -> Element,
	list: (props: ListProps) -> Element,
	-- What `build()` returned the last time this view asked for `key` with
	-- the same `deps` (compared with `==`), or `build()` now.
	memo: <T>(key: string, deps: { any }, build: () -> T) -> T,
	-- The message `id` (or `id.attribute`) of the app's `locales/<language>/
	-- *.ftl` in the user's language, with named arguments (strings, numbers
	-- or booleans); English when the language lacks it, `id` itself when
	-- English does too.
	t: (id: string, args: { [string]: any }?) -> string,
	-- `value` the language's way: `1,234.5`, `1 234,5`, `1.234,5`.
	number: (value: number, options: NumberOptions?) -> string,
	-- The moment `seconds` after 1970 (UTC) in the system's time zone, the
	-- language's way: `Nov 10, 2026`, `10 nov. 2026`.
	date: (seconds: number, options: DateOptions?) -> string,
	-- The language the app's words show in, as a BCP 47 tag: `en-US`, `fr`.
	locale: () -> string,
}

-- One commit of `app.git.log`.
export type GitCommit = {
	sha: string,
	short: string,
	parents: { string },
	author: string,
	-- Seconds since 1970.
	time: number,
	-- Branches and tags pointing here.
	refs: { string },
	subject: string,
}

-- This machine's load, sampled by the host once a second.
-- What the `system` provider publishes, as `app.system`; declared in
-- app/providers/system/types.luau.
export type System = ProviderSystemPublished

-- `ios` is what MoonSwift reports on an iPhone or iPad.
export type Platform = "macos" | "linux" | "windows" | "ios"
export type Titlebar = "system" | "hidden"

-- The window, for a title bar the layout draws itself.
export type WindowState = {
	-- Which of the app's main windows it is, as a provider that shares the
	-- window it answers names it (`Voice.window`). Nil for another kind.
	id: number?,
	platform: Platform,
	-- `hidden` when the shell asked for it and the system agreed (a Linux
	-- compositor can insist on its own title bar).
	titlebar: Titlebar,
	maximized: boolean,
	fullscreen: boolean,
	-- The frontmost window.
	active: boolean,
	-- Closed but kept, off the screen, as `stay_open` has the last one.
	hidden: boolean?,
	-- The screen it is on: an `id` from `app.displays`.
	display: number?,
	-- Its content's size in whole points, updated as it is resized: switch
	-- to a narrow layout under a breakpoint. Nil where the renderer does
	-- not say (Rune).
	width: number?,
	height: number?,
}

-- A screen, in `app.displays`. `x`, `y`, `width` and `height` are its
-- place among the others, in points.
export type DisplayInfo = {
	id: number,
	primary: boolean,
	x: number,
	y: number,
	width: number,
	height: number,
}

-- How a process or socket provider's link stands, in `app.links`.
export type ProviderLink = {
	-- Whether the provider has its program.
	connected: boolean?,
	-- Messages not yet written.
	waiting: number,
	-- Messages dropped since it started: the queue was full or, for a
	-- socket, no one was there to hear them.
	dropped: number,
}

-- How a provider's run stands, in `app.providers`: `starting`, `running`,
-- `restarting` (it ended and starts again by itself after a wait: a process
-- with `restart = "on-failure"`, a socket provider's program gone) or
-- `stopped` (it ended and stays gone until `app:restart` or a reload). One
-- that ended says `why`: `exited` (its program left, its connection
-- closed), `trapped` (a Wasm trap, a native provider's panic or error, while
-- running) or `failed` (it never ran: a build, a missing program, a bad
-- manifest), and `reason`, what it said.
export type ProviderRun = {
	state: "starting" | "running" | "restarting" | "stopped",
	why: ("exited" | "trapped" | "failed")?,
	reason: string?,
}

-- How `app:awake` stands, in `app.awake`.
export type AwakeState = {
	-- Whether the system agreed to stay awake.
	held: boolean,
	-- Whether the display stays on too.
	display: boolean,
	-- Why it would not, if it would not.
	problem: string?,
}

-- How recording the window stands (`app:record`), in `app.recording`. The
-- shell shows it for as long as it records.
export type RecordingState = {
	state: "off" | "recording" | "paused" | "saving",
	-- A `clip` is short and made into a film once stopped; a `day` is long and
	-- leaves out what was said in chats.
	take: ("clip" | "day")?,
	-- How much is recorded, without the pauses.
	seconds: number?,
	bytes: number?,
	-- How much of the film is made while `saving`.
	percent: number?,
	-- The name of the last film; `app:record` with `show` shows its file.
	film: string?,
	-- There is a day recorded that `film` makes a film of.
	day: boolean?,
	-- What went wrong last.
	problem: string?,
}

-- A newer release of the app, in `app.update`: offered by the check it makes
-- by itself, or being installed.
export type AppUpdateOffer = {
	step: "offered" | "downloading" | "installing",
	version: string,
	-- The version running.
	current: string?,
	-- The release's page.
	page: string,
	-- Whether taking it installs it; otherwise it opens the download.
	installs: boolean,
	-- What is new since the version running, a line each, newest first.
	notes: { string },
	-- How much is downloaded, once the server has said how large it is.
	percent: number?,
}

-- With nothing to offer, in `app.update`: a newer version runs than the one
-- whose news the user last saw.
export type AppUpdateNews = {
	step: "updated",
	-- The version running, and the one last seen.
	version: string,
	since: string,
	-- The page of all releases.
	page: string,
	-- The GitHub repository (`owner/repo`), and what the tag of a release may
	-- start with, before its version; empty where it may be the version alone.
	repo: string,
	tags: { string },
	installs: boolean,
	notes: { string },
}

export type AppUpdate = AppUpdateOffer | AppUpdateNews

-- The last run's panic, in `app.crash`.
export type CrashReport = {
	-- What it said.
	message: string,
	-- The report's path, for the user to read or send.
	report: string,
}

-- Light, dark, or as the system is (switching as it does).
export type AppearanceMode = "system" | "light" | "dark"

-- `app.appearance`: set it with `{ to = "app:appearance", msg = "dark" }`.
export type Appearance = {
	-- What the user chose, kept across launches for the app and profile.
	mode: AppearanceMode,
	-- Whether the window is dark now (as `app.dark`).
	dark: boolean,
	-- Whether the system is dark now, whatever `mode` makes the window (a
	-- button cycling system, the system's opposite, the system's own reads
	-- it), as it changes. Nil where nothing draws, as in `--check`.
	system_dark: boolean?,
	-- The theme showing: `light_theme` or `dark_theme`, as the window is.
	theme: string,
	-- The theme light windows show and the one dark windows show, kept
	-- across launches; set with `{ to = "app:theme", msg = { dark = "Nord" } }`.
	-- "Default" is the stock look with the stylesheet's colors.
	light_theme: string,
	dark_theme: string,
	-- The popular themes, for a picker of the app's own: "Default" first,
	-- once for light and once for dark, then the user's own, then the rest by
	-- name. View > Themes has hundreds more, any of which can be set by
	-- name; the ones picked are always listed here.
	themes: { ThemeInfo },
}

-- A theme as `app.appearance.themes` lists it. Colors are `#rrggbb`.
export type ThemeInfo = {
	name: string,
	-- Made for dark windows: only such a theme can be the `dark_theme`.
	dark: boolean,
	background: string,
	foreground: string,
	accent: string,
	-- Six of its colors: red, green, yellow, blue, magenta, cyan.
	colors: { string },
}


-- `app.git`, from providers/git. When `available` is false only `reason`
-- is set (and `repository = false`); every other field is there otherwise.
export type GitFile = {
	path: string,
	-- "M", "A", "D", "R" (renamed or copied), "?" (untracked) or "U" (conflict).
	status: string,
	staged: boolean,
	unstaged: boolean,
	-- Lines against HEAD; 0 for binary and untracked files.
	added: number,
	deleted: number,
	-- Renames only.
	old_path: string?,
}

export type GitWorktree = {
	path: string,
	-- "" when detached.
	branch: string,
	head: string,
	current: boolean,
	-- Files with changes.
	changed: number,
	ahead: number,
	behind: number,
	detached: boolean,
	locked: boolean,
	prunable: boolean,
	bare: boolean,
}

export type GitBranch = {
	name: string,
	-- Short sha.
	head: string,
	-- Unix seconds of its last commit.
	time: number,
	upstream: string?,
	ahead: number,
	behind: number,
	-- The upstream was deleted.
	gone: boolean,
	current: boolean,
}

export type GitRemote = {
	name: string,
	url: string,
	host: string,
	-- "github", "gitlab" or "other".
	kind: string,
	owner: string,
	repo: string,
	-- https://host/owner/repo, when the url names a host.
	web_url: string?,
}

export type GitDiffLine = {
	-- "add", "del" or "ctx".
	kind: string,
	-- Line numbers in the old and new file; `old` is nil on "add" lines,
	-- `new` on "del" ones.
	old: number?,
	new: number?,
	-- Cut to 300 characters.
	text: string,
}

export type GitDiff = {
	path: string,
	binary: boolean,
	-- Lines in all hunks; at most 1200, then `truncated`.
	lines: number,
	truncated: boolean,
	hunks: { { header: string, old_start: number, new_start: number, lines: { GitDiffLine } } },
}

-- One commit with what it changed, against its first parent (a first
-- commit against nothing).
export type GitShown = {
	sha: string,
	short: string,
	parents: { string },
	author: string,
	email: string,
	-- Seconds since 1970.
	time: number,
	refs: { string },
	subject: string,
	-- The message past its subject, or "".
	body: string,
	-- "<status>\t<added>\t<deleted>\t<path>", status A, D, M or R; at most
	-- 400, then `truncated`, with `count` all of them.
	files: { string },
	count: number,
	truncated: boolean,
	added: number,
	deleted: number,
	-- One of its files, asked for with `{ show_diff = path }`, until
	-- `{ show_diff = false }`.
	diff: GitDiff?,
}

export type Git = {
	available: boolean,
	reason: string?,
	repository: boolean,
	-- "HEAD" when detached.
	branch: string,
	-- Files with changes, staged, unstaged or untracked.
	changed: number,
	ahead: number,
	behind: number,
	root: string,
	detached: boolean,
	-- Nil before the first commit.
	head: { sha: string, short: string, subject: string, author: string, email: string, time: number }?,
	-- "origin/main", or nil without one.
	upstream: string?,
	-- Lines in the working tree against HEAD, tracked files only.
	added: number,
	deleted: number,
	-- At most 300, then `files_truncated`.
	files: { GitFile },
	files_truncated: boolean,
	worktrees: { GitWorktree },
	-- Recent local branches, newest first, at most 20.
	branches: { GitBranch },
	remote: GitRemote?,
	stashes: number,
	-- Once a mod sends `provider:git` `{ log = 200 }`: recent commits of every
	-- branch, tag and HEAD, children before parents.
	log: { GitCommit }?,
	-- The file asked for with `{ diff = path }`, until `{ diff = false }`.
	diff: GitDiff?,
	-- The commit asked for with `{ show = sha }`, until `{ show = false }`.
	commit: GitShown?,
}

-- A forge account; `avatar_path` is a cached image file once downloaded.
export type ForgePerson = {
	login: string,
	name: string?,
	bot: boolean?,
	avatar_url: string?,
	avatar_path: string?,
}

export type ForgeChecks = {
	total: number,
	passed: number,
	failed: number,
	pending: number,
	skipped: number,
}

-- A pull request (GitHub) or merge request (GitLab).
export type ForgePr = {
	number: number,
	title: string,
	-- "open", "closed" or "merged".
	state: string,
	draft: boolean,
	url: string,
	branch: string,
	base: string,
	author: ForgePerson?,
	-- Unix seconds.
	updated: number?,
	-- "approved", "changes_requested", "review_required" or "".
	review_decision: string,
	-- The logins asked for a review they have not given yet (on GitLab, every
	-- reviewer); teams are left out.
	reviewers: { string }?,
	-- "mergeable", "conflicting", "unknown" or "".
	mergeable: string,
	-- The forge's own merge state, lowercase ("clean", "blocked", ...).
	merge_state: string,
	checks: ForgeChecks,
	-- The badge: "draft", "waiting", "ready", "attention", "merged",
	-- "closed" or "held".
	tone: string,
	-- Lines added and removed; on GitLab only for `current_pr`.
	additions: number?,
	deletions: number?,
	-- Files changed; GitHub only.
	files: number?,
	-- `current_pr` only: each check by name, at most 50; `outcome` is
	-- "passed", "failed", "pending" or "skipped".
	check_list: { { name: string, outcome: string, url: string? } }?,
}

export type ForgeIssue = {
	number: number,
	title: string,
	url: string,
	author: ForgePerson?,
	updated: number?,
	labels: { { name: string, color: string? } },
	assignees: { string },
}

-- Where a forge's sign-in stands. The app draws it as it likes and
-- sends `provider:github` (or `provider:gitlab`) `{ sign_in = true }`,
-- `{ token = "..." }`, `{ use_cli = true }`, `{ cancel = true }` or
-- `{ sign_out = true }`, from a mod in the provider's `accounts`.
export type ForgeAuth = {
	-- "checking", "signed_out", "pending" (a device code is up),
	-- "verifying" or "signed_in".
	status: string,
	-- The host signed in to: the remote's, else github.com or gitlab.com.
	host: string,
	login: string?,
	-- "saved", "env" or "cli".
	source: string?,
	-- Whether a device sign-in is set up (the provider has a client id).
	device: boolean,
	-- Whether the CLI (gh, glab) is signed in and could be used.
	cli: boolean,
	-- While pending: the code to enter, where, the page with it filled
	-- in (GitLab), and when it expires (Unix seconds).
	code: string?,
	url: string?,
	complete_url: string?,
	expires: number?,
	-- What went wrong last, as the user's next step.
	error: string?,
}

-- `app.github` and `app.gitlab`. `auth` and `host` are always there; when
-- `available` is false the rest is not, only `reason`.
export type Forge = {
	available: boolean,
	reason: string?,
	host: string,
	-- Whether the checkout's remote belongs to this configured provider,
	-- including self-hosted GitLab, even before sign-in succeeds.
	matches_remote: boolean,
	auth: ForgeAuth,
	repo: { name_with_owner: string, url: string, default_branch: string? },
	viewer: ForgePerson?,
	-- The current branch's newest, open or not, or nil.
	current_pr: ForgePr?,
	-- The newest pull request of each branch the worktrees have out (the
	-- current one first, at most 20), by branch name.
	branches: { [string]: ForgePr }?,
	-- Open ones, most recently updated first, at most 30.
	prs: { ForgePr },
	issues: { ForgeIssue },
}

-- A coding-agent CLI running on this machine.
-- What the `agents` provider publishes, as `app.agents`; declared in
-- app/providers/agents/types.luau.
export type Agent = ProviderAgentsAgent
export type Agents = ProviderAgentsPublished

-- One entry of a folder, from the `files` provider.
export type FileEntry = {
	-- Relative parent folder of a search hit.
	parent: string?,
	-- File length in bytes when the provider could read it.
	size: number?,
	name: string,
	dir: boolean,
	-- Ignored by git: editors dim these.
	ignored: boolean,
}

export type Files = {
	-- One-based indices of expanded folders per directory, in display order.
	expanded: { [string]: { number } }?,
	-- Per-instance matches from a native provider, keyed by the owner sent with open.
	filters: { [string]: { query: string, rows: { FileEntry } } }?,
	-- Some entries were omitted to stay within provider limits.
	partial: boolean?,
	-- False only when the folder can't be read; then only `reason` comes
	-- with it. Outside any repository it lists home.
	available: boolean,
	reason: string?,
	-- The root folder's name (`~` for home), and its absolute path.
	root: string,
	path: string,
	-- Where a terminal starts: the project of the terminal last used,
	-- else the folder `moonframe` was started from, else `path`.
	cwd: string?,
	-- Entries of the root (key "") and of each open folder (its path from
	-- the root), folders first, each group sorted without regard to case.
	dirs: { [string]: { FileEntry } },
}

-- What this machine has for keeping terminals (the `herdr` provider).
-- The `docs` provider: the folder whose text files it reads and saves for
-- the mod that asks (`{ read = path }`, `{ write = path, text, version }`).
export type Docs = {
	available: boolean,
	reason: string?,
	root: string?,
}

-- One limit window of a service's plan (the `usage` provider). Shares are
-- 0 to 1; `pace` is where an even spend would have left the bar of what is
-- left (`usage-bar`'s `pace`), nil early in a window or without a reset.
export type UsageWindow = {
	title: string,
	kind: "session" | "daily" | "weekly" | "monthly" | "named",
	used: number,
	left: number,
	severity: "normal" | "warning" | "critical",
	-- "3% used 2h 53m", for a status bar.
	label: string,
	resets_at: number?,
	-- "4d 6h", "2h 53m", "47m".
	resets_in: string?,
	pace: number?,
	-- "11% in reserve · Lasts until reset".
	pace_note: string?,
}

export type UsageBalance = {
	label: string,
	amount: number,
	total: number?,
	-- An ISO 4217 code when `currency`, else the service's own unit name.
	unit: string,
	currency: boolean,
	-- "$12.30", "$5.00 of $20.00", "1,250 credits".
	text: string,
	-- amount / total, clamped to 0..1, when total > 0. The label says
	-- whether the amount is spent or remaining; this is not always credit left.
	fraction: number?,
}

export type UsageSection =
	{ kind: "limit", window: UsageWindow }
	| { kind: "facts", title: string, facts: { { label: string, value: string } } }
	| { kind: "shares", title: string, shares: { { label: string, share: number } } }

-- One service signed in on the host, or one `show_providers` asks for.
export type UsageProvider = {
	id: string,
	name: string,
	-- A bundled logo (`agent-claude`), nil when the app has none for it.
	icon: IconName?,
	dashboard: string?,
	status_page: string?,
	email: string?,
	plan: string?,
	-- Why the latest read failed; with `stale`, the numbers are older ones.
	error: string?,
	stale: boolean,
	-- The sign-in sits behind a macOS Keychain prompt: send `provider:usage`
	-- `{ allow = id }` when the user agrees, and macOS asks.
	access: ("needed" | "denied")?,
	-- The tightest window's share used, and how alarming it is.
	used: number?,
	severity: ("normal" | "warning" | "critical")?,
	windows: { UsageWindow },
	balances: { UsageBalance },
	sections: { UsageSection },
	-- OpenAI's spend per day.
	daily: { { day: string, amount: number } }?,
	-- Claude's other accounts, from cswap.
	accounts: { { name: string, email: string, disabled: boolean, stale: boolean, note: string?, windows: { UsageWindow } } }?,
}

-- Plan usage of the AI services signed in on `host` (the `usage` provider),
-- read every 10 minutes at most. `provider:usage` sleeps
-- in between, so `age` and `resets_in` are as old as its last wake: send it
-- "show" to bring them up to date. Any other message refreshes.
export type Usage = {
	available: boolean,
	-- "local", "ssh:<target>" or "wsl:<distro>".
	host: string?,
	busy: boolean,
	updated: number?,
	-- Whole minutes since `updated`.
	age: number?,
	-- Why the host itself could not be read.
	error: string?,
	-- The sheet's tabs, in a stable order.
	providers: { UsageProvider },
	-- Ids of those with numbers, closest to a limit first: a status bar's.
	headline: { string },
}

export type Herdr = {
	installed: boolean,
	version: string?,
	path: string?,
	tmux: boolean,
	-- herdr-core's installer is running.
	installing: boolean,
	-- Why the last install failed.
	error: string?,
	-- Installed during this run.
	fresh: boolean,
}

-- `app.acp`, from providers/acp: coding agents run for mods over the
-- Agent Client Protocol.
export type AcpAgent = {
	-- "claude", "codex", "copilot", "gemini" or "opencode".
	name: string,
	title: string,
	-- Its ACP command is installed.
	installed: boolean,
	-- Only `npx` can start it, downloading its adapter first.
	fetched: boolean,
}

export type AcpTool = {
	id: string,
	title: string,
	-- "read", "edit", "delete", "move", "search", "execute", "think", "fetch", "other"...
	kind: string,
	-- "pending", "in_progress", "completed" or "failed".
	status: string,
	-- How long it took, in milliseconds, once it ended.
	ms: number?,
}

export type AcpRun = {
	id: string,
	-- The mod that started it: the only one it obeys.
	owner: string,
	agent: string,
	agent_title: string,
	-- The user's words.
	text: string,
	-- The run it follows up (`thread` in its start): the first of a
	-- conversation.
	thread: string?,
	-- "starting", "running", "waiting" (a question for the user), "done",
	-- "failed", "cancelled" or "stopped" (the app quit while it ran).
	status: string,
	-- Unix seconds.
	started: number,
	finished: number?,
	error: string?,
	stop_reason: string?,
	-- The agent's latest message: its answer once it is done.
	message: string?,
	-- The latest tool calls (at most 12), newest last, of `tool_count`.
	tools: { AcpTool },
	tool_count: number,
	plan: { { content: string, status: string } },
	-- A permission question waiting on the user; answer with
	-- `{ answer = id, option = option.id }` (or `option = false`).
	-- `input` is what the tool will be given, as JSON, when the agent says.
	question: { title: string, input: string?, options: { { id: string, name: string, kind: string } } }?,
	-- It left the app's folders different; undo it with `{ undo = id }`.
	changed: boolean,
	-- The app was taken back to before it: by the user, or because the
	-- change broke it (`warning` says so).
	undone: boolean,
	-- What the user should know beyond the agent's answer.
	warning: string?,
	-- The app is being checked after a run on it (`app = true`).
	checking: boolean?,
	-- Milliseconds from its start: when the agent started, shook hands,
	-- opened its session, first spoke, ended its turn, and how long the
	-- app's check took after it (and before it, `baseline`). `warm` when it
	-- took an agent started ahead (`{ warm = true }`).
	timing: AcpTiming?,
}

export type AcpTiming = {
	spawned: number?,
	initialized: number?,
	session: number?,
	first_token: number?,
	ended: number?,
	check: number?,
	baseline: number?,
	warm: boolean,
}

-- The app as the window says an agent changes it.
export type AcpTarget = {
	title: string,
	-- Its own folder, the one agents write in (the user's folder over it,
	-- when it is no one's source: `overlay`), and the folder they work in.
	app: string,
	writable: string,
	workdir: string,
	overlay: boolean,
	-- The shell command that checks it headlessly, in about a second.
	check: string,
	-- The folders the window runs on, lowest first: `toolbox`, `package`,
	-- `app`, `user`.
	layers: { { role: string, path: string } },
}

export type Acp = {
	available: boolean,
	agents: { AcpAgent },
	-- The agent a start without `agent` gets.
	agent: string,
	-- The folder agents work in.
	workdir: string,
	-- The app folder they change, from `workdir` (`app`, `examples/ledger`),
	-- when it is inside it, and the whole path.
	app: string?,
	writable: string?,
	-- What each mod's runs do without asking (`[settings] allow`), by mod:
	-- "ask", "read", "app", "within" or "all".
	allow: { [string]: string },
	-- The app as the window says an agent changes it.
	target: AcpTarget?,
	-- This app's process: an agent screenshots the window with it.
	pid: number,
	running: number,
	-- Newest first, at most 30.
	runs: { AcpRun },
}

-- A model an engine or a voice runs on this computer; `size` in bytes.
export type SpeechModel = {
	state: "missing" | "downloading" | "ready" | "failed",
	percent: number,
	size: number,
	error: string?,
}

-- A language of an engine that hears one at a time. Those with one `pack`
-- share a model: `ready` once it is there, `size` in bytes, and `model` while
-- it downloads or once that failed.
export type SpeechLanguage = { id: string, name: string, pack: string, ready: boolean, size: number, model: SpeechModel? }

-- `app.speech`, from providers/speech: dictation, for `use "dictation"`.
export type SpeechEngine = {
	name: string,
	title: string,
	kind: "apple" | "command" | "host" | "parakeet" | "remote" | "sherpa" | "tinyasr",
	-- Whether the user's voice leaves this machine.
	remote: boolean,
	ready: boolean,
	-- What the user can do about it, when it is not ready.
	reason: string?,
	-- The model it runs here, which `download` fetches and `remove` deletes.
	model: SpeechModel?,
	-- For an engine that hears one language at a time: the one it hears, and
	-- those it could.
	language: string?,
	languages: { SpeechLanguage }?,
}

export type Speech = {
	-- Some engine in `prefer` is ready; `reason` says why not otherwise.
	available: boolean,
	reason: string?,
	-- The engine a start without `engine` gets.
	engine: string?,
	engines: { SpeechEngine },
	state: "idle" | "recording" | "transcribing",
	-- The mod listening. What it hears goes only to that mod.
	owner: string?,
	-- How loud it is, from 0 to 1, and how long it has listened.
	level: number,
	seconds: number,
	-- Why the last `download` or `remove` of a model could not be done.
	problem: string?,
}

-- `app.voice`, from the Voice plugin's providers/voice: a spoken conversation
-- with a chat. What was said is never here: only its chat hears it.
export type VoiceChoice = {
	name: string,
	title: string,
	kind: string,
	-- Whether what is said or read leaves this machine.
	remote: boolean,
	ready: boolean,
	-- What the user can do about it, when it is not ready.
	reason: string?,
	-- The model it runs here, which `download` fetches and `remove` deletes.
	model: SpeechModel?,
	-- For an engine that hears one language at a time: the one it hears, and
	-- those it could.
	language: string?,
	languages: { SpeechLanguage }?,
}

export type Voice = {
	-- The engines and voices were looked at once.
	looked: boolean,
	-- The user picked what hears and what reads.
	chosen: boolean,
	state: "off" | "starting" | "listening" | "hearing" | "transcribing" | "speaking" | "muted",
	muted: boolean,
	-- A press is collecting one text message, including while it finishes.
	held: boolean,
	-- The user is done, and what they said last is being written down.
	finishing: boolean,
	-- The microphone gave no sound at all: refused, or switched off.
	silent: boolean,
	-- What was said last had no words in it.
	missed: boolean,
	-- How loud whoever talks is, from 0 to 1, in eighths.
	level: number,
	-- The mod talking, while it is on.
	owner: string?,
	-- The main window that mod is in: its `app.window.id`.
	window: number?,
	error: string?,
	-- What can hear and what can read, each with its voices.
	engines: { VoiceChoice },
	voices: { VoiceChoice & { voices: { { id: string, name: string } } } },
	-- Those picked, by name; `voice` is one of the reader's, and `language`
	-- what answers are written and read in.
	listen: string,
	speak: string,
	voice: string?,
	language: string,
	languages: { { id: string, name: string } },
	speed: number,
	-- Seconds of quiet that end what was said.
	pause: number,
	-- Listens while it reads.
	interrupt: boolean,
	-- The speech servers the user added, with the models of each that hear and
	-- read; whether one is being looked for, and why the last look failed.
	servers: { { address: string, hears: { string }, reads: { string } } },
	finding: boolean,
	server_error: string?,
	-- A voice is being tried.
	sampling: boolean,
}

-- A native provider's answer to an action a mod asked for, arriving in that
-- mod's `update`: `reply` is the `id` the mod sent, else the action's name.
export type Reply = {
	reply: any,
	action: string,
	ok: boolean,
	-- What happened, when it worked; why not, when it did not.
	message: string?,
	error: string?,
}

-- `ui.mount { "explorer", id = "files-2", props = { ... } }`.
export type MountProps = {
	mod: string?,
	id: string?,
	props: any,
	[number]: string,
}

-- Modifier keys currently held in the active window, in `app.modifiers`.
export type Modifiers = {
	shift: boolean,
	alt: boolean,
	ctrl: boolean,
	cmd: boolean,
	secondary: boolean,
}

-- What draws this build; `swiftui` is what MoonSwift reports.
export type Renderer = "gpui" | "rune" | "swiftui"

-- A root declaration describes a handler installed and authorized by the host.
export type DesktopCommand = {
	id: string,
	title_key: string,
	scope: "app" | "document",
	accepts: { kind: string, representation: string },
	effect: "preview",
}

export type DesktopComponentSize = {
	min_width: number,
	min_height: number,
	default_width: number,
	default_height: number,
	max_width: number?,
	max_height: number?,
}

export type DesktopStateSchema = {
	name: string,
	version: number,
	fields: { string },
}

export type DesktopComponent = {
	id: string,
	version: number,
	title_key: string,
	size: DesktopComponentSize,
	state_schema: DesktopStateSchema,
	commands: { "pause" | "resume" | "seek" | "stop" },
}

-- The ticket identifies a selection in the host's current projection.
export type DesktopMsg =
	{ method: "choose", request: string, ticket: string, command: string }
	| { method: "cancel", request: string, op: string }
	| { method: "mount", component: string, op: string, target: string?, read_only: boolean? }
	| { method: "unmount", mount: string }
	| { method: "visibility", mount: string, visible: boolean }
	| { method: "control", mount: string, command: "pause" | "resume" | "stop" }
	| { method: "control", mount: string, command: "seek", frame: number }

-- Private operation progress arrives in update as { desktop = ... }.
export type DesktopProgress = {
	request: string,
	op: string,
	seq: string,
	state: "accepted" | "running" | "completed" | "failed" | "cancelled" | "unknown",
	code: string?,
}

-- Private connected transport projection arrives as { desktop = { transport = ... } }.
export type DesktopTransport = {
	mount: string?,
	op: string,
	seq: string,
	version: number,
	state: "idle" | "playing" | "paused" | "completed" | "cancelled" | "failed" | "unknown" | "unavailable",
	position: number,
	duration: number,
	sample_rate: number,
	commands: { [string]: boolean },
	code: string?,
}

-- What every `view` gets as `app`.
export type App = {
	desktop: { available: boolean, features: { [string]: boolean } },
	dark: boolean,
	-- Absent where nothing draws, as in `--check`.
	renderer: Renderer?,
	-- Boolean preferences declared by the app and set with the config command.
	config: { [string]: boolean }?,
	-- The app's name, as its menu bar shows it ("Moonframe", or the
	-- title of the app running as a profile or of the host app). Absent
	-- where nothing draws, as in `--check`.
	title: string?,
	appearance: Appearance,
	window: WindowState,
	-- Modifier keys currently held in the active window (shift, alt, ctrl,
	-- cmd, secondary). Only views that read `app.modifiers` redraw on change.
	modifiers: Modifiers,
	-- The page zoom of every window, 0.8 to 2 (1 is 100%), kept across
	-- launches; set with `{ to = "app:zoom", msg = { scale = 1.25 } }`.
	zoom: number,
	-- Every screen, the primary one first.
	displays: { DisplayInfo }?,
	-- Each process or socket provider that has had something to report.
	links: { [string]: ProviderLink }?,
	-- Each provider that has started since the app did, by name.
	providers: { [string]: ProviderRun }?,
	-- Nil until a mod first asks `app:awake`.
	awake: AwakeState?,
	-- Nil in a build that cannot record its window.
	recording: RecordingState?,
	-- Nil with nothing to offer or tell. The shell answers it, or draws it in place
	-- of the app's pill, with `app:update`.
	update: AppUpdate?,
	-- While the app asks the user for the agent of the chat that writes
	-- `window` ("window-3"). A shell that shows that chat gives the card its
	-- place there with `use "app-question"`; where none does, or not all of
	-- it shows, the card goes over the window. The app draws it, and only the
	-- user can answer it.
	question: { window: string, height: number }?,
	-- Whether the user lets the app post notifications (`app:notify`);
	-- nil until the system says, read again as a window comes forward.
	notifications: NotificationPermission?,
	-- Nil unless the last run panicked.
	crash: CrashReport?,
	-- How each system-wide shortcut mods claimed (`app:hotkey`) stands, by
	-- its keys; nil until a mod first claims one. "taken" when another app
	-- holds them for itself alone, "unsupported" on a Wayland desktop,
	-- "asked" for the moment Windows or X11 takes to answer.
	hotkeys: { [string]: "claimed" | "taken" | "unsupported" | "asked" }?,
	-- Cargo feature names mapped to whether this host compiled them in.
	capabilities: { [string]: boolean },
	-- Components available to the shell from the app's trusted packages.
	bundled_components: { [string]: boolean },
	mods: { string },
	regions: { [string]: { string } },
	-- Nil until each provider first publishes.
	git: Git?,
	github: Forge?,
	gitlab: Forge?,
	files: Files?,
	docs: Docs?,
	herdr: Herdr?,
	acp: Acp?,
	speech: Speech?,
	voice: Voice?,
	usage: Usage?,
	-- What tab bars can open: each component and mod with a `tab` entry.
	kinds: { TabKind },
	-- Sanitized `tab.props` of confined `received:*` mods, outside `app.kinds`.
	received: { [string]: any }?,
	-- The stylesheet's `looks`: which look each kind of component takes.
	looks: { [string]: string },
	-- Each provider with a types.luau beside its provider.toml (`system`,
	-- `agents`, ...), nil until it first publishes.
	-- generated: provider fields (just provider-types) start
	about: ProviderAboutPublished?,
	agents: ProviderAgentsPublished?,
	audio: ProviderAudioPublished?,
	clock: ProviderClockPublished?,
	diagrams: ProviderDiagramsPublished?,
	events: ProviderEventsPublished?,
	feeds: ProviderFeedsPublished?,
	jobs: ProviderJobsPublished?,
	shared: ProviderSharedPublished?,
	system: ProviderSystemPublished?,
	t3: ProviderT3Published?,
	words: ProviderWordsPublished?,
	-- generated: provider fields end
	-- What any other provider publishes, as `app.<name>`.
	[string]: any,
}

-- What `{ to = "app:notify", msg = ... }` posts. A click on it brings the
-- window forward and sends the posting mod, if it subscribes to
-- `app/notification`, `{ topic = "app/notification", value = NotificationClick }`.
-- `{ ask = true }` instead posts nothing and asks the user to allow
-- notifications now (once; the first one posted asks otherwise), with
-- `app.notifications` saying the answer.
export type NotifyMsg = {
	-- At most 256 bytes.
	title: string,
	-- At most 2048 bytes.
	body: string?,
	-- 1 to 128 of a-z A-Z 0-9 - _ . : /, handed back on a click.
	id: string?,
	-- Takes the place of the ones this mod posted with the same `id`
	-- (this run or an earlier one) rather than adding to them. Needs `id`.
	replace: boolean?,
} | { ask: true }

-- Whether the user lets the app post notifications, in
-- `app.notifications`: "in-window" where the system shows none (Linux,
-- Windows, a bare binary) and a toast shows them; "denied" where the user
-- turned them off, toasts showing them too; "undecided" until the user is
-- asked.
export type NotificationPermission = "allowed" | "denied" | "undecided" | "in-window"

export type NotificationClick = {
	id: string?,
	clicked: boolean,
}

-- A link to one of the app's URL schemes (`schemes` in its moonframe.toml),
-- opened in a browser or another app: a module that subscribes to `app/url`
-- hears `{ topic = "app/url", value = AppUrl }`. Anyone can open one: treat
-- what it carries as untrusted.
export type AppUrl = {
	-- The whole link, as opened.
	url: string,
	-- Lowercase, one the app claims.
	scheme: string,
	-- `notes://host/path` has one; `notes:/path` has none.
	host: string?,
	path: string,
	-- Each parameter decoded, the first of a name.
	query: { [string]: string },
	fragment: string?,
}

-- What `{ to = "app:pick", msg = ... }` opens: the system's panel to open
-- files, pick folders, or name a file to save. The answer comes back to
-- the mod as `reply` with `paths` (a list; `path` for a save) or
-- `cancelled = true` added. What the user picks may show in that mod's
-- `ui.image` (and its components').
export type PickMsg = {
	kind: ("open" | "folder" | "save")?,
	reply: Data,
	multiple: boolean?,
	-- The panel's button or title, such as "Open scan".
	prompt: string?,
	-- Extensions files to open must have, such as { "tif", "png" }.
	types: { string }?,
	-- A save panel's suggested name and starting folder.
	name: string?,
	folder: string?,
}

-- What `{ to = "app:selection", msg = ... }` asks (macOS): what the app in
-- front has selected, read as a person copies it (⌘C, the pasteboard put
-- back as it was) or else through Accessibility. The mod hears `reply` back
-- with `app` (`name`, `bundle`, `pid`), `title` (its window's), `url` (a
-- browser's page or a document's file), `text`, `html`, `rtf` and `via`
-- (`"copy"` or `"accessibility"`; none when nothing was selected), or with
-- `error`. Needs the Accessibility permission (`app:accessibility`).
export type SelectionMsg = {
	reply: Data,
}

-- What `{ to = "app:accessibility", msg = ... }` asks: whether this app may
-- read other apps (macOS's Accessibility permission), the system's prompt
-- shown first with `prompt = true`. The mod hears `reply` back with
-- `trusted`.
export type AccessibilityMsg = {
	prompt: boolean?,
	reply: Data,
}

-- What `{ to = "app:capture", msg = ... }` asks: the area of the screen the
-- user picks with the system's crosshair (macOS), kept as a PNG in the image
-- cache, and with `text` the words read in it on this machine. The mod hears
-- `reply` back with `path`, `width`, `height` and `text`, with `cancelled =
-- true` (Escape), or with `error`.
export type CaptureMsg = {
	text: boolean?,
	reply: Data,
}

-- What `{ to = "app:pick-block", msg = ... }` asks: the user picks one block
-- of the main window, whole. The pointer frames the `ui.text` or top-level
-- `ui.markdown` block under it; ↓ and ↑ step through the parts inside a
-- markdown block (a list's items, a table's cells, a quote's blocks),
-- highlighted; Enter or a click takes it, Escape leaves. The mod hears
-- `reply` back with `picked = true`, `kind` ("text", or "paragraph",
-- "heading", "list", "list-item", "quote", "table", "table-cell", "code",
-- "definition", "math", "html", "break", "block"), `level` (a heading's),
-- `text` (as shown), `markdown` (a markdown block's source) and `mod`; or
-- with `picked = false`.
export type PickBlockMsg = {
	reply: Data,
}

-- What `{ to = "app:allow-files", msg = ... }` hands over: files and
-- folders the user picked (`app:pick`) or dropped for this mod, which a
-- provider with the `files` capability may then read until the app quits,
-- when this mod is one its `[files] grants` names. Any other path is
-- refused. With `reply`, the mod hears it back with `paths` (as kept) or
-- `error`. Needs the `files` feature.
export type AllowFilesMsg = {
	provider: string,
	paths: { string },
	reply: Data?,
}

-- What `{ to = "app:allow-http", msg = ... }` grants: a provider with the
-- `http` capability may reach `host` (a name, or an http(s) address whose
-- host is taken), when this mod is one its `[http] grants` names; kept for
-- that provider across launches; `allow = false` takes it back. With `reply`, the mod hears it
-- back with `host` (as kept) or `error`. An entry's provider takes grants
-- only from mods of its namespace. Needs the `http` feature.
export type AllowHttpMsg = {
	provider: string,
	host: string,
	allow: boolean?,
	reply: Data?,
}

-- What `{ to = "app:zoom", msg = ... }` sets: the page zoom of every
-- window, 0.8 to 2 (1 is 100%), kept across launches and read back as
-- `app.zoom`. Text, controls and every length a mod gives grow with it;
-- what the app tells mods about sizes (`measure`, list scrolling, pointer
-- moves, pane sizes, `app.window`'s size) stays in the mod's own pixels.
export type ZoomMsg = {
	scale: number,
}

-- What `{ to = "app:grow", msg = ... }` makes room for: the window becomes
-- at least this wide and high, in points and within its screen, and never
-- smaller than it is, easing there. On macOS it grows around its center,
-- moved as far as it takes to stay on its screen. `"back"` gives the room back once
-- what needed it is gone: the window eases to its size before the grows
-- that made it larger, unless the user has resized it since.
export type GrowMsg = {
	width: number,
	height: number,
} | "back"

-- What `{ to = "app:web-window", msg = ... }` opens: an https address in a
-- window of its own sharing the app's browsers' sign-ins (macOS; elsewhere
-- the system's browser).
export type WebWindowMsg = { open: string }

-- What `{ to = "app:privacy", msg = ... }` asks: whether the app is allowed
-- what a pane of System Settings' Privacy & Security guards (`reply` comes
-- back with `allowed` and `check`), read without asking unless `prompt`;
-- or System Settings opened at that pane (macOS).
export type PrivacyPane = "accessibility" | "screen-recording"
export type PrivacyMsg =
	{ check: PrivacyPane, prompt: boolean?, reply: Data }
	| { open: PrivacyPane }

-- What `{ to = "app:variants", msg = ... }` opens: one version of the app
-- from a variants folder `moonframe variants` drew, live in a window of
-- its own that keeps nothing, once the user says yes in a system dialog.
-- Developer Mode only, and only from the Variants tab's own mod for the
-- folder it shows.
export type VariantsMsg = {
	try: string,
	variant: string,
}

-- What `{ to = "app:share", msg = ... }` offers to the system's share menu
-- (macOS), at the pointer. Files must be the app's (its folders, the image
-- cache `~/.cache/<app>/images` or the share cache `~/.cache/<app>/share`)
-- or picked by the user for the mod. With `reply`, the mod hears it
-- back with `service` (the name of the one picked) or `cancelled = true`.
export type ShareMsg = {
	-- A web address: https:// or http://.
	url: string?,
	-- At most 4096 bytes, beside the rest.
	text: string?,
	-- At most 20, named as `ui.image` names pictures.
	files: { string }?,
	reply: Data?,
}

-- What `{ to = "app:status-item", msg = ... }` shows: the mod's item in the
-- menu bar (macOS), changed when asked again; `false` takes it away, and
-- `{ popup = { StatusLine } }` drops a menu down from it at once.
export type StatusItemMsg = {
	-- A system symbol's name (SF Symbols), such as "tray.and.arrow.down".
	symbol: string?,
	-- Or an image file, found as `app:icon` finds one.
	image: string?,
	-- Drawn in the menu bar's colour (default true).
	template: boolean?,
	-- At most 64 bytes beside the icon, or alone.
	title: string?,
	tooltip: string?,
	items: { StatusLine }?,
	-- Sent when files or text are dragged onto the icon, with `files` (at
	-- most 20 paths) or `text` and `html` added.
	drop: Data,
}

-- A line of a menu bar item's menu: "-", or an item whose click sends `msg`
-- to the mod (or `to`). Without `msg` it is a heading. `shortcut` only shows.
export type StatusLine = "-" | {
	label: string,
	msg: Data?,
	to: string?,
	enabled: boolean?,
	checked: boolean?,
	shortcut: string?,
}

-- What `{ to = "app:hotkey", msg = ... }` claims: `keys` system-wide, each
-- press sending `msg` to the mod (or `to`) whichever app is in front; or,
-- with `release = true`, gives them back. `keys` has two modifiers, not
-- both shift ("ctrl-alt-l"), or is a function key.
export type HotkeyMsg = {
	keys: string,
	msg: Data?,
	to: string?,
	release: boolean?,
}

-- What `{ to = "app:corner", msg = ... }` claims (macOS): a screen corner
-- that opens the mod `window` there when the pointer rests in it a moment or
-- a drag (a file, some text) reaches it. `at` is "top-left", "top-right",
-- "bottom-left", "bottom-right" or "auto" (the first Hot Corners and other
-- mods leave free). `{ release = true }` gives it back.
export type CornerMsg = {
	at: ("top-left" | "top-right" | "bottom-left" | "bottom-right" | "auto")?,
	window: string?,
	release: boolean?,
}

-- What `{ to = "app:pdf", msg = ... }` makes: a page as a PDF file (macOS).
-- One of `html`, `html_file` and `url`. With `reply`, the mod hears it back
-- with `path` (the file written) or `error`.
export type PdfMsg = {
	-- The page's text: no script, nothing from the network but `data:`.
	html: string?,
	-- An `.html` file under the app's cache or state folders, shown as `html`.
	html_file: string?,
	-- An https:// page on the internet, in a session of its own, never
	-- this machine or its network (macOS 14 or later).
	url: string?,
	-- Where: relative to the app's cache folder, or under its cache or state.
	pdf: string,
	-- The system's paper unless given. "css": the page's own `@page { size }`
	-- (and its margins), else the system's paper, as a browser that prefers
	-- the CSS page size prints it.
	paper: ("a4" | "letter" | "css")?,
	reply: Data?,
}

-- What `{ to = "app:page", msg = ... }` does in the page of the mod's own
-- `ui.browser` `browser` (its `id`), for an agent (macOS so far). The browser
-- needs a `profile` and an HTTP or HTTPS address. Use the plain browser id in its own
-- module. Reloads and permission loss discard pending results.
-- "go": to `url`, an http or https address, even the one it shows; "back": to
--   the page before. `navigate` says when it loaded;
-- "read": up to 32 KiB of `text` with omissions marked, plus `title` and `url`.
--   Each element has a name such as `s1e2`, good until the page changes
--   or is read again;
-- "click", "fill" (`text`) and "press" (`key`), each on an `element` by that
--   name: heard back with where it was, `at` `{ x, y, width, height }`;
-- "scroll" by `x` and `y`: heard back with where the page is then;
-- "picture": what shows, a PNG, as `picture`, a path `ui.image` shows and
--   `app:answer` takes. A mod keeps its newest 50, for a day;
-- "pause": while `paused` every other act is refused, and what was asked
--   before is not heard. A dispatched action may still happen. Read again
--   after resuming and check before retrying. For the user's own button.
-- With `reply`, the mod hears it back with those, or `error`. What a page
-- says is its own: give it to an agent as data. Only of a plugin the user gave
-- `pages.control`, or of a mod the app ships.
export type PageMsg = {
	browser: string,
	act: "go" | "back" | "read" | "click" | "fill" | "press" | "scroll" | "picture" | "pause",
	url: string?,
	element: string?,
	text: string?,
	key: ("enter" | "escape" | "up" | "down" | "left" | "right")?,
	x: number?,
	y: number?,
	paused: boolean?,
	reply: Data?,
}

-- What `{ to = "app:text", msg = ... }` asks: the text `mod` (or the mods
-- of `region`) draws, rows across and columns down, with what it mounts
-- and without fields, hidden panes or closed popovers; and the text the
-- user last selected in a document, kept after a click into a field clears
-- it. The mod hears `reply` back with `text` and `selection` (`{ text, mod }`,
-- the mod that drew it) added, each cut to `max` characters (64,000).
export type TextMsg = {
	mod: string?,
	region: string?,
	max: number?,
	reply: Data,
}

-- What `{ to = "app:window-state", msg = ... }` asks, from the shell alone:
-- what the mod `mod` and what it draws keep, to send with a copy of it. Its
-- mounted copy `id` counts as last saved when it is not drawn. The shell
-- hears `reply` back with `state` added, when there is any, and with
-- `sketch = true` a small picture of the window: its boxes, icons and colors
-- as data, with no word of its text.
export type WindowStateMsg = {
	mod: string,
	id: string?,
	sketch: boolean?,
	reply: Data,
}

-- What `{ to = "app:window-restore", msg = ... }` asks, from the shell alone:
-- the mounted copy `id` of the mod `mod` starts again from `state`, as
-- `app:window-state` answered it, or as new without one.
export type WindowRestoreMsg = {
	mod: string,
	id: string,
	state: Data,
}

-- What `{ to = "app:suggest", msg = ... }` puts in the box of the chat the
-- user is in, for them to send: `text`, up to 500 characters on 8 lines. Only
-- a mod of an installed package the user gave `chats.suggest` may (its
-- moonframe.toml asks for it); the app's shell hears `{ text, by }` on
-- `app/suggested`, `by` being the package's name. `reply` comes back with
-- `ok`, and `error` when it was refused.
export type SuggestMsg = {
	text: string,
	reply: Data?,
}

-- What `{ to = "app:show", msg = ... }` shows: where a mod of an installed
-- package is, `mod` or the sender, by its `region`, with a note that says
-- `text` (one line, up to 160 characters). Only in the `update` set off by the
-- topic `app/turned-on`, which a package's mods hear as the user turns it on,
-- or by the user's own click in the mod, or Enter in its field. The app's
-- shell hears `{ mod, region, title, text?, turned_on, by }` on `app/show` and
-- goes there. `reply` comes back as `SuggestMsg`'s.
export type ShowMsg = {
	text: string?,
	mod: string?,
	reply: Data?,
}

-- What `{ to = "app:stop", msg = ... }` says as the user goes to another of
-- the mod's screens, for an app's back and forward buttons: its `title` (one
-- line), an `icon`, and in `data` what the mod needs to show it again, 4 KB at
-- most. As they come back, the mod that sent it hears the topic `app/return`
-- with `{ data }`, and no other does. The app's shell hears
-- `{ mod, from, title, icon?, data?, acted }` on `app/stop` and keeps it:
-- `acted` says that the user did something in the mod. It answers with
-- `"app:return"`, `{ to = from, data }`, which only the shell may send.
export type StopMsg = {
	title: string,
	icon: IconName?,
	data: Data?,
}

-- What `{ to = "app:go", msg = ... }` asks of the app's shell, which hears it
-- on `app/go`: the stop before (`by = -1`), the one after (`by = 1`), or the
-- one numbered `n`. Only a mod with `region = "header-start"` may, and one of
-- an installed package only as the user gave it `trail.show`.
export type GoMsg = {
	by: number?,
	n: number?,
}

-- What `{ to = "app:answer", msg = ... }` tells the agent that called a tool
-- of the mod's (`agents.tools`): `call` is the message's, with the answer in
-- `text` (up to 32 KB), or why there is none in `error`. Beside `text`,
-- `picture` takes the path of an unchanged `app:page` capture for this mod
-- from the current window session since its last reload (up to 8 MiB).
export type AnswerMsg = {
	call: string,
	text: string?,
	picture: string?,
	error: string?,
}

-- What `{ to = "app:brief", msg = ... }` tells the agent of every new chat
-- before the user's first message, until it is sent again: up to 4000
-- characters; no `text` takes it back. With `window = true`, it is given only
-- to chats that have a window beside them (not worktree or quiet chats). The
-- app forgets it as it closes, so send it from `init`. Only of a plugin the
-- user gave `chats.brief`, or of a mod the app ships.
export type BriefMsg = {
	text: string?,
	window: boolean?,
}

-- What `{ to = "app:start-chat", msg = ... }` starts: a new chat whose first
-- message is `text`, within the limits of `SuggestMsg`. Only a mod of an
-- installed package the user gave `chats.start` may, in the `update` their
-- own click in it, or Enter in its field, set off, once for each; the app's shell hears
-- `{ text, by }` on `app/start-chat`. `reply` comes back as `SuggestMsg`'s.
export type StartChatMsg = {
	text: string,
	reply: Data?,
}

-- What `{ to = "app:keep-chat", msg = ... }` says: that the chat `chat` is
-- not to be deleted for its age, or, with `on = false`, may be again. Only a
-- mod of an installed package the user gave `chats.keep` may; the app's shell
-- hears `{ chat, on, by }` on `app/keep-chat`, and on `app/keepers` the names
-- of the packages that may, as it loads and as they change.
export type KeepChatMsg = {
	chat: string,
	on: boolean,
	reply: Data?,
}

-- What `{ to = "app:poke-chat", msg = ... }` says to the agent of the chat
-- `chat`, which goes to work on it: `text`, within the limits of `SuggestMsg`,
-- marked as a plugin's and not the user's. Only a mod of an installed package
-- the user gave `chats.poke` may; the app's shell hears `{ chat, text, by, key? }`
-- on `app/poke-chat`. `reply` comes back as `SuggestMsg`'s; in Simple, whether
-- the chat was woken is on `shell/poked`, `{ chat, by, key?, ok, error?, n }`.
export type PokeChatMsg = {
	chat: string,
	text: string,
	key: string?,
	reply: Data?,
}

-- What the app's shell alone hears on the topic `app/broken`: a list of these,
-- each time what is broken of the mods it draws changes, and `{}` once all
-- draws again. `error` may quote what the window holds.
export type BrokenPart = {
	mod: string,
	-- The mounted copy (`shown` of `window-5#shown`), and the part of it that
	-- broke (`window-5#shown/list#a`).
	copy: string,
	key: string,
	error: string,
	phase: "load" | "update" | "view",
	-- What the copy is drawn with, and the message its `update` failed on.
	props: Data?,
	msg: Data?,
	-- How often it was loaded: a changed file that fails alike is news.
	loads: number,
}
-- What `{ to = "app:edit", msg = ... }` does to the sending mod's input
-- with `id = field`, around its selection, keeping undo and focus; the
-- field then sends its `change`. `wrap` puts `{ before, after }` around the
-- selection (taking them off when already there), `lines` starts each
-- selected line with a prefix (taking it off when all have it), `insert`
-- replaces the selection and the `back` bytes before it: an `@name`
-- completed, an emoji. A toolbar button can send it directly with
-- `to = "app:edit"`.
export type EditMsg = {
	field: string,
	wrap: { string }?,
	lines: string?,
	insert: string?,
	back: number?,
	-- For completions: apply only at this empty selection with this exact
	-- preceding text. Give both; `back` is the byte length of `expect`.
	at: number?,
	expect: string?,
}

-- What `{ to = "app:window", msg = ... }` asks: a mod's name opens that
-- mod in a window of its own (or raises it), as a control's `window` does;
-- `{ open = "<mod>", send = <msg> }` first delivers `send` to its `update`,
-- so it opens on a page; `size` opens it at that size over its `window`
-- key's, and grows it to that size if it is open (never shrinking it);
-- `{ close = "<mod>" }` closes it. `closed` is what the asking mod hears,
-- once, when that window closes (its close button or `close`); asked
-- again, what it asked last. The update that hears it opens no window. Any mod may ask for any mod's window; never
-- the shell's.
--
-- `{ open = "/abs/folder", state = "scratch" }` opens the mod in that folder
-- (outside the app's, read only) in a window of its own as
-- `scratch:<folder name>`: nothing it keeps is saved, and no provider the
-- folder ships runs. `title` marks the window;
-- `closed` is what the asking mod hears as it closes.
--
-- `{ open = "<mod>", panel = true }` opens it as a panel: just below the
-- pointer and kept on its screen, over every Space and full-screen app,
-- taking the keyboard without bringing the app forward, and closed once
-- another window takes the keyboard (a capture card a shortcut brings up).
-- `desktop = true`, or the corner it opens at ("bottom-right" when true),
-- makes it part of the desktop: under every window, on every Space, with no
-- title bar, shadow or background, so that only what it draws is seen, and
-- clicks beside that reach the desktop (macOS). Only as it opens: a window
-- already open elsewhere is raised where it is.
-- `on_top = true` keeps it above every other app's windows, and
-- `private = true` leaves it out of screen captures and sharing (macOS).
--
-- `{ open = "<mod>", id = "<id>", props? }` opens a copy of the mod in a
-- window of its own: the one `ui.mount { "<mod>", id = "<id>" }` draws, so
-- what a view mounted moves there as it is, and back once the view mounts
-- it again and `{ close = "<mod>", id = "<id>" }` closes the window. It
-- opens beside the main window and closes with it, `closed` unheard then;
-- `focus = false` leaves the keyboard where it is: asked again, it comes
-- forward and the window that had the keyboard keeps it. At most 12 at once, and
-- none on Rune: one refused sends `closed` at once, with `refused` saying
-- why.
--
-- `{ open = "settings/connections" }`, and nothing else with it, opens the
-- app's Settings on what it is connected to, in a build with `connections`.
export type WindowMsg =
	string
	| {
		open: string,
		send: Data?,
		size: { width: number, height: number }?,
		panel: boolean?,
		desktop: (boolean | "top-left" | "top-right" | "bottom-left" | "bottom-right")?,
		on_top: boolean?,
		private: boolean?,
		closed: Data?,
	}
	| {
		open: string,
		state: "scratch",
		title: string?,
		closed: Data?,
		send: Data?,
		size: { width: number, height: number }?,
	}
	| {
		open: string,
		id: string,
		props: Data?,
		title: string?,
		size: { width: number, height: number }?,
		focus: boolean?,
		closed: Data?,
	}
	| { close: string, id: string? }

-- What `{ to = "app:launcher", msg = ... }` asks, from the shell alone: the
-- mod `install` as an app of its own in the system's list of apps (Linux and
-- macOS), called `name` (one line, up to 60 characters), with an `icon` in
-- white on a tile of `color` (`"#rrggbb"`), or a `picture` the user picked.
-- Opening it shows the copy `ui.mount { "<mod>", id = ..., props = ... }` of
-- the shell draws, in a window that needs no main window and stays when that
-- closes; it opens at `size`. The app needs `schemes` in its moonframe.toml,
-- as a launcher opens the link `<scheme>://window/<mod>`: one for a mod with
-- no launcher reaches `app/url`, as any other link. Asked again, it changes
-- the one there. `reply` comes back with `ok`, and `error` when it did not
-- work; for `list`, with `list`: `{ mod, name, icon?, color? }` each.
export type LauncherMsg =
	{
		install: string,
		id: string,
		name: string,
		icon: string?,
		color: string?,
		picture: string?,
		props: Data?,
		size: { width: number, height: number }?,
		reply: Data?,
	}
	| { remove: string, reply: Data? }
	| { list: true, reply: Data? }

-- What the Developer tools (mods/devtools, and only it) ask with
-- `{ to = "app:devtools", msg = ... }`: where they show; a Luau file of the
-- app's folders to read (answered with `text`) or save (with `ok`, or
-- `error`); a mod's state (with `state`, `problem`); or another element of
-- the selection's trail to select. Answers come back as `reply` with fields
-- added; picks arrive on `app/selection`, the place on `app/devtools`.
export type DevtoolsMsg =
	{ place: "dock" | "window" | "closed" }
	| { read: string, reply: Data? }
	| { save: string, text: string, reply: Data? }
	| { state: string, reply: Data? }
	| { select: string }
	| { activity: string, data: Data?, reply: Data? }

-- A message `update` sends on. `to` is a mod, `"parent"`, `"shell"`,
-- `"provider:<name>"`, `"topic:<name>"`, or the app itself:
-- `"app:command"` (`msg` a `Command`), `"app:appearance"` (`msg` an
-- `AppearanceMode`), `"app:theme"` (`msg` `{ light: string?, dark: string? }`),
-- `"app:sound"` (`msg` `"default"` or a sound file's path),
-- `"app:icon"` (`msg` `"default"` or an image file's path: the app's icon
-- in the Dock, changed at once until the app quits; macOS only),
-- `"app:launcher"` (`msg` a `LauncherMsg`),
-- `"app:notify"` (`msg` a `NotifyMsg`), `"app:pick"` (`msg` a `PickMsg`),
-- `"app:desktop"` (`msg` a `DesktopMsg`),
-- `"app:pick-block"` (`msg` a `PickBlockMsg`),
-- `"app:zoom"` (`msg` a `ZoomMsg`), `"app:grow"` (`msg` a `GrowMsg`), `"app:allow-http"` (`msg` an `AllowHttpMsg`), `"app:allow-files"` (`msg` an `AllowFilesMsg`),
-- `"app:edit"` (`msg` an `EditMsg`), `"app:window"` (`msg` a `WindowMsg`),
-- `"app:devtools"` (`msg` a `DevtoolsMsg`), `"app:capture"` (`msg` a `CaptureMsg`), `"app:share"` (`msg` a `ShareMsg`), `"app:selection"` (`msg` a `SelectionMsg`), `"app:accessibility"` (`msg` an `AccessibilityMsg`), `"app:status-item"` (`msg` a
-- `StatusItemMsg`), `"app:hotkey"` (`msg` a `HotkeyMsg`), `"app:corner"` (`msg` a `CornerMsg`), `"app:page"` (`msg` a `PageMsg`), `"app:pdf"` (`msg` a `PdfMsg`), `"app:privacy"` (`msg` a `PrivacyMsg`), `"app:text"` (`msg` a `TextMsg`), `"app:show"` (`msg` a `ShowMsg`), `"app:stop"` (`msg` a `StopMsg`), `"app:go"` (`msg` a `GoMsg`), `"app:suggest"` (`msg` a `SuggestMsg`), `"app:start-chat"` (`msg` a `StartChatMsg`), `"app:keep-chat"` (`msg` a `KeepChatMsg`), `"app:answer"` (`msg` an `AnswerMsg`), `"app:brief"` (`msg` a `BriefMsg`), `"app:variants"` (`msg` a `VariantsMsg`), `"app:web-window"` (`msg` a `WebWindowMsg`), `"app:window-restore"` (`msg` a `WindowRestoreMsg`), `"app:window-state"` (`msg` a `WindowStateMsg`) and `"app:open"` (`msg` a web address, opened in the system's browser, or one `mailto:` address without headers, opened in its mail app).
export type Send = {
	to: string,
	msg: Data,
}

-- generated: provider types (just provider-types) start
type ProviderAboutPublished = {
	-- The app's own version, "1.11.0".
	app: string,
	-- That of the Moonframe it is built on.
	moonframe: string,
	-- "macOS 26.2 Tahoe, Apple M1 Pro, 32 GB RAM"; nil in a build without the
	-- `system` capability.
	system: string?,
}
type ProviderAgentsAgent = {
	pid: number,
	ppid: number,
	-- "claude", "codex", "gemini", "cursor", "opencode", "aider", "amp",
	-- "copilot", "droid", "kiro", "qwen", "goose", "crush", ...
	name: string,
	-- Its command line, cut to 200 characters.
	command: string,
	cwd: string?,
	tty: string?,
	-- Unix seconds.
	started: number,
	elapsed_seconds: number,
	-- Percent of one core.
	cpu: number,
	-- Always "running": what it is doing is not visible from outside.
	status: string,
}
type ProviderAgentsPublished = {
	available: boolean,
	reason: string?,
	agents: { ProviderAgentsAgent },
	count: number,
}
type ProviderAudioBitDepth = "16-bit" | "24-bit" | "32-bit float"
type ProviderAudioRange = {
	start: number,
	["end"]: number,
}
type ProviderAudioLevel = {
	name: string,
	-- Instantaneous level in dBFS (-60 to 0).
	level: number,
	-- Held peak in dBFS (-60 to 0).
	peak: number,
}
type ProviderAudioPeaks = {
	name: string,
	min: { number },
	max: { number },
}
type ProviderAudioInputDevice = {
	id: string,
	name: string,
	default: boolean,
	channels: number,
	sample_rate: number,
}
type ProviderAudioPublished = {
	available: boolean,
	state: "idle" | "recording" | "playing",
	-- The authorized mod currently owning the audio session, if any.
	owner: string?,
}
type ProviderAudioSessionEvent = {
	event: "audio",
	state: "idle" | "recording" | "playing",
	sample_rate: number,
	channels: number,
	bit_depth: ProviderAudioBitDepth,
	duration: number,
	playhead: number,
	selection: ProviderAudioRange?,
	recording_range: ProviderAudioRange?,
	looping: boolean,
	edited: boolean,
	can_undo: boolean,
	can_redo: boolean,
	view_start: number,
	view_end: number,
	levels: { ProviderAudioLevel },
	overview: { ProviderAudioPeaks },
	waveform: { ProviderAudioPeaks },
	input_device: string?,
	inputs: { ProviderAudioInputDevice },
	file_name: string?,
	error: string?,
}
type ProviderAudioMessage = "subscribe"
	| "record"
	| "toggle-record"
	| "stop"
	| "pause"
	| "play"
	| "toggle-play"
	| "return-to-start"
	| "clear-selection"
	| "zoom-in"
	| "zoom-out"
	| "zoom-fit"
	| "toggle-loop"
	| "crop"
	| "delete"
	| "undo"
	| "redo"
	| "clear"
	| "refresh-devices"
	| {
		action: string,
		id: any?,
		seconds: number?,
		clear_selection: boolean?,
		start: number?,
		["end"]: number?,
		factor: number?,
		anchor: number?,
		enabled: boolean?,
		depth: ProviderAudioBitDepth?,
		path: string?,
	}
type ProviderClockPublished = {
	-- "2026-12-24".
	today: string,
	-- Days from 1970-01-01 to today, to count days with.
	day: number,
}
type ProviderClockMessage = { start: string, seconds: number }
	| { start: string, ends: number }
	| { stop: string }
type ProviderClockHeard = {
	-- The timer's name.
	clock: string,
	-- Seconds left: whole minutes, then each second of the last one.
	left: number?,
	ends: number?,
	stopped: boolean?,
	done: boolean?,
	-- Seconds since it ended, when the app was closed or the machine slept.
	late: number?,
	error: string?,
}
type ProviderDiagramsShown = {
	-- Unique in the list: `agent/<file name>` or `project/<file name>`.
	key: string,
	id: string,
	title: string,
	from: "agent" | "project",
	path: string,
	-- Grows with each change.
	revision: number,
	-- Unix seconds.
	updated: number,
	-- What `ui.diagram`'s `document` takes; nil when it doesn't parse
	-- (`error`) or past the publish's budget (`truncated`).
	document: any?,
	-- Node and edge ids the agent points at, and what it says of them.
	highlight: { string },
	note: string?,
	agent: string?,
	-- The run that last wrote it: the `app.acp` run when the app started
	-- the agent, else the agent session's own.
	run: string?,
	-- The text it came from, `mermaid` or `dot`.
	language: string?,
	text: string?,
	error: string?,
	truncated: boolean?,
}
type ProviderDiagramsPublished = {
	available: boolean,
	-- The folder agents' diagrams are written to.
	agents: string,
	-- The project's `.moonframe/diagrams`, nil without a project.
	project: string?,
	-- Newest first.
	diagrams: { ProviderDiagramsShown },
}
type ProviderDiagramsMessage = { close: string }
type ProviderEventsPublished = {
	available: boolean,
	-- Why not, when it isn't.
	error: string?,
}
type ProviderEventsMessage =
	-- Adds an event to your own stream, `<your mod>/<publish>`. A `key` the
	-- stream knows adds nothing, so a retry is safe.
	{ read publish: string, read data: unknown, read key: string?, read id: (string | number)? }
	-- From `init`, at each launch. `from` counts the first time only.
	| { read follow: string, read from: ("now" | "start")?, read id: (string | number)? }
	-- Handled up to `seq`: the next one comes.
	| { read ack: string, read seq: number, read id: (string | number)? }
	-- Stops, and forgets the place.
	| { read unfollow: string, read id: (string | number)? }
	-- For a page of the app's own only: the newest events of every stream, told
	-- as `{ log = Log }` now and as they change, until `{ show = false }`.
	| { read show: boolean | ProviderEventsLogQuery }
type ProviderEventsLogQuery = {
	-- Each word is in the event's data, its stream's name or its package.
	read find: string?,
	read stream: string?,
	read limit: number?,
	-- Instead of the list, who published to whom in the last so many days (30
	-- at most): the `flow` of `ui.agent_map { show = "flow" }`.
	read flow: number?,
	-- The one to tell whole.
	read open: { read stream: string, read seq: number }?,
}
type ProviderEventsEvent = {
	-- `<mod>/<name>`.
	stream: string,
	-- Its number in the stream, from 1.
	seq: number,
	-- The mod that published it.
	by: string,
	-- When, in unix seconds.
	at: number,
	data: any?,
	-- 1 the first time it is told.
	attempt: number,
	-- Events before it that the stream no longer kept.
	missed: number?,
	-- Events set aside so far, not acknowledged in eight times.
	aside: number?,
}
type ProviderEventsHeard = {
	-- `aside` is told by itself: the event `seq` was passed over.
	events: "publish" | "follow" | "ack" | "unfollow" | "aside" | nil,
	id: any?,
	ok: boolean?,
	error: string?,
	stream: string?,
	-- The event's number; for `follow`, the last one handled.
	seq: number?,
	-- The key was known, and nothing was added.
	again: boolean?,
	aside: number?,
	event: ProviderEventsEvent?,
}
type ProviderFeedsFeed = {
	id: string,
	title: string,
	-- "example.com": where it is from.
	host: string,
	-- "https://example.com": its site, never a page of it.
	site: string?,
	unread: number,
	-- Why it could not be fetched last time.
	error: string?,
}
type ProviderFeedsEntry = {
	id: string,
	-- Its feed's id.
	feed: string,
	title: string,
	excerpt: string,
	author: string?,
	-- Unix seconds.
	time: number,
	read: boolean,
	starred: boolean,
}
type ProviderFeedsPublished = {
	available: boolean,
	-- Why it is not available.
	error: string?,
	refreshing: boolean,
	unread: number,
	feeds: { ProviderFeedsFeed },
	-- Newest first: a share of each feed's newest, and the starred.
	entries: { ProviderFeedsEntry },
}
type ProviderFeedsMessage = { add: string, id: string? }
	| { followed: string, id: string? }
	| { open: string, id: string? }
	| { read_all: boolean | string, id: string? }
	| { refresh: boolean, id: string? }
	| { remove: string, id: string? }
	| { star: string, on: boolean, id: string? }
	| { unread: string, id: string? }
type ProviderFeedsArticle = {
	id: string,
	feed: string,
	title: string,
	author: string?,
	time: number,
	link: string?,
	html: string,
	text: string,
}
type ProviderJobsPublished = {
	available: boolean,
}
type ProviderJobsDay = "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun"
type ProviderJobsNamed = { plugin: string, mod: string, name: string }
type ProviderJobsMessage =
	-- Every so many seconds, from 60 to 30 days.
	{ schedule: string, every: number, read data: any?, read missed: ("once" | "skip")?, read id: any? }
	-- At a time of day, "09:00", on some days or all, where the user is or in
	-- `zone` ("Europe/Paris").
	| { schedule: string, daily: string, read days: { ProviderJobsDay }?, read zone: string?, read data: any?, read missed: ("once" | "skip")?, read id: any? }
	-- Once, in unix seconds.
	| { schedule: string, at: number, read data: any?, read missed: ("once" | "skip")?, read id: any? }
	| { cancel: string, read id: any? }
	-- Ends a run. One that failed, or not ended in 10 minutes, comes again.
	| { done: string, read id: any? }
	| { failed: string, attempt: number, read error: string?, read id: any? }
	-- Only from the app's own mods in `[settings] managers`.
	| { show: boolean }
	| { pause: ProviderJobsNamed }
	| { resume: ProviderJobsNamed }
	| { delete: ProviderJobsNamed }
type ProviderJobsRun = {
	name: string,
	-- What `done` or `failed` names. The same at each attempt.
	run: string,
	-- When it was due, in unix seconds.
	due: number,
	-- From 1 to 5.
	attempt: number,
	-- Seconds since `due`, when that is a minute or more.
	late: number?,
	data: any?,
}
type ProviderJobsReply = {
	-- "schedule", "cancel", "done", "failed", or "refused" for none of these.
	jobs: string,
	id: any?,
	ok: boolean,
	error: string?,
	-- Of a `schedule`: the job, when it is next due, and whether the user
	-- paused it, which only they undo.
	name: string?,
	next: number?,
	paused: boolean?,
}
type ProviderSharedPublished = { [string]: { [string]: { [string]: any } } }
type ProviderSharedPath = { string | number }
type ProviderSharedMessage =
	-- A key or a list's item; nil removes a key. Tables become shared tables.
	{ doc: string, set: ProviderSharedPath, value: any, id: any? }
	-- Into a list, at `at` (1-based), or last.
	| { doc: string, insert: ProviderSharedPath, value: any, at: number?, id: any? }
	-- Within a list.
	| { doc: string, move: ProviderSharedPath, from: number, to: number, id: any? }
	-- A key or a list's item.
	| { doc: string, remove: ProviderSharedPath, id: any? }
	-- Every document of a mod, as its chat is deleted. Only for a mod in
	-- `[settings] managers`; the reply says how many it `removed`.
	| { forget: string, id: any? }
type ProviderSharedReply = {
	reply: any,
	ok: boolean,
	error: string?,
	-- For `forget`: how many documents went.
	removed: number?,
}
type ProviderSystemPublished = {
	-- Fractions from 0 to 1.
	cpu: number,
	-- Oldest first, ending with `cpu`.
	cpu_history: { number },
	memory: number,
	memory_used: number,
	memory_total: number,
	-- Bytes per second.
	received: number,
	transmitted: number,
}
type ProviderSystemMessage = "clear"
type ProviderT3Link = { label: string, title: string, url: string }
type ProviderT3Thread = {
	id: string,
	title: string,
	project: string,
	projectId: string,
	provider: string?,
	status: string,
	group: string,
	updatedAt: string,
	branch: string?,
	worktree: string?,
	pullRequests: { ProviderT3Link },
	issues: { ProviderT3Link },
}
type ProviderT3Result = { status: string, error: string?, threadId: string? }
type ProviderT3Project = { id: string, label: string }
type ProviderT3Published = {
	available: boolean,
	environmentId: string?,
	projects: { ProviderT3Project },
	writer: string?,
	ticket: string?,
	results: { [string]: ProviderT3Result },
	error: string?,
	setup: ("install" | "start" | "pair")?,
	threads: { ProviderT3Thread },
	total: number,
}
type ProviderT3Write = {
	action: "start" | "send",
	target: string,
	text: string,
	environmentId: string,
	ticket: string,
	id: string,
}
type ProviderT3Message = "refresh" | "connect" | ProviderT3Write
type ProviderWordsWord = {
	-- With the punctuation that follows it ("morning,").
	text: string,
	start: number,
	["end"]: number,
	-- How sure the engine is, from 0 to 1.
	confidence: number?,
	-- Who says it, when the engine tells speakers apart.
	speaker: string?,
	-- Another speaker talks after this word.
	turn: boolean?,
}
type ProviderWordsSentence = {
	text: string,
	start: number,
	["end"]: number,
	-- Its first and last words, as indexes of `words`.
	first: number,
	last: number,
	-- Counts up from 1 at each change of speaker.
	turn: number,
	speaker: string?,
}
type ProviderWordsMedia = {
	path: string,
	-- "extracting" is reading the sound out of the file.
	state: "queued" | "extracting" | "transcribing" | "done" | "failed",
	engine: string,
	-- From 0 to 1 while transcribing, when the engine says.
	progress: number?,
	error: string?,
	-- Once done: its language when asked for one, how long its sound is
	-- and how many words it has.
	language: string?,
	duration: number?,
	count: number?,
}
type ProviderWordsAnswer = {
	reply: any,
	action: "transcribe",
	ok: boolean,
	path: string?,
	engine: string?,
	count: number?,
	language: string?,
	duration: number?,
	text: string?,
	words: { ProviderWordsWord }?,
	sentences: { ProviderWordsSentence }?,
	-- The cache file holding the transcript as JSON.
	file: string?,
	-- Answered from before, without hearing it again.
	cached: boolean?,
	error: string?,
	cancelled: boolean?,
}
type ProviderWordsEngine = {
	name: string,
	title: string,
	kind: "apple" | "command" | "remote" | "host",
	remote: boolean,
	-- Ready to hear a file now.
	ready: boolean,
	reason: string?,
}
type ProviderWordsPublished = {
	-- Some engine in `prefer` is ready; `reason` says why not otherwise.
	available: boolean,
	reason: string?,
	-- The engine a file that names none is heard by.
	engine: string?,
	engines: { ProviderWordsEngine },
	-- The files waiting or being heard, and the last 64 done or failed.
	media: { [string]: ProviderWordsMedia },
}
type ProviderWordsMessage = {
	transcribe: string | {
		path: string,
		id: any?,
		engine: string?,
		language: string?,
		fresh: boolean?,
	},
} | { cancel: any } | { forget: string }

-- What each provider that declares a `Message` takes.
type SendMessages = {
	["provider:audio"]: ProviderAudioMessage,
	["provider:clock"]: ProviderClockMessage,
	["provider:diagrams"]: ProviderDiagramsMessage,
	["provider:events"]: ProviderEventsMessage,
	["provider:feeds"]: ProviderFeedsMessage,
	["provider:jobs"]: ProviderJobsMessage,
	["provider:shared"]: ProviderSharedMessage,
	["provider:system"]: ProviderSystemMessage,
	["provider:t3"]: ProviderT3Message,
	["provider:words"]: ProviderWordsMessage,
}

-- What the one named `to` takes: anything, for a mod, a provider that
-- declares no `Message`, or a name only known at run time.
type function SendOf(to)
	if to:is("singleton") then
		local message = SendMessages:readproperty(to)
		if message then
			return message
		end
	end
	return Data
end

-- A message for `update` to return: `send "provider:desk" { watch = id }`
-- is `{ to = "provider:desk", msg = { watch = id } }`, its `msg` typed
-- by the provider's `Message` where it declares one. The `""` keeps the
-- name's literal type, as for `use`.
declare function send<K>(to: K & ("" | string)): (msg: SendOf<K>) -> Send
-- generated: provider types end

-- `titlebar = "hidden"` puts the layout under the title bar (macOS keeps its
-- traffic lights, at `traffic_lights` from the top left) or drops the system
-- frame (Linux, Windows). Give the layout a `drag = true` row to move it.
export type Window = {
	titlebar: Titlebar?,
	traffic_lights: { x: number?, y: number? }?,
	-- The size the window opens at, before the user resizes it.
	size: { width: number?, height: number? }?,
	-- The smallest the user can make it, 640x400 when unset: say so to open
	-- it smaller than that, as a launcher, at least 320x100.
	min_size: { width: number, height: number }?,
	-- Reopen where and as large as the window last was (the default), kept
	-- within the screen; false opens it at `size`, centered, every launch,
	-- and each new window at `size` too. "first" reopens the app's first
	-- window as it was, and opens each new one at `size`.
	remember: (boolean | "first")?,
	-- On macOS, closing the last window hides it and the app stays open:
	-- its Dock icon, New Window or a menu item brings the window back as it
	-- was. Elsewhere, and when unset, the app quits with its last window.
	stay_open: boolean?,
}

-- A mod's own window (`window` on a mod other than main.luau), when a
-- control's `window` or `app:window` opens it: the size it opens at and
-- the smallest the user can make it, each kept within the screen; 420x560
-- and 280x240 when unset.
export type ModWindow = {
	size: { width: number, height: number }?,
	min_size: { width: number, height: number }?,
	-- The screen it opens on: an `id` from `app.displays`. "external" is the
	-- first screen that isn't the primary one, or the primary one if alone.
	display: ("primary" | "external" | number)?,
	-- Opens filling its screen.
	fullscreen: boolean?,
	-- Unset, the host draws it: like the shell's own on macOS where the shell
	-- hides the system's, else the system's.
	titlebar: Titlebar?,
	traffic_lights: { x: number?, y: number? }?,
	-- What shows wherever the layout paints no background: "sidebar" is
	-- macOS's translucent sidebar backdrop, light or dark as the app is.
	-- Elsewhere the theme's background stays.
	material: "sidebar"?,
}

-- What a mod's `window` takes: a `Window` in main.luau, a `ModWindow` in
-- another mod, in one table type with the fields of both, since Luau's new
-- solver cannot match a table literal against a union of two table types.
-- The host reads the fields that apply where the mod is.
export type WindowFrame = {
	titlebar: Titlebar?,
	traffic_lights: { x: number?, y: number? }?,
	size: { width: number?, height: number? }?,
	remember: (boolean | "first")?,
	stay_open: boolean?,
	min_size: { width: number, height: number }?,
	display: ("primary" | "external" | number)?,
	fullscreen: boolean?,
	material: "sidebar"?,
}

-- A menu item in the shell's `menus`: it sends `msg` (to the shell, or to
-- `to`) or runs `command`; `shortcut` is a key as `keys` take them, such as
-- "secondary-t". "-" between items draws a line. `checked` ticks it: true,
-- or `{ key = value }` to tick it while the shell's state has those values
-- (`checked = { layout = "library" }`). `once = true` runs it once per
-- press of its shortcut: a held shortcut's repeats run nothing (macOS so
-- far). With a mod's own window in front, the item acts on it: its `msg`
-- gains `window = "<mod>"` (a table's own field; anything else arrives as
-- `{ msg = msg, window = "<mod>" }`) and its `command` acts on that window.
-- `hidden = true` leaves it out of the menu bar and keeps its `shortcut`,
-- which then works in a text field too, unlike a mod's `keys`. `mod` lists it
-- only while that mod is loaded, `region` only while some mod draws there.
export type MenuItem = {
	label: string,
	msg: Data?,
	to: string?,
	command: Command?,
	shortcut: string?,
	checked: (boolean | { [string]: Data })?,
	once: boolean?,
	hidden: boolean?,
	mod: string?,
	region: string?,
}

-- `items` holds `MenuItem`s and "-"; typed loosely so items with `msg` and
-- with `command` mix in one list. The host checks each.
export type AppMenu = {
	title: string,
	items: { any },
}

-- What the About panel says besides the app's name and icon.
export type About = {
	name: string?,
	version: string?,
	description: string?,
	website: string?,
	copyright: string?,
}

-- What a component or mod offers tab bars (`tabbed`): its + menu lists it,
-- and a new tab of it starts with `props`. `report` names the prop a tab
-- passes as a message, whose `url` and `title` the tab keeps (a browser's
-- `navigate`).
export type TabEntry = {
	title: string?,
	icon: IconName?,
	props: any,
	report: string?,
}

-- One of `app.kinds`: what a tab bar can open.
export type TabKind = {
	-- "component:terminal" or "mod:explorer".
	kind: string,
	title: string,
	icon: string?,
	props: any,
	report: string?,
}

-- One thing an agent working in the app may ask of a mod. `msg` arrives in
-- `update`; with `value` (what to pass, in words) the agent's text comes with
-- it as a field's `change` does: `{ msg = msg, value = text }`, or `value`
-- set in a table `msg`. With `asks = true` the app asks the user each time, on
-- a card of its own: only for what cannot be taken back (deletes for good,
-- sends, spends) or gives an agent more reach.
export type AgentCommand = {
	-- a-z, 0-9 and _.
	name: string,
	about: string,
	msg: Data,
	value: string?,
	asks: boolean?,
}

-- What an agent passes a tool: what it is, in words, or a table that says its
-- type too ("string" if none).
export type AgentToolField = string | {
	about: string,
	type: ("string" | "number" | "boolean")?,
	optional: boolean?,
}

-- A tool of the mod's for the agents in the user's chats, under the plugin's
-- name. A call arrives in `update` as an `AgentToolCall`; answer it with
-- `app:answer` within a minute. Only of a plugin the
-- user gave `chats.tools`, or of a mod the app ships. A mod gives up to 20, with
-- 8000 characters in all their names and descriptions: every chat pays for them. The mods of a
-- plugin share these limits.
export type AgentTool = {
	-- a-z, 0-9 and _, up to 32 characters.
	name: string,
	-- What it does and when to use it, for the agent.
	about: string,
	-- Up to 16.
	takes: { [string]: AgentToolField }?,
	-- It changes nothing.
	reads: boolean?,
	-- The app asks the user each time.
	asks: boolean?,
	-- The agent of a chat on another computer gets it too, where the user let
	-- that chat use this computer. Not one that `asks`.
	elsewhere: boolean?,
}

-- A call of one of the mod's tools. All but `args` is the app's word, not the
-- agent's.
export type AgentToolCall = {
	tool: string,
	args: { [string]: string | number | boolean },
	-- For `app:answer`.
	call: string,
	-- When, in seconds after 1970 (UTC), as `ui.date` takes it.
	at: number,
	-- The window of the agent's chat (`"window-3"`), the last part of that
	-- chat's `cwd` in `app.chat.chats`; nil when the app can't tell.
	by: string?,
	-- The computer the agent runs on, by name, when it is another.
	host: string?,
}

-- What agents may do with a mod, through the app's own tools (`look`, `act`,
-- `run`, `point`). `view`: read and use what it draws, as a person would;
-- `"ask"`: see its controls and point at them, while the app asks the user
-- before each act but a click on a control with `asks = false`; `"point"`:
-- see its controls and point at them, and no more. `tells`
-- returns what they should know, as data. `question` words what the user is
-- asked before a command that asks ("Delete the chat …?"); nil says it plainly.
-- With it, name what the button that agrees does ("Delete"): up to 24
-- characters. Without, or in a window an agent wrote, it is "Allow".
-- `plugins`, in main.luau only: turn the app's plugins on (the app asks the
-- user first) and off, and change the installed ones.
export type AgentAccess<State> = {
	view: (boolean | "ask" | "point")?,
	commands: { AgentCommand }?,
	plugins: boolean?,
	tools: { AgentTool }?,
	tells: ((state: State, app: App) -> any)?,
	question: ((state: State, app: App, command: string, value: string?) -> ...string?)?,
}

export type Mod<State> = {
	-- `props` is what an instance was mounted with (`ui.mount { "name",
	-- id = ..., props = ... }`), nil for a mod in its own place. `restored`
	-- says `previous` was saved by an earlier run, not kept across a reload.
	-- Returns the state and, as `update` may, a list of `Send`s.
	init: ((previous: State?, props: any?, restored: boolean) -> (State, ...{ Send }))?,
	-- Returns nothing to keep the state it changed in place, or the new
	-- state and optionally a list of `Send`s. Its results are left untyped
	-- so it may return nothing on some paths; the host checks them. A
	-- subscribed topic arrives as `{ topic = "<name>", value = ... }`.
	update: ((state: State, msg: any, props: any?) -> ...any)?,
	view: (state: State, app: App, props: any?) -> Child,
	-- No other mod may message it, nor the components it draws: only their
	-- own controls, each other, the app, providers and topics reach them.
	-- For a mod trusted with more than the ones beside it, such as one a
	-- provider's settings name: what drives it would borrow its rights.
	-- `"package"` lets the mods of its own package (or app folder) message
	-- it too: for one made of several.
	guarded: (boolean | "package")?,
	-- `false` writes nothing of it to the disk: neither its state nor the
	-- topics it publishes. For what must not outlive the app, or starts
	-- anew each time. Components it draws with an `id` still save theirs.
	saved: boolean?,
	-- What agents may do with it: `true` for its view, or commands and
	-- what to tell them. Unset, nothing: leave it so for a mod with the
	-- buttons that answer an agent's questions. A `guarded` one offers
	-- commands, and its view only as `"ask"` or `"point"`.
	agents: (boolean | AgentAccess<State>)?,
	-- Topics it hears in `update`: names, or prefixes ending in `*`.
	-- `provider/<name>` carries a provider's data as it changes.
	subscribe: { string }?,
	-- Requires the moondata Cargo feature. String fields matched by exact topic name.
	-- Nonmatches skip delivery, including on first load. This filters updates
	-- only. A view reading app.<provider> still observes every publication.
	subscribe_where: { [string]: { [string]: string } }?,
	-- Keys it takes anywhere in the window once nothing nearer does (an
	-- open overlay, a terminal; none while a text field has focus):
	-- `{ ["secondary-1"] = "histogram" }`; every mounted copy hears them
	-- too. Keys that type text need ctrl, alt, cmd or secondary.
	keys: Keys?,
	-- Of `keys`, those that act once per press: a held key's repeats send
	-- nothing, and reach nothing else (macOS so far). `once = { "enter" }`.
	once: { string }?,
	-- Sent with `files` (paths) and, for a picture, `image = { path, width,
	-- height }` when files or a picture are pasted while no text field or
	-- terminal has focus. A paste of text is not.
	paste: Data,
	-- Offered as a kind of tab: each tab mounts an instance of it.
	tab: TabEntry?,
	region: string?,
	order: number?,
	title: string?,
	-- Rules for what this mod draws, by selector.
	styles: { [string]: Style }?,
	-- In main.luau, the main window's frame, read when the app starts (a
	-- `Window`); in another mod, the size of its own window (a `ModWindow`).
	window: WindowFrame?,
	-- Only in main.luau: menus after the app menu (a "View" one merges into
	-- the host's), and what About says.
	menus: { AppMenu }?,
	-- Only the root main.luau may register desktop commands or connected components.
	desktop: { commands: { DesktopCommand }?, components: { DesktopComponent }? }?,
	about: About?,
}

declare function mod<State>(definition: Mod<State>): Mod<State>

-- The fixed-width font terminals and `font = "mono"` text use.
export type MonoFont = {
	family: string?,
	size: number?,
	-- 100 (thin) to 900 (black); 400 is regular.
	weight: number?,
	-- Terminal line height as a multiple of the size.
	line_height: number?,
	-- Fonts to look in for characters the family lacks, such as Nerd Font
	-- icons; by default { "Symbols Nerd Font Mono" }, and {} for none.
	fallbacks: { string }?,
	-- false keeps sequences such as `->` from joining.
	ligatures: boolean?,
}

export type Stylesheet = {
	font_size: number?,
	font_family: string?,
	mono: MonoFont?,
	radius: number?,
	-- The look each kind of component takes unless its code picks one:
	-- `{ tabs = "cards" }`. Views read it as `app.looks`.
	looks: { [string]: string }?,
	-- Each one hex color, or `{ light = ..., dark = ... }`. Typed `any`:
	-- Luau cannot check a map of unions against a table literal, so the host
	-- checks each entry when it loads the stylesheet.
	colors: { [string]: any }?,
	-- Named durations: milliseconds, or `"220ms"`; `any` as for colors.
	speeds: { [string]: any }?,
	-- Divides every duration: 2 is twice as fast, 0 turns animations off;
	-- otherwise 0.01 to 10.
	animation_speed: number?,
	-- Styles by selector: `panel`, `.class`, `item:selected`.
	rules: { [string]: Style }?,
}

declare function style(sheet: Stylesheet): Stylesheet

-- A component in components/<name>.luau: a ready-made piece of view that
-- mods `use`, listed in the Components gallery with a preview of `example`.
export type Component<Props> = {
	title: string?,
	description: string?,
	-- The heading it is listed under in the Components gallery.
	category: string?,
	-- When to reach for it, and what to use instead; the catalogue's lead.
	when: string?,
	-- Each prop and what it does, for the catalogue.
	props: { [string]: string }?,
	-- Default rules for the classes it draws, under every mod's and the
	-- stylesheet's, so `style.luau` restyles it.
	styles: { [string]: Style }?,
	-- Shown beside its title in the browser.
	icon: IconName?,
	-- Luau that uses it; by default made from `example`.
	usage: string?,
	-- Props for the preview.
	example: any,
	-- With `update`, it keeps state: each `use` call with an `id` mounts an
	-- instance, and `build` gets `(props, state, app)`.
	build: (props: Props, state: any?, app: App?) -> Child,
	init: ((previous: any?, props: Props, restored: boolean) -> any)?,
	-- Sends `to = "parent"` reach the module that drew it.
	update: ((state: any, msg: any, props: Props) -> ...any)?,
	-- Its last sends, as the instance is no longer drawn and is dropped.
	leave: ((state: any, props: Props) -> { Send }?)?,
	subscribe: { string }?,
	-- With `update`: only its own controls, the module that draws it, what
	-- it draws, the app, providers and topics may message it. For one a
	-- provider trusts, as what drives it would borrow its rights. "alone"
	-- refuses the module that draws it too, which then has only its props.
	guarded: (boolean | "alone")?,
	tab: TabEntry?,
}

declare function component<Props>(definition: Component<Props>): Component<Props>

-- generated: component props (just component-types) start
type UseAboutLink = any
type UseAboutProps = {
	read open: boolean?,
	read dismiss: any,
	read name: string,
	read version: string?,
	read tagline: string?,
	read icon: string?,
	read image: string?,
	read info: { { string } }?,
	read links: { UseAboutLink }?,
	read copyright: string?,
	read copy: string?,
	read inline: boolean?,
	read width: number?,
	read to: string?,
}
type UseAccordionItem = any
type UseAccordionProps = {
	read items: { UseAccordionItem },
	read open: any,
	read event: string?,
	read to: string?,
}
type UseAccountMailProps = {
	read id: string?,
	read account: string?,
	read search: any,
	read pick: string?,
	read look: string?,
	read limit: number?,
	read to: string?,
}
type UseAccountMailState = any
type UseAccountMailMail = any
type UseAccountRowProps = {
	read name: string,
	read icon: string?,
	read about: string?,
	read auth: any,
	read open: boolean?,
	read msg: any,
	read to: string?,
	read [number]: any,
}
type UseAccountWorkProps = {
	read id: string?,
	read account: string?,
	read show: string?,
	read search: string?,
	read repos: { string }?,
	read title: string?,
	read look: string?,
	read limit: number?,
	read to: string?,
}
type UseAccountWorkState = any
type UseAccountWorkWork = any
type UseActionTilesTile = any
type UseActionTilesRow = any
type UseActionTilesProps = {
	read title: string?,
	read subtitle: string?,
	read trailing: any,
	read tiles: { UseActionTilesTile }?,
	read columns: number?,
	read rows: { UseActionTilesRow }?,
	read destructive: UseActionTilesRow?,
	read width: number?,
	read event: string?,
	read to: string?,
}
type UseActivityBarItem = any
type UseActivityBarProps = {
	read items: { UseActivityBarItem },
	read bottom: { UseActivityBarItem }?,
	read selected: string?,
	read event: string?,
	read to: string?,
	read height: number?,
	read fill: boolean?,
}
type UseActivityFeedItem = any
type UseActivityFeedFilter = any
type UseActivityFeedProps = {
	read title: string?,
	read items: { UseActivityFeedItem }?,
	read filter: string?,
	read filters: { UseActivityFeedFilter }?,
	read selected: any,
	read event: string?,
	read jump: string?,
	read mark_read: any,
	read mark_read_label: string?,
	read read: any,
	read dismiss: any,
	read close: any,
	read empty_title: string?,
	read empty_message: string?,
	read empty_action: string?,
	read empty_msg: any,
	read width: number?,
	read height: number?,
	read grow: boolean?,
	read to: string?,
}
type UseActivityFeedKindLook = any
type UseActivityTimelineSeries = any
type UseActivityTimelineBucket = any
type UseActivityTimelineLabel = any
type UseActivityTimelineProps = {
	read id: string,
	read series: { UseActivityTimelineSeries },
	read buckets: { UseActivityTimelineBucket },
	read labels: { UseActivityTimelineLabel }?,
	read at: number?,
	read event: string?,
	read height: number?,
	read play: boolean?,
}
type UseActivityTimelineState = any
type UseAgentChatProps = {
	read id: string?,
	read asks: boolean?,
	read chat: string?,
	read agent: string?,
	read remember_agent: boolean?,
	read deciding: boolean?,
	read cwd: string?,
	read context: string?,
	read brief: string?,
	read recipes: boolean?,
	read modes: { [string]: string }?, read host_modes: { [string]: { [string]: string } }?,
	read compact: boolean?,
	read machines: boolean?,
	read remote_brief: string?,
	read room: any?,
	read continued: boolean?,
	read warm: boolean?,
	read placeholder: string?,
	read suggestions: { any }?,
	read start: any,
	read chip: { read icon: string?, read label: string, read msg: any }?,
	read suggested: any,
	read card: { read key: string, read element: any }?,
	read setup: { read card: any, read waits: string?, read agent: string?, read chat: string?, read later: boolean? }?,
	read empty: any,
	read above: { any }?,
	read tools: any,
	read voice: any,
	read no_agents: boolean?,
	read title: string?,
	read started: any,
	read link: any,
	read to: string?,
	read view: any,
	read focus: boolean?,
}
type UseAgentChatState = any
type UseAgentRunTool = any
type UseAgentRunOption = any
type UseAgentRunRun = any
type UseAgentRunProps = {
	read run: UseAgentRunRun,
	read lines: number?,
	read tools: number?,
	read request: boolean?,
	read to: string?,
	read diagrams: { any }?,
}
type UseAgentRunLook = any
type UseAheadBehindProps = {
	read ahead: number?,
	read behind: number?,
	read synced: boolean?,
	read tooltip: string?,
}
type UseAnswerRowProps = {
	read question: string,
	read answer: string,
	read result: string?,
	read age: string?,
	read undo: any,
	read undo_label: string?,
	read to: string?,
}
type UseAppQuestionProps = { read id: string?, read question: { read window: string, read height: number } }
type UseAudioClipProps = {
	read peaks: { number }?,
	read progress: number?,
	read duration: number?,
	read elapsed: number?,
	read playing: boolean?,
	read speed: number?,
	read speeds: { number }?,
	read transcript: string?,
	read transcript_open: boolean?,
	read label: string?,
	read toggle: any,
	read seek: any,
	read speed_msg: any,
	read transcript_msg: any,
	read width: number?,
	read to: string?,
}
type UseAudioMeterChannel = any
type UseAudioMeterProps = {
	read channels: { UseAudioMeterChannel },
	read orientation: ("vertical" | "horizontal")?,
	read width: number?,
	read height: number?,
	read bar: number?,
	read floor: number?,
	read warn: number?,
	read danger: number?,
	read scale: boolean?,
	read marks: { number }?,
	read tooltip: string?,
}
type UseAvatarStackProps = {
	read people: { any },
	read count: number?,
	read most: number?,
	read size: string?,
}
type UseAvatarProps = {
	read name: string?,
	read initial: string?,
	read letters: number?,
	read size: string?,
	read shape: string?,
	read color: string?,
	read status: string?,
	read src: string?,
	read tooltip: string?,
}
type UseBannerAction = any
type UseBannerProps = {
	read text: string,
	read detail: string?,
	read icon: string?,
	read tone: string?,
	read solid: boolean?,
	read mono: boolean?,
	read action: any,
	read dismiss: any,
	read to: string?,
}
type UseBarChartSeries = any
type UseBarChartBucket = any
type UseBarChartProps = {
	read buckets: { UseBarChartBucket },
	read series: { UseBarChartSeries }?,
	read height: number?,
	read bar: number?,
	read gap: number?,
	read max: number?,
	read axis: boolean?,
	read legend: boolean?,
	read unit: string?,
	read every: number?,
	read slot: number?,
	read ticks: number?,
	read grid: boolean?,
	read grow: boolean?,
	read to: string?,
}
type UseBoardCardProps = {
	read title: string,
	read subtitle: string?,
	read badge: string?,
	read badge_tone: string?,
	read amount: string?,
	read date: string?,
	read owner: string?,
	read owner_color: string?,
	read tone: string?,
	read msg: any,
	read context: any,
	read to: string?,
	read selected: boolean?,
	read labels: { any }?,
	read key: string?,
	read carry: any,
	read accept: any,
}
type UseBoardFollowProps = { read id: string, read board: string }
type UseBreadcrumbsCrumb = any
type UseBreadcrumbsProps = {
	read crumbs: { UseBreadcrumbsCrumb },
	read back: any,
	read position: string?,
	read up: any,
	read down: any,
	read actions: { any }?,
	read event: string?,
	read to: string?,
}
type UseBrowserPage = any
type UseBrowserProps = {
	read id: string?,
	read url: string?,
	read page: UseBrowserPage?,
	read navigate: any,
	read loading: any,
	read zoom: number?,
	read share: boolean?,
}
type UseButtonGroupButton = any
type UseButtonGroupProps = {
	read buttons: { UseButtonGroupButton },
	read selected: string?,
	read event: string?,
	read small: boolean?,
	read to: string?,
}
type UseCaffeineAwake = any
type UseCaffeineProps = {
	read awake: UseCaffeineAwake?,
	read scope: string?,
	read reason: string?,
	read variant: string?,
	read size: string?,
	read disabled: boolean?,
}
type UseCallPipProps = {
	read name: string,
	read src: string?,
	read color: string?,
	read kind: string?,
	read seconds: number?,
	read muted: boolean?,
	read camera: boolean?,
	read encrypted: boolean?,
	read toggle_mute: any,
	read toggle_camera: any,
	read hangup: any,
	read width: number?,
	read to: string?,
}
type UseCallStageParticipant = any
type UseCallStageProps = {
	read title: string,
	read subtitle: string?,
	read duration: string?,
	read participants: { UseCallStageParticipant },
	read layout: ("grid" | "spotlight")?,
	read pinned: string?,
	read columns: number?,
	read tile_height: number?,
	read muted: boolean?,
	read camera_on: boolean?,
	read sharing: boolean?,
	read hand_raised: boolean?,
	read chat_open: boolean?,
	read chat_badge: any,
	read participants_open: boolean?,
	read layout_msg: any,
	read pin_msg: any,
	read invite_msg: any,
	read popout_msg: any,
	read mute_msg: any,
	read camera_msg: any,
	read share_msg: any,
	read hand_msg: any,
	read reaction_msg: any,
	read chat_msg: any,
	read participants_msg: any,
	read settings_msg: any,
	read leave_msg: any,
	read leave_label: string?,
	read side_panel: Element?,
	read header_actions: { any }?,
	read to: string?,
}
type UseCardProps = {
	read title: string?,
	read subtitle: string?,
	read actions: { any }?,
	read [number]: any,
}
type UseChangeTreeProps = {
	read files: { string }?,
	read selected: string?,
	read folded: { [string]: boolean? }?,
	read fold: string?,
	read pick: string?,
	read to: string?,
	read indent: number?,
	read counts: boolean?,
	read mark: string?,
	read plain: boolean?,
}
type UseChangeTreeFolder = any
type UseChannelBrowserChannel = any
type UseChannelBrowserFilter = any
type UseChannelBrowserProps = {
	read title: string?,
	read subtitle: string?,
	read channels: { UseChannelBrowserChannel },
	read query: string?,
	read query_id: string?,
	read placeholder: string?,
	read search: any,
	read cancel_search: any,
	read filter: string?,
	read filters: { UseChannelBrowserFilter }?,
	read filter_event: string?,
	read layout: string?,
	read open_event: string?,
	read join_event: string?,
	read leave_event: string?,
	read create: any,
	read create_label: string?,
	read empty_title: string?,
	read empty_detail: string?,
	read to: string?,
	read height: number?,
	read fill: boolean?,
}
type UseChannelDetailsTab = any
type UseChannelDetailsPinnedMessage = any
type UseChannelDetailsSharedFile = any
type UseChannelDetailsMember = any
type UseChannelDetailsProps = {
	read id: string?,
	read name: string,
	read kind: string?,
	read subtitle: string?,
	read tab: string?,
	read tabs: { UseChannelDetailsTab }?,
	read tab_event: string?,
	read close: any,
	read topic: string?,
	read description: string?,
	read editing_topic: boolean?,
	read topic_draft: string?,
	read editing_description: boolean?,
	read description_draft: string?,
	read edit_topic: any,
	read topic_change: any,
	read topic_save: any,
	read topic_cancel: any,
	read edit_description: any,
	read description_change: any,
	read description_save: any,
	read description_cancel: any,
	read creator: string?,
	read created: string?,
	read starred: boolean?,
	read star: any,
	read notifications: string?,
	read notifications_open: boolean?,
	read notifications_toggle: any,
	read notifications_dismiss: any,
	read notifications_event: string?,
	read leave: any,
	read leave_label: string?,
	read archive: any,
	read pinned: { UseChannelDetailsPinnedMessage }?,
	read jump_pinned: string?,
	read unpin: any,
	read files: { UseChannelDetailsSharedFile }?,
	read file_query: string?,
	read file_search: any,
	read file_type: string?,
	read file_type_event: string?,
	read open_file: string?,
	read members: { UseChannelDetailsMember }?,
	read member_query: string?,
	read member_search: any,
	read add_people: any,
	read select_member: string?,
	read content: any,
	read width: number?,
	read height: number?,
	read grow: boolean?,
	read to: string?,
}
type UseChannelHeaderMember = any
type UseChannelHeaderProps = {
	read title: string,
	read kind: string?,
	read icon: string?,
	read avatar: string?,
	read color: string?,
	read presence: string?,
	read status_emoji: string?,
	read topic: string?,
	read topic_placeholder: string?,
	read edit_topic: any,
	read starred: boolean?,
	read star: any,
	read pins: number?,
	read pins_open: boolean?,
	read pins_msg: any,
	read threads_open: boolean?,
	read threads_msg: any,
	read members: { UseChannelHeaderMember }?,
	read member_count: number?,
	read members_open: boolean?,
	read members_msg: any,
	read details_open: boolean?,
	read details_msg: any,
	read call_active: boolean?,
	read call: any,
	read search: any,
	read actions: { any }?,
	read to: string?,
}
type UseChannelRowProps = {
	read name: string,
	read kind: string?,
	read icon: string?,
	read selected: boolean?,
	read unread: boolean?,
	read muted: boolean?,
	read mentions: number?,
	read active_call: boolean?,
	read live: any,
	read participants: number?,
	read actions: { any }?,
	read msg: any,
	read context: any,
	read to: string?,
	read tooltip: string?,
}
type UseChatActionsProps = {
	read usage: any,
	read working: boolean?,
	read accepts: boolean?,
}
type UseChatBoxProps = {
	read field: any,
	read settings: { any }?,
	read tools: any,
	read note: any,
	read voice: any,
	read starting: boolean?,
	read typed: boolean?,
	read working: boolean?,
	read accepts: boolean?,
	read usage: any,
}
type UseChatBypassProps = {
	read note: boolean?,
	read mode: string?,
}
type UseChatColorsProps = { read names: boolean?, read shows: boolean? }
type UseChatComposerReplyContext = any
type UseChatComposerEditContext = any
type UseChatComposerPerson = any
type UseChatComposerChannel = any
type UseChatComposerEmojiEntry = any
type UseChatComposerCommandEntry = any
type UseChatComposerAttachment = any
type UseChatComposerSendMenu = any
type UseChatComposerProps = {
	read id: string?,
	read value: string?,
	read caret: number?,
	read placeholder: string?,
	read change: any,
	read select: any,
	read submit: any,
	read send: any,
	read blur: any,
	read paste: any,
	read rows: number?,
	read max_rows: number?,
	read focus: boolean?,
	read disabled: boolean?,
	read reason: string?,
	read reason_icon: string?,
	read reply_to: UseChatComposerReplyContext?,
	read editing: UseChatComposerEditContext?,
	read formatting: boolean?,
	read toggle_formatting: any,
	read tools: { string }?,
	read format: string?,
	read people: { UseChatComposerPerson }?,
	read broadcasts: boolean?,
	read channels: { UseChatComposerChannel }?,
	read emoji: { UseChatComposerEmojiEntry }?,
	read commands: { UseChatComposerCommandEntry }?,
	read highlighted: number?,
	read event: string?,
	read dismiss: any,
	read dismissed: boolean?,
	read most: number?,
	read popover_width: number?,
	read attachments: { UseChatComposerAttachment }?,
	read attachment_layout: string?,
	read remove_attachment: any,
	read attach: any,
	read mention: any,
	read emoji_open: boolean?,
	read toggle_emoji: any,
	read dismiss_emoji: any,
	read emoji_event: string?,
	read emoji_recent: { string }?,
	read emoji_query: string?,
	read emoji_search: any,
	read actions: { any }?,
	read hint: string?,
	read max_length: number?,
	read show_count: boolean?,
	read schedule: any,
	read send_menu: UseChatComposerSendMenu?,
	read to: string?,
}
type UseChatComposerFormatTool = any
type UseChatComposerCandidate = any
type UseChatConnectProps = { read setup: any, read open: boolean? }
type UseChatControlsProps = {
	read controls: any,
	read picks: any,
	read agent: string?,
	read open: string?,
	read compact: boolean?,
	read strong: boolean?,
}
type UseChatCopyProps = {
	read text: string?,
	read key: string?,
	read mine: boolean?,
	read pending: boolean?,
	read copied: boolean?,
	read to: string?,
	read [number]: any,
}
type UseChatDecidedProps = {}
type UseChatEmptySuggestion = any
type UseChatEmptyProps = {
	read title: string?,
	read icon: IconName?,
	read reason: string?,
	read suggestions: { UseChatEmptySuggestion }?,
	read compact: boolean?,
}
type UseChatFilesChip = any
type UseChatFilesProps = { read files: { string }, read start: UseChatFilesChip? }
type UseChatMachineProps = {
	read hosts: { any }?,
	read picked: string?,
	read host: any,
	read chat: any,
	read open: boolean?,
	read toggle: any,
	read event: string?,
	read plain: boolean?,
	read to: string?,
}
type UseChatMarkProps = { read row: any }
type UseChatMarkdownProps = {
	read text: string?,
	read plain: string?,
	read cursor: boolean?,
	read link: any,
	read to: string?,
	read tooltips: { [string]: string }?,
	read id: string?,
}
type UseChatMarkdownSpan = any
type UseChatMarkdownOpen = any
type UseChatMarkdownStart = any
type UseChatMarkdownPart = any
type UseChatMessageProps = {
	read from: string?,
	read author: string?,
	read icon: string?,
	read text: string?,
	read [number]: any,
}
type UseChatNextProps = {
	read id: string?,
	read suggestions: any,
	read auto: any,
	read shown: any?,
}
type UseChatNoticeProps = {
	read key: string?,
	read row: any,
	read icon: any,
	read open: boolean?,
}
type UseChatPromptProps = {
	read key: string?,
	read text: string,
	read files: { string }?,
	read guest: string?,
	read context: boolean?,
	read auto: boolean?,
	read poke: string?,
}
type UseChatPullsProps = {
	read pulls: { any }?,
}
type UseChatQuestionProps = {
	read id: string?,
	read permission: any,
}
type UseChatQuestionState = any
type UseChatRecipesProps = { read brief: string?, read prompt: string, read shows: boolean? }
type UseChatShellProps = {
	read key: string?,
	read row: any,
	read open: boolean?,
}
type UseChatStatusProps = {
	read chat: any,
	read open: boolean?,
	read toggle: any,
	read no_agents: boolean?,
}
type UseChatSuggestedProps = {
	read id: string?,
	read suggestion: any,
	read from: string?,
	read said: { string }?,
	read draft: string?,
	read offer: any,
}
type UseChatToolAskProps = {
	read chat: any,
	read to: string?,
}
type UseChatToolsProps = {
	read id: string?,
	read chat: string,
	read host: any,
	read working: boolean?,
	read to: string?,
}
type UseChatToolsState = any
type UseChatWaitingProps = {
	read view: any,
	read agent: string?,
	read chat: string?,
	read plan_open: boolean?,
	read plan_toggle: any,
	read whole: { [string]: boolean }?,
}
type UseChatWarmProps = { read id: string, read agent: string?, read start: any, read to: string? }
type UseChatWorkingProps = {
	read working: boolean?,
	read waiting: boolean?,
	read step: string?,
	read working_for: string?,
	read activities: { any }?,
	read open: boolean?,
	read toggle: any,
}
type UseCheckboxProps = {
	read checked: boolean?,
	read indeterminate: boolean?,
	read label: string?,
	read description: string?,
	read msg: any,
	read disabled: boolean?,
	read to: string?,
}
type UseChecksCheck = any
type UseChecksProps = {
	read checks: { UseChecksCheck },
	read title: string?,
	read event: string?,
	read to: string?,
	read collapsed: boolean?,
	read toggle: any,
}
type UseChipsChip = any
type UseChipsProps = {
	read chips: { UseChipsChip },
	read selected: { string }?,
	read event: string?,
	read wrap: boolean?,
	read to: string?,
}
type UseChoiceCardsCard = any
type UseChoiceCardsProps = {
	read options: { UseChoiceCardsCard },
	read selected: string?,
	read width: number?,
	read event: string?,
	read to: string?,
}
type UseClipEditorShot = any
type UseClipEditorTitle = any
type UseClipEditorMusic = any
type UseClipEditorCut = any
type UseClipEditorMark = any
type UseClipEditorNote = any
type UseClipEditorStill = any
type UseClipEditorProps = {
	read id: string?,
	read path: string?,
	read title: string?,
	read clips: { any }?,
	read titles: { any }?,
	read music: any,
	read timeline: boolean?,
	read media: any,
	read to: string?,
}
type UseClipEditorState = any
type UseClipNotesMark = any
type UseClipNotesNote = any
type UseClipNotesProps = { read notes: { UseClipNotesNote }, read title: string? }
type UseClipNoticeAction = any
type UseClipNoticeProps = {
	read icon: string?,
	read title: string?,
	read message: string?,
	read actions: { UseClipNoticeAction }?,
}
type UseClipStripProps = {
	read width: number,
	read length: number,
	read from: number,
	read to: number,
	read at: number?,
	read thumbs: any,
	read change: any,
}
type UseClusterMapBubble = any
type UseClusterMapGroup = any
type UseClusterMapLink = any
type UseClusterMapProps = {
	read id: string,
	read groups: { UseClusterMapGroup },
	read links: { UseClusterMapLink }?,
	read selected: string?,
	read event: string?,
	read controls: boolean?,
	read height: number?,
}
type UseClusterMapDisc = any
type UseClusterMapFront = any
type UseClusterMapPlaced = any
type UseClusterMapLayout = any
type UseClusterMapView = any
type UseClusterMapState = any
type UseCodeViewProps = {
	read text: string?,
	read lines: { string }?,
	read start: number?,
	read highlight: { number }?,
	read numbers: boolean?,
	read path: string?,
	read language: string?,
	read height: number?,
	read grow: boolean?,
	read event: string?,
	read to: string?,
	read id: string?,
}
type UseCollapsibleProps = {
	read title: string,
	read open: boolean?,
	read summary: string?,
	read icon: string?,
	read toggle: any,
	read id: string?,
	read to: string?,
	read flat: boolean?,
	read [number]: any,
}
type UseCommandPaletteCommand = any
type UseCommandPaletteState = any
type UseCommandPaletteProps = {
	read id: string?,
	read open: boolean?,
	read commands: { UseCommandPaletteCommand }?,
	read placeholder: string?,
	read look: string?,
	read dismiss: any,
	read event: string?,
	read width: number?,
	read rows: number?,
	read empty: string?,
	read prefix: string?,
}
type UseCommandPaletteShape = any
type UseCommandPaletteRanked = any
type UseCommentCardProps = {
	read author: string,
	read action: string?,
	read age: string?,
	read seconds: number?,
	read body: string?,
	read location: string?,
	read locate: any,
	read badge: string?,
	read avatar: string?,
	read to: string?,
	read actions: { any }?,
	read reactions: { UseCommentCardReaction }?,
	read react: string?,
	read add_reaction: any,
	read picker: any,
	read picker_open: boolean?,
	read [number]: any,
}
type UseCommentCardReaction = any
type UseCommitGraphCommit = any
type UseCommitGraphProps = {
	read commits: { UseCommitGraphCommit },
	read select: any,
	read selected: string?,
	read row_height: number?,
	read compact: boolean?,
}
type UseCommitGraphSpot = any
type UseCommitGraphEdge = any
type UseComposerProps = {
	read id: string?,
	read value: string?,
	read placeholder: string?,
	read agent: string?,
	read icon: string?,
	read change: any,
	read submit: any,
	read attach: any,
	read send: any,
	read stop: any,
	read trailing: any,
	read actions: { any }?,
	read to: string?,
	read focus: boolean?,
	read multiline: boolean?,
	read disabled: boolean?,
	read reason: string?,
	read reason_icon: string?,
}
type UseConfirmProps = {
	read open: boolean?,
	read title: string,
	read message: string?,
	read detail: string?,
	read items: { any }?,
	read items_title: string?,
	read confirm: any,
	read cancel: any,
	read confirm_label: string?,
	read cancel_label: string?,
	read danger: boolean?,
	read icon: string?,
	read to: string?,
}
type UseConnectCardAsk = any
type UseConnectCardProps = { read asks: ({ UseConnectCardAsk } | false)?, read to: string? }
type UseContactHeaderProps = {
	read name: string,
	read detail: string?,
	read online: boolean?,
	read verified: boolean?,
	read avatar: string?,
	read color: string?,
	read changed: boolean?,
	read safety: any,
	read actions: { any }?,
	read to: string?,
}
type UseContactInspectorProps = {
	read chat: any,
	read close: any,
	read call_audio: any,
	read call_video: any,
	read toggle_mute: any,
	read toggle_pin: any,
	read toggle_archive: any,
	read open_safety: any,
	read set_disappearing: string?,
	read toggle_receipts: any,
	read block: any,
	read to: string?,
}
type UseContextMenuProps = {
	read open: boolean?,
	read context: any,
	read dismiss: any,
	read items: { any },
	read highlighted: any,
	read expanded: any,
	read expand: string?,
	read submenu_highlighted: any,
	read event: string?,
	read keys: { [string]: any }?,
	read width: number?,
	read side: string?,
	read align: string?,
	read to: string?,
	read [number]: any,
}
type UseContributionGraphProps = {
	read days: { number },
	read start: string,
	read thresholds: { number }?,
	read palette: { string }?,
	read color: string?,
	read empty: string?,
	read size: number?,
	read gap: number?,
	read week_start: string?,
	read weekdays: boolean?,
	read months: boolean?,
	read legend: boolean?,
	read noun: string?,
	read nouns: string?,
	read note: string?,
	read note_msg: any?,
	read selected: string?,
	read event: string?,
	read to: string?,
}
type UseConversationListConversation = any
type UseConversationListProps = {
	read list_id: string?,
	read reuse_rows: boolean?,
	read adaptive_time: boolean?,
	read pane_width: number?,
	read measured_width: number?,
	read action: string?,
	read conversations: { UseConversationListConversation },
	read selected: string?,
	read event: string?,
	read empty: string?,
	read to: string?,
}
type UseConversationListRowProps = any
type UseConversationListDependencies = any
type UseConversationListEntry = any
type UseCopyFieldProps = {
	read text: string,
	read label: string?,
	read copied: boolean?,
	read msg: any,
	read button: string?,
	read to: string?,
}
type UseCountBubbleProps = {
	read count: number,
	read max: number?,
	read tone: string?,
	read zero: boolean?,
	read tooltip: string?,
	read float: any,
}
type UseCountryCodeProps = { read code: string }
type UseCourseCardAction = any
type UseCourseCardProps = {
	read title: string,
	read eyebrow: string?,
	read meta: string?,
	read primary: UseCourseCardAction?,
	read secondary: UseCourseCardAction?,
	read progress: number?,
	read label: string?,
	read detail: string?,
	read bar: number?,
	read aside: any,
	read to: string?,
}
type UseCurveEditorPoint = any
type UseCurveEditorProps = {
	read points: { UseCurveEditorPoint },
	read change: any,
	read size: number?,
	read color: string?,
	read values: { number }?,
	read grid: number?,
	read id: string?,
	read disabled: boolean?,
}
type UseCurveEditorState = any
type UseDashboardCardProps = {
	read title: string,
	read icon: string?,
	read meta: any,
	read menu: any,
	read to: string?,
	read grow: boolean?,
	read padding: boolean?,
	read footer: any,
	read [number]: any,
}
type UseDateDividerProps = {
	read label: string?,
	read unread: boolean?,
	read tone: string?,
	read pill: boolean?,
	read align: string?,
	read msg: any,
	read to: string?,
}
type UseDatePickerPreset = any
type UseDatePickerProps = {
	read title: string?,
	read weeks: { any },
	read selected: string?,
	read weekdays: { string }?,
	read event: string?,
	read previous: any,
	read next: any,
	read today: any,
	read presets: { UseDatePickerPreset }?,
	read preset: string?,
	read presets_side: string?,
	read open: boolean?,
	read toggle: any,
	read dismiss: any,
	read value: string?,
	read placeholder: string?,
	read overdue: boolean?,
	read width: number?,
	read align: string?,
	read to: string?,
}
type UseDateTileProps = {
	read month: string,
	read day: string,
	read tone: string?,
	read size: string?,
}
type UseDayStripDay = any
type UseDayStripProps = {
	read days: { UseDayStripDay },
	read selected: string?,
	read event: string?,
	read to: string?,
}
type UseDecisionCardOption = any
type UseDecisionCardProps = {
	read id: string,
	read question: string,
	read from: string?,
	read age: string?,
	read why: string?,
	read after: string?,
	read options: { UseDecisionCardOption }?,
	read note: string?,
	read change: any,
	read event: string?,
	read to: string?,
}
type UseDiagramBoardItem = any
type UseDiagramBoardLayer = any
type UseDiagramBoardPage = any
type UseDiagramBoardProps = { read id: string, read pages: { UseDiagramBoardPage }?, read board: string? }
type UseDiagramBoardChange = any
type UseDiagramBoardRecord = any
type UseDiagramBoardRecords = any
type UseDiagramBoardGiven = any
type UseDiagramBoardTab = any
type UseDiagramBoardStep = any
type UseDiagramBoardState = any
type UseDiagramCardProps = {
	read diagram: any,
	read height: number?,
}
type UseDiagramShape = any
type UseDiagramLink = any
type UseDiagramProps = {
	read id: string,
	read shapes: { UseDiagramShape },
	read links: { UseDiagramLink }?,
	read selected: { string }?,
	read tool: string?,
	read version: number?,
}
type UseDiagramView = any
type UseDiagramDrag = any
type UseDiagramState = any
type UseDiagramBox = any
type UseDialogButton = any
type UseDialogProps = {
	read open: boolean?,
	read dismiss: any,
	read title: string?,
	read subtitle: string?,
	read icon: string?,
	read tone: string?,
	read size: string?,
	read width: number?,
	read height: number?,
	read place: string?,
	read backdrop: boolean?,
	read hint: boolean?,
	read plain: boolean?,
	read close: boolean?,
	read buttons: { UseDialogButton }?,
	read actions: { any }?,
	read note: string?,
	read submit: any,
	read keys: { [string]: any }?,
	read to: string?,
	read class: string?,
	read [number]: any,
}
type UseDictationProps = {
	read id: string?,
	read text: any,
	read failed: any,
	read listening: any,
	read engine: string?,
	read speech: any,
}
type UseDictationState = any
type UseDiffCountsProps = {
	read added: number?,
	read removed: number?,
	read files: number?,
	read size: string?,
	read zero: boolean?,
}
type UseDiffViewLine = any
type UseDiffViewHunk = any
type UseDiffViewProps = {
	read path: string?,
	read status: string?,
	read hunks: { UseDiffViewHunk },
	read split: boolean?,
	read collapsed: boolean?,
	read height: number?,
	read grow: boolean?,
	read header: boolean?,
	read event: string?,
	read to: string?,
	read actions: { any }?,
	read switch: string?,
}
type UseDmRowMember = any
type UseDmRowProps = {
	read name: string,
	read avatar: string?,
	read color: string?,
	read members: { UseDmRowMember }?,
	read presence: string?,
	read status_emoji: string?,
	read status_text: string?,
	read preview: string?,
	read time: string?,
	read selected: boolean?,
	read unread: boolean?,
	read muted: boolean?,
	read mentions: number?,
	read close: any,
	read close_tooltip: string?,
	read msg: any,
	read context: any,
	read to: string?,
	read tooltip: string?,
}
type UseDocumentCardProps = {
	read title: string,
	read text: string?,
	read date: string?,
	read lines: number?,
	read favorite: boolean?,
	read star: any?,
	read selected: boolean?,
	read msg: any?,
	read context: any?,
	read width: number?,
	read height: number?,
	read to: string?,
}
type UseDocumentRowProps = {
	read title: string,
	read excerpt: string?,
	read date: string?,
	read words: number?,
	read favorite: boolean?,
	read selected: boolean?,
	read lines: number?,
	read msg: any?,
	read context: any?,
	read to: string?,
}
type UseDotChartColumn = any
type UseDotChartProps = {
	read columns: { UseDotChartColumn },
	read max: number,
	read rows: number?,
	read ticks: { string }?,
	read labels: { string }?,
	read size: number?,
	read color: string?,
	read shade: string?,
}
type UseDropdownProps = {
	read open: boolean?,
	read label: string?,
	read accessibility_label: string?,
	read value: string?,
	read icon: string?,
	read options: { any },
	read selected: string?,
	read toggle: any,
	read dismiss: any,
	read event: string?,
	read highlighted: any,
	read expanded: any,
	read expand: string?,
	read submenu_highlighted: any,
	read keys: { [string]: any }?,
	read width: number?,
	read align: string?,
	read side: string?,
	read placeholder: string?,
	read disabled: boolean?,
	read to: string?,
	read chevron: string?,
	read trigger_width: number?,
	read max_height: number?,
	read plain: boolean?,
	read strong: boolean?,
}
type UseDropzoneProps = {
	read title: string?,
	read detail: string?,
	read icon: string?,
	read compact: boolean?,
	read drop: any,
	read browse: any,
	read to: string?,
	read width: number?,
	read height: number?,
}
type UseEmbedCardSite = any
type UseEmbedCardAuthor = any
type UseEmbedCardField = any
type UseEmbedCardProps = {
	read color: string?,
	read site: (string | UseEmbedCardSite)?,
	read author: UseEmbedCardAuthor?,
	read title: string?,
	read url: string?,
	read msg: any,
	read description: string?,
	read thumbnail: string?,
	read image: string?,
	read image_height: number?,
	read fields: { UseEmbedCardField }?,
	read footer: string?,
	read timestamp: string?,
	read dismiss: any,
	read width: number?,
	read to: string?,
	read [number]: any,
}
type UseEmojiPickerCustomEmoji = any
type UseEmojiPickerProps = {
	read recent: { string }?,
	read event: string?,
	read query: string?,
	read search: any,
	read id: string?,
	read focus: boolean?,
	read cancel: any,
	read columns: number?,
	read height: number?,
	read to: string?,
	read category: string?,
	read set_category: any,
	read custom: { UseEmojiPickerCustomEmoji }?,
	read skin_tone: string?,
	read set_skin_tone: any,
	read hovered: string?,
	read hover: any,
}
type UseEmojiPickerEmojiEntry = any
type UseEmojiPickerCategoryDef = any
type UseEmptyStateProps = {
	read icon: string?,
	read title: string,
	read message: string?,
	read action: string?,
	read msg: any,
	read to: string?,
}
type UseErrorStateProps = {
	read title: string?,
	read message: string?,
	read details: string?,
	read icon: string?,
	read retry: any,
	read retry_label: string?,
	read secondary: any,
	read block: boolean?,
	read retrying: boolean?,
	read to: string?,
}
type UseFeedFollowProps = { read id: string, read url: string }
type UseFeedReaderProps = {
	read id: string?,
	read compact: boolean?,
	read sidebar: boolean?,
	read follow: { any }?,
	read height: number?,
	read feeds: any,
	read to: string?,
}
type UseFeedReaderState = any
type UseFeedbackProps = {
	read open: boolean?,
	read dismiss: any,
	read id: string?,
	read value: string?,
	read text: string?,
	read placeholder: string?,
	read note: string?,
	read error: string?,
	read change: any,
	read send: any,
	read runs: { any }?,
	read diagrams: { any }?,
	read expanded: string?,
	read undo: boolean?,
	read follow: boolean?,
	read reply: string?,
	read actions: { any }?,
	read variants: any,
	read inspect: boolean?,
	read attached: { read element: string, read at: string?, read report: string? }?,
	read detach: any,
	read copy: any,
	read copied: boolean?,
	read inline: boolean?,
	read to: string?,
}
type UseFeedbackStatus = any
type UseFileCardProps = {
	read name: string,
	read src: string?,
	read detail: string?,
	read progress: number?,
	read layout: string?,
	read remove: any,
	read msg: any,
	read selected: boolean?,
	read to: string?,
	read width: number?,
}
type UseFileColumnsColumn = any
type UseFileColumnsProps = {
	read columns: { UseFileColumnsColumn },
	read id: string?,
	read event: string?,
	read to: string?,
	read width: number?,
	read reveal: any,
	read range: any,
	read icon: ((entry: any, lit: boolean) -> any)?,
	read row: ((row: any, entry: any, index: number, column: UseFileColumnsColumn) -> any)?,
	read after: any,
	read empty: string?,
	read class: string?,
}
type UseFileIconProps = {
	read name: string,
	read dir: boolean?,
	read open: boolean?,
}
type UseFilePreviewFile = any
type UseFilePreviewProps = { read file: UseFilePreviewFile?, read image: string?, read actions: { any }?, read height: number? }
type UseFilterBuilderCondition = any
type UseFilterBuilderField = any
type UseFilterBuilderProps = {
	read match: string?,
	read conditions: { UseFilterBuilderCondition }?,
	read fields: { UseFilterBuilderField },
	read open: string?,
	read to: string?,
}
type UseFilterDropdownOption = any
type UseFilterDropdownProps = {
	read icon: string?,
	read label: string?,
	read placeholder: string?,
	read options: { any },
	read selected: any,
	read multiple: boolean?,
	read any: string?,
	read open: boolean?,
	read toggle: any,
	read dismiss: any,
	read event: string?,
	read clear: any,
	read width: number?,
	read plain: boolean?,
	read to: string?,
}
type UseFindBarProps = {
	read id: string?,
	read value: string?,
	read placeholder: string?,
	read count: number?,
	read index: number?,
	read change: any,
	read event: string?,
	read closable: boolean?,
	read focus: boolean?,
	read replace: boolean?,
	read replacement: string?,
	read replace_change: any,
	read replace_one: any,
	read replace_all: any,
	read width: number?,
	read to: string?,
}
type UseFlowDiagramMeter = any
type UseFlowDiagramNode = any
type UseFlowDiagramLink = any
type UseFlowDiagramGroup = any
type UseFlowDiagramFlow = any
type UseFlowDiagramPoint = any
type UseFlowDiagramSize = any
type UseFlowDiagramStep = any
type UseFlowDiagramProps = {
	read nodes: { UseFlowDiagramNode },
	read links: { UseFlowDiagramLink }?,
	read groups: { UseFlowDiagramGroup }?,
	read flows: { UseFlowDiagramFlow }?,
	read columns: number?,
	read rows: number?,
	read time: number?,
	read speed: number?,
	read selected: string?,
	read event: string?,
	read to: string?,
	read size: string?,
	read height: number?,
}
type UseForecastChartBar = any
type UseForecastChartProps = {
	read bars: { UseForecastChartBar },
	read max: number,
	read floor: number?,
	read ticks: { string }?,
	read height: number?,
	read bar: number?,
	read event: string?,
	read to: string?,
}
type UseForgeAccountProps = {
	read forge: any,
	read brand: string?,
	read msg: any,
	read to: string?,
}
type UseForgePrProps = {
	read forge: any,
	read branch: string?,
	read pr: any,
	read changes: any,
	read brand: boolean?,
	read open: boolean?,
}
type UseForgeSignInProps = {
	read forge: any,
	read provider: string?,
	read done: any,
}
type UseFormGridRow = any
type UseFormGridProps = {
	read rows: { UseFormGridRow },
	read label_width: number?,
	read gap: number?,
}
type UseGanttDay = any
type UseGanttRow = any
type UseGanttProps = {
	read days: { UseGanttDay },
	read rows: { UseGanttRow },
	read deps: { any }?,
	read day_width: number?,
	read row_height: number?,
	read label_width: number?,
	read selected: string?,
	read event: string?,
	read move: string?,
	read resize: string?,
	read moving: any,
	read height: number?,
	read grow: boolean?,
	read to: string?,
}
type UseGanttSpan = any
type UseGhosttyTerminalProps = {
	read id: string?,
	read cwd: string?,
	read backend: string?,
	read exit: any,
	read shell: any,
	read style: any,
}
type UseGoalRowProps = {
	read title: string,
	read detail: string?,
	read status: string?,
	read tone: string?,
	read value: string,
	read of: string?,
	read progress: number?,
	read measure: string?,
	read note: string?,
	read effort: { number }?,
	read effort_note: string?,
	read who: string?,
	read ask: string?,
	read msg: any,
	read ask_msg: any,
	read to: string?,
	read narrow: boolean?,
}
type UseGroupHeaderProps = {
	read title: string,
	read id: string?,
	read count: (number | string)?,
	read status: string?,
	read icon: string?,
	read detail: string?,
	read collapsed: boolean?,
	read toggle: any,
	read add: any,
	read add_tooltip: string?,
	read actions: { any }?,
	read band: boolean?,
	read to: string?,
}
type UseGuideCardProps = {
	read title: string,
	read category: string?,
	read color: string?,
	read tint: string?,
	read icon: string?,
	read read: string?,
	read progress: number?,
	read done: boolean?,
	read new: boolean?,
	read selected: boolean?,
	read msg: any,
	read to: string?,
	read bar: number?,
}
type UseHeatGridProps = {
	read columns: { any },
	read rows: number?,
	read levels: number?,
	read size: number?,
	read gap: number?,
	read color: string?,
	read empty: string?,
	read spread: boolean?,
	read labels: { string }?,
	read tooltips: { string }?,
}
type UseHistogramChannel = any
type UseHistogramMarker = any
type UseHistogramProps = {
	read channels: { UseHistogramChannel },
	read width: number?,
	read height: number?,
	read max: number?,
	read log: boolean?,
	read markers: { UseHistogramMarker }?,
	read drag: any,
	read shade: boolean?,
	read to: string?,
}
type UseHuddleBarParticipant = any
type UseHuddleBarProps = {
	read channel: string,
	read status: ("connected" | "reconnecting" | "connecting")?,
	read status_label: string?,
	read quality: ("good" | "fair" | "poor")?,
	read latency: (number | string)?,
	read latency_tooltip: string?,
	read duration: string?,
	read participants: { UseHuddleBarParticipant }?,
	read max_avatars: number?,
	read muted: boolean?,
	read deafened: boolean?,
	read sharing: boolean?,
	read video: boolean?,
	read mute_msg: any,
	read deafen_msg: any,
	read share_msg: any,
	read video_msg: any,
	read expand_msg: any,
	read leave_msg: any,
	read channel_msg: any,
	read actions: { any }?,
	read to: string?,
}
type UseIconButtonProps = {
	read icon: string,
	read tooltip: string?,
	read msg: any,
	read command: any,
	read hold: any,
	read context: any,
	read variant: string?,
	read size: string?,
	read active: boolean?,
	read badge: any,
	read disabled: boolean?,
	read tone: string?,
	read to: string?,
	read asks: (string | false)?,
}
type UseImageViewerProps = {
	read src: string,
	read zoom: number?,
	read center: { number }?,
	read change: any,
	read to: string?,
	read overlay: { any }?,
	read controls: boolean?,
	read min: number?,
	read max: number?,
	read width: number?,
	read height: number?,
	read id: string?,
}
type UseImageViewerState = any
type UseInsightNoteProps = {
	read label: string?,
	read icon: string?,
	read text: string,
	read link: string?,
	read after: string?,
	read msg: any,
	read to: string?,
}
type UseInviteCardProps = {
	read link: string,
	read qr: string?,
	read seconds: number?,
	read total: number?,
	read title: string?,
	read detail: string?,
	read copied: boolean?,
	read copy: any,
	read renew: any,
	read size: number?,
	read to: string?,
}
type UseJumpToPresentProps = {
	read mode: string?,
	read count: number?,
	read since: string?,
	read label: string?,
	read jump: any,
	read msg: any,
	read jump_label: string?,
	read mark_read: any,
	read mark_read_label: string?,
	read dismiss: any,
	read floating: boolean?,
	read to: string?,
}
type UseKanbanColumnProps = {
	read title: string,
	read color: string?,
	read count: number?,
	read total: string?,
	read add: any,
	read add_label: string?,
	read to: string?,
	read width: number?,
	read accept: any,
	read over: boolean?,
	read marker: number?,
	read fly: { string }?,
	read [number]: any,
}
type UseKbdProps = {
	read keys: any,
	read small: boolean?,
	read plain: boolean?,
}
type UseKeyHintsHint = any
type UseKeyHintsProps = {
	read hints: { UseKeyHintsHint },
	read caps: boolean?,
	read separator: string?,
	read justify: string?,
}
type UseKeyValuesProps = {
	read rows: { { string } },
	read width: number?,
}
type UseKpiCellProps = {
	read title: string,
	read value: string,
	read icon: string?,
	read tint: string?,
	read delta: string?,
	read good: boolean?,
	read caption: string?,
	read menu: any,
	read to: string?,
}
type UseKpiMeterSegment = any
type UseKpiMeterLegend = any
type UseKpiMeterProps = {
	read title: string,
	read value: string,
	read caption: string?,
	read caption_color: string?,
	read dot: string?,
	read mono: boolean?,
	read segments: { UseKpiMeterSegment }?,
	read legend: { UseKpiMeterLegend }?,
	read width: number?,
	read msg: any,
	read to: string?,
}
type UseLevelRowProps = {
	read label: string,
	read value: string?,
	read fraction: number,
	read color: string?,
	read end_color: string?,
	read width: number?,
	read label_width: number?,
	read height: number?,
	read tooltip: string?,
	read msg: any?,
	read to: string?,
}
type UseLightboxPicture = any
type UseLightboxProps = {
	read open: boolean?,
	read dismiss: any,
	read pictures: { UseLightboxPicture }?,
	read index: number?,
	read event: string?,
	read zoom: number?,
	read center: any,
	read change: any,
	read to: string?,
}
type UseLineChartSeries = any
type UseLineChartProps = {
	read labels: { string },
	read series: { UseLineChartSeries },
	read bars: { number }?,
	read max: number,
	read min: number?,
	read ticks: { string }?,
	read width: number?,
	read height: number?,
	read selected: number?,
	read card: any,
	read card_width: number?,
	read tips: { string }?,
	read event: string?,
	read to: string?,
}
type UseListRow = any
type UseListProps = {
	read rows: { UseListRow },
	read selected: string?,
	read to: string?,
}
type UseListingCardProps = { read id: string?, read source: string?, read board: string?, read made: any, read items: { any }?, read searches: { any }?, read pick: any, read look: string?, read full: boolean?, read words: any }
type UseListingCardState = any
type UseListingComfortableProps = { read held: any, read state: any, read rows: { any }, read open: any, read width: number, read words: any, read name: string?, read refresh: boolean? }
type UseListingConsoleProps = { read held: any, read state: any, read rows: { any }, read open: any, read width: number, read words: any, read name: string?, read refresh: boolean? }
type UseListingProps = {
	read id: string?,
	read source: string?,
	read items: { any }?,
	read message: any,
	read saved: any,
	read searches: { any }?,
	read hits: { any }?,
	read first: number?,
	read last: number?,
	read full: boolean?,
	read pick: any,
	read look: string?,
	read words: any,
	read empty: { read title: string, read message: string?, read icon: string?, read busy: boolean? }?,
	read refresh: boolean?,
}
type UseListingState = any
type UseLoadingProps = {
	read text: string?,
	read detail: string?,
	read block: boolean?,
	read skeleton: boolean?,
	read count: number?,
	read widths: { number }?,
}
type UseMachineScreenStream = any
type UseMachineScreenState = any
type UseMachineScreenProps = {
	read id: string?,
	read name: string?,
	read host: string?,
	read compact: boolean?,
	read expand: any,
	read title: string?,
	read control: boolean?,
	read fps: number?,
	read change: any,
	read width: number?,
	read height: number?,
}
type UseMailRowTag = any
type UseMailRowProps = {
	read from: string,
	read subject: string?,
	read preview: string?,
	read time: string?,
	read account: string?,
	read unread: boolean?,
	read count: number?,
	read starred: boolean?,
	read star: any,
	read attachment: boolean?,
	read tag: UseMailRowTag?,
	read avatar: string?,
	read color: string?,
	read selected: boolean?,
	read msg: any,
	read context: any,
	read to: string?,
}
type UseMarkdownEditorMode = any
type UseMarkdownEditorScrollAt = any
type UseMarkdownEditorState = any
type UseMarkdownEditorProps = {
	read path: string?,
	read root: string?,
	read text: string?,
	read mode: string?,
	read id: string?,
}
type UseMarkdownProps = {
	read text: string?,
	read tone: Tone?,
	read link: any,
	read tooltips: { [string]: string }?,
	read to: string?,
	read grow: boolean?,
	read scroll: boolean?,
	read max_width: number?,
	read lines: number?,
	read images: boolean?,
	read image: any,
	read outline: any,
	read section: any,
	read reveal: { read at: number, read seq: number? }?,
	read find: string?,
	read find_index: number?,
	read found: any,
	read stream: boolean?,
	read scrolled: any,
	read scroll_at: { read fraction: number, read seq: number? }?,
}
type UseMediaGridMediaItem = any
type UseMediaGridProps = {
	read items: { UseMediaGridMediaItem },
	read width: number?,
	read height: number?,
	read gap: number?,
	read msg: any,
	read reveal: any,
	read revealed: { [number]: boolean }?,
	read to: string?,
}
type UseMemberListMember = any
type UseMemberListGroup = any
type UseMemberListProps = {
	read title: string?,
	read groups: { UseMemberListGroup }?,
	read members: { UseMemberListMember }?,
	read collapsed: { [string]: boolean }?,
	read selected: string?,
	read query: string?,
	read search: any,
	read search_cancel: any,
	read search_id: string?,
	read search_placeholder: string?,
	read select_event: string?,
	read context_event: string?,
	read toggle_event: string?,
	read invite: any,
	read invite_label: string?,
	read compact: boolean?,
	read ring_color: string?,
	read width: number?,
	read grow: boolean?,
	read to: string?,
}
type UseMemberRowProps = {
	read name: string,
	read handle: string?,
	read src: string?,
	read avatar_color: string?,
	read avatar_shape: string?,
	read status: string?,
	read color: string?,
	read badge: string?,
	read badge_tone: string?,
	read emoji: string?,
	read status_text: string?,
	read activity: string?,
	read size: string?,
	read selected: boolean?,
	read dim_offline: boolean?,
	read ring_color: string?,
	read msg: any,
	read context: any,
	read to: string?,
	read tooltip: string?,
	read actions: { any }?,
}
type UseMemoriesMemory = any
type UseMemoriesProps = {
	read id: string?,
	read bare: boolean?,
	read memories: any?,
	read titles: { [string]: string }?,
	read name: string?,
	read room: { read width: number, read height: number }?,
	read opened: any,
	read closed: any,
	read learn: any,
	read to: string?,
}
type UseMemoriesState = any
type UseMemoryFindProps = { read id: string?, read ask: any, read to: string? }
type UseMemoryLinesProps = { read id: string?, read calls: { any }, read memories: any?, read to: string? }
type UseMemoryLinesState = any
type UseMentionChipProps = {
	read kind: string?,
	read label: string,
	read highlight: boolean?,
	read icon: string?,
	read avatar: string?,
	read prefix: boolean?,
	read msg: any,
	read tooltip: string?,
	read to: string?,
}
type UseMentionFieldPerson = any
type UseMentionFieldProps = {
	read id: string,
	read value: string?,
	read caret: number?,
	read people: { UseMentionFieldPerson }?,
	read change: any,
	read submit: any,
	read blur: any,
	read placeholder: string?,
	read multiline: boolean?,
	read rows: number?,
	read max_rows: number?,
	read highlighted: number?,
	read event: string?,
	read dismiss: any,
	read most: number?,
	read width: number?,
	read grow: boolean?,
	read focus: boolean?,
	read to: string?,
	read trigger: string?,
	read heading: string?,
}
type UseMenuItem = any
type UseMenuProps = {
	read items: { any },
	read max_height: number?,
	read highlighted: any,
	read event: string?,
	read expanded: any,
	read expand: string?,
	read submenu_highlighted: any,
	read submenu_width: number?,
	read to: string?,
}
type UseMessageActionsProps = {
	read quick_reactions: { string }?,
	read react: string?,
	read add_reaction: any,
	read picker: any,
	read picker_open: boolean?,
	read picker_dismiss: any,
	read reply: any,
	read forward: any,
	read bookmark: any,
	read bookmarked: boolean?,
	read pin: any,
	read pinned: boolean?,
	read edit: any,
	read delete: any,
	read more: any,
	read more_items: { any }?,
	read more_open: boolean?,
	read more_dismiss: any,
	read more_event: string?,
	read extra: { any }?,
	read to: string?,
}
type UseMessageHeaderProps = {
	read subject: string?,
	read from: string,
	read email: string?,
	read recipients: any,
	read cc: any,
	read date: string?,
	read avatar: string?,
	read color: string?,
	read actions: { any }?,
	read sender: any,
	read to: string?,
	read [number]: any,
}
type UseMessageRequestBarProps = {
	read name: string,
	read detail: string?,
	read accept: any,
	read block: any,
	read delete: any,
	read accept_label: string?,
	read to: string?,
}
type UseMessageRowReplyTo = any
type UseMessageRowThreadInfo = any
type UseMessageRowProps = {
	read id: string?,
	read author: string,
	read avatar: string?,
	read avatar_color: string?,
	read avatar_shape: string?,
	read color: string?,
	read badge: string?,
	read badge_tone: string?,
	read author_msg: any,
	read time: string?,
	read short_time: string?,
	read time_tooltip: string?,
	read body: string?,
	read markdown: boolean?,
	read streaming: boolean?,
	read link: any,
	read tooltips: { [string]: string }?,
	read compact: boolean?,
	read edited: (boolean | string)?,
	read pinned: (boolean | string)?,
	read bookmarked: boolean?,
	read mentioned: boolean?,
	read reply_to: UseMessageRowReplyTo?,
	read editing: boolean?,
	read edit_value: string?,
	read edit_change: any,
	read edit_save: any,
	read edit_cancel: any,
	read status: string?,
	read retry: any,
	read seen_by: { any }?,
	read reactions: { any }?,
	read react: string?,
	read add_reaction: any,
	read picker: any,
	read picker_open: boolean?,
	read picker_dismiss: any,
	read thread: UseMessageRowThreadInfo?,
	read actions: any,
	read hovered: boolean?,
	read selected: boolean?,
	read pointer: any,
	read hover: boolean?,
	read context: any,
	read to: string?,
	read [number]: any,
}
type UseMessageThreadReply = any
type UseMessageThreadMessage = any
type UseMessageThreadProps = {
	read messages: { UseMessageThreadMessage },
	read contact: string?,
	read retry: any,
	read reply: any,
	read pending: string?,
	read to: string?,
}
type UseMeterProps = {
	read value: number,
	read width: number?,
	read warn: number?,
	read label: string?,
	read percent: boolean?,
}
type UseMetricProps = {
	read label: string,
	read value: string,
	read note: string?,
	read tone: string?,
	read size: string?,
}
type UseMiniBarsBar = any
type UseMiniBarsProps = {
	read bars: { UseMiniBarsBar },
	read highlight: number?,
	read height: number?,
	read bar: number?,
}
type UseMockupsVariant = any
type UseMockupsProps = {
	read ask: string?,
	read variants: { UseMockupsVariant },
	read file: string?,
	read width: number?,
}
type UseMonthGridDay = any
type UseMonthGridProps = {
	read weeks: { { UseMonthGridDay } },
	read selected: string?,
	read weekdays: { string }?,
	read event: string?,
	read to: string?,
}
type UseNavButtonsProps = {
	read can_back: boolean?,
	read can_forward: boolean?,
	read back: any,
	read forward: any,
	read small: boolean?,
	read to: string?,
}
type UseNoteCardProps = {
	read id: any,
	read number: number?,
	read location: string?,
	read text: string,
	read selected: boolean?,
	read event: string?,
	read remove: string?,
	read to: string?,
}
type UseNoticeProps = {
	read id: any,
	read tone: string?,
	read icon: string?,
	read title: string?,
	read text: string?,
	read action: any,
	read dismiss: any,
	read foldable: boolean?,
	read expanded: boolean?,
	read toggle: any,
	read to: string?,
	read [number]: any,
}
type UseNotificationDrawerItem = any
type UseNotificationDrawerFilter = any
type UseNotificationDrawerProps = {
	read open: boolean?,
	read items: { UseNotificationDrawerItem }?,
	read filter: string?,
	read filters: { UseNotificationDrawerFilter }?,
	read title: string?,
	read width: number?,
	read top: number?,
	read backdrop: boolean?,
	read dismiss: any,
	read mark_read: any,
	read mark_read_label: string?,
	read event: string?,
	read remove: any,
	read empty: string?,
	read to: string?,
}
type UseNumberFieldProps = {
	read value: number,
	read change: any,
	read min: number?,
	read max: number?,
	read step: number?,
	read speed: number?,
	read decimals: number?,
	read label: string?,
	read unit: string?,
	read width: number?,
	read buttons: boolean?,
	read id: string?,
	read disabled: boolean?,
	read to: string?,
}
type UseNumberedListProps = {
	read items: { string },
	read start: number?,
}
type UseOnboardingPage = any
type UseOnboardingProps = {
	read open: boolean?,
	read title: string?,
	read icon: string?,
	read badge: string?,
	read pages: { UseOnboardingPage }?,
	read current: number?,
	read back: any,
	read next: any,
	read done: any,
	read dismiss: any,
	read event: string?,
	read done_label: string?,
	read width: number?,
	read to: string?,
	read [number]: any,
}
type UseOutlineHeading = any
type UseOutlineProps = {
	read headings: { UseOutlineHeading }?,
	read current: number?,
	read event: string?,
	read indent: number?,
	read depth: number?,
	read empty: string?,
	read to: string?,
}
type UsePageProps = {
	read title: string,
	read subtitle: string?,
	read icon: string?,
	read actions: { any }?,
	read width: number?,
	read footer: any,
	read height: number?,
	read [number]: any,
}
type UsePagerProps = {
	read count: number,
	read page: number,
	read back: any,
	read next: any,
	read back_label: string?,
	read next_label: string?,
	read event: string?,
	read to: string?,
}
type UsePaginationProps = {
	read page: number,
	read total: number,
	read per_page: number?,
	read noun: string?,
	read summary: boolean?,
	read window: number?,
	read ellipsis: boolean?,
	read event: string?,
	read sizes: { number }?,
	read size_open: boolean?,
	read size_toggle: any,
	read size_dismiss: any,
	read size_event: string?,
	read size_label: string?,
	read to: string?,
}
type UsePaneFrameProps = {
	read title: string,
	read icon: string?,
	read subtitle: string?,
	read status: string?,
	read focused: boolean?,
	read zoomed: boolean?,
	read movable: boolean?,
	read header: string?,
	read focus: any,
	read split_right: any,
	read split_down: any,
	read float_pane: any,
	read zoom: any,
	read close: any,
	read carry: any,
	read carry_on: string?,
	read carry_label: string?,
	read carry_end: any,
	read accept: any,
	read drop_zone: string?,
	read actions: { any }?,
	read leading: { any }?,
	read menu: any,
	read click_focus: boolean?,
	read to: string?,
	read height: number?,
	read [number]: any,
}
type UsePeoplePickerPerson = any
type UsePeoplePickerProps = {
	read label: string?,
	read selected: { UsePeoplePickerPerson }?,
	read id: string?,
	read value: string?,
	read placeholder: string?,
	read change: any,
	read submit: any,
	read focus: boolean?,
	read keys: { [string]: any }?,
	read suggestions: { UsePeoplePickerPerson }?,
	read highlighted: number?,
	read open: boolean?,
	read pick: string?,
	read remove: string?,
	read dismiss: any,
	read max: number?,
	read show_selected: boolean?,
	read trailing: { any }?,
	read width: number?,
	read grow: boolean?,
	read to: string?,
}
type UsePickerOption = any
type UsePickerProps = {
	read options: { any },
	read selected: any,
	read multiple: boolean?,
	read open: boolean?,
	read toggle: any,
	read dismiss: any,
	read event: string?,
	read query: string?,
	read search: any,
	read id: string?,
	read create: any,
	read highlighted: string?,
	read highlight: string?,
	read keys: { [string]: any }?,
	read placeholder: string?,
	read icon: string?,
	read empty: string?,
	read width: number?,
	read align: string?,
	read trigger: any,
	read to: string?,
}
type UsePillTabsItem = any
type UsePillTabsProps = {
	read items: { UsePillTabsItem },
	read selected: string?,
	read event: string?,
	read width: number?,
	read size: number?,
	read to: string?,
}
type UsePillProps = {
	read label: string,
	read icon: string?,
	read tone: string?,
	read color: string?,
	read size: string?,
	read msg: any,
	read to: string?,
	read tooltip: string?,
}
type UsePinnedBannerProps = {
	read sender: string?,
	read text: string,
	read label: string?,
	read jump: any,
	read unpin: any,
	read to: string?,
}
type UsePixelIconProps = {
	read pattern: { string },
	read colors: { string },
	read size: number?,
	read mirror: boolean?,
	read tooltip: string?,
}
type UsePlayerTransportProps = {
	read version: number?,
	read state: string?,
	read position: number?,
	read duration: number?,
	read sample_rate: number?,
	read title: string?,
	read code: string?,
	read commands: { [string]: boolean }?,
	read compact: boolean?,
	read detached: boolean?,
	read hidden: boolean?,
	read pause_msg: any,
	read resume_msg: any,
	read seek_msg: any,
	read seek_back_msg: any,
	read seek_forward_msg: any,
	read stop_msg: any,
	read detach_msg: any,
	read toggle_visibility_msg: any,
	read close_msg: any,
	read to: string?,
}
type UsePollCardVoter = any
type UsePollCardOption = any
type UsePollCardProps = {
	read question: string,
	read subtitle: string?,
	read options: { UsePollCardOption },
	read multiple: boolean?,
	read anonymous: boolean?,
	read closed: boolean?,
	read show_results: boolean?,
	read total_votes: number?,
	read remaining: string?,
	read event: string?,
	read end_poll: any,
	read toggle_results: any,
	read width: number?,
	read to: string?,
}
type UsePrBadgeProps = {
	read number: number | string,
	read kind: string?,
	read tone: string?,
	read icon: string?,
	read checks: string?,
	read label: string?,
	read tooltip: string?,
	read msg: any,
	read to: string?,
}
type UsePrRowProps = {
	read number: number | string,
	read kind: string?,
	read title: string,
	read tone: string?,
	read draft: boolean?,
	read branch: string?,
	read target: string?,
	read author: string?,
	read age: string?,
	read seconds: number?,
	read checks: string?,
	read added: number?,
	read removed: number?,
	read comments: number?,
	read labels: { string }?,
	read selected: boolean?,
	read event: string?,
	read to: string?,
	read msg: any,
	read context: any,
}
type UsePresenceDotProps = {
	read status: string?,
	read size: string?,
	read ring: boolean?,
	read ring_color: string?,
	read chip: boolean?,
	read label: string?,
	read emoji: string?,
	read text: string?,
	read tooltip: string?,
}
type UsePriorityIconProps = {
	read priority: string?,
	read size: number?,
	read tooltip: string?,
	read label: (string | boolean)?,
}
type UseProfileCardRole = any
type UseProfileCardProps = {
	read name: string,
	read handle: string?,
	read pronouns: string?,
	read title: string?,
	read department: string?,
	read bio: string?,
	read src: string?,
	read avatar_color: string?,
	read color: string?,
	read badge: string?,
	read badge_tone: string?,
	read status: string?,
	read status_emoji: string?,
	read status_text: string?,
	read local_time: string?,
	read location: string?,
	read email: string?,
	read banner: boolean?,
	read banner_color: string?,
	read banner_src: string?,
	read banner_height: number?,
	read roles: { UseProfileCardRole }?,
	read actions: { any }?,
	read message_msg: any,
	read call_msg: any,
	read profile_msg: any,
	read quick_message: boolean?,
	read input_id: string?,
	read input_value: string?,
	read input_placeholder: string?,
	read input_change: any,
	read input_submit: any,
	read bordered: boolean?,
	read width: number?,
	read grow: boolean?,
	read to: string?,
}
type UseProgressStackSegment = any
type UseProgressStackProps = {
	read segments: { UseProgressStackSegment },
	read total: number,
	read width: number?,
	read marker: { read value: number, read label: string }?,
	read labels: { string }?,
	read ticks: number?,
}
type UseProgressProps = {
	read value: number?,
	read busy: boolean?,
	read label: string?,
	read detail: string?,
	read tone: string?,
	read width: number?,
	read height: number?,
	read percent: boolean?,
	read class: string?,
	read style: Style?,
}
type UseProjectCardProps = {
	read name: string,
	read icon: string?,
	read color: string?,
	read description: string?,
	read status: string?,
	read tone: string?,
	read status_color: string?,
	read starred: boolean?,
	read star: any,
	read progress: number?,
	read tasks: string?,
	read due: string?,
	read updated: string?,
	read people: { any }?,
	read selected: boolean?,
	read msg: any,
	read context: any,
	read to: string?,
	read width: number?,
}
type UseProseEditorProps = {
	read id: string?,
	read value: string?,
	read placeholder: string?,
	read change: any?,
	read submit: any?,
	read keys: { [string]: any }?,
	read to: string?,
	read dim: ("sentence" | "paragraph")?,
	read typewriter: boolean?,
	read markdown: boolean?,
	read mono: boolean?,
	read size: ("normal" | "large" | "title")?,
	read measure: number?,
	read focus: boolean?,
}
type UseQrCodeProps = {
	read text: string,
	read level: string?,
	read size: number?,
	read mask: number?,
	read tooltip: string?,
}
type UseQrCodeGrid = any
type UseQrCodeDrawn = any
type UseRadioGroupOption = any
type UseRadioGroupProps = {
	read options: { UseRadioGroupOption },
	read selected: string?,
	read horizontal: boolean?,
	read event: string?,
	read to: string?,
}
type UseRailItem = any
type UseRailProps = {
	read items: { UseRailItem },
	read selected: string?,
	read event: string?,
	read to: string?,
	read header: { any }?,
	read footer: { any }?,
	read height: number?,
	read fill: boolean?,
}
type UseRatioRowProps = {
	read label: string,
	read count: string?,
	read percent: string?,
	read icon: string?,
	read leading: any,
	read share: number?,
	read color: string?,
	read width: number?,
	read msg: any,
	read to: string?,
}
type UseReactionBarReaction = any
type UseReactionBarProps = {
	read reactions: { UseReactionBarReaction }?,
	read react: string?,
	read add_reaction: any,
	read picker: any,
	read picker_open: boolean?,
	read dismiss: any,
	read recent: { string }?,
	read size: string?,
	read to: string?,
}
type UseRecipientFieldRecipient = any
type UseRecipientFieldProps = {
	read label: string?,
	read recipients: { any }?,
	read id: string?,
	read value: string?,
	read placeholder: string?,
	read change: any,
	read submit: any,
	read focus: boolean?,
	read keys: { [string]: any }?,
	read suggestions: { any }?,
	read highlighted: number?,
	read pick: string?,
	read remove: string?,
	read dismiss: any,
	read trailing: { any }?,
	read width: number?,
	read to: string?,
}
type UseReconnectingProps = {
	read open: boolean?,
	read host: string?,
	read title: string?,
	read reason: string?,
	read status: string?,
	read retry: any,
	read retry_label: string?,
	read secondary: any,
	read dismiss: any,
	read icon: string?,
	read to: string?,
}
type UseRecordCardProps = {
	read title: string,
	read detail: string?,
	read icon: string?,
	read tone: string?,
	read msg: any,
	read to: string?,
}
type UseRelativeTimeProps = {
	read seconds: number,
	read compact: boolean?,
	read prefix: string?,
	read tooltip: string?,
	read size: string?,
}
type UseReleaseNotesHighlight = any
type UseReleaseNotesProps = {
	read version: string,
	read date: string?,
	read name: string?,
	read badge: string?,
	read summary: string?,
	read highlights: { UseReleaseNotesHighlight }?,
	read fixes: { string }?,
	read fixes_title: string?,
	read collapsed: boolean?,
	read toggle: any,
	read id: any,
	read to: string?,
}
type UseRichTextPart = any
type UseRichTextProps = {
	read parts: { any },
	read size: string?,
	read to: string?,
}
type UseRichThreadProps = {
	read messages: { any },
	read is_group: boolean?,
	read disappearing: string?,
	read map_enabled: boolean?,
	read hovered_id: string?,
	read revealed: { [string]: { [number]: boolean } }?,
	read on_reply: string?,
	read on_edit: string?,
	read on_delete: string?,
	read on_pin: string?,
	read on_react: string?,
	read on_retry: string?,
	read on_audio_toggle: string?,
	read on_audio_seek: string?,
	read on_audio_speed: string?,
	read on_audio_transcript: string?,
	read on_vote: string?,
	read to: string?,
	read provider: string?,
}
type UseRouteMapStop = any
type UseRouteMapLeg = any
type UseRouteMapProps = {
	read stops: { UseRouteMapStop },
	read legs: { UseRouteMapLeg }?,
	read provider: string?,
	read key: string?,
	read travel: string?,
	read marker: string?,
	read selected: number?,
	read zoom: number?,
	read event: string?,
	read routed: any,
	read height: number?,
	read grow: boolean?,
	read to: string?,
}
type UseRunCommandProps = {
	read id: string?,
	read open: boolean?,
	read title: string,
	read why: string?,
	read command: string,
	read verb: string?,
	read step: string?,
	read state: string?,
	read dismiss: any,
	read shell: any,
	read exit: any,
	read [number]: any,
}
type UseSafetyNumberProps = {
	read name: string,
	read number: string,
	read qr: string?,
	read verified: boolean?,
	read changed: boolean?,
	read verify: any,
	read unverify: any,
	read scan: any,
	read size: number?,
	read to: string?,
}
type UseSearchFieldProps = {
	read id: string?,
	read value: string?,
	read placeholder: string?,
	read change: any,
	read submit: any,
	read cancel: any,
	read previous: any,
	read next: any,
	read to: string?,
	read focus: boolean?,
	read blur: any,
	read width: number?,
	read grow: boolean?,
	read icon: any,
	read shortcut: any,
}
type UseSearchResultsFilterToken = any
type UseSearchResultsQuickFilter = any
type UseSearchResultsReaction = any
type UseSearchResultsAttachment = any
type UseSearchResultsResult = any
type UseSearchResultsProps = {
	read id: string?,
	read title: string?,
	read query: string?,
	read placeholder: string?,
	read tokens: { UseSearchResultsFilterToken }?,
	read quick_filters: { UseSearchResultsQuickFilter }?,
	read filter_menu_open: boolean?,
	read filter_menu_toggle: any,
	read filter_menu_dismiss: any,
	read filter_options: { any }?,
	read results: { UseSearchResultsResult }?,
	read total: number?,
	read sort: string?,
	read sort_open: boolean?,
	read sort_toggle: any,
	read sort_dismiss: any,
	read loading: boolean?,
	read loading_text: string?,
	read has_more: boolean?,
	read loading_more: boolean?,
	read page: number?,
	read per_page: number?,
	read change: any,
	read submit: any,
	read clear: any,
	read remove_token: string?,
	read add_filter: string?,
	read sort_event: string?,
	read jump: string?,
	read load_more: any,
	read page_event: string?,
	read close: any,
	read empty_title: string?,
	read empty_message: string?,
	read empty_action: string?,
	read empty_msg: any,
	read width: number?,
	read height: number?,
	read grow: boolean?,
	read focus: boolean?,
	read to: string?,
}
type UseSectionProps = {
	read title: string,
	read [number]: any,
}
type UseSegmentedOption = any
type UseSegmentedProps = {
	read options: { UseSegmentedOption },
	read selected: string?,
	read event: string?,
	read small: boolean?,
	read grow: boolean?,
	read to: string?,
}
type UseSelectionToolbarProps = {
	read [number]: any,
	read field: string,
	read selected: number?,
	read tools: { string }?,
	read side: any,
}
type UseSelfDockProps = {
	read name: string,
	read handle: string?,
	read src: string?,
	read avatar_color: string?,
	read avatar_shape: string?,
	read status: string?,
	read emoji: string?,
	read status_text: string?,
	read status_active: boolean?,
	read status_msg: any,
	read status_tooltip: string?,
	read msg: any,
	read muted: boolean?,
	read mute_msg: any,
	read deafened: boolean?,
	read deafen_msg: any,
	read settings_msg: any,
	read actions: { any }?,
	read ring_color: string?,
	read width: number?,
	read grow: boolean?,
	read to: string?,
}
type UseSeriesChartSeries = any
type UseSeriesChartLabel = any
type UseSeriesChartBand = any
type UseSeriesChartProps = {
	read series: { UseSeriesChartSeries },
	read width: number?,
	read height: number?,
	read min: number?,
	read max: number?,
	read ticks: { string }?,
	read labels: { UseSeriesChartLabel }?,
	read titles: { string }?,
	read unit: string?,
	read pinned: number?,
	read event: string?,
	read to: string?,
	read legend: boolean?,
	read bands: { UseSeriesChartBand }?,
}
type UseSettingsNavItem = any
type UseSettingsNavGroup = any
type UseSettingsNavProps = {
	read groups: { UseSettingsNavGroup },
	read selected: string?,
	read title: string?,
	read subtitle: string?,
	read search: any,
	read footer: any,
	read event: string?,
	read width: number?,
	read scroll: boolean?,
	read height: number?,
	read to: string?,
}
type UseSettingsPageRow = any
type UseSettingsPageSection = any
type UseSettingsPageProps = {
	read nav: any,
	read title: string?,
	read subtitle: string?,
	read sections: { UseSettingsPageSection }?,
	read status: string?,
	read state: string?,
	read buttons: { any }?,
	read height: number?,
	read to: string?,
	read [number]: any,
}
type UseSettingsRowProps = {
	read title: string,
	read description: string?,
	read tag: string?,
	read tag_tone: string?,
	read disabled: boolean?,
	read reason: string?,
	read stacked: boolean?,
	read border: boolean?,
	read [number]: any,
}
type UseShareBarShare = any
type UseShareBarProps = {
	read shares: { UseShareBarShare },
	read width: number?,
	read height: number?,
}
type UseSharedPageStep = any
type UseSharedPagePage = any
type UseSharedPageProps = {
	read id: string?,
	read url: string?,
	read profile: string?,
	read page: UseSharedPagePage?,
	read navigate: any,
	read agent: string?,
	read at: { read x: number, read y: number }?,
	read paused: boolean?,
	read pause: any,
	read close: any,
	read steps: { UseSharedPageStep }?,
	read event: string?,
}
type UseSheetProps = {
	read open: boolean?,
	read dismiss: any,
	read side: string?,
	read title: string?,
	read subtitle: string?,
	read icon: string?,
	read width: number?,
	read height: number?,
	read backdrop: boolean?,
	read actions: { any }?,
	read footer: any,
	read keys: { [string]: any }?,
	read to: string?,
	read [number]: any,
}
type UseShortcutFieldProps = {
	read id: string?,
	read value: string?,
	read recording: boolean?,
	read event: string?,
	read clearable: boolean?,
	read placeholder: string?,
	read width: number?,
	read to: string?,
	read accessibility_label: string?,
}
type UseShortcutsItem = any
type UseShortcutsGroup = any
type UseShortcutsProps = {
	read open: boolean?,
	read dismiss: any,
	read title: string?,
	read subtitle: string?,
	read groups: { UseShortcutsGroup },
	read columns: number?,
	read search: any,
	read note: string?,
	read width: number?,
	read height: number?,
	read inline: boolean?,
	read to: string?,
}
type UseSideNavItem = any
type UseSideNavSection = any
type UseSideNavAccount = any
type UseSideNavProps = {
	read collapsed: boolean?,
	read selected: string?,
	read sections: { UseSideNavSection }?,
	read footer: { UseSideNavItem }?,
	read account: UseSideNavAccount?,
	read header: any,
	read toggle: any,
	read event: string?,
	read to: string?,
	read stagger: number?,
	read height: number?,
}
type UseSidePanelsProps = {
	read id: string?,
	read sidebar: any,
	read list: any,
	read main: any,
	read left: boolean?,
	read middle: boolean?,
	read sidebar_size: number?,
	read list_size: number?,
	read height: number?,
}
type UseSidebarSectionProps = {
	read title: string,
	read count: (number | string)?,
	read collapsed: boolean?,
	read toggle: any,
	read id: string?,
	read to: string?,
	read actions: { any }?,
	read fixed: boolean?,
	read [number]: any,
}
type UseSidebarSection = any
type UseSidebarFooterItem = any
type UseSidebarProps = {
	read header: any,
	read sections: { UseSidebarSection }?,
	read footer: { UseSidebarFooterItem }?,
	read to: string?,
	read width: number?,
	read height: number?,
	read fill: boolean?,
	read [number]: any,
}
type UseSignInField = any
type UseSignInMethod = any
type UseSignInProps = {
	read id: string?,
	read name: string,
	read icon: string?,
	read about: string?,
	read auth: any,
	read methods: { UseSignInMethod }?,
	read to: string?,
	read account: string?,
	read binding: string?,
	read done: any,
	read dismiss: any,
}
type UseSignInState = any
type UseSliderProps = {
	read value: number,
	read min: number?,
	read max: number?,
	read step: number?,
	read change: any,
	read label: string?,
	read unit: string?,
	read decimals: number?,
	read default: number?,
	read width: number?,
	read inline: boolean?,
	read label_width: number?,
	read colors: { string }?,
	read disabled: boolean?,
	read to: string?,
}
type UseSparklineProps = {
	read values: { number },
	read samples: number?,
	read height: number?,
	read hot: number?,
}
type UseSpeechModelsProps = {
	read id: string?,
	read engines: { any }?,
	read voices: { any }?,
	read listen: string?,
	read speak: string?,
	read to: string,
	read asked: any,
	read compact: boolean?,
	read together: boolean?,
}
type UseSpeechModelsState = any
type UseSpeechModelsRow = any
type UseSplitTreeTreeNode = any
type UseSplitTreeProps = {
	read root: UseSplitTreeTreeNode,
	read panes: { [string]: any }?,
	read render: ((leaf: UseSplitTreeTreeNode) -> any)?,
	read labels: { [string]: string }?,
	read zoomed: string?,
	read min_width: number?,
	read min_height: number?,
	read divider: boolean?,
	read carry_on: (string | boolean)?,
	read carry_end: any,
	read accept: any,
	read scope: string?,
	read drop_target: string?,
	read drop_zone: string?,
	read drop_area: Area?,
	read movable: boolean?,
	read to: string?,
	read height: number?,
}
type UseSplitViewProps = {
	read id: string?,
	read sidebar: any,
	read main: any,
	read inspector: any,
	read bottom_panel: any,
	read left: boolean?,
	read right: boolean?,
	read bottom: boolean?,
	read sidebar_size: number?,
	read inspector_size: number?,
	read bottom_size: number?,
	read height: number?,
}
type UseSpotlightBarsBar = any
type UseSpotlightBarsProps = {
	read bars: { UseSpotlightBarsBar },
	read selected: number?,
	read height: number?,
	read max: number?,
	read bar: number?,
	read event: string?,
	read to: string?,
}
type UseSpreadsheetColumn = any
type UseSpreadsheetProps = {
	read columns: { UseSpreadsheetColumn },
	read rows: { { [string]: any } },
	read current: number?,
	read selected: { read row: number, read key: string }?,
	read caret: boolean?,
	read blank: number?,
	read numbers: boolean?,
	read row_height: number?,
	read event: string?,
	read to: string?,
	read grow: boolean?,
	read height: number?,
	read id: string?,
}
type UseStatTileProps = {
	read label: string,
	read value: string,
	read unit: string?,
	read icon: string?,
	read delta: string?,
	read trend: string?,
	read good: string?,
	read detail: string?,
	read msg: any,
	read to: string?,
	read selected: boolean?,
	read width: number?,
	read [number]: any,
}
type UseStatProps = {
	read icon: string?,
	read label: string?,
	read value: string,
	read width: number?,
	read tone: any,
}
type UseStatusBarEntry = any
type UseStatusBarProps = {
	read left: { any }?,
	read right: { any }?,
	read separators: boolean?,
	read to: string?,
}
type UseStatusDotProps = {
	read status: string?,
	read size: string?,
	read spin: boolean?,
	read chip: boolean?,
	read label: string?,
	read tooltip: string?,
}
type UseStatusEditorPreset = any
type UseStatusEditorProps = {
	read status: string?,
	read emoji: string?,
	read text: string?,
	read expires: string?,
	read presence_event: string?,
	read text_id: string?,
	read text_placeholder: string?,
	read text_change: any,
	read emoji_open: boolean?,
	read emoji_toggle: any,
	read emoji_dismiss: any,
	read emoji_event: string?,
	read emoji_query: string?,
	read emoji_search: any,
	read recent_emoji: { string }?,
	read presets: { UseStatusEditorPreset }?,
	read preset_event: string?,
	read expires_event: string?,
	read clear: any,
	read save: any,
	read cancel: any,
	read save_label: string?,
	read clear_label: string?,
	read width: number?,
	read to: string?,
}
type UseStatusIconProps = {
	read status: string?,
	read progress: number?,
	read color: string?,
	read size: number?,
	read tooltip: string?,
	read label: (string | boolean)?,
}
type UseStepperProps = {
	read value: number,
	read unit: string?,
	read min: number?,
	read max: number?,
	read decrement: any,
	read increment: any,
	read label: string?,
	read width: number?,
	read to: string?,
}
type UseSwapViewProps = {
	read key: string,
	read width: number?,
	read grow: boolean?,
	read [number]: any,
}
type UseSwatchesSwatch = any
type UseSwatchesProps = {
	read colors: { UseSwatchesSwatch },
	read selected: string?,
	read none: boolean?,
	read event: string?,
	read size: number?,
	read to: string?,
}
type UseSwitchProps = {
	read on: boolean?,
	read label: string?,
	read description: string?,
	read msg: any,
	read disabled: boolean?,
	read small: boolean?,
	read to: string?,
	read accessibility_label: string?,
}
type UseSystemLoadProps = {
	read cpu: number,
	read memory: number,
	read history: { number }?,
	read samples: number?,
	read compact: boolean?,
	read icons: boolean?,
}
type UseSystemMapItem = any
type UseSystemMapSection = any
type UseSystemMapPlace = any
type UseSystemMapLink = any
type UseSystemMapNote = any
type UseSystemMapLoop = any
type UseSystemMapProps = {
	read id: string,
	read places: { UseSystemMapPlace },
	read links: { UseSystemMapLink }?,
	read loops: { UseSystemMapLoop }?,
	read notes: { UseSystemMapNote }?,
	read open_notes: boolean?,
	read selected: string?,
	read columns: number?,
	read legend: { [string]: string }?,
	read event: string?,
	read controls: boolean?,
	read height: number?,
}
type UseSystemMapBox = any
type UseSystemMapFrame = any
type UseSystemMapTitle = any
type UseSystemMapLayout = any
type UseSystemMapRoute = any
type UseSystemMapView = any
type UseSystemMapState = any
type UseSystemMessagePart = any
type UseSystemMessageAction = any
type UseSystemMessageProps = {
	read kind: string?,
	read icon: string?,
	read tone: string?,
	read text: string?,
	read parts: { any }?,
	read time: string?,
	read tooltip: string?,
	read action: UseSystemMessageAction?,
	read to: string?,
}
type UseT3ComposerProps = {
	read data: index<App, "t3"> & {},
	read action: "start" | "send",
	read id: string,
	read environmentId: string,
	read target: string?,
	read title: string?,
	read text: string,
	read picker: boolean?,
}
type UseT3SessionsProps = {
	read threads: index<index<App, "t3"> & {}, "threads">,
	read folded: { [string]: boolean }?,
	read selected: string?,
	read to: string?,
}
type UseT3ThreadProps = {
	read thread: index<index<index<App, "t3"> & {}, "threads">, number>,
	read expanded: boolean?,
	read msg: any,
	read to: string?,
}
type UseTabViewPane = any
type UseTabViewTab = any
type UseTabViewProps = {
	read tab: UseTabViewTab?,
	read kind: TabKind?,
	read kinds: { TabKind }?,
	read scope: string?,
	read drop_target: string?,
	read drop_zone: string?,
	read drop_area: Area?,
	read movable: boolean?,
	read default_cwd: string?,
	read wait_cwd: boolean?,
}
type UseTabbedPane = any
type UseTabbedSplitNode = any
type UseTabbedTab = any
type UseTabbedDrop = any
type UseTabbedState = any
type UseTabbedProps = {
	read id: string?,
	read start: string?,
	read offer: { string }?,
	read variant: string?,
	read show: string?,
	read viewer: string?,
}
type UseTabbedReport = any
type UseTableColumn = any
type UseTableProps = {
	read columns: { UseTableColumn },
	read rows: { { [string]: any } }?,
	read row: ((index: number) -> any)?,
	read count: number?,
	read checked_count: number?,
	read selected: any,
	read sort: string?,
	read descending: boolean?,
	read then_sort: string?,
	read then_descending: boolean?,
	read held: boolean?,
	read sortable: boolean?,
	read zebra: boolean?,
	read empty: string?,
	read event: string?,
	read to: string?,
	read height: number?,
	read grow: boolean?,
	read checkable: boolean?,
	read checks: any,
	read check: string?,
	read check_all: any,
	read bordered: boolean?,
	read id: string?,
	read groups: { any }?,
	read fold: string?,
	read add_label: string?,
	read reorder: string?,
	read marker: any,
	read measure: any,
	read scroll_to: any,
}
type UseTabsTab = any
type UseTabsProps = {
	read tabs: { UseTabsTab },
	read selected: string?,
	read variant: string?,
	read add: any,
	read add_menu: any,
	read add_accept: any,
	read add_drop_over: boolean?,
	read event: string?,
	read close: string?,
	read close_actions: { [string]: DeclaredAction<boolean> }?,
	read context: string?,
	read closable: boolean?,
	read grow: boolean?,
	read width: number?,
	read to: string?,
	read in_bar: boolean?,
}
type UseTagsProps = {
	read tags: { string },
	read tone: any,
}
type UseTaskCheckProps = {
	read state: string?,
	read msg: any,
	read to: string?,
	read tooltip: string?,
}
type UseTaskRowProps = {
	read title: string,
	read state: string?,
	read event: boolean?,
	read date: string?,
	read time: string?,
	read due: boolean?,
	read icon: string?,
	read tags: { any }?,
	read carry: any,
	read accept: any,
	read leading: any,
	read toggle: any,
	read msg: any,
	read context: any,
	read to: string?,
	read selected: boolean?,
}
type UseTerminalProps = {
	read id: string?,
	read cwd: string?,
	read backend: string?,
	read exit: any,
	read shell: any,
	read style: any,
}
type UseTextEditorProps = {
	read id: string,
	read value: string?,
	read change: any,
	read blur: any,
	read submit: any,
	read placeholder: string?,
	read rows: number?,
	read max_rows: number?,
	read preview: boolean?,
	read switch: any,
	read tools: { string }?,
	read empty: string?,
	read focus: boolean?,
	read to: string?,
}
type UseThinkingProps = {
	read seconds: number?,
	read label: string?,
	read open: boolean?,
	read msg: any,
	read to: string?,
	read text: string?,
}
type UseThreadPanelProps = {
	read title: string?,
	read channel: string?,
	read close: any,
	read header_actions: { any }?,
	read parent: any,
	read reply_count: number?,
	read also_send: boolean?,
	read also_send_msg: any,
	read also_send_label: string?,
	read typing: any,
	read composer: any,
	read footer: any,
	read width: number?,
	read height: number?,
	read to: string?,
	read [number]: any,
}
type UseThreadSummaryProps = {
	read participants: { any }?,
	read count: number,
	read last_reply: string?,
	read unread: boolean?,
	read most: number?,
	read msg: any,
	read to: string?,
}
type UseThresholdLineProps = {
	read points: { number },
	read threshold: number,
	read label: string?,
	read breach: string?,
	read width: number?,
	read height: number?,
	read min: number?,
	read max: number?,
	read dot: boolean?,
	read stroke: number?,
	read tooltip: string?,
}
type UseTickMeterProps = {
	read value: number,
	read color: string?,
	read ticks: number?,
	read height: number?,
	read tooltip: string?,
}
type UseTimePickerProps = {
	read hour: number?,
	read minute: number?,
	read step: number?,
	read clock: number?,
	read presets: { any }?,
	read event: string?,
	read to: string?,
}
type UseTimelineEntry = any
type UseTimelineProps = {
	read entries: { UseTimelineEntry },
	read selected: any,
	read event: string?,
	read to: string?,
	read mono: boolean?,
	read empty: string?,
}
type UseTitleBarWindow = any
type UseTitleBarProps = {
	read window: UseTitleBarWindow?,
	read inset: number?,
	read leading: { any }?,
	read back: any,
	read forward: any,
	read can_back: boolean?,
	read can_forward: boolean?,
	read title: string?,
	read center: boolean?,
	read actions: { any }?,
	read to: string?,
	read [number]: any,
}
type UseToastProps = {
	read id: any,
	read level: string?,
	read icon: any,
	read source: string?,
	read title: string?,
	read body: string?,
	read full: boolean?,
	read action: any,
	read dismiss: any,
	read event: string?,
	read width: number?,
	read to: string?,
}
type UseToastsItem = any
type UseToastsProps = {
	read items: { UseToastsItem },
	read place: string?,
	read width: number?,
	read max: number?,
	read event: string?,
	read to: string?,
}
type UseToolGroupProps = {
	read group: any,
	read inspect: boolean?,
	read output: any,
	read open: boolean?,
	read msg: any,
	read to: string?,
	read diagrams: { any }?,
	read cards: { [string]: string }?,
	read memories: any?,
	read chat: string?,
}
type UseToolbarButton = any
type UseToolbarProps = {
	read buttons: { UseToolbarButton },
}
type UseTransportBarMeterChannel = any
type UseTransportBarProps = {
	read time: number?,
	read status: string?,
	read playing: boolean?,
	read recording: boolean?,
	read looping: boolean?,
	read can_play: boolean?,
	read can_zoom: boolean?,
	read return_start: any,
	read toggle_play: any,
	read toggle_record: any,
	read toggle_loop: any,
	read zoom_out: any,
	read zoom_in: any,
	read zoom_fit: any,
	read levels: { UseTransportBarMeterChannel }?,
	read meter_width: number?,
	read meter_tooltip: string?,
	read devices: { any }?,
	read selected_device: string?,
	read device_label: string?,
	read devices_open: boolean?,
	read toggle_devices: any,
	read dismiss_devices: any,
	read device_event: string?,
	read trailing: { any }?,
	read to: string?,
}
type UseTreeNode = any
type UseTreeProps = {
	read nodes: { UseTreeNode },
	read selected: string?,
	read guides: boolean?,
	read select: string?,
	read fold: string?,
	read to: string?,
	read indent: number?,
}
type UseTypingIndicatorProps = {
	read people: { string }?,
	read text: string?,
	read max_names: number?,
	read phase: number?,
	read reserve: boolean?,
}
type UseUpdatePillProps = {
	read name: string?,
	read version: string?,
	read text: string?,
	read icon: string?,
	read restart: any,
	read restart_label: string?,
	read notes: any,
	read notes_label: string?,
	read dismiss: any,
	read floating: boolean?,
	read place: string?,
	read downloading: boolean?,
	read to: string?,
}
type UseUsageBarProps = {
	read title: string?,
	read left: number,
	read pace: number?,
	read resets: string?,
	read note: string?,
	read width: number?,
	read warn: number?,
	read danger: number?,
}
type UseVariantGridVariant = any
type UseVariantGridProps = {
	read ask: string?,
	read dir: string?,
	read size: { number }?,
	read variants: { UseVariantGridVariant },
	read width: number?,
	read measure: any,
	read zoomed: number?,
	read hidden: { [string]: boolean }?,
	read dark: boolean?,
	read to: string?,
}
type UseVectorscopeProps = {
	read points: { number },
	read size: number?,
	read color: string?,
	read targets: boolean?,
}
type UseVerticalBarProps = {
	read value: number,
	read height: number?,
	read width: number?,
	read warn: number?,
	read label: string?,
	read percent: boolean?,
	read tooltip: string?,
}
type UseVideoViewerProps = {
	read source: string,
	read still: boolean?,
	read zoom: number?,
	read center: { number }?,
	read change: any,
	read stats: any,
	read probed: any,
	read guides: { any }?,
	read color: string?,
	read extended: boolean?,
	read black: number?,
	read white: number?,
	read gain: number?,
	read gamma: number?,
	read controls: boolean?,
	read max: number?,
	read width: number?,
	read height: number?,
	read id: string?,
}
type UseVideoViewerState = any
type UseVoiceChannelItemParticipant = any
type UseVoiceChannelItemProps = {
	read name: string,
	read icon: string?,
	read connected: boolean?,
	read selected: boolean?,
	read locked: boolean?,
	read capacity: number?,
	read participants: { UseVoiceChannelItemParticipant }?,
	read collapsed: boolean?,
	read msg: any,
	read invite_msg: any,
	read settings_msg: any,
	read participant_msg: any,
	read actions: { any }?,
	read to: string?,
	read tooltip: string?,
}
type UseVoiceRecorderProps = {
	read seconds: number?,
	read peaks: { number }?,
	read cancel: any,
	read send: any,
	read to: string?,
}
type UseWaveformEditorChannel = any
type UseWaveformEditorRange = any
type UseWaveformEditorProps = {
	read channels: { UseWaveformEditorChannel }?,
	read overview: { UseWaveformEditorChannel }?,
	read duration: number?,
	read playhead: number?,
	read selection: UseWaveformEditorRange?,
	read recording_range: UseWaveformEditorRange?,
	read recording: boolean?,
	read view_start: number?,
	read view_end: number?,
	read show_overview: boolean?,
	read show_ruler: boolean?,
	read show_db_scale: boolean?,
	read color: string?,
	read recording_color: string?,
	read height: number?,
	read empty_title: string?,
	read empty_hint: string?,
	read seek: any,
	read select: any,
	read pan: any,
	read zoom: any,
	read drop: any,
	read id: string?,
	read to: string?,
}
type UseWaveformEditorState = any
type UseWaveformBand = any
type UseWaveformChannel = any
type UseWaveformProps = {
	read channels: { UseWaveformChannel },
	read parade: boolean?,
	read width: number?,
	read height: number?,
	read lines: { number }?,
}
type UseWeekCalendarDay = any
type UseWeekCalendarEvent = any
type UseWeekCalendarProps = {
	read view: string?,
	read views: any,
	read title: string?,
	read today: any,
	read previous: any,
	read next: any,
	read days: { UseWeekCalendarDay }?,
	read weeks: { { UseWeekCalendarDay } }?,
	read weekdays: { string }?,
	read events: { UseWeekCalendarEvent }?,
	read selected: string?,
	read hours: { read from: number?, read to: number? }?,
	read hour_height: number?,
	read column_width: number?,
	read day_width: number?,
	read gutter: number?,
	read now: { read day: string, read hour: number }?,
	read more: number?,
	read event: string?,
	read switch: string?,
	read pick_day: string?,
	read move: string?,
	read over: string?,
	read to: string?,
	read grow: boolean?,
	read height: number?,
	read header: boolean?,
}
type UseWorkListItemProps = { read item: any, read chat: any, read back: string, read place: number?, read total: number, read width: number, read works: boolean? }
type UseWorkListRowsProps = {
	read lines: { any },
	read stages: { any },
	read counts: { [string]: number },
	read doing: any,
	read state: any,
	read title: string?,
	read note: string?,
	read refresh: boolean?,
	read busy: boolean?,
	read works: boolean?,
	read empty: string?,
}
type UseWorkListWatchProps = {
	read id: string?,
	read chats: { [string]: string }?,
}
type UseWorkListProps = {
	read id: string?,
	read title: string?,
	read note: string?,
	read items: { any }?,
	read stages: { any }?,
	read opened: any,
	read words: { read one: string?, read many: string? }?,
	read look: string?,
	read empty: { read title: string, read message: string?, read icon: string?, read busy: boolean? }?,
	read refresh: boolean?,
	read busy: boolean?,
	read prompt: string?,
	read scope: string?,
}
type UseWorkListState = any
type UseWorkspaceRailWorkspaceItem = any
type UseWorkspaceRailFolder = any
type UseWorkspaceRailUtility = any
type UseWorkspaceRailProps = {
	read items: { UseWorkspaceRailWorkspaceItem },
	read folders: { UseWorkspaceRailFolder }?,
	read selected: string?,
	read event: string?,
	read folder_event: string?,
	read add: any,
	read add_tooltip: string?,
	read header: { any }?,
	read bottom: { any }?,
	read to: string?,
	read height: number?,
	read fill: boolean?,
}
type UseWritingStatsProps = {
	read text: string?,
	read show: ("words" | "characters" | "sentences" | "reading")?,
	read wpm: number?,
	read msg: any?,
	read to: string?,
	read tooltip: string?,
}
type UseYearBarsProps = {
	read first: number,
	read last: number,
	read counts: { [number]: number },
	read reading: number?,
	read running: boolean?,
	read picked: number?,
	read width: number,
	read cells: boolean?,
	read noun: string?,
	read to: string?,
}

-- Each component's Props by its name.
type UseProps = {
	["about"]: UseAboutProps,
	["accordion"]: UseAccordionProps,
	["account-mail"]: UseAccountMailProps,
	["account-row"]: UseAccountRowProps,
	["account-work"]: UseAccountWorkProps,
	["action-tiles"]: UseActionTilesProps,
	["activity-bar"]: UseActivityBarProps,
	["activity-feed"]: UseActivityFeedProps,
	["activity-timeline"]: UseActivityTimelineProps,
	["agent-chat"]: UseAgentChatProps,
	["agent-run"]: UseAgentRunProps,
	["ahead-behind"]: UseAheadBehindProps,
	["answer-row"]: UseAnswerRowProps,
	["app-question"]: UseAppQuestionProps,
	["audio-clip"]: UseAudioClipProps,
	["audio-meter"]: UseAudioMeterProps,
	["avatar-stack"]: UseAvatarStackProps,
	["avatar"]: UseAvatarProps,
	["banner"]: UseBannerProps,
	["bar-chart"]: UseBarChartProps,
	["board-card"]: UseBoardCardProps,
	["board-follow"]: UseBoardFollowProps,
	["breadcrumbs"]: UseBreadcrumbsProps,
	["browser"]: UseBrowserProps,
	["button-group"]: UseButtonGroupProps,
	["caffeine"]: UseCaffeineProps,
	["call-pip"]: UseCallPipProps,
	["call-stage"]: UseCallStageProps,
	["card"]: UseCardProps,
	["change-tree"]: UseChangeTreeProps,
	["channel-browser"]: UseChannelBrowserProps,
	["channel-details"]: UseChannelDetailsProps,
	["channel-header"]: UseChannelHeaderProps,
	["channel-row"]: UseChannelRowProps,
	["chat-actions"]: UseChatActionsProps,
	["chat-box"]: UseChatBoxProps,
	["chat-bypass"]: UseChatBypassProps,
	["chat-colors"]: UseChatColorsProps,
	["chat-composer"]: UseChatComposerProps,
	["chat-connect"]: UseChatConnectProps,
	["chat-controls"]: UseChatControlsProps,
	["chat-copy"]: UseChatCopyProps,
	["chat-decided"]: UseChatDecidedProps,
	["chat-empty"]: UseChatEmptyProps,
	["chat-files"]: UseChatFilesProps,
	["chat-machine"]: UseChatMachineProps,
	["chat-mark"]: UseChatMarkProps,
	["chat-markdown"]: UseChatMarkdownProps,
	["chat-message"]: UseChatMessageProps,
	["chat-next"]: UseChatNextProps,
	["chat-notice"]: UseChatNoticeProps,
	["chat-prompt"]: UseChatPromptProps,
	["chat-pulls"]: UseChatPullsProps,
	["chat-question"]: UseChatQuestionProps,
	["chat-recipes"]: UseChatRecipesProps,
	["chat-shell"]: UseChatShellProps,
	["chat-status"]: UseChatStatusProps,
	["chat-suggested"]: UseChatSuggestedProps,
	["chat-tool-ask"]: UseChatToolAskProps,
	["chat-tools"]: UseChatToolsProps,
	["chat-waiting"]: UseChatWaitingProps,
	["chat-warm"]: UseChatWarmProps,
	["chat-working"]: UseChatWorkingProps,
	["checkbox"]: UseCheckboxProps,
	["checks"]: UseChecksProps,
	["chips"]: UseChipsProps,
	["choice-cards"]: UseChoiceCardsProps,
	["clip-editor"]: UseClipEditorProps,
	["clip-notes"]: UseClipNotesProps,
	["clip-notice"]: UseClipNoticeProps,
	["clip-strip"]: UseClipStripProps,
	["cluster-map"]: UseClusterMapProps,
	["code-view"]: UseCodeViewProps,
	["collapsible"]: UseCollapsibleProps,
	["command-palette"]: UseCommandPaletteProps,
	["comment-card"]: UseCommentCardProps,
	["commit-graph"]: UseCommitGraphProps,
	["composer"]: UseComposerProps,
	["confirm"]: UseConfirmProps,
	["connect-card"]: UseConnectCardProps,
	["contact-header"]: UseContactHeaderProps,
	["contact-inspector"]: UseContactInspectorProps,
	["context-menu"]: UseContextMenuProps,
	["contribution-graph"]: UseContributionGraphProps,
	["conversation-list"]: UseConversationListProps,
	["copy-field"]: UseCopyFieldProps,
	["count-bubble"]: UseCountBubbleProps,
	["country-code"]: UseCountryCodeProps,
	["course-card"]: UseCourseCardProps,
	["curve-editor"]: UseCurveEditorProps,
	["dashboard-card"]: UseDashboardCardProps,
	["date-divider"]: UseDateDividerProps,
	["date-picker"]: UseDatePickerProps,
	["date-tile"]: UseDateTileProps,
	["day-strip"]: UseDayStripProps,
	["decision-card"]: UseDecisionCardProps,
	["diagram-board"]: UseDiagramBoardProps,
	["diagram-card"]: UseDiagramCardProps,
	["diagram"]: UseDiagramProps,
	["dialog"]: UseDialogProps,
	["dictation"]: UseDictationProps,
	["diff-counts"]: UseDiffCountsProps,
	["diff-view"]: UseDiffViewProps,
	["dm-row"]: UseDmRowProps,
	["document-card"]: UseDocumentCardProps,
	["document-row"]: UseDocumentRowProps,
	["dot-chart"]: UseDotChartProps,
	["dropdown"]: UseDropdownProps,
	["dropzone"]: UseDropzoneProps,
	["embed-card"]: UseEmbedCardProps,
	["emoji-picker"]: UseEmojiPickerProps,
	["empty-state"]: UseEmptyStateProps,
	["error-state"]: UseErrorStateProps,
	["feed-follow"]: UseFeedFollowProps,
	["feed-reader"]: UseFeedReaderProps,
	["feedback"]: UseFeedbackProps,
	["file-card"]: UseFileCardProps,
	["file-columns"]: UseFileColumnsProps,
	["file-icon"]: UseFileIconProps,
	["file-preview"]: UseFilePreviewProps,
	["filter-builder"]: UseFilterBuilderProps,
	["filter-dropdown"]: UseFilterDropdownProps,
	["find-bar"]: UseFindBarProps,
	["flow-diagram"]: UseFlowDiagramProps,
	["forecast-chart"]: UseForecastChartProps,
	["forge-account"]: UseForgeAccountProps,
	["forge-pr"]: UseForgePrProps,
	["forge-sign-in"]: UseForgeSignInProps,
	["form-grid"]: UseFormGridProps,
	["gantt"]: UseGanttProps,
	["ghostty-terminal"]: UseGhosttyTerminalProps,
	["goal-row"]: UseGoalRowProps,
	["group-header"]: UseGroupHeaderProps,
	["guide-card"]: UseGuideCardProps,
	["heat-grid"]: UseHeatGridProps,
	["histogram"]: UseHistogramProps,
	["huddle-bar"]: UseHuddleBarProps,
	["icon-button"]: UseIconButtonProps,
	["image-viewer"]: UseImageViewerProps,
	["insight-note"]: UseInsightNoteProps,
	["invite-card"]: UseInviteCardProps,
	["jump-to-present"]: UseJumpToPresentProps,
	["kanban-column"]: UseKanbanColumnProps,
	["kbd"]: UseKbdProps,
	["key-hints"]: UseKeyHintsProps,
	["key-values"]: UseKeyValuesProps,
	["kpi-cell"]: UseKpiCellProps,
	["kpi-meter"]: UseKpiMeterProps,
	["level-row"]: UseLevelRowProps,
	["lightbox"]: UseLightboxProps,
	["line-chart"]: UseLineChartProps,
	["list"]: UseListProps,
	["listing-card"]: UseListingCardProps,
	["listing-comfortable"]: UseListingComfortableProps,
	["listing-console"]: UseListingConsoleProps,
	["listing"]: UseListingProps,
	["loading"]: UseLoadingProps,
	["machine-screen"]: UseMachineScreenProps,
	["mail-row"]: UseMailRowProps,
	["markdown-editor"]: UseMarkdownEditorProps,
	["markdown"]: UseMarkdownProps,
	["media-grid"]: UseMediaGridProps,
	["member-list"]: UseMemberListProps,
	["member-row"]: UseMemberRowProps,
	["memories"]: UseMemoriesProps,
	["memory-find"]: UseMemoryFindProps,
	["memory-lines"]: UseMemoryLinesProps,
	["mention-chip"]: UseMentionChipProps,
	["mention-field"]: UseMentionFieldProps,
	["menu"]: UseMenuProps,
	["message-actions"]: UseMessageActionsProps,
	["message-header"]: UseMessageHeaderProps,
	["message-request-bar"]: UseMessageRequestBarProps,
	["message-row"]: UseMessageRowProps,
	["message-thread"]: UseMessageThreadProps,
	["meter"]: UseMeterProps,
	["metric"]: UseMetricProps,
	["mini-bars"]: UseMiniBarsProps,
	["mockups"]: UseMockupsProps,
	["month-grid"]: UseMonthGridProps,
	["nav-buttons"]: UseNavButtonsProps,
	["note-card"]: UseNoteCardProps,
	["notice"]: UseNoticeProps,
	["notification-drawer"]: UseNotificationDrawerProps,
	["number-field"]: UseNumberFieldProps,
	["numbered-list"]: UseNumberedListProps,
	["onboarding"]: UseOnboardingProps,
	["outline"]: UseOutlineProps,
	["page"]: UsePageProps,
	["pager"]: UsePagerProps,
	["pagination"]: UsePaginationProps,
	["pane-frame"]: UsePaneFrameProps,
	["people-picker"]: UsePeoplePickerProps,
	["picker"]: UsePickerProps,
	["pill-tabs"]: UsePillTabsProps,
	["pill"]: UsePillProps,
	["pinned-banner"]: UsePinnedBannerProps,
	["pixel-icon"]: UsePixelIconProps,
	["player-transport"]: UsePlayerTransportProps,
	["poll-card"]: UsePollCardProps,
	["pr-badge"]: UsePrBadgeProps,
	["pr-row"]: UsePrRowProps,
	["presence-dot"]: UsePresenceDotProps,
	["priority-icon"]: UsePriorityIconProps,
	["profile-card"]: UseProfileCardProps,
	["progress-stack"]: UseProgressStackProps,
	["progress"]: UseProgressProps,
	["project-card"]: UseProjectCardProps,
	["prose-editor"]: UseProseEditorProps,
	["qr-code"]: UseQrCodeProps,
	["radio-group"]: UseRadioGroupProps,
	["rail"]: UseRailProps,
	["ratio-row"]: UseRatioRowProps,
	["reaction-bar"]: UseReactionBarProps,
	["recipient-field"]: UseRecipientFieldProps,
	["reconnecting"]: UseReconnectingProps,
	["record-card"]: UseRecordCardProps,
	["relative-time"]: UseRelativeTimeProps,
	["release-notes"]: UseReleaseNotesProps,
	["rich-text"]: UseRichTextProps,
	["rich-thread"]: UseRichThreadProps,
	["route-map"]: UseRouteMapProps,
	["run-command"]: UseRunCommandProps,
	["safety-number"]: UseSafetyNumberProps,
	["search-field"]: UseSearchFieldProps,
	["search-results"]: UseSearchResultsProps,
	["section"]: UseSectionProps,
	["segmented"]: UseSegmentedProps,
	["selection-toolbar"]: UseSelectionToolbarProps,
	["self-dock"]: UseSelfDockProps,
	["series-chart"]: UseSeriesChartProps,
	["settings-nav"]: UseSettingsNavProps,
	["settings-page"]: UseSettingsPageProps,
	["settings-row"]: UseSettingsRowProps,
	["share-bar"]: UseShareBarProps,
	["shared-page"]: UseSharedPageProps,
	["sheet"]: UseSheetProps,
	["shortcut-field"]: UseShortcutFieldProps,
	["shortcuts"]: UseShortcutsProps,
	["side-nav"]: UseSideNavProps,
	["side-panels"]: UseSidePanelsProps,
	["sidebar-section"]: UseSidebarSectionProps,
	["sidebar"]: UseSidebarProps,
	["sign-in"]: UseSignInProps,
	["slider"]: UseSliderProps,
	["sparkline"]: UseSparklineProps,
	["speech-models"]: UseSpeechModelsProps,
	["split-tree"]: UseSplitTreeProps,
	["split-view"]: UseSplitViewProps,
	["spotlight-bars"]: UseSpotlightBarsProps,
	["spreadsheet"]: UseSpreadsheetProps,
	["stat-tile"]: UseStatTileProps,
	["stat"]: UseStatProps,
	["status-bar"]: UseStatusBarProps,
	["status-dot"]: UseStatusDotProps,
	["status-editor"]: UseStatusEditorProps,
	["status-icon"]: UseStatusIconProps,
	["stepper"]: UseStepperProps,
	["swap-view"]: UseSwapViewProps,
	["swatches"]: UseSwatchesProps,
	["switch"]: UseSwitchProps,
	["system-load"]: UseSystemLoadProps,
	["system-map"]: UseSystemMapProps,
	["system-message"]: UseSystemMessageProps,
	["t3-composer"]: UseT3ComposerProps,
	["t3-sessions"]: UseT3SessionsProps,
	["t3-thread"]: UseT3ThreadProps,
	["tab-view"]: UseTabViewProps,
	["tabbed"]: UseTabbedProps,
	["table"]: UseTableProps,
	["tabs"]: UseTabsProps,
	["tags"]: UseTagsProps,
	["task-check"]: UseTaskCheckProps,
	["task-row"]: UseTaskRowProps,
	["terminal"]: UseTerminalProps,
	["text-editor"]: UseTextEditorProps,
	["thinking"]: UseThinkingProps,
	["thread-panel"]: UseThreadPanelProps,
	["thread-summary"]: UseThreadSummaryProps,
	["threshold-line"]: UseThresholdLineProps,
	["tick-meter"]: UseTickMeterProps,
	["time-picker"]: UseTimePickerProps,
	["timeline"]: UseTimelineProps,
	["title-bar"]: UseTitleBarProps,
	["toast"]: UseToastProps,
	["toasts"]: UseToastsProps,
	["tool-group"]: UseToolGroupProps,
	["toolbar"]: UseToolbarProps,
	["transport-bar"]: UseTransportBarProps,
	["tree"]: UseTreeProps,
	["typing-indicator"]: UseTypingIndicatorProps,
	["update-pill"]: UseUpdatePillProps,
	["usage-bar"]: UseUsageBarProps,
	["variant-grid"]: UseVariantGridProps,
	["vectorscope"]: UseVectorscopeProps,
	["vertical-bar"]: UseVerticalBarProps,
	["video-viewer"]: UseVideoViewerProps,
	["voice-channel-item"]: UseVoiceChannelItemProps,
	["voice-recorder"]: UseVoiceRecorderProps,
	["waveform-editor"]: UseWaveformEditorProps,
	["waveform"]: UseWaveformProps,
	["week-calendar"]: UseWeekCalendarProps,
	["work-list-item"]: UseWorkListItemProps,
	["work-list-rows"]: UseWorkListRowsProps,
	["work-list-watch"]: UseWorkListWatchProps,
	["work-list"]: UseWorkListProps,
	["workspace-rail"]: UseWorkspaceRailProps,
	["writing-stats"]: UseWritingStatsProps,
	["year-bars"]: UseYearBarsProps,
}

-- The Props of the component `name`, or `any` for a name it does not
-- know (an app's own components) or one only known at run time.
type function UseOf(name)
	if name:is("singleton") then
		local props = UseProps:readproperty(name)
		if props then
			return props
		end
	end
	return types.any
end

-- The component `name`'s `build`: `local stat = use "stat"`, then
-- `stat { value = "12%" }` wherever an element goes. The `""` in the
-- bound keeps the name's literal type (a bound of only `string` widens
-- it), so `UseOf` can look it up; `keyof<UseProps>` there would do the
-- same but is too complex for the solver at every call.
declare function use<K>(name: K & ("" | string)): (props: UseOf<K>) -> Element
-- generated: component props end

-- What each test in a plugin's `tests/*.luau` is given (docs/plugins.md): the
-- file returns a table of `function(test: PluginTest)`, by what they check.
export type PluginTest = {
	-- An app as it first opens, with the plugin in it: `"moonframe"`, the
	-- starter, or another by its name, such as `"simple"`. Nothing it had
	-- before is there, and no provider runs.
	open: (app: string) -> PluginTestApp,
	-- A JSON file in the plugin's folder, such as a provider's published.json.
	json: (path: string) -> any,
	-- Fail unless both are the same, tables by what they hold.
	equal: (got: any, want: any) -> (),
	-- Fail unless `text` has `part` in it, as written; `lacks` if it has.
	has: (text: string, part: string) -> (),
	lacks: (text: string, part: string) -> (),
}
export type PluginTestApp = {
	-- What the provider `name` publishes: `app.<name>` in views.
	host: (name: string, value: any) -> (),
	-- What pressing a control of the mod sends it; with `from`, a message from
	-- that mod instead.
	send: (to: string, msg: any, from: string?) -> (),
	-- What the provider `name` answers the mod `to`.
	answer: (name: string, msg: any, to: string) -> (),
	-- What the app's shell says on a topic, such as `simple/chats`.
	topic: (name: string, value: any) -> (),
	-- The texts and buttons a mod shows, in order, parted by ` | `. A
	-- component that keeps state of its own is left out.
	text: (mod: string) -> string,
	state: (mod: string) -> any,
	-- What mods sent the provider since the last look.
	sent: (provider: string) -> { any },
	-- What mods asked of the app since the last look: `{ to = "app:notify",
	-- title, body }`, `{ to = "app:awake", hold, display }`, and anything
	-- else as text in `shown`.
	asked: () -> { any },
}

-- Prints to the terminal that runs the app.
declare function log(...: any): ()
