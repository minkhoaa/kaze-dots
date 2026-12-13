local M = {}

M.SYSCTL_REL = "/etc/sysctl.d/90-kaze-tune.conf"
M.MODULES_REL = "/etc/modules-load.d/90-kaze-tcp.conf"
M.NM_WIFI_REL = "/etc/NetworkManager/conf.d/90-kaze-wifi.conf"
M.UDEV_IO_REL = "/etc/udev/rules.d/90-kaze-io.rules"
M.STATE_REL = "/var/lib/kaze-tune/state.json"

M.MANAGED_FILES = {
    M.SYSCTL_REL,
    M.MODULES_REL,
    M.NM_WIFI_REL,
    M.UDEV_IO_REL,
}

local KIB = 1024
local MIB = 1024 * 1024
local GIB = 1024 * 1024 * 1024

local function is_finite(n)
    return type(n) == "number" and n == n and n > -math.huge and n < math.huge
end

local function clamp(v, lo, hi)
    if v < lo then return lo end
    if v > hi then return hi end
    return v
end

local function align4k(v)
    return math.floor((v + 4095) / 4096) * 4096
end

local function to_set(list_or_map)
    local out = {}
    if type(list_or_map) ~= "table" then
        return out
    end
    for k, v in pairs(list_or_map) do
        if type(k) == "number" and type(v) == "string" then
            out[v] = true
        elseif type(k) == "string" and v then
            out[k] = true
        end
    end
    return out
end

local function parse_existing_num(existing, key)
    if type(existing) ~= "table" then return nil end
    local raw = existing[key]
    if type(raw) == "number" then
        if not is_finite(raw) or raw < 0 or raw > 1099511627776 then
            return nil
        end
        return math.floor(raw)
    end
    if type(raw) == "string" then
        local n = raw:match("^%s*(%d+)%s*$")
        local num = n and tonumber(n) or nil
        if not is_finite(num) or num < 0 or num > 1099511627776 then
            return nil
        end
        return math.floor(num)
    end
    return nil
end

local function parse_existing_triplet(existing, key)
    if type(existing) ~= "table" then return nil, nil, nil end
    local raw = existing[key]
    if type(raw) ~= "string" then return nil, nil, nil end
    local a, b, c = raw:match("^%s*(%d+)%s+(%d+)%s+(%d+)%s*$")
    if not a then return nil, nil, nil end
    local na, nb, nc = tonumber(a), tonumber(b), tonumber(c)
    if not (is_finite(na) and is_finite(nb) and is_finite(nc)) then
        return nil, nil, nil
    end
    if na > 1099511627776 or nb > 1099511627776 or nc > 1099511627776 then
        return nil, nil, nil
    end
    return math.floor(na), math.floor(nb), math.floor(nc)
end

local function normalize_root_prefix(root_prefix)
    if root_prefix == nil or root_prefix == "" or root_prefix == "/" then
        return ""
    end
    if type(root_prefix) ~= "string" then
        return nil
    end
    if root_prefix:sub(1, 1) ~= "/" or root_prefix:find("[%z\r\n]") then
        return nil
    end
    if root_prefix:find("/%.%./") or root_prefix:match("/%.%.$") or root_prefix:find("%.%.%.") then
        return nil
    end
    return root_prefix:gsub("/+$", "")
end

function M.is_allowed_tune_path(path, root_prefix)
    if type(path) ~= "string" or path == "" then
        return false
    end
    if path:sub(1, 1) ~= "/" or path:find("[%z\r\n]") or path:find("//", 1, true) then
        return false
    end
    if path:find("/%.%./") or path:match("/%.%.$") or path:find("/%./") or path:match("/%.$") then
        return false
    end
    local prefix = normalize_root_prefix(root_prefix)
    if prefix == nil then
        return false
    end
    local allowed = {
        prefix .. M.SYSCTL_REL,
        prefix .. M.MODULES_REL,
        prefix .. M.NM_WIFI_REL,
        prefix .. M.UDEV_IO_REL,
        prefix .. M.STATE_REL,
    }
    for i = 1, #allowed do
        if path == allowed[i] then
            return true
        end
    end
    return false
