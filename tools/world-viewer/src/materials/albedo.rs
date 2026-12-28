//! Six sRGB layers for the single-pass textured tier. No normal or ORM decode.
use super::*;
use crate::renderer::Renderer;
const EDGE: u32 = 256;

pub(crate) struct Ground {
    pub layout: w::BindGroupLayout,
    pub group: w::BindGroup,
    tiles: w::Texture,
}
impl Ground {
    pub fn new(r: &Renderer, maps: &[[&[u8]; 3]; 6]) -> Result<Self, String> {
        let d = r.device();
        let tiles = d.create_texture(&w::TextureDescriptor {
            label: Some("lightweight albedo"),
            size: w::Extent3d {
                width: EDGE,
                height: EDGE,
                depth_or_array_layers: array_layers(
                    6,
                    EDGE,
                    EDGE,
                    r.info.backend == w::Backend::Gl,
                ),
            },
            mip_level_count: EDGE.ilog2() + 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: w::TextureFormat::Rgba8UnormSrgb,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tiles.create_view(&w::TextureViewDescriptor {
            dimension: Some(w::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            address_mode_u: w::AddressMode::Repeat,
            address_mode_v: w::AddressMode::Repeat,
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            mipmap_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let layout = d.create_bind_group_layout(&w::BindGroupLayoutDescriptor {
            label: Some("ground albedo"),
            entries: &[
                w::BindGroupLayoutEntry {
                    binding: 9,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Texture {
                        sample_type: w::TextureSampleType::Float { filterable: true },
                        view_dimension: w::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                w::BindGroupLayoutEntry {
                    binding: 10,
                    visibility: w::ShaderStages::FRAGMENT,
                    ty: w::BindingType::Sampler(w::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("ground albedo"),
            layout: &layout,
            entries: &[
                w::BindGroupEntry {
                    binding: 9,
                    resource: w::BindingResource::TextureView(&view),
                },
                w::BindGroupEntry {
                    binding: 10,
                    resource: w::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let ground = Self {
            layout,
            group,
            tiles,
        };
        for (i, [bytes, _, _]) in maps.iter().enumerate() {
            let size = image::ImageReader::new(std::io::Cursor::new(bytes))
                .with_guessed_format()
                .map_err(|e| e.to_string())?
                .into_dimensions()
                .map_err(|e| format!("albedo {i}: {e}"))?;
            if !matches!(size, (512, 512) | (1024, 1024) | (256, 256)) {
                return Err(format!("unsupported albedo size {size:?} at {i}"));
            }
            let image = image::load_from_memory(bytes)
                .map_err(|e| e.to_string())?
                .into_rgba8();
            ground.write(r, i, &filter::pyramid(image, 0))?;
        }
        Ok(ground)
    }
    pub fn update(&self, r: &Renderer, i: usize, material: &Prepared) -> Result<(), String> {
        self.write(r, i, &material.channels[0])
    }
    fn write(&self, r: &Renderer, i: usize, levels: &[image::RgbaImage]) -> Result<(), String> {
        if i >= 6 || !levels.iter().any(|im| im.width() == EDGE) {
            return Err("material does not fit albedo array".into());
        }
        for (level, pixels) in levels.iter().filter(|im| im.width() <= EDGE).enumerate() {
            let mut dest = self.tiles.as_image_copy();
            dest.mip_level = level as u32;
            dest.origin.z = i as u32;
            let side = pixels.width();
            r.queue().write_texture(
                dest,
                pixels.as_raw(),
                w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(side * 4),
                    rows_per_image: None,
                },
                w::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
            );
        }
        Ok(())
    }
}
