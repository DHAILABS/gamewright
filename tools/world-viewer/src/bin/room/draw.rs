macro_rules! maps {
    ($name:literal) => {
        [
            include_bytes!(concat!(
                "../../../../../games/room/materials/",
                $name,
                "_diff_1k.jpg"
            ))
            .as_slice(),
            include_bytes!(concat!(
                "../../../../../games/room/materials/",
                $name,
                "_nor_gl_1k.jpg"
            ))
            .as_slice(),
            include_bytes!(concat!(
                "../../../../../games/room/materials/",
                $name,
                "_arm_1k.jpg"
            ))
            .as_slice(),
        ]
    };
}
pub const MAPS: [world_viewer::materials::Maps; 3] = [
    maps!("concrete_floor_02"),
    maps!("concrete_wall_004"),
    maps!("wood_table_001"),
];
const BOX_START: usize = 24 + 64 * 4;
const WORDS: usize = BOX_START + 4 + 97 * 8;
use super::geometry::{Geometry, lamp_offset};
use glam::{Mat4, Quat, Vec3};
use gw_room::{EYE, Layout, Observation, Room, Target};
use wgpu::{self as w, util::DeviceExt};
use world_viewer::renderer::{COLOR, DEPTH, Multisample, Renderer};

pub struct Painter {
    pipeline: w::RenderPipeline,
    msaa: Multisample,
    mesh: w::Buffer,
    leaves: Option<super::archive::Leaves>,
    count: u32,
    hud: w::Buffer,
    uniform: w::Buffer,
    binding: w::BindGroup,
}

