//! GPU drawing shared by Xiu's terminal and page renderers.

mod device;
pub mod text;

#[cfg(feature = "display-list")]
mod drawer;
#[cfg(feature = "display-list")]
mod geometry;
#[cfg(feature = "display-list")]
mod page_text;
#[cfg(all(feature = "display-list", not(target_arch = "wasm32")))]
pub use drawer::page_strikes;
#[cfg(feature = "display-list")]
pub use drawer::{DrawError, DrawReport, Drawer, ImageSource, Rgba8Image, Skipped, Target};
#[cfg(feature = "display-list")]
pub use page_text::{PageGlyph, PageRasterizer};
/// Atlas types for callers using the headless drawer as their only Xiu dependency.
#[cfg(feature = "display-list")]
pub use xiu_glyphs::{Bitmap, GlyphCache, GlyphKey, Kind, SharedDevice};

#[cfg(not(target_arch = "wasm32"))]
pub use device::{HeadlessDevice, HeadlessError, headless_device};
pub use device::{anisotropy, device_descriptor, gpu_required, wgpu_backends};
