-- Pure-Lua monitor, workspace, and presentation planner for `kaze-display` (0 I/O).
local M = {}

local json = require("kaze.json")

local function scale_num(m)
    local s = tonumber(m and m.scale) or 1
    if s <= 0 then s = 1 end
    if s % 1 == 0 then
        return math.floor(s)
    end
    return s
end

local function preserve_mode(m)
    if type(m) == "table" and not m.disabled and (tonumber(m.width) or 0) > 0 and (tonumber(m.height) or 0) > 0 then
        local hz = tonumber(m.refresh) or 0
        if hz > 0 then
            return string.format("%dx%d@%.2f", math.floor(m.width), math.floor(m.height), hz)
        end
        return string.format("%dx%d", math.floor(m.width), math.floor(m.height))
    end
    return "preferred"
end

local function quote_lua(s)
    return string.format("%q", tostring(s))
end

local function format_hl_monitor(spec)
    local parts = {
        "output = " .. quote_lua(spec.output or ""),
    }
    if spec.disabled == true then
        parts[#parts + 1] = "disabled = true"
    else
        if spec.mode ~= nil then
            parts[#parts + 1] = "mode = " .. quote_lua(spec.mode)
        end
        if spec.position ~= nil then
            parts[#parts + 1] = "position = " .. quote_lua(spec.position)
        end
        if spec.scale ~= nil then
            parts[#parts + 1] = "scale = " .. tostring(spec.scale)
        end
        parts[#parts + 1] = "disabled = false"
        parts[#parts + 1] = "mirror = " .. quote_lua(spec.mirror or "")
    end
    return "hl.monitor({ " .. table.concat(parts, ", ") .. " })"
end

function M.is_virtual_monitor(name, mon)
    if type(name) == "table" and mon == nil then
        mon = name
        name = mon.name
    end
    local n = type(name) == "string" and name or ""
    if n:match("^HEADLESS%-") ~= nil or n == "kaze-share" then
        return true
    end
    if type(mon) == "table" then
        if mon.virtual == true or mon.backend == "headless" then
            return true
        end
        if type(mon.hardwareDetails) == "table" and mon.hardwareDetails.backend == "headless" then
            return true
        end
        if type(mon.description) == "string" and mon.description:lower():find("headless", 1, true) ~= nil then
            return true
        end
    end
    return false
end

local function is_mirror_active(m)
    local mo = type(m) == "table" and m.mirror_of or nil
    return type(mo) == "string" and mo ~= "" and mo ~= "none"
end

function M.parse_monitors(json_str)
    if type(json_str) ~= "string" or not json_str:find("%S") then
        return {}
    end
    local ok, parsed = pcall(json.decode, json_str)
    if not ok or type(parsed) ~= "table" then
        return {}
    end
    local out = {}
    for _, m in ipairs(parsed) do
        if type(m) == "table" and type(m.name) == "string" and m.name ~= "" then
            local mirror_of = type(m.mirrorOf) == "string" and m.mirrorOf or "none"
            if mirror_of == "" then
                mirror_of = "none"
            end
            local backend = (type(m.hardwareDetails) == "table" and type(m.hardwareDetails.backend) == "string")
                and m.hardwareDetails.backend
                or ""
            local active_ws = (type(m.activeWorkspace) == "table" and tonumber(m.activeWorkspace.id)) or nil
            local active_ws_name = (type(m.activeWorkspace) == "table" and type(m.activeWorkspace.name) == "string")
                and m.activeWorkspace.name
                or nil
            out[#out + 1] = {
                id = tonumber(m.id),
                name = m.name,
                description = type(m.description) == "string" and m.description or "",
                width = tonumber(m.width) or 0,
                height = tonumber(m.height) or 0,
                x = tonumber(m.x) or 0,
                y = tonumber(m.y) or 0,
                refresh = tonumber(m.refreshRate) or 0,
                scale = tonumber(m.scale) or 1,
                disabled = m.disabled == true,
                dpms = m.dpmsStatus ~= false,
                focused = m.focused == true,
                mirror_of = mirror_of,
                active_workspace = active_ws,
                active_workspace_name = active_ws_name,
                backend = backend,
                virtual = M.is_virtual_monitor(m.name, {
                    backend = backend,
                    description = m.description,
                    hardwareDetails = m.hardwareDetails,
                }),
            }
        end
    end
    return out
end

local function is_internal_name(name)
    return name:match("^eDP%-") ~= nil or name:match("^LVDS%-") ~= nil or name:match("^DSI%-") ~= nil
end

function M.pick_roles(monitors, include_virtual)
    if type(monitors) ~= "table" or #monitors == 0 then
        return nil, {}, {}
    end
    local physical = {}
    local virtuals = {}
    for _, m in ipairs(monitors) do
        if M.is_virtual_monitor(m.name, m) then
            virtuals[#virtuals + 1] = m
        else
            physical[#physical + 1] = m
        end
    end
    if include_virtual then
        -- Explicit sharing may use a nested or headless display, but never kaze-share as its source.
        for _, m in ipairs(virtuals) do
            if m.name ~= "kaze-share" then
                physical[#physical + 1] = m
            end
        end
    end
    if #physical == 0 then
        return nil, {}, virtuals
    end
    local internal = nil
    for _, m in ipairs(physical) do
        if is_internal_name(m.name) then
            internal = m
            break
        end
    end
    if not internal then
        internal = physical[1]
    end
    local externals = {}
    for _, m in ipairs(physical) do
        if m.name ~= internal.name then
            externals[#externals + 1] = m
        end
    end
    return internal, externals, virtuals
end

function M.pick_primary_enabled(internal, externals)
    if type(internal) == "table" and not internal.disabled then
        return internal
    end
    for _, ext in ipairs(externals or {}) do
        if type(ext) == "table" and not ext.disabled then
            return ext
        end
    end
    return internal or (externals and externals[1]) or nil
end

local function has_kaze_share(list)
    for _, m in ipairs(list or {}) do
        if type(m) == "table" and m.name == "kaze-share" then
            return true
        end
    end
    return false
end

local function kaze_share_monitor_cmd()
    return format_hl_monitor({
        output = "kaze-share",
        mode = "1920x1080@60",
        position = "9999x0",
        scale = 1,
    })
end

function M.parse_workspaces(ws_json, clients_json)
    local raw_ws = {}
    if type(ws_json) == "string" and ws_json:find("%S") then
        local ok, parsed = pcall(json.decode, ws_json)
        if ok and type(parsed) == "table" then
            raw_ws = parsed
        end
    end
    local raw_clients = {}
    if type(clients_json) == "string" and clients_json:find("%S") then
        local ok, parsed = pcall(json.decode, clients_json)
        if ok and type(parsed) == "table" then
            raw_clients = parsed
        end
    end

    local apps_by_ws = {}
    local seen_by_ws = {}
    for _, c in ipairs(raw_clients) do
        if type(c) == "table" then
            local ws_id = type(c.workspace) == "table" and tonumber(c.workspace.id) or nil
            if ws_id and ws_id >= 0 then
                local label = (type(c.class) == "string" and c.class ~= "" and c.class)
                    or (type(c.initialClass) == "string" and c.initialClass ~= "" and c.initialClass)
                    or (type(c.title) == "string" and c.title ~= "" and c.title)
                    or nil
                if label then
                    apps_by_ws[ws_id] = apps_by_ws[ws_id] or {}
                    seen_by_ws[ws_id] = seen_by_ws[ws_id] or {}
                    if not seen_by_ws[ws_id][label] and #apps_by_ws[ws_id] < 3 then
                        seen_by_ws[ws_id][label] = true
                        apps_by_ws[ws_id][#apps_by_ws[ws_id] + 1] = label
                    end
                end
            end
        end
    end

    local out = {}
    for _, w in ipairs(raw_ws) do
        if type(w) == "table" then
            local id = tonumber(w.id)
            if id and id >= 0 then
                out[#out + 1] = {
                    id = id,
                    name = type(w.name) == "string" and w.name or tostring(id),
                    monitor = type(w.monitor) == "string" and w.monitor or "",
                    windows = tonumber(w.windows) or 0,
                    apps = apps_by_ws[id] or {},
                }
            end
        end
    end
    table.sort(out, function(a, b) return a.id < b.id end)
    return out
end

function M.pick_clean_workspace_id(workspaces)
    local used = {}
    for _, w in ipairs(workspaces or {}) do
        local id = type(w) == "table" and tonumber(w.id) or tonumber(w)
        if id and id > 0 then
            used[math.floor(id)] = true
        end
    end
    for _, candidate in ipairs({ 9, 8, 7, 6, 5, 4, 3, 2, 1, 10 }) do
        if not used[candidate] then
            return candidate
        end
    end
    local n = 11
    while used[n] do
        n = n + 1
    end
    return n
end

function M.format_workspace_entry(ws, current_ws_id)
    local id = tonumber(ws and ws.id) or 0
    local apps = type(ws and ws.apps) == "table" and ws.apps or {}
    local windows = tonumber(ws and ws.windows) or 0
    local mon = type(ws and ws.monitor) == "string" and ws.monitor or ""
    local cur = current_ws_id ~= nil and tonumber(current_ws_id) or nil
    local is_current = (cur ~= nil and id == cur)

    local loc_parts = {}
    if is_current then
        loc_parts[#loc_parts + 1] = "current"
    end
    if mon ~= "" then
        loc_parts[#loc_parts + 1] = "on " .. mon
    end
    local loc = #loc_parts > 0 and ("  (" .. table.concat(loc_parts, ", ") .. ")") or ""

    if #apps > 0 then
        return string.format("WS %d  [%s]%s", id, table.concat(apps, ", "), loc)
    elseif windows > 0 then
        return string.format("WS %d  [%d %s]%s", id, windows, windows == 1 and "window" or "windows", loc)
    elseif mon ~= "" or is_current then
        return string.format("WS %d  [empty]%s", id, loc)
    end
    return string.format("WS %d  [new empty workspace]", id)
end

function M.format_workspace_brief(ws_id, workspaces)
    local id = tonumber(ws_id) or 0
    for _, w in ipairs(workspaces or {}) do
        if tonumber(w and w.id) == id then
            local apps = type(w.apps) == "table" and w.apps or {}
            if #apps > 0 then
                local shown = { apps[1] }
                if apps[2] then
                    shown[2] = apps[2]
                end
                return string.format("WS %d: %s", id, table.concat(shown, ", "))
            end
            break
        end
    end
    return string.format("WS %d", id)
end

function M.order_workspaces_for_picker(workspaces, _current_ws_id)
    local ordered = {}
    for _, w in ipairs(workspaces or {}) do
        if type(w) == "table" then
            ordered[#ordered + 1] = w
        end
    end
    table.sort(ordered, function(a, b)
        return (tonumber(a.id) or 0) < (tonumber(b.id) or 0)
    end)
    return ordered
end

function M.format_monitor(m)
    local state = m.disabled and "disabled" or (m.focused and "active*" or "active")
    local hz = m.refresh > 0 and string.format("@%.0fHz", m.refresh) or ""
    local geom = (m.width > 0 and m.height > 0) and string.format("%dx%d%s", m.width, m.height, hz) or "off"
    local tag = m.virtual and ", virtual" or ""
    return string.format("%s  (%s, %s%s)", m.name, geom, state, tag)
end

function M.can_present_in_place(monitors, output)
    return #monitors == 1 and output ~= nil and not output.disabled
end

-- Returns { eval_cmds = { "hl.monitor({ ... })", ... }, needs_reload = bool, summary = "...", target_ext = ... } or nil, err
function M.plan(mode, monitors, opts)
    if type(monitors) ~= "table" or #monitors == 0 then
        return nil, "no monitors detected"
    end
    opts = opts or {}
    local internal, externals, virtuals = M.pick_roles(monitors, mode == "present")
    if not internal and mode == "virtual-share" then
        internal, externals, virtuals = M.pick_roles(monitors, true)
    end
    if not internal then
        return nil, "no usable monitors detected"
    end
    if mode == "present" and M.can_present_in_place(monitors, internal)
        and (not opts.target or opts.target == "" or opts.target == internal.name) then
        return {
            eval_cmds = {}, needs_reload = false,
            summary = "Presenting on " .. internal.name, target_ext = internal.name,
        }
    end
    local keep_kaze_share = has_kaze_share(virtuals)

    local target_ext = externals[1]
    if type(opts.target) == "string" and opts.target ~= "" then
        target_ext = nil
        for _, ext in ipairs(externals) do
            if ext.name == opts.target then
                target_ext = ext
                break
            end
        end
        if not target_ext then
            return nil, "external monitor not found: " .. opts.target
        end
    end

    local mirror_active = opts.was_mirror == true
    if not mirror_active then
        for _, m in ipairs(monitors) do
            if is_mirror_active(m) then
                mirror_active = true
                break
            end
        end
    end
    local needs_reload = mirror_active and mode ~= "mirror" and mode ~= "virtual-share"

    local function with_virtual_share(cmds)
        if keep_kaze_share then
            cmds[#cmds + 1] = kaze_share_monitor_cmd()
        end
        return cmds
    end

    if mode == "auto" then
        local cmds = {}
        local phys = { internal }
        for _, ext in ipairs(externals) do
            phys[#phys + 1] = ext
        end
        for _, m in ipairs(phys) do
            cmds[#cmds + 1] = format_hl_monitor({
                output = m.name,
                mode = "preferred",
                position = "auto",
                scale = scale_num(m),
            })
        end
        return {
            eval_cmds = with_virtual_share(cmds),
            needs_reload = needs_reload,
            summary = "Reset all monitors to auto",
            target_ext = target_ext and target_ext.name or nil,
        }
    end

    if mode == "internal" then
        local cmds = {
            format_hl_monitor({
                output = internal.name,
                mode = preserve_mode(internal),
                position = "0x0",
                scale = scale_num(internal),
            }),
        }
        for _, ext in ipairs(externals) do
            cmds[#cmds + 1] = format_hl_monitor({ output = ext.name, disabled = true })
        end
        return {
            eval_cmds = with_virtual_share(cmds),
            needs_reload = needs_reload,
            summary = "Internal only (" .. internal.name .. ")",
            target_ext = nil,
        }
    end

    if mode == "virtual-share" then
        local enabled_phys = {}
        local disabled_phys = {}
        if not internal.disabled then
            enabled_phys[#enabled_phys + 1] = internal
        else
            disabled_phys[#disabled_phys + 1] = internal
        end
        for _, ext in ipairs(externals) do
            if not ext.disabled then
                enabled_phys[#enabled_phys + 1] = ext
            else
                disabled_phys[#disabled_phys + 1] = ext
            end
        end

        local cmds = {}
        if #enabled_phys <= 1 then
            local primary = M.pick_primary_enabled(internal, externals)
            cmds[#cmds + 1] = format_hl_monitor({
                output = primary.name,
                mode = preserve_mode(primary),
                position = "0x0",
                scale = scale_num(primary),
            })
        else
            -- Preserve existing multi-monitor coordinates (e.g. Extend Left / Above where HDMI is at 0x0 and eDP is offset).
            for _, m in ipairs(enabled_phys) do
                cmds[#cmds + 1] = format_hl_monitor({
                    output = m.name,
                    mode = preserve_mode(m),
                    position = string.format("%dx%d", math.floor(tonumber(m.x) or 0), math.floor(tonumber(m.y) or 0)),
                    scale = scale_num(m),
                })
            end
        end
        cmds[#cmds + 1] = kaze_share_monitor_cmd()
        for _, m in ipairs(disabled_phys) do
            if not (#enabled_phys == 0 and m.name == (M.pick_primary_enabled(internal, externals) or {}).name) then
                cmds[#cmds + 1] = format_hl_monitor({ output = m.name, disabled = true })
            end
        end
        return {
            eval_cmds = cmds,
            needs_reload = needs_reload,
            summary = "Virtual Share 1080p (kaze-share)",
            target_ext = nil,
        }
    end

    if not target_ext then
        return nil, "no external monitor connected"
    end

    local function ordered_externals()
        local list = { target_ext }
        for _, ext in ipairs(externals) do
            if ext.name ~= target_ext.name then
                list[#list + 1] = ext
            end
        end
        return list
    end

    if mode == "external" then
        local cmds = {}
        for _, ext in ipairs(ordered_externals()) do
            cmds[#cmds + 1] = format_hl_monitor({
                output = ext.name,
                mode = preserve_mode(ext),
                position = "auto",
                scale = scale_num(ext),
            })
        end
        cmds[#cmds + 1] = format_hl_monitor({ output = internal.name, disabled = true })
        return {
            eval_cmds = with_virtual_share(cmds),
            needs_reload = needs_reload,
            summary = "External only (" .. target_ext.name .. ")",
            target_ext = target_ext.name,
        }
    elseif mode == "extend-right" or mode == "present" or mode == "mirror-scaled" then
        local cmds = {
            format_hl_monitor({
                output = internal.name,
                mode = preserve_mode(internal),
                position = "0x0",
                scale = scale_num(internal),
            }),
        }
        for _, ext in ipairs(ordered_externals()) do
            cmds[#cmds + 1] = format_hl_monitor({
                output = ext.name,
                mode = preserve_mode(ext),
                position = "auto-right",
                scale = scale_num(ext),
            })
        end
        local summary = "Extend right (" .. internal.name .. " -> " .. target_ext.name .. ")"
        if mode == "present" then
            summary = "Presenting on " .. target_ext.name
        elseif mode == "mirror-scaled" then
            summary = "Scaled mirror (" .. target_ext.name .. " <- " .. internal.name .. ")"
        end
        return {
            eval_cmds = with_virtual_share(cmds),
            needs_reload = needs_reload,
            summary = summary,
            target_ext = target_ext.name,
        }
    elseif mode == "extend-left" then
        local cmds = {
            format_hl_monitor({
                output = internal.name,
                mode = preserve_mode(internal),
                position = "0x0",
                scale = scale_num(internal),
            }),
        }
        for _, ext in ipairs(ordered_externals()) do
            cmds[#cmds + 1] = format_hl_monitor({
                output = ext.name,
                mode = preserve_mode(ext),
                position = "auto-left",
                scale = scale_num(ext),
            })
        end
        return {
            eval_cmds = with_virtual_share(cmds),
            needs_reload = needs_reload,
            summary = "Extend left (" .. target_ext.name .. " <- " .. internal.name .. ")",
            target_ext = target_ext.name,
        }
    elseif mode == "extend-up" then
        local cmds = {
            format_hl_monitor({
                output = internal.name,
                mode = preserve_mode(internal),
                position = "0x0",
                scale = scale_num(internal),
            }),
        }
        for _, ext in ipairs(ordered_externals()) do
            cmds[#cmds + 1] = format_hl_monitor({
                output = ext.name,
                mode = preserve_mode(ext),
                position = "auto-up",
                scale = scale_num(ext),
            })
        end
        return {
            eval_cmds = with_virtual_share(cmds),
            needs_reload = needs_reload,
            summary = "Extend above (" .. target_ext.name .. " above " .. internal.name .. ")",
            target_ext = target_ext.name,
        }
    elseif mode == "mirror" then
        local cmds = {
            format_hl_monitor({
                output = internal.name,
                mode = preserve_mode(internal),
                position = "0x0",
                scale = scale_num(internal),
            }),
        }
        for _, ext in ipairs(ordered_externals()) do
            cmds[#cmds + 1] = format_hl_monitor({
                output = ext.name,
                mode = preserve_mode(ext),
                position = "auto",
                scale = scale_num(ext),
                mirror = internal.name,
            })
        end
        return {
            eval_cmds = with_virtual_share(cmds),
            needs_reload = false,
            summary = "Mirror (" .. target_ext.name .. " = " .. internal.name .. ")",
            target_ext = target_ext.name,
        }
    end

    return nil, "unknown display mode: " .. tostring(mode)
end

-- Builds a safe revert plan from the pre-switch monitor snapshot before entering External Only.
-- Always re-enables the internal panel and preserves kaze-share when present.
function M.plan_external_revert(prev_monitors, prev_state, opts)
    if type(prev_monitors) ~= "table" or #prev_monitors == 0 then
        return nil, "no previous monitors snapshot"
    end
    opts = opts or {}
    prev_state = type(prev_state) == "table" and prev_state or {}
    local internal, externals = M.pick_roles(prev_monitors)
    if not internal then
        return nil, "no internal monitor to revert to"
    end

    local target_ext = externals[1]
    if type(opts.target) == "string" and opts.target ~= "" then
        for _, ext in ipairs(externals) do
            if ext.name == opts.target then
                target_ext = ext
                break
            end
        end
    end

    local revert_mode = "extend-right"
    if not target_ext or target_ext.disabled == true or prev_state.mode == "internal" then
        revert_mode = "internal"
    elseif prev_state.mode == "extend-left" or prev_state.mode == "extend-up" or prev_state.mode == "extend-right" or prev_state.mode == "auto" then
        revert_mode = prev_state.mode
    end

    -- Clear mirror_of from snapshot copies because External Only already exited any mirror state.
    local clean_mons = {}
    for _, m in ipairs(prev_monitors) do
        local copy = {}
        for k, v in pairs(m) do
            copy[k] = v
        end
        copy.mirror_of = "none"
        clean_mons[#clean_mons + 1] = copy
    end

    local plan, err = M.plan(revert_mode, clean_mons, {
        target = target_ext and target_ext.name or nil,
        was_mirror = false,
    })
    if not plan then
        return nil, err
    end

    return {
        mode = revert_mode,
        eval_cmds = plan.eval_cmds,
        needs_reload = false,
        internal_name = internal.name,
        target_ext = plan.target_ext,
        summary = "Reverted to " .. revert_mode .. " (" .. internal.name .. ")",
    }
end

-- Safety rules

function M.should_ignore_hotplug(mon_name, ctx)
    ctx = type(ctx) == "table" and ctx or {}
    if type(mon_name) ~= "string" or mon_name == "" or M.is_virtual_monitor(mon_name, ctx.monitor) then
        return true, "virtual"
    end
    if is_internal_name(mon_name) then
        return true, "internal"
    end
    if ctx.enabled == false then
        return true, "disabled"
    end
    if ctx.locked == true then
        return true, "locked"
    end
    if type(ctx.now) == "number" and type(ctx.started_at) == "number" and (ctx.now - ctx.started_at) < 5 then
        return true, "startup"
    end
    if type(ctx.now) == "number" and type(ctx.last_event_at) == "number" and (ctx.now - ctx.last_event_at) <= 1 then
        return true, "debounce"
    end
    return false, nil
end

function M.should_restore_dnd(state)
    return type(state) == "table" and state.dnd_managed == true and state.dnd_was_active == false
end

function M.plan_disconnect_recovery(removed_name, monitors, state)
    state = type(state) == "table" and state or {}
    local presenting = state.mode == "present"
    if type(removed_name) ~= "string" or removed_name == "" or removed_name == "kaze-share"
        or (M.is_virtual_monitor(removed_name) and not (presenting and state.external_monitor == removed_name)) then
        return {
            ignored = true,
            eval_cmds = {},
            needs_reload = false,
            recover_internal = false,
            clear_present = false,
            cleanup_mirror = false,
            restore_bar = false,
            restore_dnd = false,
            ext_affected = false,
        }
    end

    local remaining = {}
    local virtuals = {}
    local removed_id_str = nil
    for _, m in ipairs(monitors or {}) do
        if m.name == removed_name and m.id ~= nil then
            removed_id_str = tostring(m.id)
        end
        if M.is_virtual_monitor(m.name, m) then
            virtuals[#virtuals + 1] = m
        end
        if m.name ~= removed_name and (not M.is_virtual_monitor(m.name, m) or (presenting and m.name ~= "kaze-share")) then
            remaining[#remaining + 1] = m
        end
    end

    local internal, externals = M.pick_roles(remaining, presenting)
    local any_enabled = false
    local ext_still_present = false
    for _, m in ipairs(remaining) do
        if not m.disabled then
            any_enabled = true
        end
        if type(state.external_monitor) == "string" and state.external_monitor ~= "" and m.name == state.external_monitor then
            ext_still_present = true
        end
    end

    local matches_ext = state.external_monitor == removed_name
    local ext_affected = matches_ext
        or (type(state.external_monitor) == "string" and state.external_monitor ~= "" and not ext_still_present)
        or (state.external_monitor == nil and #externals == 0)

    local was_mirror = ext_affected and (state.mode == "mirror" or state.control_on_laptop == true)
    if not was_mirror then
        for _, m in ipairs(remaining) do
            if is_mirror_active(m) and (ext_affected or m.mirror_of == removed_name or (removed_id_str ~= nil and m.mirror_of == removed_id_str)) then
                was_mirror = true
                break
            end
        end
    end

    local eval_cmds = {}
    local recover_internal = false
    if internal and (not any_enabled or (internal.disabled and (ext_affected or state.mode == "external" or #externals == 0))) then
        recover_internal = true
        eval_cmds[#eval_cmds + 1] = format_hl_monitor({
            output = internal.name,
            mode = "preferred",
            position = "0x0",
            scale = scale_num(internal),
        })
    end
    if was_mirror and has_kaze_share(virtuals) then
        eval_cmds[#eval_cmds + 1] = kaze_share_monitor_cmd()
    end

    local cleanup_mirror = ext_affected
        and (state.mode == "mirror" or state.mode == "mirror-scaled" or state.mirror_pid ~= nil)
    local clear_present = ext_affected
        and (state.mode == "present" or state.present_workspace ~= nil or state.control_on_laptop == true)
    local restore_bar = ext_affected
        and type(state.bar_hidden_monitors) == "table"
        and #state.bar_hidden_monitors > 0
        and (matches_ext or state.mode == "present" or state.mode == "mirror-scaled" or clear_present or cleanup_mirror)
    local restore_dnd = M.should_restore_dnd(state)
        and ext_affected
        and (matches_ext or clear_present or cleanup_mirror)

    return {
        ignored = false,
        eval_cmds = eval_cmds,
        needs_reload = was_mirror,
        recover_internal = recover_internal,
        internal_name = internal and internal.name or nil,
        clear_present = clear_present,
        cleanup_mirror = cleanup_mirror,
        restore_bar = restore_bar,
        restore_dnd = restore_dnd,
        ext_affected = ext_affected,
    }
end

function M.edid_signature(monitors)
    local keys = {}
    for _, m in ipairs(monitors or {}) do
        if type(m) == "table" and not M.is_virtual_monitor(m.name, m) then
            local desc = type(m.description) == "string" and m.description:gsub("^%s+", ""):gsub("%s+$", "") or ""
            if desc ~= "" then
                keys[#keys + 1] = "desc:" .. desc
            elseif type(m.name) == "string" and m.name ~= "" then
                keys[#keys + 1] = "name:" .. m.name
            end
        end
    end
    table.sort(keys)
    return table.concat(keys, "|")
end

function M.plan_lid_closed(monitors, workspaces)
    local internal, externals = M.pick_roles(monitors, false)
    if not internal or not is_internal_name(internal.name) then
        return { action = "noop", eval_cmds = {}, move_workspaces = {} }
    end
    local active_ext = nil
    for _, ext in ipairs(externals or {}) do
        if not ext.disabled then
            active_ext = ext
            break
        end
    end
    if not active_ext then
        return {
            action = "lock_only",
            internal_name = internal.name,
            eval_cmds = {},
            move_workspaces = {},
        }
    end
    local move_workspaces = {}
    for _, ws in ipairs(workspaces or {}) do
        if type(ws) == "table" and ws.monitor == internal.name and ws.id ~= nil then
            move_workspaces[#move_workspaces + 1] = {
                workspace = ws.id,
                target_monitor = active_ext.name,
            }
        end
    end
    return {
        action = "clamshell",
        internal_name = internal.name,
        target_ext = active_ext.name,
        move_workspaces = move_workspaces,
        eval_cmds = {
            format_hl_monitor({
                output = internal.name,
                disabled = true,
            }),
        },
    }
end

function M.plan_lid_opened(monitors, saved_profile)
    local internal = M.pick_roles(monitors, false)
    if not internal or not is_internal_name(internal.name) then
        return { action = "noop", eval_cmds = {} }
    end
    if type(saved_profile) == "table" and type(saved_profile.mode) == "string" and saved_profile.mode ~= "" then
        return {
            action = "restore_profile",
            internal_name = internal.name,
            mode = saved_profile.mode,
            eval_cmds = {},
        }
    end
    return {
        action = "enable_internal",
        internal_name = internal.name,
        eval_cmds = {
            format_hl_monitor({
                output = internal.name,
                mode = preserve_mode(internal),
                position = "auto",
                scale = scale_num(internal),
            }),
        },
    }
end

return M
