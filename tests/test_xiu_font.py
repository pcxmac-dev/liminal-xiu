"""The grid font for Xiu in a browser (0.22.7, xiu_font.py and xiu.py's /xiu/grid-font): the file native Xiu draws its
grid with, found as fontdb finds it (the same folders, family names and CSS-like match), served alone at one fixed
path, and nothing else. The fonts here are made by the tests (a font's few tables, no outline: no font file is in the
repository, D21); the handler is a stand-in with no socket, called directly; nothing listens and no process starts."""
from __future__ import annotations

import io
import re
import struct
from http.server import BaseHTTPRequestHandler
from pathlib import Path

import pytest

from liminal_login import xiu, xiu_font
from liminal_login.xiu_font import Face

ROOT = Path(__file__).resolve().parent.parent
FONTS_RS = ROOT / "xiu" / "crates" / "xiu-render" / "src" / "fonts.rs"


def _name_table(names: list[tuple[int, int, int, int, str]]) -> bytes:
    """A name table of (platform, encoding, language, name id, text) records."""
    strings, records = b"", b""
    for platform, encoding, lang, nid, text in names:
        raw = text.encode("mac_roman" if platform == 1 else "utf-16-be")
        records += struct.pack(">6H", platform, encoding, lang, nid, len(raw), len(strings))
        strings += raw
    return struct.pack(">3H", 0, len(names), 6 + len(records)) + records + strings


def font(family: str, *, typographic: str | None = None, weight: int = 400, width: int = 5, selection: int = 0,
         italic_angle: int = 0, version: int = 4, magic: bytes = b"\x00\x01\x00\x00", extra_names=()) -> bytes:
    """A font file's tables as fontdb reads them: name (family 1, and 16 when `typographic`), OS/2, post."""
    names = [(3, 1, 0x409, 1, family), *extra_names]
    if typographic:
        names.append((3, 1, 0x409, 16, typographic))
    os2 = bytearray(96)
    struct.pack_into(">H", os2, 0, version)
    struct.pack_into(">HH", os2, 4, weight, width)
    struct.pack_into(">H", os2, 62, selection)
    post = bytearray(32)
    struct.pack_into(">i", post, 4, italic_angle)
    return _sfnt(magic, {b"name": _name_table(names), b"OS/2": bytes(os2), b"post": bytes(post)})


def _sfnt(magic: bytes, tables: dict[bytes, bytes], base: int = 0) -> bytes:
    head = magic + struct.pack(">4H", len(tables), 0, 0, 0)
    at = base + len(head) + 16 * len(tables)
    records, body = b"", b""
    for tag, data in tables.items():
        records += tag + struct.pack(">3I", 0, at + len(body), len(data))
        body += data + b"\0" * (-len(data) % 4)
    return head + records + body


def collection(*faces: dict[bytes, bytes]) -> bytes:
    """A font collection (ttcf) of faces given as their tables."""
    header_len = 12 + 4 * len(faces)
    parts, offsets, at = [], [], header_len
    for tables in faces:
        offsets.append(at)
        part = _sfnt(b"\x00\x01\x00\x00", tables, base=at)
        parts.append(part)
        at += len(part)
    return b"ttcf" + struct.pack(">HHI", 1, 0, len(faces)) + struct.pack(f">{len(faces)}I", *offsets) + b"".join(parts)


def _tables(family: str, weight: int = 400) -> dict[bytes, bytes]:
    os2 = bytearray(96)
    struct.pack_into(">HHH", os2, 0, 4, 0, 0)
    struct.pack_into(">HH", os2, 4, weight, 5)
    return {b"name": _name_table([(3, 1, 0x409, 1, family)]), b"OS/2": bytes(os2), b"post": bytes(32)}


# --- reading a font's faces as fontdb does ---

