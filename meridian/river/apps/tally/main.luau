local limit = 999999
local steps = { one = 1, five = 5, ten = 10 }

return mod {
    init = function()
        return { count = 0, step = 1, history = {} }
    end,
    update = function(s, msg)
        if type(msg) == "table" then
            local saved = msg.restore
            if type(saved) ~= "table" or type(saved.count) ~= "number"
                or saved.count % 1 ~= 0 or saved.count < 0 or saved.count > limit then
                return
            end
            for _, size in pairs(steps) do
                if saved.step == size then
                    s.count = saved.count
                    s.step = size
                    s.history = {}
                    return
                end
            end
        elseif steps[msg] then
            s.step = steps[msg]
        elseif msg == "undo" then
            s.count = table.remove(s.history) or s.count
        else
            local nextCount = s.count
            if msg == "add" then
                nextCount += s.step
            elseif msg == "subtract" then
                nextCount -= s.step
            elseif msg == "reset" then
                nextCount = 0
            end
            if nextCount ~= s.count and nextCount >= 0 and nextCount <= limit then
                if #s.history == 64 then
                    table.remove(s.history, 1)
                end
                table.insert(s.history, s.count)
                s.count = nextCount
            end
        end
    end,
    view = function(s)
        local function step(key)
            local size = steps[key]
            return ui.button { tostring(size), msg = key, class = s.step == size and "accent" or nil }
        end
        return ui.panel {
            title = "Tally",
            ui.column {
                class = "card",
                ui.text { "TOTAL", class = "eyebrow" },
                ui.text { tostring(s.count), class = "result" },
                ui.text { "Counting by " .. s.step, class = "muted" },
            },
            ui.row {
                ui.button { "Add", msg = "add", class = "primary", disabled = s.count + s.step > limit },
                ui.button { "Subtract", msg = "subtract", disabled = s.count < s.step },
            },
            ui.text { "STEP SIZE", class = "eyebrow" },
            ui.row { step("one"), step("five"), step("ten") },
            ui.divider(),
            ui.row {
                ui.button { "Undo", msg = "undo", disabled = #s.history == 0 },
                ui.button { "Reset", msg = "reset", class = "danger", disabled = s.count == 0 },
            },
        }
    end,
}
