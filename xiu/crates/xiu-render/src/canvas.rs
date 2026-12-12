//! The browser's side of the glyphs (0.22.7). The grid's font is the native one's own file,
//! served by the login from the host's fonts at `grid-font` beside the page and fetched here
//! ([`fetch_grid_font`]); cosmic-text and swash draw it as they do natively (`fonts.rs`). What it
//! lacks (修, an emoji) the browser draws with its own fonts and fallback, on a 2D canvas held off
//! the page, on the served font's baseline, and its coverage is read back ([`CanvasGlyphs`]); with
//! no font served the canvas draws everything. A character no font has is Xiu's own hollow box,
//! as natively: the browser's .notdef is told by comparing with an unassigned code point's.
//! Everything here is Rust calling the browser through web-sys: no JavaScript of Xiu's own.

use std::collections::HashMap;

use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use wasm_bindgen_futures::JsFuture;
use web_sys::{ContextAttributes2d, OffscreenCanvas, OffscreenCanvasRenderingContext2d};
use xiu_core::grid::{CellSize, LINE_HEIGHT, font_px};

use crate::fonts::{FontGlyphs, FontOs, css_families};
use crate::glyphs::{
    Fallback, GlyphSource, Layered, NOTDEF_PROBE, is_notdef, missing_box, missing_line, powerline,
};

/// Where the login serves the grid's font, relative to the page (/xiu/grid-font, or
/// /login/xiu/grid-font where an app holds the login).
pub const GRID_FONT_URL: &str = "grid-font";

/// How long the page waits for the grid font (its answer and its body) before drawing with the
/// browser's fonts: a login that does not answer leaves no black page.
pub const GRID_FONT_TIMEOUT_MS: u32 = 10_000;

/// The browser's glyphs: the served font, and the canvas for the rest.
pub type WebGlyphs = Layered<FontGlyphs, CanvasGlyphs>;

/// The glyphs at `scale`: the served font's `bytes` when the login gave them (and they are a
/// font cosmic-text reads), the browser's canvas for what it lacks or for everything.
pub fn web_glyphs(scale: f64, bytes: Option<Vec<u8>>) -> Result<WebGlyphs, String> {
    let font = bytes.and_then(|b| {
        let font = FontGlyphs::from_bytes(b, scale);
        if font.is_none() {
            log::warn!(
                "the served grid font is not one cosmic-text reads: the browser's fonts draw"
            );
        }
        font
    });
    Ok(Layered::new(font, CanvasGlyphs::new(scale)?))
}

/// The grid's font from the login (the host's own file, [`GRID_FONT_URL`]), fetched through the
/// browser's fetch (web-sys); an error says why there is none (an older login, no font of the
/// list on the host, the page opened from elsewhere, no answer within [`GRID_FONT_TIMEOUT_MS`]).
pub async fn fetch_grid_font() -> Result<Vec<u8>, String> {
    let window = web_sys::window().ok_or("no window")?;
    // a signal aborts the request and the reading of its body alike: the browser's own timeout
    // signal, or where it lacks AbortSignal.timeout (Safari before 16, Chrome 103, Firefox 100:
    // younger than WebGL2) an AbortController aborted by a timer of the window's, held until the
    // fetch is over however it ends (`_timer`, cleared when dropped)
    let init = web_sys::RequestInit::new();
    let (way, _timer) =
        match crate::fonts::fetch_timeout(has_abort_timeout(), has_abort_controller()) {
            crate::fonts::FetchTimeout::Signal => {
                init.set_signal(Some(&web_sys::AbortSignal::timeout_with_u32(
                    GRID_FONT_TIMEOUT_MS,
                )));
                ("AbortSignal.timeout", None)
            }
            crate::fonts::FetchTimeout::Controller => match AbortTimer::start(&window, &init) {
                Some(timer) => ("an AbortController and a timer", Some(timer)),
                None => ("nothing: the timer could not be set", None),
            },
            crate::fonts::FetchTimeout::None => ("nothing: no AbortController either", None),
        };
    log::info!("the grid font is fetched, bounded by {way}");
    let response = JsFuture::from(window.fetch_with_str_and_init(GRID_FONT_URL, &init))
        .await
        .map_err(|e| format!("the fetch failed: {e:?}"))?
        .dyn_into::<web_sys::Response>()
        .map_err(|_| "the fetch gave no response")?;
    if !response.ok() {
        return Err(format!("{} {}", response.status(), response.status_text()));
    }
    let buffer = JsFuture::from(
        response
            .array_buffer()
            .map_err(|e| format!("no body: {e:?}"))?,
    )
    .await
    .map_err(|e| format!("the body was not read: {e:?}"))?;
    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
    if bytes.is_empty() {
        return Err("an empty body".into());
    }
    Ok(bytes)
}

