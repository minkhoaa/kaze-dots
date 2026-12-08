return function(test, assert_eq, assert_true, assert_contains, repo_dir)
    local fs = require("kaze.fs")
    local json = require("kaze.json")
    local mirror = require("kaze.mirror")
    local tune = require("kaze.tune")
    local q = fs.shell_quote

    local GIB = 1024 * 1024 * 1024
    local MIB = 1024 * 1024

    local function make_tmp_dir()
        local d = string.format("/tmp/kaze-tune-test-%d-%d", os.time(), math.random(100000, 999999))
        fs.mkdir_p(d)
        return d
    end

    local function rm_rf(dir)
        os.execute("rm -rf -- " .. q(dir))
    end

    local function exec_rc(cmd)
        local ok, why, code = os.execute(cmd)
        return fs.exit_status(ok, why, code)
    end

    local function find_file(plan, rel)
        for _, f in ipairs(plan.files or {}) do
            if f.rel_path == rel then
                return f
            end
        end
        return nil
    end

    test("kaze.tune: dynamic BDP, RAM cap, RTT, and link scaling across 100M/1G/2.5G/10G and virtio", function()
        local p100 = tune.plan({
            mem_total_bytes = 8 * GIB,
            cpu_threads = 4,
            nics = { { name = "enp1s0", operstate = "up", speed_mbps = 100, is_default_route = true } },
            available_cc = { "cubic", "bbr" },
            disks = { { name = "nvme0n1", rotational = false, transport = "nvme", schedulers = { "none", "mq-deadline" } } },
        })
        assert_eq(p100.summary.effective_mbps, 100)
        assert_eq(p100.summary.link_source, "default_nic")
        assert_eq(p100.summary.rtt_ms, 80)
        assert_eq(p100.summary.congestion_control, "bbr")
        assert_eq(p100.summary.default_qdisc, "fq")
        assert_eq(p100.summary.rmem_max % 4096, 0)
        assert_eq(p100.summary.rmem_max, 4 * MIB)
        assert_eq(p100.summary.swappiness, 15)
        assert_eq(p100.summary.vfs_cache_pressure, 50)

        local p1g = tune.plan({
            mem_total_bytes = 16 * GIB,
            cpu_threads = 8,
            nics = { { name = "eth0", operstate = "up", speed_mbps = 1000, is_default_route = true } },
            available_cc = { "cubic", "bbr" },
        })
        local p2g5 = tune.plan({
            mem_total_bytes = 32 * GIB,
            cpu_threads = 12,
            nics = { { name = "eth0", operstate = "up", speed_mbps = 2500, is_default_route = true } },
            available_cc = { "cubic", "bbr" },
        })
        local p10g = tune.plan({
            mem_total_bytes = 64 * GIB,
            cpu_threads = 16,
            nics = { { name = "eth0", operstate = "up", speed_mbps = 10000, is_default_route = true } },
            available_cc = { "cubic", "bbr3" },
        })
        assert_true(p1g.summary.rmem_max > p100.summary.rmem_max, "1G scales above 100M")
        assert_true(p2g5.summary.rmem_max > p1g.summary.rmem_max, "2.5G scales above 1G")
        assert_true(p10g.summary.rmem_max > p2g5.summary.rmem_max, "10G scales above 2.5G")
        assert_true(p10g.summary.rmem_max <= 128 * MIB, "10G respects 128 MiB hard RAM ceiling")
        assert_eq(p10g.summary.congestion_control, "bbr3")

        local p_small_ram = tune.plan({
            mem_total_bytes = 2 * GIB,
            cpu_threads = 2,
            nics = { { name = "eth0", operstate = "up", speed_mbps = 10000, is_default_route = true } },
            available_cc = { "cubic" },
        })
        assert_true(p_small_ram.summary.rmem_max <= 22 * MIB, "2 GiB RAM clamps socket max near 1% RAM")
        assert_eq(p_small_ram.summary.vfs_cache_pressure, 100)
        assert_eq(p_small_ram.summary.default_qdisc, "fq_codel")
        assert_true(p_small_ram.sysctl["net.ipv4.tcp_congestion_control"] == nil, "no BBR keeps kernel default CC")

        local p_virt = tune.plan({
            mem_total_bytes = 6 * GIB,
            cpu_threads = 4,
            nics = { { name = "enp0s3", operstate = "up", speed_mbps = nil, is_default_route = true } },
            available_cc = { "cubic" },
            bbr_module_available = true,
        })
        assert_eq(p_virt.summary.link_source, "ram_fallback")
        assert_eq(p_virt.summary.effective_mbps, 750)
        assert_eq(p_virt.summary.congestion_control, "bbr")
        assert_true(p_virt.summary.load_tcp_bbr_module == true)
        assert_true(find_file(p_virt, tune.MODULES_REL) ~= nil, "emits modules-load tcp_bbr drop-in")
        assert_eq(find_file(p_virt, tune.MODULES_REL).content, "tcp_bbr\n")

        local p_loaded_mod = tune.plan({
            mem_total_bytes = 8 * GIB,
            cpu_threads = 4,
            nics = { { name = "eth0", operstate = "up", speed_mbps = 1000, is_default_route = true } },
            available_cc = { "cubic", "bbr" },
            bbr_is_module = true,
            bbr_module_available = true,
        })
        assert_true(p_loaded_mod.summary.load_tcp_bbr_module == true, "loaded tcp_bbr module keeps 90-kaze-tcp.conf")
        assert_true(find_file(p_loaded_mod, tune.MODULES_REL) ~= nil)

        local p_builtin = tune.plan({
            mem_total_bytes = 8 * GIB,
            cpu_threads = 4,
            nics = { { name = "eth0", operstate = "up", speed_mbps = 1000, is_default_route = true } },
            available_cc = { "cubic", "bbr" },
            bbr_is_module = false,
            bbr_module_available = false,
        })
        assert_true(p_builtin.summary.load_tcp_bbr_module == false, "builtin bbr omits 90-kaze-tcp.conf")
        assert_true(find_file(p_builtin, tune.MODULES_REL) == nil)

        local p_wl = tune.plan({
            mem_total_bytes = 16 * GIB,
            cpu_threads = 8,
            nics = { { name = "wlan0", operstate = "up", tx_bitrate_mbps = 600, is_wireless = true, is_default_route = true } },
            available_cc = { "bbr" },
            nm_active = true,
            has_nm_wifi_override = false,
        })
        assert_eq(p_wl.summary.rtt_ms, 100)
        assert_eq(p_wl.summary.rtt_source, "wireless_default")
        assert_true(find_file(p_wl, tune.NM_WIFI_REL) ~= nil, "emits NM wifi powersave drop-in")

        local p_ov = tune.plan({
            mem_total_bytes = 16 * GIB,
            cpu_threads = 8,
            nics = { { name = "wlan0", operstate = "up", tx_bitrate_mbps = 200, is_wireless = true, is_default_route = true } },
            available_cc = { "bbr" },
            nm_active = true,
            has_nm_wifi_override = false,
        }, { bandwidth_mbps = 2500, rtt_ms = 50, wifi_powersave = "keep" })
        assert_eq(p_ov.summary.effective_mbps, 2500)
        assert_eq(p_ov.summary.link_source, "override")
        assert_eq(p_ov.summary.rtt_ms, 50)
        assert_eq(p_ov.summary.rtt_source, "override")
        assert_true(find_file(p_ov, tune.NM_WIFI_REL) == nil, "wifi_powersave=keep suppresses NM drop-in")
    end)

    test("kaze.tune: CachyOS floors, zram/HDD VM sizing, udev schedulers, and security validators", function()
        local p_floor = tune.plan({
            mem_total_bytes = 16 * GIB,
            cpu_threads = 8,
            nics = { { name = "eth0", operstate = "up", speed_mbps = 100, is_default_route = true } },
            available_cc = { "bbr" },
            has_zram = true,
            has_vendor_io_rules = true,
            disks = { { name = "nvme0n1", rotational = false, transport = "nvme", schedulers = { "none", "mq-deadline" } } },
            existing_sysctl = {
                ["net.core.rmem_max"] = "33554432",
                ["net.core.wmem_max"] = "33554432",
                ["vm.swappiness"] = "150",
                ["fs.inotify.max_user_watches"] = "2097152",
            },
        })
        assert_eq(p_floor.summary.rmem_max, 33554432)
        assert_eq(p_floor.summary.wmem_max, 33554432)
        assert_eq(p_floor.summary.swappiness, 150)
        assert_eq(p_floor.summary.inotify_max_user_watches, 2097152)
        assert_true(find_file(p_floor, tune.UDEV_IO_REL) == nil, "vendor io rules suppress kaze udev drop-in")

        local p_hdd = tune.plan({
            mem_total_bytes = 32 * GIB,
            cpu_threads = 8,
            nics = { { name = "eth0", operstate = "up", speed_mbps = 1000, is_default_route = true } },
            available_cc = { "bbr" },
            has_zram = false,
            has_vendor_io_rules = false,
            disks = {
                { name = "sda", rotational = true, transport = "block", schedulers = { "bfq", "mq-deadline" } },
            },
        })
        assert_eq(p_hdd.summary.swappiness, 30)
        assert_eq(p_hdd.summary.dirty_bytes, 128 * MIB)
        local udev_f = find_file(p_hdd, tune.UDEV_IO_REL)
        assert_true(udev_f ~= nil, "emits udev I/O rules without vendor rules")
        assert_contains(udev_f.content, 'ATTR{queue/rotational}=="1", ATTR{queue/scheduler}="bfq"')

        local sysctl_f = find_file(p_hdd, tune.SYSCTL_REL)
        assert_true(tune.validate_sysctl_text(sysctl_f.content))
        assert_true(not tune.validate_sysctl_text("# comment\nnet.core.rmem_max = 16777216\n"))
        assert_true(not tune.validate_sysctl_text("net.core.rmem_max = 16777216; rm -rf /\n"))
        assert_true(not tune.validate_sysctl_text(""))

        assert_true(tune.is_allowed_tune_path("/etc/sysctl.d/90-kaze-tune.conf", nil))
        assert_true(tune.is_allowed_tune_path("/tmp/root/etc/sysctl.d/90-kaze-tune.conf", "/tmp/root"))
        assert_true(not tune.is_allowed_tune_path("/etc/passwd", nil))
        assert_true(not tune.is_allowed_tune_path("/tmp/root/../etc/sysctl.d/90-kaze-tune.conf", "/tmp/root"))
        assert_true(not tune.is_allowed_tune_path("/tmp/root//etc/sysctl.d/90-kaze-tune.conf", "/tmp/root"))
        assert_true(not tune.is_allowed_tune_path("etc/sysctl.d/90-kaze-tune.conf", nil))
    end)

    test("kaze.mirror: adaptive_probe_profile and select_pd_candidates scale dynamically", function()
        local def = mirror.adaptive_probe_profile({})
        assert_eq(def.single_cap_bytes, mirror.SINGLE_CAP_BYTES)
        assert_eq(def.multi_streams, 4)
        assert_eq(def.multi_cap_bytes, mirror.MULTI_CAP_BYTES)
        assert_eq(def.canonical_workload_mbit, mirror.CANONICAL_WORKLOAD_MBIT)

        local slow = mirror.adaptive_probe_profile({ link_mbps = 30, cpu_threads = 4 })
        local mid = mirror.adaptive_probe_profile({ link_mbps = 600, cpu_threads = 8 })
        local fast = mirror.adaptive_probe_profile({ link_mbps = 2500, cpu_threads = 12 })
        local tight = mirror.adaptive_probe_profile({ link_mbps = 2500, cpu_threads = 12, avail_kib = 150000 })

        assert_eq(slow.multi_streams, 4)
        assert_eq(mid.multi_streams, 6)
        assert_eq(fast.multi_streams, 8)
        assert_true(fast.single_cap_bytes > slow.single_cap_bytes)
        assert_true(fast.canonical_workload_mbit > slow.canonical_workload_mbit)
        assert_true(fast.bench_target_bytes > tight.bench_target_bytes, "tight disk caps bench batch")

        local pd_low = mirror.select_pd_candidates(30, 8, 5)
        assert_eq(table.concat(pd_low, ","), "2,4,5,6")
        local pd_mid = mirror.select_pd_candidates(200, 8, 5)
        assert_eq(table.concat(pd_mid, ","), "3,5,8,12")
        local pd_hi = mirror.select_pd_candidates(1200, 8, 5)
        assert_eq(table.concat(pd_hi, ","), "5,8,12,16,20")
        local pd_small_cpu = mirror.select_pd_candidates(1200, 2, 5)
        assert_eq(table.concat(pd_small_cpu, ","), "5,8")
    end)

    test("kaze-tune CLI: argument guards, JSON status/dry-run, test-root apply, symlink block, and rollback", function()
        local bin = repo_dir .. "/bin/kaze-tune"
        local help_out = assert(fs.capture(q(bin) .. " --help"))
        assert_contains(help_out, "Usage: kaze-tune")
        assert_eq(exec_rc(q(bin) .. " --bogus >/dev/null 2>&1"), 2)
        assert_eq(exec_rc(q(bin) .. " --bandwidth-mbps 0 >/dev/null 2>&1"), 2)
        assert_eq(exec_rc(q(bin) .. " --apply --rollback >/dev/null 2>&1"), 2)

        local tmp = make_tmp_dir()
        local ok_all, err_all = pcall(function()
            local st_json = assert(fs.capture(q(bin) .. " --status --json --test-root " .. q(tmp)))
            local st = json.decode(st_json)
            assert_eq(st.action, "status")
            assert_eq(st.applied, false)
            assert_true(not fs.file_exists(tmp .. tune.SYSCTL_REL), "status writes zero files")

            local dr_json = assert(fs.capture(q(bin) .. " --dry-run --json --bandwidth-mbps 2500 --rtt-ms 50 --test-root " .. q(tmp)))
            local dr = json.decode(dr_json)
            assert_eq(dr.plan.summary.effective_mbps, 2500)
            assert_eq(dr.plan.summary.rtt_ms, 50)
            assert_true(not fs.file_exists(tmp .. tune.SYSCTL_REL), "dry-run writes zero files")

            fs.mkdir_p(tmp .. "/etc/NetworkManager/conf.d")
            assert_eq(exec_rc(q(bin) .. " --apply --bandwidth-mbps 2500 --rtt-ms 50 --wifi-powersave off --test-root " .. q(tmp) .. " >/dev/null"), 0)
            assert_true(fs.file_exists(tmp .. tune.SYSCTL_REL), "writes 90-kaze-tune.conf")
            assert_true(fs.file_exists(tmp .. tune.NM_WIFI_REL), "writes 90-kaze-wifi.conf")
            assert_true(fs.file_exists(tmp .. tune.STATE_REL), "writes state.json")
            local applied_sysctl = assert(fs.read_file(tmp .. tune.SYSCTL_REL))
            assert_true(tune.validate_sysctl_text(applied_sysctl))

            assert_eq(exec_rc(q(bin) .. " --apply --bandwidth-mbps 2500 --rtt-ms 50 --wifi-powersave off --test-root " .. q(tmp) .. " >/dev/null"), 0)
            local applied_sysctl_2 = assert(fs.read_file(tmp .. tune.SYSCTL_REL))
            assert_eq(applied_sysctl_2, applied_sysctl, "consecutive --apply is idempotent")

            assert_eq(exec_rc(q(bin) .. " --apply --bandwidth-mbps 100 --wifi-powersave keep --test-root " .. q(tmp) .. " >/dev/null"), 0)
            assert_true(not fs.file_exists(tmp .. tune.NM_WIFI_REL), "re-apply removes unneeded wifi drop-in")
            local updated_state = json.decode(assert(fs.read_file(tmp .. tune.STATE_REL)))
            assert_eq(updated_state.summary.effective_mbps, 100)

            assert_eq(exec_rc(q(bin) .. " --rollback --test-root " .. q(tmp) .. " >/dev/null"), 0)
            assert_true(not fs.file_exists(tmp .. tune.SYSCTL_REL), "rollback removes sysctl drop-in")
            assert_true(not fs.file_exists(tmp .. tune.STATE_REL), "rollback removes state.json")

            fs.mkdir_p(tmp .. "/etc/sysctl.d")
            assert_eq(exec_rc("ln -s /tmp/nonexistent-target " .. q(tmp .. tune.SYSCTL_REL)), 0)
            assert_true(exec_rc(q(bin) .. " --apply --test-root " .. q(tmp) .. " >/dev/null 2>&1") ~= 0, "refuses symlink drop-in")
        end)
        rm_rf(tmp)
        if not ok_all then error(err_all, 0) end
    end)

    test("install.sh --tune & bootstrap.sh dynamic origin integrate and roll back cleanly", function()
        local tmp = make_tmp_dir()
        local ok_all, err_all = pcall(function()
            local install_sh = repo_dir .. "/scripts/install.sh"
            local bootstrap_sh = repo_dir .. "/scripts/bootstrap.sh"

            local dr_def = assert(fs.capture("KAZE_SHELL_SKIP_BUILD=1 " .. q(install_sh) .. " --dry-run"))
            assert_contains(dr_def, "Kaze tune: true")
            local dr_off = assert(fs.capture("KAZE_SHELL_SKIP_BUILD=1 " .. q(install_sh) .. " --no-tune --dry-run"))
            assert_contains(dr_off, "Kaze tune: false")
            local dr_mir = assert(fs.capture("KAZE_SHELL_SKIP_BUILD=1 " .. q(install_sh) .. " --optimize-mirrors --dry-run"))
            assert_contains(dr_mir, "Mirror optimize: kaze-mirror --fast --apply")

            local home = tmp .. "/home"
            local stub_bin = tmp .. "/bin"
            local sysroot = tmp .. "/sysroot"
            fs.mkdir_p(home)
            fs.mkdir_p(stub_bin)
            fs.mkdir_p(sysroot .. "/etc")
            fs.write_atomic(sysroot .. "/etc/arch-release", "Arch Linux\n")
            fs.write_atomic(stub_bin .. "/sudo", "#!/bin/sh\nif [ \"${1:-}\" = \"-v\" ] || [ \"${1:-}\" = \"-n\" ]; then exit 0; fi\nfor a in \"$@\"; do case \"$a\" in /etc/*|/usr/*|/var/*) exit 99 ;; esac; done\nexec \"$@\"\n")
            fs.write_atomic(stub_bin .. "/curl", "#!/bin/sh\nprintf '%s\\n' \"$*\" >> " .. q(tmp .. "/curl.log") .. "\nexit 6\n")
            fs.write_atomic(stub_bin .. "/pacman", "#!/bin/sh\nexit 0\n")
            assert_eq(exec_rc("chmod +x " .. q(stub_bin .. "/sudo") .. " " .. q(stub_bin .. "/curl") .. " " .. q(stub_bin .. "/pacman")), 0)

            local env_str = string.format(
                "env HOME=%s XDG_CONFIG_HOME=%s XDG_DATA_HOME=%s XDG_STATE_HOME=%s XDG_CACHE_HOME=%s XDG_RUNTIME_DIR=%s KAZE_ARCH_RELEASE_FILE=%s KAZE_TUNE_ROOT=%s KAZE_SHELL_SKIP_BUILD=1 PATH=%s:$PATH",
                q(home),
                q(home .. "/.config"),
                q(home .. "/.local/share"),
                q(home .. "/.local/state"),
                q(home .. "/.cache"),
                q(tmp .. "/rt"),
                q(sysroot .. "/etc/arch-release"),
                q(sysroot),
                q(stub_bin)
            )
            local rc_ins = exec_rc(env_str .. " " .. q(install_sh) .. " --skip-packages --tune --dm none --aur none --no-zsh --yes >/dev/null 2>&1")
            assert_eq(rc_ins, 0, "install.sh --skip-packages --tune succeeded")
            assert_true(fs.file_exists(sysroot .. tune.SYSCTL_REL), "installer applied 90-kaze-tune.conf under test root")
            local last_bak = assert(fs.read_file(home .. "/.config/kaze/last-backup")):gsub("%s+$", "")
            local sys_env = assert(fs.read_file(last_bak .. "/system-changes.env"))
            assert_contains(sys_env, "TUNE_APPLIED=true")

            local rc_rb = exec_rc(env_str .. " " .. q(last_bak .. "/rollback.sh") .. " --yes --system >/dev/null 2>&1")
            assert_eq(rc_rb, 0, "rollback.sh --yes --system succeeded")
            assert_true(not fs.file_exists(sysroot .. tune.SYSCTL_REL), "rollback --system removed 90-kaze-tune.conf")
            assert_true(not fs.file_exists(sysroot .. tune.STATE_REL), "rollback --system removed kaze-tune state.json")

            local rc_bs = exec_rc(
                "env KAZE_ARCH_RELEASE_FILE=" .. q(sysroot .. "/etc/arch-release")
                    .. " KAZE_SKIP_NET_CHECK=0 PATH=" .. q(stub_bin) .. ":$PATH "
                    .. q(bootstrap_sh) .. " --dir " .. q(tmp .. "/bs-dst")
                    .. " --repo https://mirror.example.org/team/kaze-dots.git >/dev/null 2>&1"
            )
            assert_true(rc_bs ~= 0, "bootstrap fails when custom origin curl fails")
            local curl_log = assert(fs.read_file(tmp .. "/curl.log"))
            assert_contains(curl_log, "https://mirror.example.org", "bootstrap probes custom repo origin")
            assert_true(not curl_log:find("github.com", 1, true), "bootstrap must not hardcode github.com")
        end)
        rm_rf(tmp)
        if not ok_all then error(err_all, 0) end
    end)
end
