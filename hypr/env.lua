local ctx = require("kaze._ctx")
local cfg = ctx.cfg

local home = os.getenv("HOME") or ""
if home ~= "" then
    local local_bin = home .. "/.local/bin"
    local cur_path = os.getenv("PATH") or "/usr/local/bin:/usr/bin:/bin"
    if not (":" .. cur_path .. ":"):find(":" .. local_bin .. ":", 1, true) then
        hl.env("PATH", local_bin .. ":" .. cur_path)
    end
end

local uwsm_active = (os.getenv("UWSM_FINALIZE_VARNAMES") or "") ~= ""
    or (os.getenv("UWSM_ID") or "") ~= ""

if not uwsm_active then
    hl.env("HYPRLAND_NO_SD_VARS", "1")
end
hl.env("XDG_CURRENT_DESKTOP", "Hyprland")
hl.env("XDG_SESSION_TYPE", "wayland")
hl.env("XDG_SESSION_DESKTOP", "Hyprland")

hl.env("GDK_BACKEND", "wayland,x11")
hl.env("QT_QPA_PLATFORM", "wayland;xcb")
hl.env("QT_WAYLAND_DISABLE_WINDOWDECORATION", "1")
hl.env("QT_AUTO_SCREEN_SCALE_FACTOR", "1")
hl.env("SDL_VIDEODRIVER", "wayland,x11")
hl.env("CLUTTER_BACKEND", "wayland")
hl.env("ELECTRON_OZONE_PLATFORM_HINT", "auto")
hl.env("_JAVA_AWT_WM_NONREPARENTING", "1")

local _, all, ctype = require("kaze.fs").utf8_locale()
if all ~= (os.getenv("LC_ALL") or "") then hl.env("LC_ALL", all) end
if ctype ~= os.getenv("LC_CTYPE") then hl.env("LC_CTYPE", ctype) end

local cursor_theme = (type(cfg.cursor_theme) == "string" and cfg.cursor_theme ~= "") and cfg.cursor_theme or "Adwaita"
local raw_cursor_size = tonumber(cfg.cursor_size)
local cursor_size = (raw_cursor_size and raw_cursor_size == raw_cursor_size and raw_cursor_size > 0 and raw_cursor_size < math.huge)
    and tostring(math.floor(raw_cursor_size))
    or "24"
local terminal = (type(cfg.terminal) == "string" and cfg.terminal ~= "") and cfg.terminal or "kaze-footclient"
hl.env("XCURSOR_THEME", cursor_theme)
hl.env("XCURSOR_SIZE", cursor_size)
hl.env("HYPRCURSOR_THEME", cursor_theme)
hl.env("HYPRCURSOR_SIZE", cursor_size)
hl.env("TERMINAL", terminal)
local config_home = os.getenv("XDG_CONFIG_HOME")
if not config_home or config_home == "" then
    config_home = home .. "/.config"
end
hl.env("imv_config", config_home .. "/imv/kaze-theme")

if cfg.fcitx5 == true or (cfg.fcitx5 ~= false and cfg.profile == "full") then
    hl.env("XMODIFIERS", "@im=fcitx")
    hl.env("QT_IM_MODULES", "wayland;fcitx")
end

if type(cfg.drm_devices) == "string" and cfg.drm_devices ~= "" then
    hl.env("AQ_DRM_DEVICES", cfg.drm_devices)
end

if cfg.prefer_mesa_egl == true then
    hl.env("__EGL_VENDOR_LIBRARY_FILENAMES", "/usr/share/glvnd/egl_vendor.d/50_mesa.json")
end

