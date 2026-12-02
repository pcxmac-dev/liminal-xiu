//! The moving lines drawn behind the shell's text (0.22.0; the user, 2026-12-02: "an animation
//! like the windows screensaver mystify running in the background of a terminal"): Xiu's own take
//! on that style, nothing of Windows' copied. A few closed polygons of four corners, each corner
//! with its own velocity, bounce off the surface's edges; each polygon leaves a trail of earlier
//! copies that fade out, and its colour turns slowly through the hues.
//!
//! The motion is a closed form of time and a seed, never stepped frame by frame: where a corner is
//! at `t` seconds is its start plus its velocity times `t`, folded back into the surface at each
//! edge (a bounce). So the speed is the same at any frame rate, a frame can be drawn for any `t`
//! (a snapshot's `--time`), and the same seed and time give the same lines everywhere, natively
//! and in a browser. Kept dim (a capped brightness and alpha) so the text stays easy to read.

/// How many polygons move.
pub const POLYGONS: usize = 3;
/// How many corners each polygon has.
pub const CORNERS: usize = 4;
/// How many earlier copies each polygon leaves behind it.
pub const TRAIL: usize = 6;
/// Seconds between one copy of a polygon and the next one in its trail.
pub const TRAIL_GAP: f64 = 0.09;
/// The seed the app and snapshots use: the same motion every time.
pub const SEED: u64 = 0x5849_5500_2026_1202;
/// The slowest and fastest a corner moves, in surface widths (or heights) per second.
pub const SPEED: (f64, f64) = (0.05, 0.16);
/// How long a polygon's colour takes to turn through every hue, in seconds.
pub const HUE_PERIOD: f64 = 24.0;
/// The brightest a line is drawn (HSV value), and its alpha at the head of a trail.
pub const BRIGHTNESS: f32 = 0.55;
pub const ALPHA: f32 = 0.5;
/// The line's width in pixels at scale 1.
pub const LINE_PX: f32 = 1.5;

/// One straight line to draw, in pixels from the surface's top left, with its colour (RGBA, not
/// premultiplied, each 0 to 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub rgba: [f32; 4],
}

/// A corner: where it starts and how fast it goes, as fractions of the surface per second.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    start: (f64, f64),
    velocity: (f64, f64),
}

#[derive(Clone, Debug, PartialEq)]
struct Polygon {
    corners: [Corner; CORNERS],
    /// Where its colour starts on the hue circle (0 to 1).
    hue: f64,
}

/// The animation: its polygons, set by a seed.
#[derive(Clone, Debug, PartialEq)]
pub struct Mystify {
    polygons: Vec<Polygon>,
}

impl Mystify {
    pub fn new(seed: u64) -> Self {
        let mut random = SplitMix(seed);
        let polygons = (0..POLYGONS)
            .map(|i| Polygon {
                corners: std::array::from_fn(|_| Corner {
                    start: (random.unit(), random.unit()),
                    velocity: (random.velocity(), random.velocity()),
                }),
                // spread around the circle, so no two start in the same colour
                hue: (i as f64 / POLYGONS as f64 + random.unit() * 0.1).fract(),
            })
            .collect();
        Mystify { polygons }
    }

    /// Where polygon `polygon`'s corners are at `t` seconds, as fractions of the surface (0 to 1).
    pub fn corners(&self, polygon: usize, t: f64) -> [(f64, f64); CORNERS] {
        let p = &self.polygons[polygon];
        std::array::from_fn(|i| {
            let c = p.corners[i];
            (
                bounce(c.start.0 + c.velocity.0 * t),
                bounce(c.start.1 + c.velocity.1 * t),
            )
        })
    }

    /// Polygon `polygon`'s colour at `t` seconds (RGB, its brightness capped).
    pub fn colour(&self, polygon: usize, t: f64) -> [f32; 3] {
        let hue = (self.polygons[polygon].hue + t / HUE_PERIOD).rem_euclid(1.0);
        hsv(hue, 0.8, BRIGHTNESS)
    }

    /// Every line to draw at `t` seconds on a surface of `size` pixels: each polygon's edges now,
    /// then its trail's, each copy fainter than the one after it. Oldest first, so the newest is
    /// drawn over the trail.
    pub fn frame(&self, t: f64, size: (u32, u32)) -> Vec<Segment> {
        let (w, h) = (f64::from(size.0.max(1) - 1), f64::from(size.1.max(1) - 1));
        let mut lines = Vec::with_capacity(POLYGONS * CORNERS * (TRAIL + 1));
        for copy in (0..=TRAIL).rev() {
            let at = t - copy as f64 * TRAIL_GAP;
            let alpha = ALPHA * fade(copy);
            for polygon in 0..self.polygons.len() {
                let [r, g, b] = self.colour(polygon, at);
                let corners = self.corners(polygon, at);
                let px = |(x, y): (f64, f64)| ((x * w) as f32, (y * h) as f32);
                for i in 0..CORNERS {
                    lines.push(Segment {
                        from: px(corners[i]),
                        to: px(corners[(i + 1) % CORNERS]),
                        rgba: [r, g, b, alpha],
                    });
                }
            }
        }
        lines
    }
}

