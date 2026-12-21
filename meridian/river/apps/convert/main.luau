local modes = {
    -- keep-sorted start
    length = { "Kilometers", "Miles", "km", "mi", scale = 1 / 1.609344, offset = 0 },
    temp = { "Celsius", "Fahrenheit", "°C", "°F", scale = 1.8, offset = 32 },
    weight = { "Kilograms", "Pounds", "kg", "lb", scale = 1 / 0.45359237, offset = 0 },
    -- keep-sorted end
}

local function result(raw, mode, reverse)
    local unit = reverse and mode[3] or mode[4]
    local source = reverse and mode[4] or mode[3]
    local value = string.match(raw, "^%s*(.-)%s*$")
    if value == "" then
        return "— " .. unit, "Enter a value in " .. source
    end
    local number = string.match(value, "^[+-]?%d*%.?%d*$") and tonumber(value)
    if not number then
        return "— " .. unit, "Enter a decimal number"
    end
    if not (math.abs(number) <= 99999) then
        return "— " .. unit, "Use -99999 to 99999"
    end
    local converted = reverse and (number - mode.offset) / mode.scale or number * mode.scale + mode.offset
    if math.abs(converted) < 0.005 then
        converted = 0
    end
    return string.format("%.2f %s", converted, unit), source .. " to " .. unit
end

return mod {
    init = function()
        return { raw = "", mode = "length", reverse = false }
    end,
    update = function(s, msg)
        if type(msg) == "table" and msg.msg == "edit" then
            s.raw = msg.value
        elseif msg == "reverse" then
            s.reverse = not s.reverse
        elseif msg == "clear" then
            s.raw = ""
        elseif modes[msg] then
            s.mode = msg
            s.reverse = false
        end
    end,
    view = function(s)
        local mode = modes[s.mode]
        local output, hint = result(s.raw, mode, s.reverse)
        local function choice(label, key)
            return ui.button { label, msg = key, class = s.mode == key and "accent" or nil }
        end
        return ui.panel {
            title = "Convert",
            ui.row { choice("Length", "length"), choice("Temp", "temp"), choice("Weight", "weight") },
            ui.divider(),
            ui.text { s.reverse and mode[2] or mode[1], class = "eyebrow" },
            ui.input { id = "amount", change = "edit", value = s.raw, placeholder = "0", focus = true },
            ui.column {
                class = "card",
                ui.text { s.reverse and mode[1] or mode[2], class = "eyebrow" },
                ui.text { output, class = "result" },
                ui.text { hint, class = "muted" },
            },
            ui.row {
                ui.button { "Reverse", msg = "reverse", class = "primary" },
                ui.button { "Clear", msg = "clear", disabled = s.raw == "" },
            },
        }
    end,
}
