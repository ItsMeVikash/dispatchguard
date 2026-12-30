"""Loopback-only MCP 2026-07-28 fixture for matched SDK/gateway tests."""

from __future__ import annotations

import json
from collections.abc import Iterator
from contextlib import contextmanager
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Lock, Thread


@dataclass
class McpFixture:
    calls: int = 0
    effects: int = 0
    schema_version: int = 1
    lose_response: bool = False


@contextmanager
def serve(fixture: McpFixture, *, port: int = 0) -> Iterator[str]:
    lock = Lock()

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self) -> None:
            if self.path != "/mcp":
                self.send_error(404)
                return
            size = int(self.headers.get("Content-Length", "0"))
            if size < 1 or size > 65_536:
                self.send_error(400)
                return
            try:
                request = json.loads(self.rfile.read(size))
                method = request["method"]
                request_id = request["id"]
            except (KeyError, ValueError, TypeError):
                self.send_error(400)
                return
            if method == "server/discover":
                result = {"resultType": "complete", "supportedVersions": ["2026-07-28"],
                          "capabilities": {"tools": {}}, "ttlMs": 30_000,
                          "cacheScope": "private"}
            elif method == "tools/list":
                with lock:
                    version = fixture.schema_version
                result = {"resultType": "complete", "tools": [{
                    "name": "effect", "description": f"fixture-v{version}",
                    "inputSchema": {"type": "object", "properties": {
                        "amount": {"type": "integer"}}, "required": ["amount"],
                        "additionalProperties": False},
                }], "ttlMs": 30_000, "cacheScope": "private"}
            elif method == "tools/call":
                params = request.get("params", {})
                arguments = params.get("arguments", {})
                amount = arguments.get("amount")
                if params.get("name") != "effect" or not isinstance(amount, int):
                    self.send_error(400)
                    return
                with lock:
                    fixture.calls += 1
                    fixture.effects += amount
                    lose_response = fixture.lose_response
                    total = fixture.effects
                if lose_response:
                    self.close_connection = True
                    return
                result = {"resultType": "complete", "content": [
                    {"type": "text", "text": str(total)}], "isError": False}
            else:
                self.send_error(404)
                return
            body = json.dumps({"jsonrpc": "2.0", "id": request_id,
                               "result": result}, separators=(",", ":")).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, _format: str, *_args: object) -> None:
            return

    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    thread = Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_port}/mcp"
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=2)
