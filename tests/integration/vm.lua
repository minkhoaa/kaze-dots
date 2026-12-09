return function(test, assert_eq, assert_true, assert_contains, repo_dir)
    local fs = require("kaze.fs")
    local json = require("kaze.json")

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

    local function exec_status(cmd)
        local ok, why, code = os.execute(cmd)
        return fs.exit_status(ok, why, code)
    end

    local function capture_status(cmd)
        local proc = io.popen(cmd, "r")
        if not proc then
            return "", 1
        end
        local out = proc:read("*a") or ""
        local ok, why, code = proc:close()
        return out, fs.exit_status(ok, why, code)
    end

    local function find_host_cmd(name)
        local out, rc = capture_status("command -v " .. fs.shell_quote(name) .. " 2>/dev/null")
        if rc ~= 0 then
            return nil
        end
        local trimmed = out:gsub("[\r\n]+$", "")
        if trimmed == "" then
            return nil
        end
        return trimmed
    end

    local function file_mode(path)
        local out, rc = capture_status("stat -c '%a' -- " .. fs.shell_quote(path) .. " 2>/dev/null")
        if rc ~= 0 then
            return nil
        end
        return (out:gsub("[\r\n]+$", ""))
    end

    local function pid_alive(pid)
        local n = tonumber(pid)
        if not n or n <= 1 then
            return false
        end
        return exec_status("kill -0 " .. tostring(math.floor(n)) .. " >/dev/null 2>&1") == 0
    end

    local function wait_pid_dead(pid, max_iters)
        for _ = 1, (max_iters or 30) do
            if not pid_alive(pid) then
                return true
            end
            os.execute("sleep 0.05 >/dev/null 2>&1 || sleep 1")
        end
        return not pid_alive(pid)
    end

    local function with_vm_sandbox(fn)
        local p = io.popen("mktemp -d /tmp/kaze-vm-it-XXXXXX", "r")
        local tmp = p and p:read("*l") or ""
        if p then
            p:close()
        end
        if tmp == "" then
            error("mktemp failed", 2)
        end

        local q = fs.shell_quote
        local home = tmp .. "/home"
        local cache = tmp .. "/cache"
        local data = tmp .. "/data"
        local cfg = tmp .. "/cfg"
        local runtime = tmp .. "/runtime"
        local bin = tmp .. "/bin"
        local qemubin = tmp .. "/qemubin"
        local fw = tmp .. "/fw"
        local kvm_dev = tmp .. "/kvm-dev"
        local caps_file = tmp .. "/caps.json"

        for _, d in ipairs({ home, cache, data, cfg, runtime, bin, qemubin, fw }) do
            fs.mkdir_p(d)
        end
        write_file(kvm_dev, "kvm\n")
        exec_status("chmod 0600 -- " .. q(kvm_dev))
        write_file(fw .. "/OVMF_CODE.fd", "OVMF_CODE")
        write_file(fw .. "/OVMF_VARS.fd", "OVMF_VARS")
        write_file(fw .. "/bios-256k.bin", "BIOS256K")
        write_file(fw .. "/qboot.rom", "QBOOT")
        write_file(caps_file, json.encode({
            kvm = true,
            aio_io_uring = true,
            ovmf_code = fw .. "/OVMF_CODE.fd",
            ovmf_vars = fw .. "/OVMF_VARS.fd",
            bios_256k = fw .. "/bios-256k.bin",
            qboot_rom = fw .. "/qboot.rom",
        }) .. "\n")

        local posix_bins = {
            "lua", "sh", "bash", "env", "ls", "rm", "cp", "mv", "mkdir",
            "chmod", "ln", "readlink", "realpath", "install", "truncate",
            "sleep", "kill", "test", "cat", "head", "tail", "printf",
            "dirname", "basename", "grep", "sed", "sort", "stat",
            "sha256sum", "sha512sum", "touch", "date", "tr", "awk", "mktemp", "nohup",
        }
        for i = 1, #posix_bins do
            local bname = posix_bins[i]
            local actual = find_host_cmd(bname)
            if actual then
                exec_status("ln -sf -- " .. q(actual) .. " " .. q(bin .. "/" .. bname))
            end
        end

        local host_sh = assert(find_host_cmd("sh"))
        exec_status("ln -sf -- " .. q(host_sh) .. " " .. q(qemubin .. "/qemu-system-x86_64"))

        local host_flock = find_host_cmd("flock")
        if host_flock then
            local flock_stub = table.concat({
                "#!/bin/sh",
                "set -eu",
                "printf '%s\\n' \"$*\" >> \"$HOME/flock.log\"",
                "exec " .. q(host_flock) .. " \"$@\"",
                "",
            }, "\n")
            write_file(bin .. "/flock", flock_stub)
            exec_status("chmod +x -- " .. q(bin .. "/flock"))
        end

        local sock_cmd = ""
        local host_nc = find_host_cmd("nc")
        if host_nc then
            local probe_rc = exec_status(
                q(host_sh) .. " -c " .. q(
                    q(host_nc) .. " -l -U " .. q(tmp .. "/probe.sock") .. " >/dev/null 2>&1 & "
                    .. "p=$!; sleep 0.05; ok=1; if test -S " .. q(tmp .. "/probe.sock") .. "; then ok=0; fi; "
                    .. "kill $p 2>/dev/null || true; wait $p 2>/dev/null || true; rm -f " .. q(tmp .. "/probe.sock") .. "; exit $ok"
                )
            )
            if probe_rc == 0 then
                sock_cmd = q(host_nc) .. " -l -U \"$2\""
            end
        end
        if sock_cmd == "" then
            local host_socat = find_host_cmd("socat")
            if host_socat then
                sock_cmd = q(host_socat) .. " UNIX-LISTEN:\"$2\",fork /dev/null"
            end
        end
        if sock_cmd == "" then
            local host_perl = find_host_cmd("perl")
            if host_perl then
                sock_cmd = q(host_perl) .. " -MIO::Socket::UNIX -e 'my $s=IO::Socket::UNIX->new(Local=>$ARGV[0],Listen=>1)||die; sleep 30' \"$2\""
            end
        end

        local function write_stub(name, body)
            local path = bin .. "/" .. name
            write_file(path, "#!/bin/sh\nset -eu\n" .. body .. "\n")
            exec_status("chmod +x -- " .. q(path))
        end

        write_stub("curl", [[
printf '%s\n' "$*" >> "$HOME/curl.log"
out=""
url=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then
    out="$a"
    prev=""
    continue
  fi
  case "$a" in
    -o) prev="-o" ;;
    -*) ;;
    *) url="$a" ;;
  esac
done
clean_url="${url%%\?*}"
fname="${clean_url##*/}"
if [ -n "$out" ]; then
  if [ "${STUB_BAD_IMAGE:-0}" = "1" ]; then
    printf 'CORRUPT-IMAGE-BYTES\n' > "$out"
  else
    printf 'FAKE-IMAGE-%s\n' "$fname" > "$out"
  fi
  exit 0
