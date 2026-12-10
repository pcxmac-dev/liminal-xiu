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
    pub(crate) fn snapshot(strike: Strike, base: Option<std::path::PathBuf>) -> Option<Self> {
        base.map(|dir| Self::read(strike, move || DiskStore::open(&dir)))
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_opens_disk_only_with_an_explicit_cache_root() {
        let strike = crate::glyphs::strike(&crate::glyphs::MissingBoxes::new(1.), 1.);
        assert!(Preload::snapshot(strike, None).is_none());
        let base = std::env::temp_dir().join(format!("xiu-snapshot-opt-in-{}", std::process::id()));
        let preload = Preload::snapshot(strike, Some(base.clone())).unwrap();
        let (store, warm) = preload.0.unwrap().join().unwrap().unwrap();
        assert!(warm.is_ok());
        drop(store);
        assert!(base.join("xiu").is_dir());
        std::fs::remove_dir_all(base).unwrap();
    }
}
