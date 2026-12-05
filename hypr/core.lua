local ctx = require("kaze._ctx")
local hypr_user = require("kaze.hypr_user")
local cfg = ctx.cfg

local vis = hypr_user.visual_config(cfg)

-- Fallback neutral colors before kaze-shell's built-in Hyprland template runs.
-- Once ~/.config/hypr/kaze-theme.lua exists, kaze_theme.apply_theme() overrides these live.
hl.config({
    general = {
        layout = vis.general.layout or "dwindle",
        allow_tearing = vis.general.allow_tearing,
        gaps_in = vis.general.gaps_in,
        gaps_out = vis.general.gaps_out,
        border_size = vis.general.border_size,
        ["col.active_border"] = "rgba(7aa2f7ee)",
        ["col.inactive_border"] = "rgba(414868aa)",
    },

    dwindle = {
        preserve_split = true,
        smart_split = false,
        smart_resizing = true,
    },

    decoration = {
        rounding = vis.decoration.rounding,
        active_opacity = vis.decoration.active_opacity,
        inactive_opacity = vis.decoration.inactive_opacity,
        fullscreen_opacity = 1.0,
        blur = {
            enabled = vis.decoration.blur.enabled,
            size = vis.decoration.blur.size,
            passes = vis.decoration.blur.passes,
            xray = vis.decoration.blur.xray,
            new_optimizations = true,
            ignore_opacity = true,
            popups = false,
        },
        shadow = vis.decoration.shadow,
    },

    group = {
        groupbar = {
            font_family = cfg.font or "CaskaydiaCove Nerd Font",
            font_size = 11,
            height = 18,
            indicator_height = 2,
            gradients = false,
        },
    },

    animations = {
        enabled = true,
    },

    input = {
        kb_layout = cfg.kb_layout or "us",
        accel_profile = cfg.accel_profile or "flat",
        numlock_by_default = false,
        repeat_delay = 240,
        repeat_rate = 35,
        focus_on_close = 1,
        touchpad = {
            natural_scroll = true,
            disable_while_typing = true,
            scroll_factor = 0.35,
        },
    },

    misc = {
        disable_hyprland_logo = true,
        force_default_wallpaper = 0,
        animate_manual_resizes = false,
        animate_mouse_windowdragging = false,
        focus_on_activate = true,
        mouse_move_enables_dpms = true,
        key_press_enables_dpms = true,
        middle_click_paste = false,
        close_special_on_empty = true,
    },

    render = {
        direct_scanout = 2,
    },

    cursor = {
        no_hardware_cursors = hypr_user.no_hardware_cursors(cfg),
    },

    xwayland = {
        force_zero_scaling = true,
    },

    ecosystem = {
        no_update_news = true,
        no_donation_nag = true,
    },
})

if cfg.workspace_swipe ~= false then
    hl.gesture({
        fingers = 3,
        direction = "horizontal",
        action = "workspace",
    })
    hl.gesture({
        fingers = 3,
        direction = "vertical",
        action = "workspace",
    })
end

hl.curve("snappy", { type = "bezier", points = { { 0.08, 0.9 }, { 0.15, 1.0 } } })
hl.curve("fastOut", { type = "bezier", points = { { 0.2, 0.0 }, { 0.0, 1.0 } } })
hl.curve("expressiveFastSpatial", { type = "bezier", points = { { 0.42, 1.67 }, { 0.21, 0.90 } } })
hl.curve("expressiveDefaultSpatial", { type = "bezier", points = { { 0.38, 1.21 }, { 0.22, 1.00 } } })
hl.curve("emphasizedDecel", { type = "bezier", points = { { 0.05, 0.70 }, { 0.10, 1.00 } } })
hl.curve("emphasizedAccel", { type = "bezier", points = { { 0.30, 0.00 }, { 0.80, 0.15 } } })

hl.animation({ leaf = "windowsIn", enabled = true, speed = 4.2, bezier = "expressiveDefaultSpatial", style = "popin 84%" })
hl.animation({ leaf = "windowsOut", enabled = true, speed = 2.6, bezier = "emphasizedAccel", style = "popin 90%" })
hl.animation({ leaf = "windowsMove", enabled = true, speed = 4.0, bezier = "expressiveDefaultSpatial" })
hl.animation({ leaf = "workspaces", enabled = true, speed = 4.2, bezier = "expressiveDefaultSpatial", style = "slide" })
hl.animation({ leaf = "fade", enabled = true, speed = 3.2, bezier = "emphasizedDecel" })
hl.animation({ leaf = "border", enabled = true, speed = 4.0, bezier = "emphasizedDecel" })
hl.animation({ leaf = "layers", enabled = true, speed = 3.2, bezier = "expressiveDefaultSpatial", style = "fade" })
