-- Synthetic fixture. Every message and destination stays inside replay.
local function semantic(id)
    return { action = "private.step", id = id }
end

local function button(id, message, disabled)
    return ui.button {
        "private-label",
        semantic = semantic(id),
        msg = message,
        disabled = disabled or false,
    }
end

return mod {
    init = function()
        return { n = 0, secret = "private-state" }
    end,
    update = function(state, message)
        assert(io == nil and os == nil and require == nil and loadstring == nil)
        if message == "private-fail" then
            state.n = 999
            error("private-diagnostic " .. state.secret)
        elseif message == "private-publish" then
            assert(state.n == 2)
            state.n = 3
            return state, {
                { to = "provider:private-files", msg = { write = state.secret } },
                { to = "app:open", msg = "private-window" },
                { to = "topic:private-topic", msg = state.secret },
                { to = "private-sibling", msg = state.secret },
                { to = "shell", msg = "private-fail" },
            }
        elseif message == "private-finish" then
            assert(state.n == 3)
            state.n = 4
        else
            -- The same semantic ID has a different payload after redraw.
            assert(message.next == state.n + 1)
            state.n = message.next
            -- update-budget-check
        end
    end,
    view = function(state, app)
        if state.n > 0 then
            -- after-update-check
        end
        return ui.column {
            ui.text("private-count-" .. tostring(state.n)),
            state.n < 2 and button("advance", { next = state.n + 1 }),
            button("publish", "private-publish", state.n ~= 2),
            state.n == 3 and button("finish", "private-finish"),
            button("fail", "private-fail"),
            state.n == 0 and button("gone", "private-fail"),
            button("duplicate", "private-fail"),
            state.n > 0 and button("duplicate", "private-fail"),
            ui.button {
                "private-copy",
                semantic = semantic("copy"),
                copy = "private-clipboard",
            },
            ui.button {
                "private-remote",
                semantic = semantic("remote"),
                to = "private-sibling",
                msg = "private-message",
            },
            button("forged", { topic = "provider/private", value = state.secret }),
        }
    end,
}
