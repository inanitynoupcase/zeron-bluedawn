import json
import mimetypes
import re
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import unquote

BASE_DIR = Path(r"C:\zeron-releases")
SITE_DIR = BASE_DIR / "site"
DATA_DIR = BASE_DIR / "data"
ROUTES_PATH = DATA_DIR / "routes.json"
ALLOWED_REDIRECT_PREFIX = "https://github.com/inanitynoupcase/zeron-plus/releases/download/"

SLUG_PATH = BASE_DIR / "feed-slug.txt"
SLUG = SLUG_PATH.read_text(encoding="utf-8").strip() if SLUG_PATH.is_file() else ""

MANIFEST_RE = re.compile(r"^manifest(?:-[0-9A-Za-z._-]+)?\.json(?:\.sig)?$")
ASSET_RE = re.compile(r"^zeron-[0-9A-Za-z._-]+\.(?:zip|exe|dmg|tar\.gz)$")
CHUNK = 1024 * 1024

STATIC_TYPES = {
    ".css": "text/css; charset=utf-8",
    ".js": "application/javascript; charset=utf-8",
    ".mjs": "application/javascript; charset=utf-8",
    ".json": "application/json; charset=utf-8",
    ".html": "text/html; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".jpg": "image/jpeg",
    ".jpeg": "image/jpeg",
    ".webp": "image/webp",
    ".ico": "image/x-icon",
    ".woff2": "font/woff2",
    ".woff": "font/woff",
    ".ttf": "font/ttf",
    ".otf": "font/otf",
}

_routes_cache = {"mtime": -1.0, "data": {}}


def content_type_for(path: Path) -> str:
    ext = path.suffix.lower()
    if ext in STATIC_TYPES:
        return STATIC_TYPES[ext]
    guessed, _ = mimetypes.guess_type(str(path))
    return guessed or "application/octet-stream"


def load_routes() -> dict:
    try:
        st = ROUTES_PATH.stat()
    except OSError:
        return {}
    if st.st_mtime != _routes_cache["mtime"]:
        try:
            raw = json.loads(ROUTES_PATH.read_text(encoding="utf-8"))
            clean = {}
            if isinstance(raw, dict):
                for k, v in raw.items():
                    if (
                        isinstance(k, str)
                        and isinstance(v, str)
                        and ASSET_RE.match(k)
                        and v.startswith(ALLOWED_REDIRECT_PREFIX)
                    ):
                        clean[k] = v
            _routes_cache["data"] = clean
            _routes_cache["mtime"] = st.st_mtime
        except (OSError, ValueError):
            pass
    return _routes_cache["data"]


