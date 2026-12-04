"""Liminal Xiu in a browser at /xiu/ (0.22.0, xiu.py): its page, wasm-bindgen's loader and the app served with their own
types and a strict policy that lets WebAssembly compile (the only paths of the login with a Content-Security-Policy:
its other pages send none), to anyone (as the sign-in page is), and nothing
else of the folder or outside it; the page's only script the loader; and xiu/build_web.py's own steps, read without
building anything. The login runs in this process on a free port (the `served` fixture); no process is started."""
from __future__ import annotations

import importlib.util
import re
import shutil
from html.parser import HTMLParser
from http.client import HTTPConnection
from pathlib import Path

import pytest

from liminal_login import __version__, xiu
from liminal_login.app import LoginApp

ROOT = Path(__file__).resolve().parent.parent
PAGE = ROOT / "src" / "liminal_login" / "static" / "xiu"
WASM = b"\0asm\x01\0\0\0"  # a stand-in for the app: a module's magic and version, nothing in it


def _get(port, path, host=None):
    conn = HTTPConnection("127.0.0.1", port, timeout=5)
    conn.request("GET", path, headers={"Host": host} if host else {})
    r = conn.getresponse()
    return r.status, r.read(), r


@pytest.fixture
def built(tmp_path, monkeypatch):
    """Xiu's folder as build_web.py leaves it (the committed page and stylesheet, a stand-in loader and app), with a
    file of a kind not served beside them and one outside it, in a test folder of its own."""
    folder = tmp_path / "xiu"
    folder.mkdir()
    for name in ("index.html", "xiu.css"):
        shutil.copyfile(PAGE / name, folder / name)
    (folder / "liminal_xiu.js").write_text("export default function __wbg_init() {}\n__wbg_init();\n", encoding="utf-8")
    (folder / "liminal_xiu_bg.wasm").write_bytes(WASM)
    (folder / "notes.txt").write_text("not served", encoding="utf-8")
    (folder / "build.py").write_text("print('not served')", encoding="utf-8")
    (folder / "a%20b.js").write_text("// a name with an encoded character: not served", encoding="utf-8")
    (folder / "sub").mkdir()
    (folder / "sub" / "deep.js").write_text("// not served", encoding="utf-8")
    (tmp_path / "secret.js").write_text("// outside the folder", encoding="utf-8")
    monkeypatch.setattr(xiu, "FOLDER", folder)
    return folder


def test_the_page_is_served_at_xiu_to_anyone_with_its_policy(served, built):
    _app, port, _lines = served
    status, body, r = _get(port, "/xiu/")
    assert status == 200 and r.getheader("Content-Type") == "text/html; charset=utf-8"
    assert b'<canvas id="xiu"' in body and "Liminal 修".encode() in body
    # not signed in, and still the page: it is public, as the sign-in is
    policy = r.getheader("Content-Security-Policy")
    assert "script-src 'self' 'wasm-unsafe-eval'" in policy and "default-src 'none'" in policy
    assert "'unsafe-inline'" not in policy and "'unsafe-eval'" not in policy.replace("'wasm-unsafe-eval'", "")
    # the frame's own headers kept
    assert r.getheader("X-Content-Type-Options") == "nosniff" and r.getheader("Cache-Control") == "no-store"
    # by its own name too
    assert _get(port, "/xiu/index.html")[1] == body


def test_the_loader_and_the_app_are_sent_with_their_own_types(served, built):
    _app, port, _lines = served
    status, body, r = _get(port, "/xiu/liminal_xiu_bg.wasm")
    assert (status, body, r.getheader("Content-Type")) == (200, WASM, "application/wasm")
    assert "'wasm-unsafe-eval'" in r.getheader("Content-Security-Policy")
    status, body, r = _get(port, "/xiu/liminal_xiu.js")
    assert status == 200 and r.getheader("Content-Type") == "text/javascript; charset=utf-8"
    assert r.getheader("X-Content-Type-Options") == "nosniff"
    status, _body, r = _get(port, "/xiu/xiu.css")
    assert status == 200 and r.getheader("Content-Type") == "text/css; charset=utf-8"


def test_xiu_without_its_slash_is_sent_to_the_page(served, built):
    _app, port, _lines = served
    status, _body, r = _get(port, "/xiu")
    assert status == 308 and r.getheader("Location") == "xiu/"


@pytest.mark.parametrize("path", [
    "/xiu/../app.py", "/xiu/..%2fapp.py", "/xiu/%2e%2e/app.py", "/xiu/..\\app.py", "/xiu/../../secret.js",
    "/xiu/sub/deep.js", "/xiu/sub%2fdeep.js", "/xiu/notes.txt", "/xiu/build.py", "/xiu/INDEX.HTML", "/xiu/Index.html",
    "/xiu/index.html.", "/xiu/index.html::$DATA", "/xiu/index.html%00", "/xiu/.xiu.css", "/xiu/missing.js",
    "/xiu/liminal_xiu.js/", "/xiu//etc/passwd", "/xiu/C:/Windows/win.ini", "/xiu/%5c..%5capp.py", "/xiu/a%20b.js",
])
def test_nothing_else_of_the_folder_or_outside_it_is_served(served, built, path):
    _app, port, _lines = served
    status, body, r = _get(port, path)
    assert status == 404 and body == b"not found", path
    assert "'wasm-unsafe-eval'" in r.getheader("Content-Security-Policy")


