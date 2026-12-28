//! A film on the screen: its picture in its own size, scaled once by the graphics card, and a
//! page over it. Two films lie over each other while one goes over into the next. Each picture is
//! sent once, as the decoder made it.
use crate::{
    landscape::Canvas,
    movie::Picture,
    overlay::Overlay,
    renderer::{COLOR, DEPTH, Renderer},
};
use wgpu as w;

pub struct Screen {
    canvas: Canvas,
    pipeline: w::RenderPipeline,
    sampler: w::Sampler,
    turn: w::Buffer,
    /// The film that is shown, and the one that comes over it.
    films: [Film; 2],
    group: w::BindGroup,
}
struct Film {
    size: [u32; 2],
    planes: [w::Texture; 3],
}
impl Film {
    fn new(d: &w::Device, size: [u32; 2]) -> Self {
        let plane = |[width, height]: [u32; 2]| {
            d.create_texture(&w::TextureDescriptor {
                label: Some("Film"),
                size: w::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: w::TextureDimension::D2,
                format: w::TextureFormat::R8Unorm,
                usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let half = size.map(|v| v.div_ceil(2));
        Self { size, planes: [plane(size), plane(half), plane(half)] }
    }
}
impl Screen {
    pub fn new(r: &Renderer) -> anyhow::Result<Self> {
        let d = r.device();
        let module = d.create_shader_module(w::include_wgsl!("reel.wgsl"));
        let pipeline = d.create_render_pipeline(&w::RenderPipelineDescriptor {
            label: Some("Film"),
            layout: None,
            vertex: w::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
            fragment: Some(w::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(COLOR.into())],
            }),
            primitive: Default::default(),
            depth_stencil: Some(w::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: false,
                depth_compare: w::CompareFunction::Always,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let sampler = d.create_sampler(&w::SamplerDescriptor {
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let turn = d.create_buffer(&w::BufferDescriptor {
            label: Some("Film"),
            size: 16,
            usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let films = [Film::new(d, [2, 2]), Film::new(d, [2, 2])];
        let group = group(d, &pipeline, &sampler, &turn, &films);
        let mut screen = Self { canvas: Canvas::new(r, &[], false)?, pipeline, sampler, turn, films, group };
        // Black until the first picture is there.
        let black = Picture { size: [2, 2], planes: [vec![16; 4], vec![128], vec![128]], number: 0, rate: 1. };
        for over in [false, true] { screen.lay(r, over, &black) }
        Ok(screen)
    }
    fn bind(&mut self, r: &Renderer) {
        self.group = group(r.device(), &self.pipeline, &self.sampler, &self.turn, &self.films)
    }
    /// The next picture of the film that is shown, or with `over` of the one that comes over it.
    pub fn lay(&mut self, r: &Renderer, over: bool, p: &Picture) {
        let film = &mut self.films[usize::from(over)];
        let new = film.size != p.size;
        if new {
            *film = Film::new(r.device(), p.size);
        }
        for (texture, plane) in film.planes.iter().zip(&p.planes) {
            let size = texture.size();
            r.queue().write_texture(
                texture.as_image_copy(),
                plane,
                w::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(size.width), rows_per_image: None },
                size,
            );
        }
        if new {
            self.bind(r)
        }
    }
    /// The one that came over it is the film that is shown now.
    pub fn change(&mut self, r: &Renderer) {
        self.films.swap(0, 1);
        self.bind(r)
    }
    /// Draw the film as large as it fits, `turn` of the way over into the second one, and `page`
    /// on it at the player's `scale`.
    pub fn draw(&mut self, r: &Renderer, target: Option<&w::Texture>, scale: f32, turn: f32, page: impl FnOnce(&mut Overlay)) {
        self.canvas.interface_scale = scale;
        r.queue().write_buffer(&self.turn, 0, bytemuck::cast_slice(&[turn, 0., 0., 0.]));
        let size = r.extent();
        let [w, h] = [size.width as f32, size.height as f32];
        let film = self.films[0].size.map(|v| v as f32);
        let factor = (w / film[0]).min(h / film[1]);
        let [a, b] = [(film[0] * factor).min(w), (film[1] * factor).min(h)];
        let (pipeline, group) = (&self.pipeline, &self.group);
        self.canvas.draw_over(
            r,
            target,
            |pass| {
                pass.set_viewport((w - a) / 2., (h - b) / 2., a, b, 0., 1.);
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
                pass.set_viewport(0., 0., w, h, 0., 1.);
            },
            page,
        );
    }
}
fn group(d: &w::Device, pipeline: &w::RenderPipeline, sampler: &w::Sampler, turn: &w::Buffer, films: &[Film; 2]) -> w::BindGroup {
    let views: Vec<_> = films.iter().flat_map(|f| &f.planes).map(|t| t.create_view(&Default::default())).collect();
    let mut entries = vec![
        w::BindGroupEntry { binding: 0, resource: turn.as_entire_binding() },
        w::BindGroupEntry { binding: 1, resource: w::BindingResource::Sampler(sampler) },
    ];
    entries.extend(views.iter().zip(2..).map(|(v, binding)| w::BindGroupEntry { binding, resource: w::BindingResource::TextureView(v) }));
    d.create_bind_group(&w::BindGroupDescriptor { label: Some("Film"), layout: &pipeline.get_bind_group_layout(0), entries: &entries })
}

/// The colours, the rows and the way over, read back from the card. Needs one, or a software one.
#[test]
#[ignore = "needs a graphics adapter"]
fn a_film_is_shown_upright_in_its_colours() {
    let mut r = Renderer::headless().unwrap();
    r.resize_frame(320, 240);
    let mut screen = Screen::new(&r).unwrap();
    // 8 by 4: red above, black below. Red is 63, 102, 240.
    let half = |above: u8, below: u8, n: usize| [vec![above; n / 2], vec![below; n / 2]].concat();
    let picture = |y, u, v| Picture { size: [8, 4], planes: [half(y, 16, 32), half(u, 128, 8), half(v, 128, 8)], number: 0, rate: 24. };
    screen.lay(&r, false, &picture(63, 102, 240));
    screen.draw(&r, None, 1., 0., |_| ());
    let seen = r.readback().unwrap();
    // 320 by 160 of it, with 40 rows of black over and under it.
    let near = |p: image::Rgba<u8>, c: [u8; 3]| p.0.iter().zip(c).all(|(a, b)| a.abs_diff(b) < 4);
    for (y, c) in [(20, [0; 3]), (60, [255, 0, 0]), (180, [0; 3]), (220, [0; 3])] {
        assert!(near(*seen.get_pixel(160, y), c), "row {y}: {:?}", seen.get_pixel(160, y));
    }
    // White comes over it, half of the way and then all of it.
    screen.lay(&r, true, &picture(235, 128, 128));
    screen.draw(&r, None, 1., 0.5, |_| ());
    assert!(near(*r.readback().unwrap().get_pixel(160, 60), [255, 128, 128]));
    screen.change(&r);
    screen.draw(&r, None, 1., 0., |_| ());
    assert!(near(*r.readback().unwrap().get_pixel(160, 60), [255; 3]));
}
