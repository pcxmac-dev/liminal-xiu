"""Builds Liminal Xiu for a browser (0.22.0): the same Rust app compiled for wasm32-unknown-unknown, bound with
wasm-bindgen, written beside the page the login app serves at /xiu/ (src/liminal_login/static/xiu/).

    python xiu/build_web.py            # cargo build --release for wasm32, then wasm-bindgen, then the two files copied
    python xiu/build_web.py --out DIR  # into DIR instead (a check's own folder)

It needs, once, as the user (nothing system-wide):

    rustup target add wasm32-unknown-unknown
    cargo install wasm-bindgen-cli --version <the wasm-bindgen version in xiu/Cargo.lock> --locked

What it writes: liminal_xiu_bg.wasm (the app) and liminal_xiu.js, wasm-bindgen's generated loader, the page's only
JavaScript. The page (index.html, committed) has no script of its own, so the loader is made to start the app itself:
one call of its own init function is appended to it (`START`). Both files are built, never committed (.gitignore).
No npm or other JavaScript tooling is used."""
from __future__ import annotations

import argparse
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

XIU = Path(__file__).resolve().parent  # the Cargo workspace
REPO = XIU.parent
OUT = REPO / "src" / "liminal_login" / "static" / "xiu"  # what the login app serves at /xiu/
TARGET = "wasm32-unknown-unknown"
BIN = "liminal-xiu"  # the app's binary, built for the browser as liminal-xiu.wasm
NAME = "liminal_xiu"  # the names the page loads: liminal_xiu.js and liminal_xiu_bg.wasm
BUILT = (f"{NAME}.js", f"{NAME}_bg.wasm")
# the one line added to the loader: its init, which fetches the .wasm beside it and runs the app's main
START = ("\n// liminal-xiu (xiu/build_web.py): the page has no script of its own, so the loader starts Xiu itself\n"
         "__wbg_init();\n")


class BuildError(Exception):
    pass


def locked_version(lock_text: str, package: str = "wasm-bindgen") -> str | None:
    """The version of `package` in a Cargo.lock's text, None when it holds none."""
    found = re.search(r'\[\[package\]\]\s*name = "' + re.escape(package) + r'"\s*version = "([^"]+)"', lock_text)
    return found.group(1) if found else None


def cli_version(text: str) -> str | None:
    """The version `wasm-bindgen --version` printed ("wasm-bindgen 0.2.130")."""
    found = re.search(r"wasm-bindgen\s+(\d+\.\d+\.\d+)", text)
    return found.group(1) if found else None


def loader_with_start(loader: str) -> str:
    """wasm-bindgen's loader with the call that starts the app appended; refused when it is not the loader this expects
    (a --target web module whose default export is __wbg_init), or already has the call."""
    if START.strip() in loader:
        return loader
    if not re.search(r"^export \{[^}]*\b__wbg_init as default\b[^}]*\};?\s*$", loader, re.M) \
            and "export default __wbg_init" not in loader:
        raise BuildError("the loader wasm-bindgen wrote does not export __wbg_init as its default: was it built with "
                         "--target web?")
    return loader.rstrip("\n") + "\n" + START


def run(command: list[str], cwd: Path) -> str:
    print("$", " ".join(command), flush=True)
    done = subprocess.run(command, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace")
    out = (done.stdout or "") + (done.stderr or "")
    if out.strip():
        print(out.rstrip(), flush=True)
    if done.returncode != 0:
        raise BuildError(f"{command[0]} ended with code {done.returncode}")
    return out


def build(out: Path = OUT) -> list[Path]:
    """Builds the app for the browser and writes its two files into `out`; returns them."""
    want = locked_version((XIU / "Cargo.lock").read_text(encoding="utf-8"))
    if want is None:
        raise BuildError("xiu/Cargo.lock holds no wasm-bindgen")
    bindgen = shutil.which("wasm-bindgen")
    if bindgen is None:
        raise BuildError(f"no wasm-bindgen on PATH: cargo install wasm-bindgen-cli --version {want} --locked")
    have = cli_version(run([bindgen, "--version"], XIU))
    if have != want:
        raise BuildError(f"wasm-bindgen {have} is installed and the app is built with {want}: "
                         f"cargo install wasm-bindgen-cli --version {want} --locked")
    run(["cargo", "build", "--release", "--locked", "--target", TARGET, "-p", "xiu-app", "--bin", BIN], XIU)
    wasm = XIU / "target" / TARGET / "release" / f"{BIN}.wasm"
    if not wasm.is_file():
        raise BuildError(f"cargo built no {wasm}")
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="xiu-web-") as tmp:
        run([bindgen, "--target", "web", "--no-typescript", "--out-name", NAME, "--out-dir", tmp, str(wasm)], XIU)
        loader = Path(tmp) / BUILT[0]
        loader.write_text(loader_with_start(loader.read_text(encoding="utf-8")), encoding="utf-8", newline="\n")
        written = []
        for name in BUILT:
            source, target = Path(tmp) / name, out / name
            if not source.is_file():
                raise BuildError(f"wasm-bindgen wrote no {name}")
            partial = target.with_name(target.name + ".part")
            shutil.copyfile(source, partial)
            partial.replace(target)  # whole or not at all: a page loading meanwhile gets the old file or the new
            written.append(target)
    index = out / "index.html"
    if out == OUT and not index.is_file():
        raise BuildError(f"{index} is missing: it is committed with the repository")
    for path in written:
        print(f"wrote {path} ({path.stat().st_size:,} bytes)", flush=True)
    return written


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build Liminal Xiu for a browser (wasm32 + wasm-bindgen).")
    parser.add_argument("--out", type=Path, default=OUT, help=f"where the two files go (default {OUT})")
    parser.add_argument("--wasm-bindgen-version", action="store_true",
                        help="print the wasm-bindgen version xiu/Cargo.lock holds (the CLI to install) and end")
    args = parser.parse_args(argv)
    if args.wasm_bindgen_version:
        print(locked_version((XIU / "Cargo.lock").read_text(encoding="utf-8")) or "")
        return 0
    try:
        build(args.out.resolve())
    except BuildError as e:
        print(f"build_web.py: {e}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
