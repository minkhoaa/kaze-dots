#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
DURATION=""
WORKERS=12
RATE=60
MODE=standard
SEED=42
OUT_DIR=/tmp/kaze-bench-report
NO_BUILD=false
FAIL_ON_VERDICT=()

usage() {
    cat <<'EOF'
Usage: scripts/bench-live.sh [--duration SECONDS] [--workers 12] [--rate 60]
       [--mode quick|standard|soak] [--seed 42] [--out /tmp/kaze-bench-report]
       [--no-build] [--fail-on-verdict] [-h|--help]

Default durations are 90s (quick), 300s (standard), and 1200s (soak).
KAZE_BENCH_TARGET_DIR defaults to /tmp/kaze-bench-target.
KAZE_BENCH_BIN overrides the release binary used for the benchmark.
EOF
}

die() {
    printf 'bench-live: %s\n' "$*" >&2
    exit 1
}

while (($#)); do
    case "$1" in
        --duration|--workers|--rate|--mode|--seed|--out)
            (($# >= 2)) && [[ -n "$2" && "$2" != --* ]] || die "$1 requires a value"
            case "$1" in
                --duration) DURATION="$2" ;;
                --workers) WORKERS="$2" ;;
                --rate) RATE="$2" ;;
                --mode) MODE="$2" ;;
                --seed) SEED="$2" ;;
                --out) OUT_DIR="$2" ;;
            esac
            shift 2
            ;;
        --no-build) NO_BUILD=true; shift ;;
        --fail-on-verdict) FAIL_ON_VERDICT=(--fail-on-verdict); shift ;;
        -h|--help) usage; exit 0 ;;
        *) die "unknown option $1" ;;
    esac
done

case "$MODE" in
    quick) DURATION="${DURATION:-90}" ;;
    standard) DURATION="${DURATION:-300}" ;;
    soak) DURATION="${DURATION:-1200}" ;;
    *) die "--mode must be quick, standard, or soak" ;;
esac
[[ "$DURATION" =~ ^[0-9]+(\.[0-9]+)?$ && "$DURATION" =~ [1-9] ]] ||
    die "--duration must be a positive number"
[[ "$WORKERS" =~ ^[0-9]+$ && "$WORKERS" =~ [1-9] ]] ||
    die "--workers must be a positive integer"
[[ "$RATE" =~ ^[0-9]+(\.[0-9]+)?$ && "$RATE" =~ [1-9] ]] ||
    die "--rate must be a positive number"
[[ "$SEED" =~ ^-?[0-9]+$ ]] || die "--seed must be an integer"

TARGET_DIR="$(realpath -m -- "${KAZE_BENCH_TARGET_DIR:-/tmp/kaze-bench-target}")"
BENCH_BIN="$(realpath -m -- "${KAZE_BENCH_BIN:-$TARGET_DIR/release/kaze-shell}")"
OUT_DIR="$(realpath -m -- "$OUT_DIR")"
HOST_TARGET="$(realpath -m -- "$REPO_DIR/kaze-shell/target")"
HOST_BIN="$(realpath -m -- "$HOST_TARGET/release/kaze-shell")"
case "$TARGET_DIR/" in
    "$HOST_TARGET/"*) die "refusing to use the repository Cargo target: $TARGET_DIR" ;;
esac
if [[ "$BENCH_BIN" == "$HOST_BIN" || "$BENCH_BIN" -ef "$HOST_BIN" ]]; then
    die "refusing to use the host release binary at $HOST_BIN"
fi

if [[ "$NO_BUILD" == true && ! -x "$BENCH_BIN" ]]; then
    die "--no-build requires an executable at $BENCH_BIN"
fi

for cmd in Hyprland hyprctl dbus-run-session python3 busctl setsid timeout foot; do
    command -v "$cmd" >/dev/null || die "missing required command: $cmd"
done

DRM_CARD=""
for card in /dev/dri/by-path/*00:02.0-card /dev/dri/card[0-9]*; do
    [[ -r "$card" && -w "$card" ]] || continue
    device="$(realpath -- "$card")"
    vendor_file="/sys/class/drm/${device##*/}/device/vendor"
    if [[ -r "$vendor_file" ]] && read -r vendor < "$vendor_file" && [[ "$vendor" == 0x8086 ]]; then
        DRM_CARD="$device"
        break
    fi
done
[[ -n "$DRM_CARD" ]] || die "no readable and writable Intel DRM card available"

