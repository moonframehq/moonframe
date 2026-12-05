-- One tab's content, from its record: a component kind is drawn with the
-- tab's props and id (so a terminal or browser is the tab's own), a mod kind
-- is mounted as an instance of its own. When the tab holds a split tree of
-- panes (`tab.root` + `tab.panes`) or a `scope` is passed, `tab-view` draws
-- it through `split-tree` + `pane-frame` with modifier-gated whole-pane carry
-- (`carry_on = "secondary"`) and 5-zone drop preview.
-- `tabbed` draws it under its strip; with the strip elsewhere
-- (`tabbed { show = "bar" }`, as in the title bar), a mod draws it from the
-- `tabs/<id>` topic. What a kind reports (a browser's page) arrives at the
-- drawing mod as `{ tab_report = <pane id>, url, title, ... }`; publish it on
-- `tabs/<id>/report` and the tab keeps it. A report with `event` is what a
-- shell did, and can name a command: send that to the strip itself, never on
-- a topic, which every mod can read.

local split_tree = use "split-tree"
local pane_frame = use "pane-frame"

type Pane = {
	id: string,
	-- "component:terminal" or "mod:explorer", as in `app.kinds`.
	kind: string,
	title: string?,
	props: { [string]: any }?,
}

-- A tab as `tabbed` keeps it; it has more fields this does not read.
type Tab = {
	id: string,
	kind: string,
	title: string?,
	props: { [string]: any }?,
	root: any,
	panes: { [string]: Pane }?,
	focus: string?,
	zoom: string?,
}

type Props = {
	tab: Tab?,
	-- Its entry in `app.kinds`, for the kind's own props and report.
	kind: TabKind?,
	-- Full `app.kinds` list (used to resolve each leaf of a split tab).
	kinds: { TabKind }?,
	-- Drag scope (`"tabs:main"`, etc.): enables `split-tree` Cmd-move & drop zones.
	scope: string?,
	drop_target: string?,
	drop_zone: string?,
	drop_area: Area?,
	movable: boolean?,
	-- Default working directory for terminal panes that have no explicit `cwd`.
	default_cwd: string?,
	-- Wait before starting a terminal pane that needs `default_cwd`.
	wait_cwd: boolean?,
}

local TERMINALS = { ["component:terminal"] = true, ["component:ghostty-terminal"] = true }

local function kind_of(kinds: { TabKind }?, name: string?): TabKind?
	if not kinds or not name then
		return nil
	end
	for _, entry in kinds do
		if entry.kind == name then
			return entry
		end
	end
	return nil
end

local function leaf_ids(node: any, into: { string })
	if node.kind ~= "row" and node.kind ~= "column" then
		table.insert(into, node.id)
	else
		if node.a then
			leaf_ids(node.a, into)
		end
		if node.b then
			leaf_ids(node.b, into)
		end
	end
end

local function draw_leaf_body(pane: Pane, base_kind: TabKind?, default_cwd: string?, wait_cwd: boolean?): (any, TabKind?)
	local kind = base_kind
	if kind and TERMINALS[kind.kind] and not (kind.props and kind.props.cwd) and not (pane.props and pane.props.cwd) then
		if wait_cwd then
			return nil, kind
		end
		if default_cwd ~= nil then
			local cloned: any = table.clone(kind)
			cloned.props = table.clone(kind.props or {})
			cloned.props.cwd = default_cwd
			kind = cloned
		end
	end
	local merged = table.clone(kind and kind.props or {})
	local own: { [string]: any } = pane.props or {}
	for key, value in own do
		merged[key] = value
	end
	local of, name = string.match(pane.kind, "^(%a+):(.+)$")
	if of == "mod" and kind == nil then
		-- Its mod is gone (a mockup deleted while its tab was open).
		return ui.column {
			grow = true,
			align = "center",
			justify = "center",
			ui.text { `{name} is no longer installed; close this tab.`, tone = "muted" },
		}, kind
	end
	if of == "mod" then
		-- The tab frames it, so a mod that draws its own panel elsewhere
		-- (the explorer in the sidebar) should draw its content bare.
		merged.framed = true
		merged.id = pane.id
		return ui.mount { name :: any, id = pane.id, props = merged }, kind
	end
	if kind and kind.report then
		merged[kind.report] = { tab_report = pane.id }
		-- A terminal reports what its shell does the same way.
		if kind.report == "exit" then
			merged.shell = merged.exit
		end
	end
	merged.id = pane.id
	return use(name :: any)(merged), kind
end

return component {
	title = "Tab view",
	category = "Navigation",
	icon = "panel-bottom-open",
	description = "One tab's content from its record (single pane or split tree): its component with the tab's props, or an instance of its mod, with optional Cmd-move pane support.",
	when = "Drawing the selected tab of a `tabbed` bar somewhere other than under it, from the `tabs/<id>` topic. `tabbed` uses it for its own content.",
	props = {
		["tab"] = "the tab: { id, kind, title?, props, root?, panes?, focus?, zoom? }, as `tabbed` publishes it",
		["kind"] = "its entry in `app.kinds` (for single-pane callers)",
		["kinds"] = "full `app.kinds` list so split tabs resolve each leaf's kind",
		["scope"] = "drag scope (such as `tabs:main`) enabling Cmd-drag whole-pane moves and 5-zone drop preview via `split-tree`",
		["drop_target"] = "leaf id currently hovered by a carried pane or tab",
		["drop_zone"] = "active drop zone (`left`, `right`, `top`, `bottom`, or `center`)",
		["drop_area"] = "optional tree-wide normalized `{ left, top, width, height }` drop preview overlay",
		["movable"] = "highlights frames while the move modifier is held (`app.modifiers.secondary`)",
		["default_cwd"] = "working directory injected for terminal panes without an explicit `cwd`",
		["wait_cwd"] = "delays starting terminal panes until `default_cwd` is known",
	},
	usage = [[local tab_view = use "tab-view"

-- in a mod that subscribes to "tabs/main":
tab_view { tab = state.tab, kinds = app.kinds, scope = "tabs:main", movable = app.modifiers.secondary }]],

	example = {
		tab = { id = "example", kind = "component:empty-state", props = { title = "A tab's content", icon = "panel-bottom-open" } },
	},

	build = function(props: Props)
		local tab = props and props.tab
		if not tab then
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				ui.text { "No tab selected", tone = "muted" },
			}
		end

		if tab.root and tab.panes then
			local ids: { string } = {}
			leaf_ids(tab.root, ids)
			local panes_ui: { [string]: any } = {}
			local labels: { [string]: string } = {}
			for _, id in ids do
				local pane = tab.panes[id]
				if pane then
					local base_kind = kind_of(props.kinds, pane.kind) or (if id == tab.id then props.kind else nil)
					local body, kind = draw_leaf_body(pane, base_kind, props.default_cwd, props.wait_cwd)
					local label = pane.title or (kind and kind.title) or pane.kind
					labels[id] = label
					panes_ui[id] = pane_frame {
						title = label,
						icon = kind and kind.icon,
						focused = tab.focus == id,
						zoomed = tab.zoom == id,
						movable = props.movable,
						click_focus = true,
						carry = if props.scope then { pane = id, scope = props.scope } else nil,
						carry_label = label,
						carry_end = if props.scope then { action = "carry_end" } else nil,
						focus = { focus_pane = id },
						split_right = { split = "row", at = id },
						split_down = { split = "column", at = id },
						zoom = { zoom_pane = id },
						close = { close_pane = id },
						body,
					}
				end
			end
			return split_tree {
				root = tab.root,
				panes = panes_ui,
				labels = labels,
				zoomed = tab.zoom,
				carry_on = if props.scope then "secondary" else false,
				carry_end = if props.scope then { action = "carry_end" } else nil,
				accept = if props.scope then "pane_drop" else nil,
				scope = props.scope,
				drop_target = props.drop_target,
				drop_zone = props.drop_zone,
				drop_area = props.drop_area,
				-- `pane_frame` already draws `.pane-frame-movable` + grip handle.
				movable = false,
			}
		end

		local base_kind = props.kind or kind_of(props.kinds, tab.kind)
		local body, kind = draw_leaf_body(tab :: any, base_kind, props.default_cwd, props.wait_cwd)
		if body == nil then
			return ui.column { grow = true }
		end
		if props.scope == nil then
			return body
		end
		local label = tab.title or (kind and kind.title) or tab.kind
		return split_tree {
			root = { id = tab.id, kind = "leaf", title = label },
			panes = { [tab.id] = body },
			labels = { [tab.id] = label },
			carry_on = "secondary",
			carry_end = { action = "carry_end" },
			accept = "pane_drop",
			scope = props.scope,
			drop_target = props.drop_target,
			drop_zone = props.drop_zone,
			drop_area = props.drop_area,
			movable = props.movable,
		}
	end,
}