def test_a_face_is_read_by_its_typographic_family_and_its_os2(tmp_path):
    p = tmp_path / "a.ttf"
    p.write_bytes(font("Cascadia Mono SemiBold", typographic="Cascadia Mono", weight=600))
    [face] = xiu_font.faces_of(p)
    assert face == Face(p, 0, ("Cascadia Mono",), 600, 5, "normal")
    # without a typographic family, the family (name 1); every language's, English (US) first
    p.write_bytes(font("Consolas", extra_names=[(3, 1, 0x804, 1, "等宽")]))
    assert xiu_font.faces_of(p)[0].families == ("Consolas", "等宽")
    # English (US) first wherever it is in the table
    p.write_bytes(_sfnt(b"\x00\x01\x00\x00", {b"name": _name_table([(3, 1, 0x804, 1, "甲"), (3, 1, 0x409, 1, "A")])}))
    assert xiu_font.faces_of(p)[0].families == ("A", "甲")
    # no Unicode name in English (US): a Mac Roman one too; no OS/2 or post: normal, 400
    p.write_bytes(_sfnt(b"\x00\x01\x00\x00", {b"name": _name_table([(3, 1, 0x804, 1, "甲"), (1, 0, 0, 1, "Mac")])}))
    assert xiu_font.faces_of(p)[0] == Face(p, 0, ("Mac", "甲"), 400, 5, "normal")


def test_styles_and_widths_are_read_as_fontdb_reads_them(tmp_path):
    p = tmp_path / "f.otf"
    cases = [
        (dict(selection=1), "italic"),
        (dict(selection=0x200, version=4), "oblique"),
        (dict(selection=0x200, version=3), "normal"),
        (dict(italic_angle=-12 << 16), "italic"),  # post's italic angle, as fontdb's parse_post
        (dict(), "normal"),
    ]
    for kw, style in cases:
        p.write_bytes(font("F", magic=b"OTTO", **kw))
        assert xiu_font.faces_of(p)[0].style == style, kw
    p.write_bytes(font("F", width=3))
    assert xiu_font.faces_of(p)[0].stretch == 3
    p.write_bytes(font("F", width=0))  # not a width: normal
    assert xiu_font.faces_of(p)[0].stretch == 5


def test_a_collection_has_a_face_for_each_font_in_it(tmp_path):
    p = tmp_path / "c.ttc"
    p.write_bytes(collection(_tables("MS Gothic"), _tables("DejaVu Sans Mono", 400), _tables("DejaVu Sans Mono", 700)))
    faces = xiu_font.faces_of(p)
    assert [(f.index, f.families, f.weight) for f in faces] == [
        (0, ("MS Gothic",), 400), (1, ("DejaVu Sans Mono",), 400), (2, ("DejaVu Sans Mono",), 700)]
    assert xiu_font.font_type(p.read_bytes()) == "font/collection"


@pytest.mark.parametrize("data", [b"", b"not a font at all", b"OTTO", b"\x00\x01\x00\x00" + b"\xff" * 8, b"ttcf\0\1"])
def test_what_is_not_a_font_has_no_face(tmp_path, data):
    p = tmp_path / "bad.ttf"
    p.write_bytes(data)
    assert xiu_font.faces_of(p) == []
    assert xiu_font.faces_of(tmp_path / "missing.ttf") == []


# --- picking the grid's face as native Xiu does ---

def _face(name, family, weight=400, style="normal", stretch=5):
    return Face(Path(name), 0, (family,), weight, stretch, style)


def test_the_first_preferred_family_present_is_the_grids():
    faces = [_face("arial.ttf", "Arial"), _face("consola.ttf", "Consolas"), _face("cour.ttf", "Courier New")]
    prefs = xiu_font.PREFERENCES["windows"]
    assert xiu_font.pick(faces, prefs).path == Path("consola.ttf")
    faces.append(_face("CascadiaMono.ttf", "Cascadia Mono"))
    assert xiu_font.pick(faces, prefs).path == Path("CascadiaMono.ttf")
    # none of the list: nothing is served
    assert xiu_font.pick([_face("arial.ttf", "Arial")], prefs) is None
    # compared without case, as fonts.rs's pick_family; the face then matched by its own name
    assert xiu_font.pick([_face("c.ttf", "CONSOLAS")], ["Consolas"]) is None
    assert xiu_font.pick([_face("c.ttf", "Consolas")], ["consolas"]) is None
    assert xiu_font.pick([_face("c.ttf", "Consolas")], ["Consolas"]).path == Path("c.ttf")


