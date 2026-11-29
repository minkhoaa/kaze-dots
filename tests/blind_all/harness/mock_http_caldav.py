#!/usr/bin/env python3
"""Mock HTTP/HTTPS/mTLS server for Open-Meteo, Currency, ICS, CalDAV, and Google OAuth."""

from __future__ import annotations

import argparse
import base64
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import ssl
import subprocess
import sys
import tempfile
import threading
import time
from typing import Any
from urllib.parse import urlparse

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from harness import ControlWatcher, install_stop_flag, write_json_atomic  # noqa: E402


def _gen_certs(cert_dir: Path) -> dict[str, str]:
    cert_dir.mkdir(parents=True, exist_ok=True)
    ca_key = cert_dir / "ca.key"
    ca_crt = cert_dir / "ca.crt"
    srv_key = cert_dir / "server.key"
    srv_csr = cert_dir / "server.csr"
    srv_crt = cert_dir / "server.crt"
    ca_ext = cert_dir / "ca.ext"
    srv_ext = cert_dir / "server.ext"
    cli_ext = cert_dir / "client.ext"
    cli_key = cert_dir / "client.key"
    cli_csr = cert_dir / "client.csr"
    cli_crt = cert_dir / "client.crt"
    bad_key = cert_dir / "bad.key"
    bad_crt = cert_dir / "bad.crt"

    ca_ext.write_text(
        "[req]\n"
        "distinguished_name=dn\n"
        "x509_extensions=v3_ca\n"
        "[dn]\n"
        "[v3_ca]\n"
        "basicConstraints=critical,CA:TRUE\n"
        "keyUsage=critical,digitalSignature,cRLSign,keyCertSign\n"
        "subjectKeyIdentifier=hash\n",
        encoding="utf-8",
    )
    srv_ext.write_text(
        "basicConstraints=CA:FALSE\n"
        "keyUsage=critical,digitalSignature,keyEncipherment\n"
        "extendedKeyUsage=serverAuth\n"
        "subjectKeyIdentifier=hash\n"
        "authorityKeyIdentifier=keyid,issuer\n"
        "subjectAltName=DNS:localhost,IP:127.0.0.1\n",
        encoding="utf-8",
    )
    cli_ext.write_text(
        "basicConstraints=CA:FALSE\n"
        "keyUsage=critical,digitalSignature\n"
        "extendedKeyUsage=clientAuth\n"
        "subjectKeyIdentifier=hash\n"
        "authorityKeyIdentifier=keyid,issuer\n",
        encoding="utf-8",
    )

    def run_openssl(*args: str) -> None:
        subprocess.run(["openssl", *args], check=True, capture_output=True, text=True, timeout=15)

    run_openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", str(ca_key),
                "-out", str(ca_crt), "-days", "2", "-subj", "/CN=KazeMockCA", "-config", str(ca_ext))
    run_openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", str(srv_key),
                "-out", str(srv_csr), "-subj", "/CN=127.0.0.1")
    run_openssl("x509", "-req", "-in", str(srv_csr), "-CA", str(ca_crt), "-CAkey", str(ca_key),
                "-CAcreateserial", "-out", str(srv_crt), "-days", "2", "-extfile", str(srv_ext))
    run_openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", str(cli_key),
                "-out", str(cli_csr), "-subj", "/CN=kaze-caldav-client")
    run_openssl("x509", "-req", "-in", str(cli_csr), "-CA", str(ca_crt), "-CAkey", str(ca_key),
                "-CAcreateserial", "-out", str(cli_crt), "-days", "2", "-extfile", str(cli_ext))
    run_openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", str(bad_key),
                "-out", str(bad_crt), "-days", "2", "-subj", "/CN=untrusted.example")

    return {
        "ca_cert": str(ca_crt),
        "server_cert": str(srv_crt),
        "server_key": str(srv_key),
        "client_cert": str(cli_crt),
        "client_key": str(cli_key),
        "bad_cert": str(bad_crt),
        "bad_key": str(bad_key),
    }


