#[cfg(not(target_arch = "wasm32"))]
use crate::disk;
use crate::{Bitmap, Glyph, GlyphKey, Kind, Rasterizer};
use etagere::{AllocId, AtlasAllocator, size2};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

/// Two 512-square textures (R8 + RGBA8), 1.25 MiB together.
pub const DEFAULT_GPU_BYTES: usize = 5 * 512 * 512;
const MAX_PER_REGION: usize = 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CacheError {
    WrongDevice,
    InvalidBudget,
    InvalidKey,
    InvalidImage,
    /// The rectangle exceeds its region or all remaining candidates are in use.
    /// Skip this draw and keep preparing other glyphs in the frame.
    Full,
    NoImage,
}

/// Texel coordinates valid until the next begin_frame. Sample with textureLoad
/// or nearest filtering to prevent bleeding from a neighbouring allocation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Placement {
    pub kind: Kind,
    pub origin: [u32; 2],
    pub size: [u16; 2],
    pub left: i32,
    pub top: i32,
}

pub(crate) struct Record {
    #[cfg(not(target_arch = "wasm32"))]
    pub key: Arc<GlyphKey>,
    pub count: AtomicU32,
    /// Checkpoint high-water mark for merging increments from independent sessions.
    #[cfg(not(target_arch = "wasm32"))]
    pub saved: AtomicU32,
    #[cfg(not(target_arch = "wasm32"))]
    pub bitmap: Bitmap,
}

struct Resident {
    allocation: AllocId,
    placement: Placement,
    record: Arc<Record>,
    last_frame: u64,
}

struct Region {
    allocator: AtlasAllocator,
    entries: HashMap<Arc<GlyphKey>, Resident>,
    width: u16,
    height: u16,
    top: u32,
}

impl Region {
    fn new(side: u16, top: u16) -> Self {
        let height = side / 2;
        Self {
            allocator: AtlasAllocator::new(size2(side.into(), height.into())),
            entries: HashMap::new(),
            width: side,
            height,
            top: top.into(),
        }
    }

    fn hit(&mut self, key: &GlyphKey, frame: u64) -> Option<Placement> {
        let entry = self.entries.get_mut(key)?;
        entry.last_frame = frame;
        // Only the frame owner writes counts. The persistence worker samples them.
        let count = entry.record.count.load(Ordering::Relaxed);
        entry
            .record
            .count
            .store(count.saturating_add(1), Ordering::Relaxed);
        Some(entry.placement)
    }

    fn insert(
        &mut self,
        key: Arc<GlyphKey>,
        bitmap: &Bitmap,
        record: Arc<Record>,
        frame: u64,
    ) -> Result<Placement, CacheError> {
        if bitmap.width > self.width || bitmap.height > self.height {
            return Err(CacheError::Full);
        }
        let size = size2(bitmap.width.into(), bitmap.height.into());
        let allocation = loop {
            if self.entries.len() < MAX_PER_REGION
                && let Some(a) = self.allocator.allocate(size)
            {
                break a;
            }
            let victim = self
                .entries
                .iter()
                .filter(|(_, e)| e.last_frame != frame)
                .min_by_key(|(_, e)| (e.record.count.load(Ordering::Relaxed), e.last_frame))
                .map(|(key, _)| key.clone())
                .ok_or(CacheError::Full)?;
            self.allocator
                .deallocate(self.entries.remove(&victim).unwrap().allocation);
        };
        let min = allocation.rectangle.min;
        let placement = Placement {
            kind: key.kind,
            origin: [min.x as u32, self.top + min.y as u32],
            size: [bitmap.width, bitmap.height],
            left: bitmap.left,
            top: bitmap.top,
        };
        self.entries.insert(
            key,
            Resident {
                allocation: allocation.id,
                placement,
                record,
                last_frame: frame,
            },
        );
        Ok(placement)
    }
}

struct Atlas {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    regions: Regions,
}

struct Regions {
    // Physically separate halves keep both packing and eviction independent.
    terminal: Region,
    page: Region,
}

