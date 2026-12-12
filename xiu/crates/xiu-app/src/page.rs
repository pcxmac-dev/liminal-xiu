//! One local document session. The engine keeps at most 64 MiB per file and admits
//! 256 MiB of source/reply bytes per load. Separate host-side budgets cover the
//! decoded RGBA images (64 MiB) and the font/image lookup tables (8 MiB).
use std::{collections::HashMap, path::Path};

use lhtml_engine::{
    DocumentInput, DocumentSession, Engine, Viewport,
    display_list::{
        DisplayList, Fingerprint, FontDescriptor, FontSource, FontStyle as ListStyle, ImageIndex,
        MAX_VARIATIONS,
    },
};
use lhtml_image::{BuiltinDecoder, ImageDecoder};
use lhtml_resource::{
    Destination, LocalFileProvider, PolicyResolver, ResourceRequest, ResourceResolver,
    media_type_for_extension,
};
use lhtml_text::{
    CosmicTextSystem, Family, FontId, FontQuery, FontStyle, FontSynthesis, FontVariation,
    GlyphContent, GlyphRasterizer, TextSystem,
};
use read_fonts::TableProvider;
use url::Url;
use xiu_render::page::{
    ImageSource, PageGlyph, PageRasterizer, PageSource, Rgba8Image,
    glyphs::{Bitmap, Glyph, GlyphKey, Kind},
};

const IMAGE_BYTES: usize = 64 << 20;
const INDEX_BYTES: usize = 8 << 20;

pub(crate) fn load(path: &Path) -> Result<Box<dyn PageSource>, String> {
    let _time = xiu_core::timed::Timed::new("load HTML page and fonts");
    let page = LocalPage::load(
        path,
        Engine::with_system_fonts(),
        CosmicTextSystem::font_file,
    )
    .map_err(|why| format!("{}: {why}", path.display()))?;
    Ok(Box::new(page))
}

struct LocalPage<T: TextSystem> {
    session: DocumentSession,
    fonts: Fonts<T>,
    images: Images,
    tables_ready: bool,
}

impl<T: TextSystem + GlyphRasterizer + Send> LocalPage<T> {
    // plugin-xiu-html 1a9fe04, crates/lhtml-cli/src/lib.rs:83-147. The selected
    // document goes through the same folder capability and policy as its resources.
    fn load(path: &Path, mut engine: Engine<T>, font_file: FontFile<T>) -> Result<Self, String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let root = path.parent().ok_or("the page needs a folder")?;
        #[cfg(windows)]
        check_local_folder(&path, root)?;
        let files = LocalFileProvider::new(root).map_err(|e| e.to_string())?;
        let filename = path.file_name().ok_or("the page needs a file name")?;
        let url = Url::from_file_path(files.root().join(filename))
            .map_err(|_| "the file has no local URL")?;
        let resolver = PolicyResolver::local_only(files);
        let resource = resolver
            .fetch(&ResourceRequest::new(url.clone(), Destination::Document))
            .map_err(|e| e.to_string())?;
        let media_type = resource.media_type.unwrap_or_else(|| {
            path.extension()
                .and_then(|e| e.to_str())
                .and_then(media_type_for_extension)
                .unwrap_or("text/html")
                .to_owned()
        });
        let input = DocumentInput {
            bytes: resource.bytes,
            media_type,
            base_url: url,
        };
        let session = engine
            .load(&input, Viewport::new(960., 540.), &resolver)
            .map_err(|e| e.to_string())?;
        let mut page = Self {
            session,
            fonts: Fonts {
                engine,
                mapped: Vec::new(),
                font_file,
                last_color_face: None,
            },
            images: Images::default(),
            tables_ready: false,
        };
        page.sync_tables()?;
        Ok(page)
    }

    fn sync_tables(&mut self) -> Result<(), String> {
        let list = &self.session.rendered().display_list;
        // Charge every instance for a full coordinate vector, plus the retained image
        // entries (including hash table slack) and one face's <= 65535 colour IDs.
        let indexes = list.fonts.len()
            * (size_of::<(usize, Option<Instance>)>() + MAX_VARIATIONS * size_of::<i16>())
            + list.images.len() * size_of::<Option<Fingerprint>>()
            + lhtml_engine::MAX_IMAGES * 4 * size_of::<(Fingerprint, Option<Rgba8Image>)>()
            + (1 << 17);
        if indexes > INDEX_BYTES {
            self.tables_ready = false;
            self.fonts.mapped.clear();
            self.images.index.clear();
            return Err("page resource tables exceed 8 MiB".to_owned());
        }
        self.fonts.mapped = list
            .fonts
            .iter()
            .map(|face| {
                // The descriptor is lent from this exact font table until relayout. Its
                // address is just a lookup key, never dereferenced or held across layouts.
                (
                    std::ptr::from_ref(face).addr(),
                    match_face(self.fonts.engine.text_mut(), self.fonts.font_file, face),
                )
            })
            .collect();
        self.images.update(&self.session);
        self.tables_ready = true;
        Ok(())
    }
}