class MockHttpState:
    def __init__(self, args: argparse.Namespace) -> None:
        self.args = args
        self.lock = threading.Lock()
        self.mode = args.mode
        self.basic_user = args.basic_user
        self.basic_pass = args.basic_pass
        self.oauth_token = args.oauth_token
        self.alarm_offset_sec = args.alarm_offset_sec
        self.control = ControlWatcher(args.control_file)
        self.data: dict[str, Any] = {
            "pid": os.getpid(),
            "mode": self.mode,
            "total_requests": 0,
            "route_counts": {},
            "requests": [],
        }

    def poll_controls(self) -> None:
        for cmd in self.control.poll():
            if cmd.get("cmd") == "set_mode":
                with self.lock:
                    self.mode = str(cmd.get("mode", "normal"))
                    self.data["mode"] = self.mode
                    write_json_atomic(self.args.state_file, self.data)

    def record(self, method: str, path: str, port_kind: str, status: int) -> None:
        with self.lock:
            self.data["total_requests"] += 1
            counts = self.data["route_counts"]
            counts[path] = counts.get(path, 0) + 1
            self.data["requests"].append({
                "method": method,
                "path": path,
                "port_kind": port_kind,
                "status": status,
                "ts": time.time(),
            })
            if len(self.data["requests"]) > 200:
                self.data["requests"] = self.data["requests"][-200:]
            write_json_atomic(self.args.state_file, self.data)