fi
case "$fname" in
  *.sha512)
    target="${fname%.sha512}"
    h=$(printf 'FAKE-IMAGE-%s\n' "$target" | sha512sum | awk '{print $1}')
    printf '%s\n' "$h"
    ;;
  *.SHA256)
    target="${fname%.SHA256}"
    h=$(printf 'FAKE-IMAGE-%s\n' "$target" | sha256sum | awk '{print $1}')
    printf '%s  %s\n' "$h" "$target"
    ;;
  SHA512SUMS)
    target="debian-12-genericcloud-amd64.qcow2"
    h=$(printf 'FAKE-IMAGE-%s\n' "$target" | sha512sum | awk '{print $1}')
    dummy=$(printf 'other\n' | sha512sum | awk '{print $1}')
    printf '%s  debian-12-generic-amd64.qcow2\n' "$dummy"
    printf '%s  %s\n' "$h" "$target"
    ;;
  SHA256SUMS)
    target="ubuntu-24.04-minimal-cloudimg-amd64.img"
    h=$(printf 'FAKE-IMAGE-%s\n' "$target" | sha256sum | awk '{print $1}')
    printf '%s *%s\n' "$h" "$target"
    ;;
  *-CHECKSUM)
    target="Fedora-Cloud-Base-Generic-41-1.4.x86_64.qcow2"
    h=$(printf 'FAKE-IMAGE-%s\n' "$target" | sha256sum | awk '{print $1}')
    dummy=$(printf 'aarch64\n' | sha256sum | awk '{print $1}')
    printf '%sBEGIN PGP SIGNED MESSAGE%s\n' '-----' '-----'
    printf 'Hash: SHA256\n\n'
    printf '# %s: 432603136 bytes\n' "$target"
    printf 'SHA256 (%s) = %s\n' "$target" "$h"
    printf 'SHA256 (Fedora-Cloud-Base-Generic-41-1.4.aarch64.qcow2) = %s\n' "$dummy"
    printf '%sBEGIN PGP SIGNATURE%s\n' '-----' '-----'
    printf 'iQIzBAEBCAAdFiEE\n'
    printf '%sEND PGP SIGNATURE%s\n' '-----' '-----'
    ;;
  *)
    printf 'unknown checksum file: %s\n' "$fname" >&2
    exit 1
    ;;
esac
]])

        write_stub("qemu-img", [[
printf '%s\n' "$*" >> "$HOME/qemu-img.log"
sub="${1:-}"
shift || true
case "$sub" in
  info)
    target=""
    for a in "$@"; do
      case "$a" in
        -*) ;;
        *) target="$a" ;;
      esac
    done
    vsize="${STUB_VIRTUAL_SIZE:-2147483648}"
    bfile=""
    if [ -f "$target" ]; then
      bline=$(grep -m1 '^BACKING=' "$target" 2>/dev/null || true)
      if [ -n "$bline" ]; then
        bfile="${bline#BACKING=}"
      fi
    fi
    if [ -n "$bfile" ]; then
      printf '{"virtual-size":%s,"actual-size":1024,"format":"qcow2","backing-filename":"%s"}\n' "$vsize" "$bfile"
    else
      printf '{"virtual-size":%s,"actual-size":4096,"format":"qcow2"}\n' "$vsize"
    fi
    ;;
  convert)
    src=""
    dst=""
    skip_next=0
    for a in "$@"; do
      if [ "$skip_next" = "1" ]; then
        skip_next=0
        continue
      fi
      case "$a" in
        -O|-f) skip_next=1 ;;
        -*) ;;
        *)
          if [ -z "$src" ]; then
            src="$a"
          else
            dst="$a"
          fi
          ;;
      esac
    done
    cp -- "$src" "$dst"
    ;;
  create)
    backing=""
    dst=""
    sz=""
    skip_val=""
    for a in "$@"; do
      if [ -n "$skip_val" ]; then
        if [ "$skip_val" = "b" ]; then
          backing="$a"
        fi
        skip_val=""
        continue
      fi
      case "$a" in
        -b) skip_val="b" ;;
        -f|-F|-o) skip_val="other" ;;
        -*) ;;
        *)
          if [ -z "$dst" ]; then
            dst="$a"
          else
            sz="$a"
          fi
          ;;
      esac
    done
    {
      if [ -n "$backing" ]; then
        printf 'BACKING=%s\n' "$backing"
      fi
      if [ -n "$sz" ]; then
        printf 'SIZE=%s\n' "$sz"
      fi
    } > "$dst"
    ;;
  resize)
    exit 0
    ;;
  snapshot)
    op="${1:-}"
    shift || true
    case "$op" in
      -c)
        tag="${1:-}"
        shift || true
        if [ "${1:-}" = "--" ]; then shift || true; fi
        disk="${1:-}"
        printf '%s\n' "$tag" >> "${disk}.snaps"
        exit 0
        ;;
      -a)
        tag="${1:-}"
        shift || true
        if [ "${1:-}" = "--" ]; then shift || true; fi
        disk="${1:-}"
        if [ -f "${disk}.snaps" ] && grep -Fxq "$tag" "${disk}.snaps"; then
          exit 0
        fi
        printf 'snapshot not found: %s\n' "$tag" >&2
        exit 1
        ;;
      -d)
        tag="${1:-}"
        shift || true
        if [ "${1:-}" = "--" ]; then shift || true; fi
        disk="${1:-}"
        if [ -f "${disk}.snaps" ] && grep -Fxq "$tag" "${disk}.snaps"; then
          grep -Fxv "$tag" "${disk}.snaps" > "${disk}.snaps.tmp" || true
          mv "${disk}.snaps.tmp" "${disk}.snaps"
          exit 0
        fi
        printf 'snapshot not found: %s\n' "$tag" >&2
        exit 1
        ;;
      -l)
        if [ "${1:-}" = "--" ]; then shift || true; fi
        disk="${1:-}"
        printf 'Snapshot list:\n'
        printf 'ID        TAG               VM SIZE                DATE       VM CLOCK     ICOUNT\n'
        idx=1
        if [ -f "${disk}.snaps" ]; then
          while IFS= read -r s; do
            [ -z "$s" ] && continue
            printf '%-9s %-17s 0 B        2026-01-01 00:00:00 00:00:00.000          0\n' "$idx" "$s"
            idx=$((idx + 1))
          done < "${disk}.snaps"
        fi
        exit 0
        ;;
      *)
        exit 1
        ;;
    esac
    ;;
  *)
    exit 1
    ;;
