-- Minimal Hyprland-only settings loader (defaults + optional ~/.config/hypr/user.lua).
-- kaze-shell natively owns bar layout, theme/palettes, wallpaper, idle, lockscreen, and Night Light.
local fs = require("kaze.fs")

local M = {}

local DEFAULT_SCRATCHPADS = {
    scratch = "kaze-footclient -N",
    music = "sh -c 'for app in spotify-launcher spotify ncspot rmpc cmus ncmpcpp amberol lollypop elisa; do "
        .. "if command -v \"$app\" >/dev/null 2>&1; then case \"$app\" in ncspot|rmpc|cmus|ncmpcpp) exec kaze-footclient -N -e \"$app\" ;; *) exec \"$app\" ;; esac; fi; "
        .. "done; command -v notify-send >/dev/null 2>&1 && notify-send -a kaze -t 3000 \"Music scratchpad\" \"Install a player or set scratchpads.music in ~/.config/hypr/user.lua\"'",
    communication = "sh -c 'for app in vesktop discord telegram-desktop signal-desktop element-desktop slack thunderbird; do "
        .. "if command -v \"$app\" >/dev/null 2>&1; then exec \"$app\"; fi; "
        .. "done; command -v notify-send >/dev/null 2>&1 && notify-send -a kaze -t 3000 \"Communication scratchpad\" \"Install a chat app or set scratchpads.communication in ~/.config/hypr/user.lua\"'",
    todo = "sh -c 'docs=$(xdg-user-dir DOCUMENTS 2>/dev/null || true); "
        .. "[ -n \"$docs\" ] && [ \"$docs\" != \"$HOME\" ] || docs=\"$HOME/Documents\"; "
        .. "mkdir -p -- \"$docs\"; todo=\"$docs/todo.md\"; ed=\"${EDITOR:-}\"; "
        .. "if [ -z \"$ed\" ] || ! command -v \"$ed\" >/dev/null 2>&1; then for c in nvim vim nano; do if command -v \"$c\" >/dev/null 2>&1; then ed=\"$c\"; break; fi; done; fi; "
        .. "if [ -n \"$ed\" ]; then exec kaze-footclient -N -e \"$ed\" \"$todo\"; "
        .. "else command -v notify-send >/dev/null 2>&1 && notify-send -a kaze -t 3000 \"Todo scratchpad\" \"Install nvim or set scratchpads.todo in ~/.config/hypr/user.lua\"; fi'",
}

local DEFAULTS = {
    profile = "minimal",
    layout = "dwindle",
    font = "CaskaydiaCove Nerd Font",
    terminal = "kaze-footclient",
    browser = "xdg-open https://",
    editor = "nvim",
    files = "thunar",
    cursor_theme = "Adwaita",
    cursor_size = 24,
    no_hardware_cursors = nil,
    kb_layout = "us",
    accel_profile = "flat",
    workspace_swipe = true,
    persistent_workspaces = 5,
    display_hotplug_menu = true,
    drm_devices = nil,
    prefer_mesa_egl = false,
    smart_gaps = false,
    fcitx5 = nil,
    gaps_in = 4,
    gaps_out = 8,
    border_size = 2,
    rounding = 0,
    shadow = false,
    tui_drawer_x = 58,
    ghost_super_peek = false,
    border_override = nil,
    blur = {
        enabled = true,
        size = 6,
        passes = 2,
        xray = true,
    },
    opacity = {
        active = 1.0,
        inactive = 1.0,
    },
    focus_mode = {
        allow_tearing = false,
        hide_bar = false,
    },
    project_dirs = nil,
    project_mode = "shell",
    monitors = nil,
    scratchpads = DEFAULT_SCRATCHPADS,
}

local function deepcopy(v)
    if type(v) ~= "table" then
        return v
    end
    local out = {}
    for k, val in pairs(v) do
        out[k] = deepcopy(val)
    end
    return out
end

local function deepmerge(dst, src)
    for k, v in pairs(src) do
        if type(v) == "table" and type(dst[k]) == "table" and #v == 0 and #dst[k] == 0 then
            deepmerge(dst[k], v)
        else
            dst[k] = deepcopy(v)
        end
    end
    return dst
end

function M.defaults()
    return deepcopy(DEFAULTS)
end

