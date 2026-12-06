//! The window's controls (0.22.7, [`xiu_core::controls`]) drawn as Windows 11's caption buttons in
//! its dark theme: minimise, maximise (or restore) and close in the top-right corner, each a white
//! glyph of 1 px strokes on no background at rest; white at 6% behind it under the pointer and 4%
//! while pressed, and for close #C42B1C under the pointer and #C42B1C at 90% while pressed. A
//! button that does nothing where Xiu runs (minimise and close in a browser) is drawn with its
//! glyph at 36% and never lights. Where each part is comes from xiu-core; here are the colours
//! and the triangles, in the backdrop's vertex format (clip-space place, then RGBA), drawn in its
//! pass with the symbols in the upper-left corner.
//!
//! The glyphs are drawn as shapes, not from Microsoft's Segoe Fluent Icons (not bundled, D21):
//! straight strokes as whole-pixel rectangles (crisp), the X's diagonals and the squares' rounded
//! corners anti-aliased by their geometry (a band one pixel wide whose alpha falls to 0 across
//! it, as the symbols' edges), so no multisampling is needed.

use xiu_core::controls::{Button, Chrome, Glyph, Look, Shape, button, glyph};

use crate::backdrop::{VERTEX_FLOATS, linear};

/// A glyph's colour: white, as Windows 11's dark caption buttons (also over close's red).
pub const GLYPH: (u8, u8, u8) = (0xFF, 0xFF, 0xFF);
/// The background of minimise and maximise under the pointer: white at 6%.
pub const HOVER: ((u8, u8, u8), f32) = ((0xFF, 0xFF, 0xFF), 0.06);
/// ... and while pressed: white at 4%.
pub const PRESSED: ((u8, u8, u8), f32) = ((0xFF, 0xFF, 0xFF), 0.04);
/// Close's background under the pointer: #C42B1C.
pub const CLOSE_HOVER: ((u8, u8, u8), f32) = ((0xC4, 0x2B, 0x1C), 1.0);
/// ... and while pressed: #C42B1C at 90%.
pub const CLOSE_PRESSED: ((u8, u8, u8), f32) = ((0xC4, 0x2B, 0x1C), 0.9);
/// A disabled button's glyph is drawn at this opacity.
pub const DISABLED_ALPHA: f32 = 0.36;

/// How many segments a rounded corner's quarter circle is made of.
const CORNER_SEGMENTS: usize = 8;

/// A button's background when it `look`s so: none at rest or disabled.
pub fn background(b: Button, look: Look) -> Option<((u8, u8, u8), f32)> {
    match (b, look) {
        (_, Look::Rest | Look::Disabled) => None,
        (Button::Close, Look::Hover) => Some(CLOSE_HOVER),
        (Button::Close, Look::Pressed) => Some(CLOSE_PRESSED),
        (_, Look::Hover) => Some(HOVER),
        (_, Look::Pressed) => Some(PRESSED),
    }
}

/// The glyph's opacity when its button `look`s so.
pub fn glyph_alpha(look: Look) -> f32 {
    if look == Look::Disabled {
        DISABLED_ALPHA
    } else {
        1.0
    }
}

/// Triangles in surface pixels, made into the backdrop's vertices; while `clip` holds half-planes
/// (a, b, c: kept where a x + b y <= c) every quad is cut to them first.
struct Mesh {
    out: Vec<f32>,
    w: f64,
    h: f64,
    srgb: bool,
    clip: Vec<(f64, f64, f64)>,
}

/// A polygon cut to a half-plane (a x + b y <= c), each new corner's alpha interpolated (alpha is
/// linear across a quad of a line, so it stays exact).
fn cut(poly: &[(f64, f64, f32)], (a, b, c): (f64, f64, f64)) -> Vec<(f64, f64, f32)> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    for (i, &p) in poly.iter().enumerate() {
        let q = poly[(i + 1) % poly.len()];
        let (dp, dq) = (a * p.0 + b * p.1 - c, a * q.0 + b * q.1 - c);
        if dp <= 0.0 {
            out.push(p);
        }
        if (dp < 0.0 && dq > 0.0) || (dp > 0.0 && dq < 0.0) {
            let t = dp / (dp - dq);
            out.push((
                p.0 + (q.0 - p.0) * t,
                p.1 + (q.1 - p.1) * t,
                p.2 + (q.2 - p.2) * t as f32,
            ));
        }
    }
    out
}

