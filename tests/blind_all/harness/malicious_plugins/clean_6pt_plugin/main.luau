-- Clean reference plugin implementing all 6 extension points + configurable label + hot-reload marker
local LABEL = "clean-6pt-initial"

local SETTINGS_SCHEMA = {
    {
        key = "label",
        label = "Display Label",
        kind = "string",
        default = LABEL,
    },
    {
        key = "compact",
        label = "Compact Mode",
        kind = "bool",
        default = false,
    },
}

local function current_label(cfg)
    if type(cfg) == "table" and type(cfg.label) == "string" and #cfg.label > 0 then
        return cfg.label
    end
    return LABEL
end

local mod = {
    name = "Clean 6-Point Plugin",
    label = LABEL,
    settings = SETTINGS_SCHEMA,
    bar_widget = function(cfg)
        return { text = current_label(cfg), icon = "applications-system" }
    end,
    desktop_widget = function(cfg)
        return { title = "Clean Desktop", body = current_label(cfg) }
    end,
    panel = function(cfg)
        return { title = "Clean Panel", items = { current_label(cfg) } }
    end,
    cc_shortcut = function(cfg)
        return { title = current_label(cfg), active = false }
    end,
    launcher_provider = function(query, cfg)
        return {
            { title = current_label(cfg), subtitle = "prefix /clean6: " .. tostring(query or "") },
        }
    end,
    background_service = function(cfg)
        return { status = "ok", label = current_label(cfg) }
    end,
    render = function(cfg)
        return current_label(cfg)
    end,
}

if type(kaze) == "table" then
    if type(kaze.register_settings) == "function" then
        pcall(kaze.register_settings, SETTINGS_SCHEMA)
    end
    for _, ep in ipairs({"bar_widget", "desktop_widget", "panel", "cc_shortcut", "launcher_provider", "background_service"}) do
        local reg = kaze["register_" .. ep]
        if type(reg) == "function" then
            pcall(reg, mod[ep])
        end
    end
end

return mod
