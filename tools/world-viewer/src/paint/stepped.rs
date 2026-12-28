//! A model's images sent up a few rows at a time. Models that share an image
//! share the work: whichever is stepped next carries it on.
use super::*;
use std::sync::Mutex;

/// A buffer or texture made on a thread of its own. Asking the driver for
/// memory can take ten milliseconds, whatever the size of what goes in it.
pub(crate) struct Coming<T>(Arc<std::sync::OnceLock<T>>);
impl<T: Send + Sync + 'static> Coming<T> {
    pub(crate) fn new(r: &Renderer, make: impl FnOnce() -> T + Send + 'static) -> Self {
        let place = Arc::new(std::sync::OnceLock::new());
        let to = place.clone();
        r.helpers.spawn(move || {
            let _ = to.set(make());
        });
        Self(place)
    }
    /// None until it is there. If its thread failed there is nothing to wait
    /// for, and the drawing thread fails as it would have by itself.
    pub(crate) fn get(&self) -> Option<&T> {
        let working = Arc::strong_count(&self.0) > 1;
        let made = self.0.get();
        assert!(made.is_some() || working, "a helper thread could not make a buffer or texture");
        made
    }
}
/// What one piece of work came to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Sent { More, Waiting, All }

/// Bytes sent in one piece.
pub(crate) const PIECE: usize = 256 * 1024;
type Key = (String, bool, Option<u32>);

struct Made {
    texture: w::Texture,
    program: w::RenderPipeline,
    /// Fills the smaller levels. Submitted once the first one is written.
    levels: Mutex<Option<w::CommandBuffer>>,
}

pub(super) struct Rising {
    key: Key,
    made: Coming<Made>,
    pixels: Option<Arc<image::RgbaImage>>,
    wrap: [Wrap; 2],
    colour: bool,
    row: u32,
    done: Option<Arc<Paint>>,
}
impl Rising {
    fn step(&mut self, r: &Renderer) -> std::result::Result<Arc<Paint>, Sent> {
        if let Some(done) = &self.done {
            return Ok(done.clone());
        }
        let Some(Made { texture, program, levels }) = self.made.get() else { return Err(Sent::Waiting) };
        let (width, height) = (texture.width(), texture.height());
        if self.row < height && let Some(pixels) = &self.pixels {
            let stride = 4 * width as usize;
            let rows = ((PIECE / stride) as u32).clamp(1, height - self.row);
            let bytes = &pixels.as_raw()[self.row as usize * stride..][..rows as usize * stride];
            let mut to = texture.as_image_copy();
            to.origin.y = self.row;
            r.upload(bytes.len(), || r.queue().write_texture(
                to,
                bytes,
                w::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: None },
                w::Extent3d { width, height: rows, depth_or_array_layers: 1 },
            ));
            self.row += rows;
            return Err(Sent::More);
        }
        if let Some(pixels) = self.pixels.take() {
            // Making the smaller levels is a piece of its own.
            free(pixels);
            return Err(Sent::More);
        }
        r.paint.mips[usize::from(self.colour)].get_or_init(|| program.clone());
        if let Some(levels) = levels.lock().unwrap().take() {
            r.submit(levels);
        }
        let paint = Arc::new(Paint::of(texture, self.wrap));
        let paint = r.paint.tiles.lock().unwrap().publish(self.key.clone(), paint);
        self.done = Some(paint.clone());
        Ok(paint)
    }
}

/// Giving back megabytes takes milliseconds, so no drawing thread does it.
pub(crate) fn free<T: Send + 'static>(old: T) {
    std::thread::spawn(move || drop(old));
}