impl Mesh {
    fn vertex(&mut self, (x, y): (f64, f64), (r, g, b): (u8, u8, u8), alpha: f32) {
        let channel = |c: u8| {
            let c = f32::from(c) / 255.0;
            if self.srgb { linear(c) } else { c }
        };
        let (cr, cg, cb) = (channel(r), channel(g), channel(b));
        self.out.extend_from_slice(&[
            (x / self.w * 2.0 - 1.0) as f32,
            (1.0 - y / self.h * 2.0) as f32,
            cr,
            cg,
            cb,
            alpha,
        ]);
    }

    /// A quad of four corners in order around it, each with its alpha (cut to the clip, if any).
    fn quad(&mut self, p: [(f64, f64); 4], a: [f32; 4], rgb: (u8, u8, u8)) {
        if self.clip.is_empty() {
            for i in [0, 1, 2, 0, 2, 3] {
                self.vertex(p[i], rgb, a[i]);
            }
            return;
        }
        let mut poly: Vec<(f64, f64, f32)> = (0..4).map(|i| (p[i].0, p[i].1, a[i])).collect();
        for plane in self.clip.clone() {
            poly = cut(&poly, plane);
            if poly.len() < 3 {
                return;
            }
        }
        for i in 1..poly.len() - 1 {
            for v in [poly[0], poly[i], poly[i + 1]] {
                self.vertex((v.0, v.1), rgb, v.2);
            }
        }
    }

    /// A rectangle from `left`,`top` to `right`,`bottom`, in one colour and alpha (nothing when it
    /// has no area).
    fn rect(
        &mut self,
        (left, top, right, bottom): (f64, f64, f64, f64),
        rgb: (u8, u8, u8),
        a: f32,
    ) {
        if right <= left || bottom <= top {
            return;
        }
        self.quad(
            [(left, top), (right, top), (right, bottom), (left, bottom)],
            [a; 4],
            rgb,
        );
    }

