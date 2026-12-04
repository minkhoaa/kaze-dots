-- Black-box behavioral test suite for:
--   bin/kaze-style (4 kaze-shell presets, legacy aliases, --menu, --hub, --theme, --no-reload)
--   bin/kaze-doctor --diff (against config/kaze-shell/config.toml & --offline drift warnings)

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

local PRESETS = { "island", "zentui", "swiss", "ghost" }

local ALIASES = {
  ["dynamic-island"] = "island",
  ["hardware-notch"] = "island",
  ["glass-studio"] = "island",
  ["concave-notch"] = "island",
  glass = "island",
  macos = "island",
  omarchy = "zentui",
  ["omarchy-rail"] = "zentui",
  rail = "zentui",
  brutalist = "zentui",
  ["tui-hacker"] = "zentui",
  tui = "zentui",
  hacker = "zentui",
  ["floating-rail"] = "zentui",
  ["swiss-grid"] = "swiss",
  notion = "swiss",
  ["corner-hud"] = "swiss",
  ["floating-islands"] = "swiss",
  ["retro-90s"] = "swiss",
  retro = "swiss",
  win95 = "swiss",
  pixel = "swiss",
  ["cinema-frame"] = "swiss",
  cinema = "swiss",
  ["ghost-zero"] = "ghost",
  ["zero-bar"] = "ghost",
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
    sb.config .. "/kaze-shell",
    sb.config .. "/foot",
    sb.config .. "/kaze",
    sb.data,
    sb.cache,
    sb.state .. "/kaze",
    sb.runtime,
    sb.bin,
  }) do
    mkdir_p(d)
  end

  for _, host_cmd in ipairs({
    "lua", "luac", "env", "sh", "bash", "cat", "cp", "mv", "rm", "mkdir",
    "chmod", "ln", "readlink", "basename", "dirname", "grep", "sed", "tr",
    "id", "ps", "test", "sleep", "head", "wc",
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
]=], sh_quote(sb.root .. "/dmenu.in"), sh_quote(sb.root .. "/kshell.log")))

  function sb:config_toml_path()
    return self.config .. "/kaze-shell/config.toml"
  end

  function sb:layout_state_path()
    return self.state .. "/kaze/layout-state.toml"
  end

  function sb:template_path()
    return self.repo .. "/config/kaze-shell/config.toml"
  end

  function sb:seed()
    local tpl = assert(read_file(self:template_path()))
    write_file(self:config_toml_path(), tpl)
    write_file(self.config .. "/foot/foot.ini", "[main]\n")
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
        { "zentui", "swiss" },
        { "not-a-style" },
        { "island", "--bogus" },
        { "../zentui" },
      }) do
        local res = sb:run("bin/kaze-style", argv)
        assert_eq(res.code, 2, "invalid args (" .. table.concat(argv, " ") .. ") must exit 2")
      end
      assert_eq(read_file(sb:layout_state_path()), nil, "invalid args must not write layout-state.toml")
    end)
  end)

  test("bb.style.current_and_list_contract", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      local cur0 = sb:run("bin/kaze-style", { "--current" })
      assert_eq(cur0.code, 0)
      assert_eq(cur0.stdout, "island\n", "--current reads [layout] preset from config.toml when state absent")

      for _, active in ipairs(PRESETS) do
        assert_eq(sb:run("bin/kaze-style", { active, "--no-reload" }).code, 0)
        assert_eq(sb:run("bin/kaze-style", { "--current" }).stdout, active .. "\n")

        local list = sb:run("bin/kaze-style", { "--list" })
        assert_eq(list.code, 0)
        local lines = split_lines(list.stdout)
        local active_n, inactive_n = 0, 0
        for _, id in ipairs(PRESETS) do
          for _, ln in ipairs(lines) do
            if ln:match("^%* " .. id .. "%f[%W]") then
              assert_eq(id, active)
              active_n = active_n + 1
            elseif ln:match("^  " .. id .. "%f[%W]") then
              assert_true(id ~= active)
              inactive_n = inactive_n + 1
            end
          end
        end
        assert_eq(active_n, 1)
        assert_eq(inactive_n, 3)
      end
    end)
  end)

  test("bb.style.all_presets_and_aliases_resolution", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      for _, id in ipairs(PRESETS) do
        local r = sb:run("bin/kaze-style", { id })
        assert_eq(r.code, 0, id .. " failed: " .. r.stderr)
        assert_contains(r.stdout, "Applied layout '" .. id .. "'")
        assert_contains(read_file(sb:layout_state_path()) or "", 'preset = "' .. id .. '"\n')
      end

      for alias, canonical in pairs(ALIASES) do
        local r = sb:run("bin/kaze-style", { alias, "--no-reload" })
        assert_eq(r.code, 0, "alias " .. alias .. " failed: " .. r.stderr)
        assert_contains(r.stdout, "Applied layout '" .. canonical .. "'")
        assert_contains(read_file(sb:layout_state_path()) or "", 'preset = "' .. canonical .. '"\n')
      end
    end)
  end)

  test("bb.style.live_reload_and_no_reload", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      local r_nr = sb:run("bin/kaze-style", { "swiss", "--no-reload" })
      assert_eq(r_nr.code, 0)
      assert_eq(read_file(sb.root .. "/kshell.log"), nil, "--no-reload must not invoke kaze-shell msg")

      local r_live = sb:run("bin/kaze-style", { "ghost" })
      assert_eq(r_live.code, 0)
      assert_contains(read_file(sb.root .. "/kshell.log") or "", "msg layout-set ghost\n")
    end)
  end)

  test("bb.style.menu_dmenu_and_hub_flows", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      assert_eq(sb:run("bin/kaze-style", { "zentui", "--no-reload" }).code, 0)

      local r_menu = sb:run("bin/kaze-style", { "--menu" }, {
        TEST_STYLE_CHOICE = "  swiss     | 30px paper-light text strip, 1px borders",
      })
      assert_eq(r_menu.code, 0, r_menu.stderr)
      assert_contains(read_file(sb.root .. "/dmenu.in") or "", "* zentui")
      assert_contains(read_file(sb:layout_state_path()) or "", 'preset = "swiss"\n')

      local r_cancel = sb:run("bin/kaze-style", { "--menu" }, { TEST_STYLE_CHOICE = "" })
      assert_eq(r_cancel.code, 0)
      assert_contains(read_file(sb:layout_state_path()) or "", 'preset = "swiss"\n')

      assert_eq(sb:run("bin/kaze-style", { "--hub" }).code, 0)
      assert_eq(sb:run("bin/kaze-style", { "--theme", "Kaze-Amber" }).code, 0)
      assert_eq(sb:run("bin/kaze-style", { "--themes" }).code, 0)
      local klog = read_file(sb.root .. "/kshell.log") or ""
      assert_contains(klog, "msg settings-open appearance\n")
      assert_contains(klog, "msg theme-set Kaze-Amber\n")
      assert_contains(klog, "msg theme-list\n")
    end)
  end)

  test("bb.style.doctor_diff_zero_drift_and_drift_detection", function()
    with_sandbox(abs_repo, function(sb)
      sb:seed()
      local tpl = sb:template_path()

      local clean = sb:run("bin/kaze-doctor", { "--diff", "--template", tpl })
      assert_eq(clean.code, 0, clean.combined)
      assert_contains(clean.combined, "Status: up to date")

      local edited = assert(read_file(sb:config_toml_path()))
        :gsub('mode = "dark"', 'mode = "light"')
        :gsub('builtin = "Kanagawa"', 'builtin = "Kaze-Swiss"')
      write_file(sb:config_toml_path(), edited)
      local edited_res = sb:run("bin/kaze-doctor", { "--diff", "--template", tpl })
      assert_eq(edited_res.code, 0, edited_res.combined)
      assert_contains(edited_res.combined, "Status: up to date")

      local drifted = assert(read_file(tpl))
        :gsub('\nmargin_edge = [^\n]+', '', 1)
        :gsub('"hyprland", "foot", "gtk3", "gtk4", "btop"', '"hyprland", "foot", "gtk3", "btop"')
        :gsub('%[dock%].-%[desktop_widgets%]', '[desktop_widgets]')
      write_file(sb:config_toml_path(), drifted)

      local d_res = sb:run("bin/kaze-doctor", { "--diff", "--template", tpl })
      assert_eq(d_res.code, 0, d_res.combined)
      assert_contains(d_res.combined, "Status: drift detected (1 missing section(s), 1 missing key(s), 1 missing list item(s)).")
      assert_contains(d_res.combined, "[dock]")
      assert_contains(d_res.combined, '[theme.templates] builtin_ids: missing "gtk4"')

      local off = sb:run("bin/kaze-doctor", { "--offline" })
      assert_eq(off.code, 0, off.combined)
      assert_contains(off.combined, "[WARN] kaze-shell: config.toml drift vs repo template")
      assert_contains(off.combined, "kaze-doctor --diff")

      assert_eq(sb:run("bin/kaze-doctor", { "--diff", "--template" }).code, 2)
      os.remove(sb:config_toml_path())
      assert_eq(sb:run("bin/kaze-doctor", { "--diff", "--template", tpl }).code, 1)
    end)
  end)
end

return register_tests
