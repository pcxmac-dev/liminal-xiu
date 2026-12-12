# Licence requirements: liminal-xiu

## This repository's code

Everything in this repository is Liminal's own code, released under the **BSD Zero Clause License (0BSD)**: the Python
login app (`src/liminal_login`) and the Rust workspace of Xiu (`xiu/`: xiu-core, xiu-scheme, xiu-render, xiu-app, and
since 0.23.0 xiu-pty and xiu-pty-host, the program `liminal-xiu-pty`; since 0.23.1 xiu-term, the emulator; since 0.23.2
xiu-stream, the stream between a window and its pty host, and xiu-glyphs, the shared glyph cache). The
full text is in [LICENSE](LICENSE). You may use, copy, modify and distribute it for any purpose, with or without a fee,
and nothing is asked of you in return: no notice to keep, no credit to give, no conditions. It comes with no warranty.
(Until 2026-12-03 the Rust workspace said `license = "MIT"`; it now says `0BSD`.)

The copyright holder (the Liminal authors, pcxmac-dev) may release *future* versions under a stricter licence if that is
ever needed. Every version already released stays 0BSD: a copy you have under 0BSD stays yours under 0BSD.
Contributions from outside are accepted only under 0BSD terms that keep that freedom: by offering one, you license it
under 0BSD, so it can go on with the code whatever licence a later version takes.

### Keyboard layout charts

The printable key charts and accent combinations in `xiu/crates/xiu-term/src/layouts/` are Liminal-authored
0BSD data. The chart positions use W3C physical code names. Each row gives the key's base, Shift, AltGr
and Shift+AltGr characters and the planes affected by Caps Lock. A dotted circle marks a dead accent,
a middle dot marks an empty level, and ␣ and ⍽ stand for space and non-breaking space. The composition
chart lists the following characters in the same order as their composed results.

