//! The four symbols in the upper-left corner ([`xiu_core::controls::Symbol`]; the user, 2026-12-06:
//! "change the dots on the corner of the terminal to symbols about the same size, same effect, same
//! deal, first one (left to right) is circle, triangle, square then X", coloured "RGBY"; 2026-12-07:
//! the last three "mirror the windows functions minimize ; maximize-resize ; close"). Each is
//! drawn as macOS draws a window's red close button: a filled shape with a slightly darker rim,
//! coloured while it is on and the same grey while it is off, with no glyph, no animation and no
//! change under the pointer (the hand cursor is the pointer's).
//!
//! - The circle (0.22.4, [`xiu_core::overlay`]): macOS's red, while the shell's text is shown.
//! - The triangle (the green dot of 0.22.7 until 2026-12-06), minimise: macOS's green while it can
//!   act (natively; grey in a browser). Equilateral, pointing up, as wide as the box and centred
//!   in it.
//! - The square, maximise or restore (full screen in a browser): blue while it can act (grey where
//!   a page may not go full screen). It looks the same maximised or not.
//! - The X, close: yellow (macOS's minimise yellow) while it can act (natively; grey in a browser),
//!   two thick strokes from corner to corner of the box.
//!
//! Until 2026-12-07 the triangle was green while Windows 11-style caption buttons were shown, and
//! the square and the X lit by a click with no job; whether each is on is now
//! [`xiu_core::controls::Chrome::lit`].
//!
//! Each fits the 12 px box the dots had ([`xiu_core::overlay::DIAMETER_PX`]). Triangles in the
//! backdrop's own vertex format (clip-space place, then RGBA), in its pass, after the moving
//! lines. The edges are anti-aliased by the geometry: a band one pixel wide whose alpha falls to 0
//! across it, so no multisampling is needed. Every shape is made of convex pieces (the circle a
//! polygon of [`segments`] sides, the X two strokes), each drawn as rings offset from its edge:
//! the radial [`profile`] the circle always had, measured from each edge inwards.

use xiu_core::controls::{self, Chrome, Symbol};
use xiu_core::overlay::{self, Circle};

use crate::backdrop::{VERTEX_FLOATS, linear};

/// The circle's fill while the shell's text is shown: macOS's close button, #FF5F57.
pub const ON_FILL: (u8, u8, u8) = (0xFF, 0x5F, 0x57);
/// Its rim, #E0443E.
pub const ON_RIM: (u8, u8, u8) = (0xE0, 0x44, 0x3E);
/// Every symbol's fill while it is off: the same shape in grey, as macOS draws an inactive
/// window's buttons, #D0D0D0.
pub const OFF_FILL: (u8, u8, u8) = (0xD0, 0xD0, 0xD0);
/// Its rim, #B8B8B8.
pub const OFF_RIM: (u8, u8, u8) = (0xB8, 0xB8, 0xB8);
/// The triangle's fill while it can act: macOS's green (zoom) button, #28C840.
pub const GREEN_FILL: (u8, u8, u8) = (0x28, 0xC8, 0x40);
/// Its rim, #1AAB29.
pub const GREEN_RIM: (u8, u8, u8) = (0x1A, 0xAB, 0x29);
/// The square's fill while it can act: a blue as bright as the red and the green, #3D8BFF.
pub const BLUE_FILL: (u8, u8, u8) = (0x3D, 0x8B, 0xFF);
/// Its rim, #2A6FDB.
pub const BLUE_RIM: (u8, u8, u8) = (0x2A, 0x6F, 0xDB);
/// The X's fill while it can act: macOS's yellow (minimise) button, #FEBC2E.
pub const YELLOW_FILL: (u8, u8, u8) = (0xFE, 0xBC, 0x2E);
/// Its rim, #DEA123.
pub const YELLOW_RIM: (u8, u8, u8) = (0xDE, 0xA1, 0x23);

/// The rim's width at scale 1, in pixels (logical pixels).
pub const RIM_PX: f64 = 1.0;

/// The triangle's side at scale 1: the box's width (its height is then 10.4 px, centred in the
/// box's 12).
pub const TRIANGLE_SIDE_PX: f64 = 12.0;
/// The square's side at scale 1: a little under the box, so it looks about the circle's size.
pub const SQUARE_SIDE_PX: f64 = 10.0;
/// The width of each of the X's two strokes at scale 1; their ends reach the box's sides.
pub const CROSS_STROKE_PX: f64 = 4.0;