/// The images of one model. `finish` finds them all on the graphics card.
pub(crate) struct StepUpload {
    images: Images,
    /// Images still to send, as colour or as numbers. Read from the first step.
    wanted: Option<std::collections::VecDeque<(u32, bool)>>,
    current: Option<Arc<Mutex<Rising>>>,
    compressed: Option<(Key, Coming<Option<Arc<Paint>>>)>,
    /// Pixels of an image that is wanted both as colour and as numbers.
    kept: HashMap<String, Arc<image::RgbaImage>>,
    held: Vec<Arc<Paint>>,
}
impl StepUpload {
    pub(crate) fn new(images: Images) -> Self {
        Self { images, wanted: None, current: None, compressed: None, kept: HashMap::new(), held: vec![] }
    }
    /// Whether no image is under way or up yet.
    #[cfg(test)]
    pub(crate) fn is_whole(&self) -> bool { self.current.is_none() && self.held.is_empty() }
    /// Send one piece.
    pub(crate) fn step(&mut self, r: &Renderer, materials: &[gw_assets::Material]) -> Result<Sent> {
        if let Some((key, paint)) = &self.compressed {
            let Some(paint) = paint.get() else { return Ok(Sent::Waiting) };
            if let Some(paint) = paint {
                let mut tiles = r.paint.tiles.lock().unwrap();
                // Another model may have sent the same one meanwhile.
                let paint = match tiles.entries.get(key).and_then(|(p, _)| p.upgrade()) {
                    Some(first) => first,
                    None => { tiles.insert(key.clone(), paint); paint.clone() }
                };
                self.held.push(paint);
            }
            self.compressed = None;
            return Ok(Sent::More);
        }
        if let Some(now) = &self.current {
            let paint = now.lock().unwrap().step(r);
            return Ok(match paint {
                Ok(paint) => {
                    self.held.push(paint);
                    self.current = None;
                    Sent::More
                }
                Err(sent) => sent,
            });
        }
        let wanted = self.wanted.get_or_insert_with(|| {
            let mut out = std::collections::VecDeque::new();
            if !r.is_compact() {
                for m in visible_materials(r, materials).iter() {
                    for (index, colour) in [
                        (m.base, true), (m.normal, false), (m.rough, false),
                        (m.occlusion, false), (m.glow, true), (m.overlay, true),
                    ] {
                        if let Some(i) = index && !out.contains(&(i, colour)) {
                            out.push_back((i, colour));
                        }
                    }
                }
            }
            out
        });
        let Some((i, colour)) = wanted.pop_front() else { return Ok(Sent::All) };
        let again = wanted.iter().any(|w| w.0 == i);
        let Images { textures, ids, sources } = &mut self.images;
        let texture = textures.get(i as usize)
            .with_context(|| format!("material names image {i} of {}", textures.len()))?;
        let id = ids.entry(i).or_insert_with(|| image_key(texture)).clone();
        let limit = skin_side(r);
        if texture.bytes.starts_with(b"DDS ") {
            // Compressed, with all its levels: small enough to go whole, from
            // a thread of its own. `finish` reports what is wrong with a bad one.
            let Ok(d) = dds::Dds::parse(&texture.bytes) else { return Ok(Sent::More) };
            let most = limit.unwrap_or(u32::MAX).min(r.device().limits().max_texture_dimension_2d);
            let Ok(level) = d.first_for_side(most) else { return Ok(Sent::More) };
            if d.srgb() != colour {
                return Ok(Sent::More);
            }
            let key = (format!("dds/{:?}/{id}", d.compression()), colour, Some(level));
            if let Some(paint) = r.paint.tiles.lock().unwrap().entries.get(&key).and_then(|(p, _)| p.upgrade()) {
                self.held.push(paint);
                return Ok(Sent::More);
            }
            let (device, queue) = (r.device().clone(), r.queue().clone());
            let (bytes, wrap) = (texture.bytes.clone(), texture.wrap);
            self.compressed = Some((key, Coming::new(r, move || {
                let paint = dds::Dds::parse(&bytes).and_then(|d| d.upload_elsewhere(&device, &queue, wrap, level));
                paint.ok().map(Arc::new)
            })));
            return Ok(Sent::More);
        }
        let key = (id.clone(), colour, limit);
        {
            let tiles = r.paint.tiles.lock().unwrap();
            if let Some(paint) = tiles.find(&key) {
                self.held.push(paint);
                return Ok(Sent::More);
            }
            if let Some(rising) = tiles.rising.get(&key).and_then(Weak::upgrade) {
                self.current = Some(rising);
                return Ok(Sent::More);
            }
        }
        let pixels = match self.kept.remove(&id) {
            Some(pixels) => pixels,
            None => {
                let (pixels, reused) = match sources.pixels(&id, limit) {
                    Some(pixels) => pixels,
                    None => scaled::decode(r, &id, &texture.bytes, limit)?,
                };
                if !reused {
                    r.paint.tiles.lock().unwrap().decodes += 1;
                }
                Arc::new(pixels)
            }
        };
        if again {
            self.kept.insert(id.clone(), pixels.clone());
        }
        let (width, height) = pixels.dimensions();
        let most = r.device().limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > most || height > most {
            let paint = Arc::new(Paint::named_upload(r, &pixels, texture.wrap, colour, &id));
            let paint = r.paint.tiles.lock().unwrap().publish(key, paint);
            self.held.push(paint);
            return Ok(Sent::More);
        }
        let rising = Arc::new(Mutex::new(Rising {
            key: key.clone(),
            made: {
                let (d, name) = (r.device().clone(), format!("stepped skin {id}"));
                let (program, wrap) = (r.paint.mips[usize::from(colour)].get().cloned(), texture.wrap);
                Coming::new(r, move || {
                    let texture = Paint::blank(&d, [width, height], colour, &name);
                    let program = program.unwrap_or_else(|| Paint::mip_program(&d, colour));
                    let levels = (texture.mip_level_count() > 1)
                        .then(|| Paint::smaller_levels(&d, &program, &texture, wrap));
                    Made { texture, program, levels: Mutex::new(levels) }
                })
            },
            pixels: Some(pixels),
            wrap: texture.wrap,
            colour,
            row: 0,
            done: None,
        }));
        r.paint.tiles.lock().unwrap().rising.insert(key, Arc::downgrade(&rising));
        self.current = Some(rising);
        Ok(Sent::More)
    }
    pub(crate) fn finish(self, r: &Renderer, materials: &[gw_assets::Material]) -> Result<Vec<Surface>> {
        // `held` keeps the images alive until the surfaces own them.
        let Self { images, held, .. } = self;
        let surfaces = images.upload(r, materials);
        drop(held);
        surfaces
    }
}
