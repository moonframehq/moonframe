return mod {
    init = function()
        return { note = "", layout = "original", transport = "idle", file = "draft" }
    end,
    update = function(s, msg)
        if type(msg) == "table" then
            if msg.msg == "edit" then
                s.note = msg.value
            elseif msg.transport then
                s.transport = msg.transport
                s.position = msg.position
            elseif msg.file then
                s.file = msg.file
                s.note = msg.note
            end
            s.title = msg.title or s.title
        elseif msg == "preview" then
            s.layout = "preview"
        elseif msg == "approve" and s.layout == "preview" then
            s.layout = "approved"
        elseif msg == "undo" or msg == "decline" then
            s.layout = "original"
        end
    end,
    view = function(s)
        local panel = {
            title = "Artwork",
            ui.text "SLEEVE    /    SIDE A",
            ui.text(s.title or "Drop recording"),
            ui.text(s.layout),
            ui.text(s.position or "Permission required"),
            ui.text(s.file),
            ui.input { id = "note", value = s.note, change = "edit", placeholder = "Sleeve note", focus = true },
        }
        local function button(label, msg)
            table.insert(panel, ui.button { label, msg = msg })
        end
        if s.layout == "preview" then
            button("Approve", "approve")
            button("Decline", "decline")
        elseif s.layout == "approved" then
            button("Undo layout", "undo")
        else
            button("Preview layout", "preview")
        end
        if s.file == "conflict" or s.file == "save failed" then
            button("Keep both", "copy")
            button("Reload", "reload")
        else
            button("Check file", "check")
        end
        if s.transport == "closed" then
            button("Detach again", "detach")
        elseif s.transport == "hidden" then
            button("Show player", "show")
        elseif s.transport ~= "idle" then
            local playing = s.transport == "playing"
            button(playing and "Pause" or "Resume", playing and "pause" or "resume")
            button("Seek  6s", "seek")
            button("Hide", "hide")
            button("Close", "close")
        end
        return ui.panel(panel)
    end,
}
