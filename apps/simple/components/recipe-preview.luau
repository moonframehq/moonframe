-- Miniature interface preview for an App ideas prompt row: one `ui.paths`
-- element per preview, following light and dark themes via semantic tokens.

type Spec = { marks: string, lines: { { points: { number }, color: string, stroke: number?, dashed: boolean? } }? }
type Props = { id: string, width: number?, height: number? }

-- Virtual canvas coordinates scaled to `width x height`.
local CANVAS_W, CANVAS_H = 200, 114
local DEFAULT_W, DEFAULT_H = 120, 68

-- Window titlebar shared by every miniature preview.
local CHROME = "0,0,200,14,secondary;6,5,4,4,#f87171;13,5,4,4,#fbbf24;20,5,4,4,#4ade80;68,5,64,4,muted-foreground/30;"

local PREVIEWS: { [string]: Spec } = {
	-- keep-sorted start
	["coding-agents"] = {
		marks = "8,20,38,87,card;13,27,26,5,accent/25;13,36,24,4,muted-foreground/45;13,45,28,4,muted-foreground/35;13,54,22,4,muted-foreground/35;50,20,66,87,card;56,28,50,12,secondary;56,45,54,14,accent/18;56,64,46,12,secondary;56,90,54,10,border;120,20,72,46,#181b22;126,28,36,4,#4ade80;126,36,48,4,#f87171;126,44,40,4,#94a3b8;120,70,72,37,#0f1117;126,78,34,4,#38bdf8;126,86,46,4,#64748b",
	},
	["team-chat"] = {
		marks = "8,20,16,87,secondary;12,26,8,8,accent;12,39,8,8,muted-foreground/35;12,52,8,8,muted-foreground/35;28,20,34,87,card;33,27,24,5,accent/25;33,37,22,4,muted-foreground/45;33,46,20,4,muted-foreground/35;33,55,24,4,muted-foreground/35;66,20,78,87,card;72,28,8,8,accent/60;84,29,34,4,foreground/65;84,36,52,4,muted-foreground/40;72,49,8,8,success/60;84,50,28,4,foreground/65;84,57,48,4,muted-foreground/40;72,70,8,8,warning/60;84,71,36,4,foreground/65;72,91,66,10,secondary;148,20,44,87,card;153,27,28,4,accent;153,37,34,14,secondary;153,56,34,14,accent/18",
	},
	agents = {
		marks = "10,20,56,40,#111318;72,20,56,40,#111318;134,20,56,40,#111318;10,66,56,40,#111318;72,66,56,40,#111318;134,66,56,40,#111318;16,26,7,7,#fbbf24;78,26,7,7,#f472b6;140,26,7,7,#38bdf8;16,72,7,7,#4ade80;78,72,7,7,#a78bfa;140,72,7,7,#fb7185;27,28,28,3,#cbd5e1;89,28,26,3,#cbd5e1;151,28,30,3,#cbd5e1;27,74,26,3,#cbd5e1;89,74,30,3,#cbd5e1;151,74,24,3,#cbd5e1;16,44,6,10,#fbbf24;25,40,6,14,#fbbf24;34,46,6,8,#fbbf24;43,38,6,16,#fbbf24;78,46,6,8,#f472b6;87,41,6,13,#f472b6;96,38,6,16,#f472b6;105,43,6,11,#f472b6;140,42,6,12,#38bdf8;149,46,6,8,#38bdf8;158,38,6,16,#38bdf8;167,43,6,11,#38bdf8;16,86,6,14,#4ade80;25,90,6,10,#4ade80;34,84,6,16,#4ade80;43,88,6,12,#4ade80;78,84,6,16,#a78bfa;87,89,6,11,#a78bfa;96,86,6,14,#a78bfa;105,91,6,9,#a78bfa;140,88,6,12,#fb7185;149,84,6,16,#fb7185;158,90,6,10,#fb7185;167,86,6,14,#fb7185",
	},
	archive = {
		marks = "8,20,184,26,card;16,36,8,6,accent/50;28,32,8,10,accent/65;40,28,8,14,accent/80;52,34,8,8,accent/50;64,26,8,16,accent;76,30,8,12,accent/75;88,24,8,18,accent;100,32,8,10,accent/60;112,28,8,14,accent/80;124,35,8,7,accent/45;136,27,8,15,accent/85;148,31,8,11,accent/70;160,25,8,17,accent;172,33,8,9,accent/55;8,50,110,57,card;14,57,6,6,accent;25,58,34,4,foreground/65;64,58,46,4,muted-foreground/40;14,71,6,6,success;25,72,30,4,foreground/65;64,72,48,4,muted-foreground/40;14,85,6,6,warning;25,86,38,4,foreground/65;64,86,40,4,muted-foreground/40;122,50,70,57,card;129,58,46,5,foreground/70;129,69,54,4,muted-foreground/40;129,78,48,4,muted-foreground/40;129,90,26,10,accent/20;159,90,26,10,secondary",
	},
	artwork = {
		marks = "8,20,96,87,card;15,27,82,60,accent/22;24,36,64,42,warning/45;36,46,40,22,accent/75;15,93,42,5,foreground/65;68,93,29,5,muted-foreground/40;108,20,84,48,card;115,27,44,5,foreground/70;115,37,68,4,muted-foreground/40;115,45,60,4,muted-foreground/40;115,53,66,4,muted-foreground/30;108,72,84,35,card;115,82,6,14,accent;124,78,6,22,accent/80;133,84,6,10,accent/65;142,76,6,26,accent;151,81,6,16,accent/75;160,85,6,8,accent/55;169,79,6,20,accent/85;178,83,6,12,accent/65",
	},
	assistant = {
		marks = "8,20,40,87,card;13,27,30,10,accent/20;13,42,26,4,muted-foreground/45;13,52,30,4,muted-foreground/35;13,62,22,4,muted-foreground/35;52,20,86,87,card;60,28,46,12,secondary;68,45,62,26,accent/14;73,51,48,4,foreground/65;73,59,40,4,muted-foreground/45;60,91,70,10,border;142,20,50,87,card;148,27,34,5,accent;148,38,38,32,secondary;148,76,38,22,accent/18",
	},
	audience = {
		marks = "8,20,184,42,card;14,26,38,4,muted-foreground/45;14,34,26,6,accent;8,66,58,41,card;71,66,58,41,card;134,66,58,41,card;14,72,46,14,accent/22;77,72,46,14,success/25;140,72,46,14,warning/25;14,91,34,4,foreground/65;77,91,38,4,foreground/65;140,91,30,4,foreground/65;14,98,44,4,accent/70;77,98,28,4,success/70;140,98,36,4,warning/70",
		lines = { { points = { 56, 52, 82, 46, 108, 48, 134, 34, 160, 38, 184, 26 }, color = "accent", stroke = 2 } },
	},
	audio = {
		marks = "8,20,46,87,card;13,27,36,12,accent/20;13,44,36,12,secondary;13,61,36,12,secondary;58,20,134,42,#181b22;68,36,5,10,#818cf8;76,30,5,22,#818cf8;84,34,5,14,#818cf8;92,26,5,30,#38bdf8;100,32,5,18,#38bdf8;108,28,5,26,#818cf8;116,35,5,12,#818cf8;124,27,5,28,#4ade80;132,33,5,16,#4ade80;140,30,5,22,#818cf8;148,36,5,10,#818cf8;156,29,5,24,#38bdf8;164,34,5,14,#818cf8;172,37,5,8,#818cf8;58,66,134,41,card;66,73,46,5,foreground/65;66,84,116,4,muted-foreground/40;66,93,96,4,muted-foreground/35",
	},
	automation = {
		marks = "8,20,58,22,card;71,20,58,22,card;134,20,58,22,card;14,25,24,4,muted-foreground/45;14,32,32,6,accent;77,25,24,4,muted-foreground/45;77,32,32,6,success;140,25,24,4,muted-foreground/45;140,32,32,6,warning;8,46,90,61,card;14,53,36,18,accent/18;54,53,38,18,success/18;14,76,36,18,warning/18;54,76,38,18,secondary;102,46,90,61,card;108,54,6,6,success;118,55,44,4,foreground/60;168,55,18,4,success/60;108,68,6,6,success;118,69,38,4,foreground/60;168,69,18,4,success/60;108,82,6,6,danger;118,83,46,4,foreground/60;168,83,18,4,danger/60;108,95,6,6,accent;118,96,40,4,foreground/60",
	},
	cash = {
		marks = "8,20,124,87,card;14,26,48,5,foreground/65;136,20,56,87,card;142,27,36,4,foreground/65;142,38,44,18,warning/20;146,43,28,4,foreground/65;146,50,18,3,warning;142,61,44,18,accent/18;146,66,30,4,foreground/65;146,73,20,3,accent;142,84,44,18,success/18;146,89,26,4,foreground/65",
		lines = {
			{ points = { 16, 84, 124, 84 }, color = "danger", stroke = 1.2, dashed = true },
			{ points = { 16, 66, 36, 58, 56, 72, 76, 52, 96, 78, 110, 62, 124, 48 }, color = "accent", stroke = 2.2 },
		},
	},
	code = {
		marks = "8,20,38,87,card;13,28,24,4,muted-foreground/45;13,38,28,4,accent;13,48,20,4,muted-foreground/35;13,58,26,4,muted-foreground/35;13,68,22,4,muted-foreground/35;50,20,142,54,#181b22;58,28,46,4,#818cf8;66,37,78,4,#4ade80;66,46,60,4,#94a3b8;58,55,86,4,#fbbf24;58,64,52,4,#cbd5e1;50,78,142,29,#0f1117;58,86,54,4,#38bdf8;58,95,84,4,#64748b",
	},
	compliance = {
		marks = "8,20,104,87,card;14,27,92,16,danger/15;20,32,6,6,danger;30,33,54,4,foreground/70;14,48,92,16,warning/16;20,53,6,6,warning;30,54,48,4,foreground/70;14,69,92,16,secondary;20,74,6,6,success;30,75,58,4,foreground/65;14,89,92,13,secondary;116,20,76,87,card;122,27,46,5,foreground/70;122,38,26,4,muted-foreground/45;154,38,30,4,foreground/65;122,48,26,4,muted-foreground/45;154,48,26,4,accent;122,60,64,2,border;126,69,6,6,accent;136,70,44,4,muted-foreground/50;126,82,6,6,success;136,83,38,4,muted-foreground/40;126,95,6,6,muted-foreground/40;136,96,42,4,muted-foreground/35",
	},
	console = {
		marks = "8,20,184,87,#14171f;8,20,184,11,#1e2330;14,24,34,4,#e2e8f0;148,24,38,4,#4ade80;14,36,18,4,#475569;38,36,14,4,#4ade80;58,36,30,4,#cbd5e1;94,36,70,4,#64748b;14,45,18,4,#475569;38,45,14,4,#4ade80;58,45,30,4,#cbd5e1;94,45,52,4,#64748b;14,54,18,4,#475569;38,54,14,4,#f87171;58,54,30,4,#cbd5e1;94,54,84,4,#64748b;14,63,18,4,#475569;38,63,14,4,#4ade80;58,63,30,4,#cbd5e1;94,63,60,4,#64748b;14,72,18,4,#475569;38,72,14,4,#fbbf24;58,72,30,4,#cbd5e1;94,72,76,4,#64748b;14,81,18,4,#475569;38,81,14,4,#4ade80;58,81,30,4,#cbd5e1;94,81,48,4,#64748b;8,92,184,15,#3b1d24;14,97,6,6,#f87171;26,98,62,4,#fecaca",
	},
	dashboard = {
		marks = "8,20,58,24,card;71,20,58,24,card;134,20,58,24,card;14,25,22,4,muted-foreground/45;14,33,34,6,accent;77,25,26,4,muted-foreground/45;77,33,30,6,success;140,25,20,4,muted-foreground/45;140,33,36,6,warning;8,48,116,59,card;18,86,10,14,accent/45;33,76,10,24,accent/70;48,80,10,20,accent/60;63,66,10,34,accent;78,72,10,28,accent/80;93,60,10,40,accent;108,68,10,32,accent/75;128,48,64,59,card;134,56,42,4,foreground/65;134,67,52,4,muted-foreground/40;134,76,46,4,muted-foreground/35;134,85,50,4,muted-foreground/40;134,94,38,4,accent/60",
	},
	desktop = {
		marks = "8,20,184,74,secondary/80;14,25,84,48,card;14,25,84,10,accent/22;20,42,56,4,foreground/60;20,51,44,4,muted-foreground/40;104,25,82,30,card;104,25,82,9,success/25;110,41,48,4,foreground/60;104,59,82,30,card;104,59,82,9,warning/25;110,75,54,4,foreground/60;42,97,116,10,card;60,99,10,6,accent;76,99,10,6,success;92,99,10,6,warning;108,99,10,6,muted-foreground/45;124,99,10,6,muted-foreground/45",
	},
	diagram = {
		marks = "8,20,184,87,card;22,34,46,22,accent/22;28,43,32,4,accent;106,34,48,22,success/24;113,43,34,4,success;106,74,48,22,warning/26;113,83,34,4,warning;162,26,24,22,warning/35",
		lines = {
			{ points = { 68, 45, 106, 45 }, color = "accent", stroke = 1.8 },
			{ points = { 130, 56, 130, 74 }, color = "accent", stroke = 1.8 },
		},
	},
	feeds = {
		marks = "8,20,38,87,card;13,27,28,5,accent;13,38,24,4,muted-foreground/45;13,48,28,4,muted-foreground/35;13,58,20,4,muted-foreground/35;50,20,56,87,card;54,25,48,18,accent/16;58,30,32,4,foreground/70;58,37,40,3,muted-foreground/45;54,47,48,16,secondary;58,52,36,4,foreground/60;54,67,48,16,secondary;58,72,28,4,foreground/60;110,20,82,87,card;117,28,56,6,foreground/75;117,40,68,4,muted-foreground/45;117,49,64,4,muted-foreground/40;117,58,68,4,muted-foreground/40;117,67,54,4,muted-foreground/35;117,79,66,4,muted-foreground/35",
	},
	files = {
		marks = "8,20,184,12,card;14,24,22,4,muted-foreground/45;42,24,26,4,accent;8,36,44,71,card;13,43,34,9,accent/20;13,56,28,4,muted-foreground/45;13,65,32,4,muted-foreground/40;13,74,24,4,muted-foreground/35;56,36,56,71,card;61,43,46,9,secondary;61,56,46,9,accent/16;61,69,38,4,muted-foreground/45;61,79,42,4,muted-foreground/35;116,36,76,71,card;134,46,40,30,accent/20;126,84,56,4,foreground/65;134,93,40,4,muted-foreground/40",
	},
	gallery = {
		marks = "8,20,86,48,card;13,25,76,30,accent/22;13,59,46,4,foreground/65;98,20,44,48,card;103,25,34,30,success/24;103,59,28,4,foreground/60;146,20,46,48,card;151,25,36,30,warning/24;151,59,30,4,foreground/60;8,72,58,35,card;13,77,48,18,secondary;13,99,34,4,foreground/60;70,72,122,35,card;75,77,112,18,accent/16;75,99,56,4,foreground/65",
	},
	git = {
		marks = "8,20,84,87,card;20,30,7,7,accent;32,31,48,4,foreground/70;20,46,7,7,accent;32,47,42,4,foreground/60;32,62,7,7,success;44,63,38,4,foreground/60;20,78,7,7,accent;32,79,46,4,foreground/60;20,94,7,7,muted-foreground/50;32,95,40,4,muted-foreground/45;96,20,96,87,card;103,28,54,5,foreground/70;103,40,82,11,success/22;107,44,58,3,success;103,55,82,11,danger/20;107,59,48,3,danger;103,70,82,11,success/22;107,74,64,3,success;103,85,82,10,secondary",
		lines = {
			{ points = { 23, 33, 23, 97 }, color = "accent", stroke = 1.6 },
			{ points = { 23, 49, 35, 65, 23, 81 }, color = "success", stroke = 1.6 },
		},
	},
	helpdesk = {
		marks = "8,20,66,87,card;13,26,56,18,danger/14;18,31,6,6,danger;28,31,34,4,foreground/70;28,38,24,3,muted-foreground/45;13,48,56,18,warning/16;18,53,6,6,warning;28,53,32,4,foreground/65;13,70,56,18,secondary;18,75,6,6,accent;28,75,36,4,foreground/60;78,20,68,87,card;84,28,46,14,secondary;96,47,44,14,accent/18;84,66,50,14,secondary;84,91,56,10,border;150,20,42,87,card;155,27,28,4,foreground/70;155,38,32,4,success;155,48,26,4,muted-foreground/45;155,58,30,4,muted-foreground/45;155,68,24,4,warning",
	},
	inspector = {
		marks = "8,20,38,87,card;13,28,24,4,muted-foreground/45;18,38,22,4,accent;22,48,20,4,muted-foreground/40;18,58,22,4,muted-foreground/40;50,20,90,87,card;62,36,66,52,accent/14;68,43,54,14,card;68,61,24,20,accent/30;96,61,26,20,secondary;144,20,48,87,card;150,28,28,4,foreground/70;150,39,36,4,secondary;150,39,22,4,accent;150,51,36,4,secondary;150,51,30,4,accent;150,63,36,4,secondary;150,63,16,4,accent;150,78,36,12,secondary",
	},
	knowledge = {
		marks = "8,20,40,87,card;14,28,26,4,muted-foreground/45;14,39,28,4,accent;14,50,22,4,muted-foreground/40;14,61,26,4,muted-foreground/35;14,72,20,4,muted-foreground/35;52,20,92,87,card;60,28,48,6,foreground/75;60,40,76,4,muted-foreground/45;60,49,68,4,muted-foreground/40;60,58,36,4,accent;60,70,72,4,muted-foreground/35;60,79,58,4,muted-foreground/35;148,20,44,87,card;154,28,28,4,accent;154,39,32,14,accent/18;154,57,32,14,secondary;154,75,32,14,secondary",
	},
	launcher = {
		marks = "28,22,144,84,card;36,29,128,14,secondary;42,34,54,4,foreground/70;36,48,128,14,accent/18;42,53,48,4,accent;134,52,24,6,accent/25;36,66,128,12,secondary/60;42,70,42,4,foreground/60;138,70,20,4,muted-foreground/35;36,82,128,12,secondary/60;42,86,58,4,foreground/60;138,86,20,4,muted-foreground/35",
	},
	leads = {
		marks = "8,20,58,24,card;71,20,58,24,card;134,20,58,24,card;14,25,22,4,muted-foreground/45;14,33,34,6,accent;77,25,26,4,muted-foreground/45;77,33,30,6,success;140,25,22,4,muted-foreground/45;140,33,28,6,warning;8,48,184,59,card;18,84,11,17,accent/45;35,74,11,27,accent/65;52,79,11,22,accent/55;69,64,11,37,accent/85;86,70,11,31,accent/75;103,58,11,43,accent;120,66,11,35,accent/80;137,61,11,40,accent/90;154,72,11,29,accent/70;171,62,11,39,accent",
	},
	machines = {
		marks = "8,20,46,87,card;13,27,36,14,accent/20;18,32,6,6,success;27,33,18,4,foreground/70;13,46,36,14,secondary;18,51,6,6,success;27,52,16,4,foreground/60;13,65,36,14,secondary;18,70,6,6,muted-foreground/40;27,71,18,4,muted-foreground/50;58,20,134,87,#14171f;66,28,118,58,#1f2430;74,36,54,32,#2b3242;134,36,42,32,#252b38;66,92,48,9,accent;120,92,28,9,#2b3242",
	},
	mail = {
		marks = "8,20,34,87,card;13,28,24,5,accent;13,40,22,4,muted-foreground/45;13,50,20,4,muted-foreground/35;13,60,24,4,muted-foreground/35;46,20,56,87,card;50,25,48,17,accent/16;54,30,5,5,accent;62,30,28,4,foreground/70;62,36,32,3,muted-foreground/45;50,46,48,16,secondary;54,51,30,4,foreground/60;54,57,38,3,muted-foreground/40;50,66,48,16,secondary;54,71,26,4,foreground/60;50,86,48,16,secondary;106,20,86,87,card;114,28,54,6,foreground/75;114,40,70,4,muted-foreground/45;114,49,64,4,muted-foreground/40;114,58,68,4,muted-foreground/40;114,70,50,4,muted-foreground/35;114,90,70,11,secondary",
	},
	maps = {
		marks = "8,20,54,87,card;13,26,44,16,accent/18;18,32,30,4,accent;13,46,44,16,secondary;18,52,28,4,foreground/60;13,66,44,16,secondary;18,72,32,4,foreground/60;66,20,126,87,success/16;66,20,42,87,#5b8def/28;114,28,7,7,accent;132,68,7,7,accent;148,92,7,7,danger",
		lines = { { points = { 117, 31, 104, 54, 135, 71, 151, 95 }, color = "accent", stroke = 2.6 } },
	},
	messages = {
		marks = "8,20,46,87,card;13,26,36,15,accent/18;17,31,6,6,accent;26,32,18,4,foreground/70;13,45,36,15,secondary;17,50,6,6,success;26,51,16,4,foreground/60;13,64,36,15,secondary;17,69,6,6,warning;26,70,18,4,foreground/60;58,20,90,87,card;65,28,48,14,secondary;86,47,54,14,accent/80;65,66,42,14,secondary;65,91,76,10,border;152,20,40,87,card;164,28,16,16,accent/30;158,50,28,4,foreground/65;158,59,24,4,muted-foreground/40;158,72,28,4,muted-foreground/35",
	},
	monitoring = {
		marks = "8,20,58,22,card;71,20,58,22,card;134,20,58,22,card;14,27,6,6,success;24,28,28,4,foreground/65;77,27,6,6,warning;87,28,26,4,foreground/65;140,27,6,6,danger;150,28,30,4,foreground/65;8,46,120,61,card;132,46,60,61,card;138,54,6,6,danger;148,55,36,4,foreground/65;138,68,6,6,warning;148,69,32,4,foreground/60;138,82,6,6,success;148,83,38,4,muted-foreground/50;138,95,6,6,success;148,96,30,4,muted-foreground/45",
		lines = {
			{ points = { 16, 66, 120, 66 }, color = "danger", stroke = 1.2, dashed = true },
			{ points = { 16, 90, 34, 82, 52, 86, 70, 60, 88, 76, 106, 56, 120, 72 }, color = "accent", stroke = 2 },
		},
	},
	movies = {
		marks = "8,20,184,87,#14171f;16,27,36,50,#6366f1;58,27,36,50,#ec4899;100,27,36,50,#38bdf8;142,27,36,50,#f59e0b;16,84,162,15,#242936;24,89,6,6,#4ade80;36,90,94,4,#64748b;36,90,52,4,#818cf8",
	},
	music = {
		marks = "12,21,38,38,accent/35;56,21,38,38,#f472b6/40;100,21,38,38,#38bdf8/40;144,21,38,38,success/35;12,64,176,14,card;18,69,48,4,foreground/65;120,69,58,4,muted-foreground/40;12,83,176,22,#181b22;20,89,10,10,accent;38,92,118,4,#3f3f46;38,92,68,4,#818cf8;164,90,14,8,#3f3f46",
	},
	planner = {
		marks = "10,20,180,14,card;15,23,20,8,accent;40,23,20,8,secondary;65,23,20,8,secondary;90,23,20,8,secondary;115,23,20,8,secondary;140,23,20,8,secondary;165,23,20,8,secondary;10,39,180,6,secondary;10,39,102,6,accent;10,50,106,57,card;17,58,6,6,success;28,59,66,4,muted-foreground/45;17,73,6,6,border;28,74,58,4,foreground/70;17,88,6,6,border;28,89,48,4,foreground/70;122,50,68,57,card;129,57,34,4,accent;129,67,52,4,muted-foreground/40;129,76,46,4,muted-foreground/35;129,85,50,4,muted-foreground/35",
	},
	providers = {
		marks = "8,20,184,13,card;14,24,18,5,success;38,24,96,5,secondary;160,23,26,7,accent;8,37,90,70,card;14,44,44,4,foreground/65;14,54,74,8,secondary;14,66,74,8,warning/24;14,78,74,8,secondary;14,90,54,8,secondary;102,37,90,70,card;108,44,44,4,foreground/65;108,54,74,8,secondary;108,66,74,8,danger/22;108,78,74,8,secondary;108,90,58,8,success/22",
	},
	records = {
		marks = "8,20,184,13,card;14,24,28,5,accent;48,24,28,5,muted-foreground/35;82,24,24,5,muted-foreground/35;8,37,184,70,card;8,37,184,13,secondary;14,56,38,4,foreground/70;62,55,28,7,accent/22;102,56,34,4,muted-foreground/45;152,56,28,4,accent/75;14,69,34,4,foreground/70;62,68,28,7,success/25;102,69,38,4,muted-foreground/45;152,69,24,4,accent/75;14,82,42,4,foreground/70;62,81,28,7,accent/22;102,82,30,4,muted-foreground/45;152,82,28,4,accent/75;14,95,36,4,foreground/70;62,94,28,7,warning/26;102,95,36,4,muted-foreground/45;152,95,22,4,accent/75",
	},
	research = {
		marks = "8,20,52,87,card;14,28,6,6,success;24,29,30,4,foreground/65;14,42,6,6,success;24,43,26,4,foreground/65;14,56,6,6,border;24,57,28,4,muted-foreground/50;14,70,6,6,border;24,71,24,4,muted-foreground/45;64,20,128,87,card;64,20,128,14,secondary;70,40,28,4,foreground/70;106,40,22,4,accent;138,40,42,4,muted-foreground/45;70,54,32,4,foreground/70;106,54,22,4,success;138,54,38,4,muted-foreground/45;70,68,26,4,foreground/70;106,68,22,4,warning;138,68,44,4,muted-foreground/45;70,82,30,4,foreground/70;106,82,22,4,accent;138,82,36,4,muted-foreground/45",
	},
	reviews = {
		marks = "8,20,58,22,card;71,20,58,22,card;134,20,58,22,card;14,25,24,4,muted-foreground/45;14,32,28,6,accent;77,25,26,4,muted-foreground/45;77,32,24,6,success;140,25,22,4,muted-foreground/45;140,32,26,6,danger;8,46,96,61,card;16,60,64,7,accent;16,74,48,7,success/80;16,88,32,7,danger/75;108,46,84,61,card;114,54,6,6,success;124,55,44,4,foreground/65;114,68,6,6,danger;124,69,48,4,foreground/65;114,82,6,6,warning;124,83,38,4,foreground/65;114,95,6,6,success;124,96,42,4,muted-foreground/50",
	},
	sales = {
		marks = "8,20,58,87,secondary/80;71,20,58,87,secondary/80;134,20,58,87,secondary/80;14,25,24,4,warning;42,25,18,4,muted-foreground/45;77,25,26,4,accent;106,25,18,4,muted-foreground/45;140,25,20,4,success;168,25,18,4,muted-foreground/45;13,34,48,22,card;17,40,30,4,foreground/65;17,48,20,4,warning/80;13,60,48,20,card;17,66,26,4,foreground/65;76,34,48,24,card;80,40,34,4,foreground/65;80,48,24,4,accent;76,62,48,20,card;80,68,28,4,foreground/65;139,34,48,22,card;143,40,30,4,foreground/65;143,48,22,4,success",
	},
	scanner = {
		marks = "8,20,104,87,#111318;16,28,88,58,#232938;34,40,52,34,#38bdf8/35;16,92,52,6,#4ade80/70;116,20,76,42,#111318;124,48,6,8,#f87171;132,42,6,14,#f87171;140,36,6,20,#4ade80;148,40,6,16,#4ade80;156,32,6,24,#38bdf8;164,38,6,18,#38bdf8;172,44,6,12,#fbbf24;116,66,76,41,#111318;124,74,60,25,#1f2430;132,80,14,14,#4ade80/55;150,78,16,16,#38bdf8/55;162,84,12,12,#f472b6/55",
	},
	shelf = {
		marks = "12,20,176,32,accent/12;76,32,48,5,accent/75;12,57,54,28,card;73,57,54,28,card;134,57,54,28,card;18,64,16,14,accent/30;38,67,22,4,foreground/65;79,64,16,14,success/30;99,67,22,4,foreground/65;140,64,16,14,warning/30;160,67,22,4,foreground/65;12,90,176,17,card;22,95,34,7,accent;62,95,34,7,secondary;102,95,34,7,secondary;142,95,34,7,secondary",
	},
	storage = {
		marks = "8,20,96,87,accent/26;14,26,38,5,accent;108,20,84,48,warning/26;114,26,32,5,warning;108,72,48,35,success/26;160,72,32,35,danger/26",
	},
	store = {
		marks = "8,20,42,87,card;13,28,28,5,accent;13,39,24,4,muted-foreground/45;13,49,28,4,muted-foreground/35;13,59,22,4,muted-foreground/35;54,20,138,14,card;60,25,30,5,accent/22;96,25,30,5,secondary;132,25,30,5,secondary;54,38,138,69,card;60,46,24,4,accent;90,46,56,4,foreground/65;156,46,28,4,muted-foreground/40;60,59,24,4,success;90,59,48,4,foreground/65;156,59,28,4,muted-foreground/40;60,72,24,4,warning;90,72,60,4,foreground/65;156,72,28,4,muted-foreground/40;60,85,24,4,accent;90,85,52,4,foreground/65;156,85,28,4,muted-foreground/40",
	},
	tasks = {
		marks = "8,20,58,87,secondary/80;71,20,58,87,secondary/80;134,20,58,87,secondary/80;14,25,24,4,muted-foreground/60;77,25,28,4,accent;140,25,20,4,success;13,34,48,22,card;17,40,32,4,foreground/65;17,48,18,3,muted-foreground/45;13,60,48,20,card;17,66,28,4,foreground/65;17,73,22,3,muted-foreground/45;76,34,48,26,card;80,40,34,4,foreground/70;80,48,24,3,accent/75;80,54,14,3,warning/80;76,64,48,20,card;80,70,30,4,foreground/65;139,34,48,20,card;143,40,28,4,foreground/65;143,47,16,3,success/80",
	},
	terminals = {
		marks = "8,20,38,87,card;13,27,26,5,accent;13,38,24,4,muted-foreground/45;13,48,28,4,muted-foreground/35;13,58,20,4,muted-foreground/35;50,20,69,42,#0f1117;56,28,34,3,#4ade80;56,36,48,3,#94a3b8;56,44,40,3,#64748b;123,20,69,42,#0f1117;129,28,30,3,#38bdf8;129,36,46,3,#94a3b8;129,44,36,3,#64748b;50,65,69,42,#0f1117;56,73,38,3,#fbbf24;56,81,44,3,#94a3b8;123,65,69,42,#0f1117;129,73,32,3,#a78bfa;129,81,48,3,#94a3b8",
	},
	timer = {
		marks = "16,20,168,87,card;36,34,54,54,accent/14;44,42,38,38,card;50,57,26,7,foreground/80;36,92,54,5,secondary;36,92,36,5,accent;108,34,62,14,accent;108,54,62,12,secondary;108,72,62,22,warning/20;115,78,38,4,warning;115,85,26,4,foreground/60",
	},
	torrents = {
		marks = "8,20,38,87,card;13,27,26,5,accent;13,38,24,4,muted-foreground/45;13,48,22,4,muted-foreground/35;50,20,142,87,card;56,28,62,4,foreground/70;56,36,128,5,secondary;56,36,92,5,accent;56,48,54,4,foreground/65;56,56,128,5,secondary;56,56,128,5,success;56,68,68,4,foreground/65;56,76,128,5,secondary;56,76,48,5,warning",
		lines = { { points = { 58, 98, 78, 92, 98, 95, 118, 88, 138, 91, 158, 86, 182, 89 }, color = "accent", stroke = 1.6 } },
	},
	transcripts = {
		marks = "8,20,184,24,card;16,33,7,7,accent/50;26,28,7,12,accent/75;36,31,7,9,accent/60;46,25,7,15,accent;56,29,7,11,accent/75;66,24,7,16,accent;76,32,7,8,accent/55;86,27,7,13,accent/80;96,30,7,10,accent/65;8,48,78,59,card;14,55,66,12,accent/16;14,71,66,12,secondary;14,87,66,12,secondary;90,48,102,59,card;96,55,54,5,foreground/70;96,65,86,4,muted-foreground/40;96,74,78,4,muted-foreground/40;96,83,84,4,muted-foreground/35;96,92,62,4,muted-foreground/35",
	},
	video = {
		marks = "8,20,184,52,#181b22;88,36,24,20,#ffffff/20;96,41,10,10,#ffffff/85;8,76,184,31,card;16,82,66,8,accent;86,82,56,8,#38bdf8;34,94,112,7,success;98,76,2,31,danger",
	},
	weather = {
		marks = "8,20,184,22,card;16,27,44,6,foreground/75;148,26,34,9,accent/22;8,46,184,61,card;16,58,18,12,warning/40;41,58,18,12,warning/30;66,58,18,12,accent/30;91,58,18,12,accent/45;116,58,18,12,warning/35;141,58,18,12,warning/45;166,58,18,12,accent/25",
		lines = { { points = { 25, 86, 50, 80, 75, 90, 100, 94, 125, 82, 150, 76, 175, 84 }, color = "accent", stroke = 2 } },
	},
	workspace = {
		marks = "8,20,16,87,secondary;12,26,8,8,accent;12,39,8,8,muted-foreground/35;12,52,8,8,muted-foreground/35;28,20,34,87,card;33,27,24,4,muted-foreground/45;33,37,20,4,accent;33,47,24,4,muted-foreground/35;66,20,60,60,card;71,25,22,5,accent;97,25,22,5,secondary;71,36,48,4,muted-foreground/40;71,45,42,4,muted-foreground/35;130,20,62,60,card;135,25,24,5,foreground/65;135,36,50,4,muted-foreground/40;135,45,44,4,muted-foreground/35;66,84,126,23,card;72,91,48,4,muted-foreground/45;72,98,74,4,muted-foreground/30",
	},
	writing = {
		marks = "8,20,40,87,card;13,27,30,12,accent/18;13,43,30,12,secondary;13,59,30,12,secondary;54,20,138,87,card;76,30,66,6,foreground/75;76,43,94,4,muted-foreground/45;76,52,86,4,muted-foreground/40;76,61,92,4,muted-foreground/35;76,70,70,4,muted-foreground/35;144,94,40,7,secondary",
	},
	-- keep-sorted end
}