def test_the_regular_face_of_the_family_is_served():
    family = [_face("consolab.ttf", "Consolas", 700), _face("consolai.ttf", "Consolas", 400, "italic"),
              _face("consola.ttf", "Consolas", 400), _face("consolaz.ttf", "Consolas", 700, "italic")]
    assert xiu_font.best_match(family).path == Path("consola.ttf")
    # no 400: 500 first, then the closest thinner, then the closest fatter (CSS Fonts 3, as fontdb)
    assert xiu_font.best_match([_face("3", "F", 300), _face("5", "F", 500)]).path == Path("5")
    assert xiu_font.best_match([_face("3", "F", 300), _face("2", "F", 200), _face("7", "F", 700)]).path == Path("3")
    assert xiu_font.best_match([_face("7", "F", 700), _face("9", "F", 900)]).path == Path("7")
    # an italic face only when there is no other; oblique before it
    assert xiu_font.best_match([_face("i", "F", 400, "italic"), _face("o", "F", 400, "oblique")]).path == Path("o")
    # the normal width first; else the closest narrower
    assert xiu_font.best_match([_face("c", "F", stretch=3), _face("n", "F")]).path == Path("n")
    assert xiu_font.best_match([_face("c", "F", stretch=3), _face("s", "F", stretch=4),
                                _face("w", "F", stretch=7)]).path == Path("s")
    # the first of equals, in the folders' order
    assert xiu_font.best_match([_face("a", "F"), _face("b", "F")]).path == Path("a")
    assert xiu_font.best_match([]) is None


def test_the_preference_lists_are_fonts_rs_own():
    """One list for both sides: the login picks the file to serve with the very list native Xiu picks it with."""
    source = FONTS_RS.read_text(encoding="utf-8")
    body = source[source.index("pub fn monospace_preferences"):source.index("pub fn css_families")]
    lists = {os_: tuple(re.findall(r'"([^"]+)"', arm)) for os_, arm in
             re.findall(r"FontOs::(\w+) => &?\[(.*?)\]", body, re.S)}
    assert lists == {"Windows": xiu_font.PREFERENCES["windows"], "Unix": xiu_font.PREFERENCES["unix"]}


# --- the folders, read in fontdb's order ---

def test_the_folders_are_fontdbs_on_each_os(tmp_path):
    env = {"SYSTEMROOT": r"C:\Windows", "USERPROFILE": r"C:\Users\u"}
    # (joined as the function joins them, on this host's paths: on Linux "C:\Windows" / "Fonts" is "C:\Windows/Fonts")
    home = Path(r"C:\Users\u") / "AppData"
    assert xiu_font.font_dirs("win32", env) == [
        Path(r"C:\Windows") / "Fonts", home / "Local" / "Microsoft" / "Windows" / "Fonts",
        home / "Roaming" / "Microsoft" / "Windows" / "Fonts"]
    assert xiu_font.font_dirs("win32", {}) == [Path("C:\\Windows\\Fonts\\")]
    conf = tmp_path / "fonts.conf"
    conf.write_text('<fontconfig><dir>/usr/share/fonts</dir><dir prefix="xdg">fonts</dir><dir>~/.fonts</dir>'
                    '</fontconfig>', encoding="utf-8")
    assert xiu_font.fontconfig_dirs({"HOME": "/home/u"}, conf) == [
        Path("/usr/share/fonts"), Path("/home/u/.local/share/fonts"), Path("/home/u/.fonts")]
    assert xiu_font.fontconfig_dirs({"HOME": "/home/u", "XDG_DATA_HOME": "/x"}, conf)[1] == Path("/x/fonts")
    assert xiu_font.fontconfig_dirs({}, tmp_path / "none.conf") == []