/// The colours, fill then rim, for the overlay `shown` or not (the circle's).
pub fn colours(shown: bool) -> ((u8, u8, u8), (u8, u8, u8)) {
    symbol_colours(Symbol::Circle, shown)
}

/// The colours, fill then rim, of `symbol` while it is `on` or not: red, green, blue or yellow,
/// and the same grey for any when off.
pub fn symbol_colours(symbol: Symbol, on: bool) -> ((u8, u8, u8), (u8, u8, u8)) {
    match (symbol, on) {
        (Symbol::Circle, true) => (ON_FILL, ON_RIM),
        (Symbol::Triangle, true) => (GREEN_FILL, GREEN_RIM),
        (Symbol::Square, true) => (BLUE_FILL, BLUE_RIM),
        (Symbol::Cross, true) => (YELLOW_FILL, YELLOW_RIM),
        (_, false) => (OFF_FILL, OFF_RIM),
    }
}

/// How many segments the circle is made of: one for each pixel of its rim, at least 48, so even
/// at 12 px across its edge is round to well under a tenth of a pixel and its rim pixels keep
/// their colour (24 segments left them a sixth darker).
pub fn segments(r: f64) -> usize {
    ((std::f64::consts::TAU * r).ceil() as usize).clamp(48, 256)
}

/// Which of the two colours a radius has: the fill, or the rim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Fill,
    Rim,
}

/// A shape's profile from its middle out to its edge `r` away: (distance, tone, alpha) from the
/// middle out, each pair a band with its colour and alpha going linearly from one to the other
/// (the first from the middle itself). The fill out to the rim, a pixel's blend into the rim, the
/// rim, and its outer edge from half a pixel inside the edge (opaque) to half a pixel outside
/// (clear). At `scale` the rim is [`RIM_PX`] logical pixels wide (never under one physical pixel).
pub fn profile(r: f64, scale: f64) -> Vec<(f64, Tone, f64)> {
    let rim = (RIM_PX * scale).max(1.0);
    let edge = (r - 0.5).max(0.0);
    let rim_in = (r - rim).max(0.0);
    let mut out = vec![(0.0, Tone::Fill, 1.0)];
    // a radius not past the one before adds no band (at scale 1 the rim's blend meets the edge)
    let mut push = |radius: f64, tone: Tone, alpha: f64| {
        if radius > out.last().map_or(0.0, |p| p.0) {
            out.push((radius, tone, alpha));
        }
    };
    push(rim_in - 0.5, Tone::Fill, 1.0);
    push(rim_in + 0.5, Tone::Rim, 1.0);
    push(edge, Tone::Rim, 1.0);
    push(r + 0.5, Tone::Rim, 0.0);
    out
}

/// A convex piece of a shape, in physical pixels: its corners `d` in from its edge are at
/// `anchor + (r - d) * miter`, each anchor where its corner ends up when the piece is shrunk to
/// nothing (the centre of a circle, a triangle or a square; a point on a stroke's middle line),
/// each miter the way its corner moves as the edge moves out by one (along the corner's bisector:
/// 1 / cos of half the turn there, so every edge moves by exactly one). `r` is the distance from
/// the anchors to the edge.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub anchors: Vec<(f64, f64)>,
    pub miters: Vec<(f64, f64)>,
    pub r: f64,
}

impl Piece {
    /// Corner `i` (counted round) `radius` out from the anchors: the edge at `radius` = `r`.
    pub fn corner(&self, i: usize, radius: f64) -> (f64, f64) {
        let n = self.anchors.len();
        let (a, m) = (self.anchors[i % n], self.miters[i % n]);
        (a.0 + radius * m.0, a.1 + radius * m.1)
    }

    /// A regular polygon of `n` corners about (`x`, `y`) whose edges are `r` from it, its first
    /// corner at the angle `start` (radians, clockwise from the right, y down).
    fn regular(x: f64, y: f64, r: f64, n: usize, start: f64) -> Piece {
        let stretch = 1.0 / (std::f64::consts::PI / n as f64).cos();
        let miters = (0..n)
            .map(|i| {
                let a = start + std::f64::consts::TAU * i as f64 / n as f64;
                (stretch * a.cos(), stretch * a.sin())
            })
            .collect();
        Piece {
            anchors: vec![(x, y); n],
            miters,
            r,
        }
    }
}

