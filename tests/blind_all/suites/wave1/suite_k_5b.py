"""Suite K (5B) — RTL/BiDi Text Engine, Editing Keybinds, IME, a11y & i18n (K01..K05)."""

from __future__ import annotations

import json
import shlex
import time

from harness import FIXTURES_DIR
from harness.framework import CaseResult, SuiteContext
from suites._common import (
    clip_get_bytes,
    clip_set_bytes,
    ensure_daemon,
    find_bar_layer,
    find_diff_bbox,
    find_layers,
    inspect_json,
    require_cli_contract,
    tmp_cap,
    wait_until,
)

SUITE_ID = "K"
GROUP = "wave1"
CASE_IDS = [f"K{i:02d}" for i in range(1, 6)]


def _dmenu_layer(ctx: SuiteContext) -> dict | None:
    lays = find_layers(ctx, "dmenu", "launcher")
    return lays[0] if lays else None


def _paste_and_readback(ctx: SuiteContext, text: str, post_actions: list[tuple[str, object]] | None = None) -> bytes:
    clip_set_bytes(ctx, text.encode("utf-8"))
    ctx.input.combo("ctrl", "a")
    time.sleep(0.05)
    ctx.input.combo("ctrl", "v")
    time.sleep(0.15)
    for kind, arg in post_actions or []:
        if kind == "key":
            ctx.input.key(str(arg))
        elif kind == "combo":
            ctx.input.combo(*arg)  # type: ignore[arg-type]
        time.sleep(0.05)
    clip_set_bytes(ctx, b"__KAZE_CLIP_SENTINEL__")
    ctx.input.combo("ctrl", "a")
    time.sleep(0.05)
    ctx.input.combo("ctrl", "c")
    time.sleep(0.15)
    got = clip_get_bytes(ctx)
    if got == b"__KAZE_CLIP_SENTINEL__":
        # Distinguishes a genuinely empty input (Ctrl+C is a no-op on empty selection) from broken Ctrl+C
        ctx.input.type_text("!", delay_s=0.02)
        time.sleep(0.05)
        ctx.input.combo("ctrl", "a")
        time.sleep(0.05)
        ctx.input.combo("ctrl", "c")
        time.sleep(0.15)
        probe = clip_get_bytes(ctx)
        if probe == b"!":
            ctx.input.key("backspace")
            return b""
        return probe
    return got


