-- Match the host's single-line and Unicode whitespace rules without
-- trimming the user's label. Luau string lengths are byte counts.
local function validLabel(text)
    if type(text) ~= "string" or #text > 120 then
        return false
    end
    local nonblank = false
    for _, c in utf8.codes(text) do
        if c < 32 or (c >= 127 and c <= 159) or c == 0x2028 or c == 0x2029 then
            return false
        end
        local space = c == 32 or c == 0xA0 or c == 0x1680 or (c >= 0x2000 and c <= 0x200A)
            or c == 0x202F or c == 0x205F or c == 0x3000
        if not space then
            nonblank = true
        end
    end
    return nonblank
end

-- Identity belongs to this running app. The M11 checkpoint contains
-- only label and done, and the action index can change after a clear.
local serial = 0
local function newRow(label, done)
    serial += 1
    return { label = label, done = done, id = "row-" .. serial }
end

return mod {
    init = function()
        return { rows = {}, draft = "" }
    end,
    update = function(s, msg)
        local action = if type(msg) == "table" then msg.action else msg
        if type(msg) == "table" and type(msg.restore) == "table" then
            if #msg.restore > 24 then
                return
            end
            local rows = {}
            for _, row in ipairs(msg.restore) do
                if type(row) ~= "table" or type(row.done) ~= "boolean" or not validLabel(row.label) then
                    return
                end
                table.insert(rows, newRow(row.label, row.done))
            end
            s.rows = rows
            s.draft = ""
        elseif type(msg) == "table" and msg.msg == "edit" and type(msg.value) == "string" then
            s.draft = msg.value
        elseif action == "add" or (type(msg) == "table" and msg.msg == "add") then
            if #s.rows < 24 and validLabel(s.draft) then
                table.insert(s.rows, newRow(s.draft, false))
                s.draft = ""
            end
        elseif action == "clear" then
            for i = #s.rows, 1, -1 do
                if s.rows[i].done then
                    table.remove(s.rows, i)
                end
            end
        elseif type(msg) == "table" and type(action) == "string" then
            local index = tonumber(string.match(action, "^toggle:(%d+)$") or "")
            local row = index and s.rows[index]
            if row and (msg.id == nil or msg.id == row.id) then
                row.done = not row.done
            end
        end
    end,
    view = function(s)
        local count = 0
        for _, row in ipairs(s.rows) do
            if row.done then
                count += 1
            end
        end
        local full = #s.rows >= 24
        local valid = validLabel(s.draft)
        local summary = string.format("%d of %d complete", count, #s.rows)
        local invalid = s.draft ~= "" and not valid
        if invalid then
            summary = if #s.draft > 120 then "Use up to 120 bytes per task" else "Enter a task name"
        end
        local panel = {
            title = "Tasks",
            ui.text { summary, class = if invalid then "danger" else "muted" },
            ui.input {
                id = "task", value = s.draft, change = "edit", submit = "add",
                placeholder = if full then "Task limit reached" else "New task · Enter to add",
                focus = true, disabled = full,
            },
            ui.button { "Add", class = "primary", msg = { action = "add" }, disabled = full or not valid },
        }
        -- Keep Clear at one scene path while an Add is in flight.
        local rows = {}
        for i, row in ipairs(s.rows) do
            table.insert(rows, ui.button {
                row.label,
                class = "check",
                msg = { action = "toggle:" .. i, done = row.done, id = row.id },
            })
        end
        table.insert(panel, ui.column(rows))
        table.insert(panel, ui.button {
            "Clear completed",
            class = "danger",
            msg = { action = "clear" },
            disabled = count == 0,
        })
        return ui.panel(panel)
    end,
}