impl Atlas {
    fn new(device: &wgpu::Device, side: u16, format: wgpu::TextureFormat) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Xiu glyph atlas"),
            size: wgpu::Extent3d {
                width: side.into(),
                height: side.into(),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            view: texture.create_view(&Default::default()),
            texture,
            regions: Regions::new(side),
        }
    }
}
impl Regions {
    fn new(side: u16) -> Self {
        Self {
            terminal: Region::new(side, 0),
            page: Region::new(side, side / 2),
        }
    }
    fn region(&mut self, glyph: &Glyph) -> &mut Region {
        match glyph {
            Glyph::Terminal { .. } => &mut self.terminal,
            Glyph::Font(_) => &mut self.page,
        }
    }
}

/// Share this object among all painters using the device/queue pair returned
/// by request_device. Font keys are portable. Views and placements are local.
pub struct GlyphCache {
    device: Arc<wgpu::Device>,
    queue: wgpu::Queue,
    mask: Atlas,
    colour: Atlas,
    frame: u64,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) writer: Option<disk::Writer>,
}

impl GlyphCache {
    pub fn new(
        device: &Arc<wgpu::Device>,
        queue: &wgpu::Queue,
        budget: usize,
    ) -> Result<Self, CacheError> {
        let side = (budget / 5)
            .isqrt()
            .min(device.limits().max_texture_dimension_2d as usize)
            .min(2048) as u16
            & !1;
        if side < 16 {
            return Err(CacheError::InvalidBudget);
        }
        Ok(Self {
            device: device.clone(),
            queue: queue.clone(),
            mask: Atlas::new(device, side, wgpu::TextureFormat::R8Unorm),
            colour: Atlas::new(device, side, wgpu::TextureFormat::Rgba8Unorm),
            frame: 1,
            #[cfg(not(target_arch = "wasm32"))]
            writer: None,
        })
    }

    fn atlas(&mut self, kind: Kind) -> &mut Atlas {
        match kind {
            Kind::Mask => &mut self.mask,
            Kind::Colour => &mut self.colour,
        }
    }

    pub(crate) fn check(&self, device: &wgpu::Device) -> Result<(), CacheError> {
        // Native wgpu ids can coincide across independently created Instances.
        // Use the same Arc allocation in both clients (cloning the Arc is fine).
        if std::ptr::eq(device, self.device.as_ref()) {
            Ok(())
        } else {
            Err(CacheError::WrongDevice)
        }
    }
    pub fn view(
        &self,
        device: &wgpu::Device,
        kind: Kind,
    ) -> Result<&wgpu::TextureView, CacheError> {
        self.check(device)?;
        Ok(match kind {
            Kind::Mask => &self.mask.view,
            Kind::Colour => &self.colour.view,
        })
    }
    /// Call once across both consumers, after submitting all preceding draws.
    pub fn begin_frame(&mut self) {
        self.frame = self.frame.checked_add(1).expect("frame counter exhausted");
    }

    /// Refresh a resident image's count and frame pin. A page painter can
    /// probe both kinds before swash determines the content of a new glyph.
    pub fn lookup(
        &mut self,
        device: &wgpu::Device,
        key: &GlyphKey,
    ) -> Result<Option<Placement>, CacheError> {
        self.check(device)?;
        if !key.valid() {
            return Err(CacheError::InvalidKey);
        }
        let frame = self.frame;
        Ok(self
            .atlas(key.kind)
            .regions
            .region(&key.glyph)
            .hit(key, frame))
    }

