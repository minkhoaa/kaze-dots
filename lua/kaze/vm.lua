local M = {}

M.DISTRO_ORDER = { "alpine", "arch", "debian", "ubuntu", "fedora", "custom" }

local BUILTIN_DISTROS = {
    alpine = {
        id = "alpine",
        label = "Alpine Linux 3.21",
        url = "https://dl-cdn.alpinelinux.org/alpine/v3.21/releases/cloud/nocloud_alpine-3.21.0-x86_64-bios-cloudinit-r0.qcow2",
        checksum_url = "https://dl-cdn.alpinelinux.org/alpine/v3.21/releases/cloud/nocloud_alpine-3.21.0-x86_64-bios-cloudinit-r0.qcow2.sha512",
        checksum_alg = "sha512",
        checksum = nil,
        checksum_single = true,
        format = "qcow2",
        default_user = "kaze",
        default_cpus = 2,
        default_mem_mb = 512,
        default_disk = "4G",
        default_machine = "q35",
        default_firmware = "bios-fast",
        cloud_init_style = "alpine",
    },
    arch = {
        id = "arch",
        label = "Arch Linux",
        url = "https://geo.mirror.pkgbuild.com/images/latest/Arch-Linux-x86_64-cloudimg.qcow2",
        checksum_url = "https://geo.mirror.pkgbuild.com/images/latest/Arch-Linux-x86_64-cloudimg.qcow2.SHA256",
        checksum_alg = "sha256",
        checksum = nil,
        checksum_single = false,
        format = "qcow2",
        default_user = "kaze",
        default_cpus = 2,
        default_mem_mb = 1024,
        default_disk = "12G",
        default_machine = "q35",
        default_firmware = "bios-fast",
        cloud_init_style = "systemd",
    },
    debian = {
        id = "debian",
        label = "Debian 12 (Bookworm)",
        url = "https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-genericcloud-amd64.qcow2",
        checksum_url = "https://cloud.debian.org/images/cloud/bookworm/latest/SHA512SUMS",
        checksum_alg = "sha512",
        checksum = nil,
        checksum_single = false,
        format = "qcow2",
        default_user = "kaze",
        default_cpus = 2,
        default_mem_mb = 768,
        default_disk = "10G",
        default_machine = "q35",
        default_firmware = "bios-fast",
        cloud_init_style = "systemd",
    },
    ubuntu = {
        id = "ubuntu",
        label = "Ubuntu 24.04 Minimal (Noble)",
        url = "https://cloud-images.ubuntu.com/minimal/releases/noble/release/ubuntu-24.04-minimal-cloudimg-amd64.img",
        checksum_url = "https://cloud-images.ubuntu.com/minimal/releases/noble/release/SHA256SUMS",
        checksum_alg = "sha256",
        checksum = nil,
        checksum_single = false,
        format = "qcow2",
        default_user = "kaze",
        default_cpus = 2,
        default_mem_mb = 1024,
        default_disk = "10G",
        default_machine = "q35",
        default_firmware = "bios-fast",
        cloud_init_style = "systemd",
    },
    fedora = {
        id = "fedora",
        label = "Fedora Cloud 41",
        url = "https://download.fedoraproject.org/pub/fedora/linux/releases/41/Cloud/x86_64/images/Fedora-Cloud-Base-Generic-41-1.4.x86_64.qcow2",
        checksum_url = "https://download.fedoraproject.org/pub/fedora/linux/releases/41/Cloud/x86_64/images/Fedora-Cloud-41-1.4-x86_64-CHECKSUM",
        checksum_alg = "sha256",
        checksum = nil,
        checksum_single = false,
        format = "qcow2",
        default_user = "kaze",
        default_cpus = 2,
        default_mem_mb = 1024,
        default_disk = "12G",
        default_machine = "q35",
        default_firmware = "uefi",
        cloud_init_style = "systemd",
    },
    custom = {
        id = "custom",
        label = "Custom Image / Direct Kernel",
        url = "",
        checksum_url = nil,
        checksum_alg = "sha256",
        checksum = nil,
        checksum_single = false,
        format = "qcow2",
        default_user = "kaze",
        default_cpus = 2,
        default_mem_mb = 1024,
        default_disk = "10G",
        default_machine = "q35",
        default_firmware = "bios-fast",
        cloud_init_style = "generic",
    },
}

local VALID_FORMATS = {
    ["qcow2"] = true,
    ["raw"] = true,
    ["qcow2.xz"] = true,
    ["qcow2.zst"] = true,
    ["qcow2.gz"] = true,
    ["raw.xz"] = true,
    ["raw.zst"] = true,
    ["raw.gz"] = true,
}

