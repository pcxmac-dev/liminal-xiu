# Changelog

## 0.23.6 (2026-12-12)

D2 run 2, R9b and the D61 guards (Codex; merged and checked by Claude: 1,074 workspace tests on the RTX 5090, CI green).

- **D61 guards** (T125a; the user: a hosted client's terminal reaches only what that client may reach, never the
  service account or the host). `LIMINAL_DEPLOYMENT=desktop|hosted`, fail-closed for any other value. The native
  executable is the starting account's own terminal (root's when started as root); hosted applies only to processes
  serving other clients, and a hosted pty host refuses to run as root. Children get an allowlisted environment, never
  the parent's minus a denylist. Session URLs name grants, never targets (`shell://`, `wsl://`, `ssh://`, `file://`,
  `https://` resolved per mode; hosted refuses `wsl://`, keeps `file://` beneath the session root, `ssh://` only to
  granted hosts). The command server refuses `Act` commands in hosted mode until a Liminal user is bound to the tab.
  OSC 8, 52 and 7 go to the viewer, never `xdg-open`/`ShellExecute` on the server. OSC 20463 key capture needs a
  drawn approval (cx2-xiu-term-pty-01). The pty host's hello carries a signed spawn token and a confined cwd.
- **R9b**: the console turns in 3D: Ctrl+drag turns, Ctrl+wheel pushes back, `scene reset` and Ctrl+Shift+0 return
  to flat; re-raster at on-screen size with mips and anisotropy; a program with mouse reporting on owns the gestures.
- **D2 run 2**: pages draw dashed, dotted, double, groove, ridge, inset and outset borders; rotated glyphs; variable
  font weights; tiled readback for tall pages; preloaded page strikes. `every-item` golden blessed on WSL lavapipe.

## 0.23.5 (2026-12-12) · 0.24.0-preview

The 1.0 plan's preview (PLAN-1.0, R1-R5): your shell in a Xiu tab, drawn by the new cell renderer, plus R6's commands,
X10G's grapheme cells, T121's drawer fixes and R9a's scene model. Built by Codex (R5, R6, X10G, T121, R9a), merged
and checked by Claude: 1003 workspace tests on Windows (RTX 5090), CI green on every leg.

- R5: the renderer prepares a frame before it takes the surface (lock split); paste and close questions in trusted
  window chrome, naming each affected tab; a session that ends says so; scrollback with the wheel and a thin
  scrollbar; IME preedit in the cell; hollow cursor when unfocused; bell flash; Menu → Help.
- R6: every built-in is a registered command (`help`, `help <command>`, `title`, `clear`, `echo`, `exit`, `whoami`,
  the keyboard pages); Menu → Help shows the same lines as typed `help`; a command server for this window only:
  an owner-only named pipe on Windows and a 0700 socket with SO_PEERCRED on Linux, account, integrity and session
  checked per call. Claude: a PIPE_NOWAIT read that returns 0 bytes on a live pipe is "try again", not end of file
  (a same-account client was refused in about half of the runs).
- X10G: DEC mode 2027 grapheme clustering; the line shell draws a joined emoji as one two-column cell; program tabs
  start with 2027 reset and can turn it on. Plain ASCII throughput 268 → 301 MB/s (median of six).
- T121: fractional clip coverage, oversized border miters clamped, glyph strikes refused before rasterizing past
  their limit; the two RTX goldens pass by allowing only exact 127↔128 half-grey ties on those two.
- R9a: the 3D scene's model (camera, controls, ray → cell, panel uniforms, WGSL, DESIGN-scene.md); R9b wires it in.

## 0.23.4 (2026-12-10)

Grok Bot's G1 and G2 (high, audits/2026-12-06 core-a-01, core-a-02): the login is this OS account's alone.

- G1: a sign-in without a password (the secret user, `default`, the other passwordless users) and every other "only
  someone at this machine" step now also need the request's program to run as this OS account (liminal-libs 1.119.0
  `web.this_account`: the socket table's owner of the connection's other end). Another account's program on
  127.0.0.1 gets 403. The libs floor is now 1.119.0.
- G2: the passwords the login keeps for its passwordless users are sealed (AES-GCM) with this account's key, kept
  owner-only in `~/.liminal/seal/key` (LIMINAL_SEAL_DIR), apart from users.db; a copy of users.db alone opens no
  vault. Passwords an older login kept in the clear are sealed the first time 0.23.4 opens the file.
- G2: users.db, each vault and their folders are this account's alone: 0600/0700 off Windows (fixed on older
  installs too); a new folder on Windows gets the private list. The same covers a place plugin-xiu-datastore gives.

## 0.23.3 (2026-12-08)

The user's picks of 2026-12-07 for the symbols as the window's controls (answers.md beside the 0.23.2+controls logs):
picks 2 to 4 built, 5 and 6 kept and tested. Built and tested in its own worktree (branch `xiu-symbol-picks`); logs
and the corner's snapshots before and after in Desktop/planning/logs/2026-12-08/xiu-symbol-picks/.

- **Pick 2, a symbol that cannot act is hollow and dim** (`controls::Look::Dead`): the triangle and the square drawn as
  their outlines, the X as two thin strokes, 1.5 px wide in #808080 (`toggle::{DEAD_LINE, OUTLINE_PX, outline}`), where
  they were filled in the circle's grey. The circle's grey (the text hidden; it still acts) stays a filled disc, so
  grey no longer means two things.
- **Pick 3, a hover cue**: the triangle, the square or the X under the mouse is drawn brighter (`Look::Hover`, fill and
  rim 35% of the way to white, `toggle::{HOVER_LIFT, brighten}`) where a press there would act: one that can act, with
  the main button not held, or held from a press that began on that symbol (`Pointer::hover`, `Chrome::hover`); never
  the circle, a hollow one, the strip or a finger. The targets keep their size (the near misses now light the symbol
  they would press). Each change draws a frame.
- **Pick 4, the square shows restore**: while the window is maximised (in a browser: full screen) the square is a
  restore mark, a 7 px square in front and the outline of another 4 px up and to the right behind it
  (`toggle::restore_squares`, `Chrome::restore`); one square again once restored. Natively the window's maximised
  state already reached the pointer at each resize; the page follows `fullscreenchange` again
  (`web_input::follow_full_screen`, removed at the controls' review m4 when nothing depended on it) and reads full
  screen each frame.
- **Picks 5 and 6, kept**: the circle is drawn and acts as before (byte-identical in the snapshots); the pointer is the
  hand only where a press acts and the arrow over a hollow symbol, now tested over every host, full-screen rule,
  maximised state and scale.
- **Snapshot**: `--maximised` (the window maximised, or the page full screen with `--as-browser`) and
  `--hover circle|triangle|square|x` (the mouse over a symbol, through the window's own pointer; `cross`, the X's own
  name, is taken too); `--help` says the symbols are hollow where they cannot act, the square's restore mark and the
  hover.
- **The review's fixes** (review.md beside the logs): a press held from the shell's text or the strip and carried over
  the triangle, the square or the X lights nothing, since its release there does nothing (m1: the pointer keeps
  whether the main button is held, its `down`); in a browser the mouse's place is forgotten when the canvas may
  have moved under a still mouse, the page in or out of full screen or the canvas resized (the browser's own F11 too),
  so the restore mark is not left lit where the mouse no longer is (m3: `Pointer::forget_place`); the real window's
  and the page's hover path (frames drawn with the pointer's chrome, a changed chrome asking for a frame) and the
  page's forgetting are pinned by their source (m2).
- **Tests**: the looks per host and rule (dead never the circle's grey), the hover (where it lights, a held press, the
  mouse leaving, a finger, the near-miss corners), the restore mark (each change redrawn; drawn in the box, clear
  inside the back square), the cursor against the look, the painter's hollow, brighter and restore shapes on the CPU,
  the snapshot flags, and the page's full-screen following pinned by its source. Each was seen failing with its part
  undone (build-report.md lists them).

## The symbols as the window's controls (2026-12-07, landed as 0.23.2+controls)

The user, 2026-12-07: "i want to put the last three buttons in the terminal to mirror the windows functions minimize ;
maximize-resize ; close", then "circle remains the same". Built and tested in its own worktree (branch
`xiu-symbol-controls`); logs and the corner's snapshots before and after in
Desktop/planning/logs/2026-12-07/xiu-symbol-controls/.

- **The circle** (red): unchanged, it shows or hides the shell's text.
- **The triangle** (green) minimises the window; **the square** (blue) maximises it, or restores it while it is
  maximised (`Action::MaximiseRestore`, as the double click on the top strip); **the X** (yellow) closes it through
  Xiu's own clean exit, as the old close button and the OS's close request do. In a browser the square switches full
  screen on and off, and the triangle and the X are drawn grey and do nothing; the square is grey too where the page
  may not go full screen (`Layout::maximise`, as before).