/// The convex pieces of `symbol` drawn in `circle`'s box (its centre, and half its 12 px box as
/// `circle.r`): one for the circle, the triangle and the square, two strokes for the X.
pub fn pieces(circle: Circle, symbol: Symbol) -> Vec<Piece> {
    let (x, y) = (circle.x, circle.y);
    // the box's scale: the circle's radius is half the box, 6 logical pixels at scale 1
    let unit = circle.r / (overlay::DIAMETER_PX / 2.0);
    match symbol {
        Symbol::Circle => {
            // as it always was: every corner on the circle, the centre its anchor
            let n = segments(circle.r);
            let miters = (0..n)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / n as f64;
                    (a.cos(), a.sin())
                })
                .collect();
            vec![Piece {
                anchors: vec![(x, y); n],
                miters,
                r: circle.r,
            }]
        }
        Symbol::Triangle => {
            // equilateral, pointing up: its incentre a third of its height up from its base, and
            // the whole set down by half the difference between the corner's distance and the
            // base's, so its top and its base are as far from the box's centre
            let side = TRIANGLE_SIDE_PX * unit;
            let apothem = side / (2.0 * 3f64.sqrt());
            let up = -std::f64::consts::FRAC_PI_2;
            vec![Piece::regular(x, y + apothem / 2.0, apothem, 3, up)]
        }
        Symbol::Square => {
            let half = SQUARE_SIDE_PX / 2.0 * unit;
            vec![Piece::regular(x, y, half, 4, std::f64::consts::FRAC_PI_4)]
        }
        Symbol::Cross => {
            // each stroke a rectangle along a diagonal whose outer corners reach the box's sides:
            // half its length plus half its width, across a diagonal, is half the box
            let half_width = CROSS_STROKE_PX / 2.0 * unit;
            let half_length = circle.r * std::f64::consts::SQRT_2 - half_width;
            let k = std::f64::consts::FRAC_1_SQRT_2;
            [(k, k), (k, -k)]
                .into_iter()
                .map(|(dx, dy)| {
                    // along the stroke (dx, dy), across it (-dy, dx); the middle line's ends the
                    // anchors, shrunk to nothing at half the width
                    let (nx, ny) = (-dy, dx);
                    let reach = half_length - half_width;
                    let (ax, ay) = (x + reach * dx, y + reach * dy);
                    let (bx, by) = (x - reach * dx, y - reach * dy);
                    Piece {
                        anchors: vec![(ax, ay), (bx, by), (bx, by), (ax, ay)],
                        miters: vec![
                            (dx + nx, dy + ny),
                            (-dx + nx, -dy + ny),
                            (-dx - nx, -dy - ny),
                            (dx - nx, dy - ny),
                        ],
                        r: half_width,
                    }
                })
                .collect()
        }
    }
}