// Check the host-selected location before LocalFileProvider canonicalizes its root.
// Walking from the drive down avoids following a junction to inspect its children.
// Once opened, all authored references use the provider's handle-relative walk.
#[cfg(windows)]
fn check_local_folder(page: &Path, root: &Path) -> Result<(), String> {
    use std::os::windows::{ffi::OsStrExt, fs::MetadataExt};
    use windows_sys::Win32::{
        Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW},
        System::WindowsProgramming::{DRIVE_CDROM, DRIVE_FIXED, DRIVE_RAMDISK, DRIVE_REMOVABLE},
    };
    lhtml_resource::check_local_path(page)?;
    let mut paths: Vec<_> = root.ancestors().collect();
    paths.reverse();
    let drive: Vec<_> = paths[0].as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: the buffer is a NUL-terminated local drive root, valid during the call.
    let kind = unsafe { GetDriveTypeW(drive.as_ptr()) };
    if !matches!(
        kind,
        DRIVE_CDROM | DRIVE_FIXED | DRIVE_RAMDISK | DRIVE_REMOVABLE
    ) {
        return Err("select a page on a local drive".to_owned());
    }
    for path in paths {
        let attrs = std::fs::symlink_metadata(path)
            .map_err(|e| format!("checking folder {}: {e}", path.display()))?
            .file_attributes();
        if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err("select the page folder directly, outside reparse points".to_owned());
        }
    }
    Ok(())
}

impl<T: TextSystem + GlyphRasterizer + Send> PageSource for LocalPage<T> {
    fn layout(&mut self, [width, height]: [f32; 2], scale: f32) -> Result<(), String> {
        let viewport = Viewport {
            device_pixel_ratio: scale,
            ..Viewport::new(width, height)
        };
        if self.session.viewport() != viewport {
            self.fonts.engine.set_viewport(&mut self.session, viewport);
            self.tables_ready = false;
        }
        if !self.tables_ready {
            self.sync_tables()?;
        }
        Ok(())
    }

    fn document_size(&self) -> [f32; 2] {
        let size = self.session.rendered().document_size;
        [size.width, size.height]
    }

    fn set_scroll(&mut self, [x, y]: [f32; 2]) {
        if self.fonts.engine.set_scroll(&mut self.session, x, y) {
            // A closing popup can repaint and replace both tables.
            if let Err(why) = self.sync_tables() {
                log::warn!("{why}");
            }
        }
    }

    fn parts(&mut self) -> (&DisplayList, &mut dyn PageRasterizer, &mut dyn ImageSource) {
        (
            &self.session.rendered().display_list,
            &mut self.fonts,
            &mut self.images,
        )
    }
}

#[derive(Default)]
struct Images {
    index: Vec<Option<Fingerprint>>,
    decoded: HashMap<Fingerprint, Option<Rgba8Image>>,
    bytes: usize,
}

impl Images {
    fn update(&mut self, session: &DocumentSession) {
        // Engine::load fetched these exact bytes through the local-only resolver.
        // Decoding its reply avoids a second file open (or a replacement after load).
        self.index = session
            .rendered()
            .display_list
            .images
            .iter()
            .map(|desc| {
                let key = desc.fingerprint?;
                if !self.decoded.contains_key(&key) && self.decoded.len() < lhtml_engine::MAX_IMAGES
                {
                    let decoder = BuiltinDecoder {
                        max_pixels: ((IMAGE_BYTES - self.bytes) / 4) as u64,
                    };
                    let image = session
                        .image(&desc.url)
                        .and_then(|r| decoder.decode(&r.bytes).ok())
                        .filter(|img| img.pixels.len() <= IMAGE_BYTES - self.bytes)
                        .map(|img| {
                            self.bytes += img.pixels.len();
                            Rgba8Image {
                                width: img.width,
                                height: img.height,
                                pixels: img.pixels,
                            }
                        });
                    // Unsupported formats and images beyond the cap are remembered as misses.
                    self.decoded.insert(key, image);
                }
                Some(key)
            })
            .collect();
    }
}

