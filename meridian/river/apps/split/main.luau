-- Parse the two parts separately so no fractional dollar is ever rounded.
local function cents(raw)
    local value = string.match(raw, "^%s*(.-)%s*$")
    if value == "" then
        return nil, "Enter the bill total above"
    end
    local whole, fraction = string.match(value, "^%$?(%d*)%.(%d*)$")
    if not whole then
        whole = string.match(value, "^%$?(%d+)$")
        fraction = ""
    end
    if not whole or (whole == "" and fraction == "") then
        return nil, "Use a dollar amount like 12.50"
    end
    if #fraction > 2 then
        return nil, "Use at most two decimal places"
    end
    whole = string.gsub(whole, "^0+", "")
    if #whole > 6 then
        return nil, "Maximum bill is $999999.99"
    end
    return (tonumber(whole) or 0) * 100 + tonumber(string.sub(fraction .. "00", 1, 2))
end

local function money(amount)
    return string.format("$%d.%02d", math.floor(amount / 100), amount % 100)
end

local function group(count)
    return if count == 1 then "1 person" else count .. " people"
end

local function allocation(raw, people)
    local total, hint = cents(raw)
    if not total then
        return "PER PERSON", "—", hint
    end
    local share = math.floor(total / people)
    local extra = total % people
    if extra == 0 then
        return "PER PERSON", money(share), group(people) .. " · " .. money(total) .. " total"
    end
    local higher = money(share + 1)
    local regular = people - extra
    local heading = if regular == 1 then "1 PERSON PAYS" else string.upper(group(regular)) .. " · EACH"
    local detail = if extra == 1 then "1 person pays " .. higher else group(extra) .. " pay " .. higher .. " each"
    return heading, money(share), detail
end

return mod {
    init = function()
        return { raw = "", people = 2 }
    end,
    update = function(s, msg)
        if type(msg) == "table" and msg.msg == "edit" and type(msg.value) == "string" then
            s.raw = msg.value
        elseif msg == "more" and s.people < 99 then
            s.people += 1
        elseif msg == "fewer" and s.people > 1 then
            s.people -= 1
        elseif msg == "clear" then
            s.raw = ""
        end
    end,
    view = function(s)
        local heading, amount, detail = allocation(s.raw, s.people)
        return ui.panel {
            title = "Split",
            ui.text { "BILL TOTAL · USD", class = "eyebrow" },
            ui.input { id = "total", change = "edit", value = s.raw, placeholder = "Bill total · 0.00", focus = true },
            ui.text { group(s.people), class = "accent" },
            ui.row {
                ui.button { "−", msg = "fewer", disabled = s.people == 1 },
                ui.button { "+", msg = "more", class = "primary", disabled = s.people == 99 },
            },
            ui.column {
                class = "card",
                ui.text { heading, class = "eyebrow" },
                ui.text { amount, class = "result" },
                ui.text { detail, class = if amount == "—" and s.raw ~= "" then "danger" else "muted" },
            },
            ui.button { "Clear bill", msg = "clear", disabled = s.raw == "" },
        }
    end,
}
