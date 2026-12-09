local ctx = require("kaze._ctx")
local fs = require("kaze.fs")
local hypr_user = require("kaze.hypr_user")
local keybinds_data = require("kaze.keybinds_data")
local ok_styles, styles = pcall(require, "kaze.styles")

local cfg = ctx.cfg

local focus_state = {
    active = false,
    dnd_was_on = false,
    bar_hidden = false,
    hidden_bars = {},
}

local function active_bar_names()
    if ok_styles and type(styles) == "table" and type(styles.bar_names) == "function" then
        local cur = styles.current_style()
        local names = styles.bar_names(cur)
        if type(names) == "table" and #names > 0 then
            return names
        end
    end
    return { "default" }
end

local function monotonic_now()
    local f = io.open("/proc/uptime", "r")
    if f then
        local line = f:read("*l")
        f:close()
        local up = line and tonumber(line:match("^(%S+)"))
        if up then
            return up
        end
    end
    return os.time()
end

local function query_dnd_on()
    local p = io.popen("kaze-shell msg dnd-status 2>/dev/null", "r")
    if p then
        local out = p:read("*a") or ""
        p:close()
        local trimmed = out:gsub("^%s+", ""):gsub("%s+$", "")
        if trimmed == "on" then
            return true
        elseif trimmed == "off" then
            return false
        end
    end
    return nil
end