/// Whether the browser has AbortSignal.timeout (web-sys's binding throws where it is missing).
fn has_abort_timeout() -> bool {
    js_sys::Reflect::get(&js_sys::global(), &"AbortSignal".into())
        .ok()
        .filter(|signal| signal.is_function())
        .and_then(|signal| js_sys::Reflect::has(&signal, &"timeout".into()).ok())
        .unwrap_or(false)
}

/// Whether the browser has AbortController (Chrome 66, Firefox 57, Safari 12.1 on).
fn has_abort_controller() -> bool {
    js_sys::Reflect::get(&js_sys::global(), &"AbortController".into())
        .ok()
        .is_some_and(|controller| controller.is_function())
}

/// The fetch's own timeout where the browser has no AbortSignal.timeout: an AbortController whose
/// signal the request carries, aborted by a timer of the window's after [`GRID_FONT_TIMEOUT_MS`]
/// through a Rust closure. Dropped when the fetch is over (answered, failed or aborted): the timer
/// is cleared first, so the closure is never called after it is gone.
struct AbortTimer {
    window: web_sys::Window,
    handle: i32,
    _abort: Closure<dyn FnMut()>,
}

impl AbortTimer {
    /// The controller made, its signal given to `init`, the timer set; none if any of it fails
    /// (then the fetch is not bounded, as before).
    fn start(window: &web_sys::Window, init: &web_sys::RequestInit) -> Option<AbortTimer> {
        let controller = web_sys::AbortController::new().ok()?;
        let signal = controller.signal();
        let abort = Closure::<dyn FnMut()>::new(move || {
            log::warn!("the grid font took over {GRID_FONT_TIMEOUT_MS} ms: aborted");
            controller.abort();
        });
        let handle = window
            .set_timeout_with_callback_and_timeout_and_arguments_0(
                abort.as_ref().unchecked_ref(),
                GRID_FONT_TIMEOUT_MS as i32,
            )
            .ok()?;
        init.set_signal(Some(&signal));
        Some(AbortTimer {
            window: window.clone(),
            handle,
            _abort: abort,
        })
    }
}

impl Drop for AbortTimer {
    fn drop(&mut self) {
        self.window.clear_timeout_with_handle(self.handle);
    }
}

/// The OS the browser says it runs on (navigator.platform), for the font list.
fn browser_os() -> FontOs {
    web_sys::window()
        .and_then(|w| w.navigator().platform().ok())
        .map(|p| FontOs::from_platform(&p))
        .unwrap_or(FontOs::Unix)
}

/// The browser's canvas the glyphs are drawn on, and the grid's metrics.
pub struct CanvasGlyphs {
    canvas: OffscreenCanvas,
    context: OffscreenCanvasRenderingContext2d,
    os: FontOs,
    font: String,
    powerline_font: String,
    font_px: f32,
    cell: CellSize,
    /// the canvas font's own baseline, and the one drawn on (the served font's when there is one)
    own_baseline: f64,
    given_baseline: Option<i32>,
    baseline: f64,
    /// the browser's .notdef in each box size, drawn once per scale
    notdef: HashMap<(u16, u16, bool), Vec<u8>>,
}

impl CanvasGlyphs {
    /// A canvas off the page, its 2D context, and the grid measured at `scale`.
    pub fn new(scale: f64) -> Result<Self, String> {
        let canvas = OffscreenCanvas::new(64, 64).map_err(|e| format!("no canvas: {e:?}"))?;
        // read back at every glyph: a canvas kept in memory, never the GPU's (whose readback stalls
        // the page while WebGPU holds the GPU, and is slower)
        let options = ContextAttributes2d::new();
        options.set_will_read_frequently(true);
        let context = canvas
            .get_context_with_context_options("2d", &options)
            .map_err(|e| format!("no 2D context: {e:?}"))?
            .ok_or("no 2D context")?
            .dyn_into::<OffscreenCanvasRenderingContext2d>()
            .map_err(|_| "the 2D context is not one")?;
        let mut glyphs = CanvasGlyphs {
            canvas,
            context,
            os: browser_os(),
            font: String::new(),
            powerline_font: String::new(),
            font_px: 0.0,
            cell: CellSize {
                width: 1,
                height: 1,
            },
            own_baseline: 0.0,
            given_baseline: None,
            baseline: 0.0,
            notdef: HashMap::new(),
        };
        glyphs.set_scale(scale);
        Ok(glyphs)
    }

