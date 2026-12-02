//! Where the window opens: the place it was last left, while that is still on a connected
//! monitor's work area; otherwise 2/3 of the work area of the monitor it opens on (the taskbar
//! excluded), centred (D10). All values are physical pixels; a monitor's DPI enters through its
//! scale factor (the smallest window Xiu opens is a logical size, so it grows with the DPI).

/// A rectangle in physical pixels (virtual-desktop coordinates; x and y may be negative).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Rect { x, y, w, h }
    }

    pub fn area(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }

    /// The area two rectangles share (0 when they do not overlap).
    pub fn overlap(&self, other: &Rect) -> u64 {
        let left = i64::from(self.x).max(i64::from(other.x));
        let top = i64::from(self.y).max(i64::from(other.y));
        let right =
            (i64::from(self.x) + i64::from(self.w)).min(i64::from(other.x) + i64::from(other.w));
        let bottom =
            (i64::from(self.y) + i64::from(self.h)).min(i64::from(other.y) + i64::from(other.h));
        if right <= left || bottom <= top {
            0
        } else {
            ((right - left) * (bottom - top)) as u64
        }
    }
}

/// A connected monitor's work area (its rectangle less the taskbar and docked bars) and its
/// scale factor (1.0 at 96 DPI, 1.5 at 144 DPI, 2.0 at 192 DPI).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkArea {
    pub rect: Rect,
    pub scale: f64,
}

/// How much the OS's frame (borders, title bar) adds to the drawing surface, in physical pixels:
/// the outer size less the inner size of a window just made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub w: u32,
    pub h: u32,
}

/// The window's place: its outer top-left corner, its inner (drawing surface) size, and whether
/// it was maximised. When maximised, x/y/w/h are the place it returns to when restored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPlace {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub maximised: bool,
}

impl WindowPlace {
    /// The outer rectangle the window covers with this frame.
    pub fn outer(&self, frame: Frame) -> Rect {
        Rect::new(
            self.x,
            self.y,
            self.w.saturating_add(frame.w),
            self.h.saturating_add(frame.h),
        )
    }
}

/// The smallest drawing surface Xiu opens with, in logical pixels (scaled by the monitor's DPI).
pub const MIN_LOGICAL: (f64, f64) = (640.0, 400.0);

/// The share of the work area the window takes the first time.
pub const FIRST_SHARE: (u32, u32) = (2, 3);

/// The place the first time: the outer window 2/3 of the work area each way, centred in it.
/// The surface is never smaller than [`MIN_LOGICAL`] at the monitor's scale, nor larger than the
/// work area allows.
pub fn first_place(work: WorkArea, frame: Frame) -> WindowPlace {
    let (num, den) = FIRST_SHARE;
    let share = |len: u32| (u64::from(len) * u64::from(num) / u64::from(den)) as u32;
    let scale = if work.scale.is_finite() && work.scale > 0.0 {
        work.scale
    } else {
        1.0
    };
    let floor_w = (MIN_LOGICAL.0 * scale).round() as u32;
    let floor_h = (MIN_LOGICAL.1 * scale).round() as u32;
    let room_w = work.rect.w.saturating_sub(frame.w).max(1);
    let room_h = work.rect.h.saturating_sub(frame.h).max(1);
    let w = share(work.rect.w)
        .saturating_sub(frame.w)
        .max(floor_w)
        .min(room_w);
    let h = share(work.rect.h)
        .saturating_sub(frame.h)
        .max(floor_h)
        .min(room_h);
    let outer_w = i64::from(w + frame.w);
    let outer_h = i64::from(h + frame.h);
    let x = i64::from(work.rect.x) + (i64::from(work.rect.w) - outer_w) / 2;
    let y = i64::from(work.rect.y) + (i64::from(work.rect.h) - outer_h) / 2;
    WindowPlace {
        x: x as i32,
        y: y as i32,
        w,
        h,
        maximised: false,
    }
}

/// Whether a kept place can be used again: it has a size, and at least half of the window lies
/// on the work areas of monitors connected now (a monitor unplugged or moved since leaves it
/// mostly off screen, and it opens afresh instead).
pub fn restorable(place: &WindowPlace, works: &[WorkArea], frame: Frame) -> bool {
    if place.w == 0 || place.h == 0 {
        return false;
    }
    let outer = place.outer(frame);
    let on_screen: u64 = works.iter().map(|w| outer.overlap(&w.rect)).sum();
    on_screen * 2 >= outer.area()
}

