local function sh_quote(s)
  return "'" .. tostring(s):gsub("'", "'\\''") .. "'"
end

local function read_file(path)
  local f = io.open(path, "rb")
  if not f then
    return nil
  end
  local data = f:read("*a")
  f:close()
  return data
end

local function write_file(path, content)
  local f, err = io.open(path, "wb")
  if not f then
    error("write_file failed for " .. tostring(path) .. ": " .. tostring(err), 2)
  end
  f:write(content)
  f:close()
end

local function exec_exit_code(cmd)
  local ok, why, code = os.execute(cmd)
  if type(ok) == "number" then
    return ok
  end
  if why == "exit" then
    return code
  end
  if ok then
    return 0
  end
  return code or 1
end

local function resolve_abs_dir(dir)
  local p = io.popen("cd " .. sh_quote(dir) .. " && pwd", "r")
  if not p then
    error("failed to resolve repo_dir: " .. tostring(dir), 2)
  end
  local out = p:read("*l")
  p:close()
  if not out or out == "" then
    error("empty resolved repo_dir for: " .. tostring(dir), 2)
  end
  return out
end

local function mkdir_p(path)
  local rc = exec_exit_code("mkdir -p -- " .. sh_quote(path))
  if rc ~= 0 then
    error("mkdir -p failed for " .. tostring(path), 2)
  end
end

local function write_executable(path, content)
  write_file(path, content)
  local rc = exec_exit_code("chmod +x -- " .. sh_quote(path))
  if rc ~= 0 then
    error("chmod +x failed for " .. tostring(path), 2)
  end
end

