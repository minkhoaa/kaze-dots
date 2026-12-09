return function(test, assert_eq, assert_true, assert_contains, repo_dir)
    local fs = require("kaze.fs")
    local vm = require("kaze.vm")

    local function has_arg(argv, target)
        for i = 1, #argv do
            if argv[i] == target then
                return true
            end
        end
        return false
    end

    local function has_pair(argv, flag, val)
        for i = 1, #argv - 1 do
            if argv[i] == flag and argv[i + 1] == val then
                return true
            end
        end
        return false
    end

    local function find_arg_matching(argv, pattern)
        for i = 1, #argv do
            if argv[i]:find(pattern, 1, true) then
                return argv[i]
            end
        end
        return nil
    end

    local function assert_no_machine_accel(argv, label)
        for i = 1, #argv - 1 do
            if argv[i] == "-machine" then
                assert_true(not argv[i + 1]:find("accel=", 1, true), label .. " must not pass accel= in -machine")
            end
        end
    end

    test("kaze.vm: pure module static invariants (zero I/O, zero comments, plain ASCII)", function()
        local src = assert(fs.read_file(repo_dir .. "/lua/kaze/vm.lua"))
        assert_true(src:find(string.char(45, 45), 1, true) == nil, "vm.lua must not contain double-hyphen comments")
        for i = 1, #src do
            local b = src:byte(i)
            assert_true(b == 9 or b == 10 or b == 13 or (b >= 32 and b <= 126), "non-ASCII or control byte in vm.lua")
        end
        assert_true(src:find("[^%w_]io%.") == nil, "vm.lua must not call io.*")
        assert_true(src:find("[^%w_]os%.") == nil, "vm.lua must not call os.*")
    end)

    test("kaze.vm: multi-distro catalog defaults and user override merging", function()
        local catalog = vm.distros()
        local ids = vm.distro_ids()
        assert_eq(#ids, 6)
        assert_eq(ids[1], "alpine")
        assert_eq(ids[6], "custom")

        for _, id in ipairs({ "alpine", "arch", "debian", "ubuntu", "fedora", "custom" }) do
            local entry, err = vm.resolve_distro(id)
            assert_true(entry ~= nil, "missing distro " .. id .. ": " .. tostring(err))
            assert_eq(entry.id, id)
            assert_true(type(entry.label) == "string" and entry.label ~= "")
            assert_true(type(entry.url) == "string")
            assert_true(entry.checksum_alg == "sha256" or entry.checksum_alg == "sha512")
            assert_eq(entry.default_user, "kaze")
            assert_eq(entry.default_cpus, 2)
            assert_true(vm.validate_disk_size(entry.default_disk))
            assert_true(catalog[id] ~= nil)
        end

        assert_eq(catalog.alpine.checksum_alg, "sha512")
        assert_eq(catalog.alpine.checksum_single, true)
        assert_eq(catalog.alpine.default_mem_mb, 512)
        assert_eq(catalog.alpine.default_disk, "4G")
        assert_eq(catalog.alpine.default_firmware, "bios-fast")
        assert_eq(catalog.alpine.cloud_init_style, "alpine")

        assert_eq(catalog.arch.checksum_alg, "sha256")
        assert_eq(catalog.arch.default_mem_mb, 1024)
        assert_eq(catalog.arch.default_disk, "12G")
        assert_eq(catalog.arch.cloud_init_style, "systemd")

        assert_eq(catalog.debian.checksum_alg, "sha512")
        assert_eq(catalog.debian.default_mem_mb, 768)
        assert_eq(catalog.debian.default_disk, "10G")

        assert_eq(catalog.ubuntu.checksum_alg, "sha256")
        assert_eq(catalog.ubuntu.default_mem_mb, 1024)

        assert_eq(catalog.fedora.checksum_alg, "sha256")
        assert_eq(catalog.fedora.default_firmware, "uefi")
        assert_eq(catalog.fedora.default_disk, "12G")

        assert_eq(catalog.custom.cloud_init_style, "generic")

        local overrides = {
            alpine = { default_mem_mb = 768, default_disk = "8G" },
            rocky = {
                label = "Rocky 9",
                url = "https://example.invalid/rocky9.qcow2",
                checksum_alg = "sha256",
                cloud_init_style = "systemd",
            },
        }
        local merged_alpine = assert(vm.resolve_distro("alpine", overrides))
        assert_eq(merged_alpine.default_mem_mb, 768)
        assert_eq(merged_alpine.default_disk, "8G")
        assert_eq(merged_alpine.cloud_init_style, "alpine")

        local custom_rocky = assert(vm.resolve_distro("rocky", overrides))
        assert_eq(custom_rocky.id, "rocky")
        assert_eq(custom_rocky.default_firmware, "bios-fast")
        assert_eq(custom_rocky.cloud_init_style, "systemd")

        local merged_ids = vm.distro_ids(overrides)
        assert_eq(merged_ids[7], "rocky")

        local unk, unk_err = vm.resolve_distro("nonexistent")
        assert_true(unk == nil and type(unk_err) == "string")
    end)

    test("kaze.vm: parse_checksum supports GNU, BSD PGP-wrapped, and bare digests while failing closed", function()
        local hex64_a = string.rep("a1b2c3d4", 8)
        local hex64_b = string.rep("ABCDEF01", 8)
        local hex128_a = string.rep("0123456789abcdef", 8)

        local gnu_sha256 = table.concat({
            hex64_a .. "  ./Arch-Linux-x86_64-cloudimg.qcow2",
            hex64_b .. " *ubuntu-24.04-minimal-cloudimg-amd64.img",
        }, "\n") .. "\n"
        assert_eq(
            vm.parse_checksum(gnu_sha256, "Arch-Linux-x86_64-cloudimg.qcow2", "sha256", false),
            hex64_a
        )
        assert_eq(
            vm.parse_checksum(gnu_sha256, "ubuntu-24.04-minimal-cloudimg-amd64.img", "sha256", false),
            hex64_b:lower()
        )

        local gnu_sha512 = hex128_a .. "  debian-12-genericcloud-amd64.qcow2\r\n"
        assert_eq(
            vm.parse_checksum(gnu_sha512, "debian-12-genericcloud-amd64.qcow2", "sha512", false),
            hex128_a
        )

        local pgp_dash = string.rep("-", 5)
        local fedora_pgp = table.concat({
            pgp_dash .. "BEGIN PGP SIGNED MESSAGE" .. pgp_dash,
            "Hash: SHA256",
            "",
            "# Fedora-Cloud-Base-Generic-41-1.4.x86_64.qcow2: 432603136 bytes",
            "SHA256 (Fedora-Cloud-Base-Generic-41-1.4.x86_64.qcow2) = " .. hex64_b,
            "SHA256 (Fedora-Cloud-Base-Generic-41-1.4.aarch64.qcow2) = " .. hex64_a,
            pgp_dash .. "BEGIN PGP SIGNATURE" .. pgp_dash,
            "iQIzBAEBCAAdFiEE",
            pgp_dash .. "END PGP SIGNATURE" .. pgp_dash,
        }, "\n")
        assert_eq(
            vm.parse_checksum(fedora_pgp, "Fedora-Cloud-Base-Generic-41-1.4.x86_64.qcow2", "sha256", false),
            hex64_b:lower()
        )

        local bare_512 = "  " .. hex128_a:upper() .. "  \n"
        assert_eq(
            vm.parse_checksum(bare_512, "nocloud_alpine.qcow2", "sha512", true),
            hex128_a
        )
        local bare_disallowed, bare_err = vm.parse_checksum(bare_512, "nocloud_alpine.qcow2", "sha512", false)
        assert_true(bare_disallowed == nil and type(bare_err) == "string")

        local missing, miss_err = vm.parse_checksum(gnu_sha256, "other-file.qcow2", "sha256", false)
        assert_true(missing == nil and type(miss_err) == "string")

        local bad_len_text = string.rep("ab", 31) .. "  short.qcow2\n"
        local bad_len, bad_len_err = vm.parse_checksum(bad_len_text, "short.qcow2", "sha256", false)
        assert_true(bad_len == nil and type(bad_len_err) == "string")
    end)

    test("kaze.vm: name, disk size, image_key, paths, and ssh port allocation", function()
        assert_true(vm.validate_name("dev1"))
        assert_true(vm.validate_name("Arch_Box-01.test"))
        assert_true(vm.validate_name(string.rep("a", 63)))
        for _, bad in ipairs({
            "",
            ".",
            "..",
            "../escape",
            "a/b",
            "-leading",
            ".hidden",
            "has space",
            "ctrl\nchar",
            string.rep("a", 64),
        }) do
            local ok = vm.validate_name(bad)
            assert_true(not ok, "must reject name: " .. bad)
        end

        assert_true(vm.validate_disk_size("4G"))
        assert_true(vm.validate_disk_size("512M"))
        assert_eq(vm.parse_size_bytes("4G"), 4 * 1024 * 1024 * 1024)
        assert_eq(vm.parse_size_bytes("512M"), 512 * 1024 * 1024)
        for _, bad_sz in ipairs({ "", "0G", "0M", "10T", "10", "-4G", "4g" }) do
            assert_true(not vm.validate_disk_size(bad_sz), "must reject size: " .. bad_sz)
        end

        local default_key = vm.image_key("alpine", vm.distros().alpine.url)
        local override_key = vm.image_key("alpine", "https://mirror.example.org/alpine-custom.qcow2")
        local local_key = vm.image_key("custom", "/tmp/my-image.qcow2")
        assert_true(default_key:match("^alpine%-[0-9a-f]+$") ~= nil and #default_key == 15)
        assert_true(default_key ~= override_key, "url override must not collide with default key")
        assert_true(override_key ~= local_key)
        assert_eq(default_key, vm.image_key("alpine", vm.distros().alpine.url))

        local p = assert(vm.paths({
            home = "/home/tester",
            xdg_cache_home = "/tmp/cache",
            xdg_data_home = "/tmp/data",
            xdg_config_home = "/tmp/cfg",
            xdg_runtime_dir = "/run/user/1000",
        }))
        assert_eq(p.cache_dir, "/tmp/cache/kaze/vm")
        assert_eq(p.images_dir, "/tmp/cache/kaze/vm/images")
        assert_eq(p.data_dir, "/tmp/data/kaze/vm")
        assert_eq(p.instances_dir, "/tmp/data/kaze/vm/instances")
        assert_eq(p.ssh_key, "/tmp/data/kaze/vm/id_ed25519")
        assert_eq(p.ssh_pubkey, "/tmp/data/kaze/vm/id_ed25519.pub")
        assert_eq(p.port_lock, "/tmp/data/kaze/vm/port.lock")
        assert_eq(p.distros_override_file, "/tmp/cfg/kaze/vm-distros.json")
        assert_eq(p.runtime_dir, "/run/user/1000/kaze")

        local ip = assert(vm.instance_paths(p, "box1"))
        assert_eq(ip.dir, "/tmp/data/kaze/vm/instances/box1")
        assert_eq(ip.meta, "/tmp/data/kaze/vm/instances/box1/meta.json")
        assert_eq(ip.disk, "/tmp/data/kaze/vm/instances/box1/disk.qcow2")
        assert_eq(ip.seed_iso, "/tmp/data/kaze/vm/instances/box1/seed.iso")
        assert_eq(ip.seed_img, "/tmp/data/kaze/vm/instances/box1/seed.img")
        assert_eq(ip.ovmf_vars, "/tmp/data/kaze/vm/instances/box1/OVMF_VARS.fd")
        assert_eq(ip.pid, "/tmp/data/kaze/vm/instances/box1/vm.pid")
        assert_eq(ip.qmp, "/tmp/data/kaze/vm/instances/box1/qmp.sock")
        assert_eq(ip.serial, "/tmp/data/kaze/vm/instances/box1/serial.log")
        assert_eq(ip.qemu_log, "/tmp/data/kaze/vm/instances/box1/qemu.log")
        assert_eq(ip.lock, "/run/user/1000/kaze/vm-box1.lock")

        local p_no_rt = assert(vm.paths({ home = "/home/tester" }))
        assert_eq(p_no_rt.cache_dir, "/home/tester/.cache/kaze/vm")
        assert_eq(p_no_rt.runtime_dir, nil)
        local ip_no_rt = assert(vm.instance_paths(p_no_rt, "box1"))
        assert_eq(ip_no_rt.lock, "/home/tester/.local/share/kaze/vm/instances/box1/vm.lock")

        assert_eq(vm.allocate_ssh_port({}), 22300)
        assert_eq(vm.allocate_ssh_port({}, 22222), 22223, "must explicitly avoid 22222")
        assert_eq(vm.allocate_ssh_port({ [22300] = true, [22301] = true }), 22302)
        assert_eq(vm.allocate_ssh_port({ 22300, 22301, 22302 }), 22303)
        local all_used = {}
        for port = 22300, 22999 do
            all_used[port] = true
        end
        local exhausted, ex_err = vm.allocate_ssh_port(all_used)
        assert_true(exhausted == nil and type(ex_err) == "string")
    end)

    test("kaze.vm: plan_qemu covers bios-fast, uefi, microvm, tcg, 9p share, seed gating, and spaces", function()
        local base_inst = {
            name = "alpha",
            cpus = 2,
            mem_mb = 512,
            machine = "q35",
            firmware = "bios-fast",
            ssh_port = 22300,
            disk = "/tmp/vm dir/disk.qcow2",
            seed = "/tmp/vm dir/seed.iso",
            seeded = false,
            qmp = "/tmp/vm dir/qmp.sock",
            pid = "/tmp/vm dir/vm.pid",
            serial = "/tmp/vm dir/serial.log",
        }
        local caps = {
            kvm = true,
            aio_io_uring = true,
            bios_256k = "/usr/share/qemu/bios-256k.bin",
            ovmf_code = "/usr/share/edk2/x64/OVMF_CODE.4m.fd",
            ovmf_vars = "/usr/share/edk2/x64/OVMF_VARS.4m.fd",
            qboot_rom = "/usr/share/qemu/qboot.rom",
        }

        local plan = assert(vm.plan_qemu(base_inst, caps))
        local argv = plan.argv
        assert_true(has_pair(argv, "-name", "kaze-vm-alpha"))
        assert_true(has_pair(argv, "-accel", "kvm"))
        assert_true(has_pair(argv, "-machine", "q35,usb=off,dump-guest-core=off"))
        assert_no_machine_accel(argv, "bios-fast")
        assert_true(has_pair(argv, "-cpu", "host"))
        assert_true(has_pair(argv, "-bios", "/usr/share/qemu/bios-256k.bin"))
        assert_true(has_arg(argv, "-no-user-config"))
        assert_true(has_arg(argv, "-nodefaults"))
        assert_true(has_pair(argv, "-display", "none"))
        assert_true(not has_arg(argv, "-nographic"))
        assert_true(has_pair(argv, "-serial", "file:/tmp/vm dir/serial.log"))
        assert_true(has_arg(argv, "-daemonize"))
        assert_true(has_pair(argv, "-pidfile", "/tmp/vm dir/vm.pid"))
        assert_true(has_pair(argv, "-qmp", "unix:/tmp/vm dir/qmp.sock,server=on,wait=off"))
        assert_true(has_pair(argv, "-netdev", "user,id=net0,hostfwd=tcp:127.0.0.1:22300-:22"))
        assert_true(has_pair(argv, "-device", "virtio-net-pci,netdev=net0,romfile="))
        assert_true(has_pair(argv, "-device", "virtio-rng-pci"))
        assert_true(has_pair(argv, "-device", "virtio-balloon-pci"))
        assert_true(has_pair(argv, "-device", "virtio-blk-pci,drive=hd0,bootindex=1"))
        assert_true(has_pair(argv, "-device", "virtio-blk-pci,drive=seed0"))

        local hd0_arg = assert(find_arg_matching(argv, "id=hd0"))
        assert_contains(hd0_arg, "file=/tmp/vm dir/disk.qcow2")
        assert_contains(hd0_arg, "aio=io_uring")
        assert_contains(hd0_arg, "discard=unmap")
        assert_contains(hd0_arg, "detect-zeroes=unmap")

        local seed0_arg = assert(find_arg_matching(argv, "id=seed0"))
        assert_contains(seed0_arg, "file=/tmp/vm dir/seed.iso")
        assert_contains(seed0_arg, "readonly=on")

        local caps_threads = { kvm = true, aio_io_uring = false }
        local plan_threads = assert(vm.plan_qemu(base_inst, caps_threads))
        assert_contains(assert(find_arg_matching(plan_threads.argv, "id=hd0")), "aio=threads")

        local seeded_inst = {
            name = "alpha",
            cpus = 2,
            mem_mb = 512,
            machine = "q35",
            firmware = "bios-fast",
            ssh_port = 22300,
            disk = "/tmp/disk.qcow2",
            seed = "/tmp/seed.iso",
            seeded = true,
            serial = "/tmp/serial.log",
        }
        local plan_seeded = assert(vm.plan_qemu(seeded_inst, caps))
        assert_true(find_arg_matching(plan_seeded.argv, "id=seed0") == nil, "seeded VM omits seed0")
        local plan_reseed = assert(vm.plan_qemu(seeded_inst, caps, { reseed = true }))
        assert_true(find_arg_matching(plan_reseed.argv, "id=seed0") ~= nil, "reseed reattaches seed0")

        local uefi_inst = {
            name = "f41",
            cpus = 2,
            mem_mb = 1024,
            machine = "q35",
            firmware = "uefi",
            ssh_port = 22301,
            disk = "/tmp/disk.qcow2",
            ovmf_vars = "/tmp/OVMF_VARS.fd",
            seeded = true,
            share_dir = "/tmp/host share",
            share_readonly = true,
        }
        local plan_uefi = assert(vm.plan_qemu(uefi_inst, caps))
        assert_true(has_pair(plan_uefi.argv, "-machine", "q35,dump-guest-core=off"))
        assert_no_machine_accel(plan_uefi.argv, "uefi")
        assert_true(has_pair(plan_uefi.argv, "-drive", "if=pflash,format=raw,readonly=on,file=/usr/share/edk2/x64/OVMF_CODE.4m.fd"))
        assert_true(has_pair(plan_uefi.argv, "-drive", "if=pflash,format=raw,file=/tmp/OVMF_VARS.fd"))
        assert_true(has_pair(plan_uefi.argv, "-virtfs", "local,path=/tmp/host share,mount_tag=hostshare,security_model=mapped-xattr,readonly=on"))

        local uefi_missing, uefi_err = vm.plan_qemu(uefi_inst, { kvm = true })
        assert_true(uefi_missing == nil and type(uefi_err) == "string")

        local micro_inst = {
            name = "uvm",
            cpus = 1,
            mem_mb = 256,
            machine = "microvm",
            firmware = "direct",
            ssh_port = 22302,
            kernel = "/tmp/vmlinuz",
            initrd = "/tmp/initrd.img",
            append = "console=ttyS0 root=/dev/vda1",
            disk = "/tmp/disk.qcow2",
            seed = "/tmp/seed.iso",
            seeded = false,
        }
        local plan_micro = assert(vm.plan_qemu(micro_inst, caps))
        assert_true(has_pair(plan_micro.argv, "-machine", "microvm,x-option-roms=off,pit=off,pic=off,isa-serial=on,rtc=on"))
        assert_no_machine_accel(plan_micro.argv, "microvm")
        assert_true(has_pair(plan_micro.argv, "-bios", "/usr/share/qemu/qboot.rom"))
        assert_true(has_pair(plan_micro.argv, "-kernel", "/tmp/vmlinuz"))
        assert_true(has_pair(plan_micro.argv, "-initrd", "/tmp/initrd.img"))
        assert_true(has_pair(plan_micro.argv, "-append", "console=ttyS0 root=/dev/vda1"))
        assert_true(has_pair(plan_micro.argv, "-device", "virtio-blk-device,drive=hd0"))
        assert_true(has_pair(plan_micro.argv, "-device", "virtio-blk-device,drive=seed0"))
        assert_true(has_pair(plan_micro.argv, "-device", "virtio-net-device,netdev=net0"))
        assert_true(has_pair(plan_micro.argv, "-device", "virtio-rng-device"))
        assert_true(not has_pair(plan_micro.argv, "-device", "virtio-balloon-pci"))

        local bad_micro_uefi = vm.plan_qemu({
            name = "bad1",
            cpus = 1,
            mem_mb = 256,
            machine = "microvm",
            firmware = "uefi",
            ssh_port = 22303,
            kernel = "/tmp/vmlinuz",
        }, caps)
        assert_true(bad_micro_uefi == nil, "microvm rejects uefi")

        local bad_micro_share = vm.plan_qemu({
            name = "bad2",
            cpus = 1,
            mem_mb = 256,
            machine = "microvm",
            firmware = "direct",
            ssh_port = 22303,
            kernel = "/tmp/vmlinuz",
            share_dir = "/tmp/host",
        }, caps)
        assert_true(bad_micro_share == nil, "microvm rejects 9p share")

        for _, gmode in ipairs({ "gtk", "sdl", "egl-headless" }) do
            local bad_micro_gfx = vm.plan_qemu(micro_inst, caps, { display = gmode })
            assert_true(bad_micro_gfx == nil, "microvm rejects graphical display " .. gmode)
        end

        local bad_micro_nokern = vm.plan_qemu({
            name = "bad3",
            cpus = 1,
            mem_mb = 256,
            machine = "microvm",
            firmware = "direct",
            ssh_port = 22303,
        }, caps)
        assert_true(bad_micro_nokern == nil, "microvm requires kernel")

        local no_kvm, no_kvm_err = vm.plan_qemu(base_inst, { kvm = false })
        assert_true(no_kvm == nil and type(no_kvm_err) == "string")

        local tcg_plan = assert(vm.plan_qemu(base_inst, { kvm = false }, { allow_tcg = true }))
        assert_true(has_pair(tcg_plan.argv, "-accel", "tcg"))
        assert_true(has_pair(tcg_plan.argv, "-cpu", "max"))
        assert_no_machine_accel(tcg_plan.argv, "tcg")
        assert_true(#tcg_plan.warnings >= 1)

        local con_plan = assert(vm.plan_qemu(base_inst, caps, { display = "console" }))
        assert_true(has_arg(con_plan.argv, "-nographic"))
        assert_true(not has_arg(con_plan.argv, "-daemonize"))

        local gtk_plan = assert(vm.plan_qemu(base_inst, caps, { display = "gtk" }))
        assert_true(has_pair(gtk_plan.argv, "-device", "virtio-vga-gl,xres=1920,yres=1080"))
        assert_true(has_pair(gtk_plan.argv, "-display", "gtk,gl=on"))
        assert_true(has_pair(gtk_plan.argv, "-device", "qemu-xhci"))
        assert_true(has_pair(gtk_plan.argv, "-device", "usb-tablet"))
    end)

    test("kaze.vm: render_seed handles alpine vs systemd styles and rejects injection", function()
        local pubkey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKey kaze@host"

        local alpine_seed = assert(vm.render_seed({
            name = "alp1",
            user = "kaze",
            ssh_pubkey = pubkey,
            cloud_init_style = "alpine",
            created_at = 1700000000,
        }))
        assert_contains(alpine_seed.meta_data, "instance-id: alp1-1700000000\n")
        assert_contains(alpine_seed.meta_data, "local-hostname: alp1\n")
        assert_contains(alpine_seed.network_config, "eth0:\n")
        assert_contains(alpine_seed.network_config, "dhcp4: true\n")
        assert_true(not alpine_seed.network_config:find('name: "e*"', 1, true))
        assert_contains(alpine_seed.user_data, "#cloud-config\n")
        assert_contains(alpine_seed.user_data, "lock_passwd: false\n")
        assert_contains(alpine_seed.user_data, 'passwd: "*"\n')
        assert_contains(alpine_seed.user_data, "sudo: ALL=(ALL) NOPASSWD:ALL\n")
        assert_contains(alpine_seed.user_data, pubkey .. "\n")
        assert_contains(alpine_seed.user_data, "runcmd:\n")
        assert_contains(alpine_seed.user_data, "/etc/cloud/cloud-init.disabled")
        assert_contains(alpine_seed.user_data, "rc-update del")
        assert_true(not alpine_seed.user_data:find("bootcmd:", 1, true), "alpine omits systemd bootcmd")

        local systemd_seed = assert(vm.render_seed({
            name = "deb1",
            user = "kaze",
            ssh_pubkey = pubkey,
            cloud_init_style = "systemd",
            created_at = 1700000001,
            share_dir = "/tmp/shared",
            share_readonly = true,
        }))
        assert_contains(systemd_seed.network_config, "  net0:\n")
        assert_contains(systemd_seed.network_config, 'name: "e*"')
        assert_true(not systemd_seed.network_config:find("  en:\n", 1, true))
        assert_true(not systemd_seed.network_config:find("  eth:\n", 1, true))
        assert_true(not systemd_seed.network_config:find("optional:", 1, true), "net0 must satisfy systemd-networkd-wait-online")
        assert_contains(systemd_seed.user_data, "lock_passwd: true\n")
        assert_contains(systemd_seed.user_data, "bootcmd:\n")
        assert_contains(systemd_seed.user_data, "systemd-time-wait-sync.service")
        assert_contains(systemd_seed.user_data, "systemd-networkd-wait-online.service")
        assert_contains(systemd_seed.user_data, "hostshare, /mnt/host, 9p")
        assert_contains(systemd_seed.user_data, "trans=virtio,version=9p2000.L,nofail,_netdev,ro")

        local bad_cases = {
            { name = "bad\nname", user = "kaze", ssh_pubkey = pubkey },
            { name = "vm1", user = "kaze:bad", ssh_pubkey = pubkey },
            { name = "vm1", user = "kaze\n", ssh_pubkey = pubkey },
            { name = "vm1", user = "kaze", ssh_pubkey = pubkey .. "\nruncmd:" },
            { name = "vm1", user = "kaze", ssh_pubkey = pubkey .. " # comment" },
            { name = "vm1", user = "kaze", ssh_pubkey = pubkey, share_dir = "/tmp/ok\nbad" },
            { name = "vm1", user = "kaze", ssh_pubkey = pubkey, share_dir = "relative/path" },
            { name = "vm1", user = "kaze", ssh_pubkey = pubkey, share_dir = "/tmp/bad:colon" },
        }
        for i = 1, #bad_cases do
            local res, err = vm.render_seed(bad_cases[i])
            assert_true(res == nil and type(err) == "string", "expected injection rejection for case " .. i)
        end
    end)

    test("vm: parse_port_forward, validate_snapshot_name, and plan_qemu forwards", function()
        local pf = assert(vm.parse_port_forward("8080:80"))
        assert_eq(pf.host, 8080)
        assert_eq(pf.guest, 80)
        local bad1 = vm.parse_port_forward("80:80")
        assert_true(bad1 == nil, "host port < 1024 rejected")
        local bad2 = vm.parse_port_forward("99999:80")
        assert_true(bad2 == nil, "host port > 65535 rejected")
        local bad3 = vm.parse_port_forward("8080:0")
        assert_true(bad3 == nil, "guest port 0 rejected")
        local bad4 = vm.parse_port_forward("abc:80")
        assert_true(bad4 == nil, "non-numeric rejected")

        assert_true(vm.validate_snapshot_name("clean-state_1.0"))
        assert_true(not vm.validate_snapshot_name("-bad"))
        assert_true(not vm.validate_snapshot_name("bad name"))

        local plan = assert(vm.plan_qemu({
            name = "fw1",
            cpus = 2,
            mem_mb = 1024,
            machine = "q35",
            firmware = "bios-fast",
            ssh_port = 22300,
            disk = "/tmp/fw1.qcow2",
            port_forwards = {
                { host = 8080, guest = 80 },
                { host = 3000, guest = 3000 },
            },
        }, { kvm = true }, { display = "none" }))
        local netdev_val = nil
        for i = 1, #plan.argv - 1 do
            if plan.argv[i] == "-netdev" then
                netdev_val = plan.argv[i + 1]
                break
            end
        end
        assert_eq(
            netdev_val,
            "user,id=net0,hostfwd=tcp:127.0.0.1:22300-:22,hostfwd=tcp:127.0.0.1:8080-:80,hostfwd=tcp:127.0.0.1:3000-:3000"
        )

        local dup_plan, dup_err = vm.plan_qemu({
            name = "fw2",
            cpus = 2,
            mem_mb = 1024,
            machine = "q35",
            firmware = "bios-fast",
            ssh_port = 22300,
            disk = "/tmp/fw2.qcow2",
            port_forwards = {
                { host = 22300, guest = 80 },
            },
        }, { kvm = true }, { display = "none" })
        assert_true(dup_plan == nil and type(dup_err) == "string", "conflict with ssh_port rejected")

        local p_neg_inf, err_neg_inf = vm.allocate_ssh_port({}, -math.huge)
        assert_true(p_neg_inf == nil and type(err_neg_inf) == "string", "negative infinity preferred port rejected")
        local p_pos_inf, err_pos_inf = vm.allocate_ssh_port({}, math.huge)
        assert_true(p_pos_inf == nil and type(err_pos_inf) == "string", "positive infinity preferred port rejected")
        local p_nan, err_nan = vm.allocate_ssh_port({}, 0 / 0)
        assert_true(p_nan == nil and type(err_nan) == "string", "NaN preferred port rejected")

        local bad_distro_cpu, err_dc = vm.resolve_distro("alpine", { alpine = { default_cpus = math.huge } })
        assert_true(bad_distro_cpu == nil and type(err_dc) == "string", "infinite default_cpus rejected")
        local bad_distro_mem, err_dm = vm.resolve_distro("alpine", { alpine = { default_mem_mb = 0 / 0 } })
        assert_true(bad_distro_mem == nil and type(err_dm) == "string", "NaN default_mem_mb rejected")

        local inf_cpu_plan, err_ic = vm.plan_qemu({
            name = "inf1",
            cpus = math.huge,
            mem_mb = 1024,
            machine = "q35",
            firmware = "bios-fast",
            ssh_port = 22300,
            disk = "/tmp/inf1.qcow2",
        }, { kvm = true }, { display = "none" })
        assert_true(inf_cpu_plan == nil and type(err_ic) == "string", "infinite cpus rejected")

        local inf_mem_plan, err_im = vm.plan_qemu({
            name = "inf2",
            cpus = 2,
            mem_mb = math.huge,
            machine = "q35",
            firmware = "bios-fast",
            ssh_port = 22300,
            disk = "/tmp/inf2.qcow2",
        }, { kvm = true }, { display = "none" })
        assert_true(inf_mem_plan == nil and type(err_im) == "string", "infinite mem_mb rejected")

        local bad_seed, err_bs = vm.render_seed({
            name = "seed-inf",
            user = "kaze",
            ssh_pubkey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKey kaze@host",
            created_at = math.huge,
        })
        assert_true(bad_seed == nil and type(err_bs) == "string", "infinite created_at rejected")
    end)
end