impl ImageSource for Images {
    fn image(&mut self, index: ImageIndex) -> Option<Rgba8Image> {
        self.decoded
            .get(self.index.get(index.0 as usize)?.as_ref()?)?
            .clone()
    }
}

type FontFile<T> = fn(&T, FontId) -> Option<Vec<u8>>;

struct Instance {
    id: FontId,
    coords: Box<[i16]>,
}

fn match_face<T: TextSystem>(
    text: &mut T,
    font_file: FontFile<T>,
    face: &FontDescriptor,
) -> Option<Instance> {
    let id = text.match_font(&FontQuery {
        families: vec![Family::Named(face.family.clone())],
        weight: face.weight,
        style: match face.style {
            ListStyle::Normal => FontStyle::Normal,
            ListStyle::Italic => FontStyle::Italic,
            ListStyle::Oblique => FontStyle::Oblique,
        },
        stretch: face.stretch,
    })?;
    let matched = text.face(id)?;
    if matched.fingerprint != face.fingerprint.0 || matched.face_index != face.face_index {
        return None;
    }
    let variations = face
        .variations
        .iter()
        .map(|v| {
            Some(FontVariation::new(
                v.tag.as_bytes().try_into().ok()?,
                v.value,
            ))
        })
        .collect::<Option<Vec<_>>>()?;
    let id = text.instance(
        id,
        &variations,
        FontSynthesis {
            bold: face.synthesis.bold,
            oblique_degrees: face.synthesis.oblique_degrees,
        },
    )?;
    // Match the scaler in lhtml-text's cosmic.rs:563-566. Swash applies fvar
    // and avar in font axis order, including zeroes for unspecified axes.
    // Compute the coordinates once per descriptor at layout.
    let coords = if matches!(face.source, FontSource::Builtin(_)) {
        Box::default()
    } else {
        let data = font_file(text, id)?;
        let font = swash::FontRef::from_index(&data, face.face_index as usize)?;
        font.variations()
            .normalized_coords(
                variations
                    .iter()
                    .map(|v| (swash::Tag::from_be_bytes(v.tag), v.value)),
            )
            .collect()
    };
    Some(Instance { id, coords })
}

struct Fonts<T: TextSystem> {
    engine: Engine<T>,
    mapped: Vec<(usize, Option<Instance>)>,
    font_file: FontFile<T>,
    last_color_face: Option<(FontId, Vec<u16>)>,
}

impl<T: TextSystem> Fonts<T> {
    fn instance(&self, face: &FontDescriptor) -> Option<&Instance> {
        let address = std::ptr::from_ref(face).addr();
        let i = self.mapped.binary_search_by_key(&address, |v| v.0).ok()?;
        self.mapped[i].1.as_ref()
    }
}

// Swash 0.2.10 tries COLR v0 layers before embedded PNG strikes. bitmap::blit
// composites the former onto transparent black (premultiplied); its PNG decoder
// preserves straight RGBA. CosmicTextSystem drops that source tag. Read the same
// base glyph records from the matched face; bitmap-only glyphs need no correction.
fn color_outlines(data: &[u8], index: u32) -> Vec<u16> {
    read_fonts::FontRef::from_index(data, index)
        .ok()
        .and_then(|font| font.colr().ok())
        .and_then(|colr| colr.base_glyph_records()?.ok())
        .map(|records| records.iter().map(|r| r.glyph_id().to_u16()).collect())
        .unwrap_or_default()
}