local VALID_MACHINES = {
    q35 = true,
    microvm = true,
}

local VALID_FIRMWARES = {
    ["bios-fast"] = true,
    uefi = true,
    direct = true,
}

local VALID_CLOUD_INIT_STYLES = {
    alpine = true,
    systemd = true,
    generic = true,
}

local VALID_DISPLAYS = {
    none = true,
    console = true,
    ["egl-headless"] = true,
    gtk = true,
    sdl = true,
}

local function is_int(v)
    return type(v) == "number" and v == v and v > -math.huge and v < math.huge and math.tointeger(v) ~= nil
end

local function copy_entry(src)
    local dst = {}
    for k, v in pairs(src) do
        dst[k] = v
    end
    return dst
end

local function normalize_override_map(overrides)
    if overrides == nil then
        return nil
    end
    if type(overrides) ~= "table" then
        return nil, "distro overrides must be a table"
    end
    if type(overrides.distros) == "table" and overrides.distros.url == nil then
        return overrides.distros
    end
    return overrides
end

local function build_catalog(overrides)
    local ov_map, err = normalize_override_map(overrides)
    if err then
        return nil, err
    end
    local catalog = {}
    for id, entry in pairs(BUILTIN_DISTROS) do
        catalog[id] = copy_entry(entry)
    end
    if ov_map then
        for id, patch in pairs(ov_map) do
            if type(id) ~= "string" or id == "" then
                return nil, "distro override key must be a non-empty string"
            end
            if type(patch) ~= "table" then
                return nil, "distro override entry must be a table for " .. id
            end
            local base = catalog[id]
            if not base then
                base = {
                    id = id,
                    label = id,
                    url = "",
                    checksum_url = nil,
                    checksum_alg = "sha256",
                    checksum = nil,
                    checksum_single = false,
                    format = "qcow2",
                    default_user = "kaze",
                    default_cpus = 2,
                    default_mem_mb = 1024,
                    default_disk = "10G",
                    default_machine = "q35",
                    default_firmware = "bios-fast",
                    cloud_init_style = "generic",
                }
            end
            for k, v in pairs(patch) do
                base[k] = v
            end
            base.id = id
            catalog[id] = base
        end
    end
    return catalog
end

function M.distros(overrides)
    local catalog, err = build_catalog(overrides)
    if not catalog then
        return nil, err
    end
    return catalog
end

