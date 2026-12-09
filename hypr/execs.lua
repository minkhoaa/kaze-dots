local ctx = require("kaze._ctx")
local display = require("kaze.display")
local fs = require("kaze.fs")

local bin_dir = fs.home() .. "/.local/bin/"
local cli = fs.shell_quote(bin_dir .. "kaze-session")
local display_cli = fs.shell_quote(bin_dir .. "kaze-display")
local signature = os.getenv("HYPRLAND_INSTANCE_SIGNATURE") or ""
local uwsm_id = os.getenv("UWSM_ID") or ""
local uwsm_finalize = os.getenv("UWSM_FINALIZE_VARNAMES") or ""
_G._kaze_boot_at = _G._kaze_boot_at or os.time()
local last_added_at = nil

hl.on("hyprland.start", function()
    local cfg = ctx.cfg
    _G._kaze_boot_at = os.time()
    local cursor_size = tonumber(cfg.cursor_size)
    if not cursor_size or not (cursor_size > 0 and cursor_size < math.huge) then
        cursor_size = 24
    end
    hl.exec_cmd(cli .. " start && hyprctl setcursor " .. fs.shell_quote(cfg.cursor_theme or "Adwaita") .. " " .. tostring(math.floor(cursor_size)))
end)

hl.on("monitor.added", function(mon)
    local name = mon and mon.name
    local now = os.time()
    local cfg = ctx.cfg or {}
    if display.should_ignore_hotplug(name, {
        monitor = mon,
        now = now,
        started_at = _G._kaze_boot_at,
        last_event_at = last_added_at,
        enabled = cfg.display_hotplug_menu ~= false,
    }) then
        return
    end
    last_added_at = now
    hl.exec_cmd(display_cli .. " --hotplug " .. fs.shell_quote(name))
end)

hl.on("monitor.removed", function(mon)
    local name = mon and mon.name
    if not name or name == "" or display.is_virtual_monitor(name, mon) then
        return
    end
    hl.exec_cmd(display_cli .. " --on-disconnect " .. fs.shell_quote(name))
end)

hl.on("hyprland.shutdown", function()
    local env_prefix = "HYPRLAND_INSTANCE_SIGNATURE=" .. fs.shell_quote(signature)
    if uwsm_id ~= "" then
        env_prefix = env_prefix .. " UWSM_ID=" .. fs.shell_quote(uwsm_id)
    end
    if uwsm_finalize ~= "" then
        env_prefix = env_prefix .. " UWSM_FINALIZE_VARNAMES=" .. fs.shell_quote(uwsm_finalize)
    end
    local cmd = env_prefix .. " " .. cli .. " stop 2>&1"
    local proc = io.popen(cmd, "r")
    if not proc then return end
    local out = proc:read("*a")
    proc:close()
    if out and out ~= "" then io.stderr:write(out) end
end)