/// The place Xiu opens at: the kept one if [`restorable`], else [`first_place`] on `opening_on`
/// (the monitor the new window appeared on). `None` when there is no monitor to measure.
pub fn opening_place(
    kept: Option<WindowPlace>,
    works: &[WorkArea],
    opening_on: Option<WorkArea>,
    frame: Frame,
) -> Option<WindowPlace> {
    if let Some(place) = kept {
        if restorable(&place, works, frame) {
            return Some(place);
        }
        log::info!("the kept window place {place:?} is no longer on a monitor: opening afresh");
    }
    opening_on
        .or_else(|| works.first().copied())
        .map(|work| first_place(work, frame))
}

/// What to remember as the window's normal place after it moved or resized: nothing while it is
/// minimised or maximised (Windows reports a minimised window at -32000, -32000 with no size, and
/// a maximised one covering the work area; neither is where it should come back to).
pub fn normal_place(
    position: (i32, i32),
    size: (u32, u32),
    minimised: bool,
    maximised: bool,
) -> Option<WindowPlace> {
    if minimised || maximised || size.0 == 0 || size.1 == 0 {
        return None;
    }
    Some(WindowPlace {
        x: position.0,
        y: position.1,
        w: size.0,
        h: size.1,
        maximised: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Frame = Frame { w: 16, h: 39 };

    fn work(x: i32, y: i32, w: u32, h: u32, scale: f64) -> WorkArea {
        WorkArea {
            rect: Rect::new(x, y, w, h),
            scale,
        }
    }

    #[test]
    fn the_first_window_is_two_thirds_of_the_work_area_centred() {
        // 2560x1440 with a 48 px taskbar at the bottom: the work area is 2560x1392
        let w = work(0, 0, 2560, 1392, 1.0);
        let p = first_place(w, FRAME);
        let outer = p.outer(FRAME);
        assert_eq!((outer.w, outer.h), (2560 * 2 / 3, 1392 * 2 / 3));
        assert_eq!((p.w, p.h), (1706 - 16, 928 - 39));
        // centred: the same space left and right, above and below (to the pixel)
        let (left, right) = (outer.x - w.rect.x, (w.rect.w - outer.w) as i32 - outer.x);
        let (top, bottom) = (outer.y - w.rect.y, (w.rect.h - outer.h) as i32 - outer.y);
        assert!((left - right).abs() <= 1, "{left} {right}");
        assert!((top - bottom).abs() <= 1, "{top} {bottom}");
        assert!(!p.maximised);
    }

    #[test]
    fn the_first_window_is_smaller_than_the_screen() {
        let w = work(0, 0, 1920, 1032, 1.0);
        let outer = first_place(w, FRAME).outer(FRAME);
        assert!(outer.w < 1920 && outer.h < 1032);
    }

    #[test]
    fn the_first_window_is_centred_on_a_monitor_left_of_the_main_one() {
        // a second monitor at negative x, with its taskbar on the left (work area starts at -1872)
        let w = work(-1872, 0, 1872, 1080, 1.0);
        let p = first_place(w, FRAME);
        let outer = p.outer(FRAME);
        assert_eq!(outer.w, 1248);
        assert_eq!(outer.x, -1872 + (1872 - 1248) / 2);
        assert!(outer.x + outer.w as i32 <= 0, "stays on the left monitor");
    }

    #[test]
    fn the_smallest_first_window_grows_with_the_monitors_dpi() {
        // the same physical work area at 100 % and at 200 %: at 200 % 2/3 would be under
        // 640x400 logical (1280x800 physical), so the floor takes over
        let at_100 = first_place(work(0, 0, 1500, 960, 1.0), FRAME);
        assert_eq!((at_100.w, at_100.h), (1000 - 16, 640 - 39));
        let at_200 = first_place(work(0, 0, 1500, 960, 2.0), FRAME);
        assert_eq!((at_200.w, at_200.h), (1280, 800));
        // and centred still
        let outer = at_200.outer(FRAME);
        assert_eq!(outer.x, (1500 - outer.w as i32) / 2);
    }

    #[test]
    fn the_first_window_never_outgrows_a_small_work_area() {
        let p = first_place(work(0, 0, 800, 500, 2.0), FRAME);
        let outer = p.outer(FRAME);
        assert!(outer.w <= 800 && outer.h <= 500, "{outer:?}");
        assert!(outer.x >= 0 && outer.y >= 0);
    }

    #[test]
    fn a_place_on_a_connected_monitor_is_restored() {
        let works = [work(0, 0, 1920, 1032, 1.0)];
        let kept = WindowPlace {
            x: 100,
            y: 80,
            w: 1000,
            h: 700,
            maximised: true,
        };
        assert!(restorable(&kept, &works, FRAME));
        assert_eq!(
            opening_place(Some(kept), &works, Some(works[0]), FRAME),
            Some(kept)
        );
    }

    #[test]
    fn a_place_on_a_monitor_no_longer_connected_opens_afresh() {
        // left on a second monitor to the right, which is now unplugged
        let works = [work(0, 0, 1920, 1032, 1.0)];
        let kept = WindowPlace {
            x: 2200,
            y: 100,
            w: 1200,
            h: 800,
            maximised: false,
        };
        assert!(!restorable(&kept, &works, FRAME));
        assert_eq!(
            opening_place(Some(kept), &works, Some(works[0]), FRAME),
            Some(first_place(works[0], FRAME))
        );
    }

    #[test]
    fn a_place_mostly_off_the_work_areas_opens_afresh_and_half_on_is_kept() {
        let works = [work(0, 0, 1920, 1032, 1.0)];
        // three quarters of it off the right edge
        let mostly_off = WindowPlace {
            x: 1920 - 250,
            y: 0,
            w: 1000 - FRAME.w,
            h: 500 - FRAME.h,
            maximised: false,
        };
        assert!(!restorable(&mostly_off, &works, FRAME));
        // exactly half on
        let half_on = WindowPlace {
            x: 1920 - 500,
            ..mostly_off
        };
        assert!(restorable(&half_on, &works, FRAME));
    }

    #[test]
    fn a_place_across_two_monitors_counts_both() {
        // side by side; the window (outer 1200x1000) is 40 % on the left monitor, 60 % on the right,
        // and its lower 40 % below both: 24 % + 36 % on screen, neither monitor holding half alone
        let works = [work(0, 0, 1920, 1032, 1.0), work(1920, 0, 1920, 1032, 1.5)];
        let across = WindowPlace {
            x: 1440,
            y: 432,
            w: 1200 - FRAME.w,
            h: 1000 - FRAME.h,
            maximised: false,
        };
        let outer = across.outer(FRAME);
        assert!(outer.overlap(&works[0].rect) * 2 < outer.area());
        assert!(outer.overlap(&works[1].rect) * 2 < outer.area());
        assert!(restorable(&across, &works, FRAME));
        assert!(!restorable(&across, &works[..0], FRAME), "no monitors");
    }

    #[test]
    fn a_place_without_a_size_is_not_restored() {
        let works = [work(0, 0, 1920, 1032, 1.0)];
        let empty = WindowPlace {
            x: 10,
            y: 10,
            w: 0,
            h: 600,
            maximised: false,
        };
        assert!(!restorable(&empty, &works, FRAME));
    }

    #[test]
    fn without_a_kept_place_it_opens_on_the_monitor_it_appeared_on() {
        let works = [work(0, 0, 1920, 1032, 1.0), work(1920, 0, 2560, 1392, 1.5)];
        assert_eq!(
            opening_place(None, &works, Some(works[1]), FRAME),
            Some(first_place(works[1], FRAME))
        );
        assert_eq!(
            opening_place(None, &works, None, FRAME),
            Some(first_place(works[0], FRAME))
        );
        assert_eq!(opening_place(None, &[], None, FRAME), None);
    }

    #[test]
    fn a_minimised_or_maximised_window_is_not_its_normal_place() {
        assert_eq!(normal_place((-32000, -32000), (0, 0), true, false), None);
        assert_eq!(normal_place((0, 0), (1920, 1009), false, true), None);
        assert_eq!(normal_place((5, 5), (0, 10), false, false), None);
        assert_eq!(
            normal_place((-5, 7), (800, 600), false, false),
            Some(WindowPlace {
                x: -5,
                y: 7,
                w: 800,
                h: 600,
                maximised: false
            })
        );
    }
}
