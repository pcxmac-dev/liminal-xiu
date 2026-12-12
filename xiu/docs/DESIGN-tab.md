# The first native terminal tab

The window opens with its text hidden. Showing it for the first time starts Windows PowerShell on inbox ConPTY, or the Linux account's shell on a Unix pty. Root keeps its original line editor. Ctrl+Tab and Ctrl+Shift+Tab switch between the two surfaces. A tab keeps its nonzero identity across frames and shell restarts. This first child has id 1. Zero identifies root's renderer. The id stays inside the window.

An unsuccessful launch consumes the first-show attempt. Root explains the error and remains usable. Toggling visibility again must preserve that explanation and avoid starting a shell unexpectedly. R12's explicit new-tab command can try again.

## Workers, wakes and frames

`tab/start.rs` builds the native launch specification. `Session` owns the reader, writer and child waiter. The reader feeds the emulator under its fair lock using the window's monotonic clock. Replies go back through the session's writer. An output wake carries only the tab id. A separate, bounded queue holds the exact exit result and infrequent worker notifications. The UI drains the emulator and worker events, lowers the session's wake flag while still holding the emulator lock, and drives the lifecycle on the window thread. A stale tab id has no effect.

A visible tab calls `prepare_term` under its Term lock. The renderer resolves changed rows and the cursor into its own buffers and records the console texture repaint. The window copies the cursor position for the IME at the same time. It releases the lock before `present_prepared` acquires the surface, composites the frame and presents. The reader can parse output while the UI waits for vsync or retries a surface. Both attempts use the same prepared frame. If both miss, the next frame rebuilds any unsubmitted damage. The `term.hold` trace measures locked preparation and `frame.present` measures the surface work, each with the tab id and elapsed milliseconds.

Mode 2026 holds the last presented tab frame. Parsing and replies continue. Reset, a resize or a 150 ms deadline releases the hold. The animation pauses with the grid. Cell changes reflow immediately. The pty receives the latest size after 50 ms of quiet, or before the next input or focus report. Hidden tabs still resize.

## The primary scrollback view

Shift+PageUp and Shift+PageDown move by a page with one row of overlap. Ctrl+Shift+Up and Down move by one row. Ctrl+Shift+Home and End select the oldest row and the bottom. An absolute row number anchors history as output arrives. Each visible history piece occupies one display row, padded or clipped to the current width. Trim and reflow clamp the anchor to the nearest surviving absolute row. The alternate screen temporarily hides it and receives these key chords itself. Input admitted to the program returns the view to the bottom.

The renderer expands up to 32 history rows at a time with private cluster, decoration and link tables. A grid reflow or restart changes the history generation even if the dimensions return to the same values before a frame. The renderer clears its tables when it rebuilds the cache. Live rows follow the history rows. A small mark at the bottom signals output that arrived while scrolled back. A thin scrollbar at the right shows the view’s position and its size relative to the retained history.

A composition is underlined from the cursor and clipped at the right edge. Commit, disable, blur, a surface switch or session end clears it. An unfocused cursor has a hollow outline. The IME candidate area bounds the four projected corners of the visible cursor, including both columns of a wide cell.

## Pointing and copy

Chrome and keyboard settings take their input first. The [scene](DESIGN-scene.md) ray uses the camera and grid of the last successful presentation. A miss never snaps to the closest cell. The tab freezes its absolute first line, history generation and active screen with the prepared frame. Reflow and screen switches invalidate old selection hits. A pointer over text is an I-beam. An OSC 8 link has a hand, including over its wide-cell continuation in history. Hover performs no external action.

Drag with the left button to select characters. A double click selects a word and a triple click selects the logical line across wraps. Alt selects a rectangle, Shift+click extends a selection and a plain click clears it. The row's own cluster boundaries apply to both copy and highlighting. A rectangle includes an intersected wide cell in full on each row. Only rows with changed selection spans need extra paint. Their translucent accent goes over the ink and under the cursor and preedit.

Ctrl+Shift+C and Ctrl+Insert copy plain text. On Windows Ctrl+C copies with a selection and interrupts the program otherwise. The window takes a text snapshot under the tab lock, releases the lock and writes through its retained clipboard. An empty or invalidated selection leaves the clipboard alone.

X10 reports button presses. Mode 1000 adds release and wheel reports, 1002 adds held-button motion and 1003 includes motion without a button. The encoder adds the protocol offset once. SGR 1006 uses cells. The 1016 encoding path uses original text-area pixels before any raster zoom. Programs with mouse reporting own Ctrl+drag and Ctrl+wheel. Otherwise the scene owns these Ctrl gestures. Shift lets the user select and scroll history while a program has the mouse. With reporting off, an alternate screen with alternate-scroll enabled receives vertical arrow keys, and a primary screen scrolls vertically by three rows per notch.

## Input and notices

`tab/route.rs` lists the native key chords and the run that owns each action. Hidden text accepts the overlay shortcut. With text shown, the keyboard page or an active tab diagnostic captures its keys. The overlay and surface-switch chords precede the root editor. On the tab, the terminal's own chords precede the Term's program encoder. The scroll chords pass through on the alternate screen. Ownership transfers revoke the old Term and restore its saved layout on the new one. Focus loss clears modifiers, composition and diagnostic captures.

The writer receives encoded key bytes, UTF-8 IME commits and terminal-generated replies. A lone ^C uses the session interrupt so a bracketed paste can finish its bracket before the interrupt. One waiting paste is rechecked against the current bracketed-paste mode. Chrome shows when it is waiting and how many bytes an interrupt stopped. A focused bell or refused key tints the tab for 100 ms. An unfocused bell requests attention. All three share a 200 ms limiter. The UI discards OSC 52 requests.

The tab owns an `Arc<Session>` and a chrome question. An unbracketed multiline paste waits for consent. Cancel has initial focus. Oversize pastes show their size and the cap. A new paste replaces the held text. Root comes forward for startup, restart and worker failures. Its capped notices survive focus changes until the next root Enter.

The tab drives the PTY library's `Closer` with process samples at 500 ms intervals. Idle closes immediately with a five-second acknowledgement wait. Busy, opaque and unknown jobs get the library's question. The X gives that question window scope. OSC 133 marks A and B change its wording. After Interrupt or Close now, the chrome shows “closing”. The library can offer force only in its second question, after Close now, for a non-opaque job. Session end finishes an acknowledged close.

Child exit and end of output together finish the session lifecycle. If a shell leaves programs behind, the tab offers Close them and Keep the tab. It polls every 500 ms until the job empties. The ended tab keeps its dated status and restart hint. Enter preserves the old screen in scrollback and stages fresh workers for the same tab. A failed reader or writer returns input to root and keeps the session available for graceful close. See [the question widget](DESIGN-question.md) for input ownership.

## System shutdown

The window keeps a registry of tab IDs and session handles. Starting or successfully restarting a tab registers its handle. Removing a tab releases the registry’s reference. The Windows subclass holds a clone of the registry and access to the latest placement. A shutdown query returns TRUE immediately. A committed WM_ENDSESSION saves placement first, interrupts each session through its shutdown closer and requests graceful close when the job ends or after three seconds. The planner allows up to one more second for exit. It wakes the event loop to exit and the window removes the subclass before destruction.

On Linux the SIGTERM handler sets an atomic and writes one byte to a nonblocking pipe. A reader wakes the event loop. The same planner runs on event-loop deadlines using the closer’s ten-second interrupt budget and one-second exit allowance. Both planners end on their own deadlines, keeping questions and force out of system shutdown.
