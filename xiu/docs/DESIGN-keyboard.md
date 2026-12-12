# Keyboard input in Xiu (T118, D60)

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
the literal namespace `xiu-keyboard`, and a version. Requests list, read, set
or temporarily try a layout, or bracket a scan. Replies and key records have
their own tags. Unknown OSCs are consumed through their terminator by terminals
that implement OSC parsing. Clients must time out waiting for acknowledgement.

Only the active input owner can consume diagnostic input. A scanner receives
presses and releases, the code, available native scan code, modifier state,
resolved text/dead key and the terminal encoder's escaped and hexadecimal
bytes. The capture diverts the event from the prompt. The root shell itself
uses editor actions; there is no active zle widget there. In zeta the current
shell supplies its own bindkey information. A second shell's defaults cannot
describe bindings customized in the first.

End capture on two q presses, Ctrl-C, focus transfer, an explicit end or lease
expiry. A test layout is temporary until confirmation and reverts on
cancellation or expiry. Keep terminal-side deadlines independent of the client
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
