#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HEADLESS=false
WATCH=false
SIZE="1280x720"
PRESET=""
MODE=""
NO_BUILD=false
SHOT_DIR="/tmp/kaze-nested-shots"

usage() {
    cat <<'EOF'
Usage: scripts/dev-nested.sh [--headless] [--watch] [--size WxH] [--preset PRESET] [--mode dark|light] [--no-build] [--shot-dir PATH]

Runs an isolated nested Hyprland session with a private D-Bus and XDG tree so
kaze-shell blur, springs, and interactions can be tested without touching the
live host desktop session.

With --watch, monitors .rs files under kaze-shell/crates/ using inotifywait
(300ms debounce), runs debug builds (cargo build -p kaze-app --bin kaze-shell --frozen), and
restarts kaze-shell inside the running nested Hyprland window on green builds.
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --headless)
            HEADLESS=true
            shift
            ;;
        --watch)
            WATCH=true
            shift
            ;;
        --size)
            [ "$#" -ge 2 ] || { echo "dev-nested.sh: --size requires WxH" >&2; exit 2; }
            SIZE="$2"
            shift 2
            ;;
        --preset)
            [ "$#" -ge 2 ] || { echo "dev-nested.sh: --preset requires a value" >&2; exit 2; }
            case "$2" in
                island|zentui|swiss|ghost|caelestia|dynamic-island|hardware-notch|glass-studio|floating-rail|omarchy-rail|swiss-grid|corner-hud|ghost-zero|tui-hacker|retro-90s|cinema-frame)
                    PRESET="$2"
                    ;;
                omarchy) PRESET="zentui" ;;
                *) echo "dev-nested.sh: invalid --preset '$2'" >&2; exit 2 ;;
            esac
            shift 2
            ;;
        --mode)
            [ "$#" -ge 2 ] || { echo "dev-nested.sh: --mode requires dark|light" >&2; exit 2; }
            case "$2" in
                dark|light) MODE="$2" ;;
                *) echo "dev-nested.sh: invalid --mode '$2'" >&2; exit 2 ;;
            esac
            shift 2
            ;;
        --no-build)
            NO_BUILD=true
            shift
            ;;
        --shot-dir)
            [ "$#" -ge 2 ] || { echo "dev-nested.sh: --shot-dir requires a path" >&2; exit 2; }
            SHOT_DIR="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "dev-nested.sh: unknown option '$1'" >&2
            exit 2
            ;;
    esac
done

if [[ ! "$SIZE" =~ ^[0-9]+x[0-9]+$ ]]; then
    echo "dev-nested.sh: --size must match WxH (got '$SIZE')" >&2
    exit 2
fi

for cmd in Hyprland hyprctl dbus-run-session; do
    if ! command -v "$cmd" >/dev/null 2>&1; then
        echo "dev-nested.sh: missing required command '$cmd'" >&2
        exit 1
    fi
done

if [ "$HEADLESS" = true ] && [ "$WATCH" = false ] && ! command -v grim >/dev/null 2>&1; then
    echo "dev-nested.sh: --headless requires 'grim'" >&2
    exit 1
fi

if [ "$WATCH" = true ] && ! command -v inotifywait >/dev/null 2>&1; then
    echo "dev-nested.sh: --watch requires 'inotifywait'" >&2
    exit 1
fi

if [ -n "$PRESET" ] && ! command -v lua >/dev/null 2>&1; then
    echo "dev-nested.sh: --preset requires 'lua'" >&2
    exit 1
fi

if [ "$NO_BUILD" = true ]; then
    if [ -x "$REPO_DIR/kaze-shell/target/debug/kaze-shell" ]; then
        KAZE_BIN="$REPO_DIR/kaze-shell/target/debug/kaze-shell"
    elif [ "$WATCH" = false ] && [ -x "$REPO_DIR/kaze-shell/target/release/kaze-shell" ]; then
        KAZE_BIN="$REPO_DIR/kaze-shell/target/release/kaze-shell"
    else
        echo "dev-nested.sh: no built debug kaze-shell binary found (remove --no-build)" >&2
        exit 1
    fi