end

M.ALLOWED_SYSCTL_KEYS = {
    ["net.core.default_qdisc"] = "qdisc",
    ["net.ipv4.tcp_congestion_control"] = "cc",
    ["net.core.rmem_max"] = "uint",
    ["net.core.wmem_max"] = "uint",
    ["net.core.optmem_max"] = "uint",
    ["net.core.netdev_max_backlog"] = "uint",
    ["net.core.somaxconn"] = "uint",
    ["net.ipv4.tcp_rmem"] = "triplet",
    ["net.ipv4.tcp_wmem"] = "triplet",
    ["net.ipv4.tcp_mtu_probing"] = "enum012",
    ["net.ipv4.tcp_fastopen"] = "enum0123",
    ["net.ipv4.tcp_slow_start_after_idle"] = "enum01",
    ["net.ipv4.tcp_window_scaling"] = "enum01",
    ["net.ipv4.tcp_timestamps"] = "enum01",
    ["net.ipv4.tcp_sack"] = "enum01",
    ["vm.swappiness"] = "uint",
    ["vm.dirty_bytes"] = "uint",
    ["vm.dirty_background_bytes"] = "uint",
    ["vm.vfs_cache_pressure"] = "uint",
    ["fs.inotify.max_user_watches"] = "uint",
    ["fs.inotify.max_user_instances"] = "uint",
}

function M.validate_sysctl_text(text)
    if type(text) ~= "string" or text == "" then
        return false, "empty sysctl content"
    end
    if text:find("[%z\r]") then
        return false, "control characters not allowed"
    end
    local count = 0
    local seen = {}
    for line in text:gmatch("[^\n]+") do
        local key, val = line:match("^([a-z][a-z0-9_.-]*) = ([0-9a-zA-Z_ -]+)$")
        if not key or not val then
            return false, "invalid sysctl line: " .. line
        end
        if val:match("^%s*$") then
            return false, "empty sysctl value for " .. key
        end
        local kind = M.ALLOWED_SYSCTL_KEYS[key]
        if not kind then
            return false, "sysctl key outside allowlist: " .. key
        end
        if seen[key] then
            return false, "duplicate sysctl key: " .. key
        end
        seen[key] = true
        if kind == "qdisc" then
            if val ~= "fq" and val ~= "fq_codel" then
                return false, "invalid qdisc value: " .. val
            end
        elseif kind == "cc" then
            if not val:match("^[a-z][a-z0-9_]*$") or #val > 24 then
                return false, "invalid congestion control value: " .. val
            end
        elseif kind == "uint" then
            if not val:match("^%d+$") then
                return false, "invalid integer value for " .. key
            end
        elseif kind == "triplet" then
            if not val:match("^%d+ %d+ %d+$") then
                return false, "invalid triplet value for " .. key
            end
        elseif kind == "enum01" then
            if val ~= "0" and val ~= "1" then
                return false, "invalid boolean sysctl value for " .. key
            end
        elseif kind == "enum012" then
            if val ~= "0" and val ~= "1" and val ~= "2" then
                return false, "invalid enum sysctl value for " .. key
            end
        elseif kind == "enum0123" then
            if val ~= "0" and val ~= "1" and val ~= "2" and val ~= "3" then
                return false, "invalid fastopen value for " .. key
            end
        end
        count = count + 1
    end
    if count == 0 then
        return false, "no sysctl entries"
    end
    return true
end

local function valid_speed_mbps(v)
    local n = tonumber(v)
    if is_finite(n) and n >= 1 and n <= 100000 then
        return n
    end
    return nil
end

local function nic_oper_rank(oper)
    local st = tostring(oper or ""):lower()
    if st == "up" then return 2 end
    if st == "unknown" then return 1 end
    return 0
end