def test_every_font_file_below_the_folders_is_read_once(tmp_path):
    (tmp_path / "a" / "deep").mkdir(parents=True)
    (tmp_path / "b").mkdir()
    for rel in ("a/one.ttf", "a/deep/two.OTF", "a/three.ttc", "b/four.otc"):
        (tmp_path / rel).write_bytes(b"x")
    (tmp_path / "a" / "notes.txt").write_text("not a font", encoding="utf-8")
    (tmp_path / "a" / "font.woff2").write_bytes(b"x")
    found = xiu_font.font_files([tmp_path / "a", tmp_path / "b", tmp_path / "a", tmp_path / "gone"])
    assert sorted(p.name for p in found) == ["four.otc", "one.ttf", "three.ttc", "two.OTF"]


def test_find_reads_the_folders_and_picks_the_grids_face(tmp_path):
    (tmp_path / "user").mkdir()
    (tmp_path / "consola.ttf").write_bytes(font("Consolas"))
    (tmp_path / "consolab.ttf").write_bytes(font("Consolas Bold", typographic="Consolas", weight=700))
    (tmp_path / "user" / "CascadiaMono.ttf").write_bytes(font("Cascadia Mono"))
    face = xiu_font.find("win32", dirs=[tmp_path])
    assert face.path.name == "CascadiaMono.ttf" and face.families == ("Cascadia Mono",)
    (tmp_path / "user" / "CascadiaMono.ttf").unlink()
    assert xiu_font.find("win32", dirs=[tmp_path]).path.name == "consola.ttf"
    # a Linux host's list: none of it here
    assert xiu_font.find("linux", dirs=[tmp_path]) is None


def test_the_hosts_own_grid_font_is_one_of_the_list_or_none():
    face = xiu_font.find()
    if face is None:
        return  # a host with no font of the list: the page draws with the browser's fonts
    assert set(face.families) & set(xiu_font.PREFERENCES[xiu_font.os_name()])
    assert xiu_font.font_type(face.path.read_bytes()[:4]) is not None


def test_the_font_is_looked_for_once_and_again_when_its_file_is_gone(tmp_path, monkeypatch):
    p = tmp_path / "g.ttf"
    p.write_bytes(font("Consolas"))
    calls = []
    monkeypatch.setattr(xiu_font, "find", lambda: calls.append(1) or Face(p, 0, ("Consolas",)))
    monkeypatch.setattr(xiu_font, "_found", [])
    assert xiu_font.grid_font().path == p and xiu_font.grid_font().path == p
    assert len(calls) == 1
    p.unlink()
    xiu_font.grid_font()
    assert len(calls) == 2
    xiu_font.grid_font(refresh=True)
    assert len(calls) == 3
    monkeypatch.setattr(xiu_font, "find", lambda: calls.append(1))
    monkeypatch.setattr(xiu_font, "_found", [])
    assert xiu_font.grid_font() is None and xiu_font.grid_font() is None and len(calls) == 4  # none, kept a while


def test_an_answer_is_kept_a_minute_then_the_fonts_are_read_again(tmp_path, monkeypatch):
    """A font installed after the login started (Cascadia Mono per user, say) is served as a new native window
    would pick it, without restarting the login; and none found is not kept for ever."""
    clock = [1000.0]
    monkeypatch.setattr(xiu_font.time, "monotonic", lambda: clock[0])
    monkeypatch.setattr(xiu_font, "_found", [])
    found = [None]
    calls = []
    monkeypatch.setattr(xiu_font, "find", lambda: calls.append(1) or found[0])
    assert xiu_font.grid_font() is None and len(calls) == 1
    clock[0] += xiu_font.KEEP_SECONDS - 1
    assert xiu_font.grid_font() is None and len(calls) == 1  # kept
    p = tmp_path / "CascadiaMono.ttf"
    p.write_bytes(font("Cascadia Mono"))
    found[0] = Face(p, 0, ("Cascadia Mono",))
    clock[0] += 1
    assert xiu_font.grid_font() == found[0] and len(calls) == 2  # installed since: seen
    clock[0] += xiu_font.KEEP_SECONDS / 2
    assert xiu_font.grid_font() == found[0] and len(calls) == 2
    assert xiu_font.KEEP_SECONDS == 60


# --- the route, on a stand-in handler (no socket) ---