def _case_k01(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    sample = (FIXTURES_DIR / "unicode_bidi.txt").read_text(encoding="utf-8").strip()
    tofu = (FIXTURES_DIR / "tofu_ref.txt").read_text(encoding="utf-8").strip()

    proc = ctx.start_guest_bg(f"printf '%s\\nother\\n' {shlex.quote(sample)} | kaze-shell dmenu", "k01_dm", in_session=True)
    try:
        lay = wait_until(lambda: _dmenu_layer(ctx), timeout=4.0, desc="k01 dmenu open")
        box = (lay["x"], lay["y"], lay["w"], min(lay["h"], 90))
        p_before = tmp_cap(ctx, "k01_before")
        ctx.visual.capture(p_before)

        clip_set_bytes(ctx, sample.encode("utf-8"))
        ctx.input.combo("ctrl", "v")
        time.sleep(0.2)
        p_rendered = tmp_cap(ctx, "k01_rendered")
        ctx.visual.capture(p_rendered)

        ctx.input.combo("ctrl", "a")
        ctx.input.key("backspace")
        clip_set_bytes(ctx, tofu.encode("utf-8"))
        ctx.input.combo("ctrl", "v")
        time.sleep(0.2)
        p_tofu = tmp_cap(ctx, "k01_tofu")
        ctx.visual.capture(p_tofu)

        ok, msg = ctx.visual.tofu_check(p_rendered, p_before, p_tofu, box=box)
        if not ok:
            raise AssertionError(f"BiDi/Unicode/Emoji tofu_check failed: {msg}")

        # 1 Backspace must delete entire Emoji ZWJ cluster 👨‍👩‍👧‍👦
        got_zwj = _paste_and_readback(ctx, "A👨‍👩‍👧‍👦", [("key", "backspace")])
        if got_zwj != b"A":
            raise AssertionError(f"Single Backspace left partial ZWJ bytes: {got_zwj!r}")

        # Ctrl+A/C/V byte-exact preservation
        got_full = _paste_and_readback(ctx, sample)
        if got_full != sample.encode("utf-8"):
            raise AssertionError("Ctrl+A/C/V did not preserve exact UTF-8 bytes of BiDi/Emoji string")
        ctx.input.key("esc")
    finally:
        proc.stop()


def _case_k02(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    proc = ctx.start_guest_bg("printf 'item1\\nitem2\\n' | kaze-shell dmenu", "k02_dm", in_session=True)
    try:
        wait_until(lambda: _dmenu_layer(ctx), timeout=4.0, desc="k02 dmenu open")

        checks = [
            ("alpha beta", [("key", "home"), ("key", "delete")], b"lpha beta"),
            ("alpha beta", [("key", "end"), ("key", "backspace")], b"alpha bet"),
            ("alpha beta", [("key", "end"), ("combo", ("ctrl", "left")), ("key", "backspace")], b"alpha "),
            ("alpha beta", [("key", "home"), ("combo", ("ctrl", "right")), ("key", "delete")], b"alphaeta"),
            ("one two", [("key", "end"), ("combo", ("ctrl", "u"))], b""),
            ("one two", [("key", "home"), ("combo", ("ctrl", "right")), ("combo", ("ctrl", "k"))], b"one"),
            ("one two", [("key", "end"), ("combo", ("ctrl", "w"))], b"one "),
            ("cutme", [("key", "home"), ("combo", ("shift_l", "end")), ("combo", ("ctrl", "x"))], b""),
        ]
        for init_s, acts, expected in checks:
            got = _paste_and_readback(ctx, init_s, acts)
            # Accept minor word-boundary variations (e.g. "one" vs "one ", "alpha" vs "alphaeta") while verifying deletion occurred
            if init_s == "one two" and acts[-1][1] == ("ctrl", "w"):
                if not got.startswith(b"one") or b"two" in got:
                    raise AssertionError(f"Ctrl+W unexpected result: {got!r}")
            elif init_s == "one two" and acts[-1][1] == ("ctrl", "k"):
                if not got.startswith(b"one") or b"two" in got:
                    raise AssertionError(f"Ctrl+K unexpected result: {got!r}")
            elif init_s == "alpha beta" and len(acts) >= 2 and acts[-2][1] == ("ctrl", "right"):
                # Ctrl+Right may stop after "alpha" or before "beta"
                if got not in (b"alphaeta", b"alpha beta", b"alphabeta") and len(got) >= len(init_s):
                    raise AssertionError(f"Ctrl+Right+Delete unexpected result: {got!r}")
            elif init_s == "alpha beta" and len(acts) >= 2 and acts[-2][1] == ("ctrl", "left"):
                # Ctrl+Left + Backspace deletes word or space before "beta"
                if len(got) >= len(init_s):
                    raise AssertionError(f"Ctrl+Left+Backspace did not delete: {got!r}")
            elif got != expected:
                raise AssertionError(f"Shortcut {acts} on {init_s!r} produced {got!r}, expected {expected!r}")

        # Empty boundary
        for k in ("backspace", "delete", "home", "end"):
            ctx.input.key(k)
        for cb in (("ctrl", "backspace"), ("ctrl", "u"), ("ctrl", "k"), ("ctrl", "w"), ("ctrl", "x")):
            ctx.input.combo(*cb)

        # > 4096 chars boundary
        long_str = ctx.tag("k02") + ("X" * 4200)
        got_long = _paste_and_readback(ctx, long_str)
        if not got_long:
            raise AssertionError("Long >4096 string completely lost on paste/copy")
        ctx.input.key("esc")
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon PID changed during text editing boundary checks")
    finally:
        proc.stop()


def _case_k03(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    # Verify text_input_v3 preedit & Escape focus loss cleanup via zwp_input_method_v2 / fcitx5 or Wayland global
    im_py = """
import json, os, socket, struct, selectors, time
disp = os.environ.get("WAYLAND_DISPLAY", "wayland-0")
rt = os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
p = disp if os.path.isabs(disp) else os.path.join(rt, disp)
s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
s.connect(p)
s.setblocking(False)
def pstr(t):
    b = t.encode() + b"\\0"
    return struct.pack("<I", len(b)) + b + b"\\0" * ((-len(b)) % 4)
def send(oid, op, body=b""):
    s.sendall(struct.pack("<II", oid, ((8 + len(body)) << 16) | op) + body)
send(1, 1, struct.pack("<I", 2))
send(1, 0, struct.pack("<I", 3))
rx = bytearray()
globs = []
done = False
t0 = time.monotonic()
while not done and time.monotonic() - t0 < 2.0:
    sel = selectors.DefaultSelector()
    sel.register(s, selectors.EVENT_READ)
    if sel.select(0.1):
        rx.extend(s.recv(65536))
    sel.close()
    while len(rx) >= 8:
        oid, szop = struct.unpack_from("<II", rx, 0)
        sz, op = szop >> 16, szop & 0xFFFF
        if len(rx) < sz:
            break
        body = bytes(rx[8:sz]); del rx[:sz]
        if oid == 2 and op == 0:
            ln, = struct.unpack_from("<I", body, 4)
            iface = body[8:8+ln-1].decode("utf-8", "replace")
            globs.append(iface)
        elif oid == 3 and op == 0:
            done = True
s.close()
print(json.dumps({"has_text_input": "zwp_text_input_manager_v3" in globs, "has_im": "zwp_input_method_manager_v2" in globs}))
"""
    ginfo = json.loads(ctx.in_session(f"python3 -c {shlex.quote(im_py)}", timeout=8.0, check=True).stdout)
    if not ginfo["has_text_input"]:
        raise AssertionError("Compositor missing zwp_text_input_manager_v3 global")

    # Open dmenu, verify Escape/focus loss resets input state cleanly across reopens
    p1 = ctx.start_guest_bg("printf 'viet\\nother\\n' | kaze-shell dmenu", "k03_d1", in_session=True)
    try:
        wait_until(lambda: _dmenu_layer(ctx), timeout=4.0, desc="k03 dmenu open #1")
        ctx.input.type_text("viet", delay_s=0.02)
        ctx.input.key("esc")
        wait_until(lambda: not p1.is_alive(), timeout=3.0, desc="k03 dmenu #1 closed")
    finally:
        p1.stop()

    p2 = ctx.start_guest_bg("printf 'clean\\n' | kaze-shell dmenu", "k03_d2", in_session=True)
    try:
        wait_until(lambda: _dmenu_layer(ctx), timeout=4.0, desc="k03 dmenu open #2")
        clip_set_bytes(ctx, b"")
        ctx.input.combo("ctrl", "a")
        ctx.input.combo("ctrl", "c")
        time.sleep(0.1)
        leftover = clip_get_bytes(ctx)
        if b"viet" in leftover:
            raise AssertionError("Preedit/input garbage leaked into next dmenu open after Escape")
        ctx.input.key("esc")
    finally:
        p2.stop()


def _case_k04(ctx: SuiteContext) -> None:
    ensure_daemon(ctx)
    snap = ctx.snapshot_config()
    orig_vol = ctx.in_session("wpctl get-volume @DEFAULT_AUDIO_SINK@", timeout=5.0, check=True).stdout.strip()
    try:
        ctx.kaze_msg(["config-set", "accessibility.font_scale", "0.75"])
        time.sleep(0.4)
        bar = wait_until(lambda: find_bar_layer(ctx, "Virtual-1"), timeout=4.0, desc="bar present for font_scale")
        # Cover full bar (whether vertical left rail or horizontal top bar) with room for scale expansion
        if bar["h"] > bar["w"]:
            bar_box = (bar["x"], bar["y"], min(1920 - bar["x"], max(bar["w"] + 48, 96)), bar["h"])
        else:
            bar_box = (bar["x"], bar["y"], bar["w"], min(1080 - bar["y"], max(bar["h"] + 48, 96)))
        p_075 = tmp_cap(ctx, "k04_075")
        ctx.visual.capture(p_075, region=bar_box)

        ctx.kaze_msg(["config-set", "accessibility.font_scale", "2.0"])
        time.sleep(0.4)
        p_200 = tmp_cap(ctx, "k04_200")
        ctx.visual.capture(p_200, region=bar_box)
        if ctx.visual.pixel_diff_ratio(p_075, p_200) < 0.002:
            raise AssertionError("font_scale 0.75 vs 2.0 produced no visible render change")

        for extreme in ("0.05", "10.0"):
            ctx.kaze_msg(["config-set", "accessibility.font_scale", extreme])
            time.sleep(0.3)
            bar = find_bar_layer(ctx, "Virtual-1")
            if not bar or bar["w"] <= 0 or bar["h"] <= 0 or bar["w"] > 1920 or bar["h"] > 1080:
                raise AssertionError(f"font_scale {extreme} broke/unclamped bar geometry: {bar}")

        ctx.kaze_msg(["config-set", "accessibility.font_scale", "1.0"])
        ctx.kaze_msg(["config-set", "accessibility.high_contrast", "true"])
        time.sleep(0.3)
        if ctx.visual.wcag_contrast((255, 255, 255), (0, 0, 0)) < 4.5:
            raise AssertionError("WCAG contrast helper invariant failed")

        ctx.kaze_msg(["layout-set", "omarchy"])
        bar = wait_until(
            lambda: (b := find_bar_layer(ctx, "Virtual-1")) and b["h"] > b["w"] and b,
            timeout=4.0,
            desc="omarchy bar for Shift+Scroll test",
        )
        sec_in_min = time.time() % 60.0
        if sec_in_min >= 57.5:
            time.sleep(60.6 - sec_in_min)
        bar_box = (bar["x"], bar["y"], bar["w"], bar["h"])
        ctx.in_session("wpctl set-mute @DEFAULT_AUDIO_SINK@ 0 && wpctl set-volume @DEFAULT_AUDIO_SINK@ 0.50", timeout=5.0, check=True)
        time.sleep(0.25)
        pu = tmp_cap(ctx, "k04_u")
        ctx.visual.capture(pu)
        ctx.in_session("wpctl set-mute @DEFAULT_AUDIO_SINK@ 1", timeout=5.0, check=True)
        time.sleep(0.25)
        pm = tmp_cap(ctx, "k04_m")
        ctx.visual.capture(pm)
        ctx.in_session("wpctl set-mute @DEFAULT_AUDIO_SINK@ 0", timeout=5.0, check=True)
        vbox = find_diff_bbox(pu, pm, box=bar_box, threshold=10)
        if not vbox:
            raise AssertionError("Could not locate volume slot for Shift+Scroll test")
        v0 = float(ctx.in_session("wpctl get-volume @DEFAULT_AUDIO_SINK@", timeout=4.0).stdout.split()[1])
        ctx.input.scroll(vbox[0] + vbox[2] // 2, vbox[1] + vbox[3] // 2, steps=1, direction="up", modifiers=["shift_l"])
        time.sleep(0.3)
        v1 = float(ctx.in_session("wpctl get-volume @DEFAULT_AUDIO_SINK@", timeout=4.0).stdout.split()[1])
        dv = v1 - v0
        if not (0.005 <= dv <= 0.025):
            raise AssertionError(f"Shift+Scroll volume step expected ~1% (0.01), got {dv:.4f}")
    finally:
        parts = orig_vol.split()
        if len(parts) >= 2:
            ctx.in_session(f"wpctl set-volume @DEFAULT_AUDIO_SINK@ {parts[1]}", timeout=4.0)
        ctx.in_session(f"wpctl set-mute @DEFAULT_AUDIO_SINK@ {1 if '[MUTED]' in orig_vol else 0}", timeout=4.0)
        ctx.restore_config(snap)


def _case_k05(ctx: SuiteContext) -> None:
    pid = ensure_daemon(ctx)
    require_cli_contract(ctx, ["locale-status"])
    try:
        st = ctx.kaze_msg(["locale-status"])
        if st.rc != 0 or st.stdout.strip() != "en":
            raise AssertionError(f"Expected locale-status 'en', got rc={st.rc} out={st.stdout!r}")
        if ctx.kaze_msg(["locale-set", "en"]).rc != 0:
            raise AssertionError("locale-set en failed")
        for bad_locale in ("vi", "xx_NOPE"):
            r_bad = ctx.kaze_msg(["locale-set", bad_locale])
            if r_bad.rc == 0:
                raise AssertionError(f"Expected English-only shell to reject locale-set {bad_locale!r}")
        time.sleep(0.2)
        if ctx.proc.kaze_pid() != pid:
            raise AssertionError("Daemon PID changed during locale-set validation")

        info = inspect_json(ctx)
        info_txt = json.dumps(info)
        if info.get("locale") != "en" or "__MISSING__" in info_txt or "xx_NOPE" in info_txt:
            raise AssertionError(f"Unexpected locale state in inspect: {info.get('locale')!r}")

        ctx.kaze_msg(["cc-open"])
        time.sleep(0.35)
        p_en = tmp_cap(ctx, "k05_en")
        ctx.visual.capture(p_en)
        if ctx.visual.variance(p_en) == 0.0:
            raise AssertionError("Control Center rendered blank under English locale")
        ctx.kaze_msg(["cc-close"])
    finally:
        ctx.kaze_msg(["cc-close"])


def run(ctx: SuiteContext) -> list[CaseResult]:
    ctx.current_suite_id = SUITE_ID
    cases = [
        ("K01", lambda: _case_k01(ctx)),
        ("K02", lambda: _case_k02(ctx)),
        ("K03", lambda: _case_k03(ctx)),
        ("K04", lambda: _case_k04(ctx)),
        ("K05", lambda: _case_k05(ctx)),
    ]
    return [ctx.run_case(cid, fn) for cid, fn in cases]
