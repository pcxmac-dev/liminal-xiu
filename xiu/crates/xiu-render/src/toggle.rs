//! The overlay's circle (0.22.4, [`xiu_core::overlay`]), drawn as macOS draws a window's red
//! close button: a disc with a slightly darker rim, red while the shell's text is shown and grey
//! while it is hidden, with no glyph, no animation and no change under the pointer. The green dot
//! beside it (0.22.7, [`xiu_core::controls`]) is drawn the same way, as macOS's green button:
//! green while the window's controls are shown, the same grey while they are hidden. Triangles in
//! the backdrop's own vertex format (clip-space place, then RGBA), in its pass, after the moving
//! lines. Its edge is anti-aliased by its geometry: a band one pixel wide whose alpha falls to 0
//! across it, so no multisampling is needed.

use xiu_core::overlay::Circle;

use crate::backdrop::{VERTEX_FLOATS, linear};

/// The fill while the shell's text is shown: macOS's close button, #FF5F57.
pub const ON_FILL: (u8, u8, u8) = (0xFF, 0x5F, 0x57);
/// Its rim, #E0443E.
pub const ON_RIM: (u8, u8, u8) = (0xE0, 0x44, 0x3E);
/// The fill while it is hidden: the same circle in grey, as macOS draws an inactive window's
/// buttons, #D0D0D0.
pub const OFF_FILL: (u8, u8, u8) = (0xD0, 0xD0, 0xD0);
/// Its rim, #B8B8B8.
pub const OFF_RIM: (u8, u8, u8) = (0xB8, 0xB8, 0xB8);
/// The green dot's fill while the controls are shown: macOS's green (zoom) button, #28C840.
pub const GREEN_FILL: (u8, u8, u8) = (0x28, 0xC8, 0x40);
/// Its rim, #1AAB29.
pub const GREEN_RIM: (u8, u8, u8) = (0x1A, 0xAB, 0x29);

/// Which of the two dots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    /// The shell's text.
    Red,
    /// The window's controls.
    Green,
}

/// The rim's width at scale 1, in pixels (logical pixels).
pub const RIM_PX: f64 = 1.0;

/// The colours, fill then rim, for the overlay `shown` or not.
pub fn colours(shown: bool) -> ((u8, u8, u8), (u8, u8, u8)) {
    dot_colours(Dot::Red, shown)
}

