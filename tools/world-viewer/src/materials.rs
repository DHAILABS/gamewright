//! Mipmapped, repeating surface maps. Each material occupies three consecutive
//! layers (sRGB base colour, tangent-space normal, linear packed AO/roughness/metal).
use wgpu as w;
pub type Maps = [&'static [u8]; 3];

pub fn upload(device: &w::Device, queue: &w::Queue, sets: &[Maps]) -> (w::TextureView, w::Sampler) {
    upload_sized(device, queue, sets, 1024)
}
pub fn upload_sized(
    device: &w::Device,
    queue: &w::Queue,
    sets: &[Maps],
    size: u32,
) -> (w::TextureView, w::Sampler) {
    let (texture, sampler, _, _) =
        create_array(device, queue, sets, size, true, None, None, false).expect("embedded material map");
    (texture.create_view(&Default::default()), sampler)
}
// wgpu-hal 24 GLES infers a 2D target for one layer and a cube target
// for square arrays in multiples of six. Neither can bind to sampler2DArray.
// One unused layer preserves all authored indices.
pub(crate) fn array_layers(count: u32, width: u32, height: u32, gl: bool) -> u32 {
    count + u32::from(gl && (count == 1 || (width == height && count.is_multiple_of(6))))
}
pub(crate) fn create_array(
    device: &w::Device,
    queue: &w::Queue,
    sets: &[[&[u8]; 3]],
    size: u32,
    gl: bool,
    cache: Option<&std::path::Path>,
    progress: Option<&crate::waiting::Progress>,
    mut pack_ground: bool,
) -> Result<(w::Texture, w::Sampler, Vec<[f32; 3]>, bool), String> {
    assert!(size.is_power_of_two());
    let texture = device.create_texture(&w::TextureDescriptor {
        label: Some("surface maps"),
        size: w::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: array_layers((sets.len() * 3) as u32, size, size, gl),
        },
        mip_level_count: size.ilog2() + 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format: w::TextureFormat::Rgba8Unorm,
        usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    if let Some(p) = progress {
        p.step("Painting terrain");
        p.total(sets.len());
    }
    let mut means = Vec::with_capacity(sets.len());
    for (index, maps) in sets.iter().enumerate() {
        let mut prepared = match cache {
            Some(dir) if size <= 2048 => Prepared::cached(dir, *maps, size).map(|(v, _)| v),
            _ => Prepared::decode(*maps, size),
        }
        .map_err(|e| format!("material {index}: {e}"))?;
        // The final albedo mip already averages the whole tile in linear light.
        let mean = prepared.channels[0].last().unwrap().get_pixel(0,0);
        means.push(std::array::from_fn(|c| filter::SRGB.decode[mean[c] as usize] as f32 / 65535.));
        // The separate ORM layers remain valid if any tile needs metalness.
        pack_ground = pack_ground && prepared.pack_ground();
        prepared.apply(queue, &texture, index)?;
        if let Some(p) = progress { p.advance(1); }
    }
    let sampler = device.create_sampler(&w::SamplerDescriptor {
        address_mode_u: w::AddressMode::Repeat,
        address_mode_v: w::AddressMode::Repeat,
        mag_filter: w::FilterMode::Linear,
        min_filter: w::FilterMode::Linear,
        mipmap_filter: w::FilterMode::Linear,
        ..Default::default()
    });
    Ok((texture, sampler, means, pack_ground))
}
pub(crate) mod albedo;
mod cooked;
pub(crate) mod filter;
pub mod reload;
/// A validated three-channel material, including every mip level.
pub struct Prepared {
    channels: [Vec<image::RgbaImage>; 3],
    size: u32,
}
impl Prepared {
    pub fn decode(maps: [&[u8]; 3], size: u32) -> Result<Self, String> {
        if !size.is_power_of_two() {
            return Err("expected a power of two".into());
        }
        let mut channels: [Vec<image::RgbaImage>; 3] = Default::default();
        for (i, bytes) in maps.into_iter().enumerate() {
            let image = image::ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .map_err(|e| e.to_string())?;
            let dimensions = image
                .into_dimensions()
                .map_err(|e| format!("channel {i}: {e}"))?;
            if dimensions != (size, size) {
                return Err(format!(
                    "channel {i}: expected {size}x{size}, got {}x{}",
                    dimensions.0, dimensions.1
                ));
            }
            let pixels = image::load_from_memory(bytes)
                .map_err(|e| format!("channel {i}: {e}"))?
                .into_rgba8();
            channels[i] = filter::pyramid(pixels, i);
        }
        Ok(Self { channels, size })
    }
    // Zone terrain reads only normal.xy. Copy AO and roughness into its
    // other two channels AFTER decoding the cache and filtering the mips,
    // preserving RMS roughness and leaving the shared cache untouched.
    fn pack_ground(&mut self) -> bool {
        let [_, normals, orm] = &mut self.channels;
        if orm[0].pixels().any(|p| p[2] != 0) { return false; }
        for (normal, finish) in normals.iter_mut().zip(orm) {
            for (n,m) in normal.pixels_mut().zip(finish.pixels()) {
                n[2] = m[0];
                n[3] = m[1];
            }
        }
        true
    }

    pub(crate) fn apply(
        &self,
        queue: &w::Queue,
        texture: &w::Texture,
        index: usize,
    ) -> Result<(), String> {
        if texture.width() != self.size
            || texture.height() != self.size
            || index >= (texture.depth_or_array_layers() / 3) as usize
        {
            return Err("material does not fit destination".into());
        }
        for (channel, levels) in self.channels.iter().enumerate() {
            for (level, pixels) in levels.iter().enumerate() {
                let side = pixels.width();
                let mut dest = texture.as_image_copy();
                dest.origin.z = (index * 3 + channel) as u32;
                dest.mip_level = level as u32;
                queue.write_texture(
                    dest,
                    pixels.as_raw(),
                    w::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * side),
                        rows_per_image: None,
                    },
                    w::Extent3d {
                        width: side,
                        height: side,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        Ok(())
    }
}

#[test]
fn pack_ground_preserves_filtered_channels_and_rejects_metal() {
    let channels = std::array::from_fn(|i| {
        let pixels = image::RgbaImage::from_fn(2, 2, |x, y| {
            let t = (x + 2 * y) as u8 * 60;
            image::Rgba(match i {
                1 => [124, 128 + t / 4, 253, 255],
                2 => [240 - t, t, 0, 255],
                _ => [10, 20, 30, t],
            })
        });
        filter::pyramid(pixels, i)
    });
    let mut tile = Prepared { channels, size: 2 };
    let before = tile.channels.clone();
    assert!(tile.pack_ground());
    assert_eq!(tile.channels[0], before[0]);
    assert_eq!(tile.channels[2], before[2]);
    for (level, packed) in tile.channels[1].iter().enumerate() {
        for (x, y, p) in packed.enumerate_pixels() {
            let normal = before[1][level].get_pixel(x, y);
            let orm = before[2][level].get_pixel(x, y);
            assert_eq!(p.0, [normal[0], normal[1], orm[0], orm[1]]);
        }
    }
    tile.channels = before;
    tile.channels[2][0].get_pixel_mut(1, 1)[2] = 1;
    let original = tile.channels.clone();
    assert!(!tile.pack_ground());
    assert_eq!(tile.channels, original);
}