    /// A line `width` wide from one point to another, opaque (at `a`) across its width less a
    /// pixel and fading to clear over a pixel on each side.
    fn line(&mut self, from: (f64, f64), to: (f64, f64), width: f64, rgb: (u8, u8, u8), a: f32) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len == 0.0 {
            return;
        }
        let (nx, ny) = (-dy / len, dx / len);
        let core = (width / 2.0 - 0.5).max(0.0);
        let edge = width / 2.0 + 0.5;
        let at = |p: (f64, f64), k: f64| (p.0 + nx * k, p.1 + ny * k);
        // the opaque core, then a band each side from it out to clear
        if core > 0.0 {
            self.quad(
                [at(from, -core), at(to, -core), at(to, core), at(from, core)],
                [a; 4],
                rgb,
            );
        }
        for side in [-1.0, 1.0] {
            self.quad(
                [
                    at(from, side * core),
                    at(to, side * core),
                    at(to, side * edge),
                    at(from, side * edge),
                ],
                [a, a, 0.0, 0.0],
                rgb,
            );
        }
    }

    /// A quarter of a ring around `centre` from radius `inner` to `outer`, between the angles
    /// `from` and `from` + 90°, with its edges fading over a pixel (to the centre when `inner` is
    /// within half a pixel of it).
    fn corner(
        &mut self,
        centre: (f64, f64),
        inner: f64,
        outer: f64,
        from: f64,
        rgb: (u8, u8, u8),
        a: f32,
    ) {
        let mut profile: Vec<(f64, f32)> = Vec::new();
        if inner > 0.5 {
            profile.push((inner - 0.5, 0.0));
            profile.push((inner + 0.5, a));
        } else {
            profile.push((0.0, a));
        }
        let solid = (outer - 0.5).max(profile.last().map_or(0.0, |p| p.0));
        if solid > profile.last().map_or(0.0, |p| p.0) {
            profile.push((solid, a));
        }
        profile.push((outer + 0.5, 0.0));
        let point = |i: usize, r: f64| {
            let t = from + std::f64::consts::FRAC_PI_2 * i as f64 / CORNER_SEGMENTS as f64;
            (centre.0 + r * t.cos(), centre.1 + r * t.sin())
        };
        for band in profile.windows(2) {
            let ((r0, a0), (r1, a1)) = (band[0], band[1]);
            for i in 0..CORNER_SEGMENTS {
                self.quad(
                    [
                        point(i, r0),
                        point(i, r1),
                        point(i + 1, r1),
                        point(i + 1, r0),
                    ],
                    [a0, a1, a1, a0],
                    rgb,
                );
            }
        }
    }

    /// The outline of a square from `left`,`top`, `side` across, a stroke wide, its corners
    /// rounded to `radius`.
    fn rounded_square(
        &mut self,
        (left, top, side): (f64, f64, f64),
        stroke: f64,
        radius: f64,
        rgb: (u8, u8, u8),
        a: f32,
    ) {
        let (right, bottom) = (left + side, top + side);
        let r = radius.min(side / 2.0);
        let inner = (r - stroke).max(0.0);
        self.rect((left + r, top, right - r, top + stroke), rgb, a);
        self.rect((left + r, bottom - stroke, right - r, bottom), rgb, a);
        self.rect((left, top + r, left + stroke, bottom - r), rgb, a);
        self.rect((right - stroke, top + r, right, bottom - r), rgb, a);
        use std::f64::consts::{FRAC_PI_2, PI};
        for (centre, from) in [
            ((left + r, top + r), PI),
            ((right - r, top + r), PI + FRAC_PI_2),
            ((right - r, bottom - r), 0.0),
            ((left + r, bottom - r), FRAC_PI_2),
        ] {
            self.corner(centre, inner, r, from, rgb, a);
        }
    }

    /// A button's glyph, white at `a`.
    fn glyph(&mut self, g: &Glyph, a: f32) {
        let (l, t, side, st) = (g.left, g.top, g.side, g.stroke);
        match g.shape {
            Shape::Minimise => {
                // across the middle
                let y = t + ((side - st) / 2.0).floor();
                self.rect((l, y, l + side, y + st), GLYPH, a);
            }
            Shape::Maximise => self.rounded_square((l, t, side), st, g.radius, GLYPH, a),
            Shape::Restore => {
                let (off, r) = (g.offset, g.radius.min((side - g.offset) / 2.0));
                let small = side - off;
                // the square in front, low and left
                self.rounded_square((l, t + off, small), st, r, GLYPH, a);
                // the one behind, up and right: what the front one does not hide
                let (bl, br, bb) = (l + off, l + side, t + small);
                let front_right = l + small;
                let inner = (r - st).max(0.0);
                use std::f64::consts::{FRAC_PI_2, PI};
                // its top edge and its right edge, whole
                self.rect((bl + r, t, br - r, t + st), GLYPH, a);
                self.rect((br - st, t + r, br, bb - r), GLYPH, a);
                self.corner((bl + r, t + r), inner, r, PI, GLYPH, a);
                self.corner((br - r, t + r), inner, r, PI + FRAC_PI_2, GLYPH, a);
                self.corner((br - r, bb - r), inner, r, 0.0, GLYPH, a);
                // its left edge down to the front's top, its bottom edge in from the front's right
                self.rect((bl, t + r, bl + st, t + off), GLYPH, a);
                self.rect((front_right, bb - st, br - r, bb), GLYPH, a);
            }
            Shape::Close => {
                // each diagonal only in the two quarters of the box where it is the nearer one, so
                // the crossing is covered once (a disabled X is 36% there too, not 59%): the
                // quarters meet on the bisectors of the two, the box's middle lines
                let (cx, cy) = (l + side / 2.0, t + side / 2.0);
                let (west, east) = ((1.0, 0.0, cx), (-1.0, 0.0, -cx));
                let (north, south) = ((0.0, 1.0, cy), (0.0, -1.0, -cy));
                // from a quarter pixel short of half a stroke in, so the X's ink fills the 10 x 10
                // box and no more, as the published glyph's (the corner pixels' middles lit, the
                // pixels outside the box not: each pixel is drawn as its middle is covered)
                let a0 = st / 2.0 - 0.25;
                let a1 = side - a0;
                let falling = ((l + a0, t + a0), (l + a1, t + a1));
                let rising = ((l + a1, t + a0), (l + a0, t + a1));
                for (line, quarter) in [
                    (falling, [west, north]),
                    (falling, [east, south]),
                    (rising, [east, north]),
                    (rising, [west, south]),
                ] {
                    self.clip = quarter.to_vec();
                    self.line(line.0, line.1, st, GLYPH, a);
                }
                self.clip.clear();
            }
        }
    }
}

