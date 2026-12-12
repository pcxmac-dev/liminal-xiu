# Questions in Xiu’s window

Xiu asks about a paste, a close or a keyboard operation in a panel over the terminal. The program keeps drawing. Each tab can hold one question. A window-wide question owns input across surface switches. A tab question follows its tab. The ordinary Menu closes on focus loss. Paste and close questions survive and stay visible when the text is hidden. Keyboard requests expire on loss of focus or ownership.

The command tree lives in `xiu-core/src/menu.rs`. Each `MenuItem` carries a namespaced ID, label, optional glyph, scope, capability, enabled state with a reason, action and children. A `Menu` keeps its identity, title lines, items and default and current focus. Opening a submenu saves its parent and focus. The reserved identities are Root, End, Trust, Keyboard and Notice. The paste question uses Trust. Close and left-behind questions use End. A notice offers OK.

`xiu-core/src/question.rs` builds the menus. For a close, the app passes the words, ordered choices and default from the PTY closer. Paste defaults to Cancel. Its first line occupies at most one display row. Xiu spells control characters as printable text and clips a long preview with an ellipsis.

The renderer uses the device cell size and the emulator’s column widths. Titles wrap to at most four rows. A row target is at least one cell high and 24 logical pixels high where the viewport can contain it. A short viewport shows the rows around the current focus. Questions are centred. R5 has no tab strip, so the ordinary Menu opens below the labelled Menu target. Both placements clamp to the viewport. A click or tap uses the rectangles from the displayed frame. A release outside a question leaves it open. A release outside the ordinary Menu closes it.

The chrome pass draws after the console panel, cursor, composition and any page. A tint and status can cover the program. A question covers those layers with an opaque, clipped panel, a highlighted focus row and labels drawn through Xiu’s shared glyph cache. Reserved panels have a red italic λ at the upper left. A disabled row shows its reason in dim text. Program output cannot draw over the panel.

## Keyboard requests

The reserved Keyboard panel asks for approval of a program's keyboard request
(see [Keyboard input](DESIGN-keyboard.md)). It consumes paste chords. Closing
the tab or window cancels a pending keyboard question. The question cannot
replace a paste or close. Only the owning tab can grant access.

## Input ownership

| Input | Tab question | Window question or ordinary Menu |
| --- | --- | --- |
| Ctrl+Shift+Backquote | Toggle the overlay. | Toggle the overlay. |
| Ctrl+Tab or Ctrl+Shift+Tab | Switch surface. Return to the tab to answer its question. | Switch surface. The Menu closes. A window question stays open. |
| Ctrl+Shift+W or root’s close of the tab | Focus the current close question. | Focus the window close question. |
| Window X | Open one window question for the affected tabs, replacing a tab close question. | Focus the window question. |
| Paste chord | Replace the pending paste and refresh its preview. A close question consumes the chord. | Consume the chord. |
| Other keys | The widget owns the key. | The widget owns the key. |

Up, Down, Tab and Shift+Tab cycle through enabled rows. Home and End reach the first and last enabled rows. Enter activates. Escape restores the parent menu and its focus, cancels a question that offers Cancel, or dismisses a notice. Closing the widget returns input to its previous surface. With program focus, F10, bare Alt and composing keys stay with the program.

## Window menu

The fifth target is labelled Menu. Opening it preserves the current input surface. Root terminal brings the root editor forward. View → Show/hide text toggles the overlay. Help lists one line for each of the ten platform built-ins, followed by `keymap` and `keyscan`. Up and Down scroll the list, Home and End reach its ends, and OK or Escape returns to the same Help entry. Close window follows the X’s close path. Its label reflects 1.0’s in-window sessions. Keeping sessions after window close requires the later session host.

Sessions & Preferences and New → Shell / WSL / SSH both show “comes with tabs and profiles” and accept no activation. On narrow windows each explanation wraps inside its disabled row. Moving focus through Help and Close window reveals both rows even on a 20 × 6 grid. The circle still toggles the overlay. The root keyboard page remains accessible via `xiu menu`.