HOST_CONFIG="$(realpath -m -- "$HOME/.config")"
HOST_XDG_CONFIG="$(realpath -m -- "${XDG_CONFIG_HOME:-$HOST_CONFIG}")"
for path in "$OUT_DIR" "$TARGET_DIR"; do
    case "$path/" in
        "$HOST_CONFIG/"*|"$HOST_XDG_CONFIG/"*) die "refusing to write beneath host config: $path" ;;
    esac
done

if [[ "$NO_BUILD" == false ]]; then
    BUILD_BIN="$(realpath -m -- "$TARGET_DIR/release/kaze-shell")"
    if [[ "$BUILD_BIN" == "$HOST_BIN" || "$BUILD_BIN" -ef "$HOST_BIN" ]]; then
        die "build would overwrite the host release binary at $HOST_BIN"
    fi
    mkdir -p -- "$TARGET_DIR"
    chmod 700 -- "$TARGET_DIR"
    linked_path="$(find "$TARGET_DIR" -type l -print -quit)"
    [[ -z "$linked_path" ]] || die "benchmark target contains a symlink: $linked_path"
    (cd -- "$REPO_DIR/kaze-shell" &&
        CARGO_TARGET_DIR="$TARGET_DIR" CARGO_BUILD_BUILD_DIR="$TARGET_DIR" \
            cargo build --release --frozen -p kaze-app --bin kaze-shell)
fi
[[ -x "$BENCH_BIN" ]] || die "benchmark binary is not executable: $BENCH_BIN"

mkdir -p -- "$OUT_DIR"
REPORT_FILES=(daemon.log hyprland.log telemetry.csv ipc_stats.json report.md)
for file in "${REPORT_FILES[@]}"; do
    path="$OUT_DIR/$file"
    if [[ -L "$path" || ( -e "$path" && ! -f "$path" ) || "$path" -ef "$HOST_BIN" ]]; then
        die "refusing to overwrite unsafe report path: $path"
    fi
done

NESTED_RT="$(mktemp -d /tmp/kb.XXXXXX)"
SESSION_PID=""
REPORT_DIR=""

