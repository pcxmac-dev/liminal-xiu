//! Display-list coordinates are CSS pixels. Prepared geometry and clip bounds are in
//! device pixels relative to the visible window. Cropped layer origins use that same space.
use lhtml_display_list::{Color, DisplayList, ImageIndex, ValidationError};
use std::{collections::HashMap, fmt};
use xiu_glyphs::{CacheError, GlyphCache, Kind, SharedDevice};

use crate::{
    geometry::{Bounds, Geometry},
    page_text::PageRasterizer,
    text::Text,
};
mod encode;
mod frame;
#[cfg(not(target_arch = "wasm32"))]
mod offscreen;

/// RGBA8 rows from the upper left, tightly packed, straight alpha in sRGB space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba8Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// The caller decodes images. Each referenced index is requested at most once per draw.
pub trait ImageSource {
    fn image(&mut self, index: ImageIndex) -> Option<Rgba8Image>;
}

impl<F: FnMut(ImageIndex) -> Option<Rgba8Image>> ImageSource for F {
    fn image(&mut self, index: ImageIndex) -> Option<Rgba8Image> {
        self(index)
    }
}

impl ImageSource for () {
    fn image(&mut self, _: ImageIndex) -> Option<Rgba8Image> {
        None
    }
}

/// A window onto the document. The caller owns the frame, the encoder and the submission.
/// Supply an exact-size, single-sampled Rgba8Unorm or Bgra8Unorm attachment. None loads
/// its existing contents. Some clears it to the given underlay before painting the page.
pub struct Target<'a> {
    pub encoder: &'a mut wgpu::CommandEncoder,
    pub view: &'a wgpu::TextureView,
    pub format: wgpu::TextureFormat,
    pub size: [u32; 2],
    pub origin: [f32; 2],
    pub underlay: Option<Color>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Skipped {
    pub unknown_item: usize,
    pub missing_face: usize,
    pub missing_image: usize,
    pub atlas_full: usize,
    pub glyph_too_large: usize,
    /// Number of visible border sides whose non-solid style was drawn solid.
    pub border_style_solid: usize,
    /// Image items refused for invalid decoded dimensions/data or the upload limit.
    pub image_limit: usize,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub struct DrawReport {
    /// GPU draw calls, including mask generation and layer composites.
    pub draws: usize,
    /// Atlas binding runs emitted by the page text pipeline.
    pub batches: usize,
    /// Nonempty opacity groups composited.
    pub layers: usize,
    pub skipped: Skipped,
    pub atlas_misses: usize,
}

#[derive(Debug)]
pub enum DrawError {
    InvalidList(ValidationError),
    InvalidScale,
    InvalidTarget,
    TargetTooLarge,
    Budget(&'static str),
    Cache(CacheError),
    #[cfg(not(target_arch = "wasm32"))]
    Readback(String),
}

impl fmt::Display for DrawError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidList(e) => write!(f, "invalid display list: {e}"),
            Self::InvalidScale => f.write_str("scale must be finite and positive"),
            Self::InvalidTarget => f.write_str("invalid page target format, origin or size"),
            Self::TargetTooLarge => f.write_str("page target exceeds dimension or pixel limit"),
            Self::Budget(resource) => write!(f, "page exceeds {resource} budget"),
            Self::Cache(e) => write!(f, "glyph cache: {e:?}"),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Readback(e) => write!(f, "page readback: {e}"),
        }
    }
}
impl std::error::Error for DrawError {}
impl From<CacheError> for DrawError {
    fn from(e: CacheError) -> Self {
        Self::Cache(e)
    }
}

const MAX_PIXELS: u64 = 32 * 1024 * 1024;
const IMAGE_BYTES: u64 = 64 << 20;
const LAYER_BYTES: u64 = 256 << 20;
const INSTANCE_BYTES: usize = 16 << 20;
const PAGE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// Device-local pipelines. A drawer can record multiple pages into one command encoder.
/// Call begin_frame on the shared glyph cache before pinning either consumer and submit
/// all their commands before advancing that cache again.
pub struct Drawer {
    device: SharedDevice,
    queue: wgpu::Queue,
    geometry: HashMap<wgpu::TextureFormat, Geometry>,
    text: HashMap<wgpu::TextureFormat, Text>,
    atlas: Option<wgpu::TextureView>,
}

impl Drawer {
    pub fn new(device: &SharedDevice, queue: &wgpu::Queue) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            geometry: HashMap::new(),
            text: HashMap::new(),
            atlas: None,
        }
    }

    /// Validate, pin existing glyphs, prepare missing resources, then record in list order.
    /// The caller keeps terminal and page placements pinned through submission.
    pub fn draw(
        &mut self,
        list: &DisplayList,
        scale: f32,
        cache: &mut GlyphCache,
        rasterizer: &mut dyn PageRasterizer,
        images: &mut dyn ImageSource,
        target: Target<'_>,
    ) -> Result<DrawReport, DrawError> {
        list.validate().map_err(DrawError::InvalidList)?;
        self.draw_validated(list, scale, cache, rasterizer, images, target)
    }

    fn draw_validated(
        &mut self,
        list: &DisplayList,
        scale: f32,
        cache: &mut GlyphCache,
        rasterizer: &mut dyn PageRasterizer,
        images: &mut dyn ImageSource,
        target: Target<'_>,
    ) -> Result<DrawReport, DrawError> {
        self.check_size(scale, target.size)?;
        if !target.origin.iter().all(|x| x.is_finite())
            || !matches!(
                target.format,
                wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
            )
        {
            return Err(DrawError::InvalidTarget);
        }
        let atlas = cache.view(&self.device, Kind::Mask)?;
        if self.atlas.as_ref() != Some(atlas) {
            self.atlas = Some(atlas.clone());
            self.text.clear();
        }
        let viewport = Bounds::full(target.size);
        let root = crate::geometry::Affine::root(scale, target.origin);
        let pinned = frame::pin(&self.device, cache, list, rasterizer, root, scale)?;
        let mut frame = frame::Frame::prepare(
            self, list, cache, rasterizer, images, viewport, root, pinned,
        )?;
        self.encode(&mut frame, cache, target);
        Ok(frame.report)
    }

    fn check_size(&self, scale: f32, [w, h]: [u32; 2]) -> Result<(), DrawError> {
        if !scale.is_finite() || scale <= 0. {
            return Err(DrawError::InvalidScale);
        }
        if w == 0 || h == 0 {
            return Err(DrawError::InvalidTarget);
        }
        let limit = self.device.limits().max_texture_dimension_2d.min(8192);
        if w.max(h) > limit || u64::from(w) * u64::from(h) > MAX_PIXELS {
            return Err(DrawError::TargetTooLarge);
        }
        Ok(())
    }

    fn geometry(&mut self, format: wgpu::TextureFormat) -> &Geometry {
        self.geometry
            .entry(format)
            .or_insert_with(|| Geometry::new(&self.device, format))
    }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}