function M.distro_ids(overrides)
    local catalog, err = build_catalog(overrides)
    if not catalog then
        return nil, err
    end
    local ids = {}
    local seen = {}
    for i = 1, #M.DISTRO_ORDER do
        local id = M.DISTRO_ORDER[i]
        if catalog[id] then
            ids[#ids + 1] = id
            seen[id] = true
        end
    end
    local extra = {}
    for id in pairs(catalog) do
        if not seen[id] then
            extra[#extra + 1] = id
        end
    end
    table.sort(extra)
    for i = 1, #extra do
        ids[#ids + 1] = extra[i]
    end
    return ids
end

function M.validate_name(name)
    if type(name) ~= "string" then
        return false, "VM name must be a string"
    end
    if #name < 1 or #name > 63 then
        return false, "VM name length must be between 1 and 63"
    end
    if not name:match("^[A-Za-z0-9][A-Za-z0-9._-]*$") then
        return false, "VM name contains invalid characters"
    end
    return true
end

function M.validate_snapshot_name(name)
    if type(name) ~= "string" then
        return false, "snapshot name must be a string"
    end
    if #name < 1 or #name > 63 then
        return false, "snapshot name length must be between 1 and 63"
    end
    if not name:match("^[A-Za-z0-9][A-Za-z0-9._-]*$") then
        return false, "snapshot name contains invalid characters"
    end
    return true
end

function M.parse_port_forward(spec)
    if type(spec) ~= "string" then
        return nil, "port forward must be a string (<host>:<guest>)"
    end
    local h_str, g_str = spec:match("^([0-9]+):([0-9]+)$")
    if not h_str or not g_str then
        return nil, "invalid port forward: expected <host_port>:<guest_port>"
    end
    local host = tonumber(h_str)
    local guest = tonumber(g_str)
    if not host or not guest or math.floor(host) ~= host or math.floor(guest) ~= guest then
        return nil, "invalid port forward numbers"
    end
    if host < 1024 or host > 65535 then
        return nil, "host forward port must be in range 1024..65535"
    end
    if guest < 1 or guest > 65535 then
        return nil, "guest forward port must be in range 1..65535"
    end
    return {
        host = host,
        guest = guest,
    }
end

function M.parse_size_bytes(spec)
    if type(spec) ~= "string" then
        return nil, "disk size must be a string"
    end
    local num_str, unit = spec:match("^([1-9][0-9]*)([MG])$")
    if not num_str then
        return nil, "invalid disk size: expected <N>M or <N>G"
    end
    local n = tonumber(num_str)
    if not n or n <= 0 then
        return nil, "invalid disk size number"
    end
    if unit == "M" then
        if n > 1073741824 then
            return nil, "disk size overflow"
        end
        return n * 1024 * 1024
    end
    if n > 1048576 then
        return nil, "disk size overflow"
    end
    return n * 1024 * 1024 * 1024
end

function M.validate_disk_size(spec)
    local bytes, err = M.parse_size_bytes(spec)
    if not bytes then
        return false, err
    end
    return true
end

function M.resolve_distro(id, overrides)
    if type(id) ~= "string" or id == "" then
        return nil, "distro id must be a non-empty string"
    end
    local catalog, err = build_catalog(overrides)
    if not catalog then
        return nil, err
    end
    local entry = catalog[id]
    if not entry then
        return nil, "unknown distro: " .. id
    end
    if entry.checksum_alg ~= "sha256" and entry.checksum_alg ~= "sha512" then
        return nil, "invalid checksum_alg for distro " .. id
    end
    if not VALID_FORMATS[entry.format] then
        return nil, "invalid image format for distro " .. id
    end
    if not VALID_MACHINES[entry.default_machine] then
        return nil, "invalid default_machine for distro " .. id
    end
    if not VALID_FIRMWARES[entry.default_firmware] then
        return nil, "invalid default_firmware for distro " .. id
    end
    if not VALID_CLOUD_INIT_STYLES[entry.cloud_init_style] then
        return nil, "invalid cloud_init_style for distro " .. id
    end
    if not is_int(entry.default_cpus) or entry.default_cpus < 1 then
        return nil, "invalid default_cpus for distro " .. id
    end
    if not is_int(entry.default_mem_mb) or entry.default_mem_mb < 64 then
        return nil, "invalid default_mem_mb for distro " .. id
    end
    local ok_disk, disk_err = M.validate_disk_size(entry.default_disk)
    if not ok_disk then
        return nil, "invalid default_disk for distro " .. id .. ": " .. disk_err
    end
    return entry
end

function M.parse_checksum(text, filename, alg, allow_bare)
    if type(text) ~= "string" or text == "" then
        return nil, "empty checksum text"
    end
    local expected_len
    if alg == "sha256" then
        expected_len = 64
    elseif alg == "sha512" then
        expected_len = 128
    else
        return nil, "unsupported checksum algorithm: " .. tostring(alg)
    end
    local target = nil
    if type(filename) == "string" and filename ~= "" then
        target = filename:gsub("^%./", "")
    end
    if not allow_bare and not target then
        return nil, "filename is required when bare checksums are disallowed"
    end

    local bare_candidates = {}
    local non_empty_lines = 0
    for raw_line in (text .. "\n"):gmatch("([^\n]*)\n") do
        local line = raw_line:gsub("\r$", "")
        if line:match("%S") then
            non_empty_lines = non_empty_lines + 1
            local bsd_bits, bsd_file, bsd_hex = line:match("^%s*SHA(%d+)%s*%(([^%)]+)%)%s*=%s*([0-9a-fA-F]+)%s*$")
            if bsd_bits and (bsd_bits == "256" or bsd_bits == "512") then
                local line_alg = (bsd_bits == "256") and "sha256" or "sha512"
                local clean_file = bsd_file:gsub("^%./", "")
                if line_alg == alg and target and clean_file == target then
                    if #bsd_hex ~= expected_len then
                        return nil, "checksum length mismatch for " .. target
                    end
                    return bsd_hex:lower()
                end
            else
                local gnu_hex, gnu_file = line:match("^%s*([0-9a-fA-F]+)[%s]+%*?(%S.*)$")
                if gnu_hex and gnu_file then
                    local clean_file = gnu_file:gsub("%s+$", ""):gsub("^%./", "")
                    if target and clean_file == target then
                        if #gnu_hex ~= expected_len then
                            return nil, "checksum length mismatch for " .. target
                        end
                        return gnu_hex:lower()
                    end
                elseif allow_bare then
                    local bare_hex = line:match("^%s*([0-9a-fA-F]+)%s*$")
                    if bare_hex then
                        bare_candidates[#bare_candidates + 1] = bare_hex
                    end
                end
            end
        end
    end

    if allow_bare and non_empty_lines == 1 and #bare_candidates == 1 then
        local hex = bare_candidates[1]
        if #hex ~= expected_len then
            return nil, "checksum length mismatch"
        end
        return hex:lower()
    end

    if target then
        return nil, "checksum entry not found for " .. target
    end
    return nil, "checksum entry not found"
end

function M.image_key(distro_id, source_id)
    local raw_distro = tostring(distro_id or "custom")
    local raw_source = tostring(source_id or "")
    local clean_distro = raw_distro:lower():gsub("[^a-z0-9_-]", "-")
    if clean_distro == "" then
        clean_distro = "custom"
    end
    local input = raw_distro .. "\0" .. raw_source
    local hash = 0x811c9dc5
    for i = 1, #input do
        local b = input:byte(i)
        hash = ((hash ~ b) * 0x01000193) & 0xffffffff
    end
    return string.format("%s-%08x", clean_distro, hash)
end

local function trim_trailing_slash(p)
    if p == "/" then
        return "/"
    end
    local trimmed = p:gsub("/+$", "")
    if trimmed == "" and p:sub(1, 1) == "/" then
        return "/"
    end
    return trimmed
end

function M.paths(env_snapshot)
    if type(env_snapshot) ~= "table" then
        return nil, "env_snapshot must be a table"
    end
    local home = env_snapshot.home
    if type(home) == "string" and home ~= "" then
        home = trim_trailing_slash(home)
    else
        home = nil
    end

    local function resolve_xdg(val, suffix)
        if type(val) == "string" and val ~= "" then
            return trim_trailing_slash(val)
        end
        if not home then
            return nil
        end
        if home == "/" then
            return "/" .. suffix
        end
        return home .. "/" .. suffix
    end

    local xdg_cache = resolve_xdg(env_snapshot.xdg_cache_home, ".cache")
    local xdg_data = resolve_xdg(env_snapshot.xdg_data_home, ".local/share")
    local xdg_config = resolve_xdg(env_snapshot.xdg_config_home, ".config")
    if not xdg_cache or not xdg_data or not xdg_config then
        return nil, "home or XDG base directories must be set"
    end

    local runtime_dir = nil
    local xdg_runtime = env_snapshot.xdg_runtime_dir
    if type(xdg_runtime) == "string" and xdg_runtime:sub(1, 1) == "/" then
        local base_rt = trim_trailing_slash(xdg_runtime)
        runtime_dir = (base_rt == "/" and "" or base_rt) .. "/kaze"
    end

    local cache_dir = xdg_cache .. "/kaze/vm"
    local data_dir = xdg_data .. "/kaze/vm"
    return {
        cache_dir = cache_dir,
        images_dir = cache_dir .. "/images",
        data_dir = data_dir,
        instances_dir = data_dir .. "/instances",
        ssh_key = data_dir .. "/id_ed25519",
        ssh_pubkey = data_dir .. "/id_ed25519.pub",
        port_lock = data_dir .. "/port.lock",
        distros_override_file = xdg_config .. "/kaze/vm-distros.json",
        runtime_dir = runtime_dir,
    }
end

function M.instance_paths(paths, name)
    if type(paths) ~= "table" or type(paths.instances_dir) ~= "string" then
        return nil, "invalid paths table"
    end
    local ok, err = M.validate_name(name)
    if not ok then
        return nil, err
    end
    local dir = paths.instances_dir .. "/" .. name
    local lock_path
    if type(paths.runtime_dir) == "string" and paths.runtime_dir ~= "" then
        lock_path = paths.runtime_dir .. "/vm-" .. name .. ".lock"
    else
        lock_path = dir .. "/vm.lock"
    end
    return {
        dir = dir,
        meta = dir .. "/meta.json",
        disk = dir .. "/disk.qcow2",
        seed_iso = dir .. "/seed.iso",
        seed_img = dir .. "/seed.img",
        ovmf_vars = dir .. "/OVMF_VARS.fd",
        pid = dir .. "/vm.pid",
        qmp = dir .. "/qmp.sock",
        serial = dir .. "/serial.log",
        qemu_log = dir .. "/qemu.log",
        lock = lock_path,
    }
end

function M.allocate_ssh_port(used_ports, base_port)
    local start_port = base_port or 22300
    if not is_int(start_port) or start_port < 1 or start_port > 65535 then
        return nil, "base_port must be an integer"
    end
    local used = {}
    if type(used_ports) == "table" then
        for k, v in pairs(used_ports) do
            if type(k) == "number" then
                if type(v) == "number" then
                    used[v] = true
                elseif v then
                    used[k] = true
                end
            elseif type(k) == "string" and v then
                local p = tonumber(k)
                if p then
                    used[p] = true
                end
            end
        end
    end
    for p = start_port, 22999 do
        if p >= 1024 and p ~= 22222 and not used[p] then
            return p
        end
    end
    return nil, "no free SSH port available in range 22300..22999"
end

local function has_ctrl_or_non_ascii(s)
    return s:find("[%z\1-\31\127-\255]") ~= nil
end

local function has_yaml_unsafe(s)
    return s:find("['\"\\{}%[%]:#]") ~= nil
end

function M.render_seed(spec)
    if type(spec) ~= "table" then
        return nil, "seed spec must be a table"
    end
    local ok_name, name_err = M.validate_name(spec.name)
    if not ok_name then
        return nil, name_err
    end

    local user = spec.user or "kaze"
    if type(user) ~= "string" or #user < 1 or #user > 32 then
        return nil, "invalid user length"
    end
    if has_ctrl_or_non_ascii(user) or has_yaml_unsafe(user) or not user:match("^[a-z_][a-z0-9_-]*$") then
        return nil, "invalid user characters"
    end

    local pubkey = spec.ssh_pubkey
    if type(pubkey) ~= "string" or pubkey == "" then
        return nil, "ssh_pubkey is required"
    end
    if has_ctrl_or_non_ascii(pubkey) or has_yaml_unsafe(pubkey) then
        return nil, "ssh_pubkey contains disallowed characters"
    end
    if not pubkey:match("^[A-Za-z0-9-]+%s+[A-Za-z0-9+/=]+") then
        return nil, "invalid ssh_pubkey format"
    end

    local share_dir = spec.share_dir
    if share_dir ~= nil then
        if type(share_dir) ~= "string" or share_dir == "" or share_dir:sub(1, 1) ~= "/" then
            return nil, "share_dir must be an absolute path"
        end
        if has_ctrl_or_non_ascii(share_dir) or has_yaml_unsafe(share_dir) then
            return nil, "share_dir contains disallowed characters"
        end
    end

    local style = spec.cloud_init_style or "generic"
    if not VALID_CLOUD_INIT_STYLES[style] then
        return nil, "invalid cloud_init_style: " .. tostring(style)
    end

    local created_at = spec.created_at
    if created_at == nil then
        created_at = 0
    elseif type(created_at) == "number" then
        if created_at ~= created_at or created_at <= -math.huge or created_at >= math.huge then
            return nil, "invalid created_at"
        end
        created_at = math.floor(created_at)
    elseif type(created_at) == "string" then
        if created_at == "" or has_ctrl_or_non_ascii(created_at) or has_yaml_unsafe(created_at) or created_at:find("%s") then
            return nil, "invalid created_at"
        end
    else
        return nil, "invalid created_at type"
    end

    local meta_data = table.concat({
        "instance-id: " .. spec.name .. "-" .. tostring(created_at),
        "local-hostname: " .. spec.name,
        "",
    }, "\n")

    local network_config
    if style == "alpine" then
        network_config = table.concat({
            "version: 2",
            "ethernets:",
            "  eth0:",
            "    dhcp4: true",
            "    dhcp6: false",
            "",
        }, "\n")
    else
        network_config = table.concat({
            "version: 2",
            "ethernets:",
            "  net0:",
            "    match:",
            '      name: "e*"',
            "    dhcp4: true",
            "    dhcp6: false",
            "",
        }, "\n")
    end

    local ud = {
        "#cloud-config",
        "users:",
        "  - name: " .. user,
        "    sudo: ALL=(ALL) NOPASSWD:ALL",
    }
    if style == "alpine" then
        ud[#ud + 1] = "    lock_passwd: false"
        ud[#ud + 1] = '    passwd: "*"'
    else
        ud[#ud + 1] = "    lock_passwd: true"
    end
    ud[#ud + 1] = "    ssh_authorized_keys:"
    ud[#ud + 1] = "      - " .. pubkey
    ud[#ud + 1] = "ssh_pwauth: false"
    ud[#ud + 1] = "package_update: false"
    ud[#ud + 1] = "package_upgrade: false"
    ud[#ud + 1] = "growpart:"
    ud[#ud + 1] = "  mode: auto"
    ud[#ud + 1] = "  devices:"
    ud[#ud + 1] = "    - /"
    ud[#ud + 1] = "  ignore_growroot_disabled: false"

    if style ~= "alpine" then
        ud[#ud + 1] = "bootcmd:"
        ud[#ud + 1] = "  - systemctl mask systemd-time-wait-sync.service systemd-networkd-wait-online.service >/dev/null 2>&1 || true"
    end

    ud[#ud + 1] = "runcmd:"
    ud[#ud + 1] = "  - mkdir -p /etc/cloud && touch /etc/cloud/cloud-init.disabled"
    if style == "alpine" then
        ud[#ud + 1] = "  - for s in cloud-init-local cloud-init cloud-config cloud-final; do rc-update del \"$s\" boot >/dev/null 2>&1 || true; rc-update del \"$s\" default >/dev/null 2>&1 || true; done"
    end

    if share_dir then
        local mount_opts = "trans=virtio,version=9p2000.L,nofail,_netdev"
        if spec.share_readonly then
            mount_opts = mount_opts .. ",ro"
        end
        ud[#ud + 1] = "mounts:"
        ud[#ud + 1] = '  - [ hostshare, /mnt/host, 9p, "' .. mount_opts .. '", "0", "0" ]'
    end

    ud[#ud + 1] = ""

    return {
        meta_data = meta_data,
        user_data = table.concat(ud, "\n"),
        network_config = network_config,
    }
end

local function qemu_escape_val(s)
    return s:gsub(",", ",,")
end

local function check_safe_path(val, label)
    if val == nil or val == "" then
        return true
    end
    if type(val) ~= "string" then
        return false, label .. " must be a string"
    end
    if val:find("[%z\r\n]") then
        return false, label .. " contains control characters"
    end
    return true
end

function M.plan_qemu(instance, host_caps, opts)
    if type(instance) ~= "table" then
        return nil, "instance must be a table"
    end
    if type(host_caps) ~= "table" then
        return nil, "host_caps must be a table"
    end
    opts = opts or {}
    if type(opts) ~= "table" then
        return nil, "opts must be a table"
    end

    local ok_name, name_err = M.validate_name(instance.name)
    if not ok_name then
        return nil, name_err
    end

    local machine = instance.machine or "q35"
    if not VALID_MACHINES[machine] then
        return nil, "unsupported machine: " .. tostring(machine)
    end

    local firmware = instance.firmware
    if not firmware then
        firmware = (machine == "microvm") and "direct" or "bios-fast"
    end
    if not VALID_FIRMWARES[firmware] then
        return nil, "unsupported firmware: " .. tostring(firmware)
    end

    local display = opts.display or instance.display or "none"
    if not VALID_DISPLAYS[display] then
        return nil, "unsupported display mode: " .. tostring(display)
    end

    local cpus = instance.cpus or 2
    if not is_int(cpus) or cpus < 1 then
        return nil, "cpus must be a positive integer"
    end

    local mem_mb = instance.mem_mb or 1024
    if not is_int(mem_mb) or mem_mb < 64 then
        return nil, "mem_mb must be an integer >= 64"
    end

    local ssh_port = instance.ssh_port
    if not is_int(ssh_port) or ssh_port < 1 or ssh_port > 65535 then
        return nil, "ssh_port must be a valid TCP port"
    end

    for _, item in ipairs({
        { instance.disk, "disk" },
        { instance.seed, "seed" },
        { instance.ovmf_vars, "ovmf_vars" },
        { instance.qmp, "qmp" },
        { instance.pid, "pid" },
        { instance.serial, "serial" },
        { instance.kernel, "kernel" },
        { instance.initrd, "initrd" },
        { instance.append, "append" },
        { instance.share_dir, "share_dir" },
        { host_caps.ovmf_code, "ovmf_code" },
        { host_caps.qboot_rom, "qboot_rom" },
        { host_caps.bios_256k, "bios_256k" },
        { host_caps.egl_render_node, "egl_render_node" },
    }) do
        local ok_p, p_err = check_safe_path(item[1], item[2])
        if not ok_p then
            return nil, p_err
        end
    end

    local has_share = type(instance.share_dir) == "string" and instance.share_dir ~= ""
    if machine == "microvm" then
        if firmware == "uefi" then
            return nil, "microvm does not support UEFI firmware"
        end
        if display == "gtk" or display == "sdl" or display == "egl-headless" then
            return nil, "microvm does not support graphical display modes"
        end
        if has_share then
            return nil, "microvm does not support 9p host directory sharing"
        end
        if type(instance.kernel) ~= "string" or instance.kernel == "" then
            return nil, "microvm requires a kernel path"
        end
    end

    if firmware == "uefi" then
        if type(host_caps.ovmf_code) ~= "string" or host_caps.ovmf_code == "" then
            return nil, "UEFI firmware requested but host OVMF_CODE was not found"
        end
        if type(instance.ovmf_vars) ~= "string" or instance.ovmf_vars == "" then
            return nil, "UEFI firmware requires per-VM ovmf_vars path"
        end
    end

    if firmware == "direct" and (type(instance.kernel) ~= "string" or instance.kernel == "") then
        return nil, "direct firmware requires a kernel path"
    end

    local warnings = {}
    local accel, cpu
    if host_caps.kvm then
        accel = "kvm"
        cpu = "host"
    elseif opts.allow_tcg == true then
        accel = "tcg"
        cpu = "max"
        warnings[#warnings + 1] = "KVM unavailable; falling back to TCG emulation"
    else
        return nil, "KVM is unavailable on host (use tcg option to allow software emulation)"
    end

    local attach_seed
    if opts.attach_seed ~= nil then
        attach_seed = opts.attach_seed == true
    else
        attach_seed = (not instance.seeded) or (opts.reseed == true)
    end
    local has_seed = type(instance.seed) == "string" and instance.seed ~= ""
    if opts.reseed == true and not has_seed then
        return nil, "seed path required for reseed"
    end
    if opts.attach_seed == true and not has_seed then
        return nil, "seed path required when attach_seed is true"
    end

    local argv = {
        "-name", "kaze-vm-" .. instance.name,
        "-no-user-config",
        "-nodefaults",
        "-accel", accel,
        "-cpu", cpu,
        "-smp", string.format("%d,sockets=1,cores=%d,threads=1", cpus, cpus),
        "-m", tostring(mem_mb),
    }

    if machine == "q35" then
        if firmware == "uefi" then
            argv[#argv + 1] = "-machine"
            argv[#argv + 1] = "q35,dump-guest-core=off"
            argv[#argv + 1] = "-drive"
            argv[#argv + 1] = "if=pflash,format=raw,readonly=on,file=" .. qemu_escape_val(host_caps.ovmf_code)
            argv[#argv + 1] = "-drive"
            argv[#argv + 1] = "if=pflash,format=raw,file=" .. qemu_escape_val(instance.ovmf_vars)
            argv[#argv + 1] = "-boot"
            argv[#argv + 1] = "menu=off,strict=on"
        else
            argv[#argv + 1] = "-machine"
            argv[#argv + 1] = "q35,usb=off,dump-guest-core=off"
            if firmware == "bios-fast" then
                if type(host_caps.bios_256k) == "string" and host_caps.bios_256k ~= "" then
                    argv[#argv + 1] = "-bios"
                    argv[#argv + 1] = host_caps.bios_256k
                end
                argv[#argv + 1] = "-boot"
                argv[#argv + 1] = "menu=off,strict=on"
            else
                argv[#argv + 1] = "-kernel"
                argv[#argv + 1] = instance.kernel
                if type(instance.initrd) == "string" and instance.initrd ~= "" then
                    argv[#argv + 1] = "-initrd"
                    argv[#argv + 1] = instance.initrd
                end
                if type(instance.append) == "string" and instance.append ~= "" then
                    argv[#argv + 1] = "-append"
                    argv[#argv + 1] = instance.append
                end
            end
        end
    else
        argv[#argv + 1] = "-machine"
        argv[#argv + 1] = "microvm,x-option-roms=off,pit=off,pic=off,isa-serial=on,rtc=on"
        if type(host_caps.qboot_rom) == "string" and host_caps.qboot_rom ~= "" then
            argv[#argv + 1] = "-bios"
            argv[#argv + 1] = host_caps.qboot_rom
        end
        argv[#argv + 1] = "-kernel"
        argv[#argv + 1] = instance.kernel
        if type(instance.initrd) == "string" and instance.initrd ~= "" then
            argv[#argv + 1] = "-initrd"
            argv[#argv + 1] = instance.initrd
        end
        if type(instance.append) == "string" and instance.append ~= "" then
            argv[#argv + 1] = "-append"
            argv[#argv + 1] = instance.append
        end
    end

    local aio_mode = host_caps.aio_io_uring and "io_uring" or "threads"
    if type(instance.disk) == "string" and instance.disk ~= "" then
        argv[#argv + 1] = "-drive"
        argv[#argv + 1] = string.format(
            "file=%s,if=none,id=hd0,format=qcow2,cache=writeback,aio=%s,discard=unmap,detect-zeroes=unmap",
            qemu_escape_val(instance.disk),
            aio_mode
        )
        argv[#argv + 1] = "-device"
        if machine == "q35" then
            argv[#argv + 1] = "virtio-blk-pci,drive=hd0,bootindex=1"
        else
            argv[#argv + 1] = "virtio-blk-device,drive=hd0"
        end
    end

    if attach_seed and has_seed then
        argv[#argv + 1] = "-drive"
        argv[#argv + 1] = string.format(
            "file=%s,if=none,id=seed0,format=raw,readonly=on,media=disk",
            qemu_escape_val(instance.seed)
        )
        argv[#argv + 1] = "-device"
        if machine == "q35" then
            argv[#argv + 1] = "virtio-blk-pci,drive=seed0"
        else
            argv[#argv + 1] = "virtio-blk-device,drive=seed0"
        end
    end

    local netdev = string.format("user,id=net0,hostfwd=tcp:127.0.0.1:%d-:22", ssh_port)
    if type(instance.port_forwards) == "table" and #instance.port_forwards > 0 then
        local seen_host = {}
        seen_host[ssh_port] = true
        for i = 1, #instance.port_forwards do
            local pf = instance.port_forwards[i]
            if type(pf) ~= "table" then
                return nil, "port_forwards entries must be tables"
            end
            local h = tonumber(pf.host)
            local g = tonumber(pf.guest)
            if not is_int(h) or not is_int(g) then
                return nil, "invalid port forward entry"
            end
            if h < 1024 or h > 65535 or g < 1 or g > 65535 then
                return nil, "port forward out of range"
            end
            if seen_host[h] then
                return nil, "duplicate or conflicting host forward port: " .. tostring(h)
            end
            seen_host[h] = true
            netdev = netdev .. string.format(",hostfwd=tcp:127.0.0.1:%d-:%d", h, g)
        end
    end
    argv[#argv + 1] = "-netdev"
    argv[#argv + 1] = netdev
    argv[#argv + 1] = "-device"
    if machine == "q35" then
        argv[#argv + 1] = "virtio-net-pci,netdev=net0,romfile="
        argv[#argv + 1] = "-device"
        argv[#argv + 1] = "virtio-rng-pci"
        argv[#argv + 1] = "-device"
        argv[#argv + 1] = "virtio-balloon-pci"
    else
        argv[#argv + 1] = "virtio-net-device,netdev=net0"
        argv[#argv + 1] = "-device"
        argv[#argv + 1] = "virtio-rng-device"
    end

    if display == "none" then
        argv[#argv + 1] = "-display"
        argv[#argv + 1] = "none"
        if type(instance.serial) == "string" and instance.serial ~= "" then
            argv[#argv + 1] = "-serial"
            argv[#argv + 1] = "file:" .. instance.serial
        end
    elseif display == "console" then
        argv[#argv + 1] = "-nographic"
    elseif display == "egl-headless" then
        argv[#argv + 1] = "-device"
        argv[#argv + 1] = "virtio-vga-gl,xres=1920,yres=1080"
        argv[#argv + 1] = "-display"
        if type(host_caps.egl_render_node) == "string" and host_caps.egl_render_node ~= "" then
            argv[#argv + 1] = "egl-headless,rendernode=" .. qemu_escape_val(host_caps.egl_render_node)
        else
            argv[#argv + 1] = "egl-headless"
        end
        if type(instance.serial) == "string" and instance.serial ~= "" then
            argv[#argv + 1] = "-serial"
            argv[#argv + 1] = "file:" .. instance.serial
        end
    else
        argv[#argv + 1] = "-device"
        argv[#argv + 1] = "virtio-vga-gl,xres=1920,yres=1080"
        argv[#argv + 1] = "-display"
        argv[#argv + 1] = display .. ",gl=on"
        argv[#argv + 1] = "-device"
        argv[#argv + 1] = "qemu-xhci"
        argv[#argv + 1] = "-device"
        argv[#argv + 1] = "usb-tablet"
        if type(instance.serial) == "string" and instance.serial ~= "" then
            argv[#argv + 1] = "-serial"
            argv[#argv + 1] = "file:" .. instance.serial
        end
    end

    if has_share then
        argv[#argv + 1] = "-virtfs"
        local share_opt = string.format(
            "local,path=%s,mount_tag=hostshare,security_model=mapped-xattr",
            qemu_escape_val(instance.share_dir)
        )
        if instance.share_readonly then
            share_opt = share_opt .. ",readonly=on"
        end
        argv[#argv + 1] = share_opt
    end

    if type(instance.qmp) == "string" and instance.qmp ~= "" then
        argv[#argv + 1] = "-qmp"
        argv[#argv + 1] = "unix:" .. qemu_escape_val(instance.qmp) .. ",server=on,wait=off"
    end

    if type(instance.pid) == "string" and instance.pid ~= "" then
        argv[#argv + 1] = "-pidfile"
        argv[#argv + 1] = instance.pid
    end

    if display ~= "console" and opts.foreground ~= true then
        argv[#argv + 1] = "-daemonize"
    end

    return {
        argv = argv,
        env = {},
        warnings = warnings,
    }
end

return M