esac
]])

        local qemu_stub = table.concat({
            "#!/bin/sh",
            "set -eu",
            "if [ \"${1:-}\" = \"-help\" ]; then",
            "  printf 'aio=io_uring\\n'",
            "  exit 0",
            "fi",
            "if [ \"${STUB_QEMU_FAIL:-0}\" = \"1\" ]; then",
            "  printf 'stub qemu failure\\n' >&2",
            "  exit 1",
            "fi",
            "printf '%s\\n' \"$*\" >> \"$HOME/qemu-calls.log\"",
            "vm_name=\"\"",
            "pidfile=\"\"",
            "qmp_sock=\"\"",
            "serial_file=\"\"",
            "display_mode=\"none\"",
            "has_accel_flag=0",
            "has_machine_accel=0",
            "prev=\"\"",
            "for a in \"$@\"; do",
            "  if [ -n \"$prev\" ]; then",
            "    case \"$prev\" in",
            "      -name) vm_name=\"$a\" ;;",
            "      -pidfile) pidfile=\"$a\" ;;",
            "      -display) display_mode=\"$a\" ;;",
            "      -accel) has_accel_flag=1 ;;",
            "      -machine)",
            "        case \"$a\" in",
            "          *accel=*) has_machine_accel=1 ;;",
            "        esac",
            "        ;;",
            "      -serial)",
            "        case \"$a\" in",
            "          file:*) serial_file=\"${a#file:}\" ;;",
            "        esac",
            "        ;;",
            "      -qmp)",
            "        case \"$a\" in",
            "          unix:*,*)",
            "            rest=\"${a#unix:}\"",
            "            qmp_sock=\"${rest%%,*}\"",
            "            ;;",
            "          unix:*)",
            "            qmp_sock=\"${a#unix:}\"",
            "            ;;",
            "        esac",
            "        ;;",
            "    esac",
            "    prev=\"\"",
            "    continue",
            "  fi",
            "  case \"$a\" in",
            "    -name|-pidfile|-qmp|-serial|-display|-accel|-machine) prev=\"$a\" ;;",
            "  esac",
            "done",
            "if [ \"$has_accel_flag\" = \"1\" ] && [ \"$has_machine_accel\" = \"1\" ]; then",
            "  printf 'qemu-system-x86_64: The -accel and \"-machine accel=\" options are incompatible\\n' >&2",
            "  exit 1",
            "fi",
            "if [ -n \"$vm_name\" ]; then",
            "  printf '%s\\n' \"$@\" > \"$HOME/${vm_name}.args\"",
            "fi",
            "if [ -n \"$serial_file\" ]; then",
            "  printf 'stub serial log for %s\\n' \"$vm_name\" >> \"$serial_file\"",
            "fi",
            "if [ \"$display_mode\" = \"console\" ]; then",
            "  exit 0",
            "fi",
            "qmp_mode=\"${STUB_QMP_MODE:-socket}\"",
            "sock_arg=\"\"",
            "if [ \"$qmp_mode\" = \"socket\" ] && [ -n \"$qmp_sock\" ]; then",
            "  sock_arg=\"$qmp_sock\"",
            "fi",
            q(qemubin .. "/qemu-system-x86_64") .. " -c " .. q(
                "qmp_pid=''; "
                .. "if [ -n \"${2:-}\" ]; then "
                .. (sock_cmd ~= "" and (sock_cmd .. " >/dev/null 2>&1 & qmp_pid=$!; ") or "true; ")
                .. "fi; "
                .. "trap 'kill $cpid $qmp_pid 2>/dev/null || true; exit 0' TERM INT; "
                .. "sleep 30 & cpid=$!; wait $cpid; "
                .. "kill $qmp_pid 2>/dev/null || true; true"
            ) .. " \"$vm_name\" \"${vm_name}\" \"$sock_arg\" </dev/null >/dev/null 2>&1 &",
            "child_pid=$!",
            "if [ -n \"$pidfile\" ]; then",
            "  printf '%s\\n' \"$child_pid\" > \"$pidfile\"",
            "fi",
            "if [ -n \"$sock_arg\" ]; then",
            "  i=0",
            "  while [ $i -lt 20 ]; do",
            "    if test -S \"$sock_arg\"; then",
            "      break",
            "    fi",
            "    sleep 0.02",
            "    i=$((i + 1))",
            "  done",
            "fi",
            "exit 0",
            "",
        }, "\n")
        write_file(bin .. "/qemu-system-x86_64", qemu_stub)
        exec_status("chmod +x -- " .. q(bin .. "/qemu-system-x86_64"))

        write_stub("ssh-keygen", [[
printf '%s\n' "$*" >> "$HOME/ssh-keygen.log"
if [ "${STUB_SSH_KEYGEN_FAIL:-0}" = "1" ]; then
  exit 1
fi
keyfile=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-f" ]; then
    keyfile="$a"
    prev=""
    continue
  fi
  if [ "$a" = "-f" ]; then
    prev="-f"
  fi
done
if [ -z "$keyfile" ]; then
  exit 1
fi
printf 'PRIVATE-STUB-KEY\n' > "$keyfile"
printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIStubTestKey kaze@host\n' > "${keyfile}.pub"
]])

        write_stub("ssh", [[
printf '%s\n' "$*" >> "$HOME/ssh.log"
if [ "${STUB_SSH_FAIL:-0}" = "1" ]; then
  exit 255
fi
port=""
prev=""
target=""
cmd=""
for a in "$@"; do
  if [ -n "$target" ]; then
    if [ -z "$cmd" ]; then
      cmd="$a"
    else
      cmd="$cmd $a"
    fi
    continue
  fi
  if [ -n "$prev" ]; then
    if [ "$prev" = "-p" ]; then
      port="$a"
    fi
    prev=""
    continue
  fi
  case "$a" in
    -i|-p|-o) prev="$a" ;;
    -*) ;;
    *) target="$a" ;;
  esac
