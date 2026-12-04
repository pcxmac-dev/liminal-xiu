"""Liminal Xiu in a browser, served at /xiu/ (0.22.0; the user, 2026-12-02: "I should be able to run xiu in terminal or
browser when I check later"): its page (static/xiu/index.html, a full-window canvas), wasm-bindgen's loader
(liminal_xiu.js, the page's only JavaScript) and the app itself (liminal_xiu_bg.wasm), the last two built by
xiu/build_web.py. Public, as the sign-in page is: the files hold nothing of anyone's, and Xiu asks nothing of the login.

Only a file the folder itself holds is served, by its exact name, one of a few kinds: no path, no folder, no encoded
character, no other case of a name (Windows would find the same file), never a file outside the folder; and no other
path reaches the folder through the frame's own static files (/Xiu/..., /./xiu/...: 404). Each is sent
with its own type (application/wasm for the app: a browser compiles it as it arrives only so; text/javascript for the
loader, which the frame's nosniff would otherwise refuse to run) and the frame's headers (no caching, no sniffing), and
with a strict Content-Security-Policy: scripts from this origin only, never inline, and WebAssembly compiled
('wasm-unsafe-eval'). These are the only paths of the login that carry a Content-Security-Policy: its other pages
send none (one for the whole site is a separate change).

One more path is the grid font (0.22.7, FONT_PATH: /xiu/grid-font): not a file of the folder but the one font file
native Xiu draws its grid with, read from this host's own fonts (xiu_font.py: never bundled, D21), so the page draws
its text from the same outlines with the same rasteriser and looks as the window does. Only that one file, found by
xiu_font.grid_font(), never a name from the request; no listing of anything; kept by the browser for an hour; 404 when
the host has no font of the list (the page then draws with the browser's own fonts).

The frame (liminal_libs.apps.app.make_handler) answers every other path as before. Its handler is extended here by a
subclass (`with_xiu`), put in place on the server as the login starts (LoginApp.start) and for the login an app holds
as an object (serve_object's handler, made at once); see LoginApp.start for the moment between the two."""
from __future__ import annotations

import os
import re
from http import HTTPStatus
from pathlib import Path
from urllib.parse import urlsplit

from liminal_libs import web

from . import xiu_font

FOLDER = Path(__file__).parent / "static" / "xiu"
PREFIX = "/xiu/"
INDEX = "index.html"
# each kind of file served, by its suffix, with its type (never guessed from this machine's registry: on Windows that
# can make .js text/plain)
TYPES = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".wasm": "application/wasm",
    ".css": "text/css; charset=utf-8",
}
# a file's name: letters, digits, '_' and '-' in parts joined by single dots; nothing else (no '/', '\\', ':', '%',
# '..', a leading or trailing dot, a space)
NAME = re.compile(r"[A-Za-z0-9_-]+(?:\.[A-Za-z0-9_-]+)+")
# the grid font's path: a fixed one, answered with the one file xiu_font finds (never a name from the request)
FONT_PATH = "/xiu/grid-font"
# the font may be kept a while (it changes only when the host's fonts do); the rest of /xiu/ is never kept
FONT_CACHE = "private, max-age=3600"
# Xiu's page loads its loader, its stylesheet and its app from here and nothing else; WebAssembly is compiled only with
# 'wasm-unsafe-eval' (no other eval); the WebGPU/WebGL canvas needs nothing more
CSP = ("default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; connect-src 'self'; "
       "img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'self'")


def xiu_file(path: str, folder: Path | None = None) -> Path | None:
    """The file `path` (a request's path, as it came) names in Xiu's folder (FOLDER unless given), or None: /xiu/ is
    the page; /xiu/<name> is <name> when the folder holds a file of exactly that name and one of the kinds served."""
    folder = FOLDER if folder is None else folder
    if path == PREFIX:
        name = INDEX
    elif path.startswith(PREFIX):
        name = path[len(PREFIX):]
    else:
        return None
    if not NAME.fullmatch(name) or Path(name).suffix not in TYPES:
        return None
    try:
        held = set(os.listdir(folder))
    except OSError:
        return None
    if name not in held:
        return None
    target = folder / name
    return target if target.is_file() else None


def is_xiu(path: str) -> bool:
    """Whether a request's path is Xiu's (/xiu, or under /xiu/)."""
    return path == PREFIX.rstrip("/") or path.startswith(PREFIX)


def reaches_folder(path: str, dirs) -> bool:
    """Whether the frame would serve `path` (not one of Xiu's own) from Xiu's folder: /Xiu/index.html on Windows,
    /./xiu/xiu.css anywhere. Such a path is refused, so the folder's files go out only as answer() sends them."""
    target = web.static_target(path.lstrip("/"), dirs)
    return target is not None and FOLDER.resolve() in target.parents


def answer(handler, path: str, folder: Path | None = None) -> None:
    """Answers a GET of one of Xiu's paths on `handler` (the frame's checks done before it)."""
    if path == PREFIX.rstrip("/"):
        # its files are named relative to the page: /xiu is sent to /xiu/ (and /login/xiu to /login/xiu/ where an app
        # holds the login), by the address's own last part
        return web.send(handler, HTTPStatus.PERMANENT_REDIRECT, b"", "text/plain",
                        {"Location": "xiu/", "Content-Security-Policy": CSP})
    if path == FONT_PATH:
        return answer_font(handler)
    target = xiu_file(path, folder)
    if target is None:
        return web.send(handler, HTTPStatus.NOT_FOUND, b"not found", "text/plain", {"Content-Security-Policy": CSP})
    web.send(handler, HTTPStatus.OK, target.read_bytes(), TYPES[target.suffix], {"Content-Security-Policy": CSP})


def font_body(face=None) -> tuple[bytes, str] | None:
    """The grid font's bytes and type: the file xiu_font.grid_font() finds (or `face`'s), None when there is none, it
    cannot be read, it is too large, or it is not a font."""
    face = xiu_font.grid_font() if face is None else face
    if face is None:
        return None
    try:
        if face.path.stat().st_size > xiu_font.MAX_BYTES:
            return None
        data = face.path.read_bytes()
    except OSError:
        return None
    kind = xiu_font.font_type(data)
    return (data, kind) if kind else None


def answer_font(handler, face=None) -> None:
    """Answers FONT_PATH on `handler`: the grid font, or 404 when the host has none."""
    found = font_body(face)
    if found is None:
        return web.send(handler, HTTPStatus.NOT_FOUND, b"not found", "text/plain", {"Content-Security-Policy": CSP})
    data, kind = found
    web.send(handler, HTTPStatus.OK, data, kind, {"Content-Security-Policy": CSP, "Cache-Control": FONT_CACHE})


def with_xiu(base, app):
    """The frame's handler class `base` (for `app`) with Xiu's paths answered as above; every other path as before."""

    class XiuHandler(base):
        def do_GET(self) -> None:
            path = urlsplit(self.path).path
            xius = is_xiu(path)
            if not xius and not reaches_folder(path, app.static_dirs()):
                return super().do_GET()
            app.touch()
            if not web.local_only(self):
                return
            if xius:
                return answer(self, path)
            web.send(self, HTTPStatus.NOT_FOUND, b"not found", "text/plain", {"Content-Security-Policy": CSP})

    XiuHandler.__name__ = XiuHandler.__qualname__ = f"{base.__name__}WithXiu"
    return XiuHandler