class _App:
    """What with_xiu's handler asks of the login app."""

    def __init__(self, dirs=()):
        self.touched, self.dirs = 0, list(dirs)

    def touch(self):
        self.touched += 1

    def static_dirs(self):
        return self.dirs


class _Base(BaseHTTPRequestHandler):
    def do_GET(self):  # the frame's own paths: not reached for Xiu's
        raise AssertionError(f"the frame was asked for {self.path}")

    def log_message(self, *args):
        pass


def _get(path: str, host: str = "127.0.0.1:8795"):
    """A GET of `path` on with_xiu's handler, made without a socket: (status, headers, body)."""
    handler_class = xiu.with_xiu(_Base, _App())
    h = handler_class.__new__(handler_class)
    h.path, h.command, h.request_version, h.requestline = path, "GET", "HTTP/1.1", f"GET {path} HTTP/1.1"
    h.client_address, h.close_connection = ("127.0.0.1", 50000), True
    h.headers = {"Host": host}
    h.wfile = io.BytesIO()
    h.do_GET()
    head, _, body = h.wfile.getvalue().partition(b"\r\n\r\n")
    lines = head.decode("latin-1").split("\r\n")
    status = int(lines[0].split()[1])
    headers = dict(line.split(": ", 1) for line in lines[1:])
    return status, headers, body


@pytest.fixture
def served_font(tmp_path, monkeypatch):
    p = tmp_path / "CascadiaMono.ttf"
    p.write_bytes(font("Cascadia Mono"))
    monkeypatch.setattr(xiu_font, "grid_font", lambda refresh=False: Face(p, 0, ("Cascadia Mono",)))
    return p


def test_the_grid_font_is_served_at_its_one_path(served_font):
    status, headers, body = _get("/xiu/grid-font")
    assert (status, body) == (200, served_font.read_bytes())
    assert headers["Content-Type"] == "font/ttf" and headers["Content-Length"] == str(len(body))
    # kept by the browser a while (the rest of /xiu/ never is); not sniffed; Xiu's policy
    assert headers["Cache-Control"] == xiu.FONT_CACHE == "private, max-age=3600"
    assert headers["X-Content-Type-Options"] == "nosniff"
    assert headers["Content-Security-Policy"] == xiu.CSP
    # the query a page might add changes nothing
    assert _get("/xiu/grid-font?v=1")[2] == body


def test_an_open_type_font_and_a_collection_go_with_their_own_types(tmp_path, monkeypatch):
    for name, data, kind in (("f.otf", font("F", magic=b"OTTO"), "font/otf"),
                             ("f.ttc", collection(_tables("F")), "font/collection"),
                             ("f.ttf", font("F", magic=b"true"), "font/ttf")):
        p = tmp_path / name
        p.write_bytes(data)
        monkeypatch.setattr(xiu_font, "grid_font", lambda refresh=False, p=p: Face(p, 0, ("F",)))
        status, headers, _body = _get("/xiu/grid-font")
        assert (status, headers["Content-Type"]) == (200, kind), name


@pytest.mark.parametrize("path", [
    "/xiu/grid-font/", "/xiu/grid-font.ttf", "/xiu/GRID-FONT", "/xiu/grid-font/../index.html", "/xiu/grid-font%00",
    "/xiu/grid-fonts", "/xiu/font", "/xiu/fonts/", "/xiu/CascadiaMono.ttf", "/xiu/C:/Windows/Fonts/CascadiaMono.ttf",
    "/xiu/..%2f..%2fWindows%2fFonts%2fconsola.ttf", "/xiu/grid-font%2f..%2fx",
])
def test_no_other_path_reaches_a_font(served_font, path):
    status, headers, body = _get(path)
    assert (status, body) == (404, b"not found"), path
    assert headers["Content-Security-Policy"] == xiu.CSP


def test_no_font_of_the_list_is_a_404(monkeypatch):
    monkeypatch.setattr(xiu_font, "grid_font", lambda refresh=False: None)
    status, headers, body = _get("/xiu/grid-font")
    assert (status, body) == (404, b"not found") and headers["Cache-Control"] == "no-store"