    /// The context's state as each drawing needs it (a canvas resized loses it).
    fn prepare_context(&self, powerline: bool) {
        if powerline {
            self.context.set_font(&self.powerline_font);
        } else {
            self.context.set_font(&self.font);
        }
        self.context.set_text_baseline("alphabetic");
        self.context.set_fill_style_str("#fff");
    }

    /// `text` drawn by the browser into a box of `width` x `height`, centred across, on the
    /// baseline: the coverage (the alpha of white drawn on a clear canvas).
    fn draw(&mut self, text: &str, width: u16, height: u16, powerline: bool) -> Vec<u8> {
        let (w, h) = (u32::from(width), u32::from(height));
        let size = usize::from(width) * usize::from(height);
        if w == 0 || h == 0 {
            return Vec::new();
        }
        if self.canvas.width() < w || self.canvas.height() < h {
            self.canvas.set_width(self.canvas.width().max(w));
            self.canvas.set_height(self.canvas.height().max(h));
        }
        self.prepare_context(powerline);
        self.context
            .clear_rect(0.0, 0.0, f64::from(w), f64::from(h));
        // centred across its box: 修 in two cells, a Latin letter in one
        let advance = self
            .context
            .measure_text(text)
            .map(|m| m.width())
            .unwrap_or(0.0);
        let x = ((f64::from(w) - advance) / 2.0).round().max(0.0);
        if self.context.fill_text(text, x, self.baseline).is_err() {
            return vec![0; size];
        }
        match self
            .context
            .get_image_data(0.0, 0.0, f64::from(w), f64::from(h))
        {
            Ok(image) => image
                .data()
                .0
                .as_chunks::<4>()
                .0
                .iter()
                .map(|px| px[3])
                .collect(),
            Err(_) => vec![0; size],
        }
    }
}

impl GlyphSource for CanvasGlyphs {
    fn cell(&self) -> CellSize {
        self.cell
    }

    fn set_scale(&mut self, scale: f64) {
        let px = font_px(scale);
        self.font_px = px;
        let families = css_families(self.os);
        self.font = format!("{px}px {families}");
        self.powerline_font = format!(
            "{px}px 'Symbols Nerd Font Mono', 'Symbols Nerd Font', 'Cascadia Mono NF', 'Cascadia Code NF', 'Cascadia Mono PL', 'Cascadia Code PL', {families}"
        );
        self.prepare_context(false);
        let height = (px * LINE_HEIGHT).round().max(1.0);
        let (width, baseline) = match self.context.measure_text("0") {
            Ok(m) => {
                let (ascent, descent) =
                    (m.font_bounding_box_ascent(), m.font_bounding_box_descent());
                // the font's box centred in the line, as natively
                let baseline = ((f64::from(height) - (ascent + descent)) / 2.0 + ascent).round();
                (m.width().round().max(1.0), baseline)
            }
            Err(_) => (
                (f64::from(px) * 0.6).round(),
                (f64::from(height) * 0.78).round(),
            ),
        };
        self.cell = CellSize {
            width: width as u32,
            height: height as u32,
        };
        self.own_baseline = baseline;
        self.baseline = self.given_baseline.map_or(baseline, f64::from);
        self.notdef.clear();
        log::info!(
            "the browser's fonts at {px} px (scale {scale}): cells of {}x{}",
            self.cell.width,
            self.cell.height
        );
    }

    fn rasterize(&mut self, grapheme: &str, width: u16, height: u16) -> Vec<u8> {
        let use_powerline = crate::glyphs::is_powerline(grapheme);
        let coverage = self.draw(grapheme, width, height, use_powerline);
        if grapheme.trim().is_empty() {
            return coverage;
        }
        let line = missing_line(self.font_px);
        let missing = || {
            powerline(grapheme, width, height).unwrap_or_else(|| missing_box(width, height, line))
        };
        // nothing drawn for a character that is not blank: no font has it, as natively
        if coverage.iter().all(|&c| c == 0) {
            return missing();
        }
        let probe = (width, height, use_powerline);
        if !self.notdef.contains_key(&probe) {
            let reference = self.draw(NOTDEF_PROBE, width, height, use_powerline);
            self.notdef.insert(probe, reference);
        }
        if is_notdef(&coverage, &self.notdef[&probe]) {
            log::debug!("the browser has no glyph for {grapheme:?}: a hollow box instead");
            return missing();
        }
        coverage
    }

    fn describe(&self) -> String {
        format!("the browser's fonts ({})", self.font)
    }
}

impl Fallback for CanvasGlyphs {
    fn set_baseline(&mut self, baseline: Option<i32>) {
        self.given_baseline = baseline;
        self.baseline = baseline.map_or(self.own_baseline, f64::from);
        self.notdef.clear();
    }
}
