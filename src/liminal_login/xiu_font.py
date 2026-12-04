"""The grid font Xiu in a browser draws with (0.22.7): the very file the native window picks, read from this host's own
fonts, so the page's text is drawn from the same outlines by the same rasteriser (cosmic-text and swash, compiled into
the WASM) and looks as the window does. No font is bundled (D21: Cascadia Mono is OFL); a host without any font of the
list serves none, and the page then draws with the browser's own fonts.

The file is found as native Xiu finds it (xiu/crates/xiu-render/src/fonts.rs, through cosmic-text's fontdb), with no
other software: the same font folders in the same order (Windows: %SYSTEMROOT%\\Fonts, then the user's
AppData\\Local and AppData\\Roaming Microsoft\\Windows\\Fonts; Linux: the folders fontconfig's fonts.conf names, else
/usr/share/fonts, /usr/local/share/fonts, ~/.fonts and ~/.local/share/fonts), every .ttf/.ttc/.otf/.otc in them and
below, each face's family names as fontdb reads them (the typographic family, name 16, else the family, name 1), the
first family of the OS's preference list (PREFERENCES: the same list as fonts.rs, a test holds them equal) that any
face has, and among that family's faces the one fontdb's CSS-like query picks for normal width, normal style and
weight 400. Only the name, OS/2 and post tables of each file are read, once per process (the answer is kept, and looked
for again only when its file is gone)."""
from __future__ import annotations

import os
import re
import struct
import sys
import threading
import time
from dataclasses import dataclass
from pathlib import Path

# the monospace families the grid's font is picked from, in order, per OS: fonts.rs's monospace_preferences
PREFERENCES = {
    "windows": ("Cascadia Mono", "Consolas", "Lucida Console", "Courier New"),
    "unix": ("DejaVu Sans Mono", "Noto Sans Mono", "Liberation Mono", "Ubuntu Mono"),
}
SUFFIXES = {".ttf", ".ttc", ".otf", ".otc"}
# what each kind of file is sent as, by its first four bytes
TYPES = {b"\x00\x01\x00\x00": "font/ttf", b"true": "font/ttf", b"OTTO": "font/otf", b"ttcf": "font/collection"}
# a larger file is not served (the fonts of the lists are well under 1 MB; a CJK collection is some 20 MB)
MAX_BYTES = 64 * 1024 * 1024


@dataclass(frozen=True)
class Face:
    path: Path
    index: int
    families: tuple[str, ...]
    weight: int = 400
    stretch: int = 5  # usWidthClass: 5 is normal
    style: str = "normal"  # normal, italic or oblique


def os_name(platform: str | None = None) -> str:
    return "windows" if (platform or sys.platform).startswith("win") else "unix"


def font_dirs(platform: str | None = None, env=None) -> list[Path]:
    """The folders fontdb's load_system_fonts reads, in its order."""
    env = os.environ if env is None else env
    if os_name(platform) == "windows":
        root = env.get("SYSTEMROOT")
        dirs = [Path(root) / "Fonts" if root else Path("C:\\Windows\\Fonts\\")]
        home = env.get("USERPROFILE")
        if home:
            dirs += [Path(home) / "AppData" / "Local" / "Microsoft" / "Windows" / "Fonts",
                     Path(home) / "AppData" / "Roaming" / "Microsoft" / "Windows" / "Fonts"]
        return dirs
    home = env.get("HOME")
    configured = fontconfig_dirs(env)
    if configured:
        return configured
    dirs = [Path("/usr/share/fonts/"), Path("/usr/local/share/fonts/")]
    if home:
        dirs += [Path(home) / ".fonts", Path(home) / ".local/share/fonts"]
    return dirs