fn straighten_color(pixels: &mut [u8], glyph: u32, outline_ids: &[u16]) {
    if !u16::try_from(glyph).is_ok_and(|g| outline_ids.binary_search(&g).is_ok()) {
        return;
    }
    for p in pixels.as_chunks_mut::<4>().0 {
        let a = u32::from(p[3]);
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
}

impl<T: TextSystem + GlyphRasterizer> PageRasterizer for Fonts<T> {
    fn normalized_variations(&mut self, face: &FontDescriptor) -> Option<Box<[i16]>> {
        Some(self.instance(face)?.coords.clone())
    }

    fn rasterize(&mut self, face: &FontDescriptor, key: &GlyphKey) -> PageGlyph {
        let Some(&Instance { id, .. }) = self.instance(face) else {
            return PageGlyph::MissingFace;
        };
        let Glyph::Font(glyph) = key.glyph else {
            return PageGlyph::Empty;
        };
        let size = f32::from_bits(key.strike.pixel_size_bits);
        let Some(image) =
            self.engine
                .text_mut()
                .rasterize(id, glyph, size, (f32::from(key.subpixel_x) / 4., 0.))
        else {
            return PageGlyph::Empty;
        };
        let (Ok(width), Ok(height)) = (image.width.try_into(), image.height.try_into()) else {
            return PageGlyph::Empty;
        };
        let (kind, pixels) = match image.content {
            GlyphContent::Mask(pixels) => (Kind::Mask, pixels),
            GlyphContent::Color(mut pixels) => {
                if self
                    .last_color_face
                    .as_ref()
                    .is_none_or(|(font, _)| *font != id)
                {
                    let ids = (self.font_file)(self.engine.text(), id)
                        .map(|data| color_outlines(&data, face.face_index))
                        .unwrap_or_default();
                    self.last_color_face = Some((id, ids));
                }
                if let Some((_, ids)) = &self.last_color_face {
                    straighten_color(&mut pixels, glyph, ids);
                }
                (Kind::Colour, pixels)
            }
        };
        PageGlyph::Bitmap(
            kind,
            Bitmap {
                width,
                height,
                left: image.left,
                top: image.top,
                pixels: pixels.into_boxed_slice(),
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lhtml_engine::display_list::{DisplayItem, TextRun};
    use lhtml_text::FixedTextSystem;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };
    use xiu_render::page::{
        glyphs::{PAGE_RASTER_VERSION, RasterVersion, Strike},
        open_at_start, take_at_start,
    };

    const PNG: &[u8] = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../xiu-draw/tests/fixtures/marker.png"
    ));

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .nth(2)
                .unwrap()
                .join("target/T32D2-scratch/tmp");
            fs::create_dir_all(&scratch).unwrap();
            loop {
                let dir = scratch.join(format!(
                    "local-page-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self(dir),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("creating page test folder: {e}"),
                }
            }
        }

        fn page(&self, html: &str) -> PathBuf {
            let sub = self.0.join("site");
            fs::create_dir_all(&sub).unwrap();
            let page = sub.join("index.html");
            fs::write(&page, html).unwrap();
            page
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn fixed(path: &Path) -> LocalPage<FixedTextSystem> {
        LocalPage::load(path, Engine::with_fixed_font(), |_, _| None).unwrap()
    }

    fn key(fonts: &mut dyn PageRasterizer, face: &FontDescriptor, run: &TextRun) -> GlyphKey {
        GlyphKey {
            strike: Strike {
                raster_version: RasterVersion::Page(PAGE_RASTER_VERSION),
                face_hash: face.fingerprint.0,
                face_index: face.face_index,
                pixel_size_bits: run.size.to_bits(),
                scale_bits: 1.0f64.to_bits(),
            },
            glyph: Glyph::Font(run.glyphs[0].id),
            subpixel_x: 1,
            subpixel_y: 0,
            variations: fonts.normalized_variations(face).unwrap(),
            synthetic_bold: face.synthesis.bold,
            oblique_degrees_bits: face.synthesis.oblique_degrees.to_bits(),
            kind: Kind::Mask,
        }
    }

    #[test]
    fn local_page_paints_authored_text_and_denies_outside_images_and_scripts() {
        let tmp = Folder::new();
        let outside = tmp.0.join("outside.png");
        fs::write(&outside, PNG).unwrap();
        let outside = Url::from_file_path(outside).unwrap();
        let html = format!(
            r#"<!doctype html><p>Hello</p><img src="{outside}">
            <script>document.body.appendChild(document.createElement('aside')).textContent = 'injected';</script>"#
        );
        let path = tmp.page(&html);
        let page = fixed(&path);
        let rendered = page.session.rendered();
        assert!(
            rendered
                .display_list
                .items
                .iter()
                .any(|i| matches!(i, DisplayItem::Text(run) if run.text == "Hello"))
        );
        assert!(
            !rendered
                .display_list
                .items
                .iter()
                .any(|i| matches!(i, DisplayItem::Text(run) if run.text.contains("injected")))
        );
        assert!(!page.session.document().dump().contains("<aside>"));
        assert!(
            rendered
                .diagnostics
                .missing
                .iter()
                .any(|m| m.url.contains("outside.png") && m.reason.contains("outside")),
            "{:?}",
            rendered.diagnostics.missing
        );
        assert!(page.session.image(outside.as_str()).is_none());
    }

    #[test]
    fn relayout_reuses_image_reply_and_decoded_pixels() {
        let tmp = Folder::new();
        let path = tmp.page(r#"<!doctype html><img src="marker.png">"#);
        let image_path = path.with_file_name("marker.png");
        fs::write(&image_path, PNG).unwrap();
        let mut page = fixed(&path);
        let first = page.images.image(ImageIndex(0)).unwrap();
        let bytes = page.images.bytes;
        assert_eq!(bytes, first.pixels.len());
        let heap = page
            .images
            .decoded
            .values()
            .next()
            .unwrap()
            .as_ref()
            .unwrap()
            .pixels
            .as_ptr();
        fs::remove_file(&image_path).unwrap();
        page.layout([400., 300.], 2.).unwrap();
        assert_eq!(page.session.viewport().device_pixel_ratio, 2.);
        assert_eq!(page.images.image(ImageIndex(0)).unwrap(), first);
        assert_eq!(page.images.bytes, bytes);
        assert_eq!(
            page.images
                .decoded
                .values()
                .next()
                .unwrap()
                .as_ref()
                .unwrap()
                .pixels
                .as_ptr(),
            heap
        );
    }

    #[test]
    fn startup_page_is_taken_once() {
        let tmp = Folder::new();
        open_at_start(Box::new(fixed(&tmp.page("<p>Startup</p>"))));
        let mut first = take_at_start().unwrap();
        assert!(
            first
                .parts()
                .0
                .items
                .iter()
                .any(|i| matches!(i, DisplayItem::Text(run) if run.text == "Startup"))
        );
        assert!(take_at_start().is_none());
    }

    #[test]
    fn colour_outline_coverage_is_unassociated_and_png_strikes_keep_straight_colour() {
        let mut outline = [64, 32, 0, 128];
        straighten_color(&mut outline, 42, &[42]);
        assert_eq!(outline, [128, 64, 0, 128]);
        let mut png = [64, 32, 0, 128];
        straighten_color(&mut png, 43, &[42]);
        assert_eq!(png, [64, 32, 0, 128]);
    }

    #[test]
    fn system_face_rasterizes_h_with_coverage() {
        let engine = Engine::with_system_fonts();
        if engine.text().database_len() == 0 {
            eprintln!("no system fonts; skipping the page rasterizer smoke test");
            return;
        }
        let tmp = Folder::new();
        let path = tmp.page("<p style='font:24px sans-serif'>H</p>");
        let mut page = LocalPage::load(&path, engine, CosmicTextSystem::font_file).unwrap();
        let (list, fonts, _) = page.parts();
        let run = list
            .items
            .iter()
            .find_map(|item| match item {
                DisplayItem::Text(run) if run.text == "H" => Some(run),
                _ => None,
            })
            .expect("H text run");
        let face = &list.fonts[run.font.0 as usize];
        let key = key(fonts, face, run);
        match fonts.rasterize(face, &key) {
            PageGlyph::Bitmap(_, bitmap) => assert!(bitmap.pixels.iter().any(|&c| c > 0)),
            _ => panic!("no bitmap for H in {}", face.family),
        }
        let mut mismatched = face.clone();
        mismatched.fingerprint.0[0] ^= 1;
        assert!(
            match_face(
                page.fonts.engine.text_mut(),
                CosmicTextSystem::font_file,
                &mismatched
            )
            .is_none()
        );
    }

    // Isolate an installed font so layout cannot pick a different face for
    // the second weight or italic. Exercise the same mappings as a local page.
    fn h_masks(data: Vec<u8>, styles: &[&str]) -> Vec<(GlyphKey, Bitmap)> {
        let html: String = styles
            .iter()
            .map(|s| format!("<p style='font-size:64px;{s}'>H</p>"))
            .collect();
        let tmp = Folder::new();
        let engine = Engine::new(CosmicTextSystem::with_fonts([data]));
        let mut page =
            LocalPage::load(&tmp.page(&html), engine, CosmicTextSystem::font_file).unwrap();
        let (list, fonts, _) = page.parts();
        list.items
            .iter()
            .filter_map(|item| {
                let DisplayItem::Text(run) = item else {
                    return None;
                };
                let face = &list.fonts[run.font.0 as usize];
                let key = key(fonts, face, run);
                let PageGlyph::Bitmap(Kind::Mask, bitmap) = fonts.rasterize(face, &key) else {
                    panic!("expected outline H in {}", face.family);
                };
                Some((key, bitmap))
            })
            .collect()
    }

    #[test]
    fn variable_weights_have_normalized_keys_and_distinct_masks() {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        let sample = db.faces().find_map(|f| {
            db.with_face_data(f.id, |data, index| {
                let font = swash::FontRef::from_index(data, index as usize)?;
                let axis = font
                    .variations()
                    .find_by_tag(swash::tag_from_bytes(b"wght"))?;
                let low = axis.min_value().ceil().max(1.);
                let high = axis.max_value().floor().min(1000.);
                // Isolate the same single face the engine will select. Swash 0.2
                // normalizes the first 32 axes in a font.
                if low >= high
                    || font.charmap().map('H') == 0
                    || swash::FontDataRef::new(data)?.len() != 1
                    || font.variations().len() > 32
                {
                    return None;
                }
                // Include an interior value where avar can remap the weight.
                let weights = [low, (low + (high - low) * 0.75).ceil()];
                let expected = weights.map(|w| {
                    let mut coords = vec![0; font.variations().len()];
                    coords[axis.index()] = axis.normalize(w);
                    coords
                });
                Some((data.to_vec(), weights, expected))
            })?
        });
        let Some((data, weights, expected)) = sample else {
            eprintln!("no installed variable weight face with H, skipping the variation probe");
            return;
        };
        let styles = weights.map(|w| format!("font-weight:{w}"));
        let masks = h_masks(data, &[&styles[0], &styles[1]]);
        let [(light, a), (heavy, b)] = masks.as_slice() else {
            panic!("expected two weights");
        };
        assert_eq!(light.strike, heavy.strike);
        assert_eq!(light.glyph, heavy.glyph);
        assert_eq!(light.variations.as_ref(), expected[0]);
        assert_eq!(heavy.variations.as_ref(), expected[1]);
        assert_ne!(light.variations, heavy.variations);
        assert_ne!(light, heavy);
        assert_ne!(a.pixels, b.pixels);
    }

    #[test]
    fn synthetic_bold_adds_ink_and_oblique_leans_right() {
        let mut text = CosmicTextSystem::with_system_fonts();
        let data = [Family::SansSerif, Family::Serif, Family::Monospace]
            .into_iter()
            .find_map(|family| {
                let id = text.match_font(&FontQuery {
                    families: vec![family],
                    ..FontQuery::default()
                })?;
                let face = text.face(id)?;
                if !face.variations.is_empty()
                    || face.weight >= 600
                    || face.style != FontStyle::Normal
                {
                    return None;
                }
                let data = text.font_file(id)?;
                let fonts = swash::FontDataRef::new(&data)?;
                // A collection could also contain a real bold or italic.
                (fonts.len() == 1 && fonts.get(0)?.charmap().map('H') != 0).then_some(data)
            });
        let Some(data) = data else {
            eprintln!("no regular static system font, skipping the synthesis probes");
            return;
        };
        let masks = h_masks(data, &["", "font-weight:700", "font-style:italic"]);
        let [(_, regular), (bold_key, bold), (italic_key, italic)] = masks.as_slice() else {
            panic!("expected regular, bold and oblique H");
        };
        assert!(bold_key.synthetic_bold);
        assert!(f32::from_bits(italic_key.oblique_degrees_bits) > 0.);
        let ink = |b: &Bitmap| b.pixels.iter().map(|&v| u32::from(v)).sum::<u32>();
        assert!(ink(bold) > ink(regular));
        // Compare the left stem near the top and bottom in baseline coordinates.
        let stem = |b: &Bitmap, quarter: usize| {
            let y = usize::from(b.height) * quarter / 4;
            let row = b.pixels.chunks_exact(usize::from(b.width)).nth(y).unwrap();
            b.left + row.iter().position(|&v| v >= 128).unwrap() as i32
        };
        assert!(stem(italic, 1) - stem(regular, 1) > stem(italic, 3) - stem(regular, 3));
    }
}