done
case "$cmd" in
  *poweroff*)
    printf '%s\n' "$cmd" >> "$HOME/ssh-poweroff.log"
    if [ "${STUB_SSH_IGNORE_POWEROFF:-0}" = "1" ]; then
      exit 0
    fi
    for m in "$XDG_DATA_HOME"/kaze/vm/instances/*/meta.json; do
      [ -f "$m" ] || continue
      if grep -Eq "\"ssh_port\":[ \t]*${port}([^0-9]|$)" "$m"; then
        idir=$(dirname -- "$m")
        if [ -f "$idir/vm.pid" ]; then
          vpid=$(cat -- "$idir/vm.pid")
          kill -TERM "$vpid" 2>/dev/null || true
        fi
      fi
    done
    exit 0
    ;;
  *cloud-init*)
    if [ "${STUB_COLD_PROBE_FLAP:-0}" = "1" ]; then
      n=0
      if [ -f "$HOME/ssh-probe-cold.count" ]; then
        n=$(cat -- "$HOME/ssh-probe-cold.count")
      fi
      n=$((n + 1))
      printf '%s\n' "$n" > "$HOME/ssh-probe-cold.count"
      if [ "$n" = "2" ]; then
        printf '%s:fail\n' "$n" >> "$HOME/ssh-probe-cold.seq"
        exit 255
      fi
      printf '%s:pass\n' "$n" >> "$HOME/ssh-probe-cold.seq"
    fi
    exit 0
    ;;
  true)
    exit 0
    ;;
  *)
    printf 'EXEC:%s\n' "$cmd"
    exit "${STUB_EXEC_RC:-0}"
    ;;
esac
]])

        write_stub("xorriso", [[
printf '%s\n' "$*" >> "$HOME/xorriso.log"
out=""
src=""
prev=""
for a in "$@"; do
  if [ "$prev" = "-o" ]; then
    out="$a"
    prev=""
    continue
  fi
  case "$a" in
    -o) prev="-o" ;;
    -as|-V)
      if [ "$a" = "-V" ]; then
        prev="-V"
      fi
      ;;
    -*) ;;
    mkisofs) ;;
    *)
      if [ "$prev" = "-V" ]; then
        prev=""
      else
        src="$a"
      fi
      ;;
  esac
done
if [ -z "$out" ] || [ -z "$src" ]; then
  exit 1
fi
test -f "$src/meta-data"
test -f "$src/user-data"
test -f "$src/network-config"
mkdir -p "$HOME/last-seed"
cp -- "$src/meta-data" "$src/user-data" "$src/network-config" "$HOME/last-seed/"
printf 'ISO9660-CIDATA\n' > "$out"
]])

        write_stub("mkfs.vfat", [[
printf '%s\n' "$*" >> "$HOME/mkfs_vfat.log"
exit 0
]])

        write_stub("mcopy", [[
printf 'MTOOLS_SKIP_CHECK=%s %s\n' "${MTOOLS_SKIP_CHECK:-}" "$*" >> "$HOME/mcopy.log"
exit 0
]])

        write_stub("nc", [[
if [ "${1:-}" = "-h" ]; then
  printf 'usage: nc [-46CDdFhklNnrStUuvZz] [-q seconds] [-w timeout] [-U]\n'
  exit 0
fi
payload=$(cat)
printf 'ARGS:%s|PAYLOAD:%s\n' "$*" "$payload" >> "$HOME/nc.log"
sock=""
for a in "$@"; do
  sock="$a"
done
if [ "${STUB_QMP_IGNORE:-0}" != "1" ] && printf '%s' "$payload" | grep -q 'system_powerdown'; then
  if [ -n "$sock" ]; then
    idir=$(dirname -- "$sock")
    if [ -f "$idir/vm.pid" ]; then
      vpid=$(cat -- "$idir/vm.pid")
      kill -TERM "$vpid" 2>/dev/null || true
    fi
  fi
fi
exit 0
]])

        write_stub("ss", [[
if [ -f "$HOME/busy-ports" ]; then
  while IFS= read -r bp; do
    [ -n "$bp" ] && printf 'LISTEN 0 128 127.0.0.1:%s 0.0.0.0:*\n' "$bp"
  done < "$HOME/busy-ports"
fi
]])

        write_stub("kaze-shell", [[
case "${1:-}" in
  dmenu)
    cat > "$HOME/dmenu-offered.txt"
    if [ "${STUB_DMENU_FAIL:-0}" = "1" ]; then
      exit 2
    fi
    if [ -n "${STUB_DMENU_CHOICE:-}" ]; then
      printf '%s\n' "$STUB_DMENU_CHOICE"
    fi
    ;;
  msg)
    printf '%s\n' "$*" >> "$HOME/kshell-msg.log"
    ;;
esac
]])

        write_stub("kaze-footclient", [[
printf '%s\n' "$*" >> "$HOME/footclient.log"
]])

        local base_env = string.format(
            "env -i HOME=%s XDG_CACHE_HOME=%s XDG_DATA_HOME=%s XDG_CONFIG_HOME=%s XDG_RUNTIME_DIR=%s KAZE_VM_KVM_PATH=%s KAZE_VM_CAPS_FILE=%s PATH=%s",
            q(home), q(cache), q(data), q(cfg), q(runtime), q(kvm_dev), q(caps_file), q(bin)
        )

        local function run_vm(args, extra_env)
            local cmd = base_env
            if extra_env and extra_env ~= "" then
                cmd = cmd .. " " .. extra_env
            end
            cmd = cmd .. " " .. q(repo_dir .. "/bin/kaze-vm")
            if args and args ~= "" then
                cmd = cmd .. " " .. args
            end
            return capture_status(cmd .. " 2>&1")
        end

        local ctx = {
            tmp = tmp,
            home = home,
            cache = cache,
            data = data,
            cfg = cfg,
            runtime = runtime,
            bin = bin,
            kvm_dev = kvm_dev,
            caps_file = caps_file,
            images_dir = cache .. "/kaze/vm/images",
            instances_dir = data .. "/kaze/vm/instances",
            data_dir = data .. "/kaze/vm",
            run = run_vm,
        }

        local ok, err = pcall(fn, ctx)
        exec_status(
            q(host_sh) .. " -c " .. q(
                "for pf in " .. q(data .. "/kaze/vm/instances") .. "/*/vm.pid; do "
                .. "[ -f \"$pf\" ] || continue; "
                .. "p=$(cat -- \"$pf\" 2>/dev/null || true); "
                .. "if [ -n \"$p\" ]; then kill -TERM \"$p\" 2>/dev/null || true; sleep 0.05; kill -KILL \"$p\" 2>/dev/null || true; fi; "
                .. "done"
            )
        )
        exec_status("rm -rf -- " .. q(tmp))
        if not ok then
            error(err, 0)
        end
    end

    test("kaze-vm CLI: --help and flag-conflict / invalid-arg matrix", function()
        with_vm_sandbox(function(sb)
            for _, args in ipairs({
                "",
                "-h",
                "--help",
                "up --help",
                "create --help",
                "start --help",
                "stop --help",
                "rm --help",
                "list --help",
                "images --help",
                "doctor --help",
                "ssh --help",
                "exec --help",
            }) do
                local out, rc = sb.run(args)
                assert_eq(rc, 0, "help exit 0 for: " .. args)
                assert_contains(out, "Usage: kaze-vm", "help output for: " .. args)
            end

            local hex64 = string.rep("a", 64)
            local hex128 = string.rep("b", 128)
            local bad_cases = {
                "unknown-subcommand",
                "up box1 --no-such-flag",
                "create box1 --no-such-flag",
                "start box1 --no-such-flag",
                "stop box1 --no-such-flag",
                "rm box1 --no-such-flag",
                "list --no-such-flag",
                "doctor --no-such-flag",
                "images bogus",
                "up box1 --ssh --json",
                "up box1 --ssh --no-wait",
                "start box1 --ssh --json",
                "start box1 --ssh --no-wait",
                "up box1 --display console --no-wait",
                "up box1 --display console --ssh",
                "start box1 --display console --no-wait",
                "start box1 --display console --ssh",
                "up box1 --uefi --bios",
                "up box1 --uefi --machine microvm",
                "up box1 --wait --no-wait",
                "up box1 --sha256 " .. hex64 .. " --sha512 " .. hex128,
                "up box1 --image /tmp/a.qcow2 --url https://example.invalid/a.qcow2",
                "create box1 --ssh",
                "create box1 --no-wait",
                "create box1 --display none",
                "create box1 --reseed",
                "create box1 --tcg",
                "start box1 --distro alpine",
                "start box1 --cpus 2",
                "start box1 --mem 512",
                "start box1 --disk 4G",
                "exec box1",
                "exec box1 --",
                "create .",
                "create ..",
                "create a/b",
                "create -leading",
                "create 'has space'",
            }
            for i = 1, #bad_cases do
                local _, rc = sb.run(bad_cases[i])
                assert_eq(rc, 2, "expected exit 2 for: " .. bad_cases[i])
            end

            local _, small_rc = sb.run("create smallbox --distro alpine --disk 2G", "STUB_VIRTUAL_SIZE=4294967296")
            assert_eq(small_rc, 2, "explicit --disk smaller than backing virtual-size must exit 2")
            assert_true(not fs.file_exists(sb.instances_dir .. "/smallbox/meta.json"), "failed create leaves no instance")

            local _, clamp_rc = sb.run("create clampbox --distro custom --url https://example.invalid/clamp.qcow2", "STUB_VIRTUAL_SIZE=12884901888")
            assert_eq(clamp_rc, 0, "default --disk smaller than backing virtual-size clamps up")
            local clamp_meta = json.decode(assert(read_file(sb.instances_dir .. "/clampbox/meta.json")))
            assert_eq(clamp_meta.disk_size, "12G")
        end)
    end)

    test("kaze-vm E2E: multi-distro lifecycle, caching, CoW, seeds, QMP/SSH stop, and image refs", function()
        with_vm_sandbox(function(sb)
            local list_empty, rc_le = sb.run("list --json")
            assert_eq(rc_le, 0)
            assert_eq(list_empty, '{"vms":[]}\n')

            local imgs_empty, rc_ie = sb.run("images list --json")
            assert_eq(rc_ie, 0)
            assert_eq(imgs_empty, '{"images":[]}\n')

            local distros = { "alpine", "arch", "debian", "ubuntu", "fedora" }
            local image_keys = {}
            for i = 1, #distros do
                local d = distros[i]
                local vm_name = "box-" .. d
                local up_out, up_rc = sb.run("up " .. vm_name .. " --distro " .. d .. " --json")
                assert_eq(up_rc, 0, "up failed for " .. d .. ": " .. up_out)
                local up_info = json.decode(up_out)
                assert_eq(up_info.name, vm_name)
                assert_eq(up_info.distro, d)
                assert_eq(up_info.state, "running")
                assert_eq(up_info.seeded, true)
                assert_true(up_info.ssh_port >= 22300 and up_info.ssh_port ~= 22222)
                image_keys[d] = up_info.image_key

                local key_mode = file_mode(sb.data_dir .. "/id_ed25519")
                assert_eq(key_mode, "600", "ssh private key must be 0600")
                local img_mode = file_mode(sb.images_dir .. "/" .. up_info.image_key .. ".qcow2")
                assert_eq(img_mode, "444", "cached backing image must be 0444")

                local first_args = assert(read_file(sb.home .. "/kaze-vm-" .. vm_name .. ".args"))
                assert_contains(first_args, "id=seed0", "first boot attaches seed0 for " .. d)
                assert_contains(first_args, "romfile=", "q35 skips PXE rom for " .. d)
                assert_contains(first_args, "hostfwd=tcp:127.0.0.1:" .. tostring(up_info.ssh_port) .. "-:22")
                if d == "fedora" then
                    assert_contains(first_args, "OVMF_CODE.fd", "fedora uses UEFI")
                    assert_contains(first_args, sb.instances_dir .. "/" .. vm_name .. "/OVMF_VARS.fd")
                end

                local list_out, list_rc = sb.run("list --json")
                assert_eq(list_rc, 0)
                local list_tbl = json.decode(list_out)
                assert_eq(#list_tbl.vms, 1)
                assert_eq(list_tbl.vms[1].name, vm_name)
                assert_eq(list_tbl.vms[1].state, "running")

                local exec_out, exec_rc = sb.run("exec " .. vm_name .. " -- uname -a")
                assert_eq(exec_rc, 0)
                assert_contains(exec_out, "EXEC:uname -a\n")

                local _, rc_prop = sb.run("exec " .. vm_name .. " -- false", "STUB_EXEC_RC=42")
                assert_eq(rc_prop, 42, "exec must propagate exit code")

                local _, mismatch_rc = sb.run("up " .. vm_name .. " --cpus 4")
                assert_eq(mismatch_rc, 2, "up with differing config must exit 2")

                local _, rm_busy_rc = sb.run("rm " .. vm_name)
                assert_true(rm_busy_rc ~= 0, "rm must refuse running VM without --force")

                local _, img_busy_rc = sb.run("images rm " .. up_info.image_key)
                assert_true(img_busy_rc ~= 0, "images rm must refuse referenced backing image")

                local stop_out, stop_rc = sb.run("stop " .. vm_name .. " --json")
                assert_eq(stop_rc, 0, "stop failed for " .. d .. ": " .. stop_out)
                assert_eq(json.decode(stop_out).state, "stopped")

                local start_out, start_rc = sb.run("start " .. vm_name .. " --json")
                assert_eq(start_rc, 0, "start failed for " .. d .. ": " .. start_out)
                local start_info = json.decode(start_out)
                assert_eq(start_info.state, "running")
                local second_args = assert(read_file(sb.home .. "/kaze-vm-" .. vm_name .. ".args"))
                assert_true(not second_args:find("id=seed0", 1, true), "seeded VM omits seed0 on subsequent start")

                local _, reseed_stop_rc = sb.run("stop " .. vm_name)
                assert_eq(reseed_stop_rc, 0)
                local _, reseed_rc = sb.run("start " .. vm_name .. " --reseed")
                assert_eq(reseed_rc, 0)
                local reseed_args = assert(read_file(sb.home .. "/kaze-vm-" .. vm_name .. ".args"))
                assert_contains(reseed_args, "id=seed0", "--reseed reattaches seed0")

                local _, rm_force_rc = sb.run("rm " .. vm_name .. " --force")
                assert_eq(rm_force_rc, 0)
                assert_true(not fs.file_exists(sb.instances_dir .. "/" .. vm_name .. "/meta.json"), "rm --force removes instance")
                assert_true(fs.file_exists(sb.images_dir .. "/" .. up_info.image_key .. ".qcow2"), "rm preserves cached image")
            end

            local curl_log = assert(read_file(sb.home .. "/curl.log"))
            local before_curl_len = #curl_log
            local _, reuse_rc = sb.run("create alpine-2 --distro alpine")
            assert_eq(reuse_rc, 0)
            local after_curl_log = assert(read_file(sb.home .. "/curl.log"))
            assert_eq(#after_curl_log, before_curl_len, "second alpine VM must incur zero re-download")
            local alpine2_meta = json.decode(assert(read_file(sb.instances_dir .. "/alpine-2/meta.json")))
            assert_eq(alpine2_meta.image_key, image_keys["alpine"])

            local qimg_log = assert(read_file(sb.home .. "/qemu-img.log"))
            assert_contains(qimg_log, "create -q -f qcow2 -F qcow2 -b ")
            local xor_log = assert(read_file(sb.home .. "/xorriso.log"))
            assert_contains(xor_log, "-as mkisofs")
            assert_contains(xor_log, "-V cidata -J -R")
            local flock_log = assert(read_file(sb.home .. "/flock.log"))
            assert_contains(flock_log, "--close -E 75")
            local ssh_log = assert(read_file(sb.home .. "/ssh.log"))
            assert_contains(ssh_log, "StrictHostKeyChecking=no")
            assert_contains(ssh_log, "UserKnownHostsFile=/dev/null")
            assert_contains(ssh_log, "BatchMode=yes")
            local nc_log = assert(read_file(sb.home .. "/nc.log"))
            assert_contains(nc_log, "qmp_capabilities")
            assert_contains(nc_log, "system_powerdown")

            local custom_raw = sb.tmp .. "/custom-disk.raw"
            write_file(custom_raw, "CUSTOM-RAW-IMAGE\n")
            local before_custom_curl = #(assert(read_file(sb.home .. "/curl.log")))
            local cust_out, cust_rc = sb.run("up box-custom --distro custom --image " .. fs.shell_quote(custom_raw) .. " --json")
            assert_eq(cust_rc, 0, "custom --image up failed: " .. cust_out)
            assert_eq(#(assert(read_file(sb.home .. "/curl.log"))), before_custom_curl, "custom --image must not invoke curl")
            local _, cust_stop_rc = sb.run("stop box-custom", "STUB_QMP_MODE=none")
            assert_eq(cust_stop_rc, 0)

            local _, no_qmp_start = sb.run("create fb-box --distro alpine")
            assert_eq(no_qmp_start, 0)
            local _, fb_up = sb.run("start fb-box", "STUB_QMP_MODE=none")
            assert_eq(fb_up, 0)
            local _, fb_stop = sb.run("stop fb-box --timeout 5")
            assert_eq(fb_stop, 0)
            local ssh_po = assert(read_file(sb.home .. "/ssh-poweroff.log"))
            assert_contains(ssh_po, "poweroff")

            os.remove(sb.bin .. "/xorriso")
            local _, vfat_rc = sb.run("create vfat-box --distro alpine")
            assert_eq(vfat_rc, 0, "mkfs.vfat + mcopy fallback must succeed without xorriso")
            assert_true(fs.file_exists(sb.instances_dir .. "/vfat-box/seed.img"))
            assert_true(not fs.file_exists(sb.instances_dir .. "/vfat-box/seed.iso"))
            assert_contains(assert(read_file(sb.home .. "/mkfs_vfat.log")), "-n cidata")
            local mcopy_log = assert(read_file(sb.home .. "/mcopy.log"))
            assert_contains(mcopy_log, "MTOOLS_SKIP_CHECK=1")
            assert_contains(mcopy_log, "meta-data")
            assert_contains(mcopy_log, "user-data")
            assert_contains(mcopy_log, "network-config")

            write_file(sb.images_dir .. "/.tmp-stale.qcow2", "stale")
            local prune_out, prune_rc = sb.run("images prune --json")
            assert_eq(prune_rc, 0, "images prune failed: " .. prune_out)
            local prune_info = json.decode(prune_out)
            assert_eq(prune_info.removed_tmp, 1)
            assert_true(fs.file_exists(sb.images_dir .. "/" .. image_keys["alpine"] .. ".qcow2"), "prune preserves referenced alpine backing image")

            local _, rm_a2 = sb.run("rm alpine-2")
            assert_eq(rm_a2, 0)
            local _, rm_fb = sb.run("rm fb-box")
            assert_eq(rm_fb, 0)
            local _, rm_vf = sb.run("rm vfat-box")
            assert_eq(rm_vf, 0)
            local _, rm_cu = sb.run("rm box-custom")
            assert_eq(rm_cu, 0)

            local _, img_rm_rc = sb.run("images rm " .. image_keys["alpine"])
            assert_eq(img_rm_rc, 0, "unreferenced image rm succeeds")
            assert_true(not fs.file_exists(sb.images_dir .. "/" .. image_keys["alpine"] .. ".qcow2"))
        end)
    end)

    test("kaze-vm resilience: checksum mismatch, missing /dev/kvm vs --tcg, stale pid, busy port, --menu, --force stop", function()
        with_vm_sandbox(function(sb)
            local _, ok_seed = sb.run("create good-arch --distro arch")
            assert_eq(ok_seed, 0)
            local good_arch_key = json.decode(assert(read_file(sb.instances_dir .. "/good-arch/meta.json"))).image_key

            local bad_out, bad_rc = sb.run("create bad-alp --distro alpine", "STUB_BAD_IMAGE=1")
            assert_true(bad_rc ~= 0, "checksum mismatch must fail")
            assert_contains(bad_out, "checksum mismatch")
            assert_true(not fs.file_exists(sb.instances_dir .. "/bad-alp/meta.json"))
            assert_true(fs.file_exists(sb.images_dir .. "/" .. good_arch_key .. ".qcow2"), "existing cache untouched")
            local img_listing = capture_status("ls -1A -- " .. fs.shell_quote(sb.images_dir))
            assert_true(not img_listing:find("%.tmp%-", 1, false), "failed checksum leaves no temp files")
            assert_true(not img_listing:find("alpine%-[0-9a-f]+%.qcow2", 1, false), "failed checksum writes no alpine qcow2 cache")
            assert_true(not img_listing:find("alpine%-[0-9a-f]+%.meta%.json", 1, false), "failed checksum writes no alpine meta cache")

            local doc_nokvm, doc_rc = sb.run("doctor --json", "KAZE_VM_KVM_PATH=/nonexistent/kvm")
            assert_eq(doc_rc, 0)
            local doc_tbl = json.decode(doc_nokvm)
            assert_eq(doc_tbl.host_caps.kvm, false)
            assert_eq(doc_tbl.ok, false)

            local nokvm_out, nokvm_rc = sb.run("start good-arch", "KAZE_VM_KVM_PATH=/nonexistent/kvm")
            assert_true(nokvm_rc ~= 0, "start without /dev/kvm and without --tcg must fail fast")
            assert_contains(nokvm_out, "KVM")

            local tcg_out, tcg_rc = sb.run("start good-arch --tcg --json", "KAZE_VM_KVM_PATH=/nonexistent/kvm")
            assert_eq(tcg_rc, 0, "start --tcg must succeed without KVM: " .. tcg_out)
            local tcg_args = assert(read_file(sb.home .. "/kaze-vm-good-arch.args"))
            assert_contains(tcg_args, "-accel\ntcg\n")
            assert_contains(tcg_args, "-cpu\nmax\n")

            local _, stop_tcg = sb.run("stop good-arch")
            assert_eq(stop_tcg, 0)

            local sp_proc = assert(io.popen("sleep 20 >/dev/null 2>&1 & echo $!", "r"))
            local unrelated_pid = (sp_proc:read("*l") or ""):gsub("%s+", "")
            sp_proc:close()
            assert_true(pid_alive(unrelated_pid), "unrelated sleep process started")

            local ok_stale, err_stale = pcall(function()
                write_file(sb.instances_dir .. "/good-arch/vm.pid", unrelated_pid .. "\n")
                local list_out, list_rc = sb.run("list --json")
                assert_eq(list_rc, 0)
                local list_tbl = json.decode(list_out)
                assert_eq(list_tbl.vms[1].state, "stopped", "stale unrelated pid reported as stopped")
                assert_true(pid_alive(unrelated_pid), "list must not kill unrelated pid")
                assert_true(not fs.file_exists(sb.instances_dir .. "/good-arch/vm.pid"), "stale vm.pid removed")

                local meta_before = json.decode(assert(read_file(sb.instances_dir .. "/good-arch/meta.json")))
                write_file(sb.home .. "/busy-ports", tostring(meta_before.ssh_port) .. "\n")
                local start_realloc, realloc_rc = sb.run("start good-arch --json")
                assert_eq(realloc_rc, 0, "start with busy ssh_port must reallocate: " .. start_realloc)
                local meta_after = json.decode(assert(read_file(sb.instances_dir .. "/good-arch/meta.json")))
                assert_true(meta_after.ssh_port ~= meta_before.ssh_port, "ssh_port reallocated in meta.json")
                assert_true(meta_after.ssh_port >= 22300 and meta_after.ssh_port ~= 22222)
                local realloc_args = assert(read_file(sb.home .. "/kaze-vm-good-arch.args"))
                assert_contains(realloc_args, "hostfwd=tcp:127.0.0.1:" .. tostring(meta_after.ssh_port) .. "-:22")
                assert_true(pid_alive(unrelated_pid), "unrelated pid remains untouched after start")
            end)
            exec_status("kill -TERM " .. unrelated_pid .. " >/dev/null 2>&1 || true")
            wait_pid_dead(unrelated_pid, 20)
            if not ok_stale then
                error(err_stale, 0)
            end

            local _, fail_stop_rc = sb.run("stop good-arch --timeout 1", "STUB_QMP_IGNORE=1 STUB_SSH_IGNORE_POWEROFF=1")
            assert_true(fail_stop_rc ~= 0, "stop without --force fails on timeout when guest ignores shutdown")
            local _, force_stop_rc = sb.run("stop good-arch --timeout 1 --force", "STUB_QMP_IGNORE=1 STUB_SSH_IGNORE_POWEROFF=1")
            assert_eq(force_stop_rc, 0, "stop --force kills unresponsive VM")
            assert_true(not fs.file_exists(sb.instances_dir .. "/good-arch/vm.pid"))

            local _, menu_cancel_rc = sb.run("--menu", "STUB_DMENU_CHOICE=''")
            assert_eq(menu_cancel_rc, 0, "--menu cancel returns 0")
            local offered = assert(read_file(sb.home .. "/dmenu-offered.txt"))
            assert_contains(offered, "[stopped] good-arch (arch) - start\n")
            assert_contains(offered, "ssh: good-arch (arch, start + ssh)\n")
            assert_contains(offered, "rm: good-arch (arch)\n")
            assert_contains(offered, "new: alpine (")
            assert_contains(offered, "launch: alpine (terminal + ssh)\n")
            assert_contains(offered, "hub: Virtual Machines (kaze-shell)\n")

            local _, menu_fail_rc = sb.run("--menu", "STUB_DMENU_FAIL=1")
            assert_eq(menu_fail_rc, 1, "--menu dmenu failure returns 1")

            local _, menu_bogus_rc = sb.run("--menu", "STUB_DMENU_CHOICE='bogus; echo pwned'")
            assert_eq(menu_bogus_rc, 1, "--menu rejects unoffered choice")

            local _, menu_start_rc = sb.run("--menu", "STUB_DMENU_CHOICE='[stopped] good-arch (arch) - start'")
            assert_eq(menu_start_rc, 0, "--menu start launches selected VM")
            local list_after_menu = json.decode(assert(sb.run("list --json")))
            assert_eq(list_after_menu.vms[1].state, "running")
            local msg_log = assert(read_file(sb.home .. "/kshell-msg.log"))
            assert_contains(msg_log, "msg vm-status 1 good-arch")
            assert_contains(msg_log, "msg island-activity vm ")
            assert_contains(msg_log, "msg notification-show VM Ready ")

            local _, ssh_win_rc = sb.run("ssh-window good-arch")
            assert_eq(ssh_win_rc, 0, "ssh-window launches detached Foot window")
            local _, up_win_rc = sb.run("up-window auto --distro alpine --cpus 2 --mem 1024 --disk 12G")
            assert_eq(up_win_rc, 0, "up-window auto launches detached Foot window")
            local _, doc_win_rc = sb.run("doctor-window")
            assert_eq(doc_win_rc, 0, "doctor-window launches detached Foot window")
            local fc_log = nil
            for _ = 1, 30 do
                local cur = read_file(sb.home .. "/footclient.log")
                if cur and cur:find("VM Doctor", 1, true) then
                    fc_log = cur
                    break
                end
                exec_status("sleep 0.05 >/dev/null 2>&1 || sleep 1")
            end
            assert_true(fc_log ~= nil, "footclient.log received all window launches")
            assert_contains(fc_log, "-a kaze-vm-ssh -T VM: good-arch")
            assert_contains(fc_log, "-a kaze-vm-ssh -T VM: alpine")
            assert_contains(fc_log, "-a kaze-vm-tui -T VM Doctor")

            local _, menu_stop_rc = sb.run("--menu")
            assert_eq(menu_stop_rc, 0)
            local offered_running = assert(read_file(sb.home .. "/dmenu-offered.txt"))
            local running_line = offered_running:match("(%[running%] good%-arch[^\n]+)")
            assert_true(running_line ~= nil, "running VM offered in menu")
            assert_contains(offered_running, "ssh: good-arch (arch, port ")
            local _, stop_via_menu = sb.run("--menu", "STUB_DMENU_CHOICE=" .. fs.shell_quote(running_line))
            assert_eq(stop_via_menu, 0, "--menu stop shuts down selected VM")
            local list_stopped = json.decode(assert(sb.run("list --json")))
            assert_eq(list_stopped.vms[1].state, "stopped")
            local msg_log_stopped = assert(read_file(sb.home .. "/kshell-msg.log"))
            assert_contains(msg_log_stopped, "msg vm-status 0")
            assert_contains(msg_log_stopped, "msg island-clear vm")
            assert_contains(msg_log_stopped, "msg notification-show VM Stopped good-arch")

            os.remove(sb.home .. "/footclient.log")
            local _, stopped_ssh_rc = sb.run("ssh-window good-arch")
            assert_eq(stopped_ssh_rc, 0, "ssh-window on stopped VM launches detached Foot window")
            local stopped_fc_log = nil
            for _ = 1, 30 do
                local cur = read_file(sb.home .. "/footclient.log")
                if cur and cur:find("VM: good-arch", 1, true) then
                    stopped_fc_log = cur
                    break
                end
                exec_status("sleep 0.05 >/dev/null 2>&1 || sleep 1")
            end
            assert_true(stopped_fc_log ~= nil, "footclient.log recorded stopped-VM ssh-window")
            assert_contains(stopped_fc_log, "Starting VM first")
            assert_contains(stopped_fc_log, "start 'good-arch' --notify")
            assert_contains(stopped_fc_log, "ssh 'good-arch'")
            assert_contains(stopped_fc_log, "-- /bin/sh -c")

            local _, flap_create = sb.run("create flap-alp --distro alpine")
            assert_eq(flap_create, 0)
            local flap_out, flap_rc = sb.run("start flap-alp --timeout 10 --json", "STUB_COLD_PROBE_FLAP=1")
            assert_eq(flap_rc, 0, "cold-boot confirming probe recovers from sshd reload reset: " .. flap_out)
            local flap_seq = assert(read_file(sb.home .. "/ssh-probe-cold.seq"))
            assert_eq(flap_seq, "1:pass\n2:fail\n3:pass\n4:pass\n", "must reset confirmation count and require two consecutive passes")
            assert_eq(json.decode(flap_out).seeded, true)
            local _, flap_stop = sb.run("stop flap-alp")
            assert_eq(flap_stop, 0)

            local _, fw_start = sb.run("start flap-alp --forward 8080:80 --forward 9090:90 --no-wait --json")
            assert_eq(fw_start, 0, "start accepts repeatable --forward without explicit_creation rejection")
            local qlog = assert(read_file(sb.home .. "/qemu-calls.log"))
            assert_contains(qlog, "hostfwd=tcp:127.0.0.1:8080-:80,hostfwd=tcp:127.0.0.1:9090-:90")

            local fw_list_out, fw_list_rc = sb.run("list --json")
            assert_eq(fw_list_rc, 0, fw_list_out)
            local fw_found = false
            for _, item in ipairs(json.decode(fw_list_out).vms or {}) do
                if item.name == "flap-alp" then
                    fw_found = true
                    assert_eq(type(item.port_forwards), "table")
                    assert_eq(#item.port_forwards, 2)
                    assert_eq(item.port_forwards[1], "8080:80")
                    assert_eq(item.port_forwards[2], "9090:90")
                end
            end
            assert_true(fw_found, "list --json exposes port_forwards for flap-alp")

            local sbw_help_out, sbw_help_rc = sb.run("sandbox-window --help")
            assert_eq(sbw_help_rc, 0)
            assert_contains(sbw_help_out, "Usage: kaze-vm sandbox-window")
            local _, sbw_bad_rc = sb.run("sandbox-window bogus-distro")
            assert_eq(sbw_bad_rc, 2)
            os.remove(sb.home .. "/footclient.log")
            local _, sbw_rc = sb.run("sandbox-window alpine --cpus 2 --mem 1024 --disk 12G")
            assert_eq(sbw_rc, 0)
            local sbw_log = nil
            for _ = 1, 20 do
                local cur = read_file(sb.home .. "/footclient.log")
                if cur and cur:find("Sandbox: alpine", 1, true) then
                    sbw_log = cur
                    break
                end
                exec_status("sleep 0.05 >/dev/null 2>&1 || sleep 1")
            end
            assert_true(sbw_log ~= nil, "footclient.log recorded sandbox-window")
            assert_contains(sbw_log, "sandbox 'alpine' '--cpus' '2' '--mem' '1024' '--disk' '12G'")

            local live_snap_out, live_snap_rc = sb.run("snapshot save flap-alp live1")
            assert_eq(live_snap_rc, 1, "snapshot save must refuse running VM: " .. live_snap_out)
            assert_contains(live_snap_out, "running")

            local _, fw_stop = sb.run("stop flap-alp")
            assert_eq(fw_stop, 0)

            local snap_help_out, snap_help_rc = sb.run("snapshot --help")
            assert_eq(snap_help_rc, 0)
            assert_contains(snap_help_out, "Usage: kaze-vm snapshot")

            local snap_save_out, snap_save_rc = sb.run("snapshot save flap-alp clean1 --json")
            assert_eq(snap_save_rc, 0, snap_save_out)
            assert_eq(json.decode(snap_save_out).snapshot, "clean1")

            local snap_list_out, snap_list_rc = sb.run("snapshot list flap-alp --json")
            assert_eq(snap_list_rc, 0, snap_list_out)
            local slist = json.decode(snap_list_out)
            assert_eq(#slist.snapshots, 1)
            assert_eq(slist.snapshots[1].tag, "clean1")

            local snap_res_out, snap_res_rc = sb.run("snapshot restore flap-alp clean1 --json")
            assert_eq(snap_res_rc, 0, snap_res_out)

            local snap_rm_out, snap_rm_rc = sb.run("snapshot rm flap-alp clean1 --json")
            assert_eq(snap_rm_rc, 0, snap_rm_out)
            local snap_list2_out, snap_list2_rc = sb.run("snapshot list flap-alp --json")
            assert_eq(snap_list2_rc, 0, snap_list2_out)
            assert_contains(snap_list2_out, '"snapshots": []', "empty snapshot list --json must emit JSON array []")
            assert_eq(#json.decode(snap_list2_out).snapshots, 0)

            local flap_ssh_port = nil
            local cur_list_out, cur_list_rc = sb.run("list --json")
            assert_eq(cur_list_rc, 0, cur_list_out)
            for _, item in ipairs(json.decode(cur_list_out).vms or {}) do
                if item.name == "flap-alp" then
                    flap_ssh_port = item.ssh_port
                end
            end
            assert_true(type(flap_ssh_port) == "number", "flap-alp ssh_port discovered")
            local bad_fw_out, bad_fw_rc = sb.run("start flap-alp --forward " .. tostring(flap_ssh_port) .. ":80 --no-wait --json")
            assert_eq(bad_fw_rc, 1, "conflicting --forward must fail: " .. bad_fw_out)
            local after_bad_fw_out, after_bad_fw_rc = sb.run("list --json")
            assert_eq(after_bad_fw_rc, 0, after_bad_fw_out)
            for _, item in ipairs(json.decode(after_bad_fw_out).vms or {}) do
                if item.name == "flap-alp" then
                    assert_eq(#(item.port_forwards or {}), 2, "failed start must not overwrite valid port_forwards")
                    assert_eq(item.port_forwards[1], "8080:80")
                end
            end

            local sb_help_out, sb_help_rc = sb.run("sandbox --help")
            assert_eq(sb_help_rc, 0)
            assert_contains(sb_help_out, "Usage: kaze-vm sandbox")

            local sb_out, sb_rc = sb.run("sandbox alpine --timeout 10")
            assert_eq(sb_rc, 0, "sandbox alpine should boot, ssh, and auto-cleanup: " .. sb_out)
            local list_after_sb, list_after_rc = sb.run("list --json")
            assert_eq(list_after_rc, 0)
            local parsed_after = json.decode(list_after_sb)
            for _, item in ipairs(parsed_after.vms or {}) do
                assert_true(item.name:sub(1, 8) ~= "sandbox-", "sandbox VM should be auto-removed on exit")
            end

            local sb_fail_out, sb_fail_rc = sb.run("sandbox alpine --timeout 1", "STUB_SSH_FAIL=1")
            assert_true(sb_fail_rc ~= 0, "sandbox with failing SSH must exit non-zero")
            assert_contains(sb_fail_out, "waiting for SSH")
            local list_after_fail, list_fail_rc = sb.run("list --json")
            assert_eq(list_fail_rc, 0)
            for _, item in ipairs(json.decode(list_after_fail).vms or {}) do
                assert_true(item.name:sub(1, 8) ~= "sandbox-", "failed sandbox VM must still be auto-removed")
            end

            local bad_cli_cases = {
                "create badinf --distro alpine --cpus 1e500",
                "stop badinf --timeout 1e500",
                "images pull alpine --url=",
                "images pull alpine --image=",
                "images pull alpine --url https://example.invalid/a.qcow2 --image /tmp/a.qcow2",
            }
            for i = 1, #bad_cli_cases do
                local _, rc_bad = sb.run(bad_cli_cases[i])
                assert_eq(rc_bad, 2, "expected exit 2 for: " .. bad_cli_cases[i])
            end

            local vm_data_dir = sb.data .. "/kaze/vm"
            exec_status("rm -f -- " .. fs.shell_quote(vm_data_dir .. "/id_ed25519") .. " " .. fs.shell_quote(vm_data_dir .. "/id_ed25519.pub"))
            local _, rc_cf = sb.run("create leakcheck --distro alpine", "STUB_SSH_KEYGEN_FAIL=1")
            assert_true(rc_cf ~= 0, "create must fail when ssh-keygen fails")
            assert_true(
                exec_status("test -d " .. fs.shell_quote(vm_data_dir .. "/instances/leakcheck")) ~= 0,
                "failed create must remove instance directory"
            )

            local _, rc_sf = sb.run("sandbox alpine --timeout 1", "STUB_SSH_KEYGEN_FAIL=1")
            assert_true(rc_sf ~= 0, "sandbox must fail when ssh-keygen fails")
            local sb_dirs = capture_status("ls -A -- " .. fs.shell_quote(vm_data_dir .. "/instances") .. " 2>/dev/null || true")
            assert_true(not sb_dirs:find("sandbox-", 1, true), "failed sandbox during ssh-keygen must remove sandbox directory")
        end)
    end)

    test("kaze-vm static audit: plain ASCII, zero comments, and lightweight stack only", function()
        local function check_ascii(path, src)
            for i = 1, #src do
                local b = src:byte(i)
                assert_true(
                    b == 9 or b == 10 or b == 13 or (b >= 32 and b <= 126),
                    path .. ": non-ASCII or control byte at offset " .. tostring(i)
                )
            end
        end

        local function check_lua_no_comments(path, src)
            local pos = 1
            local len = #src
            if src:sub(1, 2) == "#!" then
                local nl = src:find("\n", 1, true)
                pos = nl and (nl + 1) or (len + 1)
            end
            while pos <= len do
                local b = src:byte(pos)
                if b == 34 or b == 39 then
                    local quote = b
                    pos = pos + 1
                    while pos <= len do
                        local c = src:byte(pos)
                        if c == 92 then
                            pos = pos + 2
                        elseif c == quote then
                            pos = pos + 1
                            break
                        else
                            pos = pos + 1
                        end
                    end
                elseif b == 91 then
                    local eqs, close_pos = src:match("^%[(=*)%[()", pos)
                    if eqs then
                        local end_pat = "]" .. eqs .. "]"
                        local found_i, found_j = src:find(end_pat, close_pos, true)
                        assert_true(found_i ~= nil, path .. ": unterminated long string")
                        pos = found_j + 1
                    else
                        pos = pos + 1
                    end
                elseif b == 45 and src:byte(pos + 1) == 45 then
                    error(path .. ": comment found near offset " .. tostring(pos), 2)
                else
                    pos = pos + 1
                end
            end
        end

        local function check_sh_no_comments(path, src)
            local lines = {}
            for line in (src .. "\n"):gmatch("([^\n]*)\n") do
                lines[#lines + 1] = line
            end
            local heredoc_end = nil
            for ln = 1, #lines do
                local line = lines[ln]
                if ln == 1 and line:sub(1, 2) == "#!" then
                    heredoc_end = nil
                elseif heredoc_end then
                    if line == heredoc_end then
                        heredoc_end = nil
                    end
                else
                    local hd = line:match("<<%-?'?([A-Za-z_][A-Za-z0-9_]*)'?%s*$")
                    local i = 1
                    local len = #line
                    local in_sq = false
                    local in_dq = false
                    local brace_depth = 0
                    while i <= len do
                        local ch = line:sub(i, i)
                        if in_sq then
                            if ch == "'" then
                                in_sq = false
                            end
                            i = i + 1
                        elseif ch == "\\" then
                            i = i + 2
                        elseif in_dq then
                            if ch == '"' then
                                in_dq = false
                            elseif ch == "$" and line:sub(i + 1, i + 1) == "{" then
                                brace_depth = brace_depth + 1
                                i = i + 1
                            elseif ch == "}" and brace_depth > 0 then
                                brace_depth = brace_depth - 1
                            end
                            i = i + 1
                        elseif ch == "'" then
                            in_sq = true
                            i = i + 1
                        elseif ch == '"' then
                            in_dq = true
                            i = i + 1
                        elseif ch == "$" and line:sub(i + 1, i + 1) == "{" then
                            brace_depth = brace_depth + 1
                            i = i + 2
                        elseif ch == "}" and brace_depth > 0 then
                            brace_depth = brace_depth - 1
                            i = i + 1
                        elseif ch == "#" then
                            local prev = (i > 1) and line:sub(i - 1, i - 1) or ""
                            if brace_depth == 0 and prev ~= "$" and (i == 1 or prev:match("[%s;|&()]")) then
                                error(path .. ": shell comment found on line " .. tostring(ln), 2)
                            end
                            i = i + 1
                        else
                            i = i + 1
                        end
                    end
                    if hd then
                        heredoc_end = hd
                    end
                end
            end
        end

        local heavy_patterns = {
            "%f[%w]" .. "py" .. "thon[0-9.]*%f[%W]",
            "%f[%w]" .. "no" .. "dejs?%f[%W]",
            "%f[%w]" .. "doc" .. "ker%f[%W]",
            "%f[%w]" .. "pod" .. "man%f[%W]",
            "%f[%w]" .. "vir" .. "sh%f[%W]",
            "%f[%w]" .. "vag" .. "rant%f[%W]",
            "%f[%w]" .. "wg" .. "pu%f[%W]",
            "%f[%w]" .. "q" .. "t[56]?%f[%W]",
            "%f[%w]" .. "qm" .. "l%f[%W]",
            "%f[%w]" .. "py" .. "q" .. "t[56]?%f[%W]",
            "%f[%w]" .. "py" .. "side[26]?%f[%W]",
            "%f[%w]" .. "elec" .. "tron%f[%W]",
            "lib" .. "gt" .. "k",
            "gt" .. "k%-[a-z]",
            "gt" .. "k[234]",
        }

        local lua_targets = {
            "bin/kaze-vm",
            "lua/kaze/vm.lua",
            "tests/unit/vm.lua",
            "tests/integration/vm.lua",
        }
        for i = 1, #lua_targets do
            local rel = lua_targets[i]
            local src = assert(read_file(repo_dir .. "/" .. rel), "missing " .. rel)
            check_ascii(rel, src)
            check_lua_no_comments(rel, src)
            local lower = src:lower()
            for j = 1, #heavy_patterns do
                assert_true(lower:find(heavy_patterns[j]) == nil, rel .. ": forbidden runtime pattern " .. heavy_patterns[j])
            end
        end

        local sh_rel = "tests/vm/verify-kaze-vm.sh"
        local sh_src = assert(read_file(repo_dir .. "/" .. sh_rel), "missing " .. sh_rel)
        check_ascii(sh_rel, sh_src)
        check_sh_no_comments(sh_rel, sh_src)
        local sh_lower = sh_src:lower()
        for j = 1, #heavy_patterns do
            assert_true(sh_lower:find(heavy_patterns[j]) == nil, sh_rel .. ": forbidden runtime pattern " .. heavy_patterns[j])
        end
    end)
end