/// A symbol's triangles on a surface of `size`, in `circle`'s box: its colour when it is `on`
/// (the circle: the overlay shown; the triangle, the square and the X: able to act), grey when
/// not; at `scale` (the rim's width). On an sRGB target the colours are given in linear
/// light. The outer bands of every piece come first, so where the X's strokes cross each one's
/// inside covers the other's rim.
pub fn triangles(
    circle: Circle,
    symbol: Symbol,
    on: bool,
    scale: f64,
    size: (u32, u32),
    srgb: bool,
) -> Vec<f32> {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    // surface coordinates: pixel i covers i to i + 1, so the centre at 14 sits between pixels
    let clip = |(x, y): (f64, f64)| [(x / w * 2.0 - 1.0) as f32, (1.0 - y / h * 2.0) as f32];
    let channel = |c: u8| {
        let c = f32::from(c) / 255.0;
        if srgb { linear(c) } else { c }
    };
    let rgb = |(r, g, b): (u8, u8, u8)| [channel(r), channel(g), channel(b)];
    let (fill, rim) = symbol_colours(symbol, on);
    let (fill, rim) = (rgb(fill), rgb(rim));
    let tone = |t: Tone| if t == Tone::Fill { fill } else { rim };
    let pieces = pieces(circle, symbol);
    let bands: Vec<Vec<(f64, Tone, f64)>> = pieces.iter().map(|p| profile(p.r, scale)).collect();
    let rings = bands.iter().map(|b| b.len() - 1).max().unwrap_or(0);
    let corners: usize = pieces.iter().map(|p| p.anchors.len()).sum();
    let mut out = Vec::with_capacity(rings * corners * 6 * VERTEX_FLOATS);
    let mut vertex = |at: [f32; 2], t: Tone, alpha: f64| {
        out.extend_from_slice(&at);
        out.extend_from_slice(&tone(t));
        out.push(alpha as f32);
    };
    for ring in (0..rings).rev() {
        for (piece, bands) in pieces.iter().zip(&bands) {
            let Some(pair) = bands.get(ring..ring + 2) else {
                continue;
            };
            let ((r0, t0, a0), (r1, t1, a1)) = (pair[0], pair[1]);
            let n = piece.anchors.len();
            for i in 0..n {
                let (o0, o1) = (clip(piece.corner(i, r1)), clip(piece.corner(i + 1, r1)));
                if r0 <= 0.0 && piece.anchors[i] == piece.anchors[(i + 1) % n] {
                    // a fan from the anchor the two corners shrink to
                    vertex(clip(piece.anchors[i]), t0, a0);
                    vertex(o0, t1, a1);
                    vertex(o1, t1, a1);
                } else {
                    let (i0, i1) = (clip(piece.corner(i, r0)), clip(piece.corner(i + 1, r0)));
                    vertex(i0, t0, a0);
                    vertex(o0, t1, a1);
                    vertex(i1, t0, a0);
                    vertex(i1, t0, a0);
                    vertex(o0, t1, a1);
                    vertex(o1, t1, a1);
                }
            }
        }
    }
    out
}

