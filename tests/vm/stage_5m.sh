#!/usr/bin/env bash
# Sourced by verify-kaze-shell.sh after the guest's cold sample. All input goes to QMP.

settings_rect() {
    in_session hyprctl -j clients | python3 -c '
import json, sys
clients = [client for client in json.load(sys.stdin) if client["class"] == "kaze-settings"]
if len(clients) != 1:
    sys.exit(1)
window = clients[0]
assert window["floating"], window
print(*window["at"], *window["size"])
'
}

wait_settings_rect() {
    local bounds
    for _ in {1..30}; do
        if bounds=$(settings_rect); then
            printf '%s\n' "$bounds"
            return
        fi
        sleep 0.12
    done
    echo 'FAIL: kaze-settings did not map an xdg_toplevel' >&2
    return 1
}

wait_settings_closed() {
    for _ in {1..30}; do
        settings_rect >/dev/null || return 0
        sleep 0.12
    done
    echo 'FAIL: compositor did not close kaze-settings' >&2
    return 1
}

settings_usage() {
    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
export XDG_RUNTIME_DIR="/run/user/$(id -u)"
pid=$(systemctl --user show -p MainPID --value kaze-shell.service)
pss=$(sudo -n /usr/bin/awk "/^Pss:/ {print \$2}" "/proc/$pid/smaps_rollup")
fds=$(sudo -n /usr/bin/ls -l "/proc/$pid/fd" | grep -c memfd || true)
printf '%s %s %s\n' "$pid" "$pss" "$fds"
GUEST
}

check_stage_5m() {
    local pid start_pss start_fd end_pid end_pss end_fd left top width height
    read -r pid start_pss start_fd < <(settings_usage)
    qmp key meta_l comma
    read -r left top width height < <(wait_settings_rect)
    [[ $width == 980 && $height == 680 ]]
    in_session grim -o Virtual-1 /tmp/shot-5m-settings.png
    qmp key meta_l q
    wait_settings_closed
    sleep 0.5
    read -r end_pid end_pss end_fd < <(settings_usage)
    echo "    Settings close: PSS ${start_pss}→${end_pss} KiB, memfd ${start_fd}→${end_fd}"
    if [[ $pid != "$end_pid" || $end_fd != "$start_fd" ]] || (( end_pss > start_pss + 1536 )); then
        echo 'FAIL: Settings close did not return to the prior PID, memfd and PSS budget' >&2
        return 1
    fi

    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
sha256sum "$HOME/.config/kaze-shell/config.toml" > /tmp/stage-5m-config.sha256
path="${XDG_STATE_HOME:-$HOME/.local/state}/kaze/settings.toml"
mkdir -p -- "$(dirname -- "$path")"
tmp=$(mktemp "${path}.probe.XXXXXX")
cat > "$tmp" <<'SETTINGS'
# Manual choices
[bar] # bar header
corner_radius = 3.0 # rounding note
end_slots = ["clock", "bat"] # widgets note

[accessibility]
font_scale = 1.0 # font note
sync_gnome_text_scale = false
SETTINGS
mv -- "$tmp" "$path"
GUEST
    in_session kaze-shell msg reload >/dev/null

    local count_file="$OVERLAY_PARENT/settings-writes" watcher
    in_session kaze-shell msg settings-open system >/dev/null
    read -r left top width height < <(wait_settings_rect)
    sleep 0.25
    qmp key ctrl f
    local char
    for char in r o u n d i n g; do qmp key "$char" --seconds 0.035; done
    qmp key ret
    sleep 0.2
    ssh_guest 'python3 -B -' > "$count_file" <<'PY' &
import os
from pathlib import Path
import time
p = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "kaze/settings.toml"
count, previous = 0, p.stat().st_ino
end = time.monotonic() + 2.5
while time.monotonic() < end:
    current = p.stat().st_ino
    if current != previous:
        count += 1
        previous = current
    time.sleep(0.008)
print(count)
PY
    watcher=$!
    sleep 0.3
    qmp drag "$((left + 583))" "$((top + 170))" "$((left + 833))" "$((top + 170))" --steps 50 --duration 1
    wait "$watcher"
    local writes
    read -r writes < "$count_file"
    echo "    Settings slider 50 steps: $writes atomic write(s)"
    (( writes >= 1 && writes <= 10 ))

    in_session kaze-shell msg settings-open bar:end_slots >/dev/null
    sleep 0.25
    qmp click "$((left + 680))" "$((top + 165))"
    qmp drag "$((left + 267))" "$((top + 164))" "$((left + 267))" "$((top + 216))"
    in_session kaze-shell msg settings-open accessibility:font_scale >/dev/null
    sleep 0.25
    qmp click "$((left + 660))" "$((top + 165))"
    sleep 0.4

    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
sha256sum -c /tmp/stage-5m-config.sha256
python3 -B - <<'PY'
import os
from pathlib import Path
import tomllib
p = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "kaze/settings.toml"
raw = p.read_text()
for comment in ("# Manual choices", "# bar header", "# rounding note", "# widgets note", "# font note"):
    assert raw.count(comment) == 1, raw
cfg = tomllib.loads(raw)
assert cfg["bar"]["corner_radius"] > 10, cfg["bar"]
assert cfg["bar"]["end_slots"] == ["bat", "clock"], cfg["bar"]
assert cfg["accessibility"]["font_scale"] > 1, cfg["accessibility"]
PY
GUEST
    qmp key ctrl z
    sleep 0.25
    in_session kaze-shell inspect | python3 -c 'import json,sys; assert json.load(sys.stdin)["effective_font_scale"] == 1.0'
    in_session kaze-shell msg settings-open widget:clock >/dev/null
    in_session kaze-shell inspect | python3 -c 'import json,sys; assert json.load(sys.stdin)["last_settings_target"] == "widget:clock"'
    wait_settings_rect >/dev/null
    in_session grim -o Virtual-1 /tmp/shot-5m-widget.png
    qmp key meta_l q
    wait_settings_closed
    echo '    [PASS] Stage 5M window, slider debounce, widget order, undo and config preservation'
}
