"""Minimal Wayland server for the patched dwl workspace contract (no rendering)."""

import socket
import struct
import sys


def words(*values):
    return struct.pack(f"={len(values)}I", *values)


def string(text):
    data = text.encode() + b"\0"
    return words(len(data)) + data.ljust((len(data) + 3) & ~3, b"\0")


def serve(listener):
    globals_ = [("wl_compositor", 4), ("wl_shm", 1), ("zwlr_layer_shell_v1", 4),
                ("wl_output", 4), ("zdwl_ipc_manager_v2", 1)]
    conn, _ = listener.accept()
    with conn, conn.makefile("rb") as stream:
        def event(oid, opcode, body=b""):
            conn.sendall(words(oid, ((len(body) + 8) << 16) | opcode) + body)

        def tags(oid, active):
            event(oid, 1, words(1))  # active output
            event(oid, 2, words(0, int(active == 0), 1, int(active == 0)))
            event(oid, 2, words(1, 2 | int(active == 1), 2, int(active == 1)))
            event(oid, 5, string("foot"))
            event(oid, 7)  # frame

        objects = {1: "wl_display"}
        while header := stream.read(8):
            oid, request = struct.unpack("=II", header)
            body = stream.read((request >> 16) - 8)
            opcode = request & 0xffff
            match objects[oid], opcode:
                case "wl_display", 0:  # sync
                    callback, = struct.unpack("=I", body)
                    event(callback, 0, words(0))
                    event(1, 1, words(callback))
                case "wl_display", 1:  # get_registry
                    registry, = struct.unpack("=I", body)
                    objects[registry] = "wl_registry"
                    for i, (name, version) in enumerate(globals_, 1):
                        event(registry, 0, words(i) + string(name) + words(version))
                case "wl_registry", 0:  # bind
                    global_id, = struct.unpack_from("=I", body)
                    version, new_id = struct.unpack("=II", body[-8:])
                    interface, max_version = globals_[global_id - 1]
                    assert version <= max_version
                    objects[new_id] = interface
                    if interface == "wl_shm":
                        event(new_id, 0, words(0))  # ARGB8888
                    elif interface == "wl_output":
                        event(new_id, 0, words(0, 0, 0, 0, 0) + string("Mock") + string("Screen") + words(0))
                        event(new_id, 1, words(3, 1920, 1080, 60000))
                        event(new_id, 3, words(1))
                        event(new_id, 4, string("MOCK-1"))
                        event(new_id, 2)  # done
                    elif interface == "zdwl_ipc_manager_v2":
                        event(new_id, 0, words(2))  # tag count
                case "zdwl_ipc_manager_v2", 1:  # get_output
                    new_id, output = struct.unpack("=II", body)
                    assert objects[output] == "wl_output"
                    objects[new_id] = "zdwl_ipc_output_v2"
                    tags(new_id, 0)
                case "zdwl_ipc_output_v2", 1:  # set_tags
                    assert struct.unpack("=II", body) == (2, 0), "wrong tag mask"
                    tags(oid, 1)
                case _:
                    raise RuntimeError(f"unexpected request {objects[oid]}.{opcode}")


if __name__ == "__main__":
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind(sys.argv[1])
        listener.listen(1)
        serve(listener)
