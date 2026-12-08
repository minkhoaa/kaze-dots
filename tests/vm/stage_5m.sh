#!/usr/bin/env bash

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
    local pid start_pss start_fd end_pid end_pss end_fd width height
    read -r pid start_pss start_fd < <(settings_usage)
    qmp key meta_l comma
    read -r _ _ width height < <(wait_settings_rect)
    [[ $width == 980 && $height == 680 ]]
    in_session grim -o Virtual-1 /tmp/shot-5m-settings.png
    qmp key meta_l q
    wait_settings_closed
    sleep 0.5
    read -r end_pid end_pss end_fd < <(settings_usage)
    echo "    Settings close: PSS ${start_pss}->${end_pss} KiB, memfd ${start_fd}->${end_fd}"
    if [[ $pid != "$end_pid" ]] || (( end_fd > start_fd || end_pss > start_pss + 1536 )); then
        echo 'FAIL: Settings close did not return to the prior PID, memfd and PSS budget' >&2
        return 1
    fi

    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
sha256sum "$HOME/.config/kaze-shell/config.toml" > /tmp/stage-5m-config.sha256
path="${XDG_STATE_HOME:-$HOME/.local/state}/kaze-shell/settings.toml"
mkdir -p -- "$(dirname -- "$path")"
tmp=$(mktemp "${path}.probe.XXXXXX")
cat > "$tmp" <<'SETTINGS'
[shell]
corner_radius_scale = 0.5

[accessibility]
font_scale = 1.0
SETTINGS
mv -- "$tmp" "$path"
GUEST
    in_session kaze-shell msg reload >/dev/null

    local count_file="$OVERLAY_PARENT/settings-writes" watcher
    ssh_guest 'python3 -B -' > "$count_file" <<'PY' &
import os
from pathlib import Path
import time
p = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "kaze-shell/settings.toml"
count, previous = 0, p.stat().st_ino
end = time.monotonic() + 2.5
while time.monotonic() < end:
    current = p.stat().st_ino
    if current != previous:
        count += 1
        previous = current
    time.sleep(0.01)
print(count)
PY
    watcher=$!
    sleep 0.25
    in_session kaze-shell msg config-set shell.corner_radius_scale 1.25 >/dev/null
    in_session kaze-shell msg config-set accessibility.font_scale 1.25 >/dev/null
    wait "$watcher"
    local writes
    read -r writes < "$count_file"
    echo "    Settings override updates: $writes atomic write(s)"
    (( writes >= 1 && writes <= 10 ))

    in_session kaze-shell inspect | python3 -c 'import json,sys; assert abs(json.load(sys.stdin)["effective_font_scale"] - 1.25) < 0.01'

    ssh_guest 'bash -s' <<'GUEST'
set -euo pipefail
sha256sum -c /tmp/stage-5m-config.sha256
python3 -B - <<'PY'
import os
from pathlib import Path
import tomllib
p = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "kaze-shell/settings.toml"
cfg = tomllib.loads(p.read_text())
assert abs(cfg["shell"]["corner_radius_scale"] - 1.25) < 0.01, cfg["shell"]
assert abs(cfg["accessibility"]["font_scale"] - 1.25) < 0.01, cfg["accessibility"]
PY
GUEST

    in_session kaze-shell msg config-set accessibility.font_scale 1.0 >/dev/null
    in_session kaze-shell inspect | python3 -c 'import json,sys; assert abs(json.load(sys.stdin)["effective_font_scale"] - 1.0) < 0.01'
    in_session kaze-shell msg settings-open bar >/dev/null
    in_session kaze-shell inspect | python3 -c 'import json,sys; assert json.load(sys.stdin)["last_settings_target"] == "bar"'
    in_session kaze-shell msg settings-open widget:clock >/dev/null
    in_session kaze-shell inspect | python3 -c 'import json,sys; assert json.load(sys.stdin)["last_settings_target"] == "widget:clock"'
    wait_settings_rect >/dev/null
    sleep 0.3
    in_session grim -o Virtual-1 /tmp/shot-5m-widget.png
    qmp key meta_l q
    wait_settings_closed
    echo '    [PASS] Stage 5M window, atomic settings.toml overrides, deep-links and config preservation'
}