@pytest.mark.parametrize("path", ["/./xiu/xiu.css", "/Xiu/index.html", "/XIU/xiu.css", "/xiu/./xiu.css"])
def test_xius_folder_is_never_reached_by_another_path(served, path):
    """The frame serves its static folder's files by any path that finds them (another case on Windows, a "./"): never
    Xiu's, which go out only as /xiu/<name> (the real folder, its committed page and stylesheet)."""
    _app, port, _lines = served
    assert (xiu.FOLDER / "xiu.css").is_file()
    status, body, r = _get(port, path)
    assert (status, body) == (404, b"not found"), path
    assert _get(port, "/xiu/xiu.css")[0] == 200
    assert _get(port, "/login.css")[0] == 200  # the frame's own files as before


def test_a_name_is_served_only_as_the_folder_holds_it(built):
    assert xiu.xiu_file("/xiu/") == built / "index.html"
    assert xiu.xiu_file("/xiu/liminal_xiu.js") == built / "liminal_xiu.js"
    for path in ("/xiu", "/", "/xiu/x.js", "/xiu/../xiu/index.html", "/other/index.html", "/xiu/sub"):
        assert xiu.xiu_file(path) is None, path
    # a folder that is not there serves nothing
    assert xiu.xiu_file("/xiu/", built / "gone") is None


def test_only_xius_paths_carry_a_content_security_policy(served, built):
    """The truth, not a claim: Xiu's paths carry the strict policy, and the login's other pages send none at all (a
    policy for the whole site is a separate change)."""
    _app, port, _lines = served
    for path in ("/", "/login.js", "/login.css", "/api/status", "/missing"):
        _status, _body, r = _get(port, path)
        assert r.getheader("Content-Security-Policy") is None, path
    for path in ("/xiu/", "/xiu/liminal_xiu.js", "/xiu/liminal_xiu_bg.wasm", "/xiu/xiu.css", "/xiu/missing.js"):
        _status, _body, r = _get(port, path)
        assert r.getheader("Content-Security-Policy") == xiu.CSP, path


def test_the_page_is_for_this_machine_only_as_every_other(served, built):
    _app, port, _lines = served
    assert _get(port, "/xiu/", host="evil.example")[0] == 403
    assert _get(port, "/xiu/liminal_xiu_bg.wasm", host="evil.example:8795")[0] == 403


def test_held_by_an_app_xiu_is_served_under_its_login(folder, built, monkeypatch):
    """An app that inherits the login (the platform, the charts) answers it under /login/: Xiu at /login/xiu/."""
    from liminal_libs.apps import App, Scope

    class Holder(App):
        NAME, TITLE, ICON, PORT = "platform", "Liminal Platform", "chip", 8775
        LOGIN = True

    monkeypatch.setattr(Scope, "find", classmethod(lambda cls, start=None, env=None: None))
    app = Holder(log=lambda m: None)
    port = int(app.start(0).rstrip("/").rsplit(":", 1)[1])
    try:
        status, body, _r = _get(port, "/login/xiu/")
        assert status == 200 and b'<canvas id="xiu"' in body
        status, body, r = _get(port, "/login/xiu/liminal_xiu_bg.wasm")
        assert (status, body, r.getheader("Content-Type")) == (200, WASM, "application/wasm")
        status, _body, r = _get(port, "/login/xiu")
        assert status == 308 and r.getheader("Location") == "xiu/"  # /login/xiu/, from /login/xiu
        assert _get(port, "/login/xiu/../users.db")[0] == 404
    finally:
        app.stop()


class _Scripts(HTMLParser):
    def __init__(self):
        super().__init__()
        self.scripts, self.inline, self.handlers = [], [], []
        self._in_script = False

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        self.handlers += [k for k in attrs if k.startswith("on")]
        if tag == "script":
            self.scripts.append(attrs)
            self._in_script = True

    def handle_endtag(self, tag):
        if tag == "script":
            self._in_script = False

    def handle_data(self, data):
        if self._in_script and data.strip():
            self.inline.append(data)


def test_the_pages_only_script_is_wasm_bindgens_loader():
    html = (PAGE / "index.html").read_text(encoding="utf-8")
    found = _Scripts()
    found.feed(html)
    assert found.scripts == [{"type": "module", "src": "liminal_xiu.js"}]
    assert found.inline == [] and found.handlers == [] and "javascript:" not in html
    assert '<canvas id="xiu"' in html and "<title>Liminal 修</title>" in html
    # the folder commits the page and its stylesheet; the loader and the app are built, never committed
    assert sorted(p.name for p in PAGE.iterdir() if p.suffix in (".html", ".css")) == ["index.html", "xiu.css"]
    ignored = (ROOT / ".gitignore").read_text(encoding="utf-8").splitlines()
    assert "src/liminal_login/static/xiu/*.js" in ignored and "src/liminal_login/static/xiu/*.wasm" in ignored


