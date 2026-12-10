//! Read the bounded native warm pack while the GPU initializes.
use crate::glyphs::GlyphSource;
use std::{io, thread};
use xiu_glyphs::{
    Glyph, GlyphCache, Strike,
    disk::{DiskStore, WarmSet},
};

type ReadResult = io::Result<(DiskStore, io::Result<WarmSet>)>;
pub(crate) struct Preload(io::Result<thread::JoinHandle<ReadResult>>);

impl Preload {
    pub(crate) fn start(strike: Strike) -> Self {
        Self::read(strike, DiskStore::from_environment)
    }

    pub(crate) fn read(
        strike: Strike,
        open: impl FnOnce() -> io::Result<DiskStore> + Send + 'static,
    ) -> Self {
        Self(
            thread::Builder::new()
                .name("Xiu glyph preload".into())
                .spawn(move || {
                    let store = open()?;
                    let warm = store.load(&[strike]);
                    Ok((store, warm))
                }),
        )
    }

    pub(crate) fn finish(
        self,
        device: &wgpu::Device,
        cache: &mut GlyphCache,
        source: &mut dyn GlyphSource,
    ) {
        if let Err(e) = self.install(device, cache, source) {
            log::warn!("glyph cache startup: {e}");
        }
    }

    fn install(
        self,
        device: &wgpu::Device,
        cache: &mut GlyphCache,
        source: &mut dyn GlyphSource,
    ) -> io::Result<()> {
        let (store, warm) = self
            .0?
            .join()
            .map_err(|_| io::Error::other("preload worker panicked"))??;
        match warm {
            Ok(mut warm) => {
                warm.retain(|key| {
                    let Glyph::Terminal {
                        grapheme,
                        source: face,
                        ..
                    } = &key.glyph
                    else {
                        return false;
                    };
                    !grapheme.is_empty()
                        && source.kind(grapheme) == key.kind
                        && source.source(grapheme) == *face
                });
                match warm.upload(device, cache) {
                    Ok(r) => log::info!(
                        "glyph preload: {} uploaded, {} full, read {:?}, upload {:?}",
                        r.loaded,
                        r.full,
                        r.read_time,
                        r.upload_time
                    ),
                    Err(e) => log::warn!("glyph preload upload: {e:?}"),
                }
            }
            Err(e) => log::warn!("glyph preload read: {e}"),
        }
        cache.enable_persistence(store)
    }
}
