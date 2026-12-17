"""Local-only SSE fixture. No external accounts, credentials or network destinations."""
import json
import socket
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

counts = {}
lock = threading.Lock()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        if self.path == "/counts":
            with lock:
                body = json.dumps(counts).encode()
            self.send_response(200)
            self.end_headers()
            self.wfile.write(body)
            return
        if self.path == "/redirect-target":
            with lock:
                counts["redirect-target"] = counts.get("redirect-target", 0) + 1
            self.send_error(410)
            return
        if self.path != "/v1/events" or self.headers.get("Accept") != "text/event-stream":
            self.send_error(400)
            return
        token = self.headers.get("Authorization", "").removeprefix("Bearer ")
        if token not in {"fixture-valid", "fixture-reconnect", "fixture-revoke", "fixture-invalid", "fixture-redirect", "fixture-mime", "fixture-bad-frame", "fixture-slow"}:
            self.send_error(401)
            return
        with lock:
            n = counts[token] = counts.get(token, 0) + 1
        if token == "fixture-invalid" or (token == "fixture-revoke" and n > 1):
            self.send_error(403 if token == "fixture-revoke" else 401)
            return
        if token == "fixture-redirect":
            self.send_response(302)
            self.send_header("Location", "/redirect-target")
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/plain" if token == "fixture-mime" else "text/event-stream; charset=utf-8")
        self.end_headers()
        self.close_connection = True

        def event(identifier):
            data = json.dumps({"tasks": [{"id": identifier, "content": "Build 🧪", "difficulty": "medium", "progress": 40, "completed": False, "current_step": "Running tests"}]}, ensure_ascii=False).encode()
            body = b": heartbeat\r\nevent: snapshot\r\ndata: " + data + b"\r\n\r\n"
            cut = body.index("🧪".encode()) + 2
            for part in (body[:cut], body[cut:]):
                self.wfile.write(part)
                self.wfile.flush()

        try:
            if token == "fixture-bad-frame":
                self.wfile.write(b"event: snapshot\ndata: {\"tasks\":[{}]}\n\n")
                return
            if token == "fixture-slow":
                for _ in range(60):
                    self.wfile.write(b": heartbeat\n\n")
                    self.wfile.flush()
                    time.sleep(.25)
                return
            event(f"connection-{n}")
            if token == "fixture-reconnect" and n == 2:
                time.sleep(.25)
                self.connection.shutdown(socket.SHUT_WR)
                return
            if token == "fixture-valid":
                time.sleep(.10)
                self.wfile.write(b"event: snapshot\ndata: {\"tasks\":[]}\n\n")
                self.wfile.flush()
            for _ in range(100):
                time.sleep(.2)
                self.wfile.write(b": heartbeat\n\n")
                self.wfile.flush()
        except (OSError, BrokenPipeError):
            pass


server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
Path(sys.argv[1]).write_text(str(server.server_port))
server.serve_forever()