impl Painter {
    pub fn new(r: &Renderer, layout: &Layout) -> Self {
        let device = r.device();
        let module = device.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("gallery"),
            source: w::ShaderSource::Wgsl(
                concat!(
                    include_str!("../../surface.wgsl"),
                    include_str!("room.wgsl")
                )
                .into(),
            ),
        });
        let pipeline=device.create_render_pipeline(&w::RenderPipelineDescriptor{
        label:Some("room"),layout:None,
        vertex:w::VertexState{module:&module,entry_point:Some("vs"),compilation_options:Default::default(),
          buffers:&[w::VertexBufferLayout{array_stride:40,step_mode:w::VertexStepMode::Vertex,
            attributes:&w::vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32]}]},
        fragment:Some(w::FragmentState{module:&module,entry_point:Some("fs"),compilation_options:Default::default(),targets:&[Some(w::ColorTargetState{format:COLOR,blend:Some(w::BlendState::ALPHA_BLENDING),write_mask:w::ColorWrites::ALL})]}),
        primitive:Default::default(),
        depth_stencil:Some(w::DepthStencilState{format:DEPTH,depth_write_enabled:true,depth_compare:w::CompareFunction::LessEqual,stencil:Default::default(),bias:Default::default()}),
        multisample:w::MultisampleState{count:Multisample::COUNT,..Default::default()},multiview:None,cache:None
    });
        let (data, leaves) = match super::archive::load(layout) {
            Some((hall, leaves)) => (hall, Some(leaves)),
            None => (Geometry::hall(layout), None),
        };
        let mesh = device.create_buffer_init(&w::util::BufferInitDescriptor {
            label: Some("hall"),
            contents: bytemuck::cast_slice(&data.0),
            usage: w::BufferUsages::VERTEX,
        });
        let buffer = |size, usage| {
            device.create_buffer(&w::BufferDescriptor {
                label: None,
                size,
                usage: usage | w::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let hud = buffer(2 << 20, w::BufferUsages::VERTEX);
        let (textures, sampler) = world_viewer::materials::upload(device, r.queue(), &MAPS);
        let uniform = buffer(WORDS as u64 * 4, w::BufferUsages::UNIFORM);
        let binding = device.create_bind_group(&w::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: w::BindingResource::TextureView(&textures),
                },
                w::BindGroupEntry {
                    binding: 2,
                    resource: w::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            msaa: Multisample::new(device),
            mesh,
            leaves,
            pipeline,
            count: data.0.len() as u32,
            hud,
            uniform,
            binding,
        }
    }
    pub fn render(
        &self,
        r: &Renderer,
        target: Option<&w::Texture>,
        room: &Room,
        state: &Observation,
        notice: &str,
    ) {
        let eye = Vec3::new(room.position.x, EYE, room.position.y);
        let rot = Quat::from_rotation_y(-room.yaw()) * Quat::from_rotation_x(room.pitch());
        let vp = Mat4::perspective_rh(62f32.to_radians(), 1.6, 0.025, 50.)
            * Mat4::from_rotation_translation(rot, eye).inverse();
        let layout = room.layout();
        let mut values = [0f32; WORDS];
        for (lights, part) in values[24..BOX_START]
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(&layout.partitions)
        {
            for (slot, sign) in lights.as_chunks_mut::<4>().0.iter_mut().zip([-1., 1.]) {
                let point = part
                    .pose
                    .point3(Vec3::new(sign * lamp_offset(part.width), 1.72, 0.46));
                slot.copy_from_slice(&point.extend(1.).to_array());
            }
        }
        values[BOX_START..BOX_START + 4].copy_from_slice(&[
            layout.half_size.x,
            layout.half_size.y,
            (1 + 3 * layout.partitions.len()) as f32,
            0.,
        ]);
        let occluders = std::iter::once((layout.pedestal(), 0.92)).chain(
            layout.partitions.iter().flat_map(|part| {
                let [a, b] = part.sides();
                [
                    (a, 3.6),
                    (b, 3.6),
                    (part.leaf(state.doors[&part.id].angle_deg), 2.),
                ]
            }),
        );
        for (slot, (rect, height)) in values[BOX_START + 4..]
            .as_chunks_mut::<8>()
            .0
            .iter_mut()
            .zip(occluders)
        {
            slot.copy_from_slice(&[
                rect.center.x,
                rect.center.y,
                rect.axis.x,
                rect.axis.y,
                rect.half.x,
                rect.half.y,
                height,
                0.,
            ]);
        }
        values[..16].copy_from_slice(&vp.to_cols_array());
        values[16..20].copy_from_slice(&eye.extend(1.).to_array());
        values[20..24].copy_from_slice(&[
            layout.altar.x,
            layout.altar.y,
            (layout.partitions.len() * 2) as f32,
            state.collected as u8 as f32,
        ]);
        r.queue()
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&values));
        let mut overlay = Geometry::default();
        overlay.leaves(layout, state, self.leaves.as_ref());
        let dark = [0.003, 0.006, 0.009];
        let gold = [1., 0.75, 0.4];
        let white = [0.95, 0.95, 0.92];
        let title = if state.collected {
            "Relic recovered"
        } else {
            "Find the relic"
        };
        overlay.rect(24., 24., Geometry::width(title) + 34., 34., dark);
        overlay.rect(24., 24., 3., 34., gold);
        overlay.text(42., 46., title, white);
        if !state.collected && state.z_mm > 2900 {
            let guide = "WASD   Move      Click   Look      E   Use      Esc   Exit";
            overlay.rect(24., 572., Geometry::width(guide) + 28., 34., dark);
            overlay.text(38., 594., guide, white);
        }
        let prompt = if state.doors.values().any(|d| d.pending.is_some()) {
            "WAITING"
        } else if !notice.is_empty() {
            notice
        } else {
            match &state.aimed {
                Some(Target::Door(id)) if state.doors[id].open => "E    Close",
                Some(Target::Door(_)) => "E    Open",
                Some(Target::Relic) => "E    Take relic",
                None if state.collected => "",
                None if state.blocked => "BLOCKED",
                None => "",
            }
        };
        if !prompt.is_empty() {
            let w = Geometry::width(prompt);
            overlay.rect((504. - w * 0.5).round() - 14., 480., w + 28., 34., dark);
            overlay.text((504. - w * 0.5).round(), 502., prompt, gold);
        }
        overlay.rect(500., 311., 8., 8., dark);
        overlay.rect(
            502.,
            313.,
            4.,
            4.,
            if state.aimed.is_some() { gold } else { [1.; 3] },
        );
        r.queue()
            .write_buffer(&self.hud, 0, bytemuck::cast_slice(&overlay.0));
        r.paint(target, &self.msaa, |pass| {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.binding, &[]);
            pass.set_vertex_buffer(0, self.mesh.slice(..));
            pass.draw(0..self.count, 0..1);
            pass.set_vertex_buffer(0, self.hud.slice(..));
            pass.draw(0..overlay.0.len() as u32, 0..1);
        });
    }
}
