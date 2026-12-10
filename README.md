# Liminal Xiu (修)

Liminal Xiu is the Liminal login app on its way to 1.0 (D4, D7): the same app, run as a local window, as a headless
service, or both, entered by its executable or a browser URL. The repository and its distribution are named
liminal-xiu since 0.21.0 (D10); the Python module `liminal_login`, the `liminal-login` command, the LiminalLogin task
and port 8795 keep their names until T26. Xiu's own program is the Rust workspace in `xiu/` (below), beside the
Python app in `src/`, which it replaces in time.

## Xiu (xiu/): a text shell in a window, or in a browser

`xiu/` is a Cargo workspace: `xiu-core` (where the window opens, where its place is kept, the renderer order, the
title, and the text shell: its line editing, history, scrollback, commands and UTF-8 widths; tested without a window),
`xiu-render` (the drawing surface and the shell's text on it: wgpu on Vulkan with OpenGL as the fallback, or in a
browser WebGPU with WebGL as the fallback; no DirectX or Metal is compiled in; text through the shared xiu-glyphs atlas), `xiu-scheme`
(what a background scheme drawn behind the text implements, the registry of those compiled in and the host that runs
the one chosen; the schemes themselves come from plug-ins, plugin-xiu-demos first, as Cargo dependencies) and `xiu-app`
(the executable, `liminal-xiu`, also built for a browser).

### In a terminal

Built and installed once (to `%USERPROFILE%\.cargo\bin`, on PATH; on Linux `~/.cargo/bin`):

```
cargo install --path xiu/crates/xiu-app --locked
```

Then, from any terminal:

```
liminal-xiu                        # opens the window: "Liminal 修", a text shell
liminal-xiu --no-animation         # the same, without the scheme moving behind the text
liminal-xiu --version              # liminal-xiu 0.22.7
liminal-xiu --help                 # what it takes
liminal-xiu --snapshot shot.png --size 1280x720 --overlay --type "echo 修 mixed" --type whoami
liminal-xiu --snapshot shot.png --overlay --bench 10   # then 10 s of frames off-screen at 60 a second: their CPU and times
```

The window opens with the shell's text hidden (the grey circle, below); shown, its first line names Xiu and its version ("Liminal 修 0.22.7", the same in a browser; `backend` names the
renderer), then the prompt `λ`. Type
at it (an input method too: 修 and the rest of CJK, wide characters taking two columns); Backspace, Delete, Left/Right,
Home/End and Enter edit and enter the line, Up/Down bring back lines entered before, the wheel and PageUp/PageDown
scroll back. The commands: `help`, `clear`, `echo ...`, `backend` (the renderer and its adapter), `version`, `whoami`
(the OS account), `scheme` (the background scheme, below: `scheme list`, `scheme set NAME`), `mystify` (the animation,
below: `mystify on`, `mystify off`, or alone to switch it), `overlay` (the shell's text: `overlay off`, `overlay
toggle`, or alone to switch it), `exit` (closes the window, as its close button does); anything else is answered in one
line. The text is the system's (Cascadia Mono or Consolas on Windows, with Microsoft YaHei or Yu Gothic for CJK; DejaVu
Sans Mono or Noto on Linux; a character no font has is a hollow box), at the monitor's DPI, every glyph on the grid
font's baseline (修 and an emoji too, as a browser places them).

Behind the text a background scheme moves, drawn in a pass of its own before the text's (0.22.5): the schemes are
compiled in from plug-ins (plugin-xiu-demos first, through `xiu-scheme`: no JavaScript, nothing loaded at run time);
`scheme list` lists them, the one drawn marked and the default said, `scheme set NAME` draws another for the session at
once, and `scheme` names the one drawn. plugin-xiu-demos brings two (0.22.8, its 0.3.0). The first and the default,
`ball`: behind the window an invisible cube whose front face is the window itself, with a padded soccer ball bouncing
about inside it on black (real geometry: pillowed panels, seams in grooves, an outline gently scalloped), lit by a light
moving inside the cube and traced per pixel, and on each face it hits the cube's grid of lines lights up in waves
running out from the contact point, as a drop of water lights a pond, gone in about 1.5 s. While the text is shown the
ball and its ripples are dimmed to 0.4 (Xiu's painter tells the plug-in before every frame, 0.22.6); hidden, as Xiu
starts, they are at full brightness. Natively the window tells the plug-in its monitor's refresh rate (0.22.8), which the
ball's quality judges late frames against; a browser cannot say its display's rate, so there the frames alone tell it.
The second, `mystify` (`scheme set mystify`), is Xiu's own take on the old "Mystify" screensaver's style (nothing of
Windows' copied: three closed polygons of four corners bouncing off the edges, each trailing six fading copies of
itself, their colours turning slowly through the hues, dim so the text stays easy to read), as Xiu drew it itself from
0.22.0 to 0.22.3, and nothing else. Each is made only while it is chosen: a switch drops the one before with its GPU
work. A scheme's motion is a function of the time and a fixed seed, the same at any frame rate, and a frame never moves
it on by more than 0.1 s, so it waits while nothing is drawn. While it runs every frame presented asks for the next,
paced to the display (vsync; in a browser requestAnimationFrame); minimised or covered, nothing is drawn. It is on
unless `liminal-xiu --no-animation` (or `?animation=off` in a browser) turns it off; the `mystify` command (the
animation's switch, older than the schemes) turns it on and off whichever scheme is drawn.

In the upper-left corner a circle drawn as macOS's red close button (12 px across at scale 1, its centre 14 px from the
left and 14 px from the top, so 8 px clear of the edge beside it and above it alike, 0.22.8) shows or hides the
terminal overlay, the shell's text layer: the banner, the
prompt, what commands printed and the cursor (0.22.4). Xiu starts with it hidden: the circle grey (#D0D0D0, rim
#B8B8B8) over the backdrop alone; shown, the circle is red (#FF5F57, rim #E0443E) and the shell's banner and prompt are
there as they were. Click
or tap it (an invisible square 30 px across centred on it, clamped to the corner and cut at 24 px where the
triangle's begins, takes the click), or press
Ctrl+Shift+` (the key left of 1, whatever the layout puts there; never while an input method has that key, so on a
Japanese keyboard, where it is 半角/全角, the circle); while the text is shown, `overlay off` hides it too. The pointer
turns to a hand over that target, and the text starts below it (35 px down at scale 1), so nothing is ever drawn under
the circle or where a click on it lands. The animation behind stays.
While the text is hidden nothing typed reaches the shell (keys, text, pastes, an input method's composition, the
wheel): natively the input method is off, and in a browser Xiu's textarea is read-only, so it holds no text and a
phone's on-screen keyboard closes. In a browser what was typed just before a click or a tap on the circle (keys wait
for the next frame there, a click comes at once) is given to the shell before the click's toggle, so nothing typed
before a hiding click is lost and nothing typed while hidden reaches the shell a click shows again. Shown again, the
shell is as it was: the line being typed and its cursor, the scroll, the history. A composition in progress when the
text is hidden is dropped natively (as Enter drops one); in a browser a click or a tap on the circle first takes the
focus from the textarea at the press, which types the composition into the line as a click anywhere else does, and the
line keeps it. Shown again by a tap, the textarea is focused anew within that tap, so a phone's keyboard can open
there (not tried on a phone). The state is the window's or the page's own and is not kept: the next start (or a
reload) starts hidden again.