/// The colours, fill then rim, of `dot` while what it shows is `on` or not: red or green, and the
/// same grey for either when off.
pub fn dot_colours(dot: Dot, on: bool) -> ((u8, u8, u8), (u8, u8, u8)) {
    match (dot, on) {
        (Dot::Red, true) => (ON_FILL, ON_RIM),
        (Dot::Green, true) => (GREEN_FILL, GREEN_RIM),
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

/// The circle's radial profile: (radius, tone, alpha) from the centre out, each pair a band
/// around the circle with its colour and alpha going linearly from one to the other (the first a
/// fan from the centre). The fill out to the rim, a pixel's blend into the rim, the rim, and its
/// outer edge from half a pixel inside the radius (opaque) to half a pixel outside (clear). At
/// `scale` the rim is [`RIM_PX`] logical pixels wide (never under one physical pixel).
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

/// A dot's triangles on a surface of `size`: its colour when what it shows is `on` (the red
/// circle: the overlay shown; the green dot: the controls), grey when not; at `scale` (the rim's
/// width). On an sRGB target the colours are given in linear light.
pub fn triangles(
    circle: Circle,
    dot: Dot,
    on: bool,
    scale: f64,
    size: (u32, u32),
    srgb: bool,
) -> Vec<f32> {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    // surface coordinates: pixel i covers i to i + 1, so the centre at 14 sits between pixels
    let clip = |x: f64, y: f64| [(x / w * 2.0 - 1.0) as f32, (1.0 - y / h * 2.0) as f32];
    let channel = |c: u8| {
        let c = f32::from(c) / 255.0;
        if srgb { linear(c) } else { c }
    };
    let rgb = |(r, g, b): (u8, u8, u8)| [channel(r), channel(g), channel(b)];
    let (fill, rim) = dot_colours(dot, on);
    let (fill, rim) = (rgb(fill), rgb(rim));
    let tone = |t: Tone| if t == Tone::Fill { fill } else { rim };
    let n = segments(circle.r);
    let point = |i: usize, radius: f64| {
        let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        clip(circle.x + radius * a.cos(), circle.y + radius * a.sin())
    };
    let bands = profile(circle.r, scale);
    let mut out = Vec::with_capacity(bands.len() * n * 6 * VERTEX_FLOATS);
    let mut vertex = |at: [f32; 2], t: Tone, alpha: f64| {
        out.extend_from_slice(&at);
        out.extend_from_slice(&tone(t));
        out.push(alpha as f32);
    };
    for pair in bands.windows(2) {
        let ((r0, t0, a0), (r1, t1, a1)) = (pair[0], pair[1]);
        for i in 0..n {
            let (o0, o1) = (point(i, r1), point(i + 1, r1));
            if r0 <= 0.0 {
                // a fan from the centre
                vertex(clip(circle.x, circle.y), t0, a0);
                vertex(o0, t1, a1);
                vertex(o1, t1, a1);
            } else {
                let (i0, i1) = (point(i, r0), point(i + 1, r0));
                vertex(i0, t0, a0);
                vertex(o0, t1, a1);
                vertex(i1, t0, a0);
                vertex(i1, t0, a0);
                vertex(o0, t1, a1);
                vertex(o1, t1, a1);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn the_colours_are_macos_s_red_close_button_and_its_grey_when_hidden() {
        assert_eq!(colours(true), ((0xFF, 0x5F, 0x57), (0xE0, 0x44, 0x3E)));
        assert_eq!(colours(false), ((0xD0, 0xD0, 0xD0), (0xB8, 0xB8, 0xB8)));
    }

    #[test]
    fn the_green_dot_is_macos_s_green_and_the_same_grey_when_off() {
        assert_eq!(
            dot_colours(Dot::Green, true),
            ((0x28, 0xC8, 0x40), (0x1A, 0xAB, 0x29))
        );
        assert_eq!(dot_colours(Dot::Green, false), colours(false));
        assert_eq!(dot_colours(Dot::Red, true), colours(true));
        // drawn: its fill at its centre, 34,14 at scale 1 (0.22.8), and nothing past its edge
        for scale in [1.0, 1.25, 2.0] {
            let g = xiu_core::controls::green(scale);
            for on in [true, false] {
                let (fill, rim) = dot_colours(Dot::Green, on);
                let pts = points(
                    &triangles(g, Dot::Green, on, scale, (800, 600), false),
                    (800, 600),
                );
                assert!(pts.iter().any(|p| (p.0 - 34.0 * scale).abs() < 1e-3
                    && (p.1 - 14.0 * scale).abs() < 1e-3
                    && p.2 == fill
                    && p.3 == 1.0));
                for (x, y, rgb, _) in &pts {
                    let d = ((x - g.x).powi(2) + (y - g.y).powi(2)).sqrt();
                    assert!(d <= g.r + 0.5 + 1e-3, "{scale}");
                    assert!(*rgb == fill || *rgb == rim, "{scale} {on}: {rgb:?}");
                }
            }
        }
    }

    #[test]
    fn the_disc_is_filled_to_its_rim_and_fades_out_across_one_pixel_at_its_edge() {
        for scale in [1.0, 1.5, 2.0] {
            let c = circle(scale);
            let size = (800, 600);
            for shown in [true, false] {
                let (fill, rim) = colours(shown);
                let v = triangles(c, Dot::Red, shown, scale, size, false);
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
        let c = circle(1.0);
        let plain = triangles(c, Dot::Red, true, 1.0, (100, 100), false);
        let srgb = triangles(c, Dot::Red, true, 1.0, (100, 100), true);
        assert!(srgb[3] < plain[3]);
        assert_eq!(srgb[5], plain[5], "alpha is not converted");
    }
}
