# Moving the console in 3D

One window owns a transient `xiu_core::scene::Scene`. A new window always starts flat. The native window passes its pose to the painter for both the line shell and the active terminal. The [console](DESIGN-console.md) retains just the visible grid.

## Controls and ownership

Ctrl+left-drag turns the panel about its centre. Four physical pixels turn it one degree, with yaw and pitch each limited to 70° in either direction. Each negative line of Ctrl+wheel pushes it back by one eighth of a focal length. Positive lines bring it forward. Fractional lines work. Ctrl+Shift+0 and `xiu scene reset` both discard the pose and any drag. The registry passes only `reset` to `scene::command`. An error leaves the scene alone.

Chrome keeps its own hit targets. A program with mouse reporting keeps Ctrl+drag and Ctrl+wheel. Shift reserves local [selection](DESIGN-tab.md#pointing-and-copy). Resolve ownership before starting a turn and cancel it on lost Ctrl, focus, capture or a change of owner. A consumed event can leave the pose unchanged at a limit.

## Drawing and pointing

Freeze `Camera::new(surface_size, scene.pose())` with the prepared frame. Skip zero-sized surfaces. Keep the camera and `Grid` of the last successful presentation for pointing.

- The eye looks along positive Z. One focal length is the longer window side. The plane centre sits at Z = 1 at reset and can move between 0.8 and 8. Half the diagonal is at most √2/2 in these units. The entire panel therefore fits between the clip planes at 0.05 and 10, even when turned.
- The strip runs from UV (0, 0) at top left to (1, 1) at bottom right. Rotate in square pixels, pitch first and then yaw. Express X and Y in half-window units before projecting. Clip W is eye Z. At reset the strip has X and Y exactly ±1 and W exactly 1. The shader keeps perspective-correct interpolation.
- `Camera::uv_at` sends a ray through the physical pointer. Intersect it with the rotated plane and take dot products with the right and up axes to recover UV. Reject parallel rays, clipped intersections and points outside the window or panel. `cell_at` uses the original grid margins, cell size and actual visible dimensions. It returns a zero-based (row, column) or no hit. The right and bottom edges are exclusive. Use `project` for the opposite direction, including IME placement.

## Resolution and draw order

A move updates only the two column-major matrices in one 128-byte binding. Four generated vertices need no buffer. Draw over the scheme with premultiplied source-over, a window-sized Depth24Plus attachment cleared to 1 and a less-or-equal depth test. End the panel pass before running the optional post-pass. Draw window chrome last. No effect is registered by default.

Keep level zero and nearest sampling for the flat panel. For a moved panel use a full-chain view, trilinear filtering and up to 16× anisotropy where available. Refresh stale mips before sampling, including on the first turn following a flat repaint.

At a separate raster refresh, `raster_size` measures the longer projected edge in each direction, rounds up and caps each side at the device limit. Reuse the existing raster and mips during motion. Refresh on layout, resize, drag release or 120 ms of wheel inactivity when the requested resolution changes. At reset restore the original surface dimensions. Scale raster positions, row scissors and glyph resolutions from the original layout together. Keep the grid, history and terminal size unchanged. Profile spacing and padding belong to step 7. Distance fields are outside 1.0.

## Checking the renderer

The snapshot benchmark accepts `XIU_BENCH_TURNED=1` with `--snapshot FILE.png --overlay --bench 5`. It replays a 120 px right, 40 px upward Ctrl drag and four negative wheel lines, then measures settled frames at 60 Hz. Leave the variable unset for the same workload flat. This switch has no effect on a window or a snapshot without a benchmark.
