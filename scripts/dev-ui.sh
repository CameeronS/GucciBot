#!/bin/sh
# Serves rust/app/ui/ over loopback HTTP and runs GucciBot in debug mode pointed at it via TAURI_CONFIG devUrl.
# UI edits to rust/app/ui/ take effect on reload with zero Rust rebuild.
# Usage: ./scripts/dev-ui.sh [--demo chat | other guccibot args...]
set -eu
cd "$(dirname "$0")/.."
port="${GUCCIBOT_UI_PORT:-4173}"
export GUCCIBOT_SWIFT_CACHE="${GUCCIBOT_SWIFT_CACHE:-$HOME/.cache/guccibot/swift}"

PORT="$port" node -e '
const http = require("node:http");
const fs = require("node:fs");
const path = require("node:path");
const root = path.resolve("rust/app/ui");
const mime = { ".html": "text/html; charset=utf-8", ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".json": "application/json; charset=utf-8", ".svg": "image/svg+xml", ".png": "image/png" };
http.createServer((req, res) => {
  const url = new URL(req.url, "http://127.0.0.1");
  const rel = url.pathname === "/" ? "main.html" : url.pathname.replace(/^\/+/, "");
  const file = path.resolve(root, rel);
  if (!file.startsWith(root + path.sep) || !fs.existsSync(file)) { res.writeHead(404); return res.end("Not found"); }
  res.writeHead(200, { "content-type": mime[path.extname(file)] || "application/octet-stream", "cache-control": "no-store" });
  fs.createReadStream(file).pipe(res);
}).listen(Number(process.env.PORT), "127.0.0.1", () => console.log("UI dev server listening on http://127.0.0.1:" + process.env.PORT));
' &
server_pid=$!
trap 'kill "$server_pid" 2>/dev/null || true' EXIT INT TERM

# Wait briefly for the loopback server to bind.
i=0
while [ "$i" -lt 30 ]; do
  if node -e "fetch('http://127.0.0.1:$port/main.html').then(r => process.exit(r.ok ? 0 : 1)).catch(() => process.exit(1))" 2>/dev/null; then
    break
  fi
  i=$((i + 1))
  sleep 0.1
done

export TAURI_CONFIG="{\"build\":{\"devUrl\":\"http://127.0.0.1:$port\"}}"
cd rust
if [ "$#" -gt 0 ]; then
  cargo run -p guccibot -- "$@"
else
  cargo run -p guccibot
fi