The circle is the first of four symbols on its row (the user, 2026-12-06: "change the dots on the corner of the terminal
to symbols about the same size, same effect, same deal, first one (left to right) is circle, triangle, square then X",
coloured "RGBY"), each in the dots' 12 px box, their centres 20 px apart (14, 34, 54 and 74 across, 14 down: macOS's
spacing), each drawn as the circle is (a fill, a slightly darker rim, an anti-aliased edge), and each with its own 30 px
target, cut halfway to its neighbours (at 24, 44 and 64) so no two overlap. The other three are the window's controls
(the user, 2026-12-07: "i want to put the last three buttons in the terminal to mirror the windows functions minimize ;
maximize-resize ; close", then "circle remains the same"): an upward triangle as wide as the box, green (#28C840, rim
#1AAB29), minimises the window; a 10 px square, blue (#3D8BFF, rim #2A6FDB), maximises it, or restores it while it is
maximised; an X of two 4 px strokes from corner to corner of the box, yellow (#FEBC2E, rim #DEA123), closes it (as
`exit` and the OS's close request do: its place kept, a clean exit). Each is coloured while it can act and, since 0.23.3
(the user's picks of 2026-12-07), hollow and dim while it cannot: the triangle and the square as their outlines and the
X as two thin strokes, 1.5 px wide in #808080, so they never read as the grey circle, which still acts. A click does not
change a colour; the one under the mouse brightens (its fill and rim 35% of the way to white) where a press there would
act, never the circle and never a hollow one, and its target keeps its size; while the window is maximised the square is
a restore mark, a 7 px blue square in front and the outline of another 4 px up and to the right behind it, and one
square again once restored. The pointer is a hand over a symbol that acts and the arrow over a hollow one, and the
keyboard has no shortcut for the three. In a browser the square switches the page to full screen and back (the restore
mark while the page is full screen), and the triangle and the X are hollow and do nothing, as a page can neither
minimise nor close its window; so is the square where the page may not go full screen (`document.fullscreenEnabled`
false: an iframe not allowed it, a browser without full screen for a page). A finger lifted from the triangle, the
square or the X acts only as a tap: held there 500 ms or longer (a long press, which is a right click by the touch rule
of 2026-11-10, and a right click does nothing on a symbol) it does nothing; the circle is not timed. A pen comes
natively as a finger (winit sends Windows' pen input as touch, without its barrel button), so a pen pressed with its
barrel button still taps. The second press of a double click on the top strip that lands on the X's target (it meets the
strip at 89 px) is the strip's: it maximises or restores and never closes. Until 2026-12-07 the triangle showed or hid
Windows 11-style caption buttons Xiu drew in the top-right corner, and the square and the X only lit or greyed; the
buttons are gone and nothing is drawn in that corner. The window has no OS title bar or frame: it is moved by dragging
its top strip (32 px, outside the symbols' targets, which end at 89 px; a double click there maximises or restores it,
as Windows does: two presses close together on the screen) and resized from a 4 px border along its edges (12 px from a
corner, diagonally; none while maximised), with the OS's sizing cursors; it is never smaller than 240 x 100 px.

`--snapshot FILE.png` draws the shell off-screen, without a window, with the same renderer and painter, hidden as Xiu
starts unless `--overlay` shows its text first (as a click on the circle does), each `--type` then typed and Enter
pressed after it (nothing typed reaches a hidden shell; `--size WxH`, 960x540 unless said; `--scale S` for a monitor's
scale; the animation as it is `--time SECONDS` in, 2 unless said, the same picture every time, or none with
`--no-animation`; the triangle, the square and the X coloured as natively, or as in a browser with `--as-browser` (the
triangle and the X hollow; `--no-full-screen` the square too, as where a page may not go full screen); `--maximised`
draws the window maximised, or the page full screen (the square's restore mark), and `--hover circle|triangle|square|x`
the mouse over that symbol): how its drawing is checked on a computer whose screen cannot be looked at. A release build
on Windows is a GUI program, so `--version`, `--help` and a snapshot's line are printed through the console of the
terminal it was started from (cmd.exe and PowerShell do not wait for a GUI program: the prompt may come back before the
line; piped or redirected, they go there).

Snapshots and their benchmarks use only the GPU glyph cache by default. To measure cold and warm disk
preloads, set `XIU_SNAPSHOT_CACHE_DIR` to an absolute scratch directory. Xiu reads and checkpoints the
pack under `xiu/cache/glyphs` on Windows or `xiu/glyphs` on Unix within that directory.

Building from the checkout, for checks (Rust 1.89 or newer, the workspace's `rust-version`: cosmic-text 0.19 needs it):

```
cd xiu
cargo test --workspace             # no window and no process: geometry, the kept place, the shell, the text, the grid
cargo build --release              # target/release/liminal-xiu(.exe)
```

The window opens drawn with Vulkan, or OpenGL when no Vulkan adapter or surface works; the title names the renderer and
the adapter ("Liminal 修 · Vulkan · <adapter>"). With neither, a message box says so and it exits with code 2. The
first time it takes 2/3 of the work area of the monitor it opens on (the taskbar excluded), centred; after that it
reopens where it was left, maximised or not, while that place is still at least half on a connected monitor's work
area (resized if that monitor's scale changed since). It is on the screen only once its first frame is drawn, already
maximised if it was left so. The place is this OS account's, kept whole: on Windows the string value `place`
(`x,y,w,h,maximised,dpi`) in `HKCU\Software\Liminal\Xiu`, on Linux `$XDG_STATE_HOME/liminal-xiu/window.toml`
(`~/.local/state/...`). For checks:

- `LIMINAL_XIU_STATE=<folder>` keeps the place in `<folder>/window.toml` instead (on either OS);
- `LIMINAL_XIU_BACKEND=vulkan` or `gl` tries that renderer only (the window and a snapshot);
- `RUST_LOG=debug` logs every input event (keys, input method, pointer, wheel, resize, focus, close) to standard error.

### In a browser

The same app, compiled for `wasm32-unknown-unknown` and bound with wasm-bindgen, runs in a page the login app serves at
http://127.0.0.1:8795/xiu/ (public, as the sign-in is; where an app holds the login, at that app's `/login/xiu/`). It
draws with WebGPU, or WebGL when the browser gives no WebGPU adapter (`?backend=webgl` or `?backend=webgpu` tries one
only; `?log=debug` logs each frame to the browser's console; `?animation=off` starts without the animation). Its text
looks as the window's does (0.22.7): the login serves the grid font native Xiu picks, read from the host's own fonts
(`/xiu/grid-font`: that one file, the same preference list, nothing bundled), and the WASM draws it with the window's
own rasteriser (cosmic-text and swash), fetched by Rust through web-sys; what that font lacks (CJK, an emoji, a symbol
outside it, any grapheme it holds only part of) the browser draws with its own fonts on the same baseline, so those
can differ from the window's, and a character no font has is Xiu's hollow box. With no font of
the list on the host (404) the browser's fonts draw everything, from the same list. `whoami` says `browser`, and `exit` closes the
session (the page stays; reload it for a new one). Build it once, and after each change, as the user (nothing
system-wide):

```
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked     # the version xiu/Cargo.lock holds
python xiu/build_web.py                                       # writes src/liminal_login/static/xiu/
```

`build_web.py` (no npm or other JavaScript tooling) builds the release for wasm32, binds it, and writes
`liminal_xiu_bg.wasm` and `liminal_xiu.js`, wasm-bindgen's loader, beside the committed `index.html` (a full-window
canvas) and `xiu.css`; the two built files are not committed. The loader is the page's only JavaScript; the page has no
script of its own, so one call that starts Xiu is appended to it. The login serves the folder's files only, by their
exact names, with their own types (application/wasm for the app) and a strict Content-Security-Policy (scripts from the
login's origin only, never inline, and WebAssembly: `'wasm-unsafe-eval'`). These paths are the only ones that carry a
Content-Security-Policy; the login's other pages send none. Open http://127.0.0.1:8795/xiu/ once the login runs (its
files are read at each request: a new build needs no restart).

Typing in a browser goes through a textarea of Xiu's own beside the canvas, out of sight, which holds the keyboard's
focus (a click or a Tab on the canvas gives it the focus); Rust reads its events, so the page still has no script of
its own (0.22.1). Through it come a paste (Ctrl+V, Shift+Insert or the browser's menu), an input method's composition
(shown underlined at the cursor, then typed: CJK can be typed in a browser too) and text a browser inserts by other
means (an on-screen keyboard, dictation). A key that types a character is typed once: the browser inserts it and Xiu
reads it there; Enter, Backspace, Delete, the arrows, Home, End, PageUp and PageDown are taken as keys. Tab stays in
Xiu, as a terminal keeps it (it types nothing yet); to leave the page by keyboard use the browser's own keys (F6, or
Ctrl+L). A key an input method had (keyCode 229, as Safari sends the Enter that ends a composition) is the input
method's. A browser's replacement of text (an autocorrection) is not taken: Xiu keeps the textarea empty. Text that
gets into the textarea without a `beforeinput` Xiu could take (a script that sets its value and sends a plain `input`,
or an on-screen keyboard's insertText that cannot be cancelled) is read from it at `input` and typed once (0.22.3): what
Xiu took at a `beforeinput` or a paste is taken off what the textarea holds only at the `input` that follows it right
away, of the take's own type, and a `change` (a browser sends its own as the focus leaves) is nobody's input. Text a
script leaves there with only a `change` (or with no event) is typed before what comes next: a key no input method had,
an insertion or a paste Xiu takes, an `input`, the start of a composition, or a blur. Text held while an input method
may be composing is shown at the cursor and typed at the composition's end, at the next composition's start, at a blur
or before the next key; a composition left at a blur with no end is typed as a browser's own field keeps it. Never typed
from the textarea: a replacement (an autocorrection, whose word was typed already), and line ends and deletions (keys).
Known gaps, each shown by a native test of the state machine: while text is held, a paste or a cancelable insertText is
typed before the held text; a taken insertion whose text lands in the textarea anyway while text is held is typed twice;
an input method's text that comes with no `compositionstart` (after a blur let go of the composing flag) is typed only at
its `compositionend`, so a composition kept across a blur is typed twice and text a script left in front of it is lost.
This was checked in headless Edge driven over its process pipes, with no port open, on a stand-in page served from
memory (typed keys, insertText, a Japanese composition, a paste event, form fills, a change-only value before a blur, a
composition, an insertion, a paste and a key, blurs, a hidden page, paused timers); Safari, Firefox and a real OS input
method were not tried.

Pasting, in the window too (Ctrl+V or Shift+Insert, from the system's clipboard; the layout's own V on a Latin layout,
the V key where the layout has no Latin letters): each complete line of what is pasted is typed and entered, as if Enter
followed it, and a last line without a line end is left typed at the prompt; a tab becomes spaces to the next of every 8
columns. A paste takes at most 65,536 characters and the line at the prompt holds at most 4,096: what is past either is
not taken (whole graphemes only: never half of a flag or a joined emoji), and a line in the scrollback says so.

## The login app (src/)

The Liminal login app: the users, each with a store of key-vector pairs (API keys, account names,
passwords) that only this app opens, with a key derived from the user's password; its page at its
own port with the one user icon: sign in, sign out, who you are, your pairs and the fingerprints of
the keys that mask them. What every other Liminal program and plugin asks of it is the library's
`liminal_libs.apps.LoginClient` (the user, 2026-11-03: liminal-login is "the root authorization for
all plugins and software integration, it provides the plugins with all the key and account
infrastructure").

## Run

```
pip uninstall liminal-login            # once, in a venv that still holds the old name (0.21.0 renamed it)
pip install -e .
liminal-login                      # the page at http://127.0.0.1:8795/ (LIMINAL_LOGIN_PORT)
liminal-login serve --no-browser --port 8795
liminal-login serve --no-browser --until-quiet   # what an app that inherits it starts: ends when no page is in touch
liminal-login user add NAME        # a user from the command line (the password typed hidden)
liminal-login user list
liminal-login status
```

The way in, for now: type `secret` as the user and click the lambda (or press Enter): the secret user comes in
without a password on a local login, made the first time. Its keys are not protected by a password: keep nothing you
care about there. Sign in (a password) and Sign up are beside it. Nobody comes in without a password, and nobody
makes an account without a session or a mailed code, except at the login's own machine: by a request sent from the
machine itself (127.0.0.1) and not handed on by a front (0.20.0; the next paragraphs).

Sign-ins with a password are counted when they fail (0.20.0): after 10 wrong passwords for one name, or 30 from one
address, within 15 minutes, the next from there or for that name is answered at once (429, with Retry-After) until
the oldest of them is 15 minutes old. A try is counted before its key is derived and taken back unless it failed, so
the limits hold however many arrive together; four keys are derived at once from a front and four from the machine,
the others waiting their turn. The counts are kept in memory, and a restart forgets them. This machine's own are
counted too, apart from those of what a front hands on, so nobody who reaches a front keeps anyone at the machine out.
The secret user and `default`, who have no password to guess, never wait. A password change's current password is
counted the same way when it is wrong, for the user's name, with the failed sign-ins (0.20.3): past the limits the
change waits too, its keys derived behind the same gate. A sign-up's wrong codes are counted in the
same counts, by the address they came from and by the email the code was mailed to (30 and 10, the email as a name):
past either, a code typed is answered 429 before it is looked at, and no new code is sent for that email, or asked
from that address, until the wait is over. What the counts do not do:

- A name is counted as it was typed. An account's email, typed in its place, is counted apart from its name: 20 tries
  for an account that has one. A user of another login is counted once, however their domain is typed.
- There are 4096 counters at the most, the one touched longest ago dropped first: more names and addresses failing
  within 15 minutes than that make the oldest counts forgotten, and their limits start again.
- The address is the one a front was reached from. Behind some engines that is one address for everyone, and the 30
  are then everyone's together (the Docker steps below).

The users of other logins sign in as name@their.domain: their own login does the sign-in and everything they
ask after, over https (at https://their.domain, or the address `[remotes]` in liminal-login.cfg names:
`their.domain = https://login.their.domain:8443`). An address is taken from `[remotes]` alone: a host typed in a name
is a domain, and one typed with a scheme (name@http://...) is refused (0.20.0). Every login keeps its own users;
nothing of theirs is kept here but the session their login gave. A remote login is reached the way a page reaches it:
through a TLS front (Caddy, nginx) on its machine that passes requests on to its 127.0.0.1 port.

Such a front connects from 127.0.0.1 as a program on the login's machine does, so it marks every request it hands on:
`X-Liminal-Front: 1`, set over whatever a client sent (Caddy: `header_up X-Liminal-Front 1`; nginx:
`proxy_set_header X-Liminal-Front 1;`). Without the mark the login takes everyone who reaches the front for someone at
its machine, and a local login lets them in as its secret user, the admin. (A net under the mark, liminal-libs
1.98.0's: a request that carries X-Forwarded-For or X-Forwarded-Proto is not taken for the machine's either. It covers
a front that writes them unasked, as Caddy does, and no other.) Tie a login behind a front to its domain
(`scope = https://<its host>`): a domain's login has no user without a password.

The front must also say which address reached it and how, itself, over whatever a client sent: the last address of
X-Forwarded-For is what the sign-in counts go by, and when X-Forwarded-Proto says https the session cookie is Secure.
Caddy's `reverse_proxy` writes both by itself (docker/Caddyfile). nginx writes neither and hands a client's own on, so
its block needs all of these together (a block with a `proxy_set_header` of its own takes none from the levels above
it): `proxy_set_header Host 127.0.0.1:8795;`, `proxy_set_header Origin "";`, `proxy_set_header X-Liminal-Front 1;`,
`proxy_set_header X-Forwarded-For $remote_addr;` and `proxy_set_header X-Forwarded-Proto $scheme;`. With the mark
alone the counts go by an address the client writes, or by the front's own for everyone who writes none, and the
cookie is not Secure. (The nginx lines are as nginx documents them; they were not run here.)

A remote login in Docker (`docker/`, for the platform's Docker plugin to set up): the login app alone, built from this
checkout and liminal-libs', behind a Caddy https front that shares its network. It is the login of a domain, the host
its front answers at, and the front marks what it hands on: nobody comes in through it without a password, and nobody
makes an account through it without a session (0.20.0; until then the container's login was local, and anyone who
reached the front was its secret user). By hand, in that folder:

1. Say where it is deployed, in the environment or an `.env` file beside compose.yaml. `LIMINAL_REMOTE_HOST`: the
   https host the front answers at, which is the login's own domain (`localhost` unless said; the users are kept by
   domain, in the volume's `login/<host>/`, so say it before the first user is made). `LIMINAL_REMOTE_PORT`: the port
   (`8443`). `LIMINAL_REMOTE_BIND`: the address the port is published on, this machine alone (`127.0.0.1`) unless it
   names a wider one (`0.0.0.0` for every interface, or one address, a LAN's or a tailnet's).
2. `docker compose up -d --build`.
3. The first user: `docker compose exec login liminal-login user add NAME` (the password typed hidden, twice). The page
   makes no account there. The next users are made the same way, or by a user signed in (`POST /api/users`).
4. Another login reaches its users as name@<LIMINAL_REMOTE_HOST>: its `[remotes]` names
   `<LIMINAL_REMOTE_HOST> = https://<LIMINAL_REMOTE_HOST>:<LIMINAL_REMOTE_PORT>`, and LIMINAL_LOGIN_CA trusts the
   front's authority (`docker compose cp front:/data/caddy/pki/authorities/local/root.crt ./front-root.crt`).

The sign-in counts go by the address the front itself was reached from, and that is the browser's own only where the
engine hands it through: Docker Engine on Linux with the port published wider than 127.0.0.1. Published on 127.0.0.1
(the default), behind Docker Desktop or rootless Docker, from an engine inside WSL reached from Windows, or behind a
tunnel or a proxy on the host, it is one address for everyone. The 30 from one address are then 30 in all: thirty
wrong passwords from anyone who reaches the front make every sign-in with a password through it wait, the right
password too, up to 15 minutes at a time (the 10 for a name still go by the name). `docker compose restart` (both
services: the front shares the login's network) forgets the counts and signs everyone out. The recipe has not been run
in Docker yet: its files are tested as text and its front's requests against the app, and what each engine hands the
front is said here from how its port publishing is known to work, not from a run.

compose.yaml hands the host to the login as `LIMINAL_LOGIN_SCOPE` (`https://<LIMINAL_REMOTE_HOST>`), said over the
`scope` line of docker/liminal-login.cfg.

Sign-up by email is closed in the recipe, whatever mail record the host has (0.20.0): docker/liminal-login.cfg says
`signup = closed`, and compose.yaml says it too (`LIMINAL_LOGIN_SIGNUP: "closed"`) for a copy of that file from
before the line. The page's Sign up and every step of a sign-up (`/api/signup` and the three under it) then answer
with how it is opened, and accounts are made as in step 3. To open it:

5. Write `signup = open` under `[login]` in docker/liminal-login.cfg and start the login again (`docker compose
   restart`: the file is read when the login starts). The file's own line is over compose.yaml's word, which only
   closes. The host also needs an email server for the codes: the one its mail record (MX) names, or one named under
   the file's `[mail]`.

What opening it means: whoever reaches the front and reads the mail of an address at the host makes an account there,
and nobody at the machine is asked (`members = any` lets an address anywhere in). The code mailed is six digits, good
for fifteen minutes and five tries. Wrong codes are counted with the wrong passwords: ten for the email a code was
mailed to, or thirty from an address, in 15 minutes, and a new code gives none of them back. That slows the guessing
of a code and does not end it, and an account made with a guessed code is one whose maker never read the mailbox.
Where every client reaches the front from one address (above), thirty wrong codes also make every sign-in with a
password through it wait, as thirty wrong passwords do. Leave it closed unless accounts are meant to be made by
whoever holds a mailbox at the host.

Signing up is three steps: your email (a six-digit code goes to it, when a mail account is set, below),
the code, then your account name and password. The first visit offers it; later accounts come from
"Sign up" on the sign-in page; `user add` makes one from the command line without a code. A local login sends no
email: its accounts are made on the page without a code, by anyone at its own machine. A domain's login without an
email server, or with sign-up by email closed (`signup = closed`, below), makes none on the page, not even its first
(0.20.0): its first user is made at its machine with `liminal-login user add NAME`, the next the same way or by a user
signed in (`POST /api/users`).

On its own the login knows no other app: its users, their stores and its cookie (`liminal_login`) are its
own, and the page names it by its file's title. An app that inherits it (its superclass: charts, the
platform, the integrator) says so when it starts it, with `liminal_libs.apps.inherited_by`: `LIMINAL_LOGIN_FOR`
(its short name), `LIMINAL_LOGIN_FOR_TITLE` (how the page names it) and `LIMINAL_LOGIN_FOR_URL` (its address),
or `--for`, `--for-title` and `--for-url` by hand. That app's users then live apart, in
`store/data/login/<name>/` under the cookie `liminal_login_<name>`, and the pairs its plugins ask for are asked
of it (`GET <its address>/api/login/pairs`, which every app of the library's frame answers from its plugins):
the login reads no plugin itself. The users' files and the stores live in `store/data/login/` of the Liminal
workspace (`liminal_libs.layout.data_dir()`), or wherever `LIMINAL_LOGIN_DIR` says; never in this repository.

## How a user's keys are kept

- The password is never stored. Its salted hash (scrypt, a salt and parameters per user) is the
  user's *unlock key*; what the file keeps to check a password is a hash of that key.
- A random *vault key* per user, wrapped under the unlock key (AES-256-GCM), seals every pair's
  value, the pair's name bound in: a value cannot be read without the password, nor moved under
  another name. Changing the password re-wraps the vault key; the pairs stay.
- A pair is named by the plugin's variable: `massive-api-key` for `MASSIVE_API_KEY`, `claude-account` for
  `CLAUDE_ACCOUNT` (the page lists the pairs the plugins installed here ask for); its kind is `key`,
  `account`, `password` or `detail`.
- A session (sign-in) holds the keys in memory only, for the page (an HttpOnly cookie) and for the
  programs given its token (`X-Liminal-Session`); it ends at sign-out or after
  `LIMINAL_LOGIN_SESSION_MINUTES` (480) without a request.

## What a login is tied to: liminal-login.cfg

The user's words: "have like a setup.cfg for the login, and then like other web apps use that cfg file to
decide the domain/scope of the login"; "login apps tied to domains (with email server) or local
(file://project/folder)". The file's `[login] scope` is a URL:

- `file:///C:/Users/you/source/liminal`: a local login for that project folder. No email, no sign-up: the
  first user is made on the page or with `liminal-login user add NAME`, the next by a signed-in user. The
  users live in the folder's `store/data/login/` (or `.liminal/login/`).
- `https://your-domain.example`: the domain's users (`members = any` lets other addresses in). Codes go
  through the domain's own email server, the one its mail record (MX) names, unless `[mail]` names a server
  to send through; a domain with neither takes no sign-up, and its first user is made at its machine with
  `liminal-login user add NAME` (0.20.0: never on the page without a session). The users live under the data
  folder's `login/<domain>/`.

`signup = open` or `signup = closed`, under `[login]`, says whether a domain's login takes sign-ups by email at all
(0.20.0). Closed, it takes none, whatever email server it has, and the page's Sign up and every `/api/signup` route
say how it is opened. Open, it takes them once it has its email server, as above. A file with no such line does as
it always did, a domain's login taking sign-ups when it has an email server, unless `LIMINAL_LOGIN_SIGNUP` is set
where `liminal-login serve` runs (docker/compose.yaml sets it to `closed`): then it is closed until the file's own
line says `open`. The variable only closes, whatever it says; like `LIMINAL_LOGIN_SCOPE` it is the command's alone,
and a login made in code never reads it. A word in the file that is neither `open` nor `closed` closes too, and the
page says so. A local login has no sign-up by email whatever is said. `mail setup`, which writes the file back,
keeps the line; `init` writes none.

A domain's login has an account of its own, `admin = admin@<a host under the domain>` (`admin@liminal.your-domain.example`,
say; `admin@<domain>` unless said): the codes come from it, and its host must be valid in DNS (an address or
a mail record). With it the login checks its mail server: `liminal-login mail check --to you@... --to
someone@another-server` looks the host up, sends a message to the admin account itself and to each address
given (yours; one on another server), each with the server's own answer, and reads the admin mailbox (the
file's `[imap]` section, asked by `mail setup`) until its own message is there. The mail server, your own
container or a relay, carries everything beyond the local domain; the login only hands it the messages.

The mail server itself can be a container the file declares under `[server]` (`image = foxcpp/maddy:latest`,
say, with its `ports`, `volumes` such as `./mail:/data` under the login's data, `env_NAME = value` for its
environment, and a `context` when it runs on another machine's Docker, a VPS over SSH: `docker context
create vps --docker host=ssh://user@vps`). `liminal-login server up` makes or starts it, `down` stops it
with its data kept, `status`, `logs`, `pull`, `exec -- CMD` (a command inside it, `maddy creds create
admin@...`), `show` (the docker run line); `mail check` reports the container first. The framework's
driver is `liminal_libs.docker`, over the docker command alone.

`liminal-login init file:///... | https://domain [--title T] [--port P] [--admin A]` writes
the file (a local one into the folder itself, a domain's into the workspace); `liminal-login --cfg PATH`
or `LIMINAL_LOGIN_CFG` names it, else every app finds `liminal-login.cfg` in the workspace, in the working
folder or one above it, or in the data folder's `login/`. The charts front starts the login with the file
it finds, and the page says what the login is tied to. `LIMINAL_LOGIN_SCOPE` says the scope over the file's own
line to the `liminal-login` command alone (0.20.0; docker/compose.yaml sets it): `serve` and `user` then speak of
the same login, and so do `status`, `mail check`, `server` and the folder `mail dkim` keeps its key in; `mail setup`
writes the file's own scope back, and a login made in code, the one an app holds, never reads it.

## Sending the codes

Set it once from the command line: `liminal-login mail setup` asks for the account and keeps the settings as
your user environment variables and the password in Windows' Credential Manager (never a file, never the
registry in the clear; `liminal_libs.mail`, `liminal_libs.secrets`). `liminal-login mail test you@proton.me`
then sends one message and prints the server's answer. A login app already running uses the account at once.

**Through a mail account of yours**, so the receiving server sees a sender it knows and signs for:

- Proton (a custom domain means a paid plan, and every paid plan includes Proton Bridge): install the
  Bridge, sign in to it, and answer `bridge` at the host prompt (127.0.0.1, port 1025, STARTTLS with the
  Bridge's own certificate); the user and the password are the ones the Bridge window shows for your
  account. Proton for Business can use an SMTP token at smtp.protonmail.ch:587 instead.
- Gmail: `gmail` at the host prompt (smtp.gmail.com, 587, STARTTLS); your address and an app password
  (2-step verification on).

The variables, should you set them by hand:

| Variable | Gmail | Proton |
|---|---|---|
| `LIMINAL_SMTP_HOST` | `smtp.gmail.com` | `smtp.protonmail.ch` (Proton Business: an SMTP token), or `127.0.0.1` with Proton Bridge on this machine |
| `LIMINAL_SMTP_PORT` | `587` | `587`; the Bridge's `1025` |
| `LIMINAL_SMTP_SECURITY` | `starttls` | `starttls`; `none` for the Bridge on this machine |
| `LIMINAL_SMTP_USER` | your address | your address, or the Bridge's user |
| `LIMINAL_SMTP_PASSWORD` | an app password (2-step verification on) | the SMTP token, or the Bridge's password |
| `LIMINAL_SMTP_FROM` | `Liminal <you@gmail.com>` | `Liminal <you@proton.me>` |

**Direct, no account** (`direct` at the host prompt: `LIMINAL_SMTP_HOST=direct`, `LIMINAL_SMTP_FROM` your
address): each message goes straight to the mail exchangers of the address it is for, on port 25 with TLS,
the way one mail server hands a message to another; the machine announces itself as `LIMINAL_SMTP_HELO`,
else its full name, else `liminal.local`. A fallback, not the way: a message that claims your address but
comes from a home connection fails your provider's own checks (SPF, DKIM, DMARC: Proton quarantines such
a message for proton.me even after answering 250), so it lands in spam or nowhere. The app keeps the
server's answer, shows it on the page and waits for a code only once the answer was 250.

`liminal-login mail test you@proton.me` sends one message and prints the server's answer, and `liminal-login status`
says which account is set. A code is six digits, kept only as a salted hash; it is good for fifteen
minutes and five tries, and a new one can be asked for after a minute. Its five tries spent, a code is
compared no more, and the next goes out no sooner than a minute after the last of them (0.20.0: the
sign-up was dropped then, and begun again at once). Wrong codes are counted with the wrong passwords
(Run, above).

## Your own domain: the app as its mail server

The user's words: "it looks like i need a domain/email server for this to work". A domain whose mailboxes a
provider holds (Proton, Gmail) has its mail server already: that provider, which signs and vouches for the
domain; send through it (`liminal-login mail setup`, above). What follows is for a domain, or a subdomain,
that no provider holds: the domain is yours and the server can be this app. It signs what it sends for the
domain (DKIM, `liminal_libs.dkim`), and one DNS record at the domain lets any receiving server check the
signature, so a message from an address at the domain passes the domain's own policy (DMARC) wherever it
lands, home connection or not:

1. `liminal-login mail setup`: `direct` at the host prompt, and a From address at your domain.
2. `liminal-login mail dkim init`: a signing key, kept in the login folder (`dkim/<domain>.<selector>.pem`,
   in no repository); it prints the TXT record to add, `liminal._domainkey.<domain>`, where the domain's
   DNS records live (the registrar or DNS host, not the mailbox provider).
3. `liminal-login mail dkim check` once the record is published; `liminal-login mail test you@...` then
   shows the server's answer, and at the receiving end the message's own headers say `dkim=pass`.

Two more records help: the domain's SPF record may name this machine's address (`ip4:...`, which changes
with the connection), and `LIMINAL_SMTP_HELO` may be a name under your domain with an A record for this
machine (`host.your-domain.example`). Some receivers also want a reverse name for the sending address,
which only the connection's provider can set; a message to such a receiver goes through an account.

## The API

Only from this machine, only from the app's own pages or a program here (every write carries the
apps' header). `GET /api/status`, `POST /api/users` (without a session: a local login only, from its own machine),
`POST /api/sign-in` (429 with Retry-After once too many have failed), `POST /api/sign-in/secret` (a local login's
users without a password, from its own machine),
`POST /api/sign-out`,
`POST /api/signup`, `POST /api/signup/resend`, `POST /api/signup/verify`, `POST /api/signup/complete` (503 with how
it is opened while sign-up by email is closed; the first three 429 with Retry-After once too many codes have been
wrong),
`GET /api/me`, `PUT /api/me/password` (429 with Retry-After once too many passwords have been wrong, 0.20.3),
`GET /api/pairs`, `GET|PUT|DELETE /api/pairs/<name>`,
`GET /api/pairs/known` (the pairs an inheriting app's plugins ask for; none on its own), `GET /api/tray`,
`GET /api/app`, `GET /api/login-plugins`, `GET|POST /api/login-plugins/<name>/<tab>` (0.18.0). On a liminal-libs older
than the one the login needs (1.98.0) every one of them answers 503 and says so (0.20.0).

`GET /api/app/apis` is the login's own External and Internal API (0.20.1), the page's This app: what its own code
associates with (src/liminal_login/apis.py), its routes (routes.py, then the frame's), the apps it reaches and what its
code calls on its plugins. Like `GET /api/codebase`, it is answered to one of its own users signed in to a local login
alone: 401 signed out, 403 to a user of another login and on a domain's login. `GET /api/app/apis?plugin=NAME` is one of
its plugins' two views, as every app answers them, asked with a session as its plugins' list and pages are (401
signed out; any signed-in user, a user of another login too).

## Its plugins (0.18.0)

The login attaches the login plugins installed (liminal-libs 1.92.0's `LoginPlugin`; the first is
`plugin-xiu-datastore`). Each is a line in the page's list, its own tabs followed by External API and Internal API.
A plugin is shown only what the login hands it for the person asking: their name, whether they are its admin (the
secret user), their own keystore by pair names, kinds and dates (never a value, never another user's), and where the
login keeps its users. A change on a tab only the admin may change is refused to anyone else before the plugin is
asked. What a plugin keeps is kept in the login's own folder's users file (`settings`, `plugin:<name>`).

The login's plugins are named after Terminal XIU: `plugin-xiu-<name>`, in pcxmac-dev/plugin-xiu-<name> (the user,
2026-12-03: "please make sure all terminal plugins are renamed to xiu"). The Python ones are the package
`plugin_xiu_<name>` and a `LoginPlugin`, attached as above: plugin-xiu-datastore (it was plugin-login-datastore until
its 0.2.1). The Rust ones are not `LoginPlugin`s: plugin-xiu-html, the HTML renderer, runs as its own
Liminal Net node and hands Xiu a display list (D19); plugin-xiu-demos is compiled into Xiu (D20). A Python plugin's `<name>` above is its own name in Liminal (the datastore's is `datastore`), which
a rename of its distribution leaves as it was, so what the login keeps for it stays where it is. Its SYSTEM and KIND
are `login` until T26 renames the app's internal names.

The datastore's Global tab keeps where the login's users are as a preference (0.19.0, with the datastore 0.2.0, then
plugin-login-datastore): a kind of database and its location as a URL (`file:///...` for a SQLite file or folder; a
PostgreSQL, MariaDB, MongoDB or DuckDB location is refused, "not supported yet": the login's stores are SQLite only),
an instance of the platform's Databases section filling it in, and a local fallback folder (`app/.data` in the home
folder unless another is kept) used when the preferred location cannot be used at a start. Changed by the admin alone,
confirmed twice, refused for a location that holds anything but a login's users and whenever there are users on both
sides. The login reads its users and keystores from there from its next start; its own folder's file keeps its own
settings, so it can be pointed back. With no preferred location ever kept nothing changes: its users stay in its own
folder. Moving users is never done, by the page or at a start. A start in the fallback folder, or on its own folder
because a place could not be opened, is said in the log, the status (`place.fallback`, `place.note`; the status never
names a location) and on the Global tab.

Inherited today by the charts app (liminal-charts): its front serves this page under `/login/`, draws the
user icon at the foot of its rail and, when nothing answers at `LIMINAL_LOGIN_URL` (8795), starts this app
for itself as its superclass. Built on liminal-libs 1.43.0 (the apps' frame, outgoing mail, the bindings,
`inherited_by` and `pairs_wanted`). Tests: `pytest -q`.