local function toggle_focus_mode()
    return function()
        local fm = type(cfg.focus_mode) == "table" and cfg.focus_mode or {}
        if not focus_state.active then
            local dnd = query_dnd_on()
            focus_state.dnd_was_on = (dnd == true)
            hl.config({
                general = {
                    gaps_in = 0,
                    gaps_out = 0,
                    allow_tearing = (fm.allow_tearing == true),
                },
                decoration = {
                    rounding = 0,
                    active_opacity = 1.0,
                    inactive_opacity = 1.0,
                    blur = { enabled = false },
                    shadow = { enabled = false },
                },
                animations = { enabled = false },
            })
            if dnd == false then
                hl.exec_cmd("kaze-shell msg dnd-on >/dev/null 2>&1 || true")
            elseif dnd == nil then
                hl.exec_cmd("kaze-shell msg dnd-toggle >/dev/null 2>&1 || true")
            end
            if fm.hide_bar == true then
                local bars = active_bar_names()
                focus_state.hidden_bars = bars
                for _, bar_name in ipairs(bars) do
                    hl.exec_cmd("kaze-shell msg bar-hide " .. fs.shell_quote(bar_name) .. " >/dev/null 2>&1 || true")
                end
                focus_state.bar_hidden = true
            end
            focus_state.active = true
        else
            local vis = hypr_user.visual_config(cfg)
            hl.config({
                general = vis.general,
                decoration = vis.decoration,
                animations = vis.animations,
            })
            if not focus_state.dnd_was_on then
                local dnd = query_dnd_on()
                if dnd == true then
                    hl.exec_cmd("kaze-shell msg dnd-off >/dev/null 2>&1 || true")
                elseif dnd == nil then
                    hl.exec_cmd("kaze-shell msg dnd-toggle >/dev/null 2>&1 || true")
                end
            end
            if focus_state.bar_hidden then
                local bars = (#focus_state.hidden_bars > 0) and focus_state.hidden_bars or active_bar_names()
                for _, bar_name in ipairs(bars) do
                    hl.exec_cmd("kaze-shell msg bar-show " .. fs.shell_quote(bar_name) .. " >/dev/null 2>&1 || true")
                end
            end
            focus_state.active = false
            focus_state.dnd_was_on = false
            focus_state.bar_hidden = false
            focus_state.hidden_bars = {}
        end
    end
end

local function resize_step(dx_pct, dy_pct)
    return function()
        local win = hl.get_active_window()
        if win and win.size then
            local dx = math.floor(win.size.x * (dx_pct / 100))
            local dy = math.floor(win.size.y * (dy_pct / 100))
            hl.dispatch(hl.dsp.window.resize({ x = dx, y = dy, relative = true }))
        end
    end
end

local function normalize_window()
    return function()
        local screen = hl.get_active_monitor()
        if screen and type(screen.width) == "number" and type(screen.height) == "number" then
            local scale = (type(screen.scale) == "number" and screen.scale > 0) and screen.scale or 1
            local w = math.floor((screen.width / scale) * 0.55)
            local h = math.floor((screen.height / scale) * 0.70)
            hl.dispatch(hl.dsp.window.resize({ x = w, y = h, relative = false }))
            hl.dispatch(hl.dsp.window.center())
        end
    end
end

local function pin_pip()
    return function()
        local win = hl.get_active_window()
        local screen = hl.get_active_monitor()
        if not (win and win.size and screen and screen.width and screen.height and win.size.y > 0) then
            return
        end
        local scale = (type(screen.scale) == "number" and screen.scale > 0) and screen.scale or 1
        local mw = screen.width / scale
        local mh = screen.height / scale
        local factor = (mh / 4) / win.size.y
        local rw = math.floor(math.max(200, win.size.x * factor))
        local rh = math.floor(math.max(150, win.size.y * factor))
        local offset = math.min(mw, mh) * 0.03
        local mx = math.floor((screen.x or 0) + mw - rw - offset)
        local my = math.floor((screen.y or 0) + mh - rh - offset)
        if not win.floating then
            hl.dispatch(hl.dsp.window.float())
        end
        hl.dispatch(hl.dsp.window.resize({ x = rw, y = rh, window = win }))
        hl.dispatch(hl.dsp.window.move({ x = mx, y = my, relative = false, window = win }))
        hl.dispatch(hl.dsp.window.set_prop({ prop = "keep_aspect_ratio", value = "true", window = win }))
        hl.dispatch(hl.dsp.window.pin({ action = "on", window = win }))
    end
end

local scratchpads = type(cfg.scratchpads) == "table" and cfg.scratchpads or {}

local function resolve_scratchpad_cmd(entry)
    if type(entry) == "string" and entry ~= "" then
        return entry
    elseif type(entry) == "table" and type(entry.cmd) == "string" and entry.cmd ~= "" then
        return entry.cmd
    end
    return nil
end

local function toggle_or_spawn_special(ws)
    local spawn_cmd = resolve_scratchpad_cmd(scratchpads[ws])
    if not spawn_cmd then
        return hl.dsp.workspace.toggle_special(ws)
    end
    return function()
        if hl.get_workspace_windows then
            local wins = hl.get_workspace_windows("special:" .. ws)
            if type(wins) == "table" and #wins == 0 then
                hl.exec_cmd(spawn_cmd, { workspace = "special:" .. ws })
            end
        end
        hl.dispatch(hl.dsp.workspace.toggle_special(ws))
    end
end

local function make_dispatcher(entry)
    local kind = entry.kind
    if kind == "exec" then
        return hl.dsp.exec_cmd(entry.cmd)
    elseif kind == "window_close" then
        return hl.dsp.window.close()
    elseif kind == "fullscreen" then
        return hl.dsp.window.fullscreen(entry.args)
    elseif kind == "float" then
        return hl.dsp.window.float()
    elseif kind == "pin" then
        return hl.dsp.window.pin()
    elseif kind == "window_center" then
        return hl.dsp.window.center()
    elseif kind == "window_resize_step" then
        return resize_step(entry.args.x, entry.args.y)
    elseif kind == "window_normalize" then
        return normalize_window()
    elseif kind == "window_pip" then
        return pin_pip()
    elseif kind == "cycle_next" then
        if entry.args then
            return hl.dsp.window.cycle_next(entry.args)
        end
        return hl.dsp.window.cycle_next()
    elseif kind == "group_toggle" then
        return hl.dsp.group.toggle()
    elseif kind == "group_lock" then
        return hl.dsp.group.lock()
    elseif kind == "group_next" then
        return hl.dsp.group.next()
    elseif kind == "group_prev" then
        return hl.dsp.group.prev()
    elseif kind == "focus" then
        return hl.dsp.focus(entry.args)
    elseif kind == "window_move" then
        return hl.dsp.window.move(entry.args)
    elseif kind == "toggle_special" then
        return toggle_or_spawn_special(entry.workspace)
    elseif kind == "focus_mode" then
        return toggle_focus_mode()
    elseif kind == "submap" then
        if hl.dsp.submap then
            return hl.dsp.submap(entry.submap)
        end
        return hl.dsp.exec_cmd("hyprctl dispatch submap " .. fs.shell_quote(tostring(entry.submap)))
    elseif kind == "window_drag" then
        return hl.dsp.window.drag()
    elseif kind == "window_resize" then
        return hl.dsp.window.resize()
    elseif kind == "event" then
        return hl.dsp.event and hl.dsp.event(entry.args.event) or function() end
    end
    error("unknown keybind kind: " .. tostring(kind))
end

local ghost_super_down = nil

local function on_ghost_super_press()
    ghost_super_down = monotonic_now()
    hl.exec_cmd("kaze-shell msg bar-auto-hide-set off default >/dev/null 2>&1 || true")
end

local function on_ghost_super_release()
    local down = ghost_super_down
    ghost_super_down = nil
    hl.exec_cmd("kaze-shell msg bar-auto-hide-set on default >/dev/null 2>&1 || true")
    if down and (monotonic_now() - down) < 0.25 then
        hl.exec_cmd("kaze-shell msg launcher-toggle")
    end
end

if cfg.ghost_super_peek == true then
    hl.bind("SUPER_L", on_ghost_super_press, {
        transparent = true,
        non_consuming = true,
        description = "Peek Ghost bar while holding Super",
    })
end

for _, entry in ipairs(keybinds_data.build(cfg)) do
    local opts = {}
    if entry.desc and entry.desc ~= "" then
        opts.description = entry.desc
    end
    if entry.locked then
        opts.locked = true
    end
    if entry.repeating then
        opts.repeating = true
    end
    if entry.release then
        opts.release = true
    end
    if entry.mouse then
        opts.mouse = true
    end
    if entry.non_consuming then
        opts.non_consuming = true
    end
    if entry.ignore_mods then
        opts.ignore_mods = true
    end
    local dispatcher
    if cfg.ghost_super_peek == true and entry.chord == "SUPER + SUPER_L" then
        dispatcher = on_ghost_super_release
        opts.release = true
        opts.transparent = true
        opts.ignore_mods = true
    else
        dispatcher = make_dispatcher(entry)
    end
    local is_switch = type(entry.chord) == "string" and entry.chord:sub(1, 7) == "switch:"
    if next(opts) then
        if is_switch then
            pcall(hl.bind, entry.chord, dispatcher, opts)
        else
            hl.bind(entry.chord, dispatcher, opts)
        end
    else
        if is_switch then
            pcall(hl.bind, entry.chord, dispatcher)
        else
            hl.bind(entry.chord, dispatcher)
        end
    end
end

if hl.define_submap and hl.dsp.submap then
    hl.define_submap("passthrough", function()
        hl.bind("SUPER + Escape", hl.dsp.submap("reset"), {
            description = "Exit VM keybind passthrough mode",
        })
    end)
    hl.define_submap("resize", function()
        hl.bind("H", resize_step(-5, 0), { repeating = true, description = "Shrink width" })
        hl.bind("L", resize_step(5, 0), { repeating = true, description = "Grow width" })
        hl.bind("K", resize_step(0, -5), { repeating = true, description = "Shrink height" })
        hl.bind("J", resize_step(0, 5), { repeating = true, description = "Grow height" })
        hl.bind("Left", resize_step(-5, 0), { repeating = true, description = "Shrink width" })
        hl.bind("Right", resize_step(5, 0), { repeating = true, description = "Grow width" })
        hl.bind("Up", resize_step(0, -5), { repeating = true, description = "Shrink height" })
        hl.bind("Down", resize_step(0, 5), { repeating = true, description = "Grow height" })
        hl.bind("Escape", hl.dsp.submap("reset"), { description = "Exit resize mode" })
        hl.bind("Return", hl.dsp.submap("reset"), { description = "Exit resize mode" })
        hl.bind("CTRL + SUPER + R", hl.dsp.submap("reset"), { description = "Exit resize mode" })
    end)
end