/// The controls' triangles on a surface of `size` at `scale`, as `chrome` has them: nothing while
/// they are hidden. On an sRGB target the colours are given in linear light.
pub fn triangles(chrome: &Chrome, size: (u32, u32), scale: f64, srgb: bool) -> Vec<f32> {
    let mut mesh = Mesh {
        out: Vec::new(),
        w: f64::from(size.0.max(1)),
        h: f64::from(size.1.max(1)),
        srgb,
        clip: Vec::new(),
    };
    if !chrome.controls {
        return mesh.out;
    }
    for b in Button::ALL {
        let bounds = button(b, size.0, scale);
        let look = chrome.look(b);
        if let Some((rgb, a)) = background(b, look) {
            mesh.rect(
                (bounds.left, bounds.top, bounds.right, bounds.bottom),
                rgb,
                a,
            );
        }
        mesh.glyph(&glyph(b, chrome.restore, bounds, scale), glyph_alpha(look));
    }
    debug_assert_eq!(mesh.out.len() % (3 * VERTEX_FLOATS), 0);
    mesh.out
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_core::controls::{Bounds, Host};

    /// A vertex in pixels: x, y, its colour (0-255) and its alpha.
    type Point = (f64, f64, (u8, u8, u8), f32);

    const SIZE: (u32, u32) = (1280, 720);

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

    fn chrome(host: Host, restore: bool, hover: Option<Button>, pressed: Option<Button>) -> Chrome {
        Chrome::new(false, true, restore, host, hover, pressed)
    }

    fn size_at(scale: f64) -> (u32, u32) {
        (
            (f64::from(SIZE.0) * scale).round() as u32,
            (f64::from(SIZE.1) * scale).round() as u32,
        )
    }

    /// Whether a vertex is in the box, `slack` pixels around it (and the f32 round trip's
    /// thousandth).
    fn inside(p: &Point, b: Bounds, slack: f64) -> bool {
        let slack = slack + 1e-3;
        p.0 >= b.left - slack
            && p.0 <= b.right + slack
            && p.1 >= b.top - slack
            && p.1 <= b.bottom + slack
    }

    /// The box around the points with this colour and alpha.
    fn extent(pts: &[Point], rgb: (u8, u8, u8), a: f32) -> Option<Bounds> {
        let sel: Vec<&Point> = pts
            .iter()
            .filter(|p| p.2 == rgb && (p.3 - a).abs() < 1e-6)
            .collect();
        (!sel.is_empty()).then(|| Bounds {
            left: sel.iter().map(|p| p.0).fold(f64::MAX, f64::min),
            top: sel.iter().map(|p| p.1).fold(f64::MAX, f64::min),
            right: sel.iter().map(|p| p.0).fold(f64::MIN, f64::max),
            bottom: sel.iter().map(|p| p.1).fold(f64::MIN, f64::max),
        })
    }

    fn near(a: Bounds, b: Bounds) -> bool {
        [
            (a.left, b.left),
            (a.top, b.top),
            (a.right, b.right),
            (a.bottom, b.bottom),
        ]
        .iter()
        .all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn the_colours_are_windows_11_s_dark_caption_buttons() {
        assert_eq!(GLYPH, (255, 255, 255));
        assert_eq!(HOVER, ((255, 255, 255), 0.06));
        assert_eq!(PRESSED, ((255, 255, 255), 0.04));
        assert_eq!(CLOSE_HOVER, ((0xC4, 0x2B, 0x1C), 1.0));
        assert_eq!(CLOSE_PRESSED, ((0xC4, 0x2B, 0x1C), 0.9));
        assert_eq!(DISABLED_ALPHA, 0.36);
        for b in Button::ALL {
            assert_eq!(background(b, Look::Rest), None, "transparent at rest");
            assert_eq!(background(b, Look::Disabled), None);
        }
        assert_eq!(background(Button::Minimise, Look::Hover), Some(HOVER));
        assert_eq!(background(Button::Maximise, Look::Hover), Some(HOVER));
        assert_eq!(background(Button::Minimise, Look::Pressed), Some(PRESSED));
        assert_eq!(background(Button::Maximise, Look::Pressed), Some(PRESSED));
        assert_eq!(background(Button::Close, Look::Hover), Some(CLOSE_HOVER));
        assert_eq!(
            background(Button::Close, Look::Pressed),
            Some(CLOSE_PRESSED)
        );
        assert_eq!(glyph_alpha(Look::Disabled), 0.36);
        for look in [Look::Rest, Look::Hover, Look::Pressed] {
            assert_eq!(glyph_alpha(look), 1.0);
        }
    }

    #[test]
    fn hidden_controls_draw_nothing() {
        let hidden = Chrome::at_start(true, Host::Native);
        assert!(triangles(&hidden, SIZE, 1.0, false).is_empty());
    }

    #[test]
    fn at_rest_only_the_white_glyphs_are_drawn_each_in_its_box() {
        for s in [1.0, 1.25, 2.0] {
            let size = size_at(s);
            let pts = points(
                &triangles(&chrome(Host::Native, false, None, None), size, s, false),
                size,
            );
            assert!(!pts.is_empty());
            assert_eq!(pts.len() % 3, 0);
            for p in &pts {
                assert_eq!(p.2, GLYPH, "{s}: no background at rest");
                // in one of the three glyph boxes, give or take the anti-aliasing's pixel
                let in_one = Button::ALL.iter().any(|b| {
                    let g = glyph(*b, false, button(*b, size.0, s), s).bounds();
                    inside(p, g, 1.5)
                });
                assert!(in_one, "{s}: {p:?}");
            }
            // each button has its glyph, opaque
            for b in Button::ALL {
                let g = glyph(b, false, button(b, size.0, s), s).bounds();
                assert!(
                    pts.iter().any(|p| inside(p, g, 1.0) && p.3 == 1.0),
                    "{s} {b:?}"
                );
            }
        }
    }

    #[test]
    fn under_the_pointer_and_pressed_each_button_has_its_background_exactly_on_its_box() {
        for s in [1.0, 1.25, 2.0] {
            let size = size_at(s);
            for b in Button::ALL {
                let bx = button(b, size.0, s);
                for (hover, pressed, want) in [
                    (Some(b), None, background(b, Look::Hover).unwrap()),
                    (Some(b), Some(b), background(b, Look::Pressed).unwrap()),
                ] {
                    let pts = points(
                        &triangles(&chrome(Host::Native, false, hover, pressed), size, s, false),
                        size,
                    );
                    let got = extent(&pts, want.0, want.1).expect("a background");
                    assert!(near(got, bx), "{s} {b:?}: {got:?} vs {bx:?}");
                    // only that button's: the others are at rest
                    let others = pts
                        .iter()
                        .filter(|p| p.2 == want.0 && (p.3 - want.1).abs() < 1e-6)
                        .filter(|p| !inside(p, bx, 0.0))
                        .count();
                    assert_eq!(others, 0, "{s} {b:?}");
                }
            }
            // close: red under the pointer, red at 90% pressed; the glyph white over it
            let pts = points(
                &triangles(
                    &chrome(Host::Native, false, Some(Button::Close), None),
                    size,
                    s,
                    false,
                ),
                size,
            );
            assert!(pts.iter().any(|p| p.2 == (0xC4, 0x2B, 0x1C) && p.3 == 1.0));
            let close = glyph(Button::Close, false, button(Button::Close, size.0, s), s).bounds();
            assert!(
                pts.iter()
                    .any(|p| p.2 == GLYPH && p.3 == 1.0 && inside(p, close, 1.0)),
                "{s}: {close:?} {:?}",
                pts.iter()
                    .filter(|p| p.2 == GLYPH && p.3 == 1.0)
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn a_disabled_button_s_glyph_is_at_36_percent_and_never_lit() {
        for s in [1.0, 1.25, 2.0] {
            let size = size_at(s);
            // the pointer over close, in a browser: drawn as at rest, its glyph faint
            let pts = points(
                &triangles(
                    &chrome(Host::Browser, false, Some(Button::Close), None),
                    size,
                    s,
                    false,
                ),
                size,
            );
            for b in [Button::Minimise, Button::Close] {
                let g = glyph(b, false, button(b, size.0, s), s).bounds();
                let mine: Vec<&Point> = pts.iter().filter(|p| inside(p, g, 1.0)).collect();
                assert!(!mine.is_empty(), "{s} {b:?}");
                for p in mine {
                    assert_eq!(p.2, GLYPH, "{s} {b:?}");
                    assert!(p.3 <= 0.36 + 1e-6, "{s} {b:?}: {}", p.3);
                }
                assert!(
                    pts.iter()
                        .any(|p| inside(p, g, 1.0) && (p.3 - 0.36).abs() < 1e-6)
                );
            }
            // maximise is enabled: opaque
            let g = glyph(
                Button::Maximise,
                false,
                button(Button::Maximise, size.0, s),
                s,
            )
            .bounds();
            assert!(pts.iter().any(|p| inside(p, g, 1.0) && p.3 == 1.0));
            assert!(
                pts.iter().all(|p| p.2 == GLYPH),
                "{s}: no background anywhere"
            );
        }
    }

    /// The opaque vertices' box of a glyph alone.
    fn ink(g: &Glyph, size: (u32, u32)) -> Bounds {
        let mut mesh = Mesh {
            out: Vec::new(),
            w: f64::from(size.0),
            h: f64::from(size.1),
            srgb: false,
            clip: Vec::new(),
        };
        mesh.glyph(g, 1.0);
        extent(&points(&mesh.out, size), GLYPH, 1.0).unwrap()
    }

    #[test]
    fn the_glyphs_are_a_line_a_square_two_squares_and_an_x() {
        for s in [1.0, 1.25, 2.0] {
            let size = size_at(s);
            let bx = |b| button(b, size.0, s);
            let min = glyph(Button::Minimise, false, bx(Button::Minimise), s);
            let max = glyph(Button::Maximise, false, bx(Button::Maximise), s);
            let restore = glyph(Button::Maximise, true, bx(Button::Maximise), s);
            let close = glyph(Button::Close, false, bx(Button::Close), s);
            // minimise: one stroke across the whole width, in the middle
            let m = ink(&min, size);
            assert!(
                (m.left - min.left).abs() < 1e-3 && (m.right - min.left - min.side).abs() < 1e-3,
                "{s}"
            );
            assert!((m.bottom - m.top - min.stroke).abs() < 1e-3, "{s}");
            let mid = min.top + min.side / 2.0;
            assert!(m.top <= mid && m.bottom >= mid - 0.5, "{s}: {m:?} vs {mid}");
            // maximise: the whole box, its rounded corners inside it
            let x = ink(&max, size);
            assert!(near(x, max.bounds()), "{s}: {x:?}");
            // restore: the same box, but reaching it only with the back square's corner: the
            // front square (low and left) does not reach the top or the right
            let r = ink(&restore, size);
            assert!(r.left >= restore.left - 1e-3 && r.right <= restore.left + restore.side + 1e-3);
            assert!(r.top >= restore.top - 1e-3 && r.bottom <= restore.top + restore.side + 1e-3);
            let mut mesh = Mesh {
                out: Vec::new(),
                w: f64::from(size.0),
                h: f64::from(size.1),
                srgb: false,
                clip: Vec::new(),
            };
            mesh.glyph(&restore, 1.0);
            let pts = points(&mesh.out, size);
            let (off, side) = (restore.offset, restore.side);
            // nothing of the back square inside the front one (its rounded corners' half pixel
            // aside)
            let front = Bounds {
                left: restore.left + restore.stroke + 0.5,
                top: restore.top + off + restore.stroke + 0.5,
                right: restore.left + side - off - restore.stroke - 0.5,
                bottom: restore.top + side - restore.stroke - 0.5,
            };
            assert!(
                pts.iter()
                    .filter(|p| p.3 > 0.0)
                    .all(|p| !front.contains(p.0, p.1)),
                "{s}: the front square is hollow and nothing shows through it"
            );
            // the back square's top edge is above the front's, its right edge right of it
            assert!(
                pts.iter()
                    .any(|p| p.3 == 1.0 && (p.1 - restore.top).abs() < 1e-3)
            );
            assert!(
                pts.iter()
                    .any(|p| p.3 == 1.0 && (p.0 - (restore.left + side)).abs() < 1e-3)
            );
            // maximise's top edge starts at its left corner, restore's (the back square's) right
            // of the front square's left edge by the offset
            let top_edge = |pts: &[Point], g: &Glyph| {
                pts.iter()
                    .filter(|p| p.3 == 1.0 && (p.1 - g.top).abs() < 1e-3)
                    .map(|p| p.0)
                    .fold(f64::MAX, f64::min)
            };
            let mut mesh = Mesh {
                out: Vec::new(),
                w: f64::from(size.0),
                h: f64::from(size.1),
                srgb: false,
                clip: Vec::new(),
            };
            mesh.glyph(&max, 1.0);
            let max_pts = points(&mesh.out, size);
            assert!(
                top_edge(&max_pts, &max) <= max.left + max.radius + 1e-3,
                "{s}"
            );
            assert!(top_edge(&pts, &restore) >= restore.left + off - 1e-3, "{s}");
            // close: two diagonals corner to corner
            let mut mesh = Mesh {
                out: Vec::new(),
                w: f64::from(size.0),
                h: f64::from(size.1),
                srgb: false,
                clip: Vec::new(),
            };
            mesh.glyph(&close, 1.0);
            let pts = points(&mesh.out, size);
            let (l, t, sd) = (close.left, close.top, close.side);
            for corner in [(l, t), (l + sd, t), (l, t + sd), (l + sd, t + sd)] {
                assert!(
                    pts.iter().any(|p| p.3 > 0.0
                        && (p.0 - corner.0).abs() <= close.stroke
                        && (p.1 - corner.1).abs() <= close.stroke),
                    "{s}: {corner:?}"
                );
            }
            // its ink in its box: every inked vertex a quarter pixel or more inside it, so only
            // the anti-aliasing's clear edge reaches past it (the strokes end half a stroke in)
            let b = close.bounds();
            let inner = Bounds {
                left: b.left + 0.25,
                top: b.top + 0.25,
                right: b.right - 0.25,
                bottom: b.bottom - 0.25,
            };
            for p in pts.iter().filter(|p| p.3 > 0.0) {
                assert!(inside(p, inner, 0.0), "{s}: {p:?} out of {inner:?}");
            }
            // through the middle, and every inked vertex near one of the diagonals
            for p in pts.iter().filter(|p| p.3 > 0.0) {
                let (u, v) = (p.0 - l, p.1 - t);
                let d = ((u - v).abs()).min((u + v - sd).abs()) / std::f64::consts::SQRT_2;
                assert!(d <= close.stroke / 2.0 + 0.5 + 1e-3, "{s}: {p:?} {d}");
            }
        }
    }

    /// How many of the triangles (in pixels) hold the point strictly inside, among those with
    /// any ink.
    fn covering(pts: &[Point], (x, y): (f64, f64)) -> usize {
        pts.chunks(3)
            .filter(|t| t.iter().any(|p| p.3 > 0.0))
            .filter(|t| {
                let side = |a: &Point, b: &Point| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
                let (d0, d1, d2) = (side(&t[0], &t[1]), side(&t[1], &t[2]), side(&t[2], &t[0]));
                let e = 1e-6;
                (d0 > e && d1 > e && d2 > e) || (d0 < -e && d1 < -e && d2 < -e)
            })
            .count()
    }

    #[test]
    fn every_glyph_covers_each_point_once_so_a_disabled_one_is_36_percent_everywhere() {
        for s in [1.0, 1.25, 2.0] {
            let size = size_at(s);
            for (b, restore) in [
                (Button::Minimise, false),
                (Button::Maximise, false),
                (Button::Maximise, true),
                (Button::Close, false),
            ] {
                let g = glyph(b, restore, button(b, size.0, s), s);
                let mut mesh = Mesh {
                    out: Vec::new(),
                    w: f64::from(size.0),
                    h: f64::from(size.1),
                    srgb: false,
                    clip: Vec::new(),
                };
                mesh.glyph(&g, DISABLED_ALPHA);
                let pts = points(&mesh.out, size);
                assert!(pts.iter().all(|p| p.3 <= DISABLED_ALPHA + 1e-6));
                // a grid of points across the box and its anti-aliased rim, off every pixel edge
                let mut most = 0;
                let mut y = g.top - 1.0 + 0.037;
                while y < g.top + g.side + 1.0 {
                    let mut x = g.left - 1.0 + 0.071;
                    while x < g.left + g.side + 1.0 {
                        let n = covering(&pts, (x, y));
                        assert!(n <= 1, "{s} {b:?} {restore}: {x},{y} covered {n} times");
                        most = most.max(n);
                        x += 0.173;
                    }
                    y += 0.191;
                }
                assert_eq!(most, 1, "{s} {b:?}: drawn at all");
            }
            // the X's crossing itself, just off its middle lines
            let g = glyph(Button::Close, false, button(Button::Close, size.0, s), s);
            let mut mesh = Mesh {
                out: Vec::new(),
                w: f64::from(size.0),
                h: f64::from(size.1),
                srgb: false,
                clip: Vec::new(),
            };
            mesh.glyph(&g, 1.0);
            let pts = points(&mesh.out, size);
            let (cx, cy) = (g.left + g.side / 2.0, g.top + g.side / 2.0);
            for (dx, dy) in [(0.01, 0.02), (-0.02, 0.01), (0.2, -0.1), (-0.1, -0.2)] {
                assert_eq!(covering(&pts, (cx + dx, cy + dy)), 1, "{s}: {dx},{dy}");
            }
        }
    }

    #[test]
    fn a_polygon_is_cut_to_a_half_plane_its_alpha_interpolated() {
        let square = [
            (0.0, 0.0, 1.0),
            (4.0, 0.0, 0.0),
            (4.0, 4.0, 0.0),
            (0.0, 4.0, 1.0),
        ];
        let left = cut(&square, (1.0, 0.0, 2.0));
        assert_eq!(left.len(), 4);
        assert!(left.iter().all(|p| p.0 <= 2.0 + 1e-12));
        assert!(left.iter().any(|p| p.0 == 2.0 && (p.2 - 0.5).abs() < 1e-6));
        assert!(cut(&square, (1.0, 0.0, -1.0)).is_empty());
        assert_eq!(cut(&square, (1.0, 0.0, 9.0)).len(), 4);
    }

    #[test]
    fn an_srgb_target_gets_linear_colour_and_the_same_alpha() {
        let c = chrome(Host::Native, false, Some(Button::Close), None);
        let plain = triangles(&c, SIZE, 1.0, false);
        let srgb = triangles(&c, SIZE, 1.0, true);
        assert_eq!(plain.len(), srgb.len());
        // the red background's green channel: lower in linear light; alpha as given
        let i = plain
            .chunks(VERTEX_FLOATS)
            .position(|v| (v[2] - 0xC4 as f32 / 255.0).abs() < 1e-6)
            .unwrap();
        let (p, q) = (&plain[i * VERTEX_FLOATS..], &srgb[i * VERTEX_FLOATS..]);
        assert!(q[3] < p[3] && q[5] == p[5]);
    }
}