def test_a_file_that_is_not_a_font_too_large_or_gone_is_a_404(tmp_path, monkeypatch):
    p = tmp_path / "x.ttf"
    monkeypatch.setattr(xiu_font, "grid_font", lambda refresh=False: Face(p, 0, ("Consolas",)))
    assert _get("/xiu/grid-font")[0] == 404  # gone
    p.write_bytes(b"<html>not a font</html>")
    assert _get("/xiu/grid-font")[0] == 404
    p.write_bytes(font("Consolas"))
    assert _get("/xiu/grid-font")[0] == 200
    monkeypatch.setattr(xiu_font, "MAX_BYTES", 10)
    assert _get("/xiu/grid-font")[0] == 404


def test_the_font_is_for_this_machine_only_as_every_xiu_path(served_font):
    assert _get("/xiu/grid-font", host="evil.example")[0] == 403
    assert _get("/xiu/grid-font", host="localhost:8795")[0] == 200


def test_the_page_asks_for_the_font_at_the_path_the_login_serves():
    """Rust's GRID_FONT_URL, relative to the page (/xiu/, or /login/xiu/ where an app holds the login), names FONT_PATH:
    a rename on one side alone would leave every browser drawing with its own fonts."""
    from urllib.parse import urljoin

    canvas = (ROOT / "xiu" / "crates" / "xiu-render" / "src" / "canvas.rs").read_text(encoding="utf-8")
    url = re.search(r'pub const GRID_FONT_URL: &str = "([^"]+)";', canvas).group(1)
    assert urljoin("http://127.0.0.1:8795" + xiu.PREFIX, url) == "http://127.0.0.1:8795" + xiu.FONT_PATH
    assert urljoin("http://127.0.0.1:8775/login" + xiu.PREFIX, url) == "http://127.0.0.1:8775/login" + xiu.FONT_PATH


def test_held_by_an_app_the_font_is_served_under_its_login(folder, served_font):
    """serve_object (an app holding the login as an object) hands /xiu/grid-font, the rest after /login, to the login's
    own handler: the font goes out as on the login's own port. No socket: the request is a stand-in."""
    from liminal_libs.apps.app import serve_object

    from liminal_login.app import LoginApp

    app = LoginApp(folder, log=lambda m: None, failure_delay=0)
    try:
        outer = _Base.__new__(_Base)
        outer.path, outer.command, outer.request_version = "/login/xiu/grid-font", "GET", "HTTP/1.1"
        outer.requestline = "GET /login/xiu/grid-font HTTP/1.1"
        outer.client_address, outer.close_connection = ("127.0.0.1", 50000), True
        outer.headers = {"Host": "127.0.0.1:8775"}
        outer.wfile = io.BytesIO()
        serve_object(outer, app, "GET", "/xiu/grid-font")
    finally:
        app.close()
    head, _, body = outer.wfile.getvalue().partition(b"\r\n\r\n")
    lines = head.decode("latin-1").split("\r\n")
    headers = dict(line.split(": ", 1) for line in lines[1:])
    assert (int(lines[0].split()[1]), body) == (200, served_font.read_bytes())
    assert headers["Content-Type"] == "font/ttf" and headers["Cache-Control"] == xiu.FONT_CACHE


def test_the_pages_own_css_names_the_same_fonts():
    """The hidden text box and the failure message use the one list too (no ui-monospace)."""
    css = (xiu.FOLDER / "xiu.css").read_text(encoding="utf-8")
    assert "ui-monospace" not in css
    want = ", ".join([*(f"'{f}'" if " " in f else f for f in
                        (*xiu_font.PREFERENCES["windows"], *xiu_font.PREFERENCES["unix"])), "monospace"])
    fonts = re.findall(r"font: [^;]*?px(?:/[\d.]+)? ([^;]+);", css)
    assert fonts and all(f == want for f in fonts), fonts


def test_the_routes_table_lists_the_font():
    from liminal_login import routes

    rows = [r for r in routes.ROUTES if r[1] == xiu.FONT_PATH]
    assert [(r[0], r[3], r[4]) for r in rows] == [("GET", "read", "page")]
