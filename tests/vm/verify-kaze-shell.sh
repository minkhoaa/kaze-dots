#!/usr/bin/env bash
set -euo pipefail

# shellcheck source=tests/vm/common.sh
source "$(dirname -- "${BASH_SOURCE[0]}")/common.sh"

samples=1
sample_wallpaper=0
screenshot_out=""
stage=""
while (( $# )); do
    case "$1" in
        --samples)
            samples=${2:-}
            if [[ ! "$samples" =~ ^[0-9]+$ ]]; then echo '--samples requires a non-negative integer.' >&2; exit 2; fi
            shift ;;
        --screenshot)
            screenshot_out=${2:-}
            if [[ -z "$screenshot_out" || "$screenshot_out" == -* ]]; then
                echo '--screenshot requires a destination path.' >&2
                exit 2
            fi
            shift ;;
        --wallpaper)
            sample_wallpaper=1 ;;
        --stage)
            case ${2:-} in
                5L|5M|5N|5O) stage=$2 ;;
                *) echo '--stage accepts 5L, 5M, 5N or 5O.' >&2; exit 2 ;;
            esac
            shift ;;
        -h|--help)
            echo "Usage: $0 [--samples N] [--wallpaper] [--screenshot PATH] [--stage 5L|5M|5N|5O]"
            exit 0 ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2 ;;
    esac
    shift
done

shell_bin=${KAZE_SHELL_BIN-$DEFAULT_KAZE_SHELL_BIN}
if [[ -v KAZE_SHELL_BIN ]]; then
    if [[ ! -f "$shell_bin" || ! -x "$shell_bin" ]]; then
        printf 'KAZE_SHELL_BIN is not an executable file: %q\n' "$shell_bin" >&2
        exit 2
    fi
elif [[ ! -x "$shell_bin" || ! -x "$REPO_DIR/kaze-shell/target/release/kaze-dmenu" || ! -x "$REPO_DIR/kaze-shell/target/release/kaze-pam-helper" ]]; then
    echo "==> Building kaze-shell release binaries..."
    (cd "$REPO_DIR/kaze-shell" && cargo build --release --frozen --bin kaze-shell --bin kaze-dmenu --bin kaze-pam-helper)
fi

require_vm_off

BASE_VMDIR="$VMDIR"
OVERLAY_PARENT=$(mktemp -d --tmpdir kaze-shell-vm.XXXXXX)
chmod 700 -- "$OVERLAY_PARENT"

cleanup() {
    trap - EXIT
    trap '' INT TERM
    if ! stop_vm; then
        echo "Leaving running guest overlay at $OVERLAY_PARENT" >&2
        return 1
    fi
    rm -rf -- "$OVERLAY_PARENT"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

make_overlay "$BASE_VMDIR" "$OVERLAY_PARENT/vm"
VMDIR="$OVERLAY_PARENT/vm"

echo "==> Staging standalone kaze-dots + kaze-shell (zero Noctalia) in disposable Arch KVM overlay (1920x1080)"
boot_vm staging
stage_guest -- . ':(exclude)tests/blind_all/**'
ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)" LC_ALL=C.UTF-8

sudo pacman -D --asexplicit libical libqalculate >/dev/null 2>&1 || true
for pkg in noctalia noctalia-shell noctalia-greeter hyprlock hypridle hyprpolkitagent cliphist grim slurp hyprpicker hyprsunset brightnessctl; do
    if pacman -Qq "$pkg" >/dev/null 2>&1; then
        sudo pacman -Rns --noconfirm "$pkg" >/dev/null 2>&1 || sudo pacman -Rdd --noconfirm "$pkg" >/dev/null 2>&1 || true
    fi
done
source "$HOME/kaze-dots/scripts/packages.sh"
missing=()
for pkg in python-dbus python-gobject libical libqalculate "${PKG_OFFICIAL_FONTS[@]}"; do
    if ! pacman -Qq "$pkg" >/dev/null 2>&1; then
        missing+=("$pkg")
    fi