function M.has_hybrid_nvidia_gpu(drm_root)
    local root = drm_root or "/sys/class/drm"
    local has_nvidia = false
    local has_other = false
    for i = 0, 7 do
        local raw = fs.read_file(root .. "/card" .. tostring(i) .. "/device/vendor")
        if raw then
            local vendor = raw:lower():match("0x%x+")
            if vendor == "0x10de" then
                has_nvidia = true
            elseif vendor and vendor ~= "" then
                has_other = true
            end
        end
    end
    return has_nvidia and has_other
end

function M.no_hardware_cursors(cfg, drm_root)
    local v = nil
    if type(cfg) == "table" then
        v = cfg.no_hardware_cursors
    end
    if v == true then
        return 1
    elseif v == false then
        return 0
    elseif type(v) == "number" then
        local n = math.floor(v)
        if n < 0 then return 0 end
        if n > 2 then return 2 end
        return n
    end
    if M.has_hybrid_nvidia_gpu(drm_root) then
        return 1
    end
    return 2
end

-- Resolved visual settings shared between hypr/core.lua and Focus/Game Mode restore.
function M.visual_config(cfg)
    cfg = cfg or DEFAULTS
    local blur = type(cfg.blur) == "table" and cfg.blur or {}
    local op = type(cfg.opacity) == "table" and cfg.opacity or {}
    local shadow_tbl
    if type(cfg.shadow) == "table" then
        shadow_tbl = {
            enabled = cfg.shadow.enabled == true,
        }
        if cfg.shadow.range ~= nil then shadow_tbl.range = tonumber(cfg.shadow.range) end
        if cfg.shadow.render_power ~= nil then shadow_tbl.render_power = tonumber(cfg.shadow.render_power) end
        if type(cfg.shadow.color) == "string" and cfg.shadow.color ~= "" then
            shadow_tbl.color = cfg.shadow.color
        end
    else
        shadow_tbl = {
            enabled = cfg.shadow == true,
        }
    end
    local valid_layouts = {
        dwindle = true,
        master = true,
        scrolling = true,
        monocle = true,
    }
    local layout = type(cfg.layout) == "string" and valid_layouts[cfg.layout] and cfg.layout or "dwindle"
    return {
        general = {
            layout = layout,
            allow_tearing = false,
            gaps_in = tonumber(cfg.gaps_in) or 4,
            gaps_out = tonumber(cfg.gaps_out) or 8,
            border_size = tonumber(cfg.border_size) or 2,
        },
        decoration = {
            rounding = tonumber(cfg.rounding) or 0,
            active_opacity = tonumber(op.active) or 1.0,
            inactive_opacity = tonumber(op.inactive) or 1.0,
            blur = {
                enabled = blur.enabled ~= false,
                size = blur.size or DEFAULTS.blur.size,
                passes = blur.passes or DEFAULTS.blur.passes,
                xray = blur.xray ~= false,
            },
            shadow = shadow_tbl,
        },
        animations = {
            enabled = true,
        },
    }
end

function M.style_path(home)
    return fs.config_dir(home) .. "/hypr/kaze-style.lua"
end

function M.user_path(home)
    return fs.config_dir(home) .. "/hypr/user.lua"
end

function M.profile_path(home)
    return fs.config_dir(home) .. "/kaze/profile"
end

local function load_overlay(cfg, path)
    if not fs.file_exists(path) then
        return
    end
    local chunk, err = loadfile(path, "t", {})
    if not chunk then
        io.stderr:write("kaze warning: failed to load " .. path .. ": " .. tostring(err) .. "\n")
        return
    end
    local ok, res = pcall(chunk)
    if ok and type(res) == "table" then
        deepmerge(cfg, res)
    elseif not ok then
        io.stderr:write("kaze warning: error running " .. path .. ": " .. tostring(res) .. "\n")
    end
end

function M.load(opts)
    opts = opts or {}
    local cfg = deepcopy(DEFAULTS)

    local spath = opts.style_path or M.style_path(opts.home)
    load_overlay(cfg, spath)

    local prof_path = opts.profile_path or M.profile_path(opts.home)
    local raw_prof = fs.read_file(prof_path)
    if raw_prof then
        local p = raw_prof:match("^%s*(%S+)%s*$")
        if p == "minimal" or p == "full" then
            cfg.profile = p
        end
    end

    local upath = opts.user_path or M.user_path(opts.home)
    load_overlay(cfg, upath)

    return cfg
end

return M