The reference variants are Microsoft's US (`00000409`), US-International (`00020409`), UK (`00000809`),
German (`00000407`), legacy French AZERTY (`0000040C`), US Dvorak (`00010409`) and Colemak
(`00060409`). The tests' expected character levels were checked independently against the installed
Windows layouts. No third-party keyboard artwork, source file or table is distributed.
[Microsoft keyboard layout charts](https://learn.microsoft.com/en-us/globalization/windows-keyboard-layouts)
and [Colemak multilingual layout chart](https://colemak.com/Multilingual).

## Third-party parts in this repository

None in the tracked files: every file here is Liminal's own.

Generated, not tracked: `xiu/build_web.py` writes `src/liminal_login/static/xiu/liminal_xiu_bg.wasm` and its loader
`liminal_xiu.js` (wasm-bindgen's output, MIT OR Apache-2.0). They are compiled from the crates listed below, and the
package-data glob `static/xiu/*` puts them in a wheel built after a web build, so their notice duties (below) apply to
such a wheel and to the login app serving them at `/xiu/`.

## Dependencies (installed, not included)

None of these is in this repository: pip and cargo fetch them.

### The login app (Python)

- **liminal-libs** (>=1.98.0): Liminal's own library (pcxmac-dev/liminal-libs), 0BSD under the same decision (D21).
  It brings pandas, numpy, requests, plotly, tzdata, exchange_calendars, duckdb and pymongo and a few third-party files,
  all listed in its own LICENSE.md; among them **certifi** (MPL-2.0, see below).
- **cryptography** (>=42; 50.0.2 here): Apache-2.0 OR BSD-3-Clause. Its wheels include **OpenSSL** (4.0.3 here, named
  in the wheel's SBOM; OpenSSL 3 and later are Apache-2.0, to confirm for 4.0.3) and bring **cffi** (MIT-0) and
  **pycparser** (BSD-3-Clause).
- Tests only (`dev` extra): **pytest** (MIT).

These are notice-only: installing and using them asks nothing of you, and whoever redistributes them keeps their
licence and notice files with them. The exception is **certifi** (through requests): **MPL-2.0**, a file-level copyleft;
unchanged it only needs its notice kept, a changed copy of its files would have to be offered under MPL-2.0.

### Xiu (Rust, `xiu/Cargo.lock`)

Direct dependencies: winit 0.30.13 (Apache-2.0), wgpu 30.0.2 (MIT OR Apache-2.0), cosmic-text 0.19.0 (MIT OR Apache-2.0), log, env_logger, unicode-width, unicode-segmentation, png, arboard, windows-sys, wasm-bindgen, wasm-bindgen-
futures, js-sys (in the browser build, since 0.22.7) and web-sys (all MIT OR Apache-2.0), pollster (Apache-2.0/MIT), and Liminal's own **plugin-xiu-demos**
(pcxmac-dev/plugin-xiu-demos: the crate xiu-demos 0.1.1, fetched by git at commit f9003c3, 0BSD; the background schemes
compiled in). It implements this workspace's xiu-scheme (patched to the path crate here) and brings no third-party crate
of its own beyond log and wgpu, already listed.

| T32D1a package | Role | Licence |
| --- | --- | --- |
| xiu-draw | Xiu's shared quad pipeline, offscreen GPU device setup and display-list drawer | 0BSD |

The optional display-list renderer reads Liminal's **lhtml-display-list** 0.3.0 (format 0.2,
plugin-xiu-html at 1a9fe04, 0BSD). Its binary decoder adds **postcard** 1.2.0, **cobs** 0.3.0
and **embedded-io** 0.4.0 and 0.6.1. Each offers MIT OR Apache-2.0, with MIT selected.
The shared pipeline uses xiu-core, xiu-glyphs, wgpu and native pollster, all previously locked.

### T32D2 native HTML pages

The native app uses plugin-xiu-html at `1a9fe04`. These are the 39 additions to the lock.
The URL and encoding libraries are taken under MIT wherever their manifests offer a choice.

| Packages added | Declared licence | Use |
| --- | --- | --- |
| lhtml-engine, lhtml-dom, lhtml-resource, lhtml-layout, lhtml-paint, lhtml-image, lhtml-text | 0BSD | Native document sessions, layout, resource resolution and rasterization |
| lhtml-css, lhtml-parse | 0BSD AND BSD-3-Clause | WHATWG user-agent CSS, quirks and character reference tables |
| url, form_urlencoded, idna, idna_adapter, utf8_iter, utf_types, core_detect, stable_deref_trait | MIT or Apache-2.0 | URL, IDNA and encoding support |
| displaydoc, multiversion_no_op | MIT or Apache-2.0 | Procedural macros |
| synstructure | MIT | Build-time derive support |
| encoding_rs | (Apache-2.0 OR MIT) AND BSD-3-Clause | Encoding and WHATWG data |
| icu_collections, icu_locale_core, icu_normalizer, icu_normalizer_data, icu_properties, icu_properties_data, icu_provider, litemap, potential_utf, tinystr, writeable, yoke, zerofrom, zerotrie, zerovec | Unicode-3.0 | ICU4X data and IDNA processing |
| yoke-derive, zerofrom-derive, zerovec-derive | Unicode-3.0 | Build-time ICU4X derives |

The MIT notices name the Rust Project Developers (core_detect, 2017–2020), the Mozilla Foundation
(encoding_rs, multiversion_no_op, utf_types, utf8_iter), the rust-url developers (form_urlencoded,
2013–2016, idna and url, 2013–2025, and idna_adapter), Robert Grosse (stable_deref_trait, 2017)
and Nika Layzell (synstructure, 2016). displaydoc's manifest names Jane Lusby.

```text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

The BSD-3-Clause notice covers the WHATWG portions of lhtml-css, lhtml-parse and encoding_rs.

```text
Copyright © WHATWG (Apple, Google, Mozilla, Microsoft).

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

All 18 ICU4X packages carry this notice.

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 2020-2024 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.

SPDX-License-Identifier: Unicode-3.0

—

Portions of ICU4X may have been adapted from ICU4C and/or ICU4J.
ICU 1.8.1 to ICU 57.1 © 1995-2016 International Business Machines Corporation and others.
```

Since 0.23.0 (the ConPTY spike, O7·T10 design §19 step 0) **xiu-pty** and **xiu-pty-host** name two crates directly that
were already in the lock: **parking_lot** 0.12.5 (MIT OR Apache-2.0; the tab's lock let go fairly) and **windows-sys**
0.61.2 (MIT OR Apache-2.0) with features of its own that only add bindings: `Win32_Storage_FileSystem`,
`Win32_System_Environment`, `Win32_System_JobObjects`, `Win32_System_LibraryLoader`, `Win32_System_Pipes`,
`Win32_System_SystemInformation`, `Win32_System_Com` and `Win32_UI_Shell` (Program Files as Windows names it),
`Win32_System_Diagnostics_Debug` and `Win32_Security_Cryptography` (xiu-pty-host: the recorder's error mode and its
own SHA-256) and the ones xiu-app and xiu-core named already. No crate is new to the lock: its third-party entries are
unchanged.

Since 0.23.1 (the emulator, O7·T10 design §19 step 1) **xiu-term** brings one crate new to the lock: **vte** 0.15.0
(Apache-2.0 OR MIT; Liminal takes MIT, D21), the escape-sequence parser, default features only (`std`). Its own
dependencies, **arrayvec** 0.7.9 (MIT OR Apache-2.0) and **memchr** 2.8.3 (Unlicense OR MIT), were in the lock
already; xiu-term also names memchr and **unicode-width** 0.2.3 (MIT OR Apache-2.0) directly. vte's optional
dependencies (`log`, `bitflags`, `cursor-icon`, `serde`) come only with features Xiu does not take, and are not in the
lock through it. vte is compiled into Xiu once the window and the page lay out its screen (0.23.4); its notice
then goes into the notices file below with the rest.

Since 0.23.2 (the ptys, the stream and the pty host, design §19 step 2) no crate is new to the lock. **xiu-stream** is
ours and has no dependency. **xiu-pty** names, on Linux, **rustix** 1.1.6 (Apache-2.0 WITH LLVM-exception OR
Apache-2.0 OR MIT; Liminal takes MIT, D21) with its `pty`, `termios`, `process`, `event` and `fs` features, which add
bindings only (its dependencies, bitflags and linux-raw-sys 0.12.1, were in the lock already through wgpu and winit),
and on Unix **libc** 0.2.191 (MIT OR Apache-2.0) for the passwd entry, the wait and the steps between fork and exec;
**xiu-pty-host** names libc too (its SIGTERM handler), and xiu-stream and parking_lot on every system. No GPL, LGPL or
MPL.

Tests only, never compiled into Xiu (a dev-dependency of xiu-term since the 0.23.1 fix round; the verify's question 4
(a), D21): **vt100** 0.18.1 (MIT), a second emulator that the differential test compares xiu-term against, and its one
dependency new to the lock, **itoa** 1.0.19 (MIT OR Apache-2.0; Liminal takes MIT). Its other dependencies, vte 0.15.0
and unicode-width 0.2.3, are xiu-term's own. Neither is in a build, a wheel or the `.wasm`, so neither needs a notice.

**Microsoft's ConPTY package** (`Microsoft.Windows.Console.ConPTY` 1.25.261109001 from nuget.org, `conpty.dll` and
`OpenConsole.exe`, MIT, © Microsoft Corporation) was downloaded only to record C1 against it, into a scratch folder
outside the repository (question 7 (a)). Nothing of it is in this repository, a build or a wheel; shipping it would be
asked first and would carry its MIT notice.

T32C moves terminal rendering to Xiu's 0BSD instanced-quad pipeline. The locked dependency changes are:

| Package | Role | Selected licence |
| --- | --- | --- |
| xiu-glyphs | Terminal and page atlas, now linked by the renderer on every target | 0BSD |
| cosmic-text 0.19.0 | Direct font selection and shaping dependency | MIT |
| swash 0.2.10 | Existing rasterizer through cosmic-text | MIT |
| glyphon 0.12.0 and lru 0.16.4 | Removed from both release graphs and the lockfile | — |

The T32C lockfile contains 326 packages, including the ten Liminal crates. No new third-party package, font or driver is included.

T32B adds **xiu-glyphs** (0BSD). Its nine new third-party lock entries are **sha2** 0.10.9,
**block-buffer** 0.10.4, **cpufeatures** 0.2.17, **crypto-common** 0.1.7, **digest** 0.10.7,
**typenum** 1.20.1 and **serde_json** 1.0.157 (each MIT OR Apache-2.0, MIT chosen), plus
**generic-array** 0.14.7 and **zmij** 1.0.23 (MIT). Existing dependencies provide etagere,
wgpu, serde, log, libc and windows-sys under their MIT option. Powerline fallbacks are original
0BSD drawings. The font path uses fonts installed on the host.

The lock file holds 318 `[[package]]` entries (counted 2026-12-07 at 0.23.2: 317 at 0.23.1, four more than at 0.23.0
with xiu-term and vte and the tests' vt100 and itoa, then xiu-stream): 9 are ours (xiu-core, xiu-scheme, xiu-render,
xiu-app, xiu-pty, xiu-pty-host, xiu-term and xiu-stream in this repository, xiu-demos from plugin-xiu-demos) and 309
third-party crates. Their licence families, as
each crate declares them (recounted 2026-12-05 from `cargo metadata --locked`, vte the one new; vt100 and itoa added
2026-12-07 from their manifests): MIT OR Apache-2.0 in its spellings (188), MIT (65),
Apache-2.0 (11), Unlicense OR MIT (6), choices including Zlib (17), Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT
(4), Zlib (3), BSD-3-Clause (2), BSD-2-Clause (1), ISC (1), BSL-1.0 (2: clipboard-win and error-code, Windows),
Apache-2.0 AND MIT (1), (MIT OR Apache-2.0) AND Unicode-3.0 (1: unicode-ident, Unicode data), choices offering BSD or
0BSD (5), and two that offer a copyleft choice beside a permissive one: **self_cell** (Apache-2.0 OR GPL-2.0-only:
Liminal takes Apache-2.0) and **r-efi** (MIT OR Apache-2.0 OR LGPL-2.1-or-later: built for UEFI targets only, never
here). The 2026-12-03 count (309, with Unlicense OR MIT 9, Zlib choices 14 and three UNKNOWN) differs: the three it
called UNKNOWN, **objc2-app-kit**, **objc2-core-graphics** and **objc2-io-surface** 0.3.2 (macOS-only, through arboard,
never built here), declare Zlib OR Apache-2.0 OR MIT in the registry's metadata, and the lock holds six Unlicense OR MIT
crates (aho-corasick, memchr, same-file, termcolor, walkdir, winapi-util), not nine.

All of these are notice-only for us: a distributed Xiu executable or `.wasm` must carry each crate's copyright notice
and licence text (Apache-2.0 also asks for any NOTICE file; none of these crates has one). Some crates ship no licence
text (harfrust, profiling, spirv, clipboard-win, gl_generator, khronos_api), so a notices file takes their texts from
upstream. **Release builds of Xiu carry a generated third-party notices file, `THIRD-PARTY-NOTICES.md`, with every
compiled crate's licence and notice.** It is still to do: no notices tool (cargo-about or similar) is installed here,
so it was not generated yet, and nothing should hand out a Xiu binary or a wheel with the `.wasm` before it is.

Two parts compiled into **Linux builds only** are not notice-only:

- **Cantarell-Regular.ttf**, embedded by sctk-adwaita through winit's default `wayland-csd-adwaita` feature to draw
  title bars: **OFL-1.1**. Asks of a distributed Linux binary: include the font's copyright and the OFL-1.1 text, do not
  sell the font on its own, keep any changed font under OFL. It does not reach our code. Under D21 it is to be dropped
  (winit without `wayland-csd-adwaita`, or with `wayland-csd-adwaita-notitle`).
- **wayland-protocols-plasma** 0.3.12, through winit's `wayland` feature: the crate says MIT, but 17 of the KDE protocol
  files it compiles say LGPL-2.1-or-later. What that asks of a binary (at least keeping their LGPL notice) is to
  confirm.

Build tools, not shipped: the Rust toolchain (MIT OR Apache-2.0); **wasm-bindgen-cli** 0.2.130 (MIT OR Apache-2.0,
with ring (Apache-2.0 AND ISC) and rustls inside it, nothing of which reaches the output); on Windows the MSVC linker
and runtime (Microsoft's terms: a Windows binary handed to others needs Microsoft's Visual C++ redistributable, under
Microsoft's redistribution terms).

At run time Xiu loads the user's own GPU driver, Vulkan loader, OpenGL and window-system libraries, and draws with the
system's or the browser's fonts. None of them is shipped: each is under its maker's terms on the user's machine. Since
0.22.7 the login hands one of them, the grid font native Xiu picks (Cascadia Mono, OFL-1.1, or Consolas, Microsoft's
terms, on Windows; DejaVu Sans Mono and the like on Linux), read-only from the host's own fonts to the browser showing
Xiu (`/xiu/grid-font`, answered only to a request whose Host header names this machine, the one check every Xiu path
has). It is the user's own installed copy, handed to the user's own browser; nothing of it is in the repository, a
wheel or a build.

CI only: `.github/workflows/ci.yml` runs GitHub's `actions/checkout`, `actions/setup-python`, `actions/cache` (all
MIT) and the Rust toolchain on GitHub's runners.

## Software and services it drives

Separate programs, images and services the user installs (or the user's Docker pulls) and whose terms the user accepts.
Liminal does not ship, bundle or re-publish any of them, so their licences put no duty on Liminal or on anyone who copies
this repository; duties such as a GPL source offer fall on whoever redistributes them.

- **The remote login's containers** (`docker/`): the image built from `python:3.13-slim` (Debian: GPL-2.0, GPL-3.0 and
  LGPL packages; CPython under the PSF licence) and **Caddy** `caddy:2.10-alpine` (Caddy Apache-2.0; Alpine's packages
  mixed, GPL-2.0 among them). Built and run locally they ask nothing. Pushing a built image to a registry would be
  distribution: the GPL packages' sources must then be offered and the notices kept, and the image would also carry
  liminal-libs' GSHHG tiles with their LGPL-3.0 notices.
- **The mail server container** `liminal-login server` runs, from the image the user's login file names (the README's
  example is `foxcpp/maddy`; maddy is GPL-3.0, to confirm), on **Docker Engine** (Apache-2.0) or **Docker Desktop**
  (Docker's subscription terms, which bind that user).
- **Mail** through the user's own SMTP and IMAP provider (sign-up codes): the provider's account terms.
- **nslookup** (the domain's mail record), **Windows' Credential Manager** and **Git** (GPL-2.0-only, the Codebase
  view): the system's own terms.
- **SQLite** (public domain, through Python's `sqlite3`).

Liminal's master licence summary: https://github.com/pcxmac-dev/liminal/blob/main/LICENSES.md