/// The address's query parameter that turns the animation off in a browser (`?animation=off`).
pub const ANIMATION_QUERY: &str = "animation";

/// Whether the animation runs, given the `animation` query parameter's value (none: it runs;
/// `off`, `false`, `0` or `no`: it does not).
pub fn animation_from_query(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("off" | "false" | "0" | "no")
    )
}

/// Whether another frame is asked for at once after this one: only while the animation runs, the
/// frame was presented and the window (or the page) can be seen. Minimised, occluded, hidden or
/// failing, nothing more is drawn until something else asks (the rules a still frame keeps).
pub fn keeps_drawing(animation: bool, presented: bool, visible: bool) -> bool {
    animation && presented && visible
}

/// How strong copy `copy` of a trail is: 1 for the polygon itself (copy 0), less for each
/// earlier one, never 0 within the trail.
pub fn fade(copy: usize) -> f32 {
    let left = (TRAIL + 1 - copy.min(TRAIL)) as f32 / (TRAIL + 1) as f32;
    left * left
}

/// A position moved past 0 or 1 folded back inside, as a ball bounces between two walls: a
/// triangle wave of period 2.
pub fn bounce(x: f64) -> f64 {
    let x = x.rem_euclid(2.0);
    if x > 1.0 { 2.0 - x } else { x }
}