cleanup() {
    local inner_pid="" attempt file published=false
    trap '' INT TERM
    if [[ -n "$SESSION_PID" ]] && kill -0 "$SESSION_PID" 2>/dev/null; then
        if [[ -f "$NESTED_RT/inner.pid" ]]; then
            read -r inner_pid < "$NESTED_RT/inner.pid" || true
        fi
        if [[ "$inner_pid" =~ ^[1-9][0-9]*$ ]]; then
            kill -TERM "$inner_pid" 2>/dev/null || true
        else
            kill -TERM -- "-$SESSION_PID" 2>/dev/null ||
                kill -TERM "$SESSION_PID" 2>/dev/null || true
        fi
        for ((attempt = 0; attempt < 120; attempt++)); do
            kill -0 "$SESSION_PID" 2>/dev/null || break
            sleep 0.1
        done
    fi
    if [[ -n "$SESSION_PID" ]]; then
        kill -KILL -- "-$SESSION_PID" 2>/dev/null ||
            kill -KILL "$SESSION_PID" 2>/dev/null || true
        wait "$SESSION_PID" 2>/dev/null || true
    fi
    rm -rf -- "$NESTED_RT"
    if [[ -n "$REPORT_DIR" ]]; then
        for file in "${REPORT_FILES[@]}"; do
            [[ ! -f "$REPORT_DIR/$file" ]] || {
                mv -fT -- "$REPORT_DIR/$file" "$OUT_DIR/$file" ||
                    die "could not publish $file; artifacts saved in $REPORT_DIR"
                published=true
            }
        done
        rmdir -- "$REPORT_DIR" 2>/dev/null || true
        if [[ "$published" == true ]]; then
            printf 'Artifacts: %s\n' "$OUT_DIR"
        fi
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
REPORT_DIR="$(mktemp -d -- "$OUT_DIR/.run.XXXXXX")"

chmod 700 -- "$NESTED_RT"
mkdir -m 700 -- "$NESTED_RT"/{home,config,state,cache,data,tmp}
mkdir -p -- "$NESTED_RT/config/"{hypr,kaze-shell} "$NESTED_RT/data/kaze-dots/lua" "$NESTED_RT/home/Pictures"
cp -- "$REPO_DIR/config/kaze-shell/config.toml" "$NESTED_RT/config/kaze-shell/config.toml"
mkdir -m 700 -- "$NESTED_RT/state/kaze-shell"
printf '[dock]\nenabled = true\npinned = ["foot"]\n' > "$NESTED_RT/state/kaze-shell/settings.toml"
ln -s -- "$REPO_DIR/config/kaze-shell/palettes" "$NESTED_RT/config/kaze-shell/palettes"
ln -s -- "$REPO_DIR/assets/wallpapers" "$NESTED_RT/home/Pictures/Wallpapers"
ln -s -- "$REPO_DIR/lua/kaze" "$NESTED_RT/data/kaze-dots/lua/kaze"
for name in env core rules; do
    ln -s -- "$REPO_DIR/hypr/$name.lua" "$NESTED_RT/config/hypr/$name.lua"
done
printf 'return {}\n' > "$NESTED_RT/config/hypr/user.lua"

cat > "$NESTED_RT/config/hypr/nested.lua" <<'LUA'
local config = os.getenv("XDG_CONFIG_HOME")
local lua = os.getenv("XDG_DATA_HOME") .. "/kaze-dots/lua/"
package.path = lua .. "?.lua;" .. lua .. "?/init.lua;" .. config .. "/hypr/?.lua;" .. package.path
local ok, theme = pcall(require, "kaze-theme")
if not ok or type(theme) ~= "table" then
    theme = nil
end
package.loaded["kaze._ctx"] = { cfg = require("kaze.hypr_user").load(), theme = theme }

hl.monitor({ output = "", disabled = true })
hl.monitor({ output = "HEADLESS-1", mode = "1920x1080@60", position = "0x0", scale = 1 })
require("env")
require("core")
require("rules")
hl.config({
    xwayland = { enabled = false },
    misc = { disable_splash_rendering = true },
    debug = { disable_logs = false, enable_stdout_logs = true },
})
if theme and type(theme.apply_theme) == "function" then
    theme.apply_theme()
end
LUA

set +m
exit_signal=0
trap 'exit_signal=130' INT
trap 'exit_signal=143' TERM
setsid env -i \
    PATH="$PATH" HOME="$NESTED_RT/home" USER="$(id -un)" LOGNAME="$(id -un)" LANG=C.UTF-8 \
    XDG_RUNTIME_DIR="$NESTED_RT" XDG_CONFIG_HOME="$NESTED_RT/config" \
    XDG_STATE_HOME="$NESTED_RT/state" XDG_CACHE_HOME="$NESTED_RT/cache" \
    XDG_DATA_HOME="$NESTED_RT/data" TMPDIR="$NESTED_RT/tmp" \
    XDG_CURRENT_DESKTOP=Hyprland XDG_SESSION_TYPE=wayland \
    DBUS_SYSTEM_BUS_ADDRESS="unix:path=$NESTED_RT/no-system-bus" \
    LIBSEAT_BACKEND=noop AQ_DRM_DEVICES="$DRM_CARD" \
    __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
    HYPRLAND_NO_SD_VARS=1 HYPRLAND_NO_SD_NOTIFY=1 HYPRLAND_NO_SD_TARGET=1 \
    HYPRLAND_NO_CRASHREPORTER=1 GVFS_DISABLE_FUSE=1 GIO_USE_VFS=local \
    RUST_BACKTRACE=1 \
    dbus-run-session -- bash -euo pipefail -c "$(cat <<'INNER'
repo_dir="$1"
out_dir="$2"
bench_bin="$3"
shift 3
hypr_pid=""
shell_pid=""
bench_pid=""
fixtures=()

stop_child() {
    local pid="$1" attempt
    [[ -n "$pid" ]] || return 0
    kill -TERM "$pid" 2>/dev/null || true
    for ((attempt = 0; attempt < 30; attempt++)); do
        kill -0 "$pid" 2>/dev/null || break
        sleep 0.1
    done
    kill -KILL "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
}

cleanup() {
    local pid
    trap '' INT TERM
    stop_child "$bench_pid"
    stop_child "$shell_pid"
    for pid in "${fixtures[@]}"; do
        stop_child "$pid"
    done
    stop_child "$hypr_pid"
}

die() {
    printf 'bench-live: %s (logs in %s)\n' "$1" "$out_dir" >&2
    exit 1
}

trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
printf '%s\n' "$$" > "$XDG_RUNTIME_DIR/inner.pid"

Hyprland -c "$XDG_CONFIG_HOME/hypr/nested.lua" > "$out_dir/hyprland.log" 2>&1 &
hypr_pid=$!
deadline=$((SECONDS + 10))
while ((SECONDS < deadline)); do
    kill -0 "$hypr_pid" 2>/dev/null || die "nested Hyprland exited during startup"
    for inst in "$XDG_RUNTIME_DIR"/hypr/*; do
        if [[ -S "$inst/.socket.sock" && -S "$inst/.socket2.sock" ]]; then
            export HYPRLAND_INSTANCE_SIGNATURE="${inst##*/}"
            break
        fi
    done
    for sock in "$XDG_RUNTIME_DIR"/wayland-*; do
        if [[ -S "$sock" ]]; then
            export WAYLAND_DISPLAY="${sock##*/}"
            break
        fi
    done
    [[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" && -n "${WAYLAND_DISPLAY:-}" ]] && break
    sleep 0.1
done
[[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" && -n "${WAYLAND_DISPLAY:-}" ]] ||
    die "timed out waiting for nested Hyprland sockets"

headless_ready() {
    local monitors
    monitors="$(timeout --foreground 1s hyprctl -j monitors)" || return 1
    [[ "$monitors" =~ \"name\"[[:space:]]*:[[:space:]]*\"HEADLESS-1\" ]]
}

if ! headless_ready; then
    timeout --foreground 2s hyprctl output create headless HEADLESS-1 >/dev/null ||
        die "could not create HEADLESS-1"
fi
headless_mode_ready() {
    timeout --foreground 1s hyprctl -j monitors | python3 -c "
import json
import sys
monitors = json.load(sys.stdin)
ready = len(monitors) == 1 and any(
    m['name'] == 'HEADLESS-1' and m['width'] == 1920 and m['height'] == 1080
    and abs(m['refreshRate'] - 60) < 0.1 for m in monitors)
sys.exit(not ready)
"
}
deadline=$((SECONDS + 5))
until headless_mode_ready; do
    ((SECONDS < deadline)) || die "HEADLESS-1 did not reach 1920x1080 at 60 Hz"
    sleep 0.1
done

for sequence in 1 2; do
    foot -a kaze-bench-fixture -T "Benchmark window $sequence" -- sleep infinity >/dev/null 2>&1 &
    fixtures+=("$!")
done
deadline=$((SECONDS + 5))
fixtures_ready=false
while ((SECONDS < deadline)); do
    if timeout --foreground 1s hyprctl -j clients | python3 -c '
import json
import sys
clients = json.load(sys.stdin)
sys.exit(sum(c["mapped"] and c["class"] == "kaze-bench-fixture" for c in clients) != 2)
'; then
        fixtures_ready=true
        break
    fi
    sleep 0.1
done
[[ "$fixtures_ready" == true ]] || die "Switcher fixture windows did not map"

KAZE_SOCK="$XDG_RUNTIME_DIR/kaze-${WAYLAND_DISPLAY:-wayland-0}.sock"
"$bench_bin" daemon > "$out_dir/daemon.log" 2>&1 &
shell_pid=$!
bar_ready=false
deadline=$((SECONDS + 10))
while ((SECONDS < deadline)); do
    kill -0 "$shell_pid" 2>/dev/null || die "kaze-shell exited during startup"
    if [[ -S "$KAZE_SOCK" ]]; then
        layers="$(timeout --foreground 1s hyprctl -j layers)" || layers=""
        if [[ "$layers" =~ \"namespace\"[[:space:]]*:[[:space:]]*\"kaze-bar\" ]]; then
            bar_ready=true
            break
        fi
    fi
    sleep 0.1
done
[[ "$bar_ready" == true ]] || die "timed out waiting for the daemon socket and bar layer"

deadline=$((SECONDS + 5))
notifications_ready=false
while ((SECONDS < deadline)); do
    kill -0 "$shell_pid" 2>/dev/null || die "kaze-shell exited before acquiring Notifications"
    if [[ "$(busctl --user --auto-start=no --timeout=1s call org.freedesktop.DBus \
        /org/freedesktop/DBus org.freedesktop.DBus GetConnectionUnixProcessID \
        s org.freedesktop.Notifications 2>/dev/null)" == "u $shell_pid" ]]; then
        notifications_ready=true
        break
    fi
    sleep 0.1
done
[[ "$notifications_ready" == true ]] || die "kaze-shell did not acquire Notifications on the private bus"

python3 "$repo_dir/tests/bench/live_soak.py" --sock "$KAZE_SOCK" --pid "$shell_pid" \
    --out "$out_dir" --wallpaper-fixture "$repo_dir/assets/wallpapers/05-kanagawa.jpg" "$@" &
bench_pid=$!
result=0
wait "$bench_pid" || result=$?
bench_pid=""
exit "$result"
INNER
)" bench-live "$REPO_DIR" "$REPORT_DIR" "$BENCH_BIN" --mode "$MODE" --duration "$DURATION" \
    --workers "$WORKERS" --rate "$RATE" --seed "$SEED" "${FAIL_ON_VERDICT[@]}" &
SESSION_PID=$!
trap 'exit 130' INT
trap 'exit 143' TERM
((exit_signal == 0)) || exit "$exit_signal"
wait "$SESSION_PID"
