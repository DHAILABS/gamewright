//! A dressed hero is some 20 MB of vertices and images. Sent at once it holds
//! the drawing thread for tens of milliseconds; here it goes up in pieces, and
//! all heroes together keep within one share of the frame.
use super::*;
use crate::paint::{Coming, Painted, Sent, StepUpload};
use anyhow::Context;
use gw_assets::skin::Skin;

/// Milliseconds of a frame in which new pieces may start.
const FRAME_MS: f32 = 1.5;
const PIECE: usize = 256 * 1024;

#[derive(Default)]
struct Feed {
    buffer: Option<Coming<w::Buffer>>,
    at: usize,
}
impl Feed {
    /// Send the next piece of `bytes`.
    fn step(&mut self, r: &Renderer, label: &'static str, usage: w::BufferUsages, bytes: &[u8]) -> Sent {
        let size = bytes.len() as u64;
        let buffer = self.buffer.get_or_insert_with(|| {
            let d = r.device().clone();
            Coming::new(r, move || d.create_buffer(&w::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | w::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }))
        });
        let Some(buffer) = buffer.get() else { return Sent::Waiting };
        let piece = &bytes[self.at..bytes.len().min(self.at + PIECE)];
        if !piece.is_empty() {
            r.upload(piece.len(), || r.queue().write_buffer(buffer, self.at as u64, piece));
            self.at += piece.len();
        }
        if self.at == bytes.len() { Sent::All } else { Sent::More }
    }
    fn take(&mut self) -> w::Buffer {
        self.buffer.take().and_then(|b| b.get().cloned()).expect("sent above")
    }
}