local function pick_link_speed(nics, mem_gib, override_mbps)
    local any_wireless = false
    local best_def = nil
    local best_up = nil

    for _, nic in ipairs(nics or {}) do
        if type(nic) == "table" then
            local is_wl = nic.is_wireless == true
            if is_wl then
                any_wireless = true
            end
            local spd = valid_speed_mbps(nic.speed_mbps) or valid_speed_mbps(nic.tx_bitrate_mbps)
            local oper_rank = nic_oper_rank(nic.operstate)
            local metric = tonumber(nic.route_metric)
            if not is_finite(metric) or metric < 0 then
                metric = 1e9
            end
            local has_dev = nic.has_device ~= false
            if nic.is_default_route == true then
                local better = false
                if not best_def then
                    better = true
                elseif (oper_rank > 0) ~= (best_def.oper_rank > 0) then
                    better = oper_rank > 0
                elseif (spd ~= nil) ~= (best_def.spd ~= nil) and oper_rank == best_def.oper_rank and metric == best_def.metric then
                    better = spd ~= nil
                elseif metric ~= best_def.metric then
                    better = metric < best_def.metric
                elseif has_dev ~= best_def.has_dev then
                    better = has_dev
                elseif (spd or 0) ~= (best_def.spd or 0) then
                    better = (spd or 0) > (best_def.spd or 0)
                end
                if better then
                    best_def = {
                        name = type(nic.name) == "string" and nic.name or nil,
                        spd = spd,
                        is_wl = is_wl,
                        oper_rank = oper_rank,
                        metric = metric,
                        has_dev = has_dev,
                    }
                end
            end
            if oper_rank > 0 and spd then
                if not best_up or spd > best_up.spd then
                    best_up = {
                        name = type(nic.name) == "string" and nic.name or nil,
                        spd = spd,
                        is_wl = is_wl,
                    }
                end
            end
        end
    end

    local default_wireless = best_def ~= nil and best_def.is_wl == true
    local detected_mbps
    local detected_source
    local primary_iface = nil

    if best_def and best_def.spd then
        detected_mbps = best_def.spd
        detected_source = "default_nic"
        primary_iface = best_def.name
    elseif best_up and best_up.spd then
        detected_mbps = best_up.spd
        detected_source = "up_nic"
        primary_iface = (best_def and best_def.name) or best_up.name
    else
        detected_mbps = clamp(math.floor(mem_gib * 125), 100, 1000)
        detected_source = "ram_fallback"
        primary_iface = best_def and best_def.name or nil
    end

    local ov = tonumber(override_mbps)
    if is_finite(ov) and ov > 0 then
        return clamp(ov, 1, 100000), "override", default_wireless, any_wireless, primary_iface, detected_mbps
    end
    return detected_mbps, detected_source, default_wireless, any_wireless, primary_iface, detected_mbps
end

local function pick_scheduler(sched_set, preferred)
    for i = 1, #preferred do
        if sched_set[preferred[i]] then
            return preferred[i]
        end
    end
    return nil
end