/// HSV (each 0 to 1) as RGB.
pub fn hsv(h: f64, s: f32, v: f32) -> [f32; 3] {
    let h = (h.rem_euclid(1.0) * 6.0) as f32;
    let sector = h.floor();
    let f = h - sector;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    match sector as u32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

/// splitmix64: a small, well-mixed generator, the same on every platform.
struct SplitMix(u64);

impl SplitMix {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number from 0 to 1 (1 excluded).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// A speed between [`SPEED`]'s two, either way.
    fn velocity(&mut self) -> f64 {
        let speed = SPEED.0 + (SPEED.1 - SPEED.0) * self.unit();
        if self.next() & 1 == 0 { speed } else { -speed }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bounce_folds_back_at_each_edge() {
        assert_eq!(bounce(0.25), 0.25);
        assert_eq!(bounce(1.25), 0.75);
        assert_eq!(bounce(2.25), 0.25);
        assert_eq!(bounce(-0.25), 0.25);
        assert_eq!(bounce(-1.25), 0.75);
        assert_eq!(bounce(1.0), 1.0);
    }

    #[test]
    fn every_corner_stays_inside_the_surface_at_any_time() {
        let m = Mystify::new(SEED);
        let size = (1280, 720);
        for step in 0..20_000 {
            let t = step as f64 * 0.37 - 100.0;
            for p in 0..POLYGONS {
                for (x, y) in m.corners(p, t) {
                    assert!((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y), "{t}");
                }
            }
            if step % 500 == 0 {
                for s in m.frame(t, size) {
                    for (x, y) in [s.from, s.to] {
                        assert!((0.0..=1279.0).contains(&x) && (0.0..=719.0).contains(&y));
                    }
                }
            }
        }
    }

    #[test]
    fn corners_move_and_turn_back_at_an_edge() {
        let m = Mystify::new(SEED);
        let c = m.polygons[0].corners[0];
        // the time this corner's x reaches an edge, and just before and after it
        let edge = if c.velocity.0 > 0.0 { 1.0 } else { 0.0 };
        let hit = (edge - c.start.0) / c.velocity.0;
        let x = |t: f64| m.corners(0, t)[0].0;
        assert!((x(hit) - edge).abs() < 1e-9);
        let before = x(hit - 0.5);
        let after = x(hit + 0.5);
        assert!(
            (before - after).abs() < 1e-9,
            "it comes back the way it went"
        );
        assert!(x(0.0) != x(1.0));
    }

    #[test]
    fn each_corner_has_its_own_velocity() {
        let m = Mystify::new(SEED);
        let mut seen = Vec::new();
        for p in &m.polygons {
            for c in &p.corners {
                for v in [c.velocity.0, c.velocity.1] {
                    assert!((SPEED.0..=SPEED.1).contains(&v.abs()));
                    assert!(!seen.contains(&v));
                    seen.push(v);
                }
            }
        }
        assert_eq!(seen.len(), POLYGONS * CORNERS * 2);
    }

    #[test]
    fn the_same_seed_and_time_give_the_same_lines_and_another_seed_others() {
        let size = (960, 540);
        assert_eq!(
            Mystify::new(SEED).frame(2.0, size),
            Mystify::new(SEED).frame(2.0, size)
        );
        assert_ne!(
            Mystify::new(SEED).frame(2.0, size),
            Mystify::new(SEED + 1).frame(2.0, size)
        );
        assert_ne!(
            Mystify::new(SEED).frame(2.0, size),
            Mystify::new(SEED).frame(2.5, size)
        );
    }

    #[test]
    fn a_frame_holds_each_polygon_and_its_trail_fading_out() {
        let lines = Mystify::new(SEED).frame(3.0, (800, 600));
        assert_eq!(lines.len(), POLYGONS * CORNERS * (TRAIL + 1));
        let per_copy = POLYGONS * CORNERS;
        let alphas: Vec<f32> = lines.chunks(per_copy).map(|c| c[0].rgba[3]).collect();
        // oldest first, each copy stronger than the one before it, the newest at full alpha
        assert!(alphas.windows(2).all(|w| w[0] < w[1]), "{alphas:?}");
        assert_eq!(*alphas.last().unwrap(), ALPHA);
        assert!(alphas[0] > 0.0);
        // a polygon is closed: its last edge ends where its first begins
        let first = &lines[lines.len() - per_copy..][..CORNERS];
        assert_eq!(first[CORNERS - 1].to, first[0].from);
        assert_eq!(fade(0), 1.0);
        assert!(fade(TRAIL) > 0.0 && fade(TRAIL) < fade(TRAIL - 1));
    }

    #[test]
    fn the_trail_is_where_the_polygon_was() {
        let m = Mystify::new(SEED);
        let size = (1000, 1000);
        let now = m.frame(5.0, size);
        let then = m.frame(5.0 - TRAIL_GAP, size);
        let per_copy = POLYGONS * CORNERS;
        // the copy before the newest in `now` is the newest in `then`
        let n = now.len();
        assert_eq!(
            now[n - 2 * per_copy..n - per_copy]
                .iter()
                .map(|s| (s.from, s.to))
                .collect::<Vec<_>>(),
            then[n - per_copy..]
                .iter()
                .map(|s| (s.from, s.to))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_colour_turns_through_every_hue_and_comes_back() {
        let m = Mystify::new(SEED);
        let start = m.colour(0, 0.0);
        assert_ne!(m.colour(0, HUE_PERIOD / 3.0), start);
        let back = m.colour(0, HUE_PERIOD);
        for i in 0..3 {
            assert!((back[i] - start[i]).abs() < 1e-5);
        }
        // red, green and blue each lead somewhere along the way
        let mut leads = [false; 3];
        for step in 0..48 {
            let c = m.colour(0, HUE_PERIOD * step as f64 / 48.0);
            let top = (0..3).max_by(|&a, &b| c[a].total_cmp(&c[b])).unwrap();
            leads[top] = true;
        }
        assert_eq!(leads, [true; 3]);
    }

    #[test]
    fn frames_follow_one_another_only_while_animating_presented_and_seen() {
        assert!(keeps_drawing(true, true, true));
        assert!(!keeps_drawing(false, true, true));
        assert!(!keeps_drawing(true, false, true));
        assert!(!keeps_drawing(true, true, false));
    }

    #[test]
    fn the_address_turns_the_animation_off_only_when_it_says_so() {
        assert!(animation_from_query(None));
        assert!(animation_from_query(Some("on")));
        assert!(animation_from_query(Some("")));
        for off in ["off", "OFF", " false ", "0", "no"] {
            assert!(!animation_from_query(Some(off)), "{off}");
        }
    }

    #[test]
    fn the_lines_stay_dim() {
        let m = Mystify::new(SEED);
        for step in 0..200 {
            for s in m.frame(step as f64 * 0.31, (640, 480)) {
                assert!(s.rgba[..3].iter().all(|&c| (0.0..=BRIGHTNESS).contains(&c)));
                assert!(s.rgba[3] <= ALPHA);
            }
        }
        assert_eq!(hsv(0.0, 1.0, 1.0), [1.0, 0.0, 0.0]);
        assert_eq!(hsv(1.0 / 3.0, 1.0, 1.0), [0.0, 1.0, 0.0]);
    }
}
