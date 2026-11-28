#!/usr/bin/env python3
"""Inject real keyboard/tablet events into the isolated 1920x1080 QEMU guest."""
import argparse
import json
import socket
import time


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("socket")
    actions = p.add_subparsers(dest="action", required=True)
    key = actions.add_parser("key")
    key.add_argument("keys", nargs="+")
    key.add_argument("--seconds", type=float, default=.08)
    for name in ("move", "click", "drag"):
        pointer = actions.add_parser(name)
        pointer.add_argument("x", type=int)
        pointer.add_argument("y", type=int)
        if name != "move":
            pointer.add_argument("--button", choices=("left", "middle", "right"), default="left")
        if name == "drag":
            pointer.add_argument("end_x", type=int)
            pointer.add_argument("end_y", type=int)
            pointer.add_argument("--steps", type=int, default=1)
            pointer.add_argument("--duration", type=float, default=0.1)
    args = p.parse_args()

    with socket.socket(socket.AF_UNIX) as conn:
        conn.settimeout(5)
        conn.connect(args.socket)
        with conn.makefile("rwb") as wire:
            assert "QMP" in json.loads(wire.readline()), "not a QEMU monitor"

            def invoke(name, **arguments):
                wire.write(json.dumps({"execute": name, "arguments": arguments}).encode() + b"\n")
                wire.flush()
                while True:
                    reply = json.loads(wire.readline())
                    if "error" in reply:
                        raise RuntimeError(reply["error"])
                    if "return" in reply:
                        return

            def send(*events):
                invoke("input-send-event", events=list(events))

            def move(x, y):
                assert 0 <= x < 1920 and 0 <= y < 1080, "coordinates outside the test output"
                send(*({"type": "abs", "data": {"axis": axis, "value": round(32767 * pos / limit)}}
                       for axis, pos, limit in (("x", x, 1919), ("y", y, 1079))))

            invoke("qmp_capabilities")
            if args.action == "key":
                for down, keys in ((True, args.keys), (False, reversed(args.keys))):
                    send(*({"type": "key", "data": {"down": down, "key": {"type": "qcode", "data": key}}}
                           for key in keys))
                    if down:
                        time.sleep(args.seconds)
            else:
                move(args.x, args.y)
                if args.action != "move":
                    time.sleep(.1)
                    send({"type": "btn", "data": {"down": True, "button": args.button}})
                    time.sleep(.1)
                    if args.action == "drag":
                        start = time.monotonic()
                        for step in range(1, max(1, args.steps) + 1):
                            ratio = step / max(1, args.steps)
                            time.sleep(max(0, start + ratio * args.duration - time.monotonic()))
                            move(round(args.x + ratio * (args.end_x - args.x)),
                                 round(args.y + ratio * (args.end_y - args.y)))
                        time.sleep(.03)
                    send({"type": "btn", "data": {"down": False, "button": args.button}})


if __name__ == "__main__":
    main()