/// The four symbols' triangles, left to right, as the painter draws them over the scheme: each in
/// its own box at `scale`, coloured as `chrome` says it is ([`Chrome::lit`]: the circle red while
/// the shell's text is shown, the triangle, the square and the X while each can act) and grey
/// otherwise.
pub fn symbols(chrome: Chrome, scale: f64, size: (u32, u32), srgb: bool) -> Vec<f32> {
    let mut shapes = Vec::new();
    for symbol in Symbol::ALL {
        shapes.extend(triangles(
            controls::symbol(symbol, scale),
            symbol,
            chrome.lit(symbol),
            scale,
            size,
            srgb,
        ));
    }
    shapes
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_core::controls::symbol;
    use xiu_core::overlay::circle;

    /// A vertex in pixels: x, y, its colour (0-255) and its alpha.
    type Point = (f64, f64, (u8, u8, u8), f32);

    /// Each vertex back in pixels, with its colour and alpha.
    fn points(v: &[f32], size: (u32, u32)) -> Vec<Point> {
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        let byte = |c: f32| (c * 255.0).round() as u8;
        v.chunks(VERTEX_FLOATS)
            .map(|c| {
                (
                    (f64::from(c[0]) + 1.0) / 2.0 * w,
                    (1.0 - f64::from(c[1])) / 2.0 * h,
                    (byte(c[2]), byte(c[3]), byte(c[4])),
                    c[5],
                )
            })
            .collect()
    }

    /// What the triangles leave at (`x`, `y`) as they are drawn in order: the last one over the
    /// point (every band but the outer edge is opaque, so the last one is what shows), its colour
    /// (0-255) and alpha interpolated there; none where none is.
    fn sample(pts: &[Point], x: f64, y: f64) -> Option<([f64; 3], f64)> {
        let mut seen = None;
        for t in pts.chunks(3) {
            let (p, q, r) = (t[0], t[1], t[2]);
            let det = (q.1 - r.1) * (p.0 - r.0) + (r.0 - q.0) * (p.1 - r.1);
            if det.abs() < 1e-9 {
                continue;
            }
            let l0 = ((q.1 - r.1) * (x - r.0) + (r.0 - q.0) * (y - r.1)) / det;
            let l1 = ((r.1 - p.1) * (x - r.0) + (p.0 - r.0) * (y - r.1)) / det;
            let l2 = 1.0 - l0 - l1;
            if l0 < -1e-9 || l1 < -1e-9 || l2 < -1e-9 {
                continue;
            }
            let mix = |a: f64, b: f64, c: f64| l0 * a + l1 * b + l2 * c;
            let rgb = [0, 1, 2].map(|k| {
                let ch = |pt: Point| f64::from([pt.2.0, pt.2.1, pt.2.2][k]);
                mix(ch(p), ch(q), ch(r))
            });
            seen = Some((rgb, mix(f64::from(p.3), f64::from(q.3), f64::from(r.3))));
        }
        seen
    }

    /// How far (`x`, `y`) is outside each convex piece of `sym` as the user asked for it, drawn
    /// in the 12 px box centred on (`cx`, `cy`) at scale `s` (negative: inside); each piece's
    /// distance is its edges' largest, as a convex shape's mitred outline has it. Written from
    /// the request, not from the code: a circle 12 across; an equilateral triangle as wide as the
    /// box, pointing up, its top and its base as far above and below the centre; a square 10 on
    /// a side; an X of two strokes 4 wide along the diagonals whose corners reach the box's sides.
    fn outside(sym: Symbol, cx: f64, cy: f64, s: f64, x: f64, y: f64) -> Vec<f64> {
        let (dx, dy) = (x - cx, y - cy);
        match sym {
            Symbol::Circle => vec![(dx * dx + dy * dy).sqrt() - 6.0 * s],
            Symbol::Triangle => {
                let height = 12.0 * s * 3f64.sqrt() / 2.0;
                let top = (0.0, -height / 2.0);
                let left = (-6.0 * s, height / 2.0);
                let right = (6.0 * s, height / 2.0);
                let edge = |a: (f64, f64), b: (f64, f64)| {
                    // outward: the edges taken clockwise (y down), the normal to their left
                    let (ex, ey) = (b.0 - a.0, b.1 - a.1);
                    let len = (ex * ex + ey * ey).sqrt();
                    (ey * (dx - a.0) - ex * (dy - a.1)) / len
                };
                vec![edge(top, right).max(edge(right, left)).max(edge(left, top))]
            }
            Symbol::Square => vec![dx.abs().max(dy.abs()) - 5.0 * s],
            Symbol::Cross => {
                let k = std::f64::consts::FRAC_1_SQRT_2;
                let half_width = 2.0 * s;
                // (length + width) / 2 across a diagonal = 6: the outer corners on the box's sides
                let half_length = 6.0 * s / k - half_width;
                [(k, k), (k, -k)]
                    .map(|(ux, uy)| {
                        let along = dx * ux + dy * uy;
                        let across = -dx * uy + dy * ux;
                        (along.abs() - half_length).max(across.abs() - half_width)
                    })
                    .to_vec()
            }
        }
    }

    /// Draws `sym` at scale `s`, `on` or not, and holds every sample around its box to the shape
    /// asked for: opaque half a pixel inside, nothing half a pixel outside, the alpha falling
    /// across the edge's pixel, the fill inside the rim and the rim's colour at the edge.
    fn holds_its_shape(sym: Symbol, s: f64, on: bool) {
        let size = (400, 200);
        let c = symbol(sym, s);
        let pts = points(&triangles(c, sym, on, s, size, false), size);
        let (fill, rim) = symbol_colours(sym, on);
        let byte = |(r, g, b): (u8, u8, u8)| [f64::from(r), f64::from(g), f64::from(b)];
        let (fill, rim) = (byte(fill), byte(rim));
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1.0);
        let rim_w = (RIM_PX * s).max(1.0);
        // the circle is a polygon of many sides: its edge within a few hundredths of a pixel
        let tol = if sym == Symbol::Circle { 0.06 } else { 0.01 };
        let (mut opaque, mut drawn) = (0, 0);
        let step = 0.5;
        let mut y = c.y - c.r - 3.0 + 0.125;
        while y < c.y + c.r + 3.0 {
            let mut x = c.x - c.r - 3.0 + 0.125;
            while x < c.x + c.r + 3.0 {
                let d = outside(sym, c.x, c.y, s, x, y);
                let sd = d.iter().copied().fold(f64::INFINITY, f64::min);
                let got = sample(&pts, x, y);
                let at = format!("{sym:?} {s} {on}: {x},{y} ({sd:.3} outside)");
                if sd < -0.5 - tol {
                    let (rgb, a) = got.unwrap_or_else(|| panic!("{at}: not drawn"));
                    assert!(a > 0.999, "{at}: alpha {a}");
                    opaque += 1;
                    if sd < -(rim_w + 0.5) - tol {
                        assert!(near(rgb, fill), "{at}: {rgb:?}, not the fill");
                    }
                }
                if sd > -rim_w + 0.5 + tol
                    && let Some((rgb, a)) = got
                    && a > 1e-3
                {
                    assert!(near(rgb, rim), "{at}: {rgb:?}, not the rim");
                }
                if sd > 0.5 + tol {
                    assert!(got.is_none_or(|(_, a)| a < 1e-3), "{at}: drawn {got:?}");
                }
                // across the edge's pixel the alpha falls from 1 to 0 (where only one piece's
                // edge is near: where the X's strokes meet, both are drawn)
                let edges = d.iter().filter(|e| **e <= 0.5 + tol).count();
                if (-0.5 + tol..0.5 - tol).contains(&sd) && edges == 1 {
                    let (_, a) = got.unwrap_or_else(|| panic!("{at}: not drawn"));
                    assert!((a - (0.5 - sd)).abs() < tol * 2.0, "{at}: alpha {a}");
                }
                if got.is_some_and(|(_, a)| a > 1e-3) {
                    drawn += 1;
                }
                x += step;
            }
            y += step;
        }
        assert!(
            opaque > 0 && drawn >= opaque,
            "{sym:?} {s}: {opaque} {drawn}"
        );
    }

    #[test]
    fn each_symbol_is_drawn_as_its_shape_in_its_box_at_every_scale() {
        // the circle, an upward triangle, a square, an X (the user, 2026-12-06), each where the
        // controls put it, filled to its rim and anti-aliased across one pixel
        for sym in Symbol::ALL {
            for s in [1.0, 1.5, 2.0] {
                holds_its_shape(sym, s, true);
            }
            holds_its_shape(sym, 1.0, false);
        }
    }

    #[test]
    fn every_symbol_fits_its_12_px_box_and_reaches_across_most_of_it() {
        for sym in Symbol::ALL {
            for s in [1.0, 1.5, 2.0] {
                let c = symbol(sym, s);
                let pts = points(&triangles(c, sym, true, s, (400, 200), false), (400, 200));
                for (x, y, _, a) in &pts {
                    // every opaque corner in the box; the clear outer edge at most a pixel past
                    // it (a sharp corner's mitre)
                    let slack = if *a >= 1.0 { 1e-3 } else { 1.0 + 1e-3 };
                    assert!((x - c.x).abs() <= c.r + slack, "{sym:?} {s}: x {x}");
                    assert!((y - c.y).abs() <= c.r + slack, "{sym:?} {s}: y {y}");
                }
                // the shape's own edge (its pieces' corners where alpha is half): inside the box,
                // centred in it, and about the circle's size, across at least 10 of its 12 px
                // both ways
                let (mut left, mut right, mut top, mut bottom) =
                    (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
                for piece in pieces(c, sym) {
                    for i in 0..piece.anchors.len() {
                        let (x, y) = piece.corner(i, piece.r);
                        left = left.min(x);
                        right = right.max(x);
                        top = top.min(y);
                        bottom = bottom.max(y);
                    }
                }
                let e = 1e-9;
                assert!(
                    left >= c.x - c.r - e && right <= c.x + c.r + e,
                    "{sym:?} {s}"
                );
                assert!(
                    top >= c.y - c.r - e && bottom <= c.y + c.r + e,
                    "{sym:?} {s}"
                );
                assert!(
                    right - left >= 10.0 * s - e && bottom - top >= 10.0 * s - e,
                    "{sym:?} {s}: {left},{top} to {right},{bottom}"
                );
                // (a circle of an odd number of segments is a hair off across)
                let off = if sym == Symbol::Circle {
                    0.01 * c.r
                } else {
                    1e-9
                };
                assert!(((left + right) / 2.0 - c.x).abs() < off, "{sym:?} {s}");
                assert!(((top + bottom) / 2.0 - c.y).abs() < off, "{sym:?} {s}");
            }
        }
    }

    #[test]
    fn the_colours_are_red_green_blue_and_yellow_and_the_same_grey_when_off() {
        assert_eq!(colours(true), ((0xFF, 0x5F, 0x57), (0xE0, 0x44, 0x3E)));
        assert_eq!(colours(false), ((0xD0, 0xD0, 0xD0), (0xB8, 0xB8, 0xB8)));
        assert_eq!(
            symbol_colours(Symbol::Triangle, true),
            ((0x28, 0xC8, 0x40), (0x1A, 0xAB, 0x29))
        );
        assert_eq!(
            symbol_colours(Symbol::Square, true),
            ((0x3D, 0x8B, 0xFF), (0x2A, 0x6F, 0xDB))
        );
        assert_eq!(
            symbol_colours(Symbol::Cross, true),
            ((0xFE, 0xBC, 0x2E), (0xDE, 0xA1, 0x23))
        );
        assert_eq!(symbol_colours(Symbol::Circle, true), colours(true));
        for sym in Symbol::ALL {
            assert_eq!(symbol_colours(sym, false), colours(false), "{sym:?}");
            // "RGBY": red, green, blue, yellow by their strongest channels
            let ((r, g, b), _) = symbol_colours(sym, true);
            let want = match sym {
                Symbol::Circle => r > g && r > b,
                Symbol::Triangle => g > r && g > b,
                Symbol::Square => b > r && b > g,
                Symbol::Cross => r > b && g > b && r.abs_diff(g) < 0x50,
            };
            assert!(want, "{sym:?}");
            // drawn in its colours only
            let c = symbol(sym, 1.0);
            for on in [true, false] {
                let (fill, rim) = symbol_colours(sym, on);
                let pts = points(&triangles(c, sym, on, 1.0, (400, 200), false), (400, 200));
                assert!(
                    pts.iter().all(|p| p.2 == fill || p.2 == rim),
                    "{sym:?} {on}"
                );
            }
        }
    }

    #[test]
    fn the_circle_is_drawn_as_it_always_was_a_fan_then_rings() {
        // the circle's vertices are the dot's of 0.23.0, its bands outer first
        for scale in [1.0, 1.5, 2.0] {
            let c = circle(scale);
            let size = (800, 600);
            for shown in [true, false] {
                let (fill, rim) = colours(shown);
                let v = triangles(c, Symbol::Circle, shown, scale, size, false);
                assert_eq!(v.len() % (3 * VERTEX_FLOATS), 0);
                let pts = points(&v, size);
                // the centre is drawn, opaque, in the fill
                assert!(pts.iter().any(|p| (p.0 - c.x).abs() < 1e-3
                    && (p.1 - c.y).abs() < 1e-3
                    && p.2 == fill
                    && p.3 == 1.0));
                let rim_in = c.r - (RIM_PX * scale).max(1.0);
                for (x, y, rgb, a) in &pts {
                    let d = ((x - c.x).powi(2) + (y - c.y).powi(2)).sqrt();
                    assert!(
                        d <= c.r + 0.5 + 1e-3,
                        "{scale}: a vertex at {d} from the centre"
                    );
                    assert!(*rgb == fill || *rgb == rim, "{scale} {shown}: {rgb:?}");
                    // the fill inside the rim, the rim from its edge out, opaque but at the edge
                    if d < rim_in - 0.5 - 1e-3 {
                        assert_eq!((*rgb, *a), (fill, 1.0), "{scale} {shown} {d}");
                    }
                    if d > rim_in + 0.5 - 1e-3 {
                        assert_eq!(*rgb, rim, "{scale} {shown} {d}");
                    }
                    if d < c.r - 0.5 - 1e-3 {
                        assert_eq!(*a, 1.0);
                    }
                    if d > c.r + 0.5 - 1e-3 {
                        assert_eq!(*a, 0.0);
                    }
                }
                // a fan of one triangle a segment, then two a segment for every other band
                let n = segments(c.r);
                let bands = profile(c.r, scale).len() - 1;
                assert_eq!(v.len(), (3 + 6 * (bands - 1)) * n * VERTEX_FLOATS);
            }
        }
    }

    #[test]
    fn the_x_s_strokes_cover_each_other_s_rim_where_they_cross() {
        // the outer bands of both strokes first: at the crossing only the fill shows
        for s in [1.0, 2.0] {
            let c = symbol(Symbol::Cross, s);
            let pts = points(
                &triangles(c, Symbol::Cross, true, s, (400, 200), false),
                (400, 200),
            );
            let (fill, _) = symbol_colours(Symbol::Cross, true);
            let fill = [f64::from(fill.0), f64::from(fill.1), f64::from(fill.2)];
            // on the first stroke's middle line, where the second's rim would cross it
            let k = std::f64::consts::FRAC_1_SQRT_2;
            for t in [-1.5, -1.0, 1.0, 1.5] {
                let (x, y) = (c.x + t * s * k, c.y + t * s * k);
                let (rgb, a) = sample(&pts, x, y).expect("drawn");
                assert!(a > 0.999, "{s} {t}");
                assert!(
                    (0..3).all(|i| (rgb[i] - fill[i]).abs() < 1.0),
                    "{s} {t}: {rgb:?}"
                );
            }
        }
    }

    #[test]
    fn the_profile_is_a_disc_with_a_rim_of_one_logical_pixel() {
        // at scale 2: radius 12, the rim from 10 (blended across 9.5 to 10.5), its edge 11.5 to 12.5
        let p = profile(12.0, 2.0);
        assert_eq!(
            p,
            vec![
                (0.0, Tone::Fill, 1.0),
                (9.5, Tone::Fill, 1.0),
                (10.5, Tone::Rim, 1.0),
                (11.5, Tone::Rim, 1.0),
                (12.5, Tone::Rim, 0.0),
            ]
        );
        // at scale 1 the rim is one pixel: its blend meets the edge, no empty band
        let p = profile(6.0, 1.0);
        assert_eq!(
            p,
            vec![
                (0.0, Tone::Fill, 1.0),
                (4.5, Tone::Fill, 1.0),
                (5.5, Tone::Rim, 1.0),
                (6.5, Tone::Rim, 0.0),
            ]
        );
        assert!(p.windows(2).all(|w| w[1].0 > w[0].0));
    }

    #[test]
    fn a_bigger_circle_has_more_segments_and_srgb_gets_linear_colour() {
        assert_eq!(segments(1.0), 48);
        assert_eq!(segments(6.0), 48);
        assert!(segments(18.0) > segments(6.0));
        assert_eq!(segments(10_000.0), 256);
        for sym in Symbol::ALL {
            let c = symbol(sym, 1.0);
            let plain = triangles(c, sym, true, 1.0, (100, 100), false);
            let srgb = triangles(c, sym, true, 1.0, (100, 100), true);
            assert_eq!(plain.len(), srgb.len());
            assert!(srgb[3] < plain[3], "{sym:?}");
            assert_eq!(srgb[5], plain[5], "alpha is not converted");
        }
    }

    /// The review's m3 (2026-12-07): the painter's shapes colour each symbol as the user's rule
    /// says, written out here rather than read from `Chrome::lit`: natively the triangle green,
    /// the square blue and the X yellow always; in a browser the triangle and the X grey, the
    /// square blue only where the page may go full screen; the circle red only while the text is
    /// shown. The colour at each symbol's centre is its fill's.
    #[test]
    fn the_painter_colours_each_symbol_as_what_it_can_do_where_xiu_runs() {
        use xiu_core::controls::Host;
        let size = (480, 96);
        for s in [1.0, 2.0] {
            for overlay in [true, false] {
                let red = if overlay { ON_FILL } else { OFF_FILL };
                for (host, full_screen, want) in [
                    (
                        Host::Native,
                        true,
                        [red, GREEN_FILL, BLUE_FILL, YELLOW_FILL],
                    ),
                    (Host::Browser, true, [red, OFF_FILL, BLUE_FILL, OFF_FILL]),
                    (Host::Browser, false, [red, OFF_FILL, OFF_FILL, OFF_FILL]),
                ] {
                    let chrome = Chrome::new(overlay, host, full_screen);
                    let pts = points(&symbols(chrome, s, size, false), size);
                    for (sym, want) in Symbol::ALL.into_iter().zip(want) {
                        let c = symbol(sym, s);
                        let (rgb, alpha) = sample(&pts, c.x, c.y).expect("drawn");
                        let got = rgb.map(|v| v.round() as u8);
                        assert_eq!(
                            (got[0], got[1], got[2]),
                            want,
                            "{s} {overlay} {host:?} {full_screen} {sym:?}"
                        );
                        assert!((alpha - 1.0).abs() < 1e-6);
                    }
                    // and the same shapes, in the same order, as each symbol drawn alone
                    let alone: Vec<f32> = Symbol::ALL
                        .into_iter()
                        .flat_map(|sym| {
                            triangles(symbol(sym, s), sym, chrome.lit(sym), s, size, false)
                        })
                        .collect();
                    assert_eq!(symbols(chrome, s, size, false), alone);
                }
            }
        }
    }
}
