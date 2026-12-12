# Keyboard input in Xiu (T118, D60)

For the native tab and its input ownership after T118, see [The first native terminal tab](DESIGN-tab.md).

System is the initial layout. It preserves the host's logical key, text, input
method and named-key encoding. Each explicit layout looks up the W3C physical
code (winit KeyCode or DOM KeyboardEvent.code) and its Shift, AltGr and Caps
Lock state. The chart supplies the character or a dead accent. Composition
belongs to the input owner and resets on loss of focus or a layout change.
Unknown physical keys keep their host behaviour. Releases never type text.

US, US-International, UK, German, French AZERTY, Dvorak and Colemak use
original 0BSD data tables of chart labels and accent combinations (D21). The
picker and the encoder read the same tables. System has no portable chart;
the page can show the physical positions and the OS result for a pressed key.

The window at this revision hosts Xiu's built-in text shell. It has no child
PTY. Provide root commands here so the picker and scanner work immediately.
For a PTY program the interface is a private OSC with numeric selector 20463,
the literal namespace `xiu-keyboard`, and a version. The request is
`ESC ] 20463;xiu-keyboard;1;<request> ST` (BEL also terminates it). Use
`list`, `get`, `set;<slug>`, `test;<slug>`, `confirm`, `scan` or `off`.
Unknown selectors are consumed through their terminator on an OSC-aware VT.
The supplied zeta client normally waits two seconds for an acknowledgement.
In Xiu it allows 31 seconds for requests that need a human answer.

The PTY can only request a scan, test, layout change or confirmation. The
native window asks in its own reserved chrome, initially focused on Cancel.
It accepts Allow only after presenting the whole question for this request.
No key is reported and no layout changes while the question is pending.
Each answer applies once. A replacement request, a reset, loss of keyboard
ownership or focus, a foreground job change, or 30 seconds without an answer
invalidates it. A program cannot confirm a trial by printing another OSC.
That requests a new question. The local root editor calls the typed operation
directly for its own commands. It cannot approve a PTY request.

Replies are ASCII lines, `#xiu-keyboard-v1 KIND KEYHEX MESSAGEHEX CR`; a
hyphen denotes empty key bytes. The normal terminal line discipline can
deliver these records without changing TTY flags. A client must parse the tag
and hex fields as data. After a scan starts, `keep` refreshes the lease
without replying and `renew` requests a fresh acknowledgement. `off` is
one-way so cleanup does not put another line into the next prompt.

Only the active input owner can consume diagnostic input. A scanner receives
presses and releases, the code, available native scan code, modifier state,
resolved text/dead key and the terminal encoder's escaped and hexadecimal
bytes. The capture diverts the event from the prompt. The root shell itself
uses editor actions; there is no active zle widget there. In zeta the current
shell supplies its own bindkey information. The supplied shell functions query
`bindkey -M "${KEYMAP:-main}"` with the hex-escaped bytes and print the
returned key sequence and widget. The no-PTY root and its page label their
bytes as the PTY encoding.

End capture on two q presses, Ctrl-C, focus transfer, an explicit end or lease
expiry (30 seconds without renewal). A test layout lasts until the next press
or ten seconds. Enter confirms and another key reverts. Keep terminal-side deadlines independent of the client
so dropping the client cannot leave capture enabled. The built-ins change no
OS TTY flags.

The signed-in user's preference is `xiu-keyboard-layout` in Login's existing
user settings interface (SessionLogin.setting/keep_setting, backed by the
user's KeyPairStore). Use the session default before sign-in (D60). The native
window on this base has only an OS identity. The new chrome target beside the
window controls opens Menu → Keyboard and gives the page exclusive input.

The browser's focused textarea receives physical keyboard events, including
keyup. OS scan codes are unavailable. Committed IME text, dictation, paste
and virtual keyboards may have no physical code and follow the host text
path. Browser-reserved shortcuts may never reach Xiu. A same-origin signed-in
Login page can store the preference; a standalone page keeps it in memory.