done
if (( ${#missing[@]} > 0 )); then
    echo "    installing test helpers in disposable overlay: ${missing[*]}"
    sudo pacman -Sy --noconfirm --needed "${missing[@]}" >/dev/null
fi
for removed in noctalia hyprlock hypridle hyprpolkitagent cliphist grim slurp hyprpicker hyprsunset brightnessctl; do
    if command -v "$removed" >/dev/null 2>&1; then
        echo "FAIL: replaced binary '$removed' still present in PATH" >&2
        exit 1
    fi
done

sudo systemctl disable --now greetd.service >/dev/null 2>&1 || true
sudo mkdir -p /etc/systemd/system/getty@tty1.service.d
sudo tee /etc/systemd/system/getty@tty1.service.d/autologin.conf >/dev/null <<'EOF'
[Service]
ExecStart=
ExecStart=-/sbin/agetty -o '-p -f -- \\u' --noclear --autologin bench %I $TERM
EOF
sudo systemctl enable getty@tty1.service >/dev/null 2>&1 || true

mkdir -p "$HOME/.config/kaze" "$HOME/.config/hypr"
printf 'minimal\n' > "$HOME/.config/kaze/profile"
printf 'return {}\n' > "$HOME/.config/hypr/user.lua"
rm -f "$HOME/.config/kaze-shell/config.toml" "$HOME/.config/systemd/user/kaze-noctalia.service"
rm -f "$HOME/.local/state/kaze/layout-state.toml"
"$HOME/kaze-dots/scripts/apply.sh" --yes
if command -v fc-cache >/dev/null 2>&1; then
    fc-cache -f >/dev/null 2>&1 || true
fi
test -x "$HOME/.local/bin/kaze-shell"
"$HOME/.local/bin/kaze-shell" doctor --offline
GUEST
unlock_password=kazeunlock
if [[ -z $stage ]]; then
    printf 'bench:%s\n' "$unlock_password" | ssh_guest 'sudo chpasswd && printf "return { display_hotplug_menu = false }\n" > "$HOME/.config/hypr/user.lua"'
fi
default_wallpaper_enabled=0
if ssh_guest 'grep -Eq "^\[wallpaper\]" "$HOME/.config/kaze-shell/config.toml" && awk "/^\[wallpaper\]/{f=1;next}/^\[/{f=0}f && /^enabled *= *true/{ok=1}END{exit !ok}" "$HOME/.config/kaze-shell/config.toml"'; then
    default_wallpaper_enabled=1
fi
if (( sample_wallpaper )); then
    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
state="${XDG_STATE_HOME:-$HOME/.local/state}/kaze"
mkdir -p -- "$state"
PYTHONPATH="$HOME/kaze-dots/tests/vm" python3 -B -c '
from pathlib import Path
import sys
from stage_5l import TILE_A, fixture
fixture(Path(sys.argv[1]), TILE_A, 1920, 1080)
' "$state/cold-wallpaper.png"
python3 - "$HOME/.config/kaze-shell/config.toml" "$state/cold-wallpaper.png" <<'PY'
import pathlib, re, sys
cfg = pathlib.Path(sys.argv[1])
txt = cfg.read_text()
section = re.search(r'(?ms)^\[wallpaper\.default\]\s*\n.*?(?=^\[|\Z)', txt)
if section:
    body = section.group(0)
    if re.search(r'(?m)^path\s*=\s*".*"$', body):
        replaced = re.sub(r'(?m)^path\s*=\s*".*"$', f'path = "{sys.argv[2]}"', body, count=1)
    else:
        replaced = body.rstrip() + f'\npath = "{sys.argv[2]}"\n'
    txt = txt[:section.start()] + replaced + txt[section.end():]
else:
    txt = txt.rstrip() + f'\n\n[wallpaper.default]\npath = "{sys.argv[2]}"\n'
cfg.write_text(txt)
PY
GUEST
fi
stop_vm

bench_status=0
smoke_status=0
cold_args=()
if [[ -z $stage || $stage == 5M || $stage == 5N ]]; then cold_args+=(--qmp); fi
if (( samples > 0 )); then
    for (( i=1; i<=samples; i++ )); do
        stop_vm
        echo "==> [Gate 1] Cold T0 resource budget sample $i/$samples (standalone kaze-shell, zero Noctalia)"
        boot_vm cold "${cold_args[@]}"
        wait_session
        sampler='python3 -u ~/kaze-dots/tests/vm/idle_sampler.py --phase T0 --guest-sudo-pss'
        if (( sample_wallpaper || default_wallpaper_enabled )); then sampler+=' --wallpaper'; fi
        if ! ssh_guest "$sampler"; then bench_status=1; fi
        if (( sample_wallpaper )); then
            in_session kaze-shell inspect | python3 -c '
import json, sys
r = json.load(sys.stdin)["render"]
surfaces = set(r["gpuSurfaces"]) | set(r["shmSurfaces"])
assert any(s == "kaze-wallpaper" or s.startswith("kaze-wallpaper:") for s in surfaces), surfaces
'
        fi
    done
else
    boot_vm cold "${cold_args[@]}"
    wait_session
fi

if [[ -z $stage ]]; then
forward_guest_log() {
    local line i
    while IFS= read -r line; do
        printf '%s\n' "$line"
        if [[ $line == '[QMP] Unlock the surviving lock-worker' ]]; then
            for (( i=0; i<${#unlock_password}; i++ )); do
                qmp key "${unlock_password:i:1}" --seconds .04 || return
            done
            qmp key ret || return
        fi
    done
}
echo "==> [Gates 2-7] Diagnostics, GPU Render, Animation Zero-Idle, Surfaces, Hot-Reload, Stress & Lock"
ssh_guest 'bash -s' <<'GUEST' | forward_guest_log || smoke_status=$?
set -euo pipefail
trap 'rc=$?; echo "FAIL at guest line $LINENO (rc=$rc): $BASH_COMMAND" >&2' ERR
export XDG_RUNTIME_DIR="/run/user/$(id -u)" PATH="$HOME/.local/bin:$PATH" LC_ALL=C.UTF-8
read_env() { systemctl --user show-environment | awk -F= -v k="$1" '$1 == k {print $2}'; }
export HYPRLAND_INSTANCE_SIGNATURE=$(read_env HYPRLAND_INSTANCE_SIGNATURE)
export WAYLAND_DISPLAY=$(read_env WAYLAND_DISPLAY)

read_pss_kib() {
    sudo -n /usr/bin/awk '/^Pss:/ {print $2}' "/proc/$1/smaps_rollup"
}

read_memfd_count() {
    sudo -n /usr/bin/ls -l "/proc/$1/fd" | awk '/memfd:/ { c++ } END { print c + 0 }'
}

wait_layer_present() {
    local ns=$1
    for _ in {1..40}; do
        if hyprctl layers | grep -Fq "namespace: $ns"; then
            return 0
        fi
        sleep 0.1
    done
    echo "FAIL: timed out waiting for layer namespace: $ns" >&2
    hyprctl layers >&2
    return 1
}

wait_layer_absent() {
    local ns=$1
    for _ in {1..60}; do
        if ! hyprctl layers | grep -Fq "namespace: $ns"; then
            return 0
        fi
        sleep 0.1
    done
    echo "FAIL: timed out waiting for layer removal: $ns" >&2
    hyprctl layers >&2
    return 1
}

wait_shell_count() {
    local expected=$1
    for _ in {1..30}; do
        if [[ $(pgrep -xc kaze-shell) == "$expected" ]]; then return 0; fi
        sleep 0.1
    done
    ps -C kaze-shell -o pid,ppid,stat,args >&2
    return 1
}

for removed in noctalia hyprlock hypridle cliphist grim slurp hyprpicker hyprsunset brightnessctl; do
    ! command -v "$removed" >/dev/null 2>&1
    test "$(pgrep -xc "$removed" || true)" -eq 0
done
test -z "$(hyprctl configerrors)"
foot --check-config
test "$(kaze-shell msg ping)" = "pong"
wait_layer_present "kaze-bar"
test "$(systemctl --user is-active kaze-shell.service)" = "active"

initial_pid=$(systemctl --user show -p MainPID --value kaze-shell.service)
test "$initial_pid" -gt 1
thread_count=$(ls "/proc/$initial_pid/task" | wc -l)
echo "    baseline PID=$initial_pid threads=$thread_count (budget <= 7)"
if (( thread_count > 7 )); then
    echo "FAIL: kaze-shell exceeded thread budget ($thread_count > 7)" >&2
    exit 1
fi

kaze-shell config validate "$HOME/.config/kaze-shell/config.toml" >/dev/null
inspect_json=$(kaze-shell inspect)
python3 - "$inspect_json" <<'PY'
import json, sys
s = json.loads(sys.argv[1])
assert s["barVisible"] is True, s
assert s["locked"] is False, s
r = s["render"]
assert r["gpuActive"] is True, r
assert r["gpuFallbacks"] == 0, r
assert any(x == "kaze-bar" or x.startswith("kaze-bar:") for x in r["gpuSurfaces"]), r
print(f"    render: mode={r['backendMode']} renderer={r['gpuRenderer']!r} gpuSurfaces={r['gpuSurfaces']} shmCommits={r['shmCommits']}")
PY
busctl --user status org.freedesktop.Notifications 2>/dev/null | grep -Fq "kaze-shell"
busctl --user status org.kde.StatusNotifierWatcher 2>/dev/null | grep -Fq "kaze-shell"
kaze-shell doctor >/dev/null
kaze-doctor >/dev/null
echo "    [PASS] Gate 2: zero Noctalia/helpers, single kaze-shell unit active, GPU active and diagnostics"

kaze-shell msg cc-open >/dev/null
wait_layer_present "kaze-panel"
sleep 0.25
kaze-shell msg cc-close >/dev/null
wait_layer_absent "kaze-panel"
kaze-shell msg launcher-toggle >/dev/null
wait_layer_present "kaze-panel"
sleep 0.25
kaze-shell msg launcher-close >/dev/null
wait_layer_absent "kaze-panel"
sleep 0.5

anim_pss_start=$(read_pss_kib "$initial_pid")
anim_st0=$(kaze-shell inspect)
for _ in $(seq 1 20); do
    kaze-shell msg cc-toggle >/dev/null
    sleep 0.08
done
kaze-shell msg panel-close >/dev/null
wait_layer_absent "kaze-panel"
for _ in $(seq 1 10); do
    kaze-shell msg launcher-toggle >/dev/null
    sleep 0.08
done
kaze-shell msg panel-close >/dev/null
wait_layer_absent "kaze-panel"

sleep 5
anim_st1=$(kaze-shell inspect)
python3 - "$anim_st0" "$anim_st1" <<'PY'
import json, sys
s0, s1 = json.loads(sys.argv[1]), json.loads(sys.argv[2])
r0, r1 = s0["render"], s1["render"]
assert s1["panelOpen"] is False, s1
assert r1["gpuSwaps"] > r0["gpuSwaps"], (r0, r1)
assert r1["shmCommits"] == r0["shmCommits"], (r0, r1)
assert r1["gpuFallbacks"] == 0, r1
print(f"    animation cycle GPU swaps=+{r1['gpuSwaps']-r0['gpuSwaps']} shmCommits=+{r1['shmCommits']-r0['shmCommits']} p95Us={r1['p95FrameUs']}")
PY
anim_pss_end=$(read_pss_kib "$initial_pid")
anim_pss_delta=$(( anim_pss_end - anim_pss_start ))
printf '    animation cycle PSS: start=%s KiB end=%s KiB (delta=%+d KiB)\n' "$anim_pss_start" "$anim_pss_end" "$anim_pss_delta"
if (( anim_pss_delta > 8192 )); then
    echo "FAIL: PSS grew by ${anim_pss_delta} KiB across 20x cc + 10x launcher cycles" >&2
    exit 1
fi

post_anim_cpu_status=0
cpu_post=$(python3 - "$initial_pid" <<'PY'
import os, sys, time
pid = int(sys.argv[1])
hz = os.sysconf(os.sysconf_names["SC_CLK_TCK"])
def ticks(p):
    with open(f"/proc/{p}/stat") as f:
        s = f.read()
    rest = s[s.rfind(")") + 2:].split()
    return int(rest[11]) + int(rest[12])
t0 = ticks(pid)
w0 = time.monotonic()
time.sleep(10.0)
dt = time.monotonic() - w0
pct = ((ticks(pid) - t0) / hz) / dt * 100.0
print(f"{pct:.3f}")
sys.exit(0 if pct <= 0.05 else 1)
PY
) || post_anim_cpu_status=$?
echo "    post-animation 10s idle CPU=${cpu_post}% (budget <= 0.05%)"
if (( post_anim_cpu_status )); then
    echo '    [FAIL] Gate 3: post-animation idle CPU budget' >&2
else
    echo "    [PASS] Gate 3: 20x cc + 10x launcher GPU transitions -> 0 SHM commits, ${cpu_post}% CPU, 0 leak"
fi

wall_img="$HOME/Pictures/Wallpapers/05-kanagawa.jpg"
test -f "$wall_img"
kaze-shell msg wallpaper-set "$wall_img" >/dev/null
wait_layer_present "kaze-wallpaper"
sleep 0.35
kaze-shell msg wallpaper-get | grep -Fq "05-kanagawa.jpg"

notify-send -a "Messages" -u normal -t 15000 "New message" "The workspace is ready." >/dev/null
wait_layer_present "kaze-toast"
kaze-shell msg osd-show volume 65 >/dev/null
wait_layer_present "kaze-osd"
hyprctl -j layers | python3 -c '
import json, sys
expected = {"kaze-toast", "kaze-osd"}
levels = json.load(sys.stdin)["Virtual-1"]["levels"]
layers = [layer for group in levels.values() for layer in group if layer["namespace"] in expected]
assert {layer["namespace"] for layer in layers} == expected, layers
for layer in layers:
    assert 0 <= layer["x"] < layer["x"] + layer["w"] <= 1920, layer
    assert 0 <= layer["y"] < layer["y"] + layer["h"] <= 1080, layer
'
kaze-shell inspect | python3 -c '
import json, sys
r = json.load(sys.stdin)["render"]
assert r["gpuFallbacks"] == 0, r
assert "kaze-osd" in r["gpuSurfaces"], r
assert any(s == "kaze-toast" or s.startswith("kaze-toast-") for s in r["gpuSurfaces"]), r
'
kaze-shell msg notify-clear >/dev/null
wait_layer_absent "kaze-toast"
wait_layer_absent "kaze-osd"

kaze-shell msg dnd-on >/dev/null
test "$(kaze-shell msg dnd-status)" = "on"
kaze-shell msg dnd-off >/dev/null
test "$(kaze-shell msg dnd-status)" = "off"

kaze-shell msg config-set dock.pinned '["foot", "firefox"]' >/dev/null
kaze-shell msg config-set dock.enabled true >/dev/null
wait_layer_present "kaze-dock"
kaze-shell inspect | python3 -c '
import json, sys
r = json.load(sys.stdin)["render"]
assert "kaze-dock" in r["gpuSurfaces"], r
assert r["gpuFallbacks"] == 0, r
'
kaze-shell msg config-set dock.enabled false >/dev/null
wait_layer_absent "kaze-dock"

kaze-display virtual-share 9
sleep 0.35
kaze-display stop-virtual
sleep 0.25
wait_layer_present "kaze-bar"
echo "    [PASS] Gate 4: Wallpaper, GPU Toast/OSD bounds, DND, GPU Dock adapter & kaze-share"

kaze-shell msg caffeine-toggle >/dev/null
sleep 0.1
test "$(kaze-shell msg caffeine-status)" = "on"
kaze-shell msg caffeine-toggle >/dev/null
sleep 0.1
test "$(kaze-shell msg caffeine-status)" = "off"

kaze-shell msg nightlight-enable >/dev/null
kaze-shell msg nightlight-temperature-set 4000 >/dev/null
nl_status=$(kaze-shell msg nightlight-status)
test "$nl_status" = "on"
kaze-shell msg nightlight-disable >/dev/null

kaze-shell msg cc-open >/dev/null
wait_layer_present "kaze-panel"
kaze-shell msg cc-close >/dev/null
wait_layer_absent "kaze-panel"

kaze-shell msg clipboard-toggle >/dev/null
wait_layer_present "kaze-clipboard"
kaze-shell msg panel-close >/dev/null
wait_layer_absent "kaze-clipboard"

kaze-shell msg session-menu-toggle >/dev/null
wait_layer_present "kaze-panel"
kaze-shell msg panel-close >/dev/null
wait_layer_absent "kaze-panel"

kaze-shell msg launcher-toggle >/dev/null
wait_layer_present "kaze-panel"
kaze-shell msg launcher-close >/dev/null
wait_layer_absent "kaze-panel"

kaze-shell msg settings-open >/dev/null
sleep 0.4
kaze-shell msg settings-close >/dev/null
sleep 0.3

if kaze-shell dmenu --bogus-flag >/dev/null 2>&1; then
    echo "FAIL: kaze-shell dmenu --bogus-flag should fail" >&2
    exit 1
fi

systemctl --user restart kaze-shell.service
for _ in {1..40}; do
    kaze-shell msg ping >/dev/null 2>&1 && break
    sleep 0.1
done
wait_layer_present "kaze-bar"
initial_pid=$(systemctl --user show -p MainPID --value kaze-shell.service)
test "$initial_pid" -gt 1
echo "    [PASS] Gate 5: CC, Caffeine, Night Light, Clipboard, Session, Launcher, Settings, dmenu & restart"

kaze-shell msg config-set shell.render_backend '"shm"' >/dev/null
sleep 0.5
kaze-shell inspect | python3 -c '
import json, sys
r = json.load(sys.stdin)["render"]
assert r["backendMode"] == "shm", r
assert r["gpuSurfaces"] == [], r
assert any(x == "kaze-bar" or x.startswith("kaze-bar:") for x in r["shmSurfaces"]), r
assert r["gpuFallbacks"] == 0, r
'
kaze-shell msg config-set shell.render_backend '"auto"' >/dev/null
sleep 0.5
kaze-shell inspect | python3 -c '
import json, sys
r = json.load(sys.stdin)["render"]
assert r["backendMode"] == "auto", r
assert r["gpuActive"] is True, r
assert any(x == "kaze-bar" or x.startswith("kaze-bar:") for x in r["gpuSurfaces"]), r
assert r["gpuFallbacks"] == 0, r
'

cfg="$HOME/.config/kaze-shell/config.toml"
cp -- "$cfg" "$cfg.bak"
printf '[bar\nthickness = BROKEN_TOML\n' > "$cfg"
sleep 0.3
test "$(systemctl --user show -p MainPID --value kaze-shell.service)" = "$initial_pid"
test "$(kaze-shell msg ping)" = "pong"
mv -f -- "$cfg.bak" "$cfg"
sleep 0.3
test "$(systemctl --user show -p MainPID --value kaze-shell.service)" = "$initial_pid"

hyprctl output create headless kaze-hotplug-test >/dev/null
sleep 0.3
hyprctl output remove kaze-hotplug-test >/dev/null
sleep 0.3
pss_start=$(read_pss_kib "$initial_pid")
echo "    stress start: PID=$initial_pid PSS=${pss_start} KiB"
for iter in $(seq 1 10); do
    hyprctl output create headless kaze-hotplug-test >/dev/null
    sleep 0.25
    if (( iter % 2 == 0 )); then
        hyprctl reload >/dev/null
        sleep 0.2
    fi
    hyprctl output remove kaze-hotplug-test >/dev/null
    sleep 0.25
done
sleep 0.5
final_pid=$(systemctl --user show -p MainPID --value kaze-shell.service)
test "$final_pid" = "$initial_pid"
wait_shell_count 1
test "$(kaze-shell msg ping)" = "pong"
wait_layer_present "kaze-bar"
test -z "$(hyprctl configerrors)"
kaze-shell inspect | python3 -c '
import json, sys
r = json.load(sys.stdin)["render"]
assert r["gpuFallbacks"] == 0, r
'
pss_end=$(read_pss_kib "$initial_pid")
pss_delta=$(( pss_end - pss_start ))
printf '    stress end:   PID=%s PSS=%s KiB (delta=%+d KiB)\n' "$final_pid" "$pss_end" "$pss_delta"
stress_pss_status=0
if (( pss_delta > 8192 )); then
    echo "FAIL: PSS grew by ${pss_delta} KiB during 10x hotplug + 5x reload stress test" >&2
    stress_pss_status=1
else
    echo '    [PASS] Gate 6: GPU/SHM hot-reload, malformed config & hotplug/reload stress'
fi
kaze-shell doctor >/dev/null
kaze-doctor >/dev/null

kaze-shell msg lock >/dev/null
for _ in {1..40}; do
    if kaze-shell inspect | grep -Fq '"kaze-lockscreen' && hyprctl -j locked | grep -Fq 'true'; then
        break
    fi
    sleep 0.1
done
kaze-shell inspect | python3 -c '
import json, sys
s = json.load(sys.stdin)
assert s["locked"] is True, s
r = s["render"]
assert r["gpuFallbacks"] == 0, r
assert any(x.startswith("kaze-lockscreen") for x in r["gpuSurfaces"]), r
'
hyprctl -j locked | python3 -B -c 'import json, sys; assert json.load(sys.stdin)["locked"]'
echo '[QMP] Unlock the surviving lock-worker'
for _ in {1..70}; do
    if kaze-shell inspect | grep -Fq '"locked":false'; then
        break
    fi
    sleep 0.1
done
wait_shell_count 1
hyprctl -j locked | python3 -B -c 'import json, sys; assert not json.load(sys.stdin)["locked"]'

kaze-shell msg cc-open >/dev/null
wait_layer_present "kaze-panel"
kaze-shell msg panel-close >/dev/null
wait_layer_absent "kaze-panel"
kaze-shell msg clipboard-toggle >/dev/null
wait_layer_present "kaze-clipboard"
kaze-shell msg panel-close >/dev/null
wait_layer_absent "kaze-clipboard"
kaze-shell msg session-menu-toggle >/dev/null
wait_layer_present "kaze-panel"
kaze-shell msg panel-close >/dev/null
wait_layer_absent "kaze-panel"
sleep 0.5

memfd_base=$(read_memfd_count "$final_pid")
pss_rec_start=$(read_pss_kib "$final_pid")
for _ in $(seq 1 10); do
    kaze-shell msg cc-open >/dev/null
    wait_layer_present "kaze-panel"
    kaze-shell msg cc-close >/dev/null
    wait_layer_absent "kaze-panel"

    kaze-shell msg clipboard-toggle >/dev/null
    wait_layer_present "kaze-clipboard"
    kaze-shell msg panel-close >/dev/null
    wait_layer_absent "kaze-clipboard"

    kaze-shell msg session-menu-toggle >/dev/null
    wait_layer_present "kaze-panel"
    kaze-shell msg panel-close >/dev/null
    wait_layer_absent "kaze-panel"
done
sleep 0.5
memfd_end=$(read_memfd_count "$final_pid")
pss_rec_end=$(read_pss_kib "$final_pid")
pss_rec_delta=$(( pss_rec_end - pss_rec_start ))
echo "    10x overlay cycle: PSS delta=${pss_rec_delta} KiB memfd=${memfd_base}->${memfd_end}"
if (( pss_rec_delta > 4096 )); then
    echo "FAIL: 10x overlay cycle PSS grew by ${pss_rec_delta} KiB" >&2
    exit 1
fi
if (( memfd_end > memfd_base + 2 )); then
    echo "FAIL: memfd count grew from ${memfd_base} to ${memfd_end}" >&2
    exit 1
fi
test -z "$(hyprctl configerrors)"
echo "    [PASS] Gate 7: GPU Lockscreen BlurRegion + QMP unlock & 10x overlay reclamation"
exit "$((post_anim_cpu_status | stress_pss_status))"
GUEST
fi

if [[ -n $stage || -n $screenshot_out ]]; then
    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
if ! command -v grim >/dev/null; then
    sudo pacman -S --noconfirm --needed grim >/dev/null ||
        sudo pacman -Sy --noconfirm --needed grim >/dev/null
fi
GUEST
fi

shots=()
if [[ $stage == 5O ]]; then
    echo "==> [Stage 5O] Hyprland regression and nested compositor matrix"
    ssh_guest 'sudo pacman -S --noconfirm --needed niri sway labwc mangowm >/dev/null || sudo pacman -Sy --noconfirm --needed niri sway labwc mangowm >/dev/null'
    in_session python3 -B -u /home/bench/kaze-dots/tests/vm/stage_5o.py
    principal=shot-5o-hyprland.png
    shots=("$principal" shot-5o-preview.png shot-5o-{niri,sway,labwc,mango,scroll}.png)
elif [[ $stage == 5N ]]; then
    echo "==> [Stage 5N] Plugin isolation and mock greetd"
    # shellcheck source=tests/vm/stage_5n.sh
    source "$REPO_DIR/tests/vm/stage_5n.sh"
    check_stage_5n
    principal=shot-5n-greeter.png
    shots=("$principal" shot-5n-plugin.png)
elif [[ $stage == 5M ]]; then
    echo "==> [Stage 5M] Settings window, edits and retained resources"
    # shellcheck source=tests/vm/stage_5m.sh
    source "$REPO_DIR/tests/vm/stage_5m.sh"
    check_stage_5m
    principal=shot-5m-settings.png
    shots=("$principal" shot-5m-widget.png)
elif [[ $stage == 5L ]]; then
    echo "==> [Stage 5L] Wallpaper transitions, resource cleanup, overview, slideshow, theme hooks & Firefox host"
    in_session python3 -B -u /home/bench/kaze-dots/tests/vm/stage_5l.py
    principal=shot-5l-overview.png
    shots=(shot-5l-solid.png "$principal" shot-5l-interrupted.png)
fi

if [[ -n "$screenshot_out" ]]; then
    mkdir -p -- "$(dirname -- "$screenshot_out")"
    shot_dir=$(dirname -- "$screenshot_out")
    if [[ -z $stage ]]; then
        ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)" PATH="$HOME/.local/bin:$PATH" LC_ALL=C.UTF-8
read_env() { systemctl --user show-environment | awk -F= -v k="$1" '$1 == k {print $2}'; }
export HYPRLAND_INSTANCE_SIGNATURE=$(read_env HYPRLAND_INSTANCE_SIGNATURE)
export WAYLAND_DISPLAY=$(read_env WAYLAND_DISPLAY)
grim -o Virtual-1 /tmp/shot-01-desktop.png
kaze-shell msg cc-open >/dev/null
sleep 0.45
grim -o Virtual-1 /tmp/shot-02-cc.png
kaze-shell msg cc-close >/dev/null
sleep 0.35
kaze-shell msg launcher-toggle >/dev/null
sleep 0.45
grim -o Virtual-1 /tmp/shot-03-launcher.png
kaze-shell msg launcher-close >/dev/null
sleep 0.35
kaze-shell msg config-set dock.enabled true >/dev/null
sleep 0.45
grim -o Virtual-1 /tmp/shot-04-dock.png
kaze-shell msg config-set dock.enabled false >/dev/null
GUEST
        principal=shot-01-desktop.png
        shots=(shot-01-desktop.png shot-02-cc.png shot-03-launcher.png shot-04-dock.png)
    fi
    for name in "${shots[@]}"; do
        scp -i "$VMDIR/bench_id_ed25519" -P 22222 -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null \
            "bench@127.0.0.1:/tmp/$name" "$shot_dir/$name"
    done
    if [[ -f "$shot_dir/$principal" && "$screenshot_out" != "$shot_dir/$principal" ]]; then
        cp -f -- "$shot_dir/$principal" "$screenshot_out"
    fi
fi

stop_vm
if (( boot_status || bench_status || smoke_status )); then
    exit 1
fi
echo "==> All selected kaze-shell KVM acceptance gates passed."
