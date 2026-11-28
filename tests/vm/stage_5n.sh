#!/usr/bin/env bash
# Sourced by verify-kaze-shell.sh after the cold sample.
check_stage_5n() {
    in_session python3 -B -u /home/bench/kaze-dots/tests/vm/stage_5n.py plugins
    local mock="$OVERLAY_PARENT/greetd.log" worker attempt char reply
    in_session python3 -B -u /home/bench/kaze-dots/tests/vm/stage_5n.py greeter >"$mock" 2>&1 &
    worker=$!
    for attempt in 1 2; do
        for _ in {1..35}; do
            ssh_guest "test -f /tmp/kaze-stage-5n/prompt-$attempt" && break
            sleep .12
        done
        ssh_guest "test -f /tmp/kaze-stage-5n/prompt-$attempt"
        sleep .45
        if [[ $attempt == 1 ]]; then
            qmp key tab
            reply=wrong
        else
            in_session grim -o Virtual-1 /tmp/shot-5n-greeter.png
            reply=right
        fi
        for (( i=0; i<${#reply}; i++ )); do
            char=${reply:i:1}
            qmp key "$char" --seconds 0.025
        done
        qmp key ret
    done
    if ! wait "$worker"; then
        cat -- "$mock" >&2
        return 1
    fi
    cat -- "$mock"
    echo '    [PASS] Stage 5N plugin VM, public greeter sync and mock greetd'
}
