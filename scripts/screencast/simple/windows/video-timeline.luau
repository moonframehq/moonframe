-- The closing screen's video editing: a cut of the bakery's film.
local function wave(seed: number, seconds: number): { rate: number, values: { number } }
	local values = {}
	for at = 1, seconds * 20 do
		local word = math.max(0, math.sin(at * 0.11 + seed) * 0.6 + math.sin(at * 0.031 + seed * 2) * 0.5)
		values[at] = math.clamp(0.1 + word * (0.9 + 0.5 * math.abs(math.sin(at * 1.7 + seed))), 0, 1)
	end
	return { rate = 20, values = values }
end

local function clip(id: string, start: number, duration: number, name: string, media: string?, text: string?)
	return { id = id, start = start, duration = duration, name = name, media = media, text = text, ["in"] = 0 }
end

return {
	ask = "video editing",
	variants = {
		{
			name = "video-timeline",
			width = 720,
			height = 410,
			body = ui.column {
				height = 380,
				ui.tracks {
					id = "bakery",
					playhead = 9.4,
					selected = { "c2" },
					camera = { fit = true, seq = 1 },
					peaks = { voice = wave(0.4, 24), music = wave(2.2, 24) },
					document = {
						name = "Crumb, 6 a.m.",
						fps = 25,
						media = {
							kitchen = { path = "kitchen.mov", name = "Kitchen", duration = 24 },
							voice = { path = "voice.wav", name = "Voice", duration = 24 },
							music = { path = "music.wav", name = "Music", duration = 24 },
						},
						markers = { { id = "m1", at = 6, label = "Hook" }, { id = "m2", at = 17, label = "Oven" } },
						tracks = {
							{ id = "cc", kind = "caption", name = "Captions", clips = {
								clip("t1", 0.6, 3.6, "The dough starts at four.", nil, "The dough starts at four."),
								clip("t2", 5, 4.2, "It rests while the city sleeps.", nil, "It rests while the city sleeps."),
								clip("t3", 10.4, 4.4, "Then the oven does its work.", nil, "Then the oven does its work."),
								clip("t4", 17, 4, "Bread, baked slowly.", nil, "Bread, baked slowly."),
							} },
							{ id = "ti", kind = "title", name = "Titles", clips = { clip("ti1", 1, 5, "Crumb", nil, "Crumb") } },
							{ id = "v2", kind = "video", name = "B-roll", clips = { clip("b1", 6, 4.4, "Dough fold", "kitchen"), clip("b2", 16, 4.6, "Oven spring", "kitchen") } },
							{ id = "v1", kind = "video", name = "Camera", clips = { clip("c1", 0, 7.8, "Kitchen, take 3", "kitchen"), clip("c2", 7.8, 7.4, "Kitchen, take 5", "kitchen"), clip("c3", 15.2, 7, "Counter", "kitchen") } },
							{ id = "a1", kind = "audio", name = "Voice", clips = { clip("a1c", 0, 15.2, "Voice", "voice"), clip("a2c", 15.2, 7, "Voice", "voice") } },
							{ id = "a2", kind = "audio", name = "Music", clips = { clip("a3c", 0, 22.2, "Lo-fi bed", "music") } },
						},
					},
				},
			},
		},
	},
}