def fontconfig_dirs(env=None, conf: Path = Path("/etc/fonts/fonts.conf")) -> list[Path]:
    """The <dir> folders of fontconfig's own configuration (its includes not followed): "~" and prefix="xdg"
    resolved as fontconfig does."""
    env = os.environ if env is None else env
    try:
        text = conf.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return []
    home = env.get("HOME", "")
    xdg = env.get("XDG_DATA_HOME") or (f"{home}/.local/share" if home else "")
    out = []
    for attrs, value in re.findall(r"<dir([^>]*)>([^<]+)</dir>", text):
        value = value.strip()
        if 'prefix="xdg"' in attrs:
            if not xdg:
                continue
            value = f"{xdg}/{value}"
        elif value.startswith("~"):
            if not home:
                continue
            value = home + value[1:]
        out.append(Path(value))
    return out


def font_files(dirs) -> list[Path]:
    """Every font file in `dirs` and below, in the order the folders are read, each once."""
    seen, out = set(), []

    def walk(folder: Path) -> None:
        try:
            entries = list(os.scandir(folder))
        except OSError:
            return
        for entry in entries:
            try:
                real = Path(os.path.realpath(entry.path))
            except OSError:
                continue
            if real in seen:
                continue
            seen.add(real)
            if real.is_dir():
                walk(real)
            elif real.is_file() and real.suffix.lower() in SUFFIXES:
                out.append(real)

    for d in dirs:
        walk(Path(d))
    return out


def _u16(data: bytes, at: int) -> int:
    return struct.unpack_from(">H", data, at)[0]


def _u32(data: bytes, at: int) -> int:
    return struct.unpack_from(">I", data, at)[0]


def _tables(f, offset: int) -> dict[bytes, tuple[int, int]]:
    f.seek(offset)
    head = f.read(12)
    if len(head) < 12:
        return {}
    count = _u16(head, 4)
    raw = f.read(16 * count)
    return {raw[i:i + 4]: (_u32(raw, i + 8), _u32(raw, i + 12)) for i in range(0, len(raw) - 15, 16)}


def _read(f, where: tuple[int, int] | None, cap: int = 1 << 20) -> bytes:
    if where is None:
        return b""
    f.seek(where[0])
    return f.read(min(where[1], cap))


def _families(name: bytes) -> tuple[str, ...]:
    """The family names fontdb reads: the typographic family (16), else the family (1); Unicode ones (platform 0, or
    3 with encoding 0 or 1), a Mac Roman one when no Unicode one is English (US); English (US) first."""
    if len(name) < 6:
        return ()
    count, strings = _u16(name, 2), _u16(name, 4)
    records = []
    for i in range(count):
        at = 6 + 12 * i
        if at + 12 > len(name):
            break
        records.append(struct.unpack_from(">6H", name, at))

    def text(rec) -> str | None:
        platform, encoding, _lang, _nid, length, offset = rec
        raw = name[strings + offset:strings + offset + length]
        try:
            if platform == 0 or (platform == 3 and encoding in (0, 1)):
                return raw.decode("utf-16-be")
            if platform == 1 and encoding == 0:
                return raw.decode("mac_roman")
        except UnicodeDecodeError:
            return None
        return None

    def english(rec) -> bool:
        platform, encoding, lang = rec[0], rec[1], rec[2]
        return (platform == 3 and lang == 0x0409) or (platform == 1 and encoding == 0 and lang == 0)

    def collect(nid: int) -> list[tuple[str, bool]]:
        found = []
        for rec in records:
            if rec[3] == nid and (rec[0] == 0 or (rec[0] == 3 and rec[1] in (0, 1))):
                t = text(rec)
                if t is not None:
                    found.append((t, english(rec)))
        if not any(e for _t, e in found):
            for rec in records:
                if rec[3] == nid and rec[0] == 1 and rec[1] == 0:
                    t = text(rec)
                    if t is not None:
                        found.append((t, english(rec)))
                        break
        return found

    found = collect(16) or collect(1)
    if len(found) > 1:
        first = next((i for i, (_t, e) in enumerate(found) if e), 0)
        found[0], found[first] = found[first], found[0]
    return tuple(t for t, _e in found)


