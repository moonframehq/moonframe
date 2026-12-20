return mod {
    init = function()
        return { selected = false, status = "Choose a recording", transport = "idle" }
    end,
    update = function(s, msg)
        if msg == "choose" then
            s.selected = true
            s.status = "Drag onto the sleeve"
        elseif msg == "cancel" then
            s.status = "Cancelled   /   Drag again"
        elseif type(msg) == "table" and msg.title then
            s.title = msg.title
        elseif type(msg) == "table" then
            s.transport = msg.transport
            s.position = msg.position
            if s.transport ~= "idle" then
                s.status = "Linked to Artwork"
            end
        end
    end,
    view = function(s)
        local panel = {
            title = "Studio",
            ui.text "CABINET    /    RECORDINGS",
            ui.text(s.status),
            ui.text(s.title or "Cabinet"),
            ui.text(s.position or "00:00  /  00:24"),
        }
        if not s.selected then
            table.insert(panel, ui.button { "Choose", msg = "choose" })
        elseif s.transport == "idle" then
            table.insert(panel, ui.button { "Cancel", msg = "cancel" })
        else
            local playing = s.transport == "playing"
            table.insert(panel, ui.button { playing and "Pause" or "Resume", msg = playing and "pause" or "resume" })
            table.insert(panel, ui.button { "Seek  12s", msg = "seek" })
        end
        return ui.panel(panel)
    end,
}