class Handler(BaseHTTPRequestHandler):
    server_version = "zeron-feed"
    sys_version = ""

    def log_message(self, fmt, *args):
        msg = fmt % args
        if SLUG and SLUG in msg:
            msg = msg.replace(SLUG, "<slug>")
        try:
            with open(BASE_DIR / "logs" / "server.log", "a", encoding="utf-8") as lf:
                lf.write(f"{self.log_date_time_string()} {msg}\n")
        except OSError:
            pass

    def _common_headers(self, cache_ctl: str):
        self.send_header("Cache-Control", cache_ctl)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")

    def _send_bytes(self, code: int, content_type: str, body: bytes, cache_ctl: str, head_only: bool):
        self.send_response(code)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(body)))
        self._common_headers(cache_ctl)
        self.end_headers()
        if not head_only:
            self.wfile.write(body)

    def _send_redirect(self, location: str, head_only: bool):
        self.send_response(302)
        self.send_header("Location", location)
        self.send_header("Content-Length", "0")
        self._common_headers("no-cache")
        self.end_headers()

    def _send_file(self, path: Path, content_type: str, cache_ctl: str, head_only: bool, code: int = 200):
        try:
            resolved = path.resolve()
            if not str(resolved).lower().startswith(str(BASE_DIR.resolve()).lower() + "\\"):
                return self._send_404(head_only)
            st = resolved.stat()
            if not resolved.is_file():
                return self._send_404(head_only)
        except OSError:
            return self._send_404(head_only)
        self.send_response(code)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(st.st_size))
        self._common_headers(cache_ctl)
        self.end_headers()
        if head_only:
            return
        with open(resolved, "rb") as f:
            while True:
                buf = f.read(CHUNK)
                if not buf:
                    break
                self.wfile.write(buf)

    def _send_404(self, head_only: bool):
        self._send_bytes(404, "text/plain; charset=utf-8", b"not found\n", "no-store", head_only)

    def _send_html_404(self, head_only: bool):
        page = SITE_DIR / "404.html"
        if page.is_file():
            return self._send_file(page, "text/html; charset=utf-8", "no-store", head_only, code=404)
        return self._send_404(head_only)

    def _serve_channel_rel(self, channel_dir: str, rel: str, head_only: bool):
        if not rel or "/" in rel:
            return self._send_404(head_only)
        if MANIFEST_RE.match(rel):
            ctype = "text/plain; charset=utf-8" if rel.endswith(".sig") else "application/json; charset=utf-8"
            return self._send_file(DATA_DIR / channel_dir / rel, ctype, "no-cache, no-store", head_only)
        if ASSET_RE.match(rel):
            routes = load_routes()
            target = routes.get(rel)
            if target:
                return self._send_redirect(target, head_only)
            local = DATA_DIR / rel
            if local.is_file():
                return self._send_file(local, "application/octet-stream", "public, max-age=3600", head_only)
        return self._send_404(head_only)

    def _route(self, head_only: bool):
        raw_path = unquote(self.path.split("?", 1)[0].split("#", 1)[0])
        if ".." in raw_path or "\\" in raw_path or "\x00" in raw_path:
            return self._send_404(head_only)

        if raw_path == "/healthz":
            return self._send_bytes(200, "text/plain; charset=utf-8", b"ok", "no-store", head_only)
        if raw_path in ("/", "/index.html"):
            return self._send_file(SITE_DIR / "index.html", "text/html; charset=utf-8", "no-cache", head_only)
        if raw_path in ("/vi", "/vi/", "/vi.html"):
            return self._send_file(SITE_DIR / "vi.html", "text/html; charset=utf-8", "no-cache", head_only)
        if raw_path in ("/zh", "/zh/", "/zh.html"):
            return self._send_file(SITE_DIR / "zh.html", "text/html; charset=utf-8", "no-cache", head_only)
        if raw_path == "/install.ps1":
            return self._send_file(SITE_DIR / "install.ps1", "text/plain; charset=utf-8", "no-cache", head_only)
        if raw_path == "/install.sh":
            return self._send_file(SITE_DIR / "install.sh", "text/x-shellscript; charset=utf-8", "no-cache", head_only)
        if raw_path == "/release-info.json":
            return self._send_file(DATA_DIR / "release-info.json", "application/json; charset=utf-8", "no-cache, no-store", head_only)
        if raw_path == "/favicon.svg":
            return self._send_file(SITE_DIR / "favicon.svg", "image/svg+xml", "public, max-age=86400", head_only)

        if raw_path.startswith("/_astro/"):
            rel = raw_path[len("/_astro/"):]
            if not rel or rel.startswith("/"):
                return self._send_404(head_only)
            target = SITE_DIR / "_astro" / rel
            return self._send_file(target, content_type_for(target), "public, max-age=31536000, immutable", head_only)

        if raw_path.startswith("/assets/"):
            rel = raw_path[len("/assets/"):]
            if not rel or rel.startswith("/"):
                return self._send_404(head_only)
            target = SITE_DIR / "assets" / rel
            return self._send_file(target, content_type_for(target), "public, max-age=86400", head_only)

        for chan in ("win", "mac"):
            for pfx in (f"/{chan}/beta/", f"/{chan}/"):
                if raw_path.startswith(pfx):
                    return self._serve_channel_rel(chan, raw_path[len(pfx):], head_only)

        # Keep legacy private-slug path alive so older v0.3.39.1 clients upgrade smoothly.
        if SLUG:
            for pfx in (f"/{SLUG}/releases/beta/", f"/{SLUG}/releases/"):
                if raw_path.startswith(pfx):
                    rel = raw_path[len(pfx):]
                    if rel == "latest.txt":
                        return self._send_file(DATA_DIR / "latest.txt", "text/plain; charset=utf-8", "no-cache, no-store", head_only)
                    if (DATA_DIR / "win" / rel).is_file() or rel in load_routes():
                        return self._serve_channel_rel("win", rel, head_only)
                    if rel == "manifest.json":
                        return self._send_file(DATA_DIR / "manifest.json", "application/json; charset=utf-8", "no-cache, no-store", head_only)
                    if ASSET_RE.match(rel):
                        return self._send_file(DATA_DIR / rel, "application/zip", "public, max-age=3600", head_only)
                    return self._send_404(head_only)

        return self._send_html_404(head_only)

    def do_GET(self):
        self._route(False)

    def do_HEAD(self):
        self._route(True)


if __name__ == "__main__":
    (BASE_DIR / "logs").mkdir(parents=True, exist_ok=True)
    server = ThreadingHTTPServer(("127.0.0.1", 18960), Handler)
    server.serve_forever()