def faces_of(path: Path) -> list[Face]:
    """The faces of one font file (several for a collection), as fontdb reads them; none for a file it cannot."""
    out = []
    try:
        with open(path, "rb") as f:
            magic = f.read(12)
            if magic[:4] == b"ttcf" and len(magic) >= 12:
                n = _u32(magic, 8)
                offsets = list(struct.unpack(f">{min(n, 4096)}I", f.read(4 * min(n, 4096))))
            elif magic[:4] in TYPES:
                offsets = [0]
            else:
                return []
            for index, offset in enumerate(offsets):
                tables = _tables(f, offset)
                families = _families(_read(f, tables.get(b"name")))
                if not families:
                    continue
                os2 = _read(f, tables.get(b"OS/2"), 128)
                weight, stretch, style = 400, 5, "normal"
                if len(os2) >= 8:
                    weight = _u16(os2, 4)
                    stretch = _u16(os2, 6) if 1 <= _u16(os2, 6) <= 9 else 5
                if len(os2) >= 64:
                    version, selection = _u16(os2, 0), _u16(os2, 62)
                    style = "italic" if selection & 1 else "oblique" if version >= 4 and selection & 0x200 else style
                post = _read(f, tables.get(b"post"), 32)
                if style == "normal" and len(post) >= 8 and post[4:8] != b"\0\0\0\0":
                    style = "italic"
                out.append(Face(Path(path), index, families, weight, stretch, style))
    except (OSError, struct.error):
        return out
    return out


def best_match(candidates: list[Face], weight: int = 400) -> Face | None:
    """fontdb's find_best_match for normal width, normal style and `weight` (CSS Fonts 3, section 5.2): the first
    face, in the database's order, of the width, then the style, then the weight chosen."""
    if not candidates:
        return None
    s = [c.stretch for c in candidates]
    if 5 in s:
        stretch = 5
    else:
        narrower = [x for x in s if x < 5]
        stretch = max(narrower) if narrower else min(s)
    left = [c for c in candidates if c.stretch == stretch]
    style = next(st for st in ("normal", "oblique", "italic") if any(c.style == st for c in left))
    left = [c for c in left if c.style == style]
    w = [c.weight for c in left]
    if weight in w:
        chosen = weight
    elif 400 <= weight < 450 and 500 in w:
        chosen = 500
    elif 450 <= weight <= 500 and 400 in w:
        chosen = 400
    elif weight <= 500:
        thinner = [x for x in w if x <= weight]
        chosen = max(thinner) if thinner else min(x for x in w if x > weight)
    else:
        fatter = [x for x in w if x >= weight]
        chosen = min(fatter) if fatter else max(x for x in w if x < weight)
    return next(c for c in left if c.weight == chosen)


def pick(faces: list[Face], preferences) -> Face | None:
    """The grid's face: the first preferred family any face has (compared without case, as fonts.rs's pick_family),
    then the face fontdb's query picks among the faces with that exact family name."""
    names = {n.lower() for f in faces for n in f.families}
    for family in preferences:
        if family.lower() in names:
            return best_match([f for f in faces if family in f.families])
    return None


def find(platform: str | None = None, env=None, dirs=None) -> Face | None:
    """The face native Xiu draws its grid with on this host, or None when it has no font of its OS's list."""
    files = font_files(font_dirs(platform, env) if dirs is None else dirs)
    faces = [face for path in files for face in faces_of(path)]
    return pick(faces, PREFERENCES[os_name(platform)])


_lock = threading.Lock()
_found: list = []  # [Face | None, time.monotonic() when looked for] once looked for
KEEP_SECONDS = 60.0  # how long an answer (a face, or none) is kept before the fonts are read again


def grid_font(refresh: bool = False) -> Face | None:
    """find(), kept KEEP_SECONDS: looked for again after that (a font installed or removed since is seen, as a new
    native window sees it), at once when asked to or when the file found is gone."""
    with _lock:
        now = time.monotonic()
        if (refresh or not _found or now - _found[1] >= KEEP_SECONDS
                or (_found[0] is not None and not _found[0].path.is_file())):
            _found[:] = [find(), now]
        return _found[0]


def font_type(data: bytes) -> str | None:
    """The type a font file is sent as, by its first four bytes; None when it is not a font."""
    return TYPES.get(data[:4])