    pub fn get(
        &mut self,
        device: &wgpu::Device,
        key: &GlyphKey,
        rasterizer: &mut impl Rasterizer,
    ) -> Result<Placement, CacheError> {
        if let Some(found) = self.lookup(device, key)? {
            return Ok(found);
        }
        let bitmap = rasterizer.rasterize(key).ok_or(CacheError::NoImage)?;
        self.upload(key.clone(), bitmap, 0)
    }
    pub(crate) fn upload(
        &mut self,
        key: GlyphKey,
        bitmap: Bitmap,
        restored_count: u32,
    ) -> Result<Placement, CacheError> {
        if !bitmap.valid(&key) {
            return Err(CacheError::InvalidImage);
        }
        let frame = self.frame;
        let key = Arc::new(key);
        let record = Arc::new(Record {
            #[cfg(not(target_arch = "wasm32"))]
            key: key.clone(),
            count: AtomicU32::new(restored_count.max(1)),
            #[cfg(not(target_arch = "wasm32"))]
            saved: AtomicU32::new(restored_count),
            #[cfg(not(target_arch = "wasm32"))]
            bitmap,
        });
        #[cfg(not(target_arch = "wasm32"))]
        let bitmap = &record.bitmap;
        #[cfg(target_arch = "wasm32")]
        let bitmap = &bitmap;
        let queue = self.queue.clone();
        let atlas = self.atlas(key.kind);
        let region = atlas.regions.region(&key.glyph);
        if let Some(entry) = region.entries.get(&key) {
            return Ok(entry.placement);
        }
        let placement = region.insert(key.clone(), bitmap, record.clone(), frame)?;
        let [x, y] = placement.origin;
        let destination = wgpu::TexelCopyTextureInfo {
            texture: &atlas.texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        };
        queue.write_texture(
            destination,
            &bitmap.pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(u32::from(bitmap.width) * key.kind.channels() as u32),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: bitmap.width.into(),
                height: bitmap.height.into(),
                depth_or_array_layers: 1,
            },
        );
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(writer) = &self.writer {
            writer.track(&record);
        }
        Ok(placement)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn residents(&self) -> impl Iterator<Item = &Arc<Record>> {
        [
            &self.mask.regions.terminal,
            &self.mask.regions.page,
            &self.colour.regions.terminal,
            &self.colour.regions.page,
        ]
        .into_iter()
        .flat_map(|r| r.entries.values().map(|e| &e.record))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::tests::{key, record};

    #[test]
    fn page_churn_cannot_take_terminal_texels() {
        let mut regions = Regions::new(16);
        let r = record(1, 1, 16, 8);
        let prompt = Arc::new(GlyphKey {
            glyph: Glyph::Terminal {
                grapheme: "$".into(),
                cell: [16, 8],
            },
            ..key(1)
        });
        let place = regions
            .region(&prompt.glyph)
            .insert(prompt.clone(), &r.bitmap, r.clone(), 1)
            .unwrap();
        for frame in 2..80 {
            let page = record(frame, 1, 16, 8);
            let pos = regions
                .region(&page.key.glyph)
                .insert(page.key.clone(), &page.bitmap, page.clone(), frame.into())
                .unwrap();
            assert!(pos.origin[1] >= place.origin[1] + 8);
        }
        assert_eq!(regions.region(&prompt.glyph).hit(&prompt, 80), Some(place));
    }

    #[test]
    fn eviction_respects_frequency_then_recency_and_frame_pins() {
        let mut region = Region::new(64, 0);
        let insert = |region: &mut Region, id, count, frame| {
            let r = record(id, count, 16, 32);
            region.insert(r.key.clone(), &r.bitmap, r.clone(), frame)
        };
        for (id, count, frame) in [(1, 9, 1), (2, 2, 2), (3, 2, 3), (4, 1, 4)] {
            insert(&mut region, id, count, frame).unwrap();
        }
        insert(&mut region, 5, 1, 4).unwrap();
        assert!(!region.entries.contains_key(&key(2)));
        assert!(region.hit(&key(3), 4).is_some());
        assert_eq!(
            region.entries[&key(3)].record.count.load(Ordering::Relaxed),
            3
        );
        // Even the hottest older entry yields to this frame's three pins.
        insert(&mut region, 6, 1, 4).unwrap();
        assert!(!region.entries.contains_key(&key(1)));
        assert_eq!(insert(&mut region, 7, 1, 4), Err(CacheError::Full));
    }
}