/// A skin on its way to the graphics card. Make it on the loading thread with
/// `PreparedSkin::in_steps`, then call `step` once a frame until it gives the model.
pub struct SkinUpload {
    shape: Option<std::sync::Arc<skin_bounds::Shape>>,
    skin: Skin,
    packed: Vec<bind_pose::Packed>,
    maps: Option<StepUpload>,
    coords: Vec<[f32; 5]>,
    textured: bool,
    keep_compact_materials: bool,
    versions: Option<std::sync::Arc<figure_versions::Versions>>,
    pending: Option<SkinModel>,
    vertex: Feed,
    indices: Feed,
    uv: Feed,
    /// Room for the first figure's posed normals and vertices.
    posed: Option<Coming<[w::Buffer; 2]>>,
}
impl PreparedSkin {
    /// The same skin, to be uploaded over several frames.
    pub fn in_steps(self) -> anyhow::Result<SkinUpload> {
        let Self { shape, skin, packed, images, keep_compact_materials, versions } = self;
        let (vertices, count) = (skin.vertices.len() as u32, skin.indices.len() as u32);
        let textured = skin_is_textured(&skin);
        let coords = if textured {
            let runs: Vec<_> = skin.sections.iter().map(|(run, material)| {
                let second = material.and_then(|m| skin.materials.get(m as usize))
                    .is_some_and(|m| m.overlay.is_some() || m.occlusion_uv1);
                (run.clone(), second)
            }).collect();
            Painted::coordinates(vertices, count, &skin.uvs, &skin.uv1, &runs, &[])
        } else {
            let whole = count - count % 3;
            Painted::coordinates(vertices, count, &crate::paint::plain_uv(vertices), &[], &[(0..whole, false)], &[])
        }.map_err(anyhow::Error::msg)?;
        Ok(SkinUpload {
            shape, skin, packed, maps: Some(StepUpload::new(images)), coords, textured,
            keep_compact_materials, versions,
            pending: None, vertex: Feed::default(), indices: Feed::default(), uv: Feed::default(), posed: None,
        })
    }
}
impl SkinUpload {
    /// Send what this frame has time for. The model comes with the last piece;
    /// do not step again after that. Every figure stepped in one frame draws on
    /// the same time, so call it for all that wait, the nearest first.
    pub fn step(&mut self, r: &Renderer) -> anyhow::Result<Option<SkinModel>> {
        while let Some(started) = r.skinning.version_time(FRAME_MS) {
            if let Some(model) = &self.pending {
                let more = model.versions.as_ref().is_some_and(|v| v.upload_next(r));
                r.skinning.version_spent(started);
                if more { continue; }
                return Ok(self.pending.take());
            }
            let sent = self.piece(r);
            r.skinning.version_spent(started);
            match sent? {
                Ok(model) if model.versions.is_some() => self.pending = Some(model),
                Ok(model) => return Ok(Some(model)),
                Err(Sent::Waiting) => break,
                Err(_) => {}
            }
        }
        Ok(None)
    }
    /// The model, or what this piece came to.
    fn piece(&mut self, r: &Renderer) -> anyhow::Result<Result<SkinModel, Sent>> {
        use w::BufferUsages as Use;
        let maps = self.maps.as_mut().context("this skin is already uploaded")?;
        let skin = &self.skin;
        let buffers: [(&mut Feed, _, _, &[u8]); 3] = [
            (&mut self.vertex, "bind pose", Use::STORAGE, bytemuck::cast_slice(&self.packed)),
            (&mut self.indices, "skin indices", Use::INDEX, bytemuck::cast_slice(&skin.indices)),
            (&mut self.uv, "texture coordinates", Use::VERTEX, bytemuck::cast_slice(&self.coords)),
        ];
        for (feed, label, usage, bytes) in buffers {
            let sent = feed.step(r, label, usage, bytes);
            if sent != Sent::All { return Ok(Err(sent)); }
        }
        if self.textured {
            let sent = maps.step(r, &skin.materials)?;
            if sent != Sent::All { return Ok(Err(sent)); }
        }
        let vertices = skin.vertices.len() as u64;
        let posed = self.posed.get_or_insert_with(|| {
            let d = r.device().clone();
            Coming::new(r, move || [Animator::posed_normals(&d, vertices), Animator::posed_vertices(&d, vertices)])
        });
        let Some(posed) = posed.get().cloned() else { return Ok(Err(Sent::Waiting)) };
        let maps = self.maps.take().expect("seen above");
        let versions = self.versions.take().filter(|_| !r.is_compact());
        let (vertices, count) = (skin.vertices.len() as u32, skin.indices.len() as u32);
        let uv = self.uv.take();
        let painted = if r.is_compact() && !self.keep_compact_materials
            && !skin.materials.iter().any(|m| m.cutoff.is_some() || m.blend) {
            None
        } else if self.textured {
            let surfaces = maps.finish(r, &skin.materials)?;
            if let Some(v) = &versions { v.painted_with(&surfaces); }
            Some(Painted::with_coordinates(r, uv, &sections(&skin.sections, &surfaces)?, false))
        } else {
            Some(Painted::with_coordinates(r, uv, &[(0..count - count % 3, None)], false))
        };
        let bind = BindPose {
            shape: self.shape.take(),
            vertices,
            count,
            vertex: self.vertex.take(),
            indices: self.indices.take(),
        };
        // Giving back this much memory takes a while too.
        let mut skin = std::mem::take(&mut self.skin);
        let old = (
            std::mem::take(&mut skin.vertices), std::mem::take(&mut skin.indices),
            std::mem::take(&mut skin.uvs), std::mem::take(&mut skin.uv1),
            std::mem::take(&mut self.coords), std::mem::take(&mut self.packed),
        );
        crate::paint::free(old);
        Ok(Ok(SkinModel { bind, skeleton: skin.into_skeleton(), painted, versions, posed: std::sync::Mutex::new(Some(posed)) }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square with one 512 by 512 picture, used as colour and as numbers.
    fn square(shade: u8) -> Skin {
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_fn(512, 512, |x, y| image::Rgba([x as u8, y as u8, shade, 255]))
            .write_to(&mut png, image::ImageFormat::Png).unwrap();
        let corners = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
        let mut skin = Skin::default();
        skin.vertices = corners.map(|[x, y]| [[x, y, 0., 1.], [1.; 4], [0.; 4], [1., 0., 0., 0.], [0., 0., 1., 0.]]).to_vec();
        skin.indices = vec![0, 1, 2, 0, 2, 3];
        skin.uvs = corners.to_vec();
        skin.sections = vec![(0..6, Some(0))];
        skin.materials = vec![gw_assets::Material { base: Some(0), rough: Some(0), ..Default::default() }];
        skin.textures = vec![gw_assets::Texture { bytes: png.into_inner(), wrap: [gw_assets::Wrap::Repeat; 2] }];
        skin
    }
    fn prepared(shade: u8) -> PreparedSkin {
        PreparedSkin::for_tier(square(shade), crate::renderer::Tier::Full)
    }
    fn all(r: &Renderer, up: &mut SkinUpload) -> SkinModel {
        for _ in 0..10_000 {
            if let Some(model) = up.step(r).unwrap() {
                return model;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("never finished");
    }

    #[test]
    fn a_skin_in_pieces_is_the_skin_sent_whole() {
        let r = Renderer::headless().unwrap();
        let whole = prepared(7).upload(&r).unwrap();
        let mut up = prepared(9).in_steps().unwrap();
        let steps = all(&r, &mut up);
        for (a, b) in [(&whole.bind.vertex, &steps.bind.vertex), (&whole.bind.indices, &steps.bind.indices)] {
            assert_eq!(a.size(), b.size());
        }
        let (a, b) = (whole.painted.unwrap(), steps.painted.unwrap());
        assert_eq!((a.uv.size(), a.sections.len(), a.cutout, a.blend), (b.uv.size(), b.sections.len(), b.cutout, b.blend));
        assert_eq!(a.sections[0].0, b.sections[0].0);
        assert_eq!((whole.bind.vertices, whole.bind.count), (steps.bind.vertices, steps.bind.count));
        assert!(up.step(&r).is_err(), "nothing is left to send");
    }
    #[test]
    fn compressed_pictures_come_from_the_helper_thread_once() {
        use crate::paint::dds::{Usage, cook};
        let r = Renderer::headless().unwrap();
        if r.is_compact() { return; }
        let dressed = |shade: u8| {
            let mut skin = square(shade);
            let picture = |u| {
                let image = image::RgbaImage::from_fn(64, 64, |x, y| image::Rgba([x as u8 * 4, y as u8 * 4, shade, 255]));
                gw_assets::Texture { bytes: cook(&image, u).unwrap(), wrap: [gw_assets::Wrap::Clamp; 2] }
            };
            skin.textures = vec![picture(Usage::Colour), picture(Usage::Orm)];
            skin.materials[0].rough = Some(1);
            skin
        };
        let ready = |skin| PreparedSkin::for_tier(skin, crate::renderer::Tier::Full);
        let before = crate::paint::tile_stats(&r);
        let mut up = ready(dressed(5)).in_steps().unwrap();
        let steps = all(&r, &mut up);
        let sent = crate::paint::tile_stats(&r);
        assert_eq!((sent.uploads - before.uploads, sent.decodes - before.decodes), (2, 0));
        // The old way finds the very same pictures on the card.
        let whole = ready(dressed(5)).upload(&r).unwrap();
        assert_eq!(crate::paint::tile_stats(&r).uploads, sent.uploads);
        drop((steps, whole));
        // A colour picture in a slot for numbers is refused, as before.
        let mut wrong = dressed(6);
        wrong.materials[0].rough = Some(0);
        let mut up = ready(wrong).in_steps().unwrap();
        let refused = (0..10_000).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(1));
            up.step(&r).err()
        });
        assert!(refused.unwrap().to_string().contains("wrong colour space"));
    }
    #[test]
    fn heroes_loading_together_send_a_shared_picture_once() {
        let r = Renderer::headless().unwrap();
        let before = crate::paint::tile_stats(&r);
        let mut ups = [prepared(21).in_steps().unwrap(), prepared(21).in_steps().unwrap()];
        let mut models = vec![];
        let mut open = vec![0, 1];
        // Strictly in turn, one piece each, so both are under way at once.
        while !open.is_empty() {
            open.retain(|&i| match ups[i].piece(&r).unwrap() {
                Ok(model) => { models.push(model); false }
                Err(_) => { std::thread::yield_now(); true }
            });
        }
        let after = crate::paint::tile_stats(&r);
        // Once as colour and once as numbers, from one decode on the loading thread.
        assert_eq!(after.uploads - before.uploads, 2);
        assert_eq!(models.len(), 2);
        // One that is given up half way does not stop the next.
        let mut given_up = prepared(33).in_steps().unwrap();
        while given_up.maps.as_ref().unwrap().is_whole() { assert!(given_up.piece(&r).unwrap().is_err()); }
        drop(given_up);
        all(&r, &mut prepared(33).in_steps().unwrap());
    }
    #[test]
    fn a_window_may_close_while_a_hero_loads() {
        for steps in 0..12 {
            let r = Renderer::headless().unwrap();
            let busy = r.helpers.busy();
            let mut up = prepared(40 + steps).in_steps().unwrap();
            for _ in 0..steps { let _ = up.piece(&r).unwrap(); }
            // The figure outlives the renderer in some games.
            if steps % 2 == 0 { drop(up); drop(r); } else { drop(r); drop(up); }
            assert_eq!(*busy.0.lock().unwrap(), 0);
        }
    }
    #[test]
    #[should_panic(expected = "a helper thread could not make")]
    fn a_failed_helper_is_not_waited_for() {
        let r = Renderer::headless().unwrap();
        let coming = Coming::<u8>::new(&r, || panic!("on purpose"));
        for _ in 0..10_000 {
            assert!(coming.get().is_none());
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
