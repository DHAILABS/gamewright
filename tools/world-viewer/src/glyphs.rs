//! One shelf-packed coverage texture per landscape, reused between frames.
use crate::{font::Glyph, overlay::Overlay, renderer::Renderer};
use std::{cell::RefCell, collections::HashMap};
use wgpu as w;
const EDGE: u32 = 2048;

#[derive(Default)]
struct Shelves {
    x: u32,
    y: u32,
    height: u32,
    slots: HashMap<usize, [u32; 2]>,
}
impl Shelves {
    fn insert(&mut self, w: u32, h: u32) -> Option<[u32; 2]> {
        if w + 2 > EDGE {
            return None;
        }
        if self.x + w + 2 > EDGE {
            self.x = 0;
            self.y += self.height;
            self.height = 0;
        }
        if self.y + h + 2 > EDGE {
            return None;
        }
        let at = [self.x, self.y];
        self.x += w + 2;
        self.height = self.height.max(h + 2);
        Some(at)
    }
}
pub(crate) struct Atlas {
    pub texture: w::Texture,
    shelves: RefCell<Shelves>,
}
impl Atlas {
    pub fn new(r: &Renderer) -> Self {
        Self {
            texture: r.device().create_texture(&w::TextureDescriptor {
                label: Some("Glyph coverage"),
                size: w::Extent3d {
                    width: EDGE,
                    height: EDGE,
                    depth_or_array_layers: 1,
                },
                dimension: w::TextureDimension::D2,
                mip_level_count: 1,
                sample_count: 1,
                format: w::TextureFormat::R8Unorm,
                usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            shelves: Default::default(),
        }
    }
    fn place(&self, queue: &w::Queue, g: &'static Glyph, cache: &mut Shelves) -> Option<[u32; 2]> {
        let key = std::ptr::from_ref(g) as usize;
        if let Some(&p) = cache.slots.get(&key) {
            return Some(p);
        }
        let [w, h] = g.size;
        let [x, y] = cache.insert(w, h)?;
        let mut pixels = vec![0; ((w + 2) * (h + 2)) as usize];
        for &(a, b, coverage) in &g.pixels {
            let dx = (a - g.origin[0]) as u32 + 1;
            let dy = (b - g.origin[1]) as u32 + 1;
            pixels[(dy * (w + 2) + dx) as usize] = (255. * coverage).round() as u8;
        }
        let mut dst = self.texture.as_image_copy();
        dst.origin = w::Origin3d { x, y, z: 0 };
        queue.write_texture(
            dst,
            &pixels,
            w::TexelCopyBufferLayout {
                bytes_per_row: Some(w + 2),
                ..Default::default()
            },
            w::Extent3d {
                width: w + 2,
                height: h + 2,
                depth_or_array_layers: 1,
            },
        );
        let pos = [x + 1, y + 1];
        cache.slots.insert(key, pos);
        Some(pos)
    }
    pub fn prepare(&self, r: &Renderer, ui: &mut Overlay) {
        self.prepare_queue(r.queue(), ui)
    }
    pub fn prepare_queue(&self, queue: &w::Queue, ui: &mut Overlay) {
        let mut cache = self.shelves.borrow_mut();
        // Repack only between frames. Padding keeps adjacent glyphs out of the filter.
        for retry in [false, true] {
            let mut full = false;
            for &(index, g) in &ui.glyphs {
                let Some([x, y]) = self.place(queue, g, &mut cache) else {
                    if !retry {
                        full = true;
                        break;
                    }
                    ui.vertices[index..index + 6].fill([0.; 9]);
                    continue;
                };
                for (v, [u, t]) in ui.vertices[index..index + 6]
                    .iter_mut()
                    .zip(crate::overlay::UV)
                {
                    v[6] = (x as f32 + u * g.size[0] as f32) / EDGE as f32;
                    v[7] = (y as f32 + t * g.size[1] as f32) / EDGE as f32;
                }
            }
            if !full {
                break;
            }
            *cache = Shelves::default()
        }
    }
}
#[test]
fn shelves_wrap_and_refuse_overflow() {
    let mut s = Shelves::default();
    assert_eq!(s.insert(EDGE - 2, 5), Some([0, 0]));
    assert_eq!(s.insert(7, 10), Some([0, 7]));
    assert_eq!(s.insert(1, EDGE), None);
}
