//! The overlay's circle (0.22.4, [`xiu_core::overlay`]), drawn as triangles in the backdrop's own
//! vertex format (clip-space place, then RGBA) and in its pass, after the moving lines: a disc
//! while the shell's text is shown, a ring while it is hidden, in the banner's colour. Its edges
//! are anti-aliased by their geometry: each edge is a band one pixel wide whose alpha falls to 0
//! across it, so no multisampling is needed.

use xiu_core::overlay::Circle;
use xiu_core::shell::LineKind;

use crate::backdrop::{VERTEX_FLOATS, linear};
use crate::paint::line_colour;

/// The ring's thickness at scale 1, in pixels (never under 1.5 physical pixels).
pub const RING_PX: f64 = 2.0;

/// How many segments the circle is made of: about one every two pixels of its rim, at least 24.
pub fn segments(r: f64) -> usize {
    ((std::f64::consts::TAU * r / 2.0).ceil() as usize).clamp(24, 256)
}

/// The circle's radial profile: (radius, alpha) from the inside out, each pair a band around
/// the circle with its alpha going linearly from one to the other. A profile that starts at
/// radius 0 is a disc (its first band a fan from the centre).
pub fn profile(r: f64, shown: bool, scale: f64) -> Vec<(f64, f64)> {
    // the edge is a band from half a pixel inside to half a pixel outside: alpha 1 to 0
    let outer = [(r - 0.5, 1.0), (r + 0.5, 0.0)];
    if shown {
        vec![(0.0, 1.0), outer[0], outer[1]]
    } else {
        let thickness = (RING_PX * scale).max(1.5);
        let inner = (r - thickness).max(0.5);
        vec![(inner - 0.5, 0.0), (inner + 0.5, 1.0), outer[0], outer[1]]
    }
}

/// The circle's triangles on a surface of `size`, filled when the overlay is `shown`, a ring when
/// not; at `scale` (the ring's thickness). On an sRGB target the colour is given in linear light.
pub fn triangles(
    circle: Circle,
    shown: bool,
    scale: f64,
    size: (u32, u32),
    srgb: bool,
) -> Vec<f32> {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    // pixel centres: a point at x covers the pixel from x - 0.5 to x + 0.5
    let clip = |x: f64, y: f64| [(x / w * 2.0 - 1.0) as f32, (1.0 - y / h * 2.0) as f32];
    let (r8, g8, b8) = line_colour(LineKind::Banner);
    let channel = |c: u8| {
        let c = f32::from(c) / 255.0;
        if srgb { linear(c) } else { c }
    };
    let rgb = [channel(r8), channel(g8), channel(b8)];
    let n = segments(circle.r);
    let point = |i: usize, radius: f64| {
        let a = std::f64::consts::TAU * (i % n) as f64 / n as f64;
        clip(circle.x + radius * a.cos(), circle.y + radius * a.sin())
    };
    let bands = profile(circle.r, shown, scale);
    let mut out = Vec::with_capacity(bands.len() * n * 6 * VERTEX_FLOATS);
    let mut vertex = |at: [f32; 2], alpha: f64| {
        out.extend_from_slice(&at);
        out.extend_from_slice(&rgb);
        out.push(alpha as f32);
    };
    for pair in bands.windows(2) {
        let ((r0, a0), (r1, a1)) = (pair[0], pair[1]);
        for i in 0..n {
            let (o0, o1) = (point(i, r1), point(i + 1, r1));
            if r0 <= 0.0 {
                // a fan from the centre
                vertex(clip(circle.x, circle.y), a0);
                vertex(o0, a1);
                vertex(o1, a1);
            } else {
                let (i0, i1) = (point(i, r0), point(i + 1, r0));
                vertex(i0, a0);
                vertex(o0, a1);
                vertex(i1, a0);
                vertex(i1, a0);
                vertex(o0, a1);
                vertex(o1, a1);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use xiu_core::overlay::circle;

    /// Each vertex back in pixels, with its alpha.
    fn points(v: &[f32], size: (u32, u32)) -> Vec<(f64, f64, f32)> {
        let (w, h) = (f64::from(size.0), f64::from(size.1));
        v.chunks(VERTEX_FLOATS)
            .map(|c| {
                (
                    (f64::from(c[0]) + 1.0) / 2.0 * w,
                    (1.0 - f64::from(c[1])) / 2.0 * h,
                    c[5],
                )
            })
            .collect()
    }

    #[test]
    fn the_disc_is_whole_inside_and_fades_out_across_one_pixel_at_its_edge() {
        for scale in [1.0, 1.5, 2.0] {
            let c = circle(scale);
            let size = (800, 600);
            let v = triangles(c, true, scale, size, false);
            assert_eq!(v.len() % (3 * VERTEX_FLOATS), 0);
            let pts = points(&v, size);
            // the centre is drawn, opaque
            assert!(
                pts.iter()
                    .any(|p| (p.0 - c.x).abs() < 1e-3 && (p.1 - c.y).abs() < 1e-3)
            );
            for (x, y, a) in &pts {
                let d = ((x - c.x).powi(2) + (y - c.y).powi(2)).sqrt();
                assert!(
                    d <= c.r + 0.5 + 1e-3,
                    "{scale}: a vertex at {d} from the centre"
                );
                // opaque inside the edge's band, clear at its outside
                if d < c.r - 0.5 - 1e-3 {
                    assert_eq!(*a, 1.0);
                }
                if d > c.r + 0.5 - 1e-3 {
                    assert_eq!(*a, 0.0);
                }
            }
            // every vertex has the banner's colour
            let (r, g, b) = line_colour(LineKind::Banner);
            assert!(v.chunks(VERTEX_FLOATS).all(|c| {
                c[2] == f32::from(r) / 255.0
                    && c[3] == f32::from(g) / 255.0
                    && c[4] == f32::from(b) / 255.0
            }));
        }
    }

    #[test]
    fn the_ring_leaves_its_middle_clear() {
        let scale = 2.0;
        let c = circle(scale);
        let v = triangles(c, false, scale, (800, 600), false);
        let pts = points(&v, (800, 600));
        let hole = c.r - RING_PX * scale - 0.5;
        for (x, y, a) in pts {
            let d = ((x - c.x).powi(2) + (y - c.y).powi(2)).sqrt();
            assert!(d >= hole - 1e-3, "a vertex in the ring's hole at {d}");
            if d < hole + 1e-3 {
                assert_eq!(a, 0.0);
            }
        }
        // a ring has no fan: four profile points, three bands of quads
        assert_eq!(profile(c.r, false, scale).len(), 4);
        assert_eq!(v.len(), 3 * segments(c.r) * 6 * VERTEX_FLOATS);
    }

    #[test]
    fn a_bigger_circle_has_more_segments_and_srgb_gets_linear_colour() {
        assert_eq!(segments(1.0), 24);
        assert!(segments(42.0) > segments(14.0));
        assert_eq!(segments(10_000.0), 256);
        let c = circle(1.0);
        let plain = triangles(c, true, 1.0, (100, 100), false);
        let srgb = triangles(c, true, 1.0, (100, 100), true);
        assert!(srgb[2] < plain[2]);
        assert_eq!(srgb[5], plain[5], "alpha is not converted");
    }
}