- **Colour is ability**: each of the three is coloured whenever it can act where Xiu runs and grey when it cannot
  (`Layout::usable`, `Chrome::lit`); a click no longer toggles a colour. The square looks the same maximised or not
  (the symbols are filled shapes; a restore glyph's two overlapping outlines are not one). The pointer is the hand over
  a symbol that acts, the arrow over a grey one.
- **Removed**: Windows 11-style caption buttons in the top-right corner (their layout, glyphs, looks and drawing:
  `controls::{Button, Bounds, Shape, Glyph, Look}`, `xiu_render::caption`), the controls' show/hide state
  (`controls::SHOWN_AT_START`, the triangle's toggle) and the square's and the X's lit state
  (`SYMBOL_LIT_AT_START`, `Action::{ToggleControls, ToggleSquare, ToggleCross}`); `Zone::Target(Target)` is
  `Zone::Symbol(Symbol)`, and `GREEN_CENTRE_X_PX` is `TRIANGLE_CENTRE_X_PX`. Their corner is the top strip's
  natively and the text's in a browser. The window stays frameless; the strip's drag, its double click and the
  border's resize are as they were, and the smallest window stays 240 x 100 px.
- **Snapshot**: `--as-browser` draws the triangle and the X grey, and `--no-full-screen` (with it) the square too;
  `--controls`, `--hover`, `--press`, `--maximised`, `--square` and `--cross` are gone. `--help` says what each
  symbol does.
- **Review fixes** (review.md and fix.md beside the logs): a finger held 500 ms or longer (`controls::HOLD_MS`,
  touch.js's long press, which is a right click) on the triangle, the square or the X does nothing when it lifts, so
  a long press can no longer close or minimise the window (the circle is not timed; a pen's barrel button still taps
  natively); the second press of a strip's double click that lands on the X's target maximises or restores instead of
  arming the X; the page no longer follows `fullscreenchange` or feeds full screen to the pointer (nothing drawn or
  hit depends on it since the restore glyph went); the painter's symbols are made in one place
  (`toggle::symbols`) and their colours tested there; `--help` says the square is grey where a page may not go full
  screen, and that a long press does nothing.
- **Verify V1**: a strip double click whose second press lands on the circle toggles the text, never maximises.
- **Tests**: what a click and a tap on each symbol do natively and in a browser (with and without full screen), the
  colours following what each can do and never a click, the cursor per symbol and host, the old buttons' corner now
  the strip's, the zones and the smallest window; the window's and the page's arms pinned by their source; the
  snapshot flags. Each new test was seen failing with its part undone (build-report.md lists them).

## 0.23.2 (2026-12-07)

Xiu as a real terminal, step 2: the ptys, the stream and the pty host (O7·T10, design §19 step 2), and the 0.23.1
verify's follow-ups. Nothing changes in the window or the page yet: a tab runs a shell at 0.23.5. Check C2 (the Unix
pty and the pty host in WSL Ubuntu, starting real shells) is asked, not run: its plan is in the planning logs
(`2026-12-07/T10-0.23.2/c2-plan.md`), its cases in `xiu-pty-host/tests/c2_stream.rs` (ignored, and refused without
`XIU_C2=asked`).

- **The review's fix round** (2026-12-07; the review's blocker, four majors and the minors, each with a test that
  fails with its change undone; the questions' recommended answers taken):
  - **The input credit** (B1, question 1 (a), on the wire before step W installs the host): a new host type,
    `input taken` (0x10, past objects' 0x09 to 0x0F), says how many input bytes the host handed to the pty or dropped;
    the client keeps at most 256 KiB unconfirmed (`xiu_stream::InputWindow`), so a paste waits in the window, where
    rule 3 shows it and rule 5 drops its rest; the host refuses a client past its credit. The host's loop no longer
    parks while input waits: a close, an ack, a resize, `busy?` and the stream's end are always heard.
  - **The host's own Ctrl+C** (M1): "interrupt then close", SIGTERM and the console's close drop the input not yet
    written (the host's and the pty queue's), finish a bracketed paste they cut, and send 0x03 next, never behind the
    input and never lost to a full queue.
  - **A job that outlives Ctrl+C** (M2, question 2 (a)): at 10 s the host says it unasked (`busy`) and waits; the
    window asks again: close now, or cancel (a third close mode, 2), which leaves the job running; "interrupt then
    close" again gives it more time. A shutdown still never asks.
  - **Erases to another background** (M3, question 3 (a)): see the screen-wide bullet below; RIS resets only the rows
    that changed.
  - **What still runs** (M4, m7): a process whose name is not UTF-8 (a 15-byte cut inside a character, or `prctl`) is
    listed, its name read lossily; only a process that is gone drops out, any other error makes the list unknown;
    a foreground job the session's list misses is added.
  - **Minors:** the lock's windows-sys picks restored (m4); no message passes the frame's 1 MiB limit (input and
    output as 64 KiB frames, texts capped at 4 KiB, lists at 200 with `busy` ending "and N more"; m5); a hello's
    version and profile are 1 to 64 printable characters (m6); the console's close waits 3 s after Ctrl+C and 1 s for
    the exit status (m9); a pty read takes at most the window's room (m11); a refused reader repeats its first reason
    (m17); the hello's deadline is taken before the host's hello, and a stop before the client's hello starts nothing
    (m2, m3); a close reads what still runs every 200 ms (m14); a missing start folder is named (m8); a descriptor
    limit sysconf cannot tell scans to the cap (m12); C2's close case checks Ctrl+C ended the job (m16); the bench's
    rows carry no raw ESC (m18).
  - **The verify's round** (2026-12-07, verify r1): the log test no longer races the new `input taken` (it waits
    until the host said it, then takes the first message shown, not the first said); and five parts of the fixes
    gain a test that fails with the part undone: input dropped during a close is counted as taken (then Cancel); a
    paste marker cut by a part's edge is finished before 0x03; the unasked `busy` is said once a close; a region's
    LF, SU, SD, IL and DL carry each stale row's wanted blank (and the seeded stream test now scrolls regions); a
    process whose `stat` is garbage or unreadable makes the whole list unknown.
  - **The verify's second round** (2026-12-07, verify r2): the reader's credit learning what the loop took gains its
    test (a client that sends four credits' worth within its window, taking back each `input taken`, is never
    refused; with that line undone the host refused it past 256 KiB in all); ED 2 keeps no row whose only mark is
    the pad a wide character left when it wrapped (as 0.23.1; design §5.6), with its test; comments: the work
    budget's (ED spends none of it) and xiu-pty's rustix features (`fs` too).
- **xiu-pty's Unix half** (Linux, WSL Ubuntu included; §4.2), on rustix 1.1 and libc:
  - the pty: `posix_openpt` with `O_NOCTTY | O_CLOEXEC`, the follower the same, `IUTF8` on, the start size with its
    pixels (`TIOCSWINSZ`), clamped to 1,000 × 500 as on Windows;
  - the child through std's `Command`: the shell's path and argv[0], the follower as its standard handles, the
    environment, the start folder, and between fork and exec `setsid`, `TIOCSCTTY` on fd 0, SIGHUP, SIGINT, SIGQUIT,
    SIGTERM, SIGCHLD and SIGALRM back to their defaults, and every descriptor above 2 marked close-on-exec, never
    closed (`close_range` with `CLOSE_RANGE_CLOEXEC`, else `fcntl` up to the limit). The steps run over a small
    system interface, so their order and the fallback are tested with a stand-in; a missing shell is "not found";
  - rule 1 (§3.2): the reader and the writer wait in `poll` beside an `eventfd`; the close signals it, the reader
    closes the leader itself, and a writer stuck on a full pty is released; EIO is the hang-up;
  - the wait reaps only after a `WNOWAIT` wait, so the forced end (only ever at your order) never signals a pid that
    is another process's; signals said by name ("ended by signal 15, TERM");
  - rule 6's gate (output or 10 s before `ClosePseudoConsole`) only where the pty asks for it: ConPTY.
- **The shell on Linux** (§10.1): the passwd entry's shell, then `$SHELL`, then `/bin/sh`, each absolute and
  executable; a login shell (`-bash`) outside a desktop session, a plain one inside; the passwd home as the start
  folder. **The child's environment on Linux** (§4.3): Xiu's own without other terminals' marks or an outer Xiu's
  address, Xiu's values, `LANG=C.UTF-8` only when no locale is named; bytes kept exact.
- **What still runs** on Linux: the shell's session from `/proc/*/stat` (names only, read lossily) and the pty's
  foreground group.
- **A session's life** (§4.6) and **a tab's close** (§14), as states and questions on the caller's clock: Ended
  needs both the child's end and the output's; ConPTY's left-behind programs named and asked about; an idle tab
  closes at once, a busy or opaque one asks (Interrupt and close by default, Close now, Cancel); End forcibly only in
  a second question after Close now did not work; a shutdown never asks; OSC 133 changes only the words.
- **xiu-stream** (new; no dependency; native and wasm32, CI's wasm32 steps build and lint it): §4.4's frames (a u32
  length, big-endian, at most 1 MiB; a type byte; the payload) and messages both ways; output in frames of 64 KiB;
  the host's 2 MiB window and the client's acks; the client's 256 KiB input credit and the host's `input taken`;
  no frame past the limit; the protocol's check and the deadlines (5 s for the client's hello,
  30 s for the host's). Objects' reservations (their design §15, 2.1 to 2.3): a capability list in both hellos, empty
  in 0.23, unknown names ignored; 0x09 to 0x0F and 0x88 to 0x8F reserved, pinned, and refused in words unless both
  hellos agreed them; only output moves the window.
- **The pty host's stream mode** (`liminal-xiu-pty` with no argument): its hello at once; the client's within 5 s; the
  profile resolved by the host from its own list (Linux: `login`; Windows: the ConPTY profiles by full path); `started`
  with the clamped size, or `ended` with the reason and nothing started; output carried exactly as read behind the 2 MiB
  window; input within its credit, sizes, busy and three closes (interrupt then close, close now, cancel; a job still
  running 10 s after Ctrl+C is said unasked); on the end of its input the hang-up, 5 s for the exit status, `ended`,
  exit; SIGTERM or the console's shutdown interrupts then closes (the console's after 3 s). Its records go out as `log`
  frames, nothing on standard error. A trace-level test sends marker strings as typed text, a title, OSC 9, OSC 1337 and
  a DCS and finds none in any record (§15).
- **The 0.23.1 verify's follow-ups:**
  - **Screen-wide sequences cost the cells written** (its question 1 (a)): the grid keeps, beside each row, how far it
    may have been written since it was last erased whole and the cell it was erased with. ED 0, 1 and 2, EL, ECH, SU,
    SD, IL and DL then cost the cells written; a whole row erased to another blank than its own (the background changed
    between erases) waits for the row's next write or the end of the read, so a burst of them costs one write a row a
    read (the review's M3; nothing outside a read ever sees such a row); a region's rows move once per sequence;
    DECALN's fill and the rows of SU, SD, IL and DL share REP's work budget, each charged what it really costs (the
    cells written in a row it lets go, all the cells a coloured row keeps in the scrollback; each cut counted,
    `work_clamped`); ED is never cut. A row erased with the pen's background and not written since holds no output, so
    ED 2 lets it go rather than keeping it. 1 MiB at 240 × 67 in 64 KiB reads (`cargo bench -p xiu-term -- screen`),
    before and after (the final A/B, two rounds): DECALN 2,140 and 9 ms, ED 0 from home 1,580 and 56, ED 2 4,281 and 82,
    DECALN with ED 2 4,249 and 75, SU 1,224 and 35, DECALN with SU 2,499 and 19, SD 1,911 and 9, IL from home 1,385 and
    10; ED 2 with a background colour 42 ms. The review's rows with the background changing between erases, at the
    review and after its fix (one run each, back to back, the PC at about 80 % load): ED 2 1,842 and 51, ED 0 3,114 and
    47, ED 1 1,800 and 32, ED 2 truecolor 2,546 and 28, 1049 341 and 35, SU 282 and 41; RIS 404 and 47, RIS after a
    character 64, 1049 with a character and RIS 81. Every screen-wide row is under its 100 ms target. Tests pin each
    cost with the grid's own counters (test builds only), and every generated stream now checks each row's mark. The
    mark lives in the row's padding (a row stays 48 bytes) and printing raises it without a branch, so text pays little
    for it: in the A/B against 0.23.1, plain ASCII lines went from about 187 to 211 MB/s (the scroll erases only what
    was written) and printing alone (CR only) from about 360 to 330 MB/s (the mark's cost). The review's fix adds one
    condition to printing's own path (no row waiting to be written); plain ASCII lines against the review's commit,
    alternated: 203 and 199, 195 and 203 MB/s, within the PC's noise. The verify's own A/B against the review's
    commit: plain ASCII lines 204 and 203 against 210 and 211 MB/s, CR only 263 and 314 against 326 and 331, CJK
    text 91 and 92 against 98 and 99.
  - The Q8 test covers all of U+3248 to U+324F; the m3 test's comment counts 12 bytes (193 cells); `width.rs` names
    U+2D7F and U+1171E as marks; the bench's REP lines are aligned; the 0.23.1 section's ASCII range and M3 bullet
    below are corrected.
- **Licences** (D21): no crate new to the lock (318 entries: xiu-stream is ours); rustix 1.1.6 and libc 0.2.191,
  already locked, are now named by xiu-pty and xiu-pty-host directly (LICENSE.md).

## 0.23.1 (2026-12-07)

Xiu as a real terminal, step 1: the emulator (O7·T10, design §19 step 1; C1 and its addendum's findings). Nothing
changes in the window or the page yet: the emulator's screen is laid out natively and in the page at 0.23.4, and a
tab runs a shell in it at 0.23.5. Built 2026-12-05, reviewed and verified; the fix round of 2026-12-07 (below) answers
the verify and rebases the step onto the C1 addendum and the corner's symbols.

- **The fix round** (2026-12-07; the verify's DO NOT LAND of 2026-12-05 and your answers to its questions):
  - **Rebased** onto main (the C1 addendum, the CI review's font test fix, the corner's symbols): the CHANGELOG the
    one conflict, the sections below in landing order; the code's patch-id unchanged (`fd7f76aa`).
  - **Seven tests the verify wrote, moved in** (its Blocking 2): M2's paid scan, M5's rows a scroll brings in, M8's
    bytes given back by `take_events`, m3's 1049 saved cursor, objects' 1.3 on leaving 47, and 1.4's no-join on the
    screen and in the scrollback; each fails with its part undone.
  - **REP's budget carried across reads** (question 3 (a)): what a read leaves is carried to the next, at most one
    screen of it, and a new tab starts with one screen, so a program that puts one `x CSI 65535 b` into each read
    earns 16 cells a byte as one large read does (2.9 s a MiB before, 38 ms now; 12 ms from home).
  - **vt100 as a second emulator in tests** (question 4 (a), design §16.1): vt100 0.18.1 (MIT), a dev-dependency
    only, never shipped. `tests/vt100_differential.rs` feeds both 300 generated streams of 120 operations (text and
    wide characters, the controls, cursor moves, erases, insertions and deletions, scrolls and regions, DECSC and
    DECRC, 1049, SGR), comparing every row and the cursor after each one, then again in random reads; where vt100
    differs from xterm on purpose the generator steers clear and says why. `XIU_VT100_SEEDS` asks for more (5,000
    passed).
  - **glibc's own width cases on Linux tabs** (question 8 (a), review m5), measured against glibc 2.39's `wcwidth`
    for every code point: U+00AD 1, U+3164 2, U+FFA0 1, the prepended concatenation marks U+0605, U+070F, U+0890,
    U+0891 and U+08E2 1, and U+3248 to U+324F 2. The other 215 differences (Unicode 16's new wide symbols, marks that
    join a grapheme, some format controls) stay `unicode-width`'s, listed in `width.rs` for C3. Inbox ConPTY tabs
    keep conhost's count.
  - **The designs** (question 7 (a)): B1's clause in the shrink rule (design-4.5's inbox rule and design §5.8), and
    the C1 addendum's proposed edits to design-4.5 and the objects design.
  - **Plain ASCII stays short of §17's 200 MB/s** (question 2 (b)): landed at about 189 (the 0.23.1 verify's
    A/B, 187.9 to 191.3; 182.4 to 187.6 in this round's runs, on a loaded machine); the bench runs again with review
    m10's counting allocator before any arena.

- **xiu-term** (new; no I/O and no threads; native and wasm32-unknown-unknown): a tab's emulator, bytes in, a screen
  out (design §5).
  - **The parser**: `vte` 0.15 (default features only), with Xiu's own **OSC reader** in front of it (§5.1): it finds
    `ESC ]` across reads, gives vte a CAN in its place, and collects the string itself to BEL, ST or `ESC \`, cut by
    CAN or SUB as vte would; 1 MiB for OSC 52 and 4 KiB for every other string, the rest dropped until its end and
    counted. Its cost on text with no OSC is within the bench's noise.
  - **Found in vte 0.15.0**: a character split across two `advance` calls takes the character after it with it when
    another incomplete one follows within three bytes (`advance_partial_utf8` returns the bytes it parsed, not the
    first character's). The reader holds an incomplete UTF-8 tail back to the next read, so vte never sees a split
    character; a differential test (vte alone on the whole stream, against the reader on every split) holds it.
  - **The screen** (§5.2 to §5.9): a ring of rows of 16-byte cells (clusters of at most 16 code points, wide cells
    and their spacers, links and underline colours interned), the alternate screens, top and bottom margins
    (DECSTBM), origin mode, the pending wrap, tabs, REP clamped to the cells left plus one screen, insert and delete,
    ED 2 keeping the screen in the scrollback and ED 3 emptying it, DEC special graphics, DECSC/DECRC, DECSTR item by
    item and RIS. Widths as the program counts them (`unicode-width`, the profile's ambiguous-wide setting) or, in an
    inbox ConPTY tab, as conhost does (C1).
  - **The scrollback** (§8.1): compact rows (their text and style runs), 10,000 rows and 32 MiB a tab, 256 MiB for
    all tabs together taken from the largest; a scrolled row's blank tail found eight cells at a time.
  - **Reflow** (§5.8): logical lines rewrapped narrower and wider with the cursor kept in its line and its pending
    wrap kept. In an inbox ConPTY tab rows are never pulled back from the scrollback, the screen's top row always
    begins a line (C1's ps-resize-inbox lost line 26's head when a line was joined across the scrollback, then
    repainted by conhost), and a shorter screen loses blank rows below the cursor before pushing rows up (the
    addendum's M5).
  - **The replies** (§5.12), byte for byte: DA1 `CSI ? 62 ; 22 c`, DA2, XTVERSION, DSR, CPR, DECXCPR, DECRQM for every
    mode, DECRQSS (`m`, `r`, ` q`), XTGETTCAP (`TN`, `Co`, `colors`, `RGB`), XTWINOPS 14, 16, 18, 22 and 23; colour
    queries for OSC 4, 10, 11 and 12. Nothing a program sent is ever in a reply; the queue is capped at 64 KiB and
    counted past it. OSC 52 reads are refused and counted; titles (OSC 0 and 2, a stack of 10) are cleaned of
    controls, bidirectional and invisible marks; OSC 7, 8 and 133 kept; 9, 777 and 1337 ignored; anything else kept
    by its shape only.
  - **The encoders** (§6): keys (xterm's tables, the modifiers, DECCKM, DECKPAM; the keypad follows NumLock whatever
    DECKPAM says), the mouse (9, 1000, 1002 and 1003, in the default or the SGR encoding) and the wheel as
    arrow keys in the alternate screen, paste (C0 and C1 controls but tab, LF and CR taken out; bracketed under
    2004, LF to CR otherwise; over 1 MiB refused; a line break asks first without 2004, or in text a program put on
    the clipboard lately), focus.
  - **Selection, copy and find** (§8): by character, word and line, across the scrollback and the screen, kept while
    rows scroll; copy joins wrapped rows; find returns every match and the next one.
  - **Links** (§8.6): what opening an OSC 8 address does, without I/O: `http` and `https` open, a `file:` link
    reveals its folder and never runs the file, every other scheme is refused with the reason.
- **The review's fixes** (the review of the first commit, 5337e8e: 1 blocker, 8 major, 16 minor, 12 nits; each fix
  with a test that fails when it is undone):
  - **B1**: a shorter window with the cursor above rows that must go panicked (debug) or indexed out of bounds on the
    next byte (release). Rows now go into the scrollback only down to the cursor's row, never that row itself; what is
    still over lies below the cursor and is let go (its extras released once), as Alacritty does; the primary cursor
    is clamped after every resize as a guard.
  - **M1**: ICH, DCH and insert mode blanked a wide character they only moved; now only a pair the edit splits goes.
  - **M2**: with the cluster or link table full of live entries, every mark or OSC 8 scanned both screens (10 s a
    MiB of marks). A scan now runs at once only when the last one freed an eighth of its table; otherwise it waits
    for 8 KiB of input, and the entry is dropped and counted (`cluster_scans`, `link_scans`): 15 ms a MiB.
  - **M3** (question 2, the review's option (c)): REP keeps §5.2's clamp and has a work budget, 16 cells for each byte
    read, counted when it clamps: 1 MiB of `CSI 65535 b` 3.1 s before, 31 ms now. (The review's fix renewed one
    screen at every read; since the fix round above at most one screen is carried between reads.)
  - **M4**: a scrollback row counts its links' addresses and ids (17.9 MB were held under a 256 KiB cap), and the
    link table has a 1 MiB cap beside its 4,096 entries.
  - **M5**: a scroll of the whole primary screen keeps a selection (§8.2): its rows keep their absolute lines and
    cells; only the new bottom rows are checked. DECSCNM no longer clears it. A scroll inside a region or on the
    alternate screen still does.
  - **M6** (objects' 1.2): copy, find and word edges read a row through one door that applies the substitution
    (`selection_text_with`, `find_all_with`), so find never matches what copy replaces.
  - **M7**: a `file:` link naming another host, or a path beginning with two separators however encoded (a UNC path:
    showing it would offer the account's credentials to that host), is refused; `judge` takes this machine's name.
  - **M8**: one clipboard write and one title wait for the window (a newer one replaces it, counted), and the event
    queue is capped at 1 MiB beside its 256 events.
  - **Minors**: one mouse mode, the last set wins and any reset turns reporting off (m1); `take_palette_dirty`, set
    by every colour change, OSC 110 to 112 included (m2); a resize under 47 or 1047 keeps the primary screen's lines
    (m3); an erased row is a new row: its flags, first arrival and extras go, and an erase to the last column cuts a
    never-rewrap row's hidden tail (m6); the C1 replay is `#[ignore]`d with its reason and fails without its
    recordings (m8, question 8 (a)); the later of DECSCUSR and mode 12 decides the blink (m11); links refuse userinfo
    and the characters RFC 3986 never allows, and a `file:` path is checked for controls after decoding (m13); OSC
    52 text loses its controls but TAB and line ends, counted (m14); titles lose Unicode's whole
    `Default_Ignorable_Code_Point` set (m16).
  - **Nits**: the CHANGELOG's section numbers and the 0.23.4 wording (n1, n2); an OSC number in ASCII digits only
    (n4); Ctrl+Alt+Backspace sends ESC 0x08 (n6).
- **Objects' reservations** (objects' design §15, 1.1 to 1.5), each with its test: OSC 20462 claimed, taken within its
  cap, never answered and never drawn, counted by its shape until objects step 1 (1.1); `Term::row_text`, the one way
  copy and find read a row, taking a substitution for runs of cells, none yet (1.2); a per-row extras index that
  follows its row through scrolling, ED 2, reflow and RIS and is released exactly once (1.3); a never-rewrap flag,
  clipped narrower and whole again wider, never joined into a wrap (1.4); plane 16's private use area pinned at one
  column, two with the wide setting, one in an inbox tab (1.5).
- **Tests**: 102 unit tests (every reply byte for byte, the reservations, reflow a → b → a, inbox resizes, generated
  streams that never panic and keep the screen's invariants, chunking that never changes the screen, two goldens,
  and 25 for the review's findings); `tests/c1_replay.rs`, ignored by default, replays C1's inbox recordings with
  `--ignored` when `XIU_C1_RECORDINGS` names their folders (18 resizes: every line kept, conhost's repaint changes no
  row); the recordings are not in the repository. 34 mutations of this step's rules (each reservation, the reader's
  carry, CAN and caps, the inbox rules, REP's clamp, ED 2 and 3, the cleaning of titles and pastes, NumLock, the
  reply cap, the scroll's scan) and 31 of the review's fixes each make a test fail. After the fix round: 113 unit
  tests (the verify's seven, two for REP's carried budget, two for glibc's widths) and the vt100 differential test;
  the round's 24 undo checks: 23 make a test fail, and one survives as expected (a never-rewrap row's hidden tail
  measured, equivalent in effect).
- **The bench** (`cargo bench -p xiu-term`, design §17; release, 240 × 67, 64 KiB reads, best of five over 32 MiB):

  | Measure | Target | 0.23.1 |
  |---|---|---|
  | plain ASCII lines | ≥ 200 MB/s | 185 to 191 MB/s: **short** |
  | SGR every few characters | ≥ 80 MB/s | 110 to 113 MB/s |
  | dense cells (vtebench's) | ≥ 40 MB/s | 245 to 252 MB/s |
  | CJK and emoji | ≥ 50 MB/s | 88 to 95 MB/s |
  | the OSC reader's cost | ≤ 5 % | 0.1 % (−0.6 % and −1.3 % in other runs: noise) |
  | memory per tab | ≤ 4 MiB plus its scrollback | 0.49 MiB for both screens; 10,000 rows of scrollback 1.69 MiB |
  | the same in WASM (Edge) | ≥ a third of native | not measured yet (the page takes the emulator at 0.23.4) |

  Without a target: printing alone (CR, no line feed) 372 MB/s; a structured stream of every family 24 MB/s; 1 MiB of
  `CSI 65535 b` 31 ms in one read, and of `CSI H x CSI 65535 b` 24 ms in 64 KiB reads (3.1 s before the review's
  M3); a MiB of marks with the cluster table full of live clusters 15 ms, and of OSC 8 with the link table full 5 ms,
  one scan each (10 s and 0.6 s before M2); reflow with a full scrollback 26 ms narrower and 25 ms wider. Plain lines
  lose most of their time where a row goes into the scrollback: its text allocated (and the evicted one freed) and
  the push (about 100 ns a line). The fix round's runs (2026-12-07, the machine loaded at 20 to 44 %): ASCII 182.4 to
  187.6 MB/s, SGR 105 to 112, dense 203 to 241, CJK and emoji 71 to 74 (the same with glibc's table and without it,
  within the noise), REP in reads of one sequence 38 ms a MiB (12 ms from home).
- **CI**: xiu-term is checked and built for wasm32-unknown-unknown in the xiu-web job.
- **Licences** (D21): vte 0.15.0 (Apache-2.0 OR MIT; MIT taken), new to the lock; for tests only, never shipped,
  vt100 0.18.1 (MIT) and itoa 1.0.19 (MIT OR Apache-2.0; MIT taken). LICENSE.md counts 317 entries.

## The corner's symbols (2026-12-06, landed as 0.23.0+symbols, before 0.23.1)

The user, 2026-12-06: "change the dots on the corner of the terminal to symbols about the same size, same effect, same
deal, first one (left to right) is circle, triangle, square then X"; colours "RGBY" in that order; the square and the
X are new with no job yet. Built and tested in its own worktree (branch `xiu-corner-symbols`); logs in
Desktop/planning/logs/2026-12-06/xiu-corner-symbols/.

- **Four symbols on the dots' row** (`xiu_core::controls::Symbol`): the circle (red, the shell's text, as before), an
  upward equilateral triangle as wide as the 12 px box (green, the window's controls: the green dot until now), a 10 px
  square (blue #3D8BFF, rim #2A6FDB) and an X of two 4 px strokes from corner to corner of the box (yellow #FEBC2E, rim
  #DEA123). Centres 14, 34, 54 and 74 across, 14 down at scale 1 (20 px apart); each coloured while on and the same
  grey (#D0D0D0, rim #B8B8B8) while off, the hand cursor over each, natively and in a browser.
- **Targets**: each a 30 px square cut at the midpoints between neighbours (`controls::SPLITS_X_PX`: 24, 44, 64), so
  none overlaps; the triangle's now ends at 44 (it reached 49), the X's at 89 (`SYMBOLS_END_X_PX`); the top strip moves
  the window right of 89 (and under the targets, 29 to 32 px down, as before).
- **The square and the X**: per window or page, grey at start (`SYMBOL_LIT_AT_START`), a click or a tap lights or greys
  each (`Action::ToggleSquare`, `Action::ToggleCross`: the window and the page log the state and draw again) and does
  nothing else; no shortcut. `Chrome` carries `square` and `cross` (`Chrome::lit` for any symbol).
- **The smallest window**: 240 x 100 px (was 200 x 100): the symbols' targets end at 89 and the three 46 px buttons
  need 138 more.
- **Drawing** (`xiu_render::toggle`): every symbol is made of convex pieces drawn as rings offset from their edges with
  the circle's own profile (fill, a pixel's blend into the 1 px rim, a one-pixel alpha edge), the outer bands of every
  piece first so the X's strokes cover each other's rims where they cross; the circle's vertices are the ones it had.
- **Snapshot**: `--square` and `--cross` draw them lit (they need no `--controls`); `--help` and the docs say symbols
  where they said dots.
- **Tests**: places and sizes at several scales, the four targets meeting at the midpoints without overlap, a click or
  a tap on each toggling only its own state (the square and the X changing nothing else), the strip right of the last
  target, the smallest window keeping the buttons clear, each shape sampled against the shape asked for (opaque inside,
  clear outside, the alpha across its edge, fill and rim), the colours, the X's crossing, the snapshot flags and the
  window's and the page's arms; twelve of them were seen failing with their fix undone.

## Step 0's C1 addendum (2026-12-05, before 0.23.1)

Step 0's review and verify asked for a short C1 addendum, and you allowed it on C1's rules (objects' design §19,
question 11). Its recordings and answers are in Desktop/planning/logs/2026-12-05/xiu-0.23.1/c1-addendum.md.

- **The recorder** (`liminal-xiu-pty --record`, hidden):
  - answers `OSC 20462 ; q` as Xiu will once objects land (`ok`, `v=1`, the in-band cap of 1 MiB, PNG, QOI and
    tables, one cell a placeholder; a stand-in cell size, as the recorder has no window), so a recording shows
    whether a reply to a private OSC reaches the program;
  - `close-at-first-output [MS]`: the graceful close as soon as the reader's first chunk is in, with the chunk's time
    and the close's delay in the recording (review M6);
  - each recording's header says whether the recorder has a console; the addendum ran it without one, as
    `liminal-xiu.exe` runs (review M7).
- **The addendum** (14 recordings, 92 sessions; inbox conhost and Microsoft's ConPTY 1.25; Windows PowerShell 5.1 and
  cmd; the recorder console-less; every shell ended, one only by the job after the 10 s watch):
  - closes at the first output: 79 of 80 clean (0xC000013A); one of Microsoft's, the run's first (cmd, 9.1 ms),
    ignored and ended by the job after the watch, so the output half of rule 6's gate is not enough there alone;
  - no window of a console's class appeared before, during or after any session;
  - inbox conhost forwards OSC 20462 (a 4 KiB chunk intact) but drops the reply, and swallows the APC and the DCS;
    Microsoft's passes all three and the reply; 160 chunks of 4 KiB printed during five resizes arrived intact on
    both;
  - plane 16 (U+100000, U+10B000, U+10E1FF, U+10EEEE) is one column on both ConPTYs, in PowerShell and in cmd;
    cmd's widths on inbox conhost equal PowerShell's;
  - a height shrink with the prompt on the last row: inbox conhost drops its top rows and repaints the rest from
    the top; growing again repaints them at the top with blank rows below and pulls nothing back.

## 0.23.0 (2026-12-05)

Xiu as a real terminal, step 0: the ConPTY spike (O7·T10, design §19 step 0; the design of 2026-12-05 and its answers).
Nothing changes in the window or the page yet: the new crates are built and tested, and C1 recorded what ConPTY does.

- **xiu-pty** (new, native): a tab's pseudo-terminal, Windows' half.
  - **ConPTY** (§4.1, in its order): two synchronous pipes; `CreatePseudoConsole` with the size clamped to 1,000 × 500
    and no flags for a tab (never `PSEUDOCONSOLE_INHERIT_CURSOR`, win32-input-mode or passthrough); Xiu's copies of the
    console's ends closed and the input kept open for the whole session; an attribute list with
    `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE`; `STARTF_USESTDHANDLES` with no standard handles; `CreateProcessW` with no
    handles inherited, suspended, `CREATE_UNICODE_ENVIRONMENT`, never `CREATE_NO_WINDOW`, `DETACHED_PROCESS` or
    `CREATE_NEW_CONSOLE`; a **job object per tab** (`BREAKAWAY_OK`, never `KILL_ON_JOB_CLOSE`), the child put in it
    while suspended, then resumed; "what still runs" from the job's process list (names only); a forced end
    (`TerminateJobObject`) only at your order. Windows' own ConPTY, or Microsoft's `conpty.dll` loaded by its full
    path only. `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_DEFAULT_DIRS)` for the programs that start it.
  - **The environment block** (§4.3): your account's current environment (`CreateEnvironmentBlock` with the process's
    token), other terminals' marks and an outer Xiu's address removed, `TERM=xterm-256color`, `COLORTERM=truecolor`,
    `TERM_PROGRAM=liminal-xiu` and its version added, sorted and de-duplicated as Windows compares names, UTF-16 with
    its two NULs.
  - **Program resolution** (§4.1, step 1): cmd (`%ComSpec%` only when it names cmd.exe in the system folder), Windows
    PowerShell, wsl.exe and OpenSSH from the system folder (`GetSystemDirectoryW`); pwsh from the Program Files folder
    Windows names (`SHGetKnownFolderPath`) or an absolute entry of the PATH the child will get (your account's
    current environment); never from Xiu's own folder or the current one. Command lines quoted by the C runtime's
    rules, held to `CommandLineToArgvW` itself in the tests.
  - **§3.2's threads and rules**: a reader (one 64 KiB chunk at a time under the tab's lock, let go fairly), a writer
    (replies only between input items, never inside a paste; a resize ahead of the next write; Ctrl+C behind a paste
    drops its rest, finishes its bracket, then 0x03), a waiter, and a closer that calls `ClosePseudoConsole` for a
    session, only once the session has written or 10 s have passed and never while a resize is in flight; the input
    pipe closed only after it, and a child that outlives its close by 10 s told (`CloseIgnored`), never ended by Xiu.
    Queues never block: replies drop and are counted past 64 KiB, input passes an admission rule against 1 MiB (a
    paste over 1 MiB refused). One wake of the UI pending at a time. Exit codes and NTSTATUS values said in words.
- **xiu-pty-host** (new, the console program `liminal-xiu-pty`): refuses a terminal (its standard input and output must
  be pipes); the stream itself comes with 0.23.2. Two hidden modes for C1: `--record SCRIPT --out FILE [--conpty
  inbox|DLL]` runs a script's sessions under the tab's real code and records ConPTY's output exactly (JSON lines,
  every byte) and readably, answering the queries as Xiu will, listing the visible windows by class before, every
  50 ms during and after each session, naming its own SHA-256 in each header, ending each cleanly; `--pipe-check`
  checks `wsl.exe --exec /bin/cat` over pipes (every byte value, every ping, the round trip, the end of input), built
  and tested against an in-process echo, not run in this step. Exit 64 for a bad command line, 65 when standard input
  or output is not a pipe.
- **C1** (§16.2, with your yes for Windows PowerShell and cmd, both ConPTYs): 18 recordings of 38 sessions in
  Desktop/planning/logs/2026-12-05/xiu-0.23.0/c1, §4.5's eight questions answered there and in design-4.5.md (the
  proposed rewrite of §4.5). In short: inbox conhost answers the queries itself, repaints its viewport after a resize
  and counts widths per code point; Microsoft's ConPTY 1.25 passes sequences through, leaves resizes to Xiu and needs
  Xiu's true cursor; `RESIZE_QUIRK` changes nothing; Shift+Enter and Ctrl+Space need win32-input-mode (0.23.7). Every
  shell ended, two of them (Microsoft's ConPTY closed 0 ms after the start, question 8) only by the job's forced end.
- **C1 again after step 0's review** (the same yes; `c1-rerun/`): the 18 recordings with the fixed recorder (the
  windows listed during each session, its SHA-256 in each header). No window appeared in any of the 38 sessions
  (from a recorder with a console; the console-less case waits for the addendum or C5). Closes before any output went
  wrong 8 of 8 across both runs (inbox 0xC0000142, or a close conhost ignored once; Microsoft's ignored 4 of 4, those
  shells ended by the job after the watch's 10 s: 3 forced ends in this run); closes after only the host's own bytes
  ended cleanly 11 of 11. design-4.5.md corrected: inbox resizes reflow screen and scrollback together, the gate's
  time half is not what C1 supports, the Microsoft recordings are marker sessions.
- **Step 0's review fixes** (review.md of 2026-12-05):
  - B1: `ClosePseudoConsole` frees the pseudoconsole, so its handle lives under a lock both the resize and the close
    hold, and the closer waits for a resize in flight; `Conpty` claims no `Send`/`Sync` of its own.
  - M1: `Closed` means the pseudoconsole and then the input are closed; the tests that raced wait for the writer's own
    signal. M2, M3: Ctrl+C in a bracketed paste finishes the unsent rest of its bracket before anything else (no reply
    inside it, never a broken bracket). M4: a dropped session still closes its pty, and a thread or a closer that
    cannot start leaves nothing open. M6: the fallback is 10 s and the watch above. M7: the window listing during the
    session.
  - m1: a child that never ran is ended if `ResumeThread` fails, and the error paths close nothing on a thread that
    waits for a drain; m2: "what still runs" is unknown, not empty, when the job cannot be read (ERROR_MORE_DATA
    retried); m3: the pipe check counts the bytes written and fails a lost ping; m4: the environment stays UTF-16 units
    end to end (an unpaired surrogate reaches the child unchanged); m5: only the session's threads hold the pty, and
    the C1 close without the gate is behind the feature `c1`; m6: a panicking state is told (`FeedFailed`) and the
    output is still drained; m9: the recorder's SHA-256 in each header; m11: pwsh as above.
  - Nits: `split` reads `""` as Windows does; replies refused after the close are not counted as dropped;
    `SetDefaultDllDirectories` first in every mode; script escapes need two hex digits; a tab leaves Xiu's own job
    where that job allows it (`CREATE_BREAKAWAY_FROM_JOB`), so a launcher's `KILL_ON_JOB_CLOSE` never takes it;
    §15's source pin over both crates' log macros; LICENSE.md's licence families recounted.
- Tests: 72 in xiu-pty, 27 in xiu-pty-host, none starting a process or opening a window (stand-ins, in-process pipes,
  fake clocks; races tested by their order). Each fix of the review undone made its test fail (28 tried). In xiu-pty
  real time is still waited in four places: two checks that nothing happens yet (100 ms and 50 ms, on a still clock),
  a bounded wait for a close that must not come while a resize is held (500 ms), and the fair lock's hand-off check
  (10 ms for the other thread to park; 18 of 20 asked). Rule 2's lock is pinned by its source: parking_lot's eventual
  fairness also hands a lock over without `unlock_fair` once a waiter has waited about 0.5 ms, so the hand-off check
  alone does not fail when the rule is undone. The pipe check's tests wait in real time too (a 300 ms ping, 5 s for
  an end of input that never comes).
  The workspace's version is 0.23.0 (Cargo.toml, Cargo.lock's members; the lock's third-party entries unchanged).
  LICENSE.md names parking_lot and windows-sys's new features.

## 0.22.10 (2026-12-04)

On liminal-libs 1.116.1 (D23's T37 and its review fixes; `LIBS_FLOOR` and pyproject.toml's floor now): the login's
lines are records of the process's own file (log/app-login/...), login.log is left where it is.

- **Session tokens masked** (the T37 review's security M1; D23 §3.9 "the session tokens a login makes"): a session's
  token made at a sign-in, and a remote login's token, are registered with the log's redaction, so a record holding one
  is written masked. The library's `Login.__init_subclass__` registers what SessionLogin and RemoteSessionLogin hand
  out for a pair named like a secret.
- **Tests** follow D23's names (the review's M2): serve's log source is `app-login` (the name given kept as `short`);
  the stamped line is the record shown in logs.line's form, `[pid N app-login]`. They fail on liminal-libs 1.115.1.
- Xiu (Rust) unchanged but for the workspace's version.

## 0.22.9 (2026-12-04)

Timestamps on every log for performance review (the user, 2026-12-04: "Make sure timestamps on all logs for
performance review"; liminal-libs 1.115.0, its floor now).

- **login.log** lines, and the console's, start with the standard stamp (local time, microseconds, its offset), the
  pid and `login`; serve installs the library's `logging` and traceback handlers (a record or an uncaught traceback
  lands there stamped), stamps its start line and times the app's start (`login: started: 123.4 ms`).
- **Xiu** (`liminal-xiu`, Rust): every env_logger line is `2026-12-04T00:49:16.123456-08:00 [pid 1234 xiu] INFO
  target: message`, a message's further lines indented by two spaces. `xiu_core::stamp` formats it with std and the
  OS's offset (Windows: `SystemTimeToTzSpecificLocalTime`, windows-sys's `Win32_System_Time`; Unix: `localtime_r`'s
  `tm_gmtoff`, libc, already in the lock); `xiu_core::timed::Timed` logs `label: 123.4 ms` when dropped. env_logger's
  own timestamp (its `humantime` feature, and jiff with it) is gone from the build. The browser's console lines carry
  the page's local time with microseconds and its offset, `[tab xiu]`. Timed: startup to the first frame, a
  snapshot's whole run; the system fonts' load says its time to the microsecond. The non-Windows error notice on
  stderr is stamped.
- **The review's fixes** (Desktop/planning/logs/2026-12-04/log-timestamps/review.md): `LIBS_FLOOR` is 1.115.0, as
  pyproject.toml asks pip (a test without a port checks the two agree); `cargo fmt` clean; `local_offset` on Unix
  converts with `.ok()`, since an irrefutable `let Ok(..) else` on 64-bit Linux is a lint CI's `-D warnings` refuses
  (Linux clippy run in WSL Ubuntu); env_logger's format is `xiu_core::stamp::write_record`, which a test calls; the
  offset is checked against the zone's own (Windows' GetTimeZoneInformation, Unix's tm_gmtoff) in January and July;
  the snapshot's time is shown (`xiu_core::timed=info` in its filter); the start's line says what it times
  (`login: its app built`); the command line loads beside a liminal-libs older than 1.115.0 (stand-ins), so
  `LIBS_TOO_OLD` can still say which library it needs; serve's `install_logs` call is checked by a test.

## 0.22.8 (2026-12-03)

Two schemes, the ball first (the user, 2026-12-03: "then lets split the ball from mystify and have them as two
schemes", "lets have the ball as the first scheme"), with plugin-xiu-demos 0.3.0; the red dot as far from the left as
from the top; and two leftovers of 0.22.7's review.

- **plugin-xiu-demos 0.3.0**: `ball` (the default: the padded soccer ball in its invisible cube, under its moving light,
  the cube rippling where it hits, on black) and `mystify` (Mystify's lines alone, as Xiu drew them from 0.22.0 to
  0.22.3), each its own scene, made only while chosen. `xiu/Cargo.toml` names it by its pushed commit (`git` +
  `rev = "eed6a5de101b97fcc367e6f47ea45ca79a88a117"`, plugin-xiu-demos's main), and the lock's `xiu-demos` entry has
  that source again (the only line of the lock that changed; `cargo metadata --locked` resolves it).
- **The red dot as far from the left as from the top** (the user, 2026-12-03, of a Windows window: "the red dot is not
  positioned right for a windows window", then "the dot needs to be positioned so that the padding on top and to the
  left is equidistant"): its centre moved from 10,14 to 14,14 at scale 1 (`overlay::CENTRE_X_PX`), so the space beside
  it and above it is 8 px alike (it was 4 beside, 8 above), at every scale (10, 12 and 16 device pixels at 1.25, 1.5
  and 2). The green dot keeps macOS's 20 px spacing, its centre at 34,14 (`controls::GREEN_CENTRE_X_PX`, now the red
  one's plus 20), and the targets' split stays at the midpoint between them, 24 (`overlay::SPLIT_X_PX`, now computed
  from the two): the red target 0,0 to 24,29, the green 24,0 to 49,29, 30 px squares clamped to the surface. The
  window's drag strip outside them, the text's first row (35 px down), the caption buttons and the smallest window
  (200 x 100; the dots' targets and the buttons need 187 px across now) are unchanged.
- **`scheme list`** shows both, the ball first and said to be the default (`ball (default)`), the one drawn marked;
  `scheme set ball` and `scheme set mystify` switch at once (xiu-scheme's host makes the new scheme and drops the one
  before with its GPU work: a host switched after 6 s draws exactly what the other scheme draws alone, no pixel apart,
  plugin-xiu-demos's pictures). The overlay's circle, the green dot and the controls are unchanged.
- **The display's refresh**: natively the window tells plug-in schemes its monitor's refresh rate (winit's rate of the
  monitor's current video mode, `xiu_demos::set_refresh`), at the open, at the reveal, and after a move, a resize, a
  change of scale or the window seen again (another monitor, maybe), said again only when it changed; the ball's quality
  judges its late frames against it. Where the monitor names no rate at first (under Wayland a surface has entered no
  output until it is on the screen, and entering one sends no event: winit has no `Moved` there), each of the next 120
  drawn frames asks again, and an event starts them over (`schemes::RefreshAsk`; the review). A browser has no way to
  say its display's rate, so the page leaves it unsaid and the ball judges by the frames alone.
- **A browser without AbortSignal.timeout still times out** (0.22.7's review): there the grid font's fetch carries an
  AbortController's signal, aborted after 10 s by a timer of the window's through a Rust closure (web-sys, no
  JavaScript); the timer is cleared when the fetch is over, however it ends. Only a browser older than AbortController
  (Chrome 66, Firefox 57, Safari 12.1) fetches unbounded, as before.
- **A colour emoji is no longer left blank** (0.22.7's review): a glyph found and rendered with no ink, from a font
  with a COLR table, for something that should show, counts as missing and the grapheme is handed on whole (the
  browser's fonts on the web, the hollow box natively). swash paints COLRv0 only, so a COLRv1-only emoji font (Noto
  Color Emoji as Android Studio ships it, the review's probe) drew every emoji as nothing. A font's own blank glyph
  (U+2800 in Cascadia Mono) has no COLR table behind it and stays blank. The comment that said a grid font lacking
  U+2800 leaves the hollow box is corrected: DejaVu Sans Mono lacks it, but cosmic-text falls back to DejaVu Sans,
  whose U+2800 is blank too.
- Tested: the registry's order and the shell's list and switches both ways; the snapshot's schemes; the refresh's
  length from a rate and the plug-in hearing it; the window's calls pinned by its source (and none in the page's); the
  fetch's way chosen by what the browser has and the controller and timer pinned in canvas.rs's source; a table read
  from a font's directory (a font, a face of a collection, broken bytes, the system's own files); the COLR rule's truth
  table; every emoji of a colour font drawn or handed on, never blank (with `XIU_TEST_FONTS` naming the COLRv1 font: all
  four handed on; with the rule undone they are blank and the test fails; Segoe UI Emoji draws them); and, on every
  machine without a font from outside (the review), `draw` on a font of two glyphs built in the test, its U+1F642 an
  empty glyph as a COLRv1 emoji's base glyph is: with a COLR table it is handed on, without one it is drawn blank, and
  with the rule taken out of `draw` the test fails; the refresh asked again by the frames while none is known, a set
  number of times, started over by an event, never once a rate is known. Snapshots of both schemes (Mystify alone with
  the text hidden again by a typed `overlay off`), the list and the switches. The red dot: the space left of it equals
  the space above it in device pixels as drawn (the clear pixels and the edge rounded) at scales 1, 1.25, 1.5 and 2,
  failing with the centre back at 10; every test of the dots' places, targets, clicks, taps and cursors at the new
  places; snapshots at scales 1 and 1.25 with the overlay and the controls shown, the gaps measured in the PNG.

## 0.22.7 (2026-12-03)

Xiu in a browser looks as the native window does (the user: "the terminal on the right should look the same as in real
life"; "Match the real window"). The comparison before it (native snapshot against headless Edge at a real device scale
of 1.25, 1455x1298 px, and at 1 and 2) found the frames identical with the text hidden and, with it shown, only the
text differing: the browser's fillText drew it 12 to 23% heavier than native's cosmic-text and swash (like for like,
the banner's rows left out: 14 to 25% with them, when the banner still named Vulkan natively and WebGPU in a browser).
- **The same font file, the same rasteriser**: the login serves the grid font native Xiu picks, read from the host's own
  fonts at one fixed path, `/xiu/grid-font` (xiu_font.py: the folders fontdb reads, in its order, the faces' family
  names as fontdb reads them, the first family of the OS's list, the face fontdb's query picks for weight 400; only that
  one file, never a name from the request, no listing, font/ttf, font/otf or font/collection by its first bytes, kept
  for an hour, 404 when the host has none of the list). No font is bundled (D21: Cascadia Mono is OFL). The WASM fetches
  it through web-sys (no JavaScript) and draws it with cosmic-text and swash as natively; the browser's fillText draws
  only what it lacks (CJK, emoji), and everything when the fetch fails, takes over 10 s, or the file is no font.
- **A grapheme the font holds only part of goes to the browser whole** (the review's finding): a heart, a check or a
  warning sign with VS16 (U+2764/U+2714/U+26A0 U+FE0F), a keycap (1 U+FE0F U+20E3) and a ZWJ family were drawn in a
  browser as the grid font's .notdef box (shaping makes the VS16 or ZWJ a space and a keycap's digit is in Cascadia, so
  the run was not all .notdef). A grapheme with any glyph 0 is now handed on (the browser's fallback; natively Xiu's
  hollow box where no system font has it), as 0.22.6's browser and the window draw them. Tested on every font of the
  OS's list the system has (all four on Windows): a keycap, a ZWJ family, an emoji, U+0378 and 修 handed on by each,
  and every other sequence drawn exactly when the font holds all its glyphs, so the test holds wherever it runs (DejaVu
  Sans Mono, the Linux grid font, has the heart, check and warning sign: there they are drawn, as Linux's window draws
  them).
- **A glyph the font holds without ink is drawn blank**: U+2800 (braille blank, what braille graphs fill their empty
  areas with) is in Cascadia with no outline, and was a hollow box in the window and the browser alike; a grapheme
  whose glyphs are all found is now drawn as they are, blank too (handed on only when swash cannot render one).
- **A browser without AbortSignal.timeout** (Safari before 16, Chrome and Edge before 103, Firefox before 100; WebGL2
  is older) fetches the grid font without the timeout rather than stopping Xiu with the binding's TypeError.
- Checked after the second review: Xiu's tests on Windows (241) and natively in WSL Ubuntu 24.04 (242, cargo test
  --workspace as CI runs it, DejaVu Sans Mono and Ubuntu Mono served), fmt and clippy as before; each of the three
  fixes undone fails its tests (on DejaVu Sans Mono too); the comparison unchanged (x1.0209, x1.0164, x1.0159); the
  braille blank now blank in the window and the browser; in headless Edge with AbortSignal.timeout taken away Xiu
  starts and draws with the served font, and with the guard undone it stops at the binding's TypeError.
- **One baseline**: every glyph sits on the grid font's baseline, measured once per scale (natively 修 sat a pixel
  lower and the emoji two pixels higher, on their own fonts' lines; the browser's fillText now draws on the served
  font's baseline too).
- **A missing glyph** is Xiu's hollow box in a browser too: the browser's .notdef is told by comparing with an
  unassigned code point's (U+0378), drawn once per box size and scale.
- **One preference list** for both sides (`xiu_render::fonts::monospace_preferences`), the browser's OS from
  navigator.platform; no ui-monospace. The login's xiu_font.py holds the same list, and a test holds the two equal.
- **The banner** is "Liminal 修 <version>" in the window and in a browser alike; the renderer is the `backend`
  command's.
- The glyph sources are layered (`glyphs::Layered`: the font, then a fallback): natively the hollow box, in a browser
  the canvas. The WASM grows by about 1 MB (7.26 to 8.33 MB: swash's scaler and the font parser now run there).
- Measured (headless Edge over a pipe, no port; the text's ink, web against native): at 1.25 x1.198 before, x1.016
  after; at 1 x1.251 and x1.021; at 2 x1.140 and x1.016. 43 of the glyph line's 45 cells are now pixel-identical at
  every scale, and every row without 修 or the emoji; the two left are the browser's own (its CJK and emoji fonts). With
  no font served the browser's fonts draw everything (x1.171 at 1.25) and U+0378 is the same box as natively.
- **Still drawn by the browser's own fonts**, so not pixel-identical to the window: everything the grid font lacks, which
  is more than CJK and emoji. Latin-1, Greek, arrows, box drawing, shades, braille and combining marks are identical; CJK
  and Hangul carry up to 1.34x the window's ink; symbols Cascadia lacks (U+2318, U+21E7, U+2603) come from other
  fallback fonts than natively, and U+2717, U+2605, U+2606 and a toned emoji are heavier. Serving native's fallback
  faces too is for stage 2.
- After the review: the login's font answer is kept a minute, then the fonts are read again (a font installed since is
  served as a new window would pick it); the page's own CSS (the hidden text box, the failure message) names the same
  list, no ui-monospace; tests tie Rust's `grid-font` to the login's `/xiu/grid-font` and serve it through
  `serve_object` (`/login/xiu/grid-font`, no socket); LICENSE.md names js-sys and the served host font. The login's
  pick mirrors fontdb's query, the one native logs; cosmic-text draws by its own match (a face of weight 400 exactly),
  the same file wherever the family has a normal face (Cascadia Mono here, DejaVu Sans Mono in WSL Ubuntu).
- Checked: cargo fmt, clippy -D warnings natively (all targets) and for wasm32 (with and without probe), Xiu's tests
  (240), and mutations (the old baseline restored, and the old all-.notdef rule, each fail their tests; so do the
  review's Python additions undone); the login's port-free pytest selection (49, with the route's tests on a stand-in
  handler); the comparison above at three scales, unchanged by the review's fixes (x1.0209, x1.0164, x1.0159, hidden
  0 px), and the review's marks line in headless Edge at 1.25: the heart, check, warning sign and family now drawn by
  the browser as emoji, as in the window. Still different from the window: a keycap (the browser's colour keycap, read
  as its shape, is a filled square; the window draws an outlined key) and a with U+20DD (the browser draws the circle,
  clipped to the cell; the window shows the a alone).

**Stage 2: the green dot and Windows 11's window controls** (the user: "also make a second dot green, and it enables
and disables the window controls that look exactly like windows 11 minimize, maximize and close", then "same spacing
and look"):
- **The green dot** (`xiu_core::controls`, drawn by xiu-render's `toggle` as the red one): macOS's green button, 12 px,
  on the red circle's row 20 px to its right (centre 30,14), #28C840 with a #1AAB29 rim while the controls are shown,
  the red one's grey (#D0D0D0, #B8B8B8) while they are hidden, as they are at start. Its target and the red circle's
  meet halfway between them (20 px): the red one's square now ends there instead of at 25, and no point is both's.
- **The controls** (xiu-render's `caption`): minimise, maximise (restore while maximised or full screen) and close,
  Windows 11's dark caption buttons drawn by Xiu, 46 x 32 px each, flush in the top-right corner; white 10 x 10 px
  glyphs of 1 px strokes drawn as shapes (no Microsoft font, D21), the maximise square's corners rounded by 1 px, the
  X's strokes ending inside its box and its crossing covered once; no background at rest, white at 6% under the
  pointer and 4% pressed, close #C42B1C and #C42B1C at 90%. A press that slides off shows the button at rest and does
  nothing, as Windows' do. No text is under them (they end at 32 px, the text starts at 35).
- **Natively the window has no OS decorations** (winit `with_decorations(false)`, never smaller than 200 x 100 px): the
  buttons minimise, maximise or restore, and close through Xiu's clean exit (the place kept, as the OS's close request
  and `exit`); the top strip (32 px, outside the dots and the buttons) moves the window (`drag_window`), a double click
  there maximises or restores it (Windows' own double-click time and distance), and a 4 px border along the edges
  resizes it (`drag_resize_window`, diagonally within 12 px of a corner, none while maximised) with the OS's sizing
  cursors. The opening place counts no frame for an undecorated window.
- **In a browser** maximise switches the page to full screen and back (the whole document's, through web-sys, no
  JavaScript of Xiu's own: see the review's fixes below), its glyph restore's while full screen (Esc leaving it too);
  minimise and close are drawn disabled (glyphs at 36%, never lit) and do nothing; nothing moves or resizes the page.
- The pointer's state machine (`controls::Pointer`) replaces the circle's `overlay::Toggle`: every target, the hover
  and pressed looks, the cursor (the hand on the dots, the arrow on the buttons, the sizing arrows on the border), the
  double click and the touches, tested at scales 1, 1.25 and 2. The keyboard is unchanged.
- `--snapshot` takes `--controls`, `--hover B`, `--press B` (minimise, maximise or close), `--maximised` and
  `--as-browser`, to draw each state off-screen.
- Checked: fmt, clippy -D warnings natively (all targets) and for wasm32 (with and without probe); Xiu's tests 274
  (241 before: +18 in xiu-core, +10 in xiu-render, +5 in xiu-app); 40 rules each undone fail their tests (the dots'
  places, colours and split, the buttons' sizes, order, colours and alphas, restore, disabled, the border, the strip,
  the double click, the X drawn once and inside its box, the undecorated window, close through the clean exit, full
  screen in a browser); native snapshots at 1, 1.25 and 2 measured against the spec's numbers (105 checks: the dots'
  colours, each button's box and background in every state, the glyphs' ink exactly the 10 x 10 box, restore, the
  disabled glyphs' 92 of 255, nothing under the buttons, and against 7bc828e only the green dot added at start, the text
  unchanged); headless Edge over a pipe (no port) at 1, 1.25 and 2 (17 checks each: the grey dot at start, a click
  shows the controls, minimise and close do nothing, maximise lights and asks for full screen with the restore glyph,
  a second click leaves it, the dot hides them again, no console error); the login's port-free pytest selection (49).
  The native binary grows by 41 KB (9,901,056 to 9,942,528 bytes); the WASM is 8,355,928 bytes.
- Not checked: a native window was not opened (snapshots only), so the OS's own moving, resizing, snapping, minimising
  and maximising of the undecorated window, and the double click on its strip, are untried on a screen.

**After the stage 2 review:**
- **The keyboard through full screen in a browser** (the review's finding: after maximise the focus fell to the page's
  body and nothing typed reached the shell; after a click on the canvas keys came again, but an input method's text,
  pastes and a phone's keyboard, which only Xiu's textarea takes, did not): winit's full screen is the canvas's alone,
  and a browser keeps the focus only inside the full-screen element, while the textarea is the canvas's sibling. Full
  screen is now the whole document's (`document.documentElement.requestFullscreen()` and `document.exitFullscreen()`
  through web-sys; still no JavaScript of Xiu's own, the loader's import shims aside), so the textarea is in it and
  keeps the focus. This departs from the spec's words "via winit": winit offers only the canvas.
- **The glyph follows every change of full screen** (`fullscreenchange`, read in Rust): a full screen left by Esc, by
  the page or by the browser, with the viewport already the screen's size (no resize comes), now redraws, so
  maximise's glyph comes back (it stayed restore's).
- **Maximise is disabled where a page may not go full screen** (`document.fullscreenEnabled` false: an iframe not
  allowed it, a browser with no full screen for a page): drawn at 36% and doing nothing, as minimise and close
  (`Layout::maximise`, `Pointer::set_maximise`).
- **No double click spans a move of the window** (natively; the review's finding: a press on the strip, a drag, and a
  press again where the pointer let go maximised the window, since the two presses are compared in the window's own
  pixels, which a drag keeps the same): winit's `Moved` now reaches the pointer and forgets the last press
  (`Pointer::window_moved`), as Windows, which compares places on the screen, would not see a double click there.
- The double click's rectangle takes Windows' height too (SM_CYDOUBLECLK, the width SM_CXDOUBLECLK as before), and the
  OS's settings go through `DoubleClick::from_os`, tested.
- Checked after the review: fmt, clippy -D warnings natively (all targets) and for wasm32 (with and without probe);
  Xiu's tests 279 (+5: the move between two presses, in xiu-core and through winit's event, maximise where a page may
  not go full screen, the OS's double-click setting read and taken); 14 rules each undone fail a check (11 in the Rust
  tests: the move forgotten, winit's Moved given on and window.rs passing it, maximise's usable flag, its look and its
  setter, the height of the double click and the OS's readings, the canvas's full screen; 3 in headless Edge, each on
  its own web build: the canvas's full screen fails 13 checks, among them typing and an input method's text in full
  screen; no fullscreenchange redraw leaves restore's glyph after a same-size full screen; maximise always allowed
  lights in an iframe that may not go full screen); headless Edge over a pipe (no port) at 1, 1.25 and 2, 36, 36 and
  34 checks (the same-size full screen cannot be set up at 2: headless Edge keeps a minimum window size): the earlier
  17, the document as the full-screen element, typed keys and Input.insertText reaching the shell before full screen,
  in it without a click, after a click on the canvas in it and after leaving it, the textarea focused throughout, the
  glyphs through a same-size full screen, and in an iframe with allow="fullscreen 'none'" maximise drawn at 36%, never
  lit, doing nothing; the previous build (84548db) fails 16 of the 36. CDP's Esc did not leave full screen in headless
  Edge, so the check leaves by document.exitFullscreen() (a real Esc is the browser's, untried). Native snapshots: 105
  of 105 against the spec's numbers, and all 45 identical to stage 2's; the native binary is the same size (9,942,528
  bytes); the WASM is 8,356,011 bytes. The login's port-free pytest selection (49).

**After the stage 2 re-review:**
- **A double click on the strip is compared on the screen** (the re-review's finding: forgetting the first press on
  any `Moved` broke a double click whose first click wobbled: winit's `drag_window` starts the OS's move loop at the
  press, so a 1 px wobble moved the window 1 px and the second press dragged instead of maximising, where Windows
  maximises). The window's outer position (from `outer_position()` at open, then each `Moved`) is added to each press
  (`Pointer::window_at`, in place of `window_moved`), and the two presses are compared there, as Windows compares
  them: a wobble of a pixel is still a double click, a press, a 200 px drag and a press again where the pointer let go
  is still another drag. Wayland is not covered: winit sends no `Moved` there (only Windows and X11 do), so a press, a
  drag and a press again there still maximises; untried, as no Linux build is checked.
- **A refused full screen is logged, not an uncaught rejection** (web-sys's `requestFullscreen()` drops the promise
  it returns): the member is called through `Reflect` and the promise followed, a refusal logged as "full screen
  refused: ..." with its reason. Each full-screen member falls back to WebKit's prefixed one (`webkitRequestFullscreen`,
  `webkitExitFullscreen`, `webkitFullscreenElement`, `webkitFullscreenEnabled`, `webkitfullscreenchange`), as winit's
  own full screen did, so Safari before 16.4 keeps maximise. The loader gains only generated shims (`Reflect.get`,
  `Function.call`, `instanceof Promise`); no JavaScript of Xiu's own.
- window.rs and web.rs are pinned by their code without its comments (a reworded comment fails no pin); README: the
  double click compared on the screen, maximise disabled where a page may not go full screen.
- Checked: fmt, clippy -D warnings natively (all targets) and for wasm32 (with and without probe); Xiu's tests 281 (+2:
  a 1 px wobble under a held first press through winit's events at 1, 1.25 and 2, and the pins' comment stripping;
  the core's move test now places the window: the 200 px drag a drag, the 1 px wobble each way a double click, the
  window's and the pointer's moves added); 13 rules each undone fail a Rust test (the window's place not kept, a move
  forgetting the press, presses compared in the window's pixels, only the window's place compared, Moved not given on,
  the place at open not given, window.rs's Moved not passed, the promise dropped, web-sys's call back, no WebKit
  request, no WebKit fullscreenEnabled, no webkitfullscreenchange, comments kept in a pin's source). Headless Edge over
  a pipe (no port), a check's own CDP script making the browser refuse, or leaving only WebKit's members: 7 and 8
  checks pass at 1 and 1.25, and the previous build (ca9de96) fails 3 of 7 (the uncaught rejection) and 3 of 8
  (maximise drawn disabled); the stage 2 checks 36, 36 and 34 at 1, 1.25 and 2 and the re-review's 19 at 1 and 1.25
  pass on this build. Native snapshots 99 of 99 against the spec's numbers, all 45 identical to the stage 2 review's;
  the native binary the same size (9,942,528 bytes); the WASM 8,360,628 bytes. No Python changed (pytest not rerun).

## 0.22.6 (2026-12-03)

xiu-demos merged into the overlay's main (a merge commit: plugin-xiu-demos names its xiu-scheme by 7519b3e, so that
branch is never rebased), then main's licence (D21) merged in, and the scheme told whether the shell's text is shown
over it.
- **The merge**: the scheme drawn first in the background pass, then the overlay's circle (still at 10,14, hidden at
  start), then the text; `help` lists scheme, mystify and overlay (and its test asks for all three); a snapshot has the
  schemes and `--overlay`.
- **The licence** (main's 201cdad and 18fefca, merged, not rebased): every crate of the workspace, xiu-scheme with
  them, is 0BSD; LICENSE.md names the four crates and plugin-xiu-demos as a dependency (0BSD, by git), and counts the
  lock file's 314 entries, 5 of them ours and the same 309 third-party crates.
- **The text over the scheme**: before every frame the painter tells the plug-ins whether the shell's text is shown
  (`xiu_render::paint::TextShown`; `xiu_demos::set_text_shown`), natively, in a browser and in snapshots. The schemes
  and their listeners are handed over together (`paint::Schemes`, from `xiu_app::schemes::compiled`), so no window,
  page or snapshot gets the one without the other, and a frame runs the scheme only through `paint::run_scheme`,
  which tells the listeners first and gives the scheme the target's physical size; a test there fails if either is
  undone. Not a field of xiu-scheme's frame: the plug-in builds against xiu-scheme at 7519b3e and could read a new
  field only by naming a newer liminal-xiu commit, which would tie the two repositories' pushes to each other; its own
  function needs no interface change.
- **plugin-xiu-demos 0.1.1** (rev f9003c3): under the text the ball is drawn at 0.4 of its brightness (was 0.55: 2.4
  to 2.9:1 for the text against it) and the cube's ripples are dimmed the same way; with the text hidden, as Xiu
  starts, both are at full brightness. What a frame writes is made on the CPU (`Scene::written`) and tested after
  resizes and after `set_text_shown`.
- **The lines and the edges** (the user, watching Xiu in a browser at device scale 1.25, 1164x1038 CSS px: "where the
  lines are bouncing, they don't reach the limit of the blackness"): no bound was wrong. Mystify's polygons bounce in
  the size of the surface they are drawn on, in physical pixels, given to the scheme before its first frame and at
  every resize, and the lines are drawn on that same size; Xiu's own Mystify (`xiu_core::mystify`'s lines,
  `xiu_render::backdrop`'s) is gone since this merge, the plug-in's the only one. What was seen is the start: Mystify
  is seeded, so every page load starts from the same layout, and in it no line comes within about 13 to 15% of the
  right edge for the first 1.3 s or so; the pane's picture behind the "86%" was taken 0.35 s after the page was
  opened (its corners match the seeded Mystify at about 0.5 s, right extent 0.873), and a line first reaches the right
  edge at 1.62 s. Running, each edge has a corner within 1% of it only about 11% of the time, with gaps of up to about
  11 s, which also reads as "not reaching". In headless Edge at a real device scale of 1.25 and 1164x1038 CSS px (the
  canvas 1455x1298) the lines' pixels came within 0 px of all four edges over time with this build, after a resize
  from 900x600, and with the 0.22.5 build the login serves. Still open, for the user: the canvas fills the page, but
  the black surface has no visible edge of its own.
- Checked: cargo fmt, clippy -D warnings natively and for wasm32, Xiu's tests and the plug-in's; the login's
  port-free pytest selection; the web build in headless Edge with no port at 1.25 (the lines' box over time, the grey
  dot at 10,14, a click showing the text with the ball dimmed: the Edge measure reads the ball's grey; the ripples'
  dimming is held by the plug-in's tests and seen in the pictures); native snapshots at 1280x720, scales 1 and 2,
  hidden and shown.

## 0.22.5 (2026-12-03)

The user, looking at Xiu 0.22.4 in a browser: "the dot should be padded from the side horizontally and vertically the
same, needs more vertical padding", and then, of the ways offered, "More from the top only". Natively and in a browser
alike:
- **The circle sits lower**: its centre is 14 logical px from the top of Xiu's surface (was 10) and still 10 px from the
  left (`xiu_core::overlay::CENTRE_Y_PX` and `CENTRE_X_PX`, which replace `CENTRE_PX`), scaled as before (28 and 20 at
  scale 2). Nothing else about it changed: 12 px across, red (#FF5F57, rim #E0443E) while the text is shown, grey
  (#D0D0D0, rim #B8B8B8) while it is hidden, hidden at start.
- **Its target and the text follow it**: the invisible 30 px square centred on it, clamped to the surface, now reaches
  25,29 at scale 1 (was 25,25), and the text's first row, below the target and the 6 px gap, starts 35 px down at scale
  1 (was 31; 70 at scale 2, 44 at 1.25), so a 540 px tall surface still has 23 rows of 21 px.
- Tested: the centre's place at scales 1, 1.25, 2 and 3 (x 10·s, y 14·s, further from the top than from the left) and
  the text never starting above the target's bottom and the gap; the hits, clicks and taps at the new place; the grid's
  margins (35, 70); the circle's pixels in native snapshots at scales 1 and 2, hidden and shown. Putting the centre back
  at 10 from the top fails the tests.

Also in 0.22.5 (branch xiu-demos, merged in 0.22.6 with the circle above):

Background schemes, selectable in the shell (the user, 2026-12-03: "lets create a plugin called demos for the terminal,
and they will be different render schemes, that are selectable"), and the first of them, `mystify`, now Mystify's lines
with a stitched soccer ball bouncing in a box behind the window ("a 3d ball bouncing against a cube who is bounded by
the window, show an slight impact grid effect when bouncing, make the ball look like a soccer ball, with good detail,
to include the texture a physical ball has as it works away from the seams it was stiched with"). Two commits: the
interface first (`xiu-scheme`, which plugin-xiu-demos 0.1.0 builds against), then Xiu drawing through it.
- **`xiu-scheme`** (xiu/crates/xiu-scheme): what a scheme implements (`Scheme`: name and description; `init` with the
  device, the queue, the target's format and Xiu's colours; `resize`; `update(dt)`; `prepare`; `draw` into the frame's
  first pass, before the text; `event`, for the pointer later), the `Registry` of the schemes compiled in (the first is
  the default), the `Host` that runs the one chosen, and `Rng` (splitmix64, Mystify's generator: a scheme's state is a
  function of its seed and its steps, natively and in wasm32). The host's clock catches a scheme up to the first
  frame's time (a snapshot's `--time T` is T seconds of motion), then moves it on by no more than 0.1 s a frame, so a
  hidden window, a background tab or `mystify off` pauses the scene instead of making it jump.
- **plugin-xiu-demos** (pcxmac-dev/plugin-xiu-demos, its own repository): xiu-app depends on it at a commit, by git;
  `xiu/Cargo.toml` patches its xiu-scheme (named by a commit of this repository) to the workspace's own crate, so the
  build holds one copy of the trait (the plug-in's DESIGN.md: why, the order of pushes, what changes in both when the
  trait does). Its `mystify`: the lines as before (moved there from `xiu_core::mystify` and `xiu_render::backdrop`,
  compared with this code's numbers), a box whose front face is the window, a Telstar ball drawn per pixel (exact
  spherical panels, seams in darkened grooves crossed by stitches, pillowed panels, pebbled grain away from the seams,
  key, fill and rim lights), perfectly elastic bounces found exactly at any frame rate with the spin taken from each
  touch, and a ring rippling a fine grid on each face hit, drawn back to front with no depth buffer, within WebGL2's
  limits. At 3840x2160 a frame of it takes 0.13 ms against 0.065 ms for one that only clears (Vulkan, an RTX 5090
  Laptop GPU).
- **plugin-xiu-demos 0.1.0, round two** (a third commit: `rev` moved to the plug-in's one squashed commit, its history
  never pushed; the user, with a reference picture: "it should show the padding on the ball, so when it renders its
  not perfectly round, its padded, look for the divots around the stitching", "yes please use real geometry, not just a
  texture", and "the cube that the ball is in is invisible, except on impact the lines that build up the cube are
  brightened, and the brightness is equivalent to the shape a drop of water makes as it impacts"): the ball is
  ray-marched real geometry (pillowed panels, seams in grooves with the stitches in them, a scalloped outline, glossy),
  bouncing at its padded outer radius; the cube draws no edges, its faces' grid of lines (a quarter of the ball's
  diameter apart) lights up only in water-drop waves running out three or four ball diameters from each hit, gone in
  about 1.5 s; the ball is dimmed to 0.55 while text is shown over it (`xiu_demos::set_text_shown`, which an Xiu with
  the overlay calls; this one always shows its text); a GPU that refuses the scheme's pipelines leaves it drawing
  nothing; the plug-in is 0BSD. At 3840x2160 the scheme costs about 0.2 ms a frame more than a clear with Vulkan,
  0.9 ms with OpenGL.
- **Xiu draws through it**: the painter holds the host (xiu-render's `backdrop.rs` is gone, `xiu_core::mystify` keeps
  only the animation's switches); `xiu-app`'s `src/schemes.rs` names the plug-ins; the window and the page hand the
  registry to the renderer (`Renderer::set_schemes`) and its names to the shell, and draw the scheme the shell has
  chosen from the next frame on (`Renderer::set_scheme`). A snapshot has the same schemes, and a typed `scheme set`
  chooses its picture's.
- **The shell's `scheme`**: `scheme` names the scheme drawn, `scheme list` lists them (the one drawn marked),
  `scheme set NAME` draws another for the session (the name as listed, any case; nothing is kept). While the
  animation is off it says so. `help` and `--help` list it; `mystify` is "the animation behind the text" now.
- Checked: 197 Rust tests (12 of them xiu-scheme's), clippy native and wasm32 with `-D warnings`, `cargo check` for
  wasm32, the login's pytest; a snapshot drawn off-screen at 1280x720 with the commands typed, and `--bench` at
  3840x2160: 0.67 ms a frame on average with the scheme against 0.62 ms with `--no-animation` (Vulkan; 1.9% of one
  core against 0.6%), 1.63 ms against 0.76 ms with OpenGL. Not checked: a window on a screen, a browser.

## 0.22.4 (2026-12-03)

The user's ask: "in the upper left hand corner of xiu, have a circle that can be clicked, that enables and disables the
terminal overlay"; then, with a macOS Finder window as the reference: "its the red button, don't worry about animation,
the circle will be 50% closer to the corner also" and "start terminal with overlay disabled by default". Natively and
in a browser alike:
- **Hidden at start** (`xiu_core::overlay::SHOWN_AT_START`): Xiu opens with the terminal overlay off, the grey circle
  and the backdrop alone. The shell starts all the same, so the circle (or the shortcut) shows its banner and prompt as
  they are. Until then nothing typed reaches it (below): natively the input method is off from the window's first
  frame, and in a browser Xiu's textarea is read-only from the start. A reload or a restart starts hidden again.
- **The circle** (`xiu_core::overlay`, drawn by `xiu_render::toggle`): macOS's red close button, a disc 12 logical px
  across with its centre 10 px from the top and 10 px from the left of Xiu's surface (the reference's 20, half as far
  from the corner), scaled by the monitor's scale or the page's devicePixelRatio, always drawn. Red while the shell's
  text is shown (fill #FF5F57, a rim of #E0443E one logical px wide), the same circle in grey while it is hidden (fill
  #D0D0D0, rim #B8B8B8, as macOS draws an inactive window's buttons). No glyph, no animation, no change under the
  pointer. It is tessellated on the CPU into the backdrop's own vertex buffer and pass (after the moving lines), its
  edge anti-aliased by a band one pixel wide whose alpha falls to 0. The text's first row starts below the circle's
  target and a 6 px gap (`xiu_core::grid::margins`: the top margin is 31 px at scale 1 instead of 6; 62 at scale 2),
  so no text is ever drawn under the circle or where a click on it lands, scrolled or not.
- **Clicked or tapped, it shows or hides the terminal overlay**: the banner, the prompt, the scrollback and the cursor
  (`Shell::view` is empty while it is hidden); the animation behind stays. The click and touch target is an invisible
  square 30 logical px across centred on the circle, clamped to the surface (from its corner to 25,25 at scale 1). A
  click toggles when the main button is pressed and released on it (a press that slides off does nothing; another
  button is not the circle's); a tap likewise, one finger at a time. A click elsewhere is not the circle's: the shell
  keeps its focus as before. Over the target the pointer is a hand (winit's cursor natively; in a browser winit sets
  the canvas's CSS cursor from Rust).
- **From the keyboard**: Ctrl+Shift+` (by the physical key left of 1, `KeyboardEvent.code` "Backquote", so whatever
  the layout puts there; a key held does not flicker it; a key an input method has is never it, natively (winit's
  Process key) as in a browser (keyCode 229, "Process"), so on a Japanese keyboard, where that key is 半角/全角, the
  circle does it), and, while the text is shown, the shell's `overlay` command: `overlay off`, `overlay toggle`, or
  alone to switch it (`overlay on` is taken too, but cannot be typed while hidden: the circle and the shortcut are the
  ways back; `help` lists it). Nothing at the prompt uses Ctrl+Shift, and no browser takes the shortcut. In a
  browser it comes through Xiu's textarea (`Typed::ToggleOverlay`, in its place among what was typed); a click or a tap
  on the circle is put behind what the textarea queued too (below).
- **Nothing typed while hidden**: the shell takes no key, text, paste, composition or wheel while its text is hidden
  (`Shell::key`, `paste`, `set_preedit`, `scroll_by` do nothing); natively the input method is turned off, and in a
  browser the textarea is read-only, so it holds no text and a phone's on-screen keyboard closes. Shown again, the
  shell is exactly as it was: the line being typed and its cursor, the scroll, the history. A composition in progress
  when it is hidden is dropped natively (as Enter drops one), so its underline is not left behind; in a browser a click
  or a tap on the circle takes the focus from the textarea at the press, and that blur types the composition into the
  line (0.22.3's rule, as a click anywhere else does), so there the line keeps it.
- **Review fixes** (round 2):
  - A click or a tap on the circle in a browser no longer races the textarea's queue. The page's keys and text wait for
    the next frame while the pointer's events come at once, so the click toggled first: an Enter typed while hidden
    and a click within one frame ran the line once the text was shown again, and a letter typed just before a hiding
    click was lost (the review's Edge cases R4 and R5, 12 of 12 each). Now what was queued is given to the shell first
    and then the overlay toggled (`xiu_core::browser::give_then_toggle`, used by `web_input::toggle`), as natively,
    where events come in their order; the shortcut on the canvas goes the same way. Tested natively, and in Edge: 0 of
    12, with a build that toggles first failing 12 of 12.
  - The textarea's read-only and the native input method follow the overlay through one tested gate
    (`xiu_core::overlay::Follow`: set once, only when it changes). The textarea now follows at once on a click, not at
    the next frame, and shown again by the circle while it has the focus it is focused anew within the click or tap,
    so a phone's keyboard can open at the tap that shows the text (not tried on a phone).
  - `overlay::Outcome` no longer has `taken`, which nothing read; `Toggle::held` says whether a press or a finger that
    began on the circle is held.
  - The check probe's JSON lost a run of spaces from a joined line.
- The state is the window's (or the page's) own and is not kept: the next start, or a reload, starts hidden again.
- `liminal-xiu --snapshot` draws the circle too, and starts hidden as Xiu does (the grey circle, nothing typed reaching
  the shell); `--overlay` shows the text first, as a click on the circle does (the red circle; `--bench` types only
  then), and a typed `overlay off` hides it again.
- Tested natively: a new shell hidden (and nothing typed, pasted, composed or scrolled reaching it, `overlay on`
  included, until it is shown), the circle's size and place and the target's square at scales 1 to 3, the text's top
  (31 at scale 1), hits inside and outside the target, clicks, slides, taps, a second finger, a cancelled touch, the
  hover, the shortcut (natively and from the textarea's keydown), keys, pastes, a composition and the wheel while
  hidden, and the shell restored; the circle's colours and triangles (the fill inside the rim, the rim outside it,
  opaque inside the edge, clear past it). The wasm build was checked in headless Edge with no port at device scales 1
  and 2 (the grey circle and no text at start, typing then changing nothing, a click showing the banner and prompt,
  the red circle's pixels, a click hiding the text again, the shortcut, the command, a tap, a reload starting hidden),
  and `liminal-xiu --snapshot` at scales 1 and 2, hidden and shown, the circle's centre and rim pixels read against the
  colours above.

## 0.22.3 (2026-12-02)

Text that reaches Xiu's textarea in a browser without a `beforeinput` Xiu could take is typed once (the failed-tasks
log's "Xiu in the browser" entry: 0.22.1 read beforeinput, paste and composition events from Rust; these were the
ways still left out). The event logic is tested natively, and the wasm build was checked in headless Edge on a
stand-in page (below); Safari, Firefox and a real OS input method were not tried.
- **A script's value** (`xiu_core::browser::after_input`): a page script that sets the textarea's value and sends a
  plain `input` event, no InputEvent and no `beforeinput` (a form fill done that way), is typed at that event. 0.22.2's `input` listener took only an InputEvent, so a plain Event never reached it and the
  text stayed in the textarea.
- **A `beforeinput` that cannot be cancelled** (some on-screen keyboards' insertText): its text is not taken there
  (`before_input` now takes `cancelable`) but read from the textarea at `input`. 0.22.2 typed such text once, at
  `beforeinput`, and emptied the textarea at `input` without reading it; as 0.22.3 types insertions found at `input`,
  taking that text at `beforeinput` as well would type it twice.
- Insertions not taken at `beforeinput` (insertFromPaste with no `paste` event first, insertFromYank) are read at
  `input` too. Never read there: a composition (isComposing, or between Xiu's own compositionstart and compositionend,
  as WebKit's last `input` of one comes before its end) and its input types, a replacement (an autocorrection), line
  ends and deletions (keys, taken at `beforeinput`), undo, redo and formatting. The textarea is emptied after every
  such event as before. Native builds are unchanged.
- **Typed once, kept track of** (`xiu_core::browser::Textarea`): the text Xiu takes at a `beforeinput` or a `paste` is
  noted as a take, and taken off what the textarea holds at the `input` that follows it, so text that gets there
  although its default was prevented (a browser's or an input method's quirk, a script that sends `input` whatever
  defaultPrevented says) is not typed a second time (while nothing composes: with text held, it is). The take is
  matched by sequence: only an InputEvent of the take's own type (and, for insertText, its data) that comes right after
  it is its follow-up; every other event drops it, but for a `change`, a paste's own `beforeinput` and another take's
  timer, which may come between. A 0 ms timer set at the take drops it too, but that timer can run late (a busy page; a
  hidden one whose timers are throttled), so a script's plain `input` that comes before it (a form fill after a test's
  insertText) is never cut.
- **The composing flag lets go**: besides `compositionend`, it goes down at a `blur`, at a `keydown` no input method
  had (isComposing false, keyCode not 229, key not "Process") and at an `input` no input method sends (a script's plain
  event, a paste, a yank), so a composition that ends with no `compositionend` in the textarea (the focus moved) no
  longer holds the textarea's input up. Both the event's own isComposing and the flag keep an `input` from being typed.
- **A `change` is nobody's input**: a browser sends its own as the focus leaves a field whose value changed (a
  composition's text still there, say), so Xiu types nothing at it and its composing flag stays as it was.
- **Text left in the textarea is typed first** (review 3): text a script left with only a `change`, or with no event,
  is typed before what the next event brings: a key no input method had, a `beforeinput` or `paste` Xiu takes (while
  nothing composes; the textarea is then emptied), an `input`, a `compositionstart`, or a blur. 0.22.3's first fixes
  left it at a composition (its `compositionend` emptied the textarea: the review's demo_d3, "pwd" then 修, typed only
  修) and typed it after a test's insertText or a paste. web_input.rs now reads the textarea's value at
  `beforeinput`, `paste` and `compositionstart`. At a composition's start the textarea is not emptied (that would upset
  the input method): what was typed there is its head, read past until the textarea is next emptied.
- **Held text is typed**: while the flag is up, an insertText with isComposing false (WebKit's commit before
  `compositionend`, or an on-screen keyboard's text with the flag stuck) is held, shown at the cursor and left in the
  textarea; at `compositionend` it is typed before the composed text (once: held text that ends with the composed text
  is taken as WebKit's commit of it), at the next `compositionstart` before the new composition (review 3: so held text
  is never taken for the next composition's commit, the review's demo_d4), and when the flag lets go (a blur, a key, an
  input no input method sends) everything the textarea holds is typed before what came, the held text before a take's
  text that landed after it (the review's demo_d6 typed a paste twice). A composition still in the textarea at a blur is
  typed as committed, as a browser's own field keeps it; a `compositionend` for it right after the blur types nothing
  more.
- **Known gaps** (each shown by a native test of `Textarea::on`): while text is held, a paste or a cancelable
  insertText is typed before the held text; a take whose text lands anyway while text is held is typed twice; an input
  method's text that comes with no `compositionstart` (after a blur let go of the flag while the engine still composes)
  is typed only at its `compositionend`, so a composition kept across a blur is typed twice (the review's demo_d8) and
  text a script left in front of it is lost. Never typed from the textarea, by design: a replacement (its word was typed
  already), line ends and deletions.
- **One state machine for every textarea event** (`Textarea::on`): web_input.rs receives each as a DOM `Event`, reads
  it into plain values (an `input` that is no InputEvent as one with no type, a `change` as nobody's input) and does
  what `on` returns. Its tests run natively, and a native test pins web_input.rs's source to receiving `input` as a
  plain Event, listening to `blur` and setting the take's timer.
- **Checked in headless Edge, with no port**: built for wasm32 with the `probe` feature (web_input.rs: what the
  textarea got and the shell was given, read through the module's `xiuProbe` export; never in build_web.py's build) on
  a stand-in page. Edge was driven over CDP on its process pipes (--remote-debugging-pipe), and the page and the wasm
  were served from memory for a made-up https origin (CDP's Fetch domain), every other request failed. With Edge's
  implicit sign-in, data-protection and media-router features turned off (without them this Edge held two TLS
  connections to a Microsoft address and bound UDP 5353), netstat, read about once a second while the cases ran and
  again after Edge ended, showed no socket of Edge's process tree. Cases: typed keys, Input.insertText, a Japanese
  composition (Input.imeSetComposition), a paste event, form fills (input and change; change alone, then a blur, a
  composition, an insertText, a paste or a key), a composition and typed text at a blur, a hidden page, the flag stuck
  with held text (a blur, a composition, a key after it), and paused timers (CDP virtual time): each typed once, in
  order, 18 of 18. With the logic of review 2's commit, the change-only value before a composition, an insertText or a
  paste is not typed first (before a composition it is lost). An earlier check of review 2 used a loopback page server
  and a debugging port, which the project's rules forbid; it is replaced by this one. In that Edge the hidden page's 0 ms
  timer was not throttled, so the paused timers stand in for a late one.

## 0.22.2 (2026-12-02)

The review of 0.22.1's fixes (its findings judged real, and those judged not real that still held).
- **An input method's keys in WebKit** (`xiu_core::browser::keydown`): keyCode 229 counts as composing too, so the
  Enter or Backspace that ends a composition in Safari (sent after `compositionend`, isComposing false) is the input
  method's and is not also entered.
- **Tab stays in Xiu** in a browser (taken at keydown, nothing typed), as 0.22.0's canvas kept it; with Ctrl, Alt or
  Meta it is the browser's.
- **insertReplacementText is dropped**, not typed: the textarea is kept empty, so a replacement's range means nothing
  there and its text would be added a second time.
- **Limits**: a paste (or a browser's insertText) takes at most 65,536 characters and the prompt's line holds at most
  4,096, each counted in whole graphemes: a cap never splits a cluster (a flag, a decomposed Hangul syllable, an emoji
  joined by ZWJ), so no half of one is typed or joins the text after the cursor; what is past either is not taken and a
  line in the scrollback says so (the line's once until it is entered). A pasted tab becomes spaces to the next of every
  8 columns of its line, not dropped.
- **Rows kept between frames** (`Shell`): the scrollback's rows are wrapped again only when a line is added or the
  scrollback cleared, the prompt's only when it changes, both when the width changes; `resize` to the same size does
  nothing; at the line's end the cursor's place comes from the one wrapping. A frame with nothing changed wraps nothing.
  Where a line dropped from the scrollback's top leaves less to scroll back over, `scrolled` and the next scroll start
  from where the view is. The history keeps its lines in a VecDeque (the oldest dropped without moving the rest).
- **Native Ctrl+V on any layout**: a Latin layout's own V pastes wherever it is (on Dvorak Ctrl with the V key gives k
  and does not paste); where the layout gives no ASCII letter (Cyrillic, Greek) the physical V key with Ctrl alone
  pastes (м).
- **After the renderer fails in a browser** the textarea is removed and its queue emptied: the focus is not held by
  a field whose keys go nowhere.
- **The cache through `PrepareCache::frame`**, which Painter::paint draws every frame through and a test drives: a
  changed text is prepared once, a failed prepare is tried at the next frame. `Painter::paint` says whether it
  prepared.
- **The bench is what a window does**: each frame asks the shell to resize and for its view, and a character is
  typed every 10 frames, so the prepared path is measured too; it prints how many frames prepared the text, and says
  the CPU figure is counted in the OS's steps (on Windows the clock's tick, 15.6 ms by default: 0.16% of one core over
  10 s). The CPU time is not read on Linux yet (frame times only).

## 0.22.1 (2026-12-02)

Typing in a browser beyond key presses, pasting, and the text no longer prepared every frame (the review of the live
0.22.0: real key presses typed in a browser, but text inserted without them, a paste or an input method, never reached
the shell).
- **A textarea of Xiu's own in a browser** (xiu-app's `web_input.rs`, xiu-core's `browser`): made from Rust beside the
  canvas, out of sight and put at the cursor (for an input method's candidates), it holds the keyboard's focus; a
  click or a Tab on the canvas gives it the focus. Its events are read in Rust closures through web-sys, so the page
  still has no script of its own. `keydown` takes only the keys that type nothing (Enter, Backspace, Delete, the
  arrows, Home, End, PageUp, PageDown; not with Ctrl, Alt or Meta, not while composing) and prevents their default;
  `beforeinput` takes inserted text (a key's character, `insertText`, an on-screen keyboard), line breaks and
  deletions and prevents its default, so a key press is typed once; `paste` reads the clipboard's text;
  `compositionupdate` shows the composition underlined and `compositionend` types it. What comes is queued and given
  to the shell at the next frame.
- **Pasting** (`Shell::paste`): each complete line typed and entered, the last line without a line end left typed at
  the prompt; `\r\n`, `\n` and `\r` all end a line; an `exit` among the lines ends it there. Natively Ctrl+V and
  Shift+Insert paste the system clipboard's text (arboard 3, text only).
- **The text prepared only when it changes** (xiu-render's `PrepareCache`): glyphon lays out and uploads the text only
  when the view (text, cursor, underlines, scroll), the surface's size or the scale changed; a frame drawn for the
  animation alone draws the text prepared before, and the atlas is trimmed only after a prepare. Measured natively
  off-screen with the new `--snapshot ... --bench SECONDS` (frames for that long at 60 a second; the process's CPU time
  and each frame's times printed), 1280x720, a screenful of text, the animation on, 10 s each, two rounds: 0.16 to 0.20
  ms of CPU a frame against 0.22 to 0.24 ms when the text was prepared every frame; the process's CPU over the 10 s read
  0.0 to 3.6% of one core either way (Windows counts it in 15.6 ms steps, too coarse to tell them apart). In headless
  Edge with WebGPU (Performance.getMetrics over 10 s, a screenful of text): the main thread busy 2.8 to 3.1% of the time
  against 3.5 to 3.6% before, its script 1.6 to 1.7% against 2.2 to 2.3%.

## 0.22.0 (2026-12-02)

Liminal Xiu is a text shell, run from a terminal or opened in a browser (the user, 2026-12-02: "I should be able to run
xiu in terminal or browser when I check later").
- **The shell** (xiu-core's `shell`, `line`, `text`, `grid`; pure Rust, tested without a window): the first line is
  "Liminal 修 <version> · <renderer>" (Vulkan, OpenGL, WebGPU or WebGL), then the prompt `λ `. Typed text (UTF-8; an
  input method's composition shown underlined at the cursor, then typed), Backspace and Delete by grapheme (修, an
  accented letter, a flag: never half of one), Left/Right, Home/End, Enter; Up/Down through the lines entered (1000
  kept, the line being typed given back); a scrollback of 5000 lines that the wheel and PageUp/PageDown scroll; a
  visible block cursor. Wide characters take two columns, wrapping never splits a grapheme, and one that does not fit at
  a row's end starts the next. Commands: `help`, `clear`, `echo`, `backend`, `version`, `whoami` (the OS account:
  GetUserNameW on Windows; `browser` in a browser), `mystify` (below), `exit` (closes the window cleanly, its place
  kept; in a browser it closes the session and the page stays); anything else gets one line.
- **Its text on the surface** (xiu-render's `paint`, `glyphs`, `fonts`, `canvas`): glyphon 0.12 (made for wgpu 30) draws
  every cell as a custom glyph, a box of one or two cells in which the grapheme is drawn centred on the baseline, so
  each character lands on the grid whatever font it came from. Natively the glyphs come from the system's fonts through
  cosmic-text: Cascadia Mono or Consolas (DejaVu Sans Mono, Noto Sans Mono or Liberation Mono on Linux), and for what
  they lack cosmic-text's fallback (Microsoft YaHei UI or Yu Gothic for CJK on Windows, Noto Sans CJK on Linux); a
  character no font has is a hollow box. In a browser the browser draws each glyph with its own fonts on an
  OffscreenCanvas kept in memory (`willReadFrequently`: read back from the GPU, the first frame never came while WebGPU
  held it, in headless Edge), called from Rust through web-sys. The text is 16 px at scale 1, scaled to the monitor's
  DPI (the browser's devicePixelRatio) and drawn again when it changes, a change while the browser's renderer was still
  starting included. The surface takes a non-sRGB 8-bit format where it is offered (the text blended as a terminal
  blends it) and stays within the device's largest texture.
- **The animation behind the text** (xiu-core's `mystify`, xiu-render's `backdrop`; the user, 2026-12-02: "a animation
  like the windows screensaver mystify running in the background of a terminal"): Xiu's own take on that style, nothing
  of Windows' copied. Three closed polygons of four corners, each corner with its own velocity, bounce off the surface's
  edges; each trails six fading copies; each one's colour turns through the hues in 24 s. The motion is a closed form of
  the time and a fixed seed (a bounce is a triangle wave), so its speed is the same at any frame rate and a frame can be
  drawn for any time. Thin quads built on the CPU, drawn by a pipeline of its own in a background pass before the text's
  pass, with brightness and alpha capped so the text stays easy to read. The same natively (Vulkan, OpenGL) and in a
  browser (WebGPU, WebGL). While it runs each presented frame asks for the next, paced by vsync (in a browser winit's
  redraw, requestAnimationFrame); minimised, occluded or failing, nothing more is drawn, as before. On by default:
  `mystify` (on, off, or alone to switch) in the shell, `--no-animation` on the command line, `?animation=off` in a
  browser; a snapshot draws it as it is `--time SECONDS` in (2 unless said).
- **From a terminal:** `liminal-xiu` opens the window; `--version` and `--help` print and end with 0, a release build on
  Windows attaching to the console of the terminal it was started from when its output goes nowhere
  (AttachConsole(ATTACH_PARENT_PROCESS)); a command line it cannot read is said and ends with 64. `--snapshot FILE.png
  [--size WxH] [--scale S] [--type TEXT]...` draws the shell off-screen with the same renderers in the same order and
  the same painter, each `--type` typed and entered, and writes a PNG: no window, nothing kept. `cargo install --path
  xiu/crates/xiu-app --locked` installs it to `~/.cargo/bin`.
- **In a browser:** the same app for wasm32-unknown-unknown (winit's web backend; wgpu's `webgpu` and `webgl` features
  on that target only, Vulkan and OpenGL natively), WebGPU first and WebGL when the browser gives no WebGPU adapter
  (asked before any surface is made, so the canvas is still free for WebGL); `?backend=webgl|webgpu` narrows it for
  checks, and `?log=debug` logs each frame to the browser's console. `xiu/build_web.py` (Python; no npm) builds it,
  checks that the wasm-bindgen CLI is the version Cargo.lock holds (refusing another before anything is built), binds it
  and writes the loader and the app beside the committed page in `src/liminal_login/static/xiu/` (both built files
  ignored by git). The page is a full-window canvas with no script of its own: the loader is the only JavaScript, and
  build_web.py appends the one call that starts Xiu to it.
- **The login serves it at GET /xiu/** (xiu.py; a row in its route table, so its Internal API lists it), public as the
  sign-in page is, at this machine only as every path: the page, the loader, the app and the stylesheet, by their exact
  names as the folder holds them (no path, no encoded character, no other case of a name, no other kind of file: 404),
  each with its own type (application/wasm, text/javascript) and the frame's headers, and a strict
  Content-Security-Policy: scripts from the page's origin only, never inline, and WebAssembly (`'wasm-unsafe-eval'`).
  These paths are the only ones that carry a Content-Security-Policy: the login's other pages send none (one for the
  whole site is a separate change). No other path reaches the folder through the frame's static files (`/Xiu/...` on
  Windows, `/./xiu/...`: 404, the review's find). `/xiu` is sent to `/xiu/`. Held by an app, the login answers it at
  that app's `/login/xiu/`. The frame's handler is extended by a subclass the login puts on its server as it starts (and
  on the handler made for it when an app holds it): a request for /xiu/ in the first instant after the server starts is
  answered by the frame (404).
- **CI:** an `xiu-web` job builds the wasm target (clippy -D warnings for wasm32), installs the locked wasm-bindgen CLI,
  runs build_web.py and fails unless the page, the loader (with its start) and the app are there, beside the Windows and
  Ubuntu `xiu` jobs; an `xiu-msrv` job checks the workspace with the Rust its `rust-version` names.
- **Rust 1.89 or newer** (the workspace's `rust-version`, raised from 1.88): cosmic-text 0.19, which glyphon 0.12
  brings, needs 1.89, the newest floor of any crate in the locked graph.
- **The review's fixes:** a combining mark typed first (it joins the prompt's trailing space) no longer sends the cursor
  to the line's end: it is drawn where the next insert lands; a devicePixelRatio change while the browser's renderer was
  starting is no longer lost; the CI step that checks the built page fails when a file is missing.
- **Fixed on the way:** the message after 30 first frames not drawn held a run of spaces (a line break in its text); the
  package's `__version__` still said 0.20.5 (a test now holds it, pyproject's and the Cargo workspace's to one number).
- Not in this release: an input method in a browser (winit 0.30's web backend gives none); pasting; Linux's window (next
  week, as planned).

## 0.21.0 (2026-12-02)

The login app is renamed Liminal Xiu, and Xiu's own program starts: its first window (D10, O3·T5, O12).
- **The re-review's last points**: the first frame is tried again only once its retry time has come (other wakes while
  the window opens no longer use up the tries); a resize or the window being seen again starts the redraw retries
  over; the give-up message counts the tries as made; pyproject's description is split under 120 characters; the
  README's install lines say to uninstall liminal-login first in a venv that still has it.
- **The distribution is liminal-xiu** (pyproject.toml; it was liminal-login): the GitHub repository was renamed
  pcxmac-dev/liminal-xiu on 2026-12-01 and its package follows. The Python module `liminal_login`, the `liminal-login`
  command, the LiminalLogin task and port 8795 keep their names until T26, so nothing that starts or asks the login
  changes. The README opens as Liminal Xiu's.
- **Dependents must name liminal-xiu.** pip takes a package's name from its own metadata and refuses a requirement or
  a direct reference by another, so `liminal-login @ git+...` and `liminal-login>=...` no longer install it. The
  charts app's `login` extra (liminal-charts 0.2.20) and plugin-login-datastore's `dev` extra and CI (0.2.1) name
  `liminal-xiu` from https://github.com/pcxmac-dev/liminal-xiu; no other repository named the distribution. An
  existing virtual environment that holds liminal-login: `pip uninstall liminal-login`, then
  `pip install -e <this repository>` (both install the same `liminal_login` module and `liminal-login` command, so
  the old one goes first).
- **A Rust workspace in xiu/**, beside the Python app in src/ (which Xiu replaces in time): `xiu-core` (the window's
  logic, without a window), `xiu-render` (wgpu 30, built with its Vulkan and OpenGL backends only) and `xiu-app` (the
  executable `liminal-xiu`, winit 0.30). Double-clicked on Windows, it opens "Liminal 修", a black surface that fills
  the window and is redrawn at each resize, per-monitor DPI aware (v2). It draws with Vulkan, or OpenGL when no Vulkan
  adapter or surface works, and names which, with the adapter, in its title; with neither, a message box says so and
  it exits non-zero. Keyboard, pointer, wheel, resize, focus and close go through winit (logged at debug); closing
  ends it cleanly.
- **Where it opens:** where it was last left, maximised or not, while that is still at least half on a connected
  monitor's work area; otherwise 2/3 of the work area of the monitor it opens on (the taskbar excluded), centred,
  never under 640x400 at that monitor's scale. The OS's frame (borders, title bar) is measured for the monitor the
  window is placed on, at its DPI (AdjustWindowRectExForDpi on Windows), and the place keeps the DPI it was measured
  at: a monitor whose scale was changed since gets the window back at the same size as seen. A window left maximised
  is kept maximised, also when it was minimised from maximised before it was closed. The place is kept per OS
  account, whole or not at all: on Windows the one string value `place` (`x,y,w,h,maximised,dpi`) under
  `HKCU\Software\Liminal\Xiu`, written by one call; the XDG state folder's `window.toml` on Linux, or the folder
  `LIMINAL_XIU_STATE` names (for checks), written beside and renamed over. A partial or mixed place is refused, and
  the window opens afresh.
- **On the screen only once drawn:** the window is made hidden (and cloaked on Windows), placed, maximised if it was
  left so (shown to the OS only while cloaked, so its first frame is drawn at the maximised size and nothing jumps),
  and put on the screen once a black frame was presented, tried again every 16 ms until then (after 30 misses a
  message box says so and it exits non-zero). A frame not presented is never dropped silently: a surface out of
  date or lost is reconfigured and asked once more, a timeout asked once more, and otherwise a redraw is asked for
  (when the window can be seen again, if it is covered), up to 30 in a row. Nothing is drawn while the window is
  minimised or has no size.
- **CI:** a `xiu` job on Windows and Ubuntu runs cargo fmt --check, clippy (-D warnings), build and test; the Python
  jobs are unchanged. The Rust tests open no window and start no process: the place is kept through a trait with an
  in-memory stand-in, and in a temporary folder through `LIMINAL_XIU_STATE`.
- Linux's window (Wayland, X11) and the message box there come next week.
- **liminal-net is not a dependency yet:** it joins when Xiu first talks to another node. This is the main session's
  pick under the user's D11 (the node network comes in with the first node-to-node call), not a step left out.

## 0.20.5 (2026-12-01)

No test asks this PC's running apps anything, nor keeps anything in the user's environment (Monday list item 12:
tests that reach the user's real environment). Tests only: the login's own code did not change.
- **The apps' ports answer nothing in a test** (tests/conftest.py, `_not_this_machines_apps`): `status` with no
  --port asks whether something answers at the login's own port (cli.cmd_status through liminal_libs.web.listening:
  a connection to 127.0.0.1:8795), which on this PC is the user's running login. Two tests did so
  (`test_a_user_is_added_with_the_password_typed_hidden`, `--for integrator status`, and
  `test_a_test_message_goes_through_the_mail_account_or_says_why_not`, `status`): read only, but what they saw hung
  on whether the user's login ran. In a test nothing answers at the apps' ports (8765 to 8795, and 9765 to 9795 for
  the WSL suite), said without asking.
- **A new test** (`test_the_status_never_asks_this_pcs_running_login`): a connection to one of those ports is noted
  and refused, and `status` with no --port makes none; without the guard it makes one and the test fails.
- **The mail account's settings a test keeps stay in the process** (tests/conftest.py,
  `_nothing_kept_in_this_users_environment` and `_nothing_kept_in_this_users_credentials`, every test; the platform's
  suite has had the first since 2026-11-26): `mail setup` and `mail dkim init` keep the account's settings as the
  user's environment variables (on Windows the Environment key in the registry) and its password in the user's
  Credential Manager, and their tests stood in for both, each its own. In any test both are now kept in this process
  and gone at its end; off Windows nothing changes. No test was found writing either on 2026-12-01; the guards keep
  it so for the tests to come. Their test (`test_the_mail_accounts_settings_a_test_keeps_stay_in_the_process`)
  refuses the registry's and the Credential Manager's own ways in itself, so nothing is written either way; without
  either guard it fails.

## 0.20.4 (2026-12-01)

A tab left at the sign-in card moves on once you sign in on another tab (Monday list item 11, a gap the live checks of
2026-11-26 found). The page drew the sign-in once, from the login's status as it opened, and asked nothing after: a
second tab, of the login or of an app that inherits it (its sign-in holds this page in a frame), stayed on the card
after a sign-in in the first, until reloaded.

- While the sign-in is drawn and the tab is shown, the page asks the login's status (`GET api/status`) as the tab is
  shown again, as it gets the focus, and every 30 s; a hidden tab asks nothing. Signed in: the page is drawn again,
  and an app's page holding it is told, as after a sign-in in it, and opens the app. Still signed out: nothing is
  drawn again, so what you typed stays. A sign-up under way is left as it is.
- Tests: tests/test_signed_in_elsewhere.py (the script's text: what it asks and when, the sign-in drawn as what it
  watches for). The script ran on stand-ins in headless Edge (a stand-in login answering signed out, then signed in).

## 0.20.3 (2026-11-27)

A password change is no longer an unthrottled password oracle (item 14's review, A6; a security fix). Someone holding a
session, a browser left signed in, could `PUT /api/me/password` with guesses of the current password without end: each
wrong one was answered 400 at once, never counted, with no failure delay, and its key was derived beside any number of
others (scrypt, 32 MB each).
- The current password is checked as a sign-in's password is: counted for the user's name and from where it came, in
  the same counts as the failed sign-ins (10 for a name, 30 from an address, within 15 minutes), before its key is
  derived. Past either limit the change is answered 429 with Retry-After at once ("too many wrong passwords or failed
  sign-ins"), the right password too, and a sign-in for the name waits with it, as after failed sign-ins. A front's
  are counted apart from the machine's own, as they are for sign-ins.
- Its keys (the current password's, then the new one's) are derived behind the gate a sign-in's are, four at once from
  each place.
- A try is taken back unless its current password was wrong: a change made, or a new password refused (too short).
  A wrong one stays counted, waits the failure delay, and is answered 400 as before.
- Tests: tests/test_throttle.py (the counts, the 429 before any key is derived, the gate by its order).

## 0.20.2 (2026-11-26)

The right-hand menu by the library's page standard (Monday list item 31; liminal-libs 1.105.0's docs/PAGES.md and
side.js): the view picked in the list (your account, a plugin, Codebase, This app) at the panel's top, and the row
picked in the middle told in full under it.
- Your account: your store's facts on top; a pair picked is told by its name, its kind, its label, when it was kept and
  which plugins here ask for it. Never its value: the pick is made of what the page was given, not of its cells, so a
  value revealed in its row stays there. A pair a plugin asks for is told by its plugin, its variable and whether it is
  kept.
- A plugin's tables: a row told by the table's `details` where the plugin gives them, else by its cells.
- A row told by its cells stays the pick when its tab is drawn again (an act answered, its tab clicked): told anew
  from the row drawn now under its key, marked no longer shown only when no row carries the key.
- Codebase: the side on top, the repository picked under it.
- A library without side.js (before 1.105.0): the side drawn whole, as before. No route changed.

## 0.20.1 (2026-11-26)

The login's own External and Internal API (Monday list item 17; the user, 2026-11-16: "for all apps, and all plugins,
there should be an external api tab, and an internal api tab, the internal api is for interfaces the plugin shares with
the rest of the app, the external should be all the SDKs/APIs the plugin associates with"; 2026-11-17: "all plugins all
apps"). Its plugins have had theirs since 0.18.0; the login itself now has its own two, as the platform has.
- "This app", the last entry of the page's list after Codebase, with External API and Internal API beside its title.
  It is drawn for the same people as Codebase, one of the login's own users signed in to a local login, and never in
  another app's page. Each tab is asked only while it is shown, at `api/app/apis` (relative: under another app's
  /login/ it is the login's own). A login from before answers the frame's defaults: the page says to restart it.
- `GET /api/app/apis` without `?plugin=` answers 401 to nobody signed in, 403 to a user of another login and on a
  domain's login (its users are anyone who signs up), as `GET /api/codebase` does. With `?plugin=NAME`, a plugin's two
  views now ask a session, as `GET /api/login-plugins` does (the user, 2026-11-26: "A signed-in session"): 401 to
  nobody signed in, answered to any signed-in user (a user of another login too). Until now anyone at this machine
  could read them.
- Its Internal API lists its own routes first (routes.py: the 20 it answers, then the frame's three it narrows), the
  frame's after them; the apps it reaches (the app it is run for, at its address; other domains' logins, over https);
  what its code calls and reads on its plugins (page, change, place, gives, tab; their names, titles, tabs and icon);
  and a few words on how it is held and where its users are.
- Its External API (apis.py) is the cards of what its own code associates with: SQLite through Python's sqlite3, its
  users and vaults; nslookup, a domain's mail record; Docker, `liminal-login server`'s mail server container; git, its
  Codebase, each address one already read for a card that landed before, with that card's day; and, read on their
  makers' pages on 2026-11-26 (the user's yes, "Yes, read them"): SMTP submission through smtplib and IMAP through
  imaplib (the library's mail.py and mailbox.py: sign-up codes, `mail test`, `mail check`), AES-GCM and scrypt (the
  vaults' seal, crypto.py), DKIM (`mail dkim`), Caddy (docker/'s https front) and Windows' Credential Manager (`mail
  setup`'s passwords).
- Tests: tests/test_routes.py (the rows held to app.py), tests/test_api_views.py (who is answered, the cards, no other
  module naming an outside host, what it calls on its plugins held to app.py, the page's lines).

## 0.20.0 (2026-11-25)

The remote login in Docker no longer lets in, as its admin, anyone who reaches it: LOG-C1 of the independent review
(checked 2026-11-23, rated high; the user, 2026-11-23: "The two high ones"; with liminal-libs 1.98.0, the floor now).
docker/compose.yaml published the front's port on every interface. The front, Caddy in the login's own network,
connects from 127.0.0.1 and handed every request on as `Host: 127.0.0.1:8795` with no Origin, and the container's
login was local (`scope = file:///data`). So `POST /api/sign-in/secret` signed anyone in as `secret`, the admin, or
as `default`, with no password; `POST /api/users` made accounts without a session; and the session cookie had no
Secure flag. On this machine, without a front, the ways in are as they were: the secret user and `default` come in by
their names, and the page's Sign up makes an account on a local login.
- The container's login is a domain's, the https host its front answers at: docker/liminal-login.cfg says
  `scope = https://localhost`, and compose.yaml says the host once, over that line
  (`LIMINAL_LOGIN_SCOPE: "https://${LIMINAL_REMOTE_HOST:-localhost}"`). A domain's login has no user without a
  password. Its users are kept by domain (the volume's `login/<host>/`): a container made from the recipe before
  this kept them in `login/` itself, and starts here without them.
- LIMINAL_LOGIN_SCOPE is the command line's alone (the user, 2026-11-24). `liminal-login`'s commands read it in one
  place (`cli._scope`, `cli.scoped`): `serve` and `user` in the same folder, `status`, `mail check` and `server` of
  the same login, `mail dkim`'s key in the same folder; `mail setup` writes the file's own scope back. A login made in
  code never reads it, so a variable left set on a machine cannot turn the login an app holds (the platform's, the
  charts') into a domain's, with other users in another folder.
- A domain's login makes no account without a session or a mailed code, not even its first. `POST /api/users` answers
  403 with how the first user is made (`liminal-login user add NAME` at its machine; in Docker `docker compose exec
  login liminal-login user add NAME`) and 401 once it has users. Until now a domain's login without an email server
  made its first account for whoever asked first. The page's Sign up says why instead of drawing the form, and
  `user list` with no users yet no longer names the page's first visit there.
- Only at the login's own machine: a sign-in without a password (`POST /api/sign-in/secret`; another login's secret
  user, asked there, too) and an account made without a session on a local login are refused (403) unless the request
  was sent from this machine itself and not handed on by a front (liminal-libs' `web.from_this_machine`: a loopback
  peer, no X-Liminal-Front and, as a net under the mark, no X-Forwarded-For or X-Forwarded-Proto). The front marks
  every request it hands on (docker/Caddyfile: `header_up X-Liminal-Front 1`). A page here, a program here, an app's
  front passing a page's request on and a login an app holds are answered as before.
- Secure behind TLS: when the front says the browser came over https (X-Forwarded-Proto), every cookie the login sets
  or clears is Secure.
- Published on this machine alone unless said: compose.yaml's port is
  `${LIMINAL_REMOTE_BIND:-127.0.0.1}:${LIMINAL_REMOTE_PORT:-8443}:8443`, and `LIMINAL_REMOTE_BIND` names a wider
  address (`0.0.0.0`, or one of the machine's).
- Sign-ins with a password are throttled (throttle.py; the user, 2026-11-24: it stays as built). After 10 wrong
  passwords for one name, or 30 from one address, within 15 minutes, the next from there or for that name is answered
  429 with Retry-After, before any key is derived or another login is asked, until the oldest is 15 minutes old.
  Counted in memory (a restart forgets), in at most 4096 counters; this machine's own counted too, apart from those of
  what a front hands on; a wrong password at another login (name@their.domain) counted here as well. The secret user
  and `default`, in without a password, never wait. `LoginApp(throttle=...)` takes one of a test's own.
- The README has the deploy steps (LIMINAL_REMOTE_HOST, LIMINAL_REMOTE_PORT, LIMINAL_REMOTE_BIND, the first user, how
  sign-up by email is opened and what that means), what a front of one's own must set (the mark, and nginx's lines in
  full), and its lines on the first user say what is now so.
- What changes here once the login is started again: ten wrong passwords for a name at this machine, or thirty in
  all, make the next sign-ins with a password wait up to 15 minutes; a domain's login without an email server takes its
  first user from `liminal-login user add NAME`, not from the page; a name typed with an address after its @
  (name@http://...) is refused; and a request that carries X-Forwarded-For or X-Forwarded-Proto is no longer at the
  machine (liminal-libs 1.98.0: a browser behind something that adds them loses the secret user's way in).

Reviewed before landing: three lenses (security, what it breaks, whether the tests can fail), each finding put to a
second check. Eighteen held, thirteen of them distinct. Through the recipe's own front none reopened a way in without a
password; one, the library's, was about a front set up without the mark (liminal-libs 1.98.0's net under it). The
throttle's numbers and where they apply are as built. Put right here:
- The limits hold for sign-ins sent together. A failed sign-in was counted only once its key had been derived, so the
  sign-ins of a burst each found nothing counted yet and every one was tried: 200 passwords for one name where 10
  were meant, and again every 15 minutes. A try is now counted before its key is derived, in the same hold of the lock
  that asks whether it must wait, and taken back unless the name or the password was wrong (`Throttle.tried`,
  `forget`). Made one after another, sign-ins are answered as before.
- The keys derived at once are bounded (`Throttle.deriving`, `AT_ONCE`): four from a front and four from this
  machine, the others waiting their turn, so a burst cannot take the machine's memory (32 MB a key) and, with the
  process, the counts. The secret user's way in asks for no turn.
- A user of another login is counted once, however their domain is typed. `ada@remote.test.` and ` ada @ remote.test`
  were names of their own to count, as often as wanted, though their login is asked for the same user.
- A host typed in a name is a domain, never an address (`LoginApp.remote_url`). `name@http://127.0.0.1:8795`, typed
  through a front, had the login ask itself over http as a program at its own machine: the try was counted as the
  machine's own, so whoever reached the front had the machine's tries beside the front's and could make every sign-in
  with a password at the machine wait. An address is taken from `[remotes]` alone; typed with a scheme it is answered
  400, and nothing is asked or counted.
- The page's Sign in form goes on to the way in without a password after a 429 as after a 401 (login.js). It stopped
  there, so the secret user and `default`, typed with anything in the password box, were told to wait once their
  name's ten or the machine's thirty had failed, though the login would let them in at once.
- A liminal-libs older than the one it needs is said in words (`LIBS_FLOOR`, 503 from every route). The floor is
  pip's to check, and an editable install made without its dependencies runs whatever its checkouts hold: every
  sign-in answered 500 with the reason in the log alone. The library is to be landed, pulled and pushed before this.
- The README gives nginx its lines in full. Its one line set the mark alone, and nginx writes no X-Forwarded-For or
  X-Forwarded-Proto of its own and hands a client's on: the counts then went by an address the client wrote, and the
  cookie was not Secure.
- Three tests that could not fail: a second published port beside the first is now seen (the whole list under
  `ports:` read as text; the PyYAML half runs nowhere PyYAML is not installed, which is here and in CI); the frame's
  refusals behind the front are asked of a route that answers a front's own page; and `serve` itself is run with the
  scope said, not rebuilt by hand.

Its last check (2026-11-25) found one more, rated medium, closed here before landing (the user, the same day: "Closed
unless turned on", and wrong codes to count toward the sign-in throttle). Made a domain's so that it has no user
without a password, the container took sign-ups by a mailed code as soon as its host had a mail record (MX), with
nothing else set: a domain's login with no `[mail]` sends direct, and its sign-up routes had no mark, gate or count.
The six-digit code could be guessed, five tries with each code and a new code at once after the fifth: an account
with no session and no mailbox.
- Sign-up by email has a switch, `signup = open` or `signup = closed` under the file's `[login]`, and the recipe ships
  closed: docker/liminal-login.cfg says `signup = closed`, and compose.yaml says `LIMINAL_LOGIN_SIGNUP: "closed"` for a
  copy of that file from before the line. Closed, the status and every step of a sign-up (`/api/signup`, `resend`,
  `verify`, `complete`: 503) say how it is opened, through the front and at the machine, whatever mail record the host
  has, and no mail record is asked for. A deployer opens it with `signup = open` in the file, which is over
  compose.yaml's word; the README's Docker steps say how, and what it means. The variable only closes, whatever it
  says, and is the command line's alone, as LIMINAL_LOGIN_SCOPE is: `serve` reads it (`cli.signup_told`) and hands it
  to the login it makes (`LoginApp(signup=...)`), and a login made in code never reads it. A word in the file that is
  neither closes, and the page says so; `serve`'s first line says closed too.
- What a login with no such line does: as it did, a domain's taking sign-ups when it has an email server (the user,
  2026-11-06), unless its command line was told closed. Why not closed everywhere: a domain's login set up by hand
  (`init`, `mail setup`) was tied to its mail server so that its users sign up, and `init` says so as it writes the
  file; closed at an update, it would stop taking the sign-ups its owner asked for, and the answer of 2026-11-25 is
  about the recipe. The container gets its default from compose.yaml, so an older file there is closed too. The
  other reading, every domain's login closed until its file says open, is put to you below.
- The logins on this machine are local: no sign-up by email before or after, and they read neither the line nor the
  variable. Their page and their ways in are as they were. Of a sign-up's routes, which only ever refuse there,
  `resend` and `verify` answer 429 like a sign-in where the caller is already held back for failed sign-ins.
- `mail setup` keeps the line. It writes the file back through the library's Scope, which knows no such line, so a
  `closed` its owner wrote would have gone with the next `mail setup`, and the login taken sign-ups again.
- A sign-up's wrong codes count in the throttle, in the counts of the wrong passwords and with their numbers: by the
  address they came from (the machine's own apart from a front's) and by the email the code was mailed to. Past
  either, a code typed is answered 429 with Retry-After before it is looked at; it is counted before it is compared
  and taken back unless it was wrong. While an email or an address waits no new code is sent for it either
  (`/api/signup`, `/api/signup/resend`: 429, nothing mailed), so a new code gives no tries back.
- A code whose five tries are spent keeps its sign-up (users.py: `WrongCode`, `_refuse_again`). The sign-up was
  dropped at the fifth wrong code and the next begun at once: five more tries, and a second message inside the
  minute. Now the code is compared no more, the right one neither, and the next goes out no sooner than a minute
  after that last try, however late it came (the row's `sent_at` is moved there, and the row lives that minute at the
  least; no column is added). A sign-up already verified is no longer wiped by wrong codes sent after it. The page
  keeps the sign-up, and its "Send it again" works once the minute is over (what is said no longer holds the words on
  which the page let the sign-up go).
- The secret user and `default` are as they were: their way in asks nothing of this.

Said, and left as they are, each put to you (the first three are the throttle's, which stays as built):
- More names and addresses failing within 15 minutes than there are counters (4096) make the oldest counts forgotten.
  With the limits holding for bursts that takes about 133 addresses kept up. Never dropping a live counter would make
  a flood hold back the sign-ins of everyone new instead.
- An account's email, typed in place of its name, is counted apart: 20 tries for an account that has one. Counted
  together, whoever spent a name's ten would learn which address is its account's, and its owner could no longer come
  in by the other.
- Where every client reaches the front from one address (the port published on 127.0.0.1, Docker Desktop, rootless
  Docker, an engine inside WSL reached from Windows, a tunnel on the host), the 30 from one address are everyone's
  together. The README's Docker steps and the comments in docker/ say so. Not seen in Docker: none is on this machine.
- `status`, `mail check`, `server` and `mail dkim`'s folder read LIMINAL_LOGIN_SCOPE as `serve` and `user` do. The
  answer of 2026-11-24 named `serve` and `user`: with the variable left set in a shell, `mail check` checks and mails
  the admin of the variable's domain. Inside the container `status` and `mail check` have to read it to speak of the
  login served.

Answered 2026-11-25: these four stay as they are, and every command of `liminal-login` reads LIMINAL_LOGIN_SCOPE while
no login an app holds does. From the last check's fix, put to you the same way:
- Whether every domain's login should be closed until its file says `signup = open`, not the container's alone. As
  built, one made by hand with no `signup` line takes sign-ups when its domain has an email server, as it did, and its
  owner closes it with `signup = closed`.
- With sign-up open, wrong codes are a second way to an address's thirty: where every client reaches the front from
  one address, thirty of them make every sign-in with a password through it wait, as thirty wrong passwords do. That
  is the one count asked for; counted apart, an address would have thirty wrong codes beside its thirty wrong
  passwords.
- The library's Scope keeps no `signup` line (of the library, only the headers its fronts pass back were to change
  for this): the login reads the file itself, `init` writes no such line, and `status` does not say whether sign-up is
  open (the page, `/api/status` and `serve`'s first line do).

Tests: tests/test_docker_files.py (3 tests became 14: the files as text, the front's requests and this machine's
against the app, the container's login as `serve` makes it with its first user from `user add`, the scope said to the
command line and never read by a login made in code or held by an app; the recipe as shipped taking no sign-up by
email on a host with a mail record, the file's line opening it, a copy of the file from before the line closed by
compose.yaml's word, each on the login `serve` itself makes), tests/test_throttle.py (11: the counts, a try counted
and taken back, sign-ins sent together and the keys derived at once by their order, another login's user, a host
typed as an address; wrong codes by the address and by the email, a new code giving no tries back, codes typed
together by their order), tests/test_signup.py (the switch's words, and a spent code keeping its sign-up),
tests/test_cli.py (`mail setup` keeping the line) and, in tests/test_app.py, the page's line after a 429 and a
library older than the floor. No message is sent and no name looked up: the mailer and the mail record are stand-ins.

## 0.19.0 (2026-11-25)

Where the users are as a preference, and a local fallback (the user, 2026-11-25: "sqlite for now, but the user
preferences should allow for selecting which kind of database, and it's location (URL) file:// too"; "if the
preference is not locatable, allow for a local fallback, but the location is selectable, ~/app/.data (perhaps)"; with
plugin-login-datastore 0.2.0):
- A plugin's place may be a kind and a location (`pointer`: `kind`, `url`) and may be its fallback folder
  (`pointer.fallback`, with a `note` of why): the note is said in the log before where the users are read from, and the
  status's `place` says `fallback` and the note. The status's pointer leaves out the location (`url`): no file is named
  to someone not signed in.
- A place whose users file cannot be opened at a start (its folder cannot be made, the file is not a database) leaves
  the login on its own folder, said in the log, the status and on the plugin's page, where it stopped the start before.
- A place a plugin refuses at a start is said by what it kept without its location: 0.18.0's engine:instance, or
  "a preferred <kind> location" (the datastore's of a kind it no longer keeps: its own folder, no fallback).
- A plugin's pick may have options shown but not to be picked (`disabled`: the kinds not supported yet).
- A preferred location kept by a plugin that is not installed here (the datastore's `store`) leaves the login on its
  own folder, said, as 0.18.0's `pointer` did.
- A plugin's tab may hold forms (`forms`: a title, a note, its fields, text or a pick, its button and its question):
  asked on the page as a row's change is, the form's question then the login's own second one, each answered under the
  form. The datastore's preferred location and fallback folder are two.

## 0.18.0 (2026-11-25)

The login's plugins, and the first of them, the datastore (Monday list item 12; item 30, step 8; the user, 2026-11-15:
"also create a plugin for the login app that is used to connect to or examine the datastore that has user credentials
and other keys related to the user"; liminal-libs 1.92.0's LoginPlugin):
- The login attaches its plugins (the registry's login plugins; those it is given, in a test) the first time they are
  asked for, never in its constructor, and lets them go when it stops. `GET /api/login-plugins` lists them with their
  tabs to anyone signed in; `GET /api/login-plugins/<name>/<tab>` is a tab's page and `POST` a change on it.
- A plugin sees a `Viewer` made for each request: the person's name, whether they are the login's admin, their own
  keystore (its file, how it is reached, its size, its pairs by name, kind, label and dates; never a value, never
  another user's), where the login keeps its users, and what the plugin keeps. A change on a tab only the admin may
  change is refused to anyone else (403) before the plugin is asked, and said in the log.
- What a plugin keeps (a change's `keep`) is kept in the login's own folder's users file (`settings`, `plugin:<name>`),
  never a file of the plugin's.
- Where the users are is read as the login starts: its own folder, unless a plugin places them elsewhere by what it
  keeps (`place`): the datastore's central database. The users file and the keystores are then read from there; the
  own folder's file still holds the login's own settings. A place that cannot be used at a start (the plugin not
  installed here, the instance gone or no longer a login's) leaves the login on its own folder, said in its log, its
  status (`place`) and on the plugin's page.
- The page lists each plugin under Your account, its tabs (the datastore's Mine and Global) followed by External API and
  Internal API, drawn by the library's apis.js and internal.js (`GET /api/app/apis?plugin=<name>`, the frame's). A
  change in a row is asked in the row, then the login's own second question, each answered there.
- `UserStore.setting_keys(prefix)`; `LoginApp.own_users` (its own folder's users file), `place`, `stores_dir`,
  `login_plugins()`, `kept_of`, `keep_for`, `viewer`. The command line's `user` and `status` still read the own
  folder's users file.

## 0.17.7 (2026-11-24)

Preferences and licences in each user's own store (Monday list item 21; the user, 2026-11-19: "preferences, keys,
licenses all get stored in the individual's login db"; liminal-libs 1.88.0):
- The vault takes two kinds more, `preference` (the UI's theme, the platform's plugins switched off) and `licence`
  (one accepted: what, its version and address, when and by whom), each a JSON value, sealed like every pair.
- `LoginApp.user_login(handler)`: the person at a browser as the library's Login (userlogin.py), for an app that
  holds this login (liminal-libs App.user_login) and for the login's own frame. One of its own users over their
  store (`SessionLogin`), a user of another login over theirs, with the session it gave (`RemoteSessionLogin`);
  neither reads a key as a preference (409), and a store closed under a request (signed out) is a refusal (401), so a
  reader falls back to the file as with nobody signed in. The session is looked at, never kept alive by it: a page's
  polls do not hold open a session its user left.
- So the login's own `GET /api/ui`, and that of an app holding it, answer each browser with its own user's theme,
  and a second user signed in sees their own.

## 0.17.6 (2026-11-24)

Codebase on the login's page (Monday list item 15: "Codebase in the login's, the integrator's and the charts' pages
(the platform has it)"; the user, 2026-11-16: "this class will be added to all the 'apps' just like connections"):
- Signed in on its own, the page is laid out as every app's: its list on the left (Your account, Codebase), the one
  picked in the middle, its specifics on the right, then the rail. Your account is as it was, your store's facts now
  beside it; Codebase is the library's object every App holds (its repositories, how far each is behind its remote,
  each language's share), drawn by the library's own codebase.js as the platform draws it, asked by relative paths.
  Held in another app's page, for a user of another login, on a domain's login or with a library from before 1.59.0,
  the page is one column as before.
- `GET /api/codebase` and `POST /api/codebase/fetch` (the library's routes) answer only one of this login's own users
  signed in to a local login. They answered anyone who reached the login before, signed in or not; a domain's login,
  whose users are anyone who signs up by email, now refuses them.

## 0.17.5 (2026-11-24)

The review of 2026-11-21 (Monday list item 26), five P3s:
- A sign-up is no longer begun again at anyone's word. A start replaced the sign-up under way at once, with no time
  check, so the limit on new codes was nothing and a sign-up already verified (its name and password being chosen)
  could be wiped. A second start for an address within a minute is now refused without a message sent, and a verified
  sign-up is never replaced, by a start or a new code, until it has expired; its proof still completes it.
- A remote user's session ended here is signed out at their own login too. Only a sign-out on the page did that, so
  a session that idled out here, or was left when the login stopped, stayed signed in there. Now each is signed out
  there as well, best effort, on a thread of its own (no request waits for another login; a stop waits two seconds).
- A password changed ends the user's other sessions, their stores closed; the session that changed it stays.
- A name like `a@[` is a 400 with the reason, not a 500.
- `liminal-login mail setup` off Windows says why it cannot keep the account (no secret store, no user variables) and
  ends with 1, instead of a traceback after the settings were written; the password is kept first, so nothing else is
  written when it cannot be.

## 0.17.4 (2026-11-24)

The review of 2026-11-21 (Monday list item 26), two P2s:
- The secret user and `default` are no longer locked out for good when their first sign-in is cut short. The user's
  row was committed, then its password kept in the login's database with commits of its own, so a failure between
  them left a user whose password nobody had, refused at every sign-in without one; a secret user moving off 0.14.0's
  password had its pairs sealed under one nobody kept. The row (or the move) and its password are now written in one
  transaction, undone together on any failure, and the next sign-in makes the user as the first time would.
- Sessions left without a sign-out are closed. One idle too long was ended only when its own token came back, so its
  store stayed open and its key in memory until the process stopped, and every sign-in added one. Each sign-in and
  each request that looks at a session now ends every session idle too long (a remote user's too), closing its store.

## 0.17.3 (2026-11-24)

The review of 2026-11-21 (Monday list item 26), a P1: a user here whose name held an @ (ann@gmail.com, with no email set) had the password typed at every sign-in
posted to that host (https://gmail.com/api/sign-in), taken for a user of another login, and could never sign in here.
A user's name now has no @ (the address goes in the email). A user named so before is still this login's: one whose
name or email matches is never asked of another login, and is looked up by name when no email matches.

## 0.17.2 (2026-11-24)

The review of 2026-11-21 on your desktop (Monday list item 26), checked against the checkout:
- A password is kept exactly as given. Every value was trimmed before it was sealed, so a password beginning or
  ending with a space came back as another one. Keys, accounts' names and details are still trimmed (a key
  pasted with a space after it). A value of nothing but spaces is refused.
- Signing out no longer closes a store under a request using it. A request takes its session and then uses its
  store after the sessions' lock is let go, and a read decrypted with the key outside the store's lock, so a
  sign-out on another thread could close the connection or clear the key under it. Every use of the store now
  holds its lock from the query to the decryption, a close waits for it, and what asks after the close is
  answered 401 "signed out while this was being asked: sign in again" (`VaultClosed`).

## 0.17.1 (2026-11-15)

Two suites on one machine no longer sign each other out (the user: "i need to run the same suite in a WSL container";
the suite inside WSL answers at 127.0.0.1 like Windows', on ports of its own). A cookie belongs to a host, whatever the
port: both logins kept their session under `liminal_login`, so signing in to one replaced the other's, and that one
found a session it did not know and showed its sign-in again. A login set to answer anywhere but at its usual port now
carries that port in its cookie's name: `liminal_login_9795` on its own, `liminal_login_platform_9775` held by an app
whose port is set so. At the usual ports nothing changes, and nobody is signed out by this. `serve --port N` sets the
port for the whole run (its address, its cookie: `LoginApp(port=N)`), as LIMINAL_LOGIN_PORT does.

## 0.17.0 (2026-11-15)

A second user comes in without a password, `default` (the user: "create a second 'default' user with no login, to test
multiple logins and see if the code holds"). Its name typed and the icon clicked sign it in, as the secret user's do. It
is made the first time, its random password kept in the login's database (`settings`, `passwordless:default`), and that
password is never changed, like the secret user's. A user named `default` who has a password of their own is never let
in this way, and a domain's login has no such user. It is an ordinary user. Any other name kept under `passwordless:`
comes in the same way (`UserStore.make_passwordless`); only `default` is made by asking for it.

The secret user is the login's admin (the user: "let the secret user be the admin, and allow secret to alter the global
page/tab of the plugin and where it points to to get user/keystore data"). `/api/me`, `/api/status` and every sign-in's
answer say `admin`: true for this login's secret user alone, however it came in (by its name, or with the key itself);
never for `default`, and never for a user of another login, whatever they are at their own. `LoginApp.is_admin(session)`
is what a route asks. Nothing is restricted by it yet: the datastore plugin's Global tab is its first use. The page
says "this login's admin" under the name.

The tests sign both users in at once (tests/test_two_users.py): each session is its own user with its own store, a pair
of the same name holds a value each, one signing out leaves the other in, many sign-ins at the same moment make each
user once and cross no session, and the same holds under an app that holds the login as an object.

## 0.16.1 (2026-11-15)

The secret user's password is never changed (the user: "secret should not be able to change it's own password under
login"; on 2026-11-10 it was to exist "but cannot be modified"). 0.15.1 had the page offer a new password in place of the
key the login keeps. Now `PUT /api/me/password` answers 403 for the secret user, whether it came in by its name or with the
key itself, and for a remote login's secret user too, refused here without asking that login. The page draws a line saying
so where the password form would be. Anyone else changes theirs as before, typing the current one.

## 0.16.0 (2026-11-14)

An app that inherits the login holds it as an object of its own (the user: "the platform and integrator inherit the
login function, they are separate login instances, class vs object"; "login doesn't point to anything except the app
that inherited it"; liminal-libs 1.52.0 `App.login_object`). `LoginApp(superclass=<the app>)` takes the app object
itself: its name and title as before (its users' folder and cookie), the pairs its plugins ask for asked of that app
directly (`Superclass.app`), no address, no port of its own (`port()` and `url()` are the app's, under /login/).
Nothing starts a login for an app any more and no login listens beside it (the user: "i only want ports for
liminal-login ; liminal-platform ; liminal-charts ; liminal-integrator"; "don't start any of the applications in the
background"). A login run on its own (`liminal-login serve`, 8795) points to nothing; `--for`/LIMINAL_LOGIN_FOR still
names a superclass at an address for one run that way.

## 0.15.4 (2026-11-11)

On the sign-in with a password the icon is the way in too (the user: "if i type in secret w. password i can't click on
the icon"). The lambda was a button only on the page before it (the user's name, then the icon); on the sign-in with a
password it was a picture, so the secret user's name typed there and the icon clicked did nothing, and Sign in refused
an empty password. Now the icon there is the same button, and Sign in and Enter go the same way: a password typed is
tried as that user's; with none typed, or when it is refused, the name is asked the secret user's way in (it has no
password to type, so whatever is in the box does not keep it out); anyone else with no password typed is told theirs is
needed. Which name is the secret user's is still the login's to say, and a domain's login still has none. The page
alone changed: a login already running serves it at its next reload.

A login that does not answer at all says so (the user, of a page whose login had been stopped: "getting a failed to
fetch"): "The login is not answering at HOST: it may have stopped. Start it again (or the app that holds it), then
reload this page", where the page showed the browser's own words.

## 0.15.3 (2026-11-10)

Held in another app's page (?embedded=1), the login draws no frame or colour of its own (the user, of a lighter box
drawn all round the platform's sign-in: "Yes, fix both"): the page's padding showed the frame's colour as a band round
the login's panel, from the top of the window to the bottom on the sign-in an app opens on, and inside your account and
the charts' bound view; in Light and Paper the panel itself is lighter than the page. Embedded, the page has no padding
and is see-through, its body and its panel alike: behind it the colour of the place holding it, in every theme. It is so
only when really held in a frame: opened on its own, its address asking `?embedded=1` or not, the page is the login's
own, its rail and its colours (see-through there it showed the browser's white canvas behind the dark themes' light
text).

## 0.15.2 (2026-11-10)

A remote login in Docker, prepared (the user: "we are going to use docker to setup such a remote / testing webserver";
"the platform app will be able to setup docker instances"; "just prepare for using docker on platform as a way to login
remotely with only the login-app"; "the login-app can login remotly to any liminal app that includes the platform app
object"). Nothing is built or run yet; the platform's Docker plugin will set it up on the engine chosen there.
- `docker/`: a Dockerfile building the login app from this checkout and liminal-libs' (compose gives it as the `libs`
  context: the code here, pushed or not), its users in the volume /data; compose.yaml with the app and a Caddy https
  front sharing its network, so the app still answers only 127.0.0.1; the Caddyfile (Caddy's own authority signs for
  LIMINAL_REMOTE_HOST, `tls internal`), which hands each request to the app with the app's own address as its Host and
  no Origin (the browser's Sec-Fetch-Site and the write header still guard it); the container's liminal-login.cfg, local
  to /data (no email: its users made on its own page or by its secret user).
- LIMINAL_LOGIN_CA: a certificate authority (PEM) a login trusts for remote logins besides the system's, the front's own
  copied out of it once; one that cannot be read is said when the app starts.

## 0.15.1 (2026-11-10)

The secret user's current password is the key the login keeps (the user: "for secret user the current password should
be a key that is greyed out, and exists but cannot be modified"): on its "Change your password" form the current
password is there, greyed out and never typed or shown; a new one typed becomes the key the database keeps, so the way
in by its name goes on working. Anyone else types their current password, as before. The card's "Kept at" says "over
https" for a remote login over https, "on this machine" otherwise.

## 0.15.0 (2026-11-10)

The users of other logins (the user: "make sure every login instance has a database, it's location can be remote"; "so
domain should be local or some domain remote.tld"; "login apps can connect to remote login apps"; "and shift context
to the remote execution"; "remote users are like email format user@remote.domain.tld"; "IPC turns in to encrypted
internet comms"):
- Every login keeps its own users in its own database, as before. A user of another login signs in here as
  name@their.domain: their login does the sign-in (their password, or their login's secret user by the lambda), over
  https, and everything they ask after (who they are, their password, their pairs) is asked of it with the session it
  gave; their sign-out here signs them out there too, and a session ended there ends here. Nothing of theirs is kept
  here but that session's token, behind this login's own cookie.
- Their login answers at https://their.domain unless liminal-login.cfg's `[remotes]` (or LIMINAL_LOGIN_REMOTES) names
  another address; never over plain http but to this machine.
- name@this.domain (a domain's login) is one of its own users; so is anyone here whose email is the address typed.
- The status says `remote`; `/api/me` gives their name@their.domain and `remote`; the card says where they are kept;
  the pairs a plugin here asks for are marked from their store there; this login's users are not listed to them.

## 0.14.1 (2026-11-10)

The secret user's name and password are values in the login's database (the user: "the user and the password should be
values in the database for login"), never in the code: a `settings` table in users.db keeps `secret_user` (`secret`
when it is made) and `secret_password` (random, made with it). The way in checks the name typed against the one kept,
so the page no longer knows it (it asks; anyone else goes on to their password), and changing the two values signs
another user in that way. A secret user made by 0.14.0 with the password it wrote in its code moves onto a random one
kept in the database, its pairs kept. The password is kept in the clear there: anyone with that file can open the
secret user's store.

## 0.14.0 (2026-11-10)

The secret user, the default way in (the user: "for now lets have a secret user, name - secret, no password entry, you
type secret in to user and click on icon"; "that will be the default"; "signup and sign-in should be options too"):
- Signed out, the page shows the lambda (a button), a User field, and Sign in and Sign up beside it. `secret` and the
  icon (or Enter) come straight in; any other name goes on to the password form with the name filled in.
- `POST /api/sign-in/secret {name: "secret"}`: a local login only (403 on a domain's), the secret user made the first
  time it is asked for. Its store opens with a password written in the code, so its keys are NOT protected by one; the
  page says so while it is signed in (`/api/me` `passwordless`). A user named secret with a password of their own is
  never let in this way (401), and nobody else comes in without a password (400).
- Sign up: a domain's login with an email server sends its code as before; a local login makes the account on the page,
  now without a session too (anyone at this machine; a domain's login still takes no account from the page once it has
  users). Sign in: the account name (or email) and the password, as before, with Back to the way in.

## 0.13.1 (2026-11-10)

The login app's icons are Liminal's sign, the brushed italic lambda (liminal-libs 1.44.0's `lambda`; the user: "replace
all user icons (login app) with the lambda sign"): its master icon (the tray an inheriting app draws, `ICON`), the
page's rail button, and the big icon on the sign-in, first-user and sign-up cards.

## 0.13.0 (2026-11-10)

On its own the login knows no other app (the user: "the log-in app should not point to platform, integrator or charts,
it should be standalone"; "when its inherited it can point to it's superclass, charts, platform, or integrator"):
- Without an app inheriting it, its users live in its own folder (`store/data/login/`, a domain's in its folder there)
  under its own cookie, `liminal_login`, the page names it by its file's title (Liminal) and the tray says Login. Before,
  a login with no `--for` was the charts app's.
- An app that inherits it, its superclass, says so when it starts it (liminal-libs 1.43.0's `inherited_by`:
  `LIMINAL_LOGIN_FOR`, `LIMINAL_LOGIN_FOR_TITLE`, `LIMINAL_LOGIN_FOR_URL`; `--for`, `--for-title`, `--for-url` by hand).
  Its users live apart in `<login folder>/<name>/` under `liminal_login_<name>`, as the charts app's always have, and
  the page names it as it said. No app is known here by name: any short name is one, never `users`, `logs` or `dkim`.
- The pairs a plugin asks for are no longer read from the plugin registry here: the superclass is asked (`GET <its
  address>/api/login/pairs`, kept a minute, its rows kept as data only), and the page lists them under "Pairs the plugins
  of <its title> ask for". On its own the page lists none; its examples name no plugin (`some-api-key`).
- No default port per app: 8795 unless `LIMINAL_LOGIN_PORT`, the file or `--port` says (the app that starts it gives
  the port it binds). `init` takes no `--serves`; `status` says "on its own" or "inherited by NAME". API 1.3: the
  status's `for` is null on its own, and `superclass` says who inherits it.

## 0.12.1 (2026-11-10)

Six things a look at the page found, mended (the user: "Yes, fix them"):
- The email field of the first-user form has a border and a background like the others (liminal-libs 1.42.1's
  liminal.css): it had neither and looked missing.
- The pair name's pattern is one a browser compiles: browsers read a pattern with the `v` flag, which refuses a bare `-`
  in a class, so the page checked nothing (the server's check stayed).
- The store says "1 pair", not "1 pairs".
- The tab is named for where the page is (sign in, the first user, sign up, or who is signed in), not "sign in" throughout.
- A pair is removed once asked in its row (Remove it? Remove / Keep; Escape takes it back), no longer through the
  browser's own confirmation box, which some browsers and views refuse (the pair then never removed). A failed removal
  says why in the row.
- A local login names no mail account: it sends no email, yet its status named this machine's (the sender's address
  among them) and its start-up line said "passkeys through direct". `/api/status`'s `signup` carries `local`; the
  first-user form says the login is local; `liminal-login status` says "no email (a local login)" before this machine's
  mail account (the one `mail test` and `mail dkim` use).

## 0.12.0 (2026-11-10)

Touch screens and the on-screen keyboard (the user: "let's do an update. I want to support touch as well as mouse
clicking on the interface ... We'll make sure it works across all apps"; "Support for virtual keyboard on tablets and
phones"), on liminal-libs 1.42.0's touch.js, which the page loads right after theme.js, and the viewport's
`interactive-widget=resizes-content` (Chrome on Android makes room above its keyboard). A mouse and a hardware keyboard
work as before. Every field calls up its keyboard: account names typed as they are (no capitals, no corrections; the
sign-in's with @ at hand for an email), an email the email keyboard, the mailed code the digits pad (and the code a
phone offers from its messages), a password as a password (a new one as new), a pair's name as it is, its label as free
text, its value a secret kept out of password managers. The keyboard's Enter says Next and moves to the next field until
a form's last field, whose Go, Send or Done sends the form. No keyboard pops up by itself on a phone or a tablet: a form
opens with no field focused until one is tapped (a mouse or a keyboard still finds the first field focused), and Add for
a pair a plugin asks for brings the Value field into view. A long press on the reveal and remove buttons shows what they
do, and screen readers name them; targets are about 40 px and fields' words 16 px on a touch screen (liminal.css); on a
phone the page is one column and the account's head wraps. The library at 1.42.0 or later.

## 0.11.1 (2026-11-07)

The page is painted in the UI's theme (the user: "add a preferences plugin for the 'UI' and add the different
themes"): the library's theme.js (liminal-libs 1.23.0) reads `GET /api/ui`, the theme the platform's Preferences
plugin keeps for every app's page (Dark, Midnight, Graphite, Light, Paper); a `theme` in the address wins.

## 0.11.0 (2026-11-07)

The mail server as a container (the user: "i want to integrate docker with the liminal framework"): the
login file's `[server]` section (image, name, context or host, hostname, ports, volumes, env_NAME, restart,
command) is the container, run through liminal-libs 1.18.0's docker driver: `liminal-login server up | down |
status | logs | pull | exec -- CMD | show`; `mail check` reports the container first. The library at 1.18.0
or later.

## 0.10.0 (2026-11-06)

The admin account of a domain's login, and the server checked with it (the user: "the login-app would need
it's own admin account ie. admin@liminal.domain.tld it would need to be valid in the DNS record ... the admin
account could be used to test the server so that it can send and receive with the user email and also see
if emails can be sent to other servers, without error"; "the container or email server, would be
responsible for services rendered outside the local domain"): `init --admin admin@<host under the
domain>` (the file's `admin`; the codes come from it); `liminal-login mail check [--to ADDRESS ...]
[--wait S]` (mailcheck.py: the admin host in DNS, SPF, the DKIM record when signing, a message to the admin
account and to each address with the server's answer, the admin mailbox read until the message is back;
0 when nothing failed); `mail setup` asks for the admin mailbox ([imap]) of a domain's login and keeps its
password in Windows Credential Manager. The library at 1.17.0 or later.

## 0.9.0 (2026-11-06)

What a login is tied to (the user: "have like a setup.cfg for the login, and then like other web apps use
that cfg file to decide the domain/scope of the login"; "login apps tied to domains (with email server) or
local (file://project/folder)"; "only allow signup if the login app is tied to an smtp server"):
`liminal-login.cfg` (liminal-libs 1.16.0 `apps.scope`), written by `liminal-login init SCOPE`, named by
`--cfg` or LIMINAL_LOGIN_CFG, else found. A local login (`file:///...`) takes no sign-up; a domain's
(`https://domain`) takes sign-ups for addresses at the domain (`members = any` for all) only with an email
server, the one its mail record names or the one under `[mail]`, which `mail setup` now writes there. The
status and the page say what the login is tied to and why a sign-up is off; the users' folder follows the
scope (a domain's under `login/<domain>/`); the file's port counts. The library at 1.16.0 or later.

## 0.8.0 (2026-11-06)

The app as the mail server of your own domain (the user: "it looks like i need a domain/email server for
this to work"): `liminal-login mail dkim init [--domain D] [--selector S]` makes a signing key for the
domain (kept in the login folder, `dkim/<domain>.<selector>.pem`, in no repository), saves
`LIMINAL_SMTP_DKIM_KEY`, `_SELECTOR` and `_DOMAIN`, and prints the TXT record to add at the domain;
`mail dkim check` says when the record is published and is this key's; `mail dkim show` prints it again.
From then on every message from an address at the domain is signed (liminal-libs 1.15.0 `dkim`), the
receipt says so (`sent.signed`), and `status` names the record. The library at 1.15.0 or later.

## 0.7.0 (2026-11-06)

`liminal-login mail setup [ADDRESS]` (the user: "the server isn't taking the email, its probably being
discarded"; "so it looks like i need a domain/email server"): the mail account typed once at the command
line (presets `bridge` for Proton Bridge on this machine, `gmail`, `direct`), the settings kept as your user
environment variables and the password in Windows' Credential Manager (liminal-libs 1.14.0 `secrets`), never
in the clear; a login app already running uses it at once; with ADDRESS a test message goes there after.
The README puts the account first (Proton Bridge, Gmail) and direct delivery as the fallback it is: a
message claiming your address from a home connection fails the provider's own checks and is filed away.
The library at 1.14.0 or later.

## 0.6.0 (2026-11-06)

Codes with no mail account (the user: "I only need you to send email, and the signup should take the
email, there should be no example domains used"; "you can use a terminal to send email if to the correct
port with right protocol"): with liminal-libs 1.13.0's direct delivery (`LIMINAL_SMTP_HOST=direct`,
`LIMINAL_SMTP_FROM` your address) a sign-up's code goes straight to the mail exchangers of the address
given, port 25 with TLS; the page says so on the email step; the README puts it first. The library at
1.13.0 or later.

## 0.5.0 (2026-11-06)

The mail server's word before you wait for a code (the user: "i never received an email ... i will need a
way to check the server response to see if it received the email and only if it did, does it wait for the
response, if no valid response than don't have me wait to enter a code"): `POST /api/signup` and
`/api/signup/resend` answer 202 only once the server took the message, with `sent` (the server, its reply
with the code, when, the message id: liminal-libs 1.12.0 `mail.Sent`), and the page shows it on the code
step; a refusal drops the sign-up and answers 503 in the server's own words, so nothing waits for a code
that never went out. `GET /api/status` carries the last send (`signup.lastSent`), shown on the email step
with the route the codes take (the host and the sender); `liminal-login mail test` prints the server's
answer and the message id.

## 0.4.0 (2026-11-06)

The pairs the plugins ask for (the user: "By the variables"): `GET /api/pairs/known` lists every key
variable of the plugins installed beside this app as a pair (`massive-api-key` for MASSIVE_API_KEY), with
the plugin, its label, whether it is a secret and whether the signed-in user has it; the page shows them
under your pairs, an Add on each fills the form, and the name field offers the ones you lack. The library
at 1.11.0 or later (`KeyVar.pair`).

## 0.3.1 (2026-11-06)

A browser carrying several cookies of this app's name (another path, an earlier sign-in): the live
session counts, and sign-out ends every session the browser carries.

## 0.3.0 (2026-11-06)

The sign-up in the user's order ("sign up lets you put in an email and sends an email to an email account,
which you then enter the 4-6 digit code back in to the signup prompt to generate a new user, password,
etcc"; "the user then has the ability to create an account name, and password"), and one login per
app ("each login-app instance is either tied to the chart app or the integrator app ... the context/name
space under which the user exists is either for the integrator or the chart app").

- A sign-up is the email first (`POST /api/signup {email}`: a six-digit code goes out), the code
  (`POST /api/signup/verify {email, code}`: the proof for the last step), then the account name and the
  password (`POST /api/signup/complete {email, token, name, password}`: the account made, verified,
  signed in). `/api/signup/confirm` and the eight-character passkey are gone; the page's three steps.
- `--for charts|integrator` (LIMINAL_LOGIN_FOR; charts by default): the app this instance serves. Its
  users live in that namespace's folder (`store/data/login/<for>/`), its cookie is `liminal_login_<for>`
  (cookies ignore ports) and its default port 8795 for charts, 8796 for the integrator; the page and the
  codes say which app ("Your Liminal Charts code"); `/api/status`, `/api/me` and `/api/app` carry `for`.
- The page tells the page holding it (the charts app's) when you sign in or out (postMessage).

## 0.2.1 (2026-11-06)

Bound into the charts app: `serve --until-quiet` ends the server once no page has been in touch for
LIMINAL_QUIET_SECONDS (600), what the charts app's front starts for itself when nothing answers at
LIMINAL_LOGIN_URL (liminal-libs 1.9.0's bindings); the page hides its own rail inside another app's page
(`?embedded=1`), that page's rail holding the user icon.

## 0.2.0 (2026-11-06)

An account asked for from the page, its passkey by email (the user: "i need a way to create a user and
send an email out, to an email server with correct credentials so that its not blocked, like proton or
gmail in order to obtain a passkey to create the account"; "this operation can be part lib, and part
login app"): the sending is the library's (liminal-libs 1.8.0 `mail.py`, one SMTP account of yours in
LIMINAL_SMTP_*), the sign-up this app's.

- `users.py`: a user carries an email and when it was verified; the sign-ups waiting for their passkey
  (`start_signup`, `signup`, `resend_signup`, `confirm_signup`): the password's material made at the
  ask, the passkey kept as a salted hash, five tries, fifteen minutes, a new one not sooner than a
  minute; a 0.1.0 file gains the columns. Sign in by name or email.
- `crypto.py`: passkeys (`new_code`: XXXX-XXXX from letters and digits never mistaken for one another,
  `normal_code`, `code_hash`).
- `app.py`: `POST /api/signup` (name, email, password: the passkey goes out, 202), `POST /api/signup/resend`,
  `POST /api/signup/confirm` (email, code, and the password again to be signed in at once); the first
  account is made with a passkey when a mail account is set (`POST /api/users` then refuses it), on the
  page without one when none is (as 0.1.0); `/api/status` says whether mail is set up and through whom.
- The page: Sign in (name or email) with "Create an account"; the account form; the passkey step with
  "Send it again"; the API paths relative, and `?embedded=1` hides the rail inside another app's page.
- `cli.py`: `mail test ADDRESS`, `user add NAME --email ADDRESS`, `status` names the mail account.

## 0.1.0 (2026-11-05)

The login app, the first app on liminal-libs' apps frame (the user, 2026-11-04: "let's just start
working on the login app specifically ... just have a port for that so that I can see just that one
icon, that basically lets me log in, lets me log out, gives me basic user information. When I click
on the icon, when I'm logged in, gives me an idea about the key value, database that's associated
with my user, and the encrypted hash that is used to mask the values").

- `users.py`: the users' file (a salt and scrypt parameters per user, a verifier of the unlock key,
  the vault key wrapped under it); create, verify, change the password (the vault key wrapped
  again), rename.
- `vault.py`: a user's store of key-vector pairs, every value sealed under the vault key with its
  name bound in (AES-256-GCM); the names listed in the open, the values only with the key.
- `app.py`: `LoginApp`, an `App` with the user icon at port 8795 (LIMINAL_LOGIN_PORT); sessions in
  memory (the page's HttpOnly cookie, a client's X-Liminal-Session), ended at sign-out or when idle
  (LIMINAL_LOGIN_SESSION_MINUTES); the routes of the page and of `liminal_libs.apps.LoginClient`.
- `static/`: the page: the first user created on the first visit, sign in, the user card (the store's
  file, the unlock key's and the vault key's fingerprints, the KDF), the pairs masked with a reveal
  each, add and remove, a password change, sign out.
- `cli.py`: `liminal-login serve`, `user add NAME` (the password typed hidden), `user list`, `status`.
- The folder: `LIMINAL_LOGIN_DIR`, else `store/data/login` of the workspace; never in a repository.