local function split_lines(text)
  local lines = {}
  if not text or text == "" then
    return lines
  end
  for line in (text .. "\n"):gmatch("(.-)\n") do
    lines[#lines + 1] = line
  end
  return lines
end

local PRESETS = {
  "omarchy-rail",
  "swiss-grid",
  "corner-hud",
  "ghost-zero",
  "dynamic-island",
  "hardware-notch",
  "glass-studio",
  "floating-rail",
  "caelestia",
  "tui-hacker",
  "retro-90s",
  "cinema-frame",
}

local ALIASES = {
  island = "dynamic-island",
  zentui = "omarchy-rail",
  omarchy = "omarchy-rail",
  rail = "omarchy-rail",
  brutalist = "omarchy-rail",
  swiss = "swiss-grid",
  notion = "swiss-grid",
  ["floating-islands"] = "corner-hud",
  ghost = "ghost-zero",
  ["zero-bar"] = "ghost-zero",
  ["concave-notch"] = "hardware-notch",
  glass = "glass-studio",
  macos = "glass-studio",
  ["caelestia-shell"] = "caelestia",
  ["m3-rail"] = "caelestia",
  material = "caelestia",
  tui = "tui-hacker",
  hacker = "tui-hacker",
  retro = "retro-90s",
  win95 = "retro-90s",
  pixel = "retro-90s",
  cinema = "cinema-frame",
}

local function make_sandbox(abs_repo)
  local p = io.popen("mktemp -d /tmp/kaze-bb-style-XXXXXX", "r")
  local root = p and p:read("*l") or ""
  if p then p:close() end
  if root == "" then
    error("mktemp failed", 2)
  end

  local sb = {
    root = root,
    home = root .. "/home",
    config = root .. "/config",
    data = root .. "/data",
    cache = root .. "/cache",
    state = root .. "/state",
    runtime = root .. "/runtime",
    bin = root .. "/bin",
    repo = abs_repo,
  }
  for _, d in ipairs({
    sb.home,
    sb.config .. "/kaze-shell/palettes",
    sb.config .. "/foot",
    sb.config .. "/kaze",
    sb.config .. "/hypr",
    sb.config .. "/gtk-3.0",
    sb.data,
    sb.cache,
    sb.state .. "/kaze-shell",
    sb.runtime,
    sb.bin,
  }) do
    mkdir_p(d)
  end

  for _, host_cmd in ipairs({
    "lua", "luac", "env", "sh", "bash", "cat", "cp", "mv", "rm", "mkdir",
    "chmod", "ln", "readlink", "basename", "dirname", "grep", "sed", "tr",
    "id", "ps", "test", "sleep", "head", "wc", "ls",
  }) do
    local hp = io.popen("command -v " .. sh_quote(host_cmd) .. " 2>/dev/null", "r")
    local resolved = hp and hp:read("*l") or ""
    if hp then hp:close() end
    if resolved ~= "" then
      exec_exit_code("ln -sf -- " .. sh_quote(resolved) .. " " .. sh_quote(sb.bin .. "/" .. host_cmd))
    end
  end

  for _, stub in ipairs({
    "hyprland", "hyprctl", "notify-send", "foot", "footclient", "wl-copy",
    "wl-paste", "wpctl", "playerctl", "busctl", "systemctl", "flock", "zsh",
  }) do
    write_executable(sb.bin .. "/" .. stub, "#!/bin/sh\nexit 0\n")
  end

  write_executable(sb.bin .. "/kaze-shell", string.format([=[#!/bin/sh
set -eu
if [ "${1:-}" = "config" ] && [ "${2:-}" = "validate" ]; then
  printf '%%s\n' "$*" >> %s
  exit "${TEST_VALIDATE_RC:-0}"
fi
if [ "${1:-}" = "msg" ] && [ "${2:-}" = "ping" ]; then
  printf 'pong\n'
  exit 0
fi
if [ "${1:-}" = "dmenu" ]; then
  cat > %s
  printf '%%s\n' "${TEST_STYLE_CHOICE:-}"
  exit "${TEST_DMENU_RC:-0}"
fi
printf '%%s\n' "$*" >> %s
exit 0
]=], sh_quote(sb.root .. "/validate.log"), sh_quote(sb.root .. "/dmenu.in"), sh_quote(sb.root .. "/kshell.log")))

  function sb:config_toml_path()
    return self.config .. "/kaze-shell/config.toml"
  end

  function sb:style_file_path()
    return self.config .. "/kaze/style"
  end

  function sb:hypr_style_path()
    return self.config .. "/hypr/kaze-style.lua"
  end

  function sb:gtk_style_path()
    return self.config .. "/gtk-3.0/kaze-style.css"
  end

  function sb:template_path()
    return self.repo .. "/config/kaze-shell/config.toml"
  end

  function sb:seed()
    local tpl = assert(read_file(self:template_path()))
    write_file(self:config_toml_path(), tpl)
    write_file(self.config .. "/foot/foot.ini", "[main]\n")
    for _, pal in ipairs({
      "Kaze-Amber", "Kaze-Caelestia", "Kaze-Everforest", "Kaze-Monochrome", "Kaze-Phosphor",
      "Kaze-Retro90s", "Kaze-RosePine", "Kaze-Sakura", "Kaze-Swiss",
    }) do
      write_file(
        self.config .. "/kaze-shell/palettes/" .. pal .. ".json",
        assert(read_file(self.repo .. "/config/kaze-shell/palettes/" .. pal .. ".json"))
      )
    end
  end

  function sb:run(bin_rel, argv, extra_env)
    local out_f = self.root .. "/stdout"
    local err_f = self.root .. "/stderr"
    local parts = {
      "env -i",
      "HOME=" .. sh_quote(self.home),
      "XDG_CONFIG_HOME=" .. sh_quote(self.config),
      "XDG_DATA_HOME=" .. sh_quote(self.data),
      "XDG_CACHE_HOME=" .. sh_quote(self.cache),
      "XDG_STATE_HOME=" .. sh_quote(self.state),
      "XDG_RUNTIME_DIR=" .. sh_quote(self.runtime),
      "PATH=" .. sh_quote(self.bin),
      "LANG=en_US.UTF-8",
      "LC_ALL=C.UTF-8",
    }
    if extra_env then
      for k, v in pairs(extra_env) do
        parts[#parts + 1] = k .. "=" .. sh_quote(v)
      end
    end
    parts[#parts + 1] = sh_quote(self.repo .. "/" .. bin_rel)
    for _, a in ipairs(argv or {}) do
      parts[#parts + 1] = sh_quote(a)
    end
    local cmd = table.concat(parts, " ") .. " >" .. sh_quote(out_f) .. " 2>" .. sh_quote(err_f)
    local code = exec_exit_code(cmd)
    local stdout = read_file(out_f) or ""
    local stderr = read_file(err_f) or ""
    return { code = code, stdout = stdout, stderr = stderr, combined = stdout .. stderr }
  end

  function sb:destroy()
    exec_exit_code("rm -rf -- " .. sh_quote(self.root))
  end

  return sb
end

local function with_sandbox(abs_repo, fn)
  local sb = make_sandbox(abs_repo)
  local ok, err = pcall(fn, sb)
  sb:destroy()
  if not ok then
    error(err, 0)
  end
end

local function register_tests(test, assert_eq, assert_true, assert_contains, repo_dir)
  local abs_repo = resolve_abs_dir(repo_dir)

  test("bb.style.cli_help_and_invalid_args", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      for _, flag in ipairs({ "-h", "--help" }) do
        local res = sb:run("bin/kaze-style", { flag })
        assert_eq(res.code, 0, flag .. " must exit 0")
        for _, id in ipairs(PRESETS) do
          assert_contains(res.stdout, id, flag .. " must list preset " .. id)
        end
      end

      for _, argv in ipairs({
        { "--bogus" },
        { "-x" },
        { "omarchy-rail", "swiss-grid" },
        { "not-a-style" },
        { "dynamic-island", "--bogus" },
        { "../omarchy-rail" },
        { "--tab", "invalid" },
      }) do
        local res = sb:run("bin/kaze-style", argv)
        assert_eq(res.code, 2, "invalid args (" .. table.concat(argv, " ") .. ") must exit 2")
      end
      assert_eq(read_file(sb:style_file_path()), nil, "invalid args must not write style state")
    end)
  end)

  test("bb.style.current_and_list_contract", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      local cur0 = sb:run("bin/kaze-style", { "--current" })
      assert_eq(cur0.code, 0)
      assert_eq(cur0.stdout, "dynamic-island\n")

      for _, active in ipairs(PRESETS) do
        assert_eq(sb:run("bin/kaze-style", { active, "--no-reload" }).code, 0)
        assert_eq(sb:run("bin/kaze-style", { "--current" }).stdout, active .. "\n")

        local list = sb:run("bin/kaze-style", { "--list" })
        assert_eq(list.code, 0)
        local lines = split_lines(list.stdout)
        local active_n, inactive_n = 0, 0
        for _, id in ipairs(PRESETS) do
          local pat = id:gsub("%-", "%%-")
          for _, ln in ipairs(lines) do
            if ln:match("^%* " .. pat .. "%f[%W]") then
              assert_eq(id, active)
              active_n = active_n + 1
            elseif ln:match("^  " .. pat .. "%f[%W]") then
              assert_true(id ~= active)
              inactive_n = inactive_n + 1
            end
          end
        end
        assert_eq(active_n, 1)
        assert_eq(inactive_n, #PRESETS - 1)
      end
    end)
  end)

  test("bb.style.all_presets_and_aliases_resolution", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      for _, id in ipairs(PRESETS) do
        local r = sb:run("bin/kaze-style", { id })
        assert_eq(r.code, 0, id .. " failed: " .. r.stderr)
        assert_contains(r.stdout, "Applied style '" .. id .. "'")
        assert_eq(read_file(sb:style_file_path()), id .. "\n")
        assert_true(read_file(sb:hypr_style_path()) ~= nil, id .. " writes hypr/kaze-style.lua")
        assert_true(read_file(sb:gtk_style_path()) ~= nil, id .. " writes gtk-3.0/kaze-style.css")
      end

      for alias, canonical in pairs(ALIASES) do
        local r = sb:run("bin/kaze-style", { alias, "--no-reload" })
        assert_eq(r.code, 0, "alias " .. alias .. " failed: " .. r.stderr)
        assert_contains(r.stdout, "Applied style '" .. canonical .. "'")
        assert_eq(read_file(sb:style_file_path()), canonical .. "\n")
      end
    end)
  end)

  test("bb.style.live_reload_no_reload_and_locked_palette_restore", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      local r_nr = sb:run("bin/kaze-style", { "swiss-grid", "--no-reload" })
      assert_eq(r_nr.code, 0)
      assert_eq(read_file(sb.root .. "/kshell.log"), nil, "--no-reload must not invoke kaze-shell msg")
      assert_contains(read_file(sb:config_toml_path()) or "", 'custom_palette = "Kaze-Swiss"')

      local r_live = sb:run("bin/kaze-style", { "ghost-zero" })
      assert_eq(r_live.code, 0)
      local klog = read_file(sb.root .. "/kshell.log") or ""
      assert_contains(klog, "msg config-reload\n")
      assert_contains(klog, "msg templates-apply\n")
      assert_contains(read_file(sb:config_toml_path()) or "", 'builtin = "Kanagawa"')
    end)
  end)

  test("bb.style.menu_dmenu_hub_and_themes_flows", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      assert_eq(sb:run("bin/kaze-style", { "omarchy-rail", "--no-reload" }).code, 0)

      local r_menu = sb:run("bin/kaze-style", { "--menu" }, {
        TEST_STYLE_CHOICE = "  swiss-grid       | [Angular & Minimal] | Warm paper light grid",
      })
      assert_eq(r_menu.code, 0, r_menu.stderr)
      assert_contains(read_file(sb.root .. "/dmenu.in") or "", "* omarchy-rail")
      assert_eq(read_file(sb:style_file_path()), "swiss-grid\n")

      local r_cancel = sb:run("bin/kaze-style", { "--menu" }, { TEST_STYLE_CHOICE = "" })
      assert_eq(r_cancel.code, 0)
      assert_eq(read_file(sb:style_file_path()), "swiss-grid\n")

      local r_hub = sb:run("bin/kaze-style", { "--hub-dmenu" }, {
        TEST_STYLE_CHOICE = "Toggle Dark/Light   | Current: light",
      })
      assert_eq(r_hub.code, 0, r_hub.stderr)
      assert_contains(read_file(sb.root .. "/kshell.log") or "", "msg theme-mode-toggle\n")

      assert_eq(sb:run("bin/kaze-style", { "--theme", "Kaze-Amber" }).code, 0)
      assert_contains(read_file(sb:config_toml_path()) or "", 'custom_palette = "Kaze-Amber"')
      local r_themes = sb:run("bin/kaze-style", { "--themes" })
      assert_eq(r_themes.code, 0)
      assert_contains(r_themes.stdout, "* Kaze-Amber")
      assert_contains(r_themes.stdout, "Kanagawa")
      assert_contains(r_themes.stdout, "wallpaper")
    end)
  end)

  test("bb.style.doctor_diff_zero_drift_and_drift_detection", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      local tpl = sb:template_path()

      local clean = sb:run("bin/kaze-doctor", { "--diff", "--template", tpl })
      assert_eq(clean.code, 0, clean.combined)
      assert_contains(clean.combined, "Status: up to date")

      for _, id in ipairs(PRESETS) do
        assert_eq(sb:run("bin/kaze-style", { id, "--no-reload" }).code, 0)
        local dr = sb:run("bin/kaze-doctor", { "--diff", "--template", tpl })
        assert_eq(dr.code, 0, id .. ": " .. dr.combined)
        assert_contains(dr.combined, "Status: up to date", "0 drift expected for " .. id)
      end

      assert_eq(sb:run("bin/kaze-style", { "dynamic-island", "--no-reload" }).code, 0)
      local cfg_txt = assert(read_file(sb:config_toml_path()))
      assert_contains(cfg_txt, "[widget.vm]")
      assert_contains(cfg_txt, 'left = "panel-toggle vm"')
      local broken = cfg_txt
        :gsub("%[widget%.mirror%][^\n]*\n.-\n\n", "")
      write_file(sb:config_toml_path(), broken)
      local drifted = sb:run("bin/kaze-doctor", { "--diff", "--template", tpl })
      assert_eq(drifted.code, 0, drifted.combined)
      assert_contains(drifted.combined, "widget.mirror")

      local stripped = cfg_txt
        :gsub("%[widget%.display%][^\n]*\n.-\n\n", "")
        :gsub("%[widget%.display%.actions%][^\n]*\n.-\n\n", "")
        :gsub("%[widget%.record%.actions%][^\n]*\n.-\n\n", "")
      write_file(sb:config_toml_path(), stripped)
      assert_eq(sb:run("bin/kaze-style", { "omarchy-rail", "--no-reload" }).code, 0)
      local restored = assert(read_file(sb:config_toml_path()))
      assert_contains(restored, "[widget.display]")
      assert_contains(restored, "[widget.display.actions]")
      assert_contains(restored, 'left = "exec kaze-display --menu"')
      assert_contains(restored, "[widget.record.actions]")
      assert_contains(restored, 'left = "exec kaze-record --bar"')
      assert_contains(restored, 'right = "exec kaze-record"')
    end)
  end)

  test("bb.style.json_and_next_prev_cycling", function()
    with_sandbox(abs_repo, function(sb)
      local json = require("kaze.json")
      sb:seed()

      assert_eq(sb:run("bin/kaze-style", { "omarchy-rail", "--no-reload" }).code, 0)
      local r_cur = sb:run("bin/kaze-style", { "--current", "--json" })
      assert_eq(r_cur.code, 0, r_cur.stderr)
      local ok_c, cur_obj = pcall(json.decode, r_cur.stdout)
      assert_true(ok_c and type(cur_obj) == "table", "--current --json must decode to object")
      assert_eq(cur_obj.style, "omarchy-rail")
      assert_true(type(cur_obj.theme) == "string" and cur_obj.theme ~= "", "theme field required")
      assert_true(type(cur_obj.theme_kind) == "string" and cur_obj.theme_kind ~= "", "theme_kind field required")
      assert_true(cur_obj.mode == "dark" or cur_obj.mode == "light", "mode field must be dark or light")

      local r_list = sb:run("bin/kaze-style", { "--list", "--json" })
      assert_eq(r_list.code, 0, r_list.stderr)
      local ok_l, list_arr = pcall(json.decode, r_list.stdout)
      assert_true(ok_l and type(list_arr) == "table" and #list_arr == #PRESETS, "--list --json must return all presets")
      local active_count = 0
      for _, p in ipairs(list_arr) do
        assert_true(type(p.id) == "string" and p.id ~= "", "preset id required")
        assert_true(type(p.group) == "string" and p.group ~= "", "preset group required")
        assert_true(type(p.summary) == "string" and p.summary ~= "", "preset summary required")
        assert_true(type(p.badge) == "string", "preset badge must be string")
        assert_true(type(p.active) == "boolean", "preset active must be boolean")
        if p.active then
          assert_eq(p.id, "omarchy-rail")
          active_count = active_count + 1
        end
      end
      assert_eq(active_count, 1, "exactly one preset must be active")

      local r_themes = sb:run("bin/kaze-style", { "--themes", "--json" })
      assert_eq(r_themes.code, 0, r_themes.stderr)
      local ok_t, themes_arr = pcall(json.decode, r_themes.stdout)
      assert_true(ok_t and type(themes_arr) == "table" and #themes_arr >= 5, "--themes --json must return themes")
      local active_themes = 0
      for _, th in ipairs(themes_arr) do
        assert_true(type(th.id) == "string" and th.id ~= "", "theme id required")
        assert_true(type(th.kind) == "string" and th.kind ~= "", "theme kind required")
        assert_true(type(th.detail) == "string", "theme detail required")
        assert_true(type(th.active) == "boolean", "theme active must be boolean")
        if th.active then
          active_themes = active_themes + 1
        end
      end
      assert_eq(active_themes, 1, "exactly one theme must be active")

      local first_id = list_arr[1].id
      local second_id = list_arr[2].id
      local last_id = list_arr[#list_arr].id

      assert_eq(sb:run("bin/kaze-style", { first_id, "--no-reload" }).code, 0)
      local r_next = sb:run("bin/kaze-style", { "--next", "--no-reload" })
      assert_eq(r_next.code, 0, r_next.stderr)
      assert_eq(sb:run("bin/kaze-style", { "--current" }).stdout, second_id .. "\n")

      local r_prev1 = sb:run("bin/kaze-style", { "--prev", "--no-reload" })
      assert_eq(r_prev1.code, 0, r_prev1.stderr)
      assert_eq(sb:run("bin/kaze-style", { "--current" }).stdout, first_id .. "\n")

      local r_prev_wrap = sb:run("bin/kaze-style", { "--prev", "--no-reload" })
      assert_eq(r_prev_wrap.code, 0, r_prev_wrap.stderr)
      assert_eq(sb:run("bin/kaze-style", { "--current" }).stdout, last_id .. "\n")

      local r_next_wrap = sb:run("bin/kaze-style", { "--next", "--no-reload" })
      assert_eq(r_next_wrap.code, 0, r_next_wrap.stderr)
      assert_eq(sb:run("bin/kaze-style", { "--current" }).stdout, first_id .. "\n")
      assert_eq(read_file(sb.root .. "/kshell.log"), nil, "--next/--prev --no-reload must not trigger kaze-shell reload")

      for _, bad in ipairs({
        { "--json" },
        { "--next", "--json" },
        { "--prev", "--json" },
        { "omarchy-rail", "--json" },
        { "--current", "--list" },
        { "--next", "--prev" },
        { "--list", "--themes" },
        { "--next", "swiss-grid" },
        { "--current", "--json", "--json" },
      }) do
        local r_bad = sb:run("bin/kaze-style", bad)
        assert_eq(r_bad.code, 2, "invalid args (" .. table.concat(bad, " ") .. ") must exit 2; stderr=" .. r_bad.stderr)
      end
    end)
  end)

  test("bb.style.preserves_shell_state_dark_mode_across_style_palette_and_tui_cancel", function()
    with_sandbox(abs_repo, function(sb)
      local json = require("kaze.json")
      local styles = require("kaze.styles")
      local tui = require("kaze.theme_hub_tui")
      sb:seed()

      local cfg_text = assert(read_file(sb:config_toml_path()))
      local light_cfg = cfg_text:gsub('mode%s*=%s*"dark"', 'mode = "light"')
      write_file(sb:config_toml_path(), light_cfg)

      local state_path = sb.state .. "/kaze-shell/settings.toml"
      write_file(state_path, table.concat({
        "[theme]",
        "mode = 'dark'",
        'shell_mode = "dark"',
        "pure_black_dark = true",
        "",
        "[theme.templates]",
        "enable_builtin_templates = true",
        "",
        "[dock]",
        "enabled = true",
        "",
      }, "\n"))

      local r_cur0 = sb:run("bin/kaze-style", { "--current", "--json" })
      assert_eq(r_cur0.code, 0, r_cur0.stderr)
      local cur0 = json.decode(r_cur0.stdout)
      assert_eq(cur0.mode, "dark", "current_theme must merge single-quoted settings.toml dark mode")

      assert_eq(sb:run("bin/kaze-style", { "omarchy-rail", "--no-reload" }).code, 0)
      local st_after_layout = read_file(state_path) or ""
      assert_contains(st_after_layout, "mode = 'dark'", "layout preset must preserve theme.mode in settings.toml")
      assert_contains(st_after_layout, 'shell_mode = "dark"', "layout preset must preserve theme.shell_mode")
      assert_contains(st_after_layout, "pure_black_dark = true", "layout preset must preserve pure_black_dark")
      assert_contains(st_after_layout, "[theme.templates]", "layout preset must preserve [theme.templates]")
      assert_true(not st_after_layout:find("%[dock%]"), "layout preset must still clean shadowed [dock]")
      local cur1 = json.decode(sb:run("bin/kaze-style", { "--current", "--json" }).stdout)
      assert_eq(cur1.mode, "dark")

      write_file(state_path, 'theme.mode = "dark"\ntheme.shell_mode = "dark"\ndock.enabled = true\n')
      local cur_dotted = json.decode(sb:run("bin/kaze-style", { "--current", "--json" }).stdout)
      assert_eq(cur_dotted.mode, "dark", "extract_theme must support root dotted theme.mode")
      assert_eq(sb:run("bin/kaze-style", { "dynamic-island", "--no-reload" }).code, 0)
      local st_dotted = read_file(state_path) or ""
      assert_contains(st_dotted, 'theme.mode = "dark"')
      assert_contains(st_dotted, 'theme.shell_mode = "dark"')
      assert_true(not st_dotted:find("dock%.enabled"), "layout preset must clean root dock.*")

      write_file(state_path, table.concat({
        "[theme]",
        'mode = "dark"',
        'shell_mode = "dark"',
        "pure_black_dark = true",
        "",
        "[theme.templates]",
        "enable_builtin_templates = true",
        "",
      }, "\n"))
      assert_eq(sb:run("bin/kaze-style", { "swiss-grid", "--no-reload" }).code, 0)
      local backup_raw = assert(read_file(sb.config .. "/kaze/saved-theme.json"))
      local backup_tbl = json.decode(backup_raw)
      assert_eq(backup_tbl.mode, "dark", "theme-locked preset backup must capture effective dark mode")
      local st_swiss = read_file(state_path) or ""
      assert_true(not ("\n" .. st_swiss):find('\n%s*mode%s*=%s*"dark"'), "theme-locked preset must prune shadowed mode")
      assert_contains(st_swiss, 'shell_mode = "dark"', "theme-locked preset must keep shell_mode")
      assert_contains(st_swiss, "[theme.templates]", "theme-locked preset must keep [theme.templates]")

      assert_eq(sb:run("bin/kaze-style", { "omarchy-rail", "--no-reload" }).code, 0)
      local cfg_restored = assert(read_file(sb:config_toml_path()))
      assert_contains(cfg_restored, 'mode = "dark"', "leaving theme-locked preset must restore dark mode")
      local cur_restored = json.decode(sb:run("bin/kaze-style", { "--current", "--json" }).stdout)
      assert_eq(cur_restored.mode, "dark")

      write_file(sb:config_toml_path(), light_cfg)
      write_file(state_path, table.concat({
        "[theme]",
        'mode = "dark"',
        'shell_mode = "dark"',
        "pure_black_dark = true",
        "",
        "[theme.templates]",
        "enable_builtin_templates = true",
        "",
      }, "\n"))
      assert_eq(sb:run("bin/kaze-style", { "--theme", "Kaze-Amber", "--no-reload" }).code, 0)
      local cfg_amber = assert(read_file(sb:config_toml_path()))
      assert_contains(cfg_amber, 'mode = "dark"', "apply_theme must preserve effective dark mode from settings.toml")
      assert_contains(cfg_amber, 'custom_palette = "Kaze-Amber"')
      local st_amber = read_file(state_path) or ""
      assert_true(not ("\n" .. st_amber):find('\n%s*mode%s*=%s*"dark"'), "apply_theme must prune owned theme.mode")
      assert_contains(st_amber, "pure_black_dark = true", "apply_theme must preserve pure_black_dark")
      assert_contains(st_amber, 'shell_mode = "dark"', "apply_theme must preserve shell_mode")
      assert_contains(st_amber, "[theme.templates]", "apply_theme must preserve [theme.templates]")

      write_file(sb:config_toml_path(), light_cfg)
      local orig_state = '[theme]\nmode = "dark"\nshell_mode = "dark"\n'
      write_file(state_path, orig_state)
      local tui_opts = {
        config_path = sb:config_toml_path(),
        state_file = sb:style_file_path(),
        theme_backup_path = sb.config .. "/kaze/saved-theme.json",
        hypr_style_path = sb:hypr_style_path(),
        gtk_style_path = sb:gtk_style_path(),
        shell_state_path = state_path,
        reload = false,
        validate = false,
      }
      local snap = tui.capture_snapshot(tui_opts)
      local res_preview, err_preview = styles.apply("swiss-grid", tui_opts)
      assert_true(res_preview ~= nil, tostring(err_preview))
      assert_true(not ("\n" .. (read_file(state_path) or "")):find('\n%s*mode%s*=%s*"dark"'))
      tui.restore_snapshot(snap, tui_opts)
      assert_eq(read_file(state_path), orig_state, "TUI Esc cancel must restore settings.toml dark mode")
      assert_eq(read_file(sb:config_toml_path()), light_cfg, "TUI Esc cancel must restore config.toml")

      local parsed_comments = styles.extract_theme(table.concat({
        "[theme]",
        'mode = "dark"#no-space-comment',
        "builtin = 'Nord'#single-quote-comment",
        'custom_palette = "Theme #1" # trailing comment',
        "pure_black_dark = true#bool-comment",
        "",
      }, "\n"))
      assert_eq(parsed_comments.mode, "dark", "extract_theme must strip unspaced # comments")
      assert_eq(parsed_comments.builtin, "Nord", "extract_theme must handle single-quoted string with # comment")
      assert_eq(parsed_comments.custom_palette, "Theme #1", "extract_theme must keep # inside quoted strings")
      assert_eq(parsed_comments.pure_black_dark, true, "extract_theme must parse bool before unspaced # comment")

      write_file(sb:config_toml_path(), light_cfg)
      write_file(state_path, table.concat({
        "[theme]",
        'mode = "dark"',
        'shell_mode = "dark"',
        "pure_black_dark = true",
        'note = """',
        'mode = "should-stay-inside-multiline"',
        '"""',
        "",
        "[theme.templates]",
        "enable_builtin_templates = true",
        "",
      }, "\n"))
      assert_eq(sb:run("bin/kaze-style", { "swiss-grid", "--no-reload" }).code, 0)
      local st_hop1 = read_file(state_path) or ""
      assert_contains(st_hop1, 'mode = "should-stay-inside-multiline"', "prune_theme_block must not prune inside multiline strings")
      assert_contains(st_hop1, 'shell_mode = "dark"')
      assert_contains(st_hop1, "[theme.templates]")
      assert_eq(sb:run("bin/kaze-style", { "tui-hacker", "--no-reload" }).code, 0)
      local backup_hop2 = json.decode(assert(read_file(sb.config .. "/kaze/saved-theme.json")))
      assert_eq(backup_hop2.mode, "dark", "multi-hop locked transition must preserve original pre-locked mode")
      assert_eq(backup_hop2.pure_black_dark, true, "multi-hop locked transition must preserve original pure_black_dark")
      assert_eq(sb:run("bin/kaze-style", { "omarchy-rail", "--no-reload" }).code, 0)
      local cfg_hop3 = assert(read_file(sb:config_toml_path()))
      assert_contains(cfg_hop3, 'mode = "dark"', "leaving multi-hop locked presets must restore original dark mode")
      assert_contains(cfg_hop3, "pure_black_dark = true", "leaving multi-hop locked presets must restore original pure_black_dark")
      local st_hop3 = read_file(state_path) or ""
      assert_contains(st_hop3, 'shell_mode = "dark"', "multi-hop transitions must preserve shell_mode")
      assert_contains(st_hop3, "[theme.templates]", "multi-hop transitions must preserve [theme.templates]")

      local custom_state_home = sb.root .. "/custom-shell-state"
      local custom_state_path = custom_state_home .. "/kaze-shell/settings.toml"
      mkdir_p(custom_state_home .. "/kaze-shell")
      write_file(sb:config_toml_path(), light_cfg)
      write_file(state_path, '[theme]\nmode = "light"\n')
      write_file(custom_state_path, '[theme]\nmode = "dark"\n')
      local r_custom_env = sb:run("bin/kaze-style", { "--current", "--json" }, {
        KAZE_SHELL_STATE_HOME = custom_state_home,
      })
      assert_eq(r_custom_env.code, 0, r_custom_env.stderr)
      local cur_custom_env = json.decode(r_custom_env.stdout)
      assert_eq(cur_custom_env.mode, "dark", "shell_state_file must honor KAZE_SHELL_STATE_HOME before XDG_STATE_HOME")
    end)
  end)

  test("bb.style.caelestia_screen_frame_vertical_osd_and_clean_switch_away", function()
    with_sandbox(abs_repo, function(sb)
      local styles = require("kaze.styles")
      sb:seed()

      local r_cael = sb:run("bin/kaze-style", { "caelestia", "--no-reload" })
      assert_eq(r_cael.code, 0, r_cael.stderr)
      local cael_cfg = assert(read_file(sb:config_toml_path()))
      assert_eq(styles.detect_style(cael_cfg), "caelestia")
      assert_contains(cael_cfg, "[shell.screen_corners]")
      assert_contains(cael_cfg, "frame_thickness = 10")
      assert_contains(cael_cfg, "surface_color = true")
      assert_contains(cael_cfg, "follow_bar_edge = true")
      assert_contains(cael_cfg, 'search_position = "bottom"')
      assert_contains(cael_cfg, 'launcher_position = "bottom_center"')
      assert_contains(cael_cfg, 'orientation = "vertical"')
      assert_contains(cael_cfg, 'position_vertical = "center_right"')
      assert_contains(cael_cfg, "occupied_bg = true")
      assert_contains(cael_cfg, 'display = "icon_and_text"')
      assert_contains(cael_cfg, "invert_rotation = true")
      assert_contains(cael_cfg, "[widget.caelestia_os]")
      assert_contains(cael_cfg, "[widget.caelestia_clock]")
      assert_contains(cael_cfg, "[widget.caelestia_power]")
      assert_contains(cael_cfg, 'members = [ "net", "bt", "vol", "bat", "theme", "notifications" ]')
      assert_contains(assert(read_file(sb:hypr_style_path())), "rounding = 16")
      assert_contains(assert(read_file(sb:hypr_style_path())), "gaps_out = 8")
      assert_contains(assert(read_file(sb:gtk_style_path())), "border-radius: 14px;")

      assert_eq(sb:run("bin/kaze-style", { "floating-rail", "--no-reload" }).code, 0)
      local fr_cfg = assert(read_file(sb:config_toml_path()))
      assert_eq(styles.detect_style(fr_cfg), "floating-rail")
      assert_true(not fr_cfg:find("invert_rotation"), "switching caelestia -> floating-rail must drop invert_rotation")
      assert_contains(fr_cfg, "active_pill_size = 1.6")

      assert_eq(sb:run("bin/kaze-style", { "caelestia", "--no-reload" }).code, 0)
      assert_eq(sb:run("bin/kaze-style", { "glass-studio", "--no-reload" }).code, 0)
      local gs_cfg = assert(read_file(sb:config_toml_path()))
      assert_eq(styles.detect_style(gs_cfg), "glass-studio")
      assert_true(not gs_cfg:find("invert_rotation"), "switching caelestia -> glass-studio must drop invert_rotation")
      assert_true(not gs_cfg:find('icon_color = "primary"'), "switching caelestia -> glass-studio must drop active_window icon_color")
      assert_contains(gs_cfg, "active_pill_size = 1.6")

      local state_path = sb.state .. "/kaze-shell/settings.toml"
      mkdir_p(sb.state .. "/kaze-shell")
      write_file(state_path, table.concat({
        "[shell]",
        "clipboard_enabled = false",
        "popup_borders = true",
        "corner_radius_scale = 0.5",
        "",
        "[shell.screen_corners]",
        "enabled = false",
        "frame_thickness = 0",
        "",
        "[shell.launcher]",
        'search_position = "top"',
        "",
        "[osd]",
        'orientation = "horizontal"',
        "",
        "[widget.ws]",
        "occupied_bg = false",
        "",
      }, "\n"))
      assert_eq(sb:run("bin/kaze-style", { "caelestia", "--no-reload" }).code, 0)
      local cleaned_state = read_file(state_path) or ""
      assert_contains(cleaned_state, "clipboard_enabled = false", "layout switch must preserve non-layout [shell] user settings")
      assert_true(not cleaned_state:find("popup_borders"), "layout switch must prune shadowed shell.popup_borders")
      assert_true(not cleaned_state:find("corner_radius_scale"), "layout switch must prune shadowed shell.corner_radius_scale")
      assert_true(not cleaned_state:find("%[shell%.screen_corners%]"), "layout switch must clean shadowed [shell.screen_corners]")
      assert_true(not cleaned_state:find("%[shell%.launcher%]"), "layout switch must clean shadowed [shell.launcher]")
      assert_true(not cleaned_state:find("%[osd%]"), "layout switch must clean shadowed [osd]")
      assert_true(not cleaned_state:find("%[widget%.ws%]"), "layout switch must clean shadowed [widget.ws]")

      assert_eq(sb:run("bin/kaze-style", { "omarchy-rail", "--no-reload" }).code, 0)
      local om_cfg = assert(read_file(sb:config_toml_path()))
      assert_eq(styles.detect_style(om_cfg), "omarchy-rail", "switching caelestia -> omarchy-rail must detect omarchy-rail")
      assert_true(not om_cfg:find("caelestia_clock"), "switching away must drop widget.caelestia_clock")
      assert_true(not om_cfg:find("caelestia_os"), "switching away must drop widget.caelestia_os")
      assert_true(not om_cfg:find("caelestia_power"), "switching away must drop widget.caelestia_power")
      assert_true(not om_cfg:find("occupied_bg"), "switching away must drop occupied_bg")
      assert_contains(om_cfg, "frame_thickness = 0")
      assert_contains(om_cfg, 'orientation = "horizontal"')
      assert_contains(om_cfg, 'search_position = "top"')
    end)
  end)
end

return register_tests
