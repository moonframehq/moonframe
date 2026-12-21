return mod {
    init = function()
        return { rows = {}, draft = "" }
    end,
    update = function(s, msg)
        if msg.restore then
            s.rows = msg.restore
            s.draft = ""
        elseif msg.msg == "edit" then
            s.draft = msg.value
        elseif msg.action == "add" and #s.rows < 24 and #s.draft > 0 and #s.draft <= 120 then
            table.insert(s.rows, { label = s.draft, done = false })
            s.draft = ""
        elseif msg.action == "clear" then
            for i = #s.rows, 1, -1 do
                if s.rows[i].done then
                    table.remove(s.rows, i)
                end
            end
        elseif msg.action then
            local index = tonumber(string.match(msg.action, "^toggle:(%d+)$") or "")
            local row = index and s.rows[index]
            if row then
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
        local panel = {
            title = "Tasks",
            ui.text(string.format("%d of %d complete", count, #s.rows)),
            ui.input { id = "task", value = s.draft, change = "edit", focus = true, disabled = full },
            ui.button { "Add", msg = { action = "add" }, disabled = full },
        }
        for i, row in ipairs(s.rows) do
            table.insert(panel, ui.button {
                row.label,
                msg = { action = "toggle:" .. i, done = row.done },
            })
        end
        table.insert(panel, ui.button {
            "Clear completed",
            msg = { action = "clear" },
            disabled = count == 0,
        })
        return ui.panel(panel)
    end,
}
