use super::console_fixture::{StandIn, TestConsole, term};
use crate::glyphs::{Face, GlyphSource, Layered, MissingBoxes, strike, terminal_key};
use std::time::Instant;
use xiu_draw::headless_device;

#[test]
fn no_boxes_after_a_long_session() {
    const FRAMES: usize = 500;
    const DISTINCT_CJK: usize = 300;
    const BUDGET: usize = 5 * 256 * 256;
    let Some(gpu) = headless_device() else { return };
    let start = Instant::now();
    let mut grid = term(80, 24);
    let mut live = TestConsole::new(&gpu, &grid, 1., BUDGET);
    let mut source = Layered::new(Some(StandIn(1.)), MissingBoxes::new(1.));
    let strike = strike(&source, 1.);
    let (mut keys, mut compared, mut frames) = (Vec::new(), 0, 0);
    for frame in 0..FRAMES {
        // Hold most rows still. A full-screen LF periodically forces them all to resolve
        // again; old rows and cycled labels must remain correct through either path.
        if frame % 7 == 6 {
            grid.advance(b"\x1b[24;1H\n");
        }
        let row = frame % 24 + 1;
        let cjk = char::from_u32(0x4e00 + (frame % DISTINCT_CJK) as u32).unwrap();
        let braille = char::from_u32(0x2801 + (frame % 16) as u32).unwrap();
        let block = char::from_u32(0x2581 + (frame % 8) as u32).unwrap();
        let line = char::from_u32(0x2500 + (frame % 16) as u32).unwrap();
        let sep = char::from_u32(0xe0b0 + (frame % 16) as u32).unwrap();
        let colour = 16 + frame % 216;
        let text = format!(
            "\x1b[{row};1H\x1b[0m\x1b[2K\x1b[38;5;{colour}m{cjk}a\u{301} \
                            \x1b[1mB\x1b[0;3mI\x1b[1;3mZ\x1b[0;48;5;{colour}m{line}{block}{braille}{sep}"
        );
        grid.advance(text.as_bytes());
        live.paint(&gpu, &grid);
        frames += 1;
        if frame < DISTINCT_CJK {
            let label = cjk.to_string();
            let digest = source.source_for(&label, Face::Regular);
            let key = terminal_key(strike, &label, [20, 14], digest);
            assert!(
                live.cache.lookup(&gpu.device, &key).unwrap().is_some(),
                "frame {frame} CJK was resolved"
            );
            keys.push(key);
        }
        if frames % 25 == 0 {
            let mut fresh = TestConsole::new(&gpu, &grid, 1., BUDGET);
            fresh.paint(&gpu, &grid);
            let actual = live.pixels(&gpu, true);
            let expected = fresh.pixels(&gpu, true);
            assert_eq!(actual.len(), expected.len());
            let mismatch = actual
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.as_chunks::<4>().0)
                .position(|(a, b)| a != b);
            assert_eq!(
                mismatch, None,
                "churned console differs from a fresh full paint on frame {frames}"
            );
            compared += 1;
        }
    }
    assert_eq!((frames, compared), (500, 20));
    let evicted = keys
        .iter()
        .filter(|key| live.cache.lookup(&gpu.device, key).unwrap().is_none())
        .count();
    assert!(evicted > 0, "old CJK entries must have left the atlas");
    eprintln!(
        "{} {:?}: {frames} frames, {compared} exact comparisons, {evicted}/{} previously resident \
               CJK keys evicted, zero missing boxes, skipped or full glyphs; {:.3} seconds",
        gpu.adapter.name,
        gpu.adapter.backend,
        keys.len(),
        start.elapsed().as_secs_f64()
    );
}