def _build_web():
    spec = importlib.util.spec_from_file_location("build_web", ROOT / "xiu" / "build_web.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)  # defines its functions; builds nothing
    return module


def test_build_web_holds_the_cli_to_the_locked_wasm_bindgen():
    bw = _build_web()
    lock = (ROOT / "xiu" / "Cargo.lock").read_text(encoding="utf-8")
    locked = bw.locked_version(lock)
    assert re.fullmatch(r"0\.2\.\d+", locked)
    assert bw.locked_version('[[package]]\nname = "wasm-bindgen-futures"\nversion = "0.4.80"\n') is None
    assert bw.cli_version("wasm-bindgen 0.2.130\n") == "0.2.130" and bw.cli_version("nothing") is None
    # the workspace asks for the version the lock holds (the CLI the README names is that one)
    cargo = (ROOT / "xiu" / "Cargo.toml").read_text(encoding="utf-8")
    assert f'wasm-bindgen = "{locked}"' in cargo
    assert bw.OUT == ROOT / "src" / "liminal_login" / "static" / "xiu" == xiu.FOLDER.resolve()
    assert bw.BUILT == ("liminal_xiu.js", "liminal_xiu_bg.wasm")


def test_build_web_refuses_a_cli_of_another_version_before_building(monkeypatch, tmp_path):
    """build() asks the wasm-bindgen CLI its version and refuses one that is not the locked version, before cargo
    builds anything. The process calls are stand-ins: nothing is run."""
    bw = _build_web()
    locked = bw.locked_version((ROOT / "xiu" / "Cargo.lock").read_text(encoding="utf-8"))
    asked = []

    def stand_in(command, **_kwargs):
        asked.append(command)
        if command[1:] == ["--version"]:
            return bw.subprocess.CompletedProcess(command, 0, "wasm-bindgen 0.2.1\n", "")
        raise AssertionError(f"build() went on to run {command}")

    monkeypatch.setattr(bw.shutil, "which", lambda name: "wasm-bindgen-stand-in")
    monkeypatch.setattr(bw.subprocess, "run", stand_in)
    with pytest.raises(bw.BuildError, match=rf"wasm-bindgen 0\.2\.1 is installed .* built with {re.escape(locked)}"):
        bw.build(tmp_path / "out")
    assert asked == [["wasm-bindgen-stand-in", "--version"]]
    assert not (tmp_path / "out").exists()


def test_build_web_makes_the_loader_start_xiu_and_refuses_another_loader():
    bw = _build_web()
    loader = "async function __wbg_init(module_or_path) {}\nexport { initSync, __wbg_init as default };\n"
    started = bw.loader_with_start(loader)
    assert started.startswith(loader) and started.rstrip().endswith("__wbg_init();")
    assert bw.loader_with_start(started) == started  # once
    with pytest.raises(bw.BuildError):
        bw.loader_with_start("module.exports = {};\n")  # not --target web's


def test_the_versions_agree():
    tomllib = pytest.importorskip("tomllib")
    project = tomllib.loads((ROOT / "pyproject.toml").read_text(encoding="utf-8"))
    cargo = tomllib.loads((ROOT / "xiu" / "Cargo.toml").read_text(encoding="utf-8"))
    assert project["project"]["version"] == __version__ == cargo["workspace"]["package"]["version"] == "0.22.10"
    assert "static/xiu/*" in project["tool"]["setuptools"]["package-data"]["liminal_login"]
    # the oldest Rust the workspace names is the one the README gives and the one CI's xiu-msrv job installs (read
    # from Cargo.toml there); cosmic-text 0.19, locked through glyphon 0.12, needs 1.89
    rust = cargo["workspace"]["package"]["rust-version"]
    assert tuple(int(p) for p in rust.split(".")) >= (1, 89)
    assert f"Rust {rust} or newer" in (ROOT / "README.md").read_text(encoding="utf-8")
    ci = (ROOT / ".github" / "workflows" / "ci.yml").read_text(encoding="utf-8")
    assert "xiu-msrv:" in ci and 'cargo +"$v" check' in ci


def test_xius_route_has_its_row_in_the_logins_table(folder):
    from liminal_login import routes

    rows = [r for r in routes.ROUTES if r[1].startswith(xiu.PREFIX)]
    assert [(r[0], r[1], r[3], r[4]) for r in rows] == [("GET", "/xiu/{file}", "read", "page"),
                                                       ("GET", "/xiu/grid-font", "read", "page")]
    app = LoginApp(folder, log=lambda m: None, failure_delay=0)
    try:
        listed = {(r["method"], r["path"]) for r in app.internal()["routes"] if r["own"]}
    finally:
        app.close()
    assert ("GET", "/xiu/{file}") in listed


def test_the_login_puts_xius_paths_on_its_handlers(folder):
    app = LoginApp(folder, log=lambda m: None, failure_delay=0)
    try:
        assert app.__dict__["_inner_handler"].__name__.endswith("WithXiu")
        app.start(0)
        assert app._httpd.RequestHandlerClass.__name__.endswith("WithXiu")
    finally:
        app.close()