def make_handler(state: MockHttpState, port_kind: str):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, format: str, *args: object) -> None:
            return

        def _send(self, status: int, content_type: str, body: bytes, extra_headers: dict[str, str] | None = None) -> None:
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(body)))
            self.send_header("Connection", "close")
            if extra_headers:
                for k, v in extra_headers.items():
                    self.send_header(k, v)
            self.end_headers()
            self.wfile.write(body)

        def _check_basic_auth(self) -> bool:
            if port_kind == "mtls":
                return True
            hdr = self.headers.get("Authorization", "")
            if not hdr.startswith("Basic "):
                return False
            try:
                decoded = base64.b64decode(hdr[6:].strip()).decode("utf-8")
            except Exception:
                return False
            return decoded == f"{state.basic_user}:{state.basic_pass}"

        def _ics_payload(self) -> str:
            now = datetime.now(timezone.utc)
            start = (now + timedelta(seconds=state.alarm_offset_sec)).strftime("%Y%m%dT%H%M%SZ")
            end = (now + timedelta(seconds=state.alarm_offset_sec + 1800)).strftime("%Y%m%dT%H%M%SZ")
            return (
                "BEGIN:VCALENDAR\r\n"
                "VERSION:2.0\r\n"
                "PRODID:-//KazeBlindMock//CalDAV//EN\r\n"
                "BEGIN:VEVENT\r\n"
                "UID:kaze-mock-event-1@localhost\r\n"
                f"DTSTAMP:{now.strftime('%Y%m%dT%H%M%SZ')}\r\n"
                f"DTSTART:{start}\r\n"
                f"DTEND:{end}\r\n"
                "SUMMARY:Mock Calendar Event\r\n"
                "RRULE:FREQ=DAILY;COUNT=10\r\n"
                "BEGIN:VALARM\r\n"
                "ACTION:DISPLAY\r\n"
                "DESCRIPTION:Mock Reminder\r\n"
                "TRIGGER:-PT0M\r\n"
                "END:VALARM\r\n"
                "END:VEVENT\r\n"
                "END:VCALENDAR\r\n"
            )

        def _dispatch(self) -> None:
            state.poll_controls()
            parsed = urlparse(self.path)
            path = parsed.path
            length = int(self.headers.get("Content-Length", "0") or "0")
            if length > 0:
                self.rfile.read(length)

            with state.lock:
                mode = state.mode

            if path == "/v1/forecast":
                if mode == "http500":
                    state.record(self.command, path, port_kind, 500)
                    self._send(500, "application/json", b'{"error":true,"reason":"mock 500"}')
                    return
                if mode == "bad_json":
                    state.record(self.command, path, port_kind, 200)
                    self._send(200, "application/json", b'{"latitude":21.02,"current":{"temperature_2m":')
                    return
                payload = json.dumps({
                    "latitude": 21.0285,
                    "longitude": 105.8542,
                    "current": {
                        "time": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M"),
                        "temperature_2m": 26.5,
                        "apparent_temperature": 28.0,
                        "relative_humidity_2m": 70,
                        "weather_code": 1,
                        "wind_speed_10m": 8.4,
                    },
                    "daily": {
                        "time": ["2026-11-28", "2026-11-29"],
                        "weather_code": [1, 3],
                        "temperature_2m_max": [28.0, 27.0],
                        "temperature_2m_min": [20.0, 19.0],
                    },
                }).encode("utf-8")
                state.record(self.command, path, port_kind, 200)
                self._send(200, "application/json", payload)
                return

            if path == "/v1/currency":
                payload = json.dumps({
                    "base": "USD",
                    "rates": {"EUR": 0.92, "VND": 25400.0, "JPY": 152.0, "GBP": 0.79},
                }).encode("utf-8")
                state.record(self.command, path, port_kind, 200)
                self._send(200, "application/json", payload)
                return

            if path == "/calendar.ics":
                state.record(self.command, path, port_kind, 200)
                self._send(200, "text/calendar; charset=utf-8", self._ics_payload().encode("utf-8"))
                return

            if path.startswith("/caldav/unauth"):
                state.record(self.command, path, port_kind, 401)
                self._send(401, "text/plain", b"Unauthorized", {"WWW-Authenticate": 'Basic realm="CalDAV"'})
                return

            if path.startswith("/caldav"):
                if not self._check_basic_auth():
                    state.record(self.command, path, port_kind, 401)
                    self._send(401, "text/plain", b"Unauthorized", {"WWW-Authenticate": 'Basic realm="CalDAV"'})
                    return
                if self.command == "OPTIONS":
                    state.record(self.command, path, port_kind, 200)
                    self._send(200, "text/plain", b"", {"DAV": "1, calendar-access", "Allow": "OPTIONS, GET, PROPFIND, REPORT"})
                    return
                if self.command in ("PROPFIND", "REPORT"):
                    ics = self._ics_payload()
                    xml_body = (
                        '<?xml version="1.0" encoding="utf-8"?>'
                        '<D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav">'
                        "<D:response>"
                        "<D:href>/caldav/event1.ics</D:href>"
                        "<D:propstat><D:prop>"
                        "<D:getetag>\"etag-1\"</D:getetag>"
                        f"<C:calendar-data>{ics}</C:calendar-data>"
                        "</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat>"
                        "</D:response></D:multistatus>"
                    ).encode("utf-8")
                    state.record(self.command, path, port_kind, 207)
                    self._send(207, "application/xml; charset=utf-8", xml_body)
                    return
                state.record(self.command, path, port_kind, 200)
                self._send(200, "text/calendar; charset=utf-8", self._ics_payload().encode("utf-8"))
                return

            if path == "/oauth/token" and self.command == "POST":
                payload = json.dumps({
                    "access_token": state.oauth_token,
                    "expires_in": 3600,
                    "token_type": "Bearer",
                }).encode("utf-8")
                state.record(self.command, path, port_kind, 200)
                self._send(200, "application/json", payload)
                return

            if path == "/calendar/v3/events":
                auth = self.headers.get("Authorization", "")
                if auth != f"Bearer {state.oauth_token}":
                    state.record(self.command, path, port_kind, 401)
                    self._send(401, "application/json", b'{"error":{"code":401,"message":"Invalid OAuth token"}}')
                    return
                now = datetime.now(timezone.utc) + timedelta(seconds=state.alarm_offset_sec)
                payload = json.dumps({
                    "kind": "calendar#events",
                    "items": [{
                        "id": "oauth-evt-1",
                        "summary": "Mock OAuth Calendar Event",
                        "start": {"dateTime": now.isoformat()},
                        "end": {"dateTime": (now + timedelta(minutes=30)).isoformat()},
                    }],
                }).encode("utf-8")
                state.record(self.command, path, port_kind, 200)
                self._send(200, "application/json", payload)
                return

            state.record(self.command, path, port_kind, 404)
            self._send(404, "text/plain", b"Not Found")

        do_GET = _dispatch
        do_POST = _dispatch
        do_OPTIONS = _dispatch
        do_PROPFIND = _dispatch
        do_REPORT = _dispatch

    return Handler


