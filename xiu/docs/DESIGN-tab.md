# The first native terminal tab

The window opens with its text hidden. Showing it for the first time starts Windows PowerShell on inbox ConPTY, or the Linux account's shell on a Unix pty. Root keeps its original line editor. Ctrl+Tab and Ctrl+Shift+Tab switch between the two surfaces. A tab keeps its nonzero identity across frames and shell restarts. This first child has id 1. Zero identifies root's renderer. The id stays inside the window.

An unsuccessful launch consumes the first-show attempt. Root explains the error and remains usable. Toggling visibility again must preserve that explanation and avoid starting a shell unexpectedly. R12's explicit new-tab command can try again.

## Workers, wakes and frames

`tab/start.rs` builds the native launch specification. `Session` owns the reader, writer and child waiter. The reader feeds the emulator under its fair lock using the window's monotonic clock. Replies go back through the session's writer. An output wake carries only the tab id. A separate, bounded queue holds the exact exit result and infrequent worker notifications. The UI drains the emulator and worker events, lowers the session's wake flag while still holding the emulator lock, and drives the lifecycle on the window thread. A stale tab id has no effect.

A visible tab calls `prepare_term` under its Term lock. The renderer resolves changed rows and the cursor into its own buffers and records the console texture repaint. The window copies the cursor position for the IME at the same time. It releases the lock before `present_prepared` acquires the surface, composites the frame and presents. The reader can parse output while the UI waits for vsync or retries a surface. Both attempts use the same prepared frame. If both miss, the next frame rebuilds any unsubmitted damage. The `term.hold` trace measures locked preparation and `frame.present` measures the surface work, each with the tab id and elapsed milliseconds.

Mode 2026 holds the last presented tab frame. Parsing and replies continue. Reset, a resize or a 150 ms deadline releases the hold. The animation pauses with the grid. Cell changes reflow immediately. The pty receives the latest size after 50 ms of quiet, or before the next input or focus report. Hidden tabs still resize.

## Input and notices

`tab/route.rs` lists the native key chords and the run that owns each action. Hidden text accepts the overlay shortcut. With text shown, the keyboard page or an active tab diagnostic captures its keys. The overlay and surface-switch chords precede the root editor. On the tab, the terminal's own chords precede the Term's program encoder. The scroll chords pass through on the alternate screen. Ownership transfers revoke the old Term and restore its saved layout on the new one. Focus loss clears modifiers, composition and diagnostic captures.

The writer receives encoded key bytes, UTF-8 IME commits and terminal-generated replies. A lone ^C uses the session interrupt so a bracketed paste can finish its bracket before the interrupt. A waiting paste is retained once and rechecked against the program's current bracketed-paste mode. The UI discards OSC 52 requests. Only an unfocused window requests bell attention, at most once in 200 ms.

`Xiu::tell_in_root` brings root forward. Its capped notices survive menu and focus changes until the next root Enter. R5's question widget replaces the interim notices for an unsafe paste, a paste waiting for room, a busy or unknown close, and programs left behind by an exited shell. An idle shell receives a graceful close immediately. A second request within ten seconds confirms a busy close. The event loop keeps running during the five-second close wait.

The child exit and end of output together finish a session. ConPTY must be closed to produce EOF after its last program exits. If other programs remain, Xiu shows their names in root and waits. Once both end signals arrive, the tab displays the dated status and restart hint. Enter preserves the old screen in scrollback and starts the same profile in the same tab. A failed reader or writer returns input to root and keeps the session available for graceful close.