else
    (cd "$REPO_DIR/kaze-shell" && cargo build -p kaze-app --bin kaze-shell --frozen)
    KAZE_BIN="$REPO_DIR/kaze-shell/target/debug/kaze-shell"
fi

HOST_WAYLAND_SOCK=""
if [ "$HEADLESS" = false ]; then
    if [ -z "${WAYLAND_DISPLAY:-}" ]; then
        echo "dev-nested.sh: WAYLAND_DISPLAY is not set (use --headless without a Wayland host)" >&2
        exit 1
    fi
    if [[ "$WAYLAND_DISPLAY" == /* ]]; then
        HOST_WAYLAND_SOCK="$WAYLAND_DISPLAY"
    else
        HOST_WAYLAND_SOCK="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/$WAYLAND_DISPLAY"
    fi
    if [ ! -S "$HOST_WAYLAND_SOCK" ]; then
        echo "dev-nested.sh: host Wayland socket not found at $HOST_WAYLAND_SOCK" >&2
        exit 1
    fi
fi

DRM_CARD=""
if [ "$HEADLESS" = true ]; then
    for candidate in /dev/dri/by-path/*00:02.0-card /dev/dri/card1 /dev/dri/card0; do
        if [ -e "$candidate" ]; then
            DRM_CARD="$(realpath -- "$candidate")"
            break
        fi
    done
    if [ -z "$DRM_CARD" ]; then
        echo "dev-nested.sh: no DRM render card available under /dev/dri" >&2
        exit 1
    fi
fi

GPU_ENV=()
for var in __EGL_VENDOR_LIBRARY_FILENAMES __GLX_VENDOR_LIBRARY_NAME MESA_LOADER_DRIVER_OVERRIDE AQ_DRM_DEVICES MESA_SHADER_CACHE_DIR CARGO_HOME RUSTUP_HOME RUSTC_WRAPPER; do
    if [ -n "${!var:-}" ]; then
        GPU_ENV+=("${var}=${!var}")
    fi
done
if [ -z "${MESA_SHADER_CACHE_DIR:-}" ]; then
    GPU_ENV+=("MESA_SHADER_CACHE_DIR=${XDG_CACHE_HOME:-$HOME/.cache}/mesa_shader_cache")
fi

DEV_DIR="$(mktemp -d /tmp/kaze-nested.XXXXXX)"
RT_BASE="$(mktemp -d /tmp/kn.XXXXXX)"
chmod 700 -- "$DEV_DIR" "$RT_BASE"
SESSION_PID=""

cleanup() {
    local inner_pid=""
    if [ -f "$DEV_DIR/inner.pid" ]; then
        inner_pid="$(<"$DEV_DIR/inner.pid")"
        if [ -n "$inner_pid" ] && kill -0 "$inner_pid" 2>/dev/null; then
            kill -TERM "$inner_pid" 2>/dev/null || true
        fi
    fi
    if [ -n "$SESSION_PID" ] && kill -0 "$SESSION_PID" 2>/dev/null; then
        for _ in $(seq 1 30); do
            kill -0 "$SESSION_PID" 2>/dev/null || break
            sleep 0.1
        done
        if kill -0 "$SESSION_PID" 2>/dev/null; then
            kill -TERM "$SESSION_PID" 2>/dev/null || true
            wait "$SESSION_PID" 2>/dev/null || true
        fi
    fi
    fusermount3 -u "$DEV_DIR/runtime/gvfs" 2>/dev/null || fusermount -u "$DEV_DIR/runtime/gvfs" 2>/dev/null || true
    rm -rf -- "$RT_BASE" "$DEV_DIR"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

mkdir -m 700 -- "$DEV_DIR/runtime" "$DEV_DIR/config" "$DEV_DIR/state" "$DEV_DIR/cache" "$DEV_DIR/data"
mkdir -p -- "$DEV_DIR/config/kaze-shell" "$DEV_DIR/config/hypr" "$DEV_DIR/data/kaze-dots/lua"
ln -s -- "$DEV_DIR/runtime" "$RT_BASE/r"
NESTED_RT="$RT_BASE/r"

cp -- "$REPO_DIR/config/kaze-shell/config.toml" "$DEV_DIR/config/kaze-shell/config.toml"
ln -s -- "$REPO_DIR/config/kaze-shell/palettes" "$DEV_DIR/config/kaze-shell/palettes"

if [ -n "$PRESET" ]; then
    PATH="$(dirname -- "$KAZE_BIN"):$PATH" \
    XDG_CONFIG_HOME="$DEV_DIR/config" \
    XDG_STATE_HOME="$DEV_DIR/state" \
    XDG_DATA_HOME="$DEV_DIR/data" \
    KAZE_DOTS_DIR="$REPO_DIR" \
    KAZE_STYLE_QUIET=1 \
    "$REPO_DIR/bin/kaze-style" --no-reload "$PRESET" >/dev/null
fi

WALL_PATH="$REPO_DIR/assets/wallpapers/05-kanagawa.jpg"
WALL_DIR="$REPO_DIR/assets/wallpapers"
awk -v mode="$MODE" -v wpath="$WALL_PATH" -v wdir="$WALL_DIR" '
    /^\[/ { section = $0 }
    section == "[theme]" && mode != "" && /^[[:space:]]*mode[[:space:]]*=/ {
        printf "mode = \"%s\"\n", mode
        next
    }
    (section == "[wallpaper]" || section == "[wallpaper.default]") && wpath != "" && /^[[:space:]]*path[[:space:]]*=/ {
        printf "path = \"%s\"\n", wpath
        next
    }
    section == "[wallpaper]" && wdir != "" && /^[[:space:]]*directory[[:space:]]*=/ {
        printf "directory = \"%s\"\n", wdir
        next
    }
    { print }
' "$DEV_DIR/config/kaze-shell/config.toml" > "$DEV_DIR/config/kaze-shell/config.toml.tmp"
mv -f -- "$DEV_DIR/config/kaze-shell/config.toml.tmp" "$DEV_DIR/config/kaze-shell/config.toml"

ln -s -- "$REPO_DIR/lua/kaze" "$DEV_DIR/data/kaze-dots/lua/kaze"
for f in env.lua core.lua rules.lua; do
    ln -s -- "$REPO_DIR/hypr/$f" "$DEV_DIR/config/hypr/$f"
done
printf 'return {}\n' > "$DEV_DIR/config/hypr/user.lua"

HYPR_CFG="$DEV_DIR/config/hypr/nested.lua"
if [ "$HEADLESS" = true ]; then
    MONITOR_BLOCK="$(cat <<EOF
hl.monitor({ output = "", disabled = true })
hl.monitor({ output = "HEADLESS-1", mode = "${SIZE}@60", position = "0x0", scale = 1 })
EOF
)"
    EXTRA_BLOCK='hl.config({ xwayland = { enabled = false }, misc = { disable_splash_rendering = true }, debug = { disable_logs = false } })'
else
    MONITOR_BLOCK="$(cat <<EOF
hl.monitor({ output = "WAYLAND-1", mode = "${SIZE}@60", position = "0x0", scale = 1 })
hl.monitor({ output = "", mode = "${SIZE}@60", position = "0x0", scale = 1 })
EOF
)"
    EXTRA_BLOCK='hl.config({ misc = { disable_splash_rendering = true }, debug = { disable_logs = false } })'
fi

cat > "$HYPR_CFG" <<EOF
package.path = table.concat({
    "${DEV_DIR}/data/kaze-dots/lua/?.lua",
    "${DEV_DIR}/data/kaze-dots/lua/?/init.lua",
    "${DEV_DIR}/config/hypr/?.lua",
    package.path,
}, ";")

local cfg = require("kaze.hypr_user").load()
local ok_theme, kaze_theme = pcall(require, "kaze-theme")
if not (ok_theme and type(kaze_theme) == "table") then
    kaze_theme = nil
end

package.loaded["kaze._ctx"] = {
    cfg = cfg,
    theme = kaze_theme,
}

${MONITOR_BLOCK}
require("core")
require("rules")
${EXTRA_BLOCK}

if kaze_theme and type(kaze_theme.apply_theme) == "function" then
    kaze_theme.apply_theme()
end
EOF

if [ "$HEADLESS" = true ]; then
    mkdir -p -- "$SHOT_DIR"
fi

env -i \
    HOME="$HOME" \
    USER="${USER:-$(id -un)}" \
    LOGNAME="${LOGNAME:-$(id -un)}" \
    PATH="$PATH" \
    TERM="${TERM:-xterm-256color}" \
    LANG="${LANG:-C.UTF-8}" \
    "${GPU_ENV[@]}" \
    XDG_RUNTIME_DIR="$NESTED_RT" \
    XDG_CONFIG_HOME="$DEV_DIR/config" \
    XDG_STATE_HOME="$DEV_DIR/state" \
    XDG_CACHE_HOME="$DEV_DIR/cache" \
    XDG_DATA_HOME="$DEV_DIR/data" \
    HYPRLAND_CONFIG="$HYPR_CFG" \
    HYPRLAND_NO_SD_VARS=1 \
    HYPRLAND_NO_SD_NOTIFY=1 \
    HYPRLAND_NO_SD_TARGET=1 \
    HYPRLAND_NO_CRASHREPORTER=1 \
    GVFS_DISABLE_FUSE=1 \
    GIO_USE_VFS=local \
    KAZE_NESTED_DEV_DIR="$DEV_DIR" \
    KAZE_NESTED_REPO="$REPO_DIR" \
    KAZE_NESTED_BIN="$KAZE_BIN" \
    KAZE_NESTED_HEADLESS="$HEADLESS" \
    KAZE_NESTED_WATCH="$WATCH" \
    KAZE_NESTED_HOST_WL="$HOST_WAYLAND_SOCK" \
    KAZE_NESTED_DRM_CARD="$DRM_CARD" \
    KAZE_NESTED_SHOT_DIR="$SHOT_DIR" \
    dbus-run-session -- bash -euo pipefail -c '
echo "$$" > "$KAZE_NESTED_DEV_DIR/inner.pid"
HYPR_PID=""
SHELL_PID=""
WATCH_PID=""

stop_pid() {
    local pid="$1"
    [ -n "$pid" ] || return 0
    if kill -0 "$pid" 2>/dev/null; then
        kill -TERM "$pid" 2>/dev/null || true
        for _ in $(seq 1 25); do
            kill -0 "$pid" 2>/dev/null || return 0
            sleep 0.1
        done
        kill -KILL "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
    fi
}

inner_cleanup() {
    stop_pid "$WATCH_PID"
    stop_pid "$SHELL_PID"
    stop_pid "$HYPR_PID"
    exec 3>&- 2>/dev/null || true
}
trap inner_cleanup EXIT INT TERM

if [ "$KAZE_NESTED_HEADLESS" = true ]; then
    LIBSEAT_BACKEND=noop \
    AQ_DRM_DEVICES="$KAZE_NESTED_DRM_CARD" \
    __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
    Hyprland -c "$HYPRLAND_CONFIG" >"$KAZE_NESTED_DEV_DIR/hyprland.log" 2>&1 &
    HYPR_PID=$!
else
    WAYLAND_DISPLAY="$KAZE_NESTED_HOST_WL" \
    Hyprland -c "$HYPRLAND_CONFIG" >"$KAZE_NESTED_DEV_DIR/hyprland.log" 2>&1 &
    HYPR_PID=$!
fi

SIG=""
WL_NAME=""
for _ in $(seq 1 80); do
    if ! kill -0 "$HYPR_PID" 2>/dev/null; then
        echo "dev-nested.sh: nested Hyprland exited early" >&2
        tail -n 30 "$KAZE_NESTED_DEV_DIR/hyprland.log" >&2 || true
        exit 1
    fi
    if [ -d "$XDG_RUNTIME_DIR/hypr" ]; then
        for d in "$XDG_RUNTIME_DIR/hypr"/*; do
            if [ -S "$d/.socket.sock" ]; then
                SIG="$(basename -- "$d")"
                break
            fi
        done
    fi
    for s in "$XDG_RUNTIME_DIR"/wayland-*; do
        if [ -S "$s" ]; then
            WL_NAME="$(basename -- "$s")"
            break
        fi
    done
    if [ -n "$SIG" ] && [ -n "$WL_NAME" ]; then
        break
    fi
    sleep 0.1
done

if [ -z "$SIG" ] || [ -z "$WL_NAME" ]; then
    echo "dev-nested.sh: timed out waiting for nested Hyprland sockets" >&2
    tail -n 30 "$KAZE_NESTED_DEV_DIR/hyprland.log" >&2 || true
    exit 1
fi

export HYPRLAND_INSTANCE_SIGNATURE="$SIG"
export WAYLAND_DISPLAY="$WL_NAME"
export XDG_CURRENT_DESKTOP="Hyprland"
export XDG_SESSION_TYPE="wayland"

if [ "$KAZE_NESTED_HEADLESS" = true ]; then
    hyprctl output create headless HEADLESS-1 >/dev/null
    for _ in $(seq 1 30); do
        if hyprctl monitors 2>/dev/null | grep -q "HEADLESS-1"; then
            break
        fi
        sleep 0.1
    done
fi

start_shell() {
    "$KAZE_NESTED_BIN" daemon >"$KAZE_NESTED_DEV_DIR/kaze-shell.log" 2>&1 &
    SHELL_PID=$!
    for _ in $(seq 1 80); do
        if ! kill -0 "$SHELL_PID" 2>/dev/null; then
            echo "dev-nested.sh: kaze-shell daemon exited early" >&2
            tail -n 30 "$KAZE_NESTED_DEV_DIR/kaze-shell.log" >&2 || true
            return 1
        fi
        if "$KAZE_NESTED_BIN" msg ping >/dev/null 2>&1; then
            if hyprctl layers 2>/dev/null | grep -q "namespace: kaze-"; then
                return 0
            fi
        fi
        sleep 0.1
    done
    echo "dev-nested.sh: kaze-shell did not map a layer surface in time" >&2
    tail -n 30 "$KAZE_NESTED_DEV_DIR/kaze-shell.log" >&2 || true
    return 1
}

if ! start_shell; then
    exit 1
fi

printf "export XDG_RUNTIME_DIR=%q WAYLAND_DISPLAY=%q HYPRLAND_INSTANCE_SIGNATURE=%q\n" \
    "$XDG_RUNTIME_DIR" "$WAYLAND_DISPLAY" "$HYPRLAND_INSTANCE_SIGNATURE"

wait_settled() {
    for _ in $(seq 1 60); do
        if "$KAZE_NESTED_BIN" inspect 2>/dev/null | grep -q "\"animating_surfaces\":[[:space:]]*0"; then
            sleep 0.1
            return 0
        fi
        sleep 0.1
    done
}

if [ "$KAZE_NESTED_WATCH" = true ]; then
    WATCH_FIFO="$KAZE_NESTED_DEV_DIR/watch.fifo"
    mkfifo -m 600 "$WATCH_FIFO"
    exec 3<>"$WATCH_FIFO"
    inotifywait -r -q -m \
        -e close_write,moved_to,create,delete \
        --include "\.rs$" \
        --format "%w%f" \
        "$KAZE_NESTED_REPO/kaze-shell/crates" >&3 2>"$KAZE_NESTED_DEV_DIR/watch.log" &
    WATCH_PID=$!
    echo "[watch] monitoring $KAZE_NESTED_REPO/kaze-shell/crates (*.rs, 300ms debounce); kaze-shell PID $SHELL_PID"
    while kill -0 "$HYPR_PID" 2>/dev/null && kill -0 "$WATCH_PID" 2>/dev/null; do
        changed_file=""
        if ! IFS= read -r -t 0.5 -u 3 changed_file; then
            continue
        fi
        while IFS= read -r -t 0.3 -u 3 next_file; do
            changed_file="$next_file"
        done
        kill -0 "$HYPR_PID" 2>/dev/null || break
        rel_path="${changed_file#"$KAZE_NESTED_REPO/"}"
        echo "[watch] change detected ($rel_path); building debug kaze-shell..."
        t0="$(date +%s%3N)"
        if (cd "$KAZE_NESTED_REPO/kaze-shell" && cargo build -p kaze-app --bin kaze-shell --frozen); then
            kill -0 "$HYPR_PID" 2>/dev/null || break
            stop_pid "$SHELL_PID"
            SHELL_PID=""
            if start_shell; then
                t1="$(date +%s%3N)"
                echo "[watch] restarted kaze-shell (PID $SHELL_PID) in $((t1 - t0)) ms"
            else
                echo "[watch] kaze-shell failed to start after rebuild; waiting for next save" >&2
            fi
        else
            echo "[watch] build failed; keeping Hyprland (PID $HYPR_PID) and kaze-shell (PID $SHELL_PID) running" >&2
        fi
    done
elif [ "$KAZE_NESTED_HEADLESS" = true ]; then
    for _ in $(seq 1 80); do
        if "$KAZE_NESTED_BIN" inspect 2>/dev/null | grep -q "\"wallpaper_count\":[[:space:]]*[1-9]"; then
            break
        fi
        sleep 0.1
    done
    if [ -f "$XDG_CONFIG_HOME/hypr/kaze-theme.lua" ]; then
        hyprctl reload >/dev/null 2>&1 || true
    fi
    hyprctl dismissnotify -1 >/dev/null 2>&1 || true
    wait_settled
    grim -o HEADLESS-1 "$KAZE_NESTED_SHOT_DIR/nested_idle.png"
    "$KAZE_NESTED_BIN" msg cc-open home >/dev/null 2>&1 || true
    for _ in $(seq 1 30); do
        if hyprctl layers 2>/dev/null | grep -q "namespace: kaze-panel"; then
            break
        fi
        sleep 0.1
    done
    wait_settled
    grim -o HEADLESS-1 "$KAZE_NESTED_SHOT_DIR/nested_cc.png"
    "$KAZE_NESTED_BIN" msg cc-close >/dev/null 2>&1 || true
    for _ in $(seq 1 30); do
        if ! hyprctl layers 2>/dev/null | grep -q "namespace: kaze-panel"; then
            break
        fi
        sleep 0.1
    done
    wait_settled
    "$KAZE_NESTED_BIN" msg launcher-open >/dev/null 2>&1 || true
    for _ in $(seq 1 30); do
        if hyprctl layers 2>/dev/null | grep -q "namespace: kaze-panel"; then
            break
        fi
        sleep 0.1
    done
    wait_settled
    grim -o HEADLESS-1 "$KAZE_NESTED_SHOT_DIR/nested_launcher.png"
    "$KAZE_NESTED_BIN" msg launcher-close >/dev/null 2>&1 || true
    echo "Captured headless screenshots in $KAZE_NESTED_SHOT_DIR"
else
    echo "Nested Hyprland running (PID $HYPR_PID). Close window or press Ctrl+C to stop."
    wait "$HYPR_PID"
fi
' &
SESSION_PID=$!
wait "$SESSION_PID"
