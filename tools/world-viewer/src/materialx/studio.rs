//! Headless look development using the same compiled material as Landscape.
use super::*;
use crate::{
    paint::{Paint, Wrap},
    renderer::{COLOR, Renderer},
};
use std::path::Path;
use wgpu as w;

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum Shape {
    Sphere,
    Ring,
    Vase,
    Block,
    Knot,
    Flat,
    Fluted,
    Goblet,
    BaseColor,
    Normal,
    Orm,
    Emission,
}
pub struct Studio {
    pipe: w::RenderPipeline,
    group: w::BindGroup,
    settings: w::Buffer,
}
impl Program {
    /// Build an independently editable painted surface with the document image
    /// and declared live parameter defaults. Slot numbering starts at zero.
    pub fn surface(&self, r: &Renderer, dir: &Path, slot: usize) -> Result<crate::paint::Surface> {
        use crate::paint::{Parameters, Surface};
        let maps = self.load_maps(r, dir)?;
        let surface = Surface::graph_maps(r, &maps, self.report.blend, self.report.mask);
        surface.material_slot(r, Some(slot))?;
        surface.set(
            r,
            Parameters {
                custom: self.defaults(),
                ..Default::default()
            },
        )?;
        Ok(surface)
    }
    pub fn load_maps(&self, r: &Renderer, dir: &Path) -> Result<Vec<Paint>> {
        self.report
            .maps
            .iter()
            .map(|(file, srgb)| self.load_map(r, dir, file, *srgb))
            .collect()
    }
    /// First bound image, for callers using a single map.
    pub fn load_image(&self, r: &Renderer, dir: &Path) -> Result<Option<Paint>> {
        self.report
            .maps
            .first()
            .map(|(file, srgb)| self.load_map(r, dir, file, *srgb))
            .transpose()
    }
    fn load_map(&self, r: &Renderer, dir: &Path, file: &str, srgb: bool) -> Result<Paint> {
        let dir = dir.canonicalize()?;
        let path = dir.join(file).canonicalize()?;
        ensure!(
            path.starts_with(dir) && path.is_file(),
            "image must be in the material directory"
        );
        let mut input = image::ImageReader::open(path)?;
        let mut limits = image::Limits::default();
        limits.max_image_height = Some(8192);
        limits.max_image_width = Some(8192);
        limits.max_alloc = Some(256 * 1024 * 1024);
        input.limits(limits);
        Ok((if srgb { Paint::new } else { Paint::linear })(
            r,
            &input.decode()?.into_rgba8(),
            [Wrap::Repeat; 2],
        ))
    }
}
impl Studio {
    pub fn new(r: &Renderer, mat: &Program, dir: &Path) -> Result<Self> {
        let source = format!("{}\n{}", mat.source(), include_str!("studio.wgsl"));
        validate_wgsl(&source)?;
        let d = r.device();
        let images = mat.load_maps(r, dir)?;
        d.push_error_scope(w::ErrorFilter::Validation);
        let shader = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("MaterialX studio"),
            source: w::ShaderSource::Wgsl(source.into()),
        });
        let pipe = d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("MaterialX preview"),
            layout: None,
            vertex: w::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(w::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(COLOR.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        if let Some(e) = pollster::block_on(d.pop_error_scope()) {
            bail!("{e}")
        }
        let settings = d.create_buffer(&w::BufferDescriptor {
            label: None,
            size: 48,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut entries = vec![w::BindGroupEntry {
            binding: 0,
            resource: settings.as_entire_binding(),
        }];
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            address_mode_u: w::AddressMode::Repeat,
            address_mode_v: w::AddressMode::Repeat,
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        for (i, img) in images.iter().enumerate() {
            entries.push(w::BindGroupEntry {
                binding: if i == 0 { 1 } else { i as u32 + 2 },
                resource: w::BindingResource::TextureView(&img.view),
            });
        }
        if !images.is_empty() {
            entries.push(w::BindGroupEntry {
                binding: 2,
                resource: w::BindingResource::Sampler(&sampler),
            });
        }
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &pipe.get_bind_group_layout(0),
            entries: &entries,
        });
        Ok(Self {
            pipe,
            group,
            settings,
        })
    }
    /// Evaluate the unit UV square, preserving numeric data in normal and ORM.
    pub fn bake(&self, r: &Renderer, dir: &Path, time: f32, params: [f32; 4]) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        for (name, shape) in [
            ("base-color", Shape::BaseColor),
            ("normal", Shape::Normal),
            ("orm", Shape::Orm),
            ("emission", Shape::Emission),
        ] {
            self.render(r, shape, time, 0., 1., params)?
                .save(dir.join(format!("{name}.png")))?;
        }
        Ok(())
    }
    pub fn render(
        &self,
        r: &Renderer,
        shape: Shape,
        time: f32,
        turn: f32,
        zoom: f32,
        params: [f32; 4],
    ) -> Result<image::RgbaImage> {
        ensure!(
            zoom > 0.
                && zoom.is_finite()
                && time.is_finite()
                && turn.is_finite()
                && params.iter().all(|v| v.is_finite()),
            "invalid preview settings"
        );
        let size = r.extent();
        let data = [
            [size.width as f32, size.height as f32, time, turn],
            params,
            [shape as u32 as f32, zoom, 0., 0.],
        ];
        r.queue()
            .write_buffer(&self.settings, 0, bytemuck::cast_slice(&data));
        let mut enc = r.device().create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&w::RenderPassDescriptor {
                label: Some("MaterialX preview"),
                color_attachments: &[Some(w::RenderPassColorAttachment {
                    view: &r.color,
                    resolve_target: None,
                    ops: w::Operations {
                        load: w::LoadOp::Clear(w::Color::BLACK),
                        store: w::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipe);
            pass.set_bind_group(0, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
        r.queue().submit([enc.finish()]);
        r.readback()
    }
}