def main() -> int:
    p = argparse.ArgumentParser(description="Mock HTTP/HTTPS/mTLS server for Open-Meteo, Currency, ICS, CalDAV, Google OAuth")
    p.add_argument("--http-port", type=int, default=0)
    p.add_argument("--https-port", type=int, default=0)
    p.add_argument("--mtls-port", type=int, default=0)
    p.add_argument("--bad-https-port", type=int, default=0)
    p.add_argument("--cert-dir", default="")
    p.add_argument("--mode", choices=("normal", "http500", "bad_json"), default="normal")
    p.add_argument("--basic-user", default="caluser")
    p.add_argument("--basic-pass", default="calpass")
    p.add_argument("--oauth-token", default="mock-oauth-token")
    p.add_argument("--alarm-offset-sec", type=int, default=15)
    p.add_argument("--state-file", required=True)
    p.add_argument("--ready-file", default="")
    p.add_argument("--control-file", default="")
    args = p.parse_args()

    tmp_cert_dir = None
    if args.cert_dir:
        cdir = Path(args.cert_dir)
    else:
        tmp_cert_dir = tempfile.TemporaryDirectory(prefix="kaze-mock-certs-")
        cdir = Path(tmp_cert_dir.name)

    certs = _gen_certs(cdir)
    state = MockHttpState(args)
    write_json_atomic(args.state_file, state.data)

    http_srv = ThreadingHTTPServer(("127.0.0.1", args.http_port), make_handler(state, "http"))
    https_srv = ThreadingHTTPServer(("127.0.0.1", args.https_port), make_handler(state, "https"))
    mtls_srv = ThreadingHTTPServer(("127.0.0.1", args.mtls_port), make_handler(state, "mtls"))
    bad_srv = ThreadingHTTPServer(("127.0.0.1", args.bad_https_port), make_handler(state, "bad_https"))

    ctx_https = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx_https.load_cert_chain(certs["server_cert"], certs["server_key"])
    https_srv.socket = ctx_https.wrap_socket(https_srv.socket, server_side=True)

    ctx_mtls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx_mtls.load_cert_chain(certs["server_cert"], certs["server_key"])
    ctx_mtls.verify_mode = ssl.CERT_REQUIRED
    ctx_mtls.load_verify_locations(cafile=certs["ca_cert"])
    mtls_srv.socket = ctx_mtls.wrap_socket(mtls_srv.socket, server_side=True)

    ctx_bad = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx_bad.load_cert_chain(certs["bad_cert"], certs["bad_key"])
    bad_srv.socket = ctx_bad.wrap_socket(bad_srv.socket, server_side=True)

    servers = [http_srv, https_srv, mtls_srv, bad_srv]
    threads = [threading.Thread(target=s.serve_forever, daemon=True) for s in servers]
    for t in threads:
        t.start()

    ready_info = {
        "pid": os.getpid(),
        "http_port": http_srv.server_address[1],
        "https_port": https_srv.server_address[1],
        "mtls_port": mtls_srv.server_address[1],
        "bad_https_port": bad_srv.server_address[1],
        "http_url": f"http://127.0.0.1:{http_srv.server_address[1]}",
        "https_url": f"https://127.0.0.1:{https_srv.server_address[1]}",
        "mtls_url": f"https://127.0.0.1:{mtls_srv.server_address[1]}",
        "bad_https_url": f"https://127.0.0.1:{bad_srv.server_address[1]}",
        **certs,
    }
    write_json_atomic(args.ready_file, ready_info)

    stop = install_stop_flag()
    try:
        while not stop.is_set():
            state.poll_controls()
            time.sleep(0.05)
    finally:
        for s in servers:
            s.shutdown()
            s.server_close()
        if tmp_cert_dir is not None:
            tmp_cert_dir.cleanup()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