local cache: { [string]: { any } } = {}

local function build_paths(id: string, width: number, height: number): { any }
	local key = `{id}:{width}x{height}`
	local hit = cache[key]
	if hit then
		return hit
	end
	local spec = PREVIEWS[id] or PREVIEWS.workspace
	local sx, sy = width / CANVAS_W, height / CANVAS_H
	local out: { any } = {}
	for left, top, wide, high, color in string.gmatch(CHROME .. spec.marks, "(%d+),(%d+),(%d+),(%d+),([^;]+)") do
		local x = (tonumber(left) or 0) * sx
		local y = (tonumber(top) or 0) * sy
		local w = (tonumber(wide) or 0) * sx
		local h = (tonumber(high) or 0) * sy
		if w > 0 and h > 0 then
			local mid = y + h / 2
			table.insert(out, { points = { x, mid, x + w, mid }, stroke = math.max(h, 0.5), color = color })
		end
	end
	for _, line in spec.lines or {} do
		local pts: { number } = {}
		for i = 1, #line.points, 2 do
			table.insert(pts, line.points[i] * sx)
			table.insert(pts, line.points[i + 1] * sy)
		end
		table.insert(out, {
			points = pts,
			stroke = math.max((line.stroke or 1.5) * math.min(sx, sy), 0.75),
			color = line.color,
			dashed = line.dashed,
		})
	end
	cache[key] = out
	return out
end

return component {
	title = "Recipe Preview",
	category = "Simple",
	icon = "image",
	description = "Miniature interface preview for an App ideas prompt.",
	when = "In Simple's `recipe-picker` and `apps-page` idea rows.",
	props = {
		["id"] = "recipe id from `app-recipes`",
		["width"] = "pixels, default 120",
		["height"] = "pixels, default 68",
	},
	styles = {
		[".recipe-preview"] = { background = "secondary/50", border = "all", border_color = "border", radius = 7, clip = true },
	},
	example = { id = "tasks" },

	build = function(props: Props)
		local width = props.width or DEFAULT_W
		local height = props.height or DEFAULT_H
		return ui.column {
			class = "recipe-preview",
			width = width,
			height = height,
			shrink = false,
			gap = "none",
			ui.paths { width = width - 2, height = height - 2, paths = build_paths(props.id, width - 2, height - 2) },
		}
	end,
}