local function build_udev_io_rules(disks)
    local nvme_sched = nil
    local ssd_sched = nil
    local mmc_sched = nil
    local hdd_sched = nil

    for _, d in ipairs(disks or {}) do
        if type(d) == "table" then
            local sset = to_set(d.schedulers)
            local rot = (d.rotational == true) or (tonumber(d.rotational) == 1)
            local name = tostring(d.name or "")
            local transport = tostring(d.transport or "")
            if not rot and (transport == "nvme" or name:match("^nvme")) then
                if not nvme_sched then
                    nvme_sched = pick_scheduler(sset, { "none" })
                end
            elseif not rot and (transport == "mmc" or name:match("^mmcblk")) then
                if not mmc_sched then
                    mmc_sched = pick_scheduler(sset, { "kyber", "mq-deadline", "none" })
                end
            elseif not rot then
                if not ssd_sched then
                    ssd_sched = pick_scheduler(sset, { "kyber", "mq-deadline", "none" })
                end
            else
                if not hdd_sched then
                    hdd_sched = pick_scheduler(sset, { "bfq", "mq-deadline" })
                end
            end
        end
    end

    local lines = {}
    if nvme_sched then
        lines[#lines + 1] = 'ACTION=="add|change", KERNEL=="nvme[0-9]*n[0-9]*", ATTR{queue/rotational}=="0", ATTR{queue/scheduler}="' .. nvme_sched .. '"'
    end
    if ssd_sched then
        lines[#lines + 1] = 'ACTION=="add|change", KERNEL=="sd[a-z]*|vd[a-z]*", ATTR{queue/rotational}=="0", ATTR{queue/scheduler}="' .. ssd_sched .. '"'
    end
    if mmc_sched then
        lines[#lines + 1] = 'ACTION=="add|change", KERNEL=="mmcblk[0-9]*", ATTR{queue/rotational}=="0", ATTR{queue/scheduler}="' .. mmc_sched .. '"'
    end
    if hdd_sched then
        lines[#lines + 1] = 'ACTION=="add|change", KERNEL=="sd[a-z]*|vd[a-z]*", ATTR{queue/rotational}=="1", ATTR{queue/scheduler}="' .. hdd_sched .. '"'
    end
    if #lines == 0 then
        return nil
    end
    return table.concat(lines, "\n") .. "\n"
end

function M.plan(snapshot, opts)
    snapshot = type(snapshot) == "table" and snapshot or {}
    opts = type(opts) == "table" and opts or {}

    local mem_total_bytes = tonumber(snapshot.mem_total_bytes)
    if not is_finite(mem_total_bytes) or mem_total_bytes <= 0 or mem_total_bytes > 65536 * GIB then
        mem_total_bytes = 4 * GIB
    else
        mem_total_bytes = math.floor(mem_total_bytes)
    end
    local mem_gib = mem_total_bytes / GIB

    local cpu_threads = tonumber(snapshot.cpu_threads)
    if not is_finite(cpu_threads) or cpu_threads < 1 or cpu_threads > 65536 then
        cpu_threads = 2
    else
        cpu_threads = math.floor(cpu_threads)
    end

    local existing = type(snapshot.existing_sysctl) == "table" and snapshot.existing_sysctl or {}
    local eff_mbps, link_source, default_wireless, any_wireless, primary_iface, detected_mbps = pick_link_speed(
        snapshot.nics,
        mem_gib,
        opts.bandwidth_mbps
    )

    local rtt_override = tonumber(opts.rtt_ms)
    local rtt_ms
    local rtt_source
    if is_finite(rtt_override) and rtt_override > 0 then
        rtt_ms = clamp(rtt_override, 1, 2000)
        rtt_source = "override"
    elseif default_wireless then
        rtt_ms = 100
        rtt_source = "wireless_default"
    else
        rtt_ms = 80
        rtt_source = "wired_default"
    end

    local bdp_bytes = math.floor((eff_mbps * 1000000 / 8.0) * (rtt_ms / 1000.0))
    local ram_cap = align4k(clamp(math.floor(mem_total_bytes * 0.01), 4 * MIB, 128 * MIB))
    local target_max = align4k(clamp(4 * bdp_bytes, 4 * MIB, ram_cap))

    local ex_rmem_max = parse_existing_num(existing, "net.core.rmem_max") or 0
    local ex_wmem_max = parse_existing_num(existing, "net.core.wmem_max") or 0
    local _, ex_tcp_r_def, ex_tcp_r_max = parse_existing_triplet(existing, "net.ipv4.tcp_rmem")
    local _, ex_tcp_w_def, ex_tcp_w_max = parse_existing_triplet(existing, "net.ipv4.tcp_wmem")

    local rmem_max = align4k(math.max(target_max, ex_rmem_max, ex_tcp_r_max or 0))
    local wmem_max = align4k(math.max(target_max, ex_wmem_max, ex_tcp_w_max or 0))

    local def_r = align4k(clamp(math.floor(bdp_bytes * 0.25), 128 * KIB, 1 * MIB))
    local def_w = align4k(clamp(math.floor(bdp_bytes * 0.125), 64 * KIB, 512 * KIB))
    def_r = math.min(rmem_max, align4k(math.max(def_r, ex_tcp_r_def or 0)))
    def_w = math.min(wmem_max, align4k(math.max(def_w, ex_tcp_w_def or 0)))

    local optmem_max = align4k(math.max(
        parse_existing_num(existing, "net.core.optmem_max") or 0,
        clamp(math.floor(rmem_max / 64), 64 * KIB, 2 * MIB)
    ))
    local netdev_max_backlog = math.max(
        parse_existing_num(existing, "net.core.netdev_max_backlog") or 0,
        clamp(math.floor(eff_mbps * 4 + cpu_threads * 256), 2048, 65536)
    )
    local somaxconn = math.max(
        parse_existing_num(existing, "net.core.somaxconn") or 0,
        clamp(cpu_threads * 512, 4096, 65535)
    )

    local cc_set = to_set(snapshot.available_cc)
    local bbr_mod = (snapshot.bbr_is_module == true) or (snapshot.bbr_module_available == true)
    local chosen_cc = nil
    local load_tcp_bbr_module = false
    if cc_set["bbr3"] then
        chosen_cc = "bbr3"
    elseif cc_set["bbr"] or bbr_mod then
        chosen_cc = "bbr"
        load_tcp_bbr_module = (snapshot.bbr_is_module == true) or (not cc_set["bbr"] and snapshot.bbr_module_available == true)
    end
    local default_qdisc = (chosen_cc == "bbr3" or chosen_cc == "bbr") and "fq" or "fq_codel"

    local has_hdd = false
    local has_ssd = false
    for _, d in ipairs(snapshot.disks or {}) do
        if type(d) == "table" then
            if (d.rotational == true) or (tonumber(d.rotational) == 1) then
                has_hdd = true
            else
                has_ssd = true
            end
        end
    end
    local hdd_only = has_hdd and not has_ssd
    local has_zram = snapshot.has_zram == true

    local swappiness
    if has_zram then
        swappiness = math.max(parse_existing_num(existing, "vm.swappiness") or 0, 100)
    elseif has_hdd then
        swappiness = 30
    else
        swappiness = 15
    end

    local dirty_cap = hdd_only and (128 * MIB) or (512 * MIB)
    local dirty_floor = (mem_total_bytes < 2 * GIB)
        and clamp(math.floor(mem_total_bytes * 0.05), 8 * MIB, 64 * MIB)
        or (64 * MIB)
    local dirty_bytes = align4k(clamp(math.floor(mem_total_bytes * 0.03), dirty_floor, dirty_cap))
    local dirty_bg_bytes = align4k(math.floor(dirty_bytes / 4))
    local vfs_cache_pressure = (mem_total_bytes >= 8 * GIB) and 50 or 100

    local inotify_watches = math.max(
        parse_existing_num(existing, "fs.inotify.max_user_watches") or 0,
        clamp(math.floor(mem_gib * 32768), 131072, 1048576)
    )
    local inotify_instances = math.max(
        parse_existing_num(existing, "fs.inotify.max_user_instances") or 0,
        clamp(math.floor(mem_gib * 128), 512, 4096)
    )

    local sysctl_entries = {
        { key = "net.core.default_qdisc", value = default_qdisc },
    }
    if chosen_cc then
        sysctl_entries[#sysctl_entries + 1] = { key = "net.ipv4.tcp_congestion_control", value = chosen_cc }
    end
    local rest_entries = {
        { key = "net.core.rmem_max", value = tostring(rmem_max) },
        { key = "net.core.wmem_max", value = tostring(wmem_max) },
        { key = "net.core.optmem_max", value = tostring(optmem_max) },
        { key = "net.core.netdev_max_backlog", value = tostring(netdev_max_backlog) },
        { key = "net.core.somaxconn", value = tostring(somaxconn) },
        { key = "net.ipv4.tcp_rmem", value = string.format("4096 %d %d", def_r, rmem_max) },
        { key = "net.ipv4.tcp_wmem", value = string.format("4096 %d %d", def_w, wmem_max) },
        { key = "net.ipv4.tcp_mtu_probing", value = "1" },
        { key = "net.ipv4.tcp_fastopen", value = "3" },
        { key = "net.ipv4.tcp_slow_start_after_idle", value = "0" },
        { key = "net.ipv4.tcp_window_scaling", value = "1" },
        { key = "net.ipv4.tcp_timestamps", value = "1" },
        { key = "net.ipv4.tcp_sack", value = "1" },
        { key = "vm.swappiness", value = tostring(swappiness) },
        { key = "vm.dirty_bytes", value = tostring(dirty_bytes) },
        { key = "vm.dirty_background_bytes", value = tostring(dirty_bg_bytes) },
        { key = "vm.vfs_cache_pressure", value = tostring(vfs_cache_pressure) },
        { key = "fs.inotify.max_user_watches", value = tostring(inotify_watches) },
        { key = "fs.inotify.max_user_instances", value = tostring(inotify_instances) },
    }
    for i = 1, #rest_entries do
        sysctl_entries[#sysctl_entries + 1] = rest_entries[i]
    end

    local sysctl_map = {}
    local sysctl_lines = {}
    for i = 1, #sysctl_entries do
        local e = sysctl_entries[i]
        sysctl_map[e.key] = e.value
        sysctl_lines[#sysctl_lines + 1] = e.key .. " = " .. e.value
    end
    local sysctl_content = table.concat(sysctl_lines, "\n") .. "\n"

    local files = {
        { rel_path = M.SYSCTL_REL, content = sysctl_content, mode = "0644" },
    }
    local active_rel = { [M.SYSCTL_REL] = true }

    if load_tcp_bbr_module then
        files[#files + 1] = { rel_path = M.MODULES_REL, content = "tcp_bbr\n", mode = "0644" }
        active_rel[M.MODULES_REL] = true
    end

    local wifi_mode = opts.wifi_powersave or "auto"
    local emit_wifi = false
    local wifi_action = "noop"
    if wifi_mode == "keep" then
        wifi_action = "keep"
    elseif snapshot.nm_active ~= true then
        wifi_action = "unsupported_no_nm"
    elseif wifi_mode == "off" then
        emit_wifi = true
        wifi_action = "write"
    elseif not any_wireless then
        wifi_action = "noop_no_wifi"
    elseif snapshot.has_nm_wifi_override == true then
        wifi_action = "keep_existing"
    else
        emit_wifi = true
        wifi_action = "write"
    end
    local wifi_status = {
        requested = wifi_mode,
        action = wifi_action,
        nm_active = snapshot.nm_active == true,
        has_wireless = any_wireless,
        has_existing_override = snapshot.has_nm_wifi_override == true,
        existing_override_file = snapshot.nm_wifi_override_file,
        existing_override_value = snapshot.nm_wifi_override_value,
    }
    if emit_wifi then
        files[#files + 1] = {
            rel_path = M.NM_WIFI_REL,
            content = "[connection]\nwifi.powersave = 2\n",
            mode = "0644",
        }
        active_rel[M.NM_WIFI_REL] = true
    end

    local udev_content = nil
    if snapshot.has_vendor_io_rules ~= true and type(snapshot.disks) == "table" and #snapshot.disks > 0 then
        udev_content = build_udev_io_rules(snapshot.disks)
    end
    local emit_udev = udev_content ~= nil
    if emit_udev then
        files[#files + 1] = { rel_path = M.UDEV_IO_REL, content = udev_content, mode = "0644" }
        active_rel[M.UDEV_IO_REL] = true
    end

    local remove_files = {}
    for i = 1, #M.MANAGED_FILES do
        local rel = M.MANAGED_FILES[i]
        if not active_rel[rel] then
            remove_files[#remove_files + 1] = rel
        end
    end

    return {
        summary = {
            mem_total_bytes = mem_total_bytes,
            mem_gib = math.floor(mem_gib * 100 + 0.5) / 100,
            cpu_threads = cpu_threads,
            primary_iface = primary_iface,
            detected_mbps = detected_mbps,
            effective_mbps = eff_mbps,
            link_source = link_source,
            link_estimated = link_source == "ram_fallback",
            rtt_ms = rtt_ms,
            rtt_source = rtt_source,
            bdp_bytes = bdp_bytes,
            ram_cap_bytes = ram_cap,
            rmem_max = rmem_max,
            wmem_max = wmem_max,
            congestion_control = chosen_cc or "kernel-default",
            default_qdisc = default_qdisc,
            load_tcp_bbr_module = load_tcp_bbr_module,
            has_zram = has_zram,
            swappiness = swappiness,
            dirty_bytes = dirty_bytes,
            dirty_background_bytes = dirty_bg_bytes,
            vfs_cache_pressure = vfs_cache_pressure,
            inotify_max_user_watches = inotify_watches,
            inotify_max_user_instances = inotify_instances,
            wifi_powersave_file = emit_wifi,
            wifi_status = wifi_status,
            udev_io_file = emit_udev,
        },
        sysctl = sysctl_map,
        baseline_sysctl = existing,
        sysctl_entries = sysctl_entries,
        files = files,
        remove_files = remove_files,
    }
end

local function fmt_mib(bytes)
    return string.format("%.2f MiB", (tonumber(bytes) or 0) / MIB)
end

function M.format_status(snapshot, plan, applied_state)
    local s = plan.summary
    local state_label = "not applied"
    if type(applied_state) == "table" and applied_state.applied_at then
        state_label = "applied (" .. tostring(applied_state.applied_at) .. ")"
    end
    local lines = {
        "kaze-tune status: " .. state_label,
        string.format(
            "  Hardware:  %.2f GiB RAM, %d CPU threads, zram=%s",
            s.mem_gib,
            s.cpu_threads,
            s.has_zram and "yes" or "no"
        ),
        string.format(
            "  Network:   %.1f Mbps (%s), RTT %.0f ms (%s), BDP %s",
            s.effective_mbps,
            s.link_source,
            s.rtt_ms,
            s.rtt_source,
            fmt_mib(s.bdp_bytes)
        ),
        string.format(
            "  TCP/Qdisc: cc=%s, qdisc=%s, rmem_max=%s, wmem_max=%s",
            s.congestion_control,
            s.default_qdisc,
            fmt_mib(s.rmem_max),
            fmt_mib(s.wmem_max)
        ),
        string.format(
            "  VM/FS:     swappiness=%d, dirty=%s, dirty_bg=%s, vfs_cache_pressure=%d, inotify_watches=%d",
            s.swappiness,
            fmt_mib(s.dirty_bytes),
            fmt_mib(s.dirty_background_bytes),
            s.vfs_cache_pressure,
            s.inotify_max_user_watches
        ),
        "  Drop-ins:",
    }
    for i = 1, #plan.files do
        lines[#lines + 1] = "    + " .. plan.files[i].rel_path
    end
    for i = 1, #plan.remove_files do
        lines[#lines + 1] = "    - " .. plan.remove_files[i] .. " (not needed)"
    end
    if type(snapshot) == "table" and snapshot.has_vendor_io_rules then
        lines[#lines + 1] = "  Note: vendor udev ioscheduler rules detected; keeping vendor I/O rules"
    end
    if type(snapshot) == "table" and snapshot.has_nm_wifi_override then
        lines[#lines + 1] = "  Note: existing NetworkManager wifi.powersave config detected; keeping user/distro config"
    end
    return table.concat(lines, "\n") .. "\n"
end

return M
