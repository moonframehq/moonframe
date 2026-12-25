-- Mockups: Simple searching msgvault, with where the search is and an inbox
-- of what it found. All the mail here is made up.
-- Draw them with Simple's look: copy examples/simple/style.luau into an empty
-- folder DIR, then `moonframe --user DIR mockup render FILE`.
-- msgvault reports no progress of its own. A search is one call per year
-- (`after:` and `before:`), newest first, so the bar is what was really read.
local chat_box = use "chat-box"
local chat_markdown = use "chat-markdown"
local chat_prompt = use "chat-prompt"
local icon_button = use "icon-button"
local mail_row = use "mail-row"
local message_header = use "message-header"
local progress = use "progress"

local ASK = "Find the receipt for our washing machine in msgvault. Darty I think, a few years ago."

local function small(text: string): any
	return ui.text { text, size = "small", tone = "muted", truncate = true }
end
local function quiet(text: string): any
	return ui.text { text, size = "small", tone = "muted", style = { padding = { 2, 5 } } }
end
local function light(color: string): any
	return ui.row { width = 12, height = 12, shrink = false, style = { background = color :: any, radius = 6 } }
end

-- Simple around it ----------------------------------------------------------
local function bar(title: string): any
	return ui.row {
		height = 40, shrink = false, align = "center", gap = "small",
		style = { padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
		ui.row { gap = "small", width = 100, shrink = false, light "#ff5f57", light "#febc2e", light "#28c840" },
		ui.spacer(), small(title), ui.spacer(),
		icon_button { icon = "history", size = "small" },
		icon_button { icon = "square-pen", size = "small" },
	}
end
local function box(id: string, working: boolean): any
	return chat_box {
		working = working,
		settings = { quiet "Claude", quiet "Ask First", quiet "Opus 5.6" },
		field = ui.input { id = id, placeholder = "Ask anything", grow = true, style = { background = "#00000000", border = "none", shadow = "none", padding = { 4, 2 } } },
	}
end
local function talk(id: string, working: boolean, ...: any): any
	return ui.column {
		width = 360, height = 720, shrink = false, gap = "none",
		style = { border = "left", border_color = "border", background = "background" },
		ui.column { grow = true, justify = "end", style = { padding = { 16, 20 }, gap = 14 }, chat_prompt { text = ASK }, ... },
		ui.column { shrink = false, style = { padding = { 0, 16, 14, 16 } }, box(id, working) },
	}
end
local function app(window: any, chat: any): any
	return ui.column {
		width = 1180, height = 760, gap = "none", style = { background = "background" },
		bar "Washing machine receipt",
		ui.row { gap = "none", ui.column { width = 820, height = 720, shrink = false, gap = "none", style = { clip = true }, window }, chat },
	}
end
local function doing(text: string): any
	return ui.row { gap = "small", align = "center", shrink = false, ui.icon { name = "loader-circle", size = "small", spin = true, tone = "accent" }, small(text) }
end
local function did(text: string): any
	return ui.row { gap = "small", align = "center", shrink = false, ui.icon { name = "check", size = "small", tone = "muted" }, small(text) }
end

-- What it found -------------------------------------------------------------
local FOUND = {
	{ from = "Darty", subject = "Votre facture n° 4471 est disponible", preview = "Lave-linge Bosch Serie 6, 549,00 €. Garantie 2 ans, jusqu'au 14 mars 2023.", time = "14 Mar 2021", attachment = true, best = true },
	{ from = "Darty", subject = "Merci pour votre commande", preview = "Commande 88120: 1 × lave-linge Bosch Serie 6. Paiement accepté.", time = "14 Mar 2021" },
	{ from = "Darty", subject = "Votre livraison est confirmée", preview = "Mardi 16 mars, entre 8 h et 12 h. Reprise de l'ancien lave-linge incluse.", time = "15 Mar 2021" },
	{ from = "Camille Roux", subject = "Re: the new washing machine", preview = "It fits! Two centimetres to spare. Keep the receipt this time.", time = "16 Mar 2021", count = 4 },
	{ from = "Bosch Home", subject = "Register your appliance", preview = "Register your washing machine within 30 days for an extended warranty.", time = "20 Mar 2021" },
	{ from = "Home insurance", subject = "Your list of appliances", preview = "Washing machine: please send the receipt so we can add it to the policy.", time = "2 Apr 2021", attachment = true },
	{ from = "Darty", subject = "Votre avis nous intéresse", preview = "Que pensez-vous de votre lave-linge Bosch Serie 6 ?", time = "9 Apr 2021" },
}
local RECENT = {
	{ from = "Darty", subject = "Your loyalty card has changed", preview = "Your past purchases, washing machine included, are now under My Account.", time = "8 Nov" },
	{ from = "Leo Martin", subject = "Flat inventory", preview = "Fridge, washing machine, oven. Do you still have the receipts?", time = "3 Feb" },
	{ from = "Home insurance", subject = "Renewal: check your appliances", preview = "Washing machine (2021), dishwasher (2019). Tell us what changed.", time = "19 Sep 2025", attachment = true },
	{ from = "Camille Roux", subject = "Re: that noise again", preview = "It's the washing machine. Is it still under warranty?", time = "30 Nov 2024", count = 6 },
	{ from = "Darty", subject = "Entretien de votre lave-linge", preview = "Un détartrage par an prolonge la vie de votre machine.", time = "11 Jun 2024" },
	{ from = "Repair Café", subject = "Your booking on Saturday", preview = "Bring the pump, not the whole washing machine, please.", time = "6 Jan 2024" },
	{ from = "Darty", subject = "Votre garantie se termine", preview = "La garantie de votre lave-linge Bosch prend fin le 14 mars.", time = "1 Dec 2022" },
}
local function row(m: any, selected: boolean?): any
	return mail_row {
		from = m.from, subject = m.subject, preview = m.preview, time = m.time, count = m.count, attachment = m.attachment,
		tag = m.best and { label = "Claude's pick", icon = "sparkles", tone = "accent" } or nil,
		selected = selected, msg = "x",
	}
end
local function inbox(rows: { any }, count: number, selected: number?): any
	local drawn: { any } = {}
	for index = 1, math.min(count, #rows) do
		table.insert(drawn, ui.column { gap = "none", shrink = false, row(rows[index], index == selected) })
	end
	return ui.column { gap = "none", grow = true, style = { clip = true }, table.unpack(drawn) }
end

-- The archive, a bar a year --------------------------------------------------
local YEARS = {
	{ 2008, 0 }, { 2009, 0 }, { 2010, 0 }, { 2011, 1 }, { 2012, 0 }, { 2013, 2 }, { 2014, 0 }, { 2015, 1 }, { 2016, 3 }, { 2017, 0 },
	{ 2018, 1 }, { 2019, 2 }, { 2020, 6 }, { 2021, 11 }, { 2022, 4 }, { 2023, 0 }, { 2024, 3 }, { 2025, 1 }, { 2026, 2 },
}
-- `at` is the year being read, nil once all are; `picked` the one shown alone.
local function years(at: number?, picked: number?): any
	local drawn: { any } = {}
	for _, year in YEARS do
		local name, hits = year[1], year[2]
		local read = at == nil or name > at
		local now = name == at
		local dim = picked ~= nil and picked ~= name
		table.insert(drawn, ui.column {
			grow = true, gap = "none", align = "center", msg = "x",
			style = { padding = { 2, 0 }, radius = 6, background = if picked == name then "accent/10" else nil },
			ui.column {
				height = 52, justify = "end", align = "center", gap = "none", shrink = false,
				read and hits > 0 and ui.text { tostring(hits), size = 10, tone = "muted" },
				read and hits > 0 and ui.row { width = 24, height = 4 + hits * 3, shrink = false, style = { background = if dim then "accent/35" else "accent", radius = 3 } },
				now and ui.icon { name = "loader-circle", size = "small", spin = true, tone = "accent" },
			},
			-- The progress bar itself: a piece a year.
			ui.row { height = 4, width = 38, shrink = false, style = { margin = { 4, 0 }, radius = 2, background = if read then "accent" elseif now then "accent/45" else "muted-foreground/20" } },
			ui.text { string.format("’%02d", name % 100), size = 10, weight = if now or picked == name then "semibold" else "normal", tone = if now or picked == name then nil else "muted" },
		})
	end
	return ui.row { gap = "none", shrink = false, table.unpack(drawn) }
end
local function head(...: any): any
	return ui.column { shrink = false, gap = "small", style = { padding = { 14, 16, 10, 16 }, border = "bottom", border_color = "border" }, ... }
end
local function line(left: string, right: string, action: any): any
	return ui.row { align = "center", gap = "small", shrink = false, ui.text { left, weight = "semibold" }, small(right), ui.spacer(), action }
end
local function button(label: string, icon: string?): any
	return ui.button { label, icon = icon :: any, small = true, variant = "outline", msg = "x" }
end

local function sweep(): any
	return app(
		ui.column { grow = true, gap = "none",
			head(line("Reading 2017", "10 of 19 years · 30 found so far", button "Stop"), years(2017)),
			inbox(RECENT, 7) },
		talk("mockup-a", true, doing "Searching your archive for “lave-linge”, “washing machine”…"))
end

-- The message open beside the list.
local function reader(): any
	return ui.column {
		width = 440, shrink = false, gap = "normal", style = { padding = 18, border = "left", border_color = "border" },
		message_header { subject = "Votre facture n° 4471 est disponible", from = "Darty", recipients = "You", date = "14 Mar 2021 at 18:22" },
		ui.text { "Bonjour,", wrap = true },
		ui.text { "Merci pour votre achat. Votre facture est jointe à ce message.", wrap = true },
		ui.text { "Lave-linge Bosch Serie 6, 549,00 €. Garantie 2 ans, jusqu'au 14 mars 2023.", wrap = true, marks = { { 1, 10 } } },
		ui.row { gap = "small", align = "center", shrink = false, style = { border = "all", border_color = "border", radius = 10, padding = { 9, 12 } },
			ui.icon { name = "file-text", tone = "muted" },
			ui.column { grow = true, gap = "none", ui.text { "facture-4471.pdf", weight = "medium", truncate = true }, small "84 KB" },
			button "Open", button "Save" },
	}
end
local ANSWER = "Found it: Darty's invoice of **14 March 2021**, for a Bosch Serie 6 at €549. The PDF is attached. Its two-year warranty ended in March 2023."
local function finished(): any
	return app(
		ui.column { grow = true, gap = "none",
			head(line("11 messages in 2021", "of 37 found · all 19 years read", button("All years", "x")), years(nil, 2021)),
			ui.row { grow = true, gap = "none", align = "stretch", inbox(FOUND, 7, 1), reader() } },
		talk("mockup-b", false, did "Searched 19 years of mail", chat_markdown { text = ANSWER }))
end

-- Each search the agent tries ------------------------------------------------
local function try(state: string, query: string, result: string, value: number?): any
	local now = state == "now"
	return ui.row {
		gap = "small", align = "center", shrink = false, height = 30, msg = "x",
		style = { padding = { 0, 10 }, radius = 7, background = if now then "accent/8" else nil },
		if now then ui.icon { name = "loader-circle", size = "small", spin = true, tone = "accent" }
			elseif state == "none" then ui.icon { name = "minus", size = "small", tone = "muted" }
			else ui.icon { name = "check", size = "small", tone = "success" },
		ui.text { query, size = "small", style = { font = "mono" }, truncate = true, tone = if state == "none" then "muted" else nil },
		ui.spacer(),
		value and progress { value = value, width = 180, percent = false },
		ui.row { width = 100, justify = "end", shrink = false, small(result) },
	}
end
local function tries(): any
	return app(
		ui.column { grow = true, gap = "none",
			head(line("Third search", "37 found so far, looking for the receipt", button "Stop"),
				ui.column { gap = "none", shrink = false,
					try("none", "\"washing machine receipt\"", "nothing"),
					try("done", "lave-linge | \"washing machine\"", "37 found"),
					try("now", "from:darty lave-linge has:attachment", "2017 · 1 found", 0.53) }),
			inbox(FOUND, 7) },
		talk("mockup-c", true,
			chat_markdown { text = "Nothing with those exact words, but 37 messages with **lave-linge** too. Now only Darty's, with an attachment." },
			doing "Searching mail from Darty…"))
end

-- No window: a card in the chat ----------------------------------------------
local function card(): any
	return ui.column {
		width = 680, height = 760, gap = "none", style = { background = "background" },
		bar "Washing machine receipt",
		ui.column { grow = true, justify = "end", style = { padding = { 16, 20 }, gap = 14 },
			chat_prompt { text = ASK },
			ui.column { shrink = false, gap = "none", style = { clip = true, border = "all", border_color = "border", radius = 12, background = "card" },
				ui.column { shrink = false, style = { padding = { 12, 14 }, border = "bottom", border_color = "border" },
					progress { label = "Reading 2017", detail = "10 of 19 years · 30 found", value = 10 / 19, width = 610 } },
				inbox(FOUND, 4),
				ui.row { shrink = false, align = "center", gap = "small", msg = "x", style = { padding = { 10, 14 } },
					ui.text { "Show all 30 in a window", size = "small", weight = "medium", tone = "accent" }, ui.spacer(), ui.icon { name = "chevron-right", size = "small", tone = "muted" } } },
			doing "Searching your archive…" },
		ui.column { shrink = false, style = { padding = { 0, 16, 14, 16 } }, box("mockup-d", true) },
	}
end

-- Console: one monospace line a message, everything on one screen -------------
local MAIL = {
	-- date, from, subject, preview, size, clip, pick
	{ "26-11-08", "Darty", "Your loyalty card has changed", "Your past purchases, washing machine", "31k" },
	{ "26-02-03", "Leo Martin", "Flat inventory", "Fridge, washing machine, oven. Do you", "6k" },
	{ "25-09-19", "Home insurance", "Renewal: check your appliances", "Washing machine (2021)", "88k", true },
	{ "24-11-30", "Camille Roux", "Re: that noise again", "It's the washing machine. Is it still", "9k" },
	{ "24-06-11", "Darty", "Entretien de votre lave-linge", "Un détartrage par an prolonge", "42k" },
	{ "24-01-06", "Repair Café", "Your booking on Saturday", "Bring the pump, not the whole", "12k" },
	{ "22-12-01", "Darty", "Votre garantie se termine", "La garantie de votre lave-linge", "38k" },
	{ "22-08-22", "Leo Martin", "Re: moving day", "The washing machine goes last", "7k" },
	{ "22-05-04", "Bosch Home", "Your filter reminder", "Clean your washing machine's filter", "29k" },
	{ "22-01-17", "Camille Roux", "Leak!", "Under the washing machine. Call me", "4k" },
	{ "21-12-02", "Darty", "Vos achats de l'année", "Lave-linge Bosch Serie 6, et aussi", "51k" },
	{ "21-10-11", "Bosch Home", "Registration confirmed", "Washing machine, serial ending 208", "24k" },
	{ "21-06-28", "Home insurance", "Policy updated", "Added: washing machine, 549 €", "76k", true },
	{ "21-05-15", "Darty", "Offre: extension de garantie", "Protégez votre lave-linge 3 ans", "47k" },
	{ "21-04-09", "Darty", "Votre avis nous intéresse", "Que pensez-vous de votre lave-linge", "33k" },
	{ "21-04-02", "Home insurance", "Your list of appliances", "Washing machine: please send the", "71k", true },
	{ "21-03-20", "Bosch Home", "Register your appliance", "Register your washing machine within", "26k" },
	{ "21-03-16", "Camille Roux", "Re: the new washing machine", "It fits! Two centimetres to spare", "8k" },
	{ "21-03-15", "Darty", "Votre livraison est confirmée", "Mardi 16 mars, entre 8 h et 12 h", "35k" },
	{ "21-03-14", "Darty", "Votre facture n° 4471 est disponible", "Lave-linge Bosch Serie 6", "84k", true, true },
	{ "21-03-14", "Darty", "Merci pour votre commande", "Commande 88120: 1 × lave-linge", "40k" },
	{ "20-12-19", "Leo Martin", "Re: laundry", "Ours died too. Get a Bosch washing", "5k" },
	{ "20-11-27", "Darty", "Black Friday: lave-linge dès 299 €", "Jusqu'à dimanche seulement", "58k" },
	{ "20-10-02", "Camille Roux", "Launderette hours", "Until we have a washing machine again", "3k" },
	{ "20-09-30", "Repair Café", "We're sorry", "Your washing machine can't be saved", "11k" },
	{ "20-09-12", "Repair Café", "Booking received", "One washing machine, won't drain", "10k" },
	{ "20-02-08", "Darty", "Soldes: gros électroménager", "Lave-linge, frigos, fours", "55k" },
	{ "19-07-21", "Leo Martin", "Used washing machine?", "A friend is giving one away", "6k" },
	{ "19-03-05", "Darty", "Nos conseils lavage", "Bien doser dans votre lave-linge", "44k" },
	{ "18-05-30", "Agence Nord", "Inventory of the flat", "Washing machine: worn, works", "120k", true },
	{ "16-10-10", "Agence Nord", "Your new flat", "Kitchen, washing machine, cellar", "98k", true },
	{ "16-06-01", "Leo Martin", "Things to buy", "Bed, table, washing machine", "4k" },
	{ "16-01-22", "Darty", "Bienvenue", "Lave-linge, télé, photo: tout Darty", "36k" },
	{ "15-04-13", "Camille Roux", "Your jumper", "The washing machine ate it. Sorry", "3k" },
	{ "13-09-09", "Agence Nord", "House rules", "No washing machine after 22:00", "18k" },
	{ "13-02-02", "Leo Martin", "Re: rent", "Plus 5 € for the washing machine", "4k" },
	{ "11-08-19", "Residence Sud", "Laundry room", "The washing machine takes tokens", "9k" },
}

local MONO = 11.5
local function mono(text: string, tone: string?, weight: string?): any
	return ui.text { text, size = MONO, tone = tone, weight = weight, truncate = true, style = { font = "mono" } }
end
local function cell(width: number, text: string, tone: string?, weight: string?): any
	return ui.row { width = width, shrink = false, mono(text, tone, weight) }
end
-- An inverse bar, as a phone's title bar was.
local function strip(...: any): any
	return ui.row { height = 22, shrink = false, align = "center", gap = "small", style = { padding = { 0, 8 }, background = "foreground", color = "background" }, ... }
end
local function rule(...: any): any
	return ui.row { height = 18, shrink = false, align = "center", style = { gap = 8, padding = { 0, 8 }, background = "secondary" }, ... }
end
-- One key and what it does.
local function keys(list: { { string } }): any
	local drawn: { any } = {}
	for _, key in list do
		table.insert(drawn, ui.row { hug = true, shrink = false, style = { gap = 5 }, mono(key[1], nil, "bold"), mono(key[2], "muted") })
	end
	return ui.row { height = 22, shrink = false, align = "center", style = { gap = 16, padding = { 0, 8 }, border = "top", border_color = "border" }, table.unpack(drawn) }
end
local LIST_KEYS = { { "j/k", "move" }, { "⏎", "open" }, { "/", "filter" }, { "[ ]", "year" }, { "t", "thread" }, { "s", "save file" }, { "a", "ask Claude" }, { "?", "all" } }

-- The archive in one line: a cell a year, darker with more in it.
local function heat(at: number?, picked: number?, width: number?): any
	local drawn: { any } = {}
	for _, year in YEARS do
		local name, hits = year[1], year[2]
		local read = at == nil or name > at
		local now = name == at
		local shade = if not read then nil elseif hits == 0 then "accent/8" elseif hits < 3 then "accent/20" elseif hits < 6 then "accent/40" else "accent"
		local ink = if read and hits >= 6 then "accent-foreground" else nil
		table.insert(drawn, ui.row {
			width = width or 41, shrink = false, height = 20, align = "center", justify = "center", msg = "x",
			style = { gap = 3, background = if now then "accent/20" else shade, color = ink, border = if picked == name or now then "all" else nil, border_color = "accent" },
			ui.text { string.format("%02d", name % 100), size = 10, style = { font = "mono" }, tone = if ink then nil else "muted" },
			ui.text { if now then "…" elseif not read then "" elseif hits == 0 then "·" else tostring(hits), size = 10, weight = "bold", style = { font = "mono" } },
		})
	end
	return ui.row { shrink = false, style = { gap = 1, padding = { 3, 8 } }, table.unpack(drawn) }
end

type Look = { from: number, preview: boolean?, size: boolean?, selected: string?, zebra: boolean? }
local function message(m: any, look: Look, index: number): any
	local on = look.selected == m[1] .. m[3]
	return ui.row {
		height = 18, shrink = false, align = "center", msg = "x",
		style = { gap = 8, padding = { 0, 8 }, background = if on then "accent" elseif index % 2 == 0 then "muted-foreground/5" else nil, color = if on then "accent-foreground" else nil },
		cell(8, if m[7] then "★" else "", if on then nil else "accent", "bold"),
		cell(58, m[1], if on then nil else "muted"),
		cell(look.from, m[2], nil, if m[7] then "bold" else "medium"),
		ui.row {
			grow = true, style = { gap = 8, clip = true },
			ui.row { shrink = not look.preview, hug = true, mono(m[3], nil, if m[7] then "bold" else nil) },
			look.preview and ui.row { grow = true, mono(m[4], if on then nil else "muted") },
		},
		cell(8, if m[6] then "@" else "", if on then nil else "muted"),
		look.size and ui.row { width = 30, shrink = false, justify = "end", mono(m[5], if on then nil else "muted") },
	}
end
local function messages(first: number, last: number, look: Look): any
	local drawn: { any } = {}
	for index = first, math.min(last, #MAIL) do
		table.insert(drawn, message(MAIL[index], look, index))
	end
	return ui.column { gap = "none", grow = true, style = { clip = true }, table.unpack(drawn) }
end
local function columns(look: Look): any
	return rule(cell(8, ""), cell(58, "DATE", "muted"), cell(look.from, "FROM", "muted"), ui.row { grow = true, mono(if look.preview then "SUBJECT / TEXT" else "SUBJECT", "muted") }, cell(8, "@", "muted"), look.size and ui.row { width = 30, shrink = false, justify = "end", mono("SIZE", "muted") })
end
local function query(mark: string, text: string, hits: string, time: string, now: boolean?): any
	return ui.row {
		height = 17, shrink = false, align = "center", style = { gap = 8, padding = { 0, 8 } },
		cell(8, mark, if now then "accent" else "muted", "bold"),
		ui.row { grow = true, mono(text, if mark == "-" then "muted" else nil) },
		ui.row { width = 64, shrink = false, justify = "end", mono(hits, if now then nil else "muted") },
		ui.row { width = 44, shrink = false, justify = "end", mono(time, "muted") },
	}
end

local PICK = "21-03-14Votre facture n° 4471 est disponible"
local function console_list(): any
	local look: Look = { from = 104, preview = true, size = true, selected = "26-11-08Your loyalty card has changed" }
	return app(
		ui.column { grow = true, gap = "none",
			strip(mono("MSGVAULT", nil, "bold"), mono 'lave-linge | "washing machine"', ui.spacer(), mono("2017  10/19  30 hits", nil, "bold")),
			heat(2017), columns(look), messages(1, 30, look), keys(LIST_KEYS) },
		talk("mockup-e", true, doing "Searching your archive…"))
end

local function body(...: string): any
	local drawn: { any } = {}
	for _, text in { ... } do
		table.insert(drawn, ui.text { text, size = MONO, wrap = true, style = { font = "mono" } })
	end
	return ui.column { shrink = false, style = { padding = { 6, 8 }, gap = 6 }, table.unpack(drawn) }
end
local function field_line(name: string, value: string): any
	return ui.row { height = 17, shrink = false, style = { gap = 8, padding = { 0, 8 } }, cell(38, name, "muted"), mono(value) }
end
local function open_mail(at: string): any
	return ui.column {
		shrink = false, gap = "none",
		rule(mono(at, "muted"), mono("Votre facture n° 4471 est disponible", nil, "bold"), ui.spacer(), mono("84k", "muted")),
		field_line("From", "Darty"), field_line("To", "You"), field_line("Date", "Sun 14 Mar 2021 18:22"),
		body("Bonjour,", "Merci pour votre achat. Votre facture est jointe à ce message.", "Lave-linge Bosch Serie 6, 549,00 €. Garantie 2 ans, jusqu'au 14 mars 2023."),
		ui.row { shrink = false, height = 22, align = "center", style = { gap = 12, padding = { 0, 8 } }, mono("@ facture-4471.pdf  84k", nil, "bold"), mono("o open", "accent"), mono("s save", "accent") },
	}
end
local function console_split(): any
	local look: Look = { from = 104, preview = true, size = true, selected = PICK }
	return app(
		ui.column { grow = true, gap = "none",
			strip(mono("MSGVAULT", nil, "bold"), mono "37 hits, 19 years, 3 queries, 1.4s", ui.spacer(), mono("★ 1 pick", nil, "bold")),
			query("-", '"washing machine receipt"', "0", "0.5s"),
			query("+", 'lave-linge | "washing machine"', "37", "0.5s"),
			query("+", "from:darty lave-linge has:attachment", "1", "0.4s"),
			heat(nil), columns(look), messages(11, 30, look),
			open_mail "20/37", keys(LIST_KEYS) },
		talk("mockup-f", false, did "Searched 19 years of mail", chat_markdown { text = ANSWER }))
end

-- Everything at once: years and senders at the left, list, message.
local function tally(name: string, hits: number, most: number, on: boolean?): any
	return ui.row {
		height = 17, shrink = false, align = "center", msg = "x", style = { gap = 6, padding = { 0, 8 }, background = if on then "accent" else nil, color = if on then "accent-foreground" else nil },
		cell(84, name, if on or hits > 0 then nil else "muted"),
		ui.row { grow = true, ui.row { width = math.floor(34 * hits / most), height = 7, style = { background = if on then "accent-foreground" else "accent/50" } } },
		ui.row { width = 16, shrink = false, justify = "end", mono(if hits == 0 then "·" else tostring(hits), if on then nil else "muted") },
	}
end
local function console_panes(): any
	local side: { any } = { rule(mono("YEAR", "muted")) }
	for index = #YEARS, 1, -1 do
		table.insert(side, tally(tostring(YEARS[index][1]), YEARS[index][2], 11, YEARS[index][1] == 2021))
	end
	table.insert(side, rule(mono("FROM", "muted")))
	for _, who in { { "Darty", 13 }, { "Leo Martin", 6 }, { "Camille Roux", 5 }, { "Bosch Home", 3 }, { "Home insuran", 3 }, { "Repair Café", 3 }, { "Agence Nord", 3 } } do
		table.insert(side, tally(who[1] :: any, who[2] :: any, 14))
	end
	table.insert(side, rule(mono("HAS", "muted")))
	table.insert(side, tally("file", 6, 14))
	table.insert(side, tally("reply", 5, 14))
	local look: Look = { from = 104, preview = true, size = true, selected = PICK }
	return app(
		ui.column { grow = true, gap = "none",
			strip(mono("MSGVAULT", nil, "bold"), mono "37 hits, 19 years, 3 queries, 1.4s", ui.spacer(), mono("2021: 11", nil, "bold")),
			ui.row { grow = true, gap = "none", align = "stretch",
				ui.column { width = 168, shrink = false, gap = "none", style = { border = "right", border_color = "border" }, table.unpack(side) },
				ui.column { grow = true, gap = "none", columns(look), messages(11, 21, look), open_mail "10/11",
					rule(mono("QUERIES", "muted")),
					query("-", '"washing machine receipt"', "0", "0.5s"),
					query("+", 'lave-linge | "washing machine"', "37", "0.5s"),
					query("+", "from:darty lave-linge has:attachment", "1", "0.4s"),
					ui.column { height = 60, shrink = true } } },
			keys(LIST_KEYS) },
		talk("mockup-g", false, did "Searched 19 years of mail", chat_markdown { text = ANSWER }))
end

local function console_card(): any
	local look: Look = { from = 104, preview = true, selected = PICK }
	return ui.column {
		width = 680, height = 560, gap = "none", style = { background = "background" },
		bar "Washing machine receipt",
		ui.column { grow = true, justify = "end", style = { padding = { 16, 20 }, gap = 14 },
			chat_prompt { text = ASK },
			ui.column { shrink = false, gap = "none", style = { clip = true, border = "all", border_color = "border", radius = 6 },
				strip(mono("MSGVAULT", nil, "bold"), mono "37 hits, 3 queries", ui.spacer(), mono("⏎ window", nil, "bold")),
				heat(nil, 2021, 32),
				ui.column { gap = "none", shrink = false, height = 198, messages(11, 21, look) } },
			chat_markdown { text = ANSWER } },
		ui.column { shrink = false, style = { padding = { 0, 16, 14, 16 } }, box("mockup-h", false) },
	}
end

return {
	ask = "search msgvault from Simple: progress, and an inbox of what it found",
	width = 1180,
	height = 760,
	variants = {
		{ name = "Year by year", note = "The bar is your archive, one piece a year, filled as each is read. Mail lands under it at once.", body = sweep() },
		{ name = "Year by year, finished", note = "The same window when done: click a year to filter, a message to read it. Claude's pick is marked.", body = finished() },
		{ name = "Search by search", note = "Shows every query Claude tries, each with its count. Best for seeing why; takes more reading.", body = tries() },
		{ name = "In the chat", note = "One bar and the top few in a card, with no window until you ask. Smallest, but no reader or filter.", width = 680, body = card() },
		{ name = "Console list", note = "One line a message: 30 at once. The years are one row of cells, darker with more mail.", body = console_list() },
		{ name = "Console split", note = "Queries, years, list and the open message stacked. Moved by keys, as a BlackBerry was.", body = console_split() },
		{ name = "Console panes", note = "Years and senders as filters at the left. Shows the most; the busiest.", body = console_panes() },
		{ name = "Console in the chat", note = "The small card: the years and 11 messages in the room four took.", width = 680, height = 560, body = console_card() },
	},
}
