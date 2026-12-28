//! GPU state belongs to a cast, so reordering and recycled handles cannot transfer momentum.
use super::*;
use crate::renderer::Renderer;
use std::cell::OnceCell;
use wgpu as w;

pub(crate) struct State {
    buffer: w::Buffer,
    params: w::Buffer,
    indirect: w::Buffer,
    group: w::BindGroup,
    simulated: u32,
    origin: Vec3,
    count: u32,
}
pub(crate) type Solver = OnceCell<w::ComputePipeline>;

pub(crate) fn supported(r: &Renderer) -> bool {
    r.info.backend != w::Backend::Gl
        && r.device().limits().max_storage_buffers_per_shader_stage >= 2
        && r.indirect
}

pub(crate) fn pipeline<'a>(solver: &'a Solver, device: &w::Device) -> &'a w::ComputePipeline {
    solver.get_or_init(|| {
        device.create_compute_pipeline(&w::ComputePipelineDescriptor {
            label: Some("VFX fragment solver"),
            layout: None,
            module: &device.create_shader_module(w::include_wgsl!("debris.wgsl")),
            entry_point: Some("integrate"),
            compilation_options: Default::default(),
            cache: None,
        })
    })
}

impl State {
    fn new(d: &w::Device, pipe: &w::ComputePipeline, count: u32, origin: Vec3) -> Self {
        let alloc = |size, usage, label| {
            d.create_buffer(&w::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let buffer = alloc(
            count as u64 * 64,
            w::BufferUsages::STORAGE | w::BufferUsages::VERTEX | w::BufferUsages::COPY_SRC,
            "VFX fragment states",
        );
        let params = alloc(
            352,
            w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            "VFX fragment parameters",
        );
        let indirect = alloc(
            16,
            w::BufferUsages::STORAGE | w::BufferUsages::INDIRECT,
            "VFX draw arguments",
        );
        let group = d.create_bind_group(&w::BindGroupDescriptor {
            label: Some("VFX simulation"),
            layout: &pipe.get_bind_group_layout(0),
            entries: &[
                w::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                w::BindGroupEntry {
                    binding: 1,
                    resource: buffer.as_entire_binding(),
                },
                w::BindGroupEntry {
                    binding: 2,
                    resource: indirect.as_entire_binding(),
                },
            ],
        });
        Self {
            buffer,
            params,
            indirect,
            group,
            simulated: 0,
            origin,
            count,
        }
    }
}
impl Vfx {
    /// Up to eight nearby solid world-space AABBs. Replace before drawing.
    /// Sweeps are against the current boxes, including for catch-up ticks.
    pub fn set_debris_boxes(&mut self, boxes: &[(Vec3, Vec3)]) -> Result<(), &'static str> {
        if boxes.len() > 8
            || boxes
                .iter()
                .any(|(a, b)| !a.is_finite() || !b.is_finite() || !a.cmplt(*b).all())
        {
            return Err("expected at most eight nonempty debris boxes");
        }
        self.debris_boxes.clear();
        self.debris_boxes.extend_from_slice(boxes);
        Ok(())
    }
    pub(crate) fn simulate(
        &self,
        r: &Renderer,
        solver: &Solver,
        reduced: bool,
    ) -> Vec<(w::Buffer, w::Buffer)> {
        let mut draws = Vec::new();
        if reduced || !self.detail || !supported(r) {
            return draws;
        }
        let device = r.device();
        let mut encoder = None;
        let mut left = self.debris_budget.min(32768);
        for c in &self.casts {
            let Some(d) = &c.effect.1.debris else {
                continue;
            };
            let tick = c.tick.saturating_sub((d.delay * HZ).round() as u32);
            if c.stopped || tick == 0 || tick as f32 * DT >= d.life {
                c.fragments.borrow_mut().take();
                continue;
            }
            // Whole bursts only. A late admission catches up from its seed.
            if d.count > left || draws.len() >= 16 {
                continue;
            }
            left -= d.count;
            let pipeline = pipeline(solver, device);
            let mut slot = c.fragments.borrow_mut();
            let state =
                slot.get_or_insert_with(|| State::new(device, pipeline, d.count, c.launch_origin));
            if state.simulated < tick {
                let mut data = [[0f32; 4]; 22];
                data[..6].copy_from_slice(&[
                    state.origin.extend(state.origin.y).to_array(),
                    d.wind.extend(d.bounce).to_array(),
                    d.color.extend(d.radius).to_array(),
                    [d.speed, d.lift, d.life, (d.emission * HZ).round()],
                    [
                        state.simulated as f32,
                        tick as f32,
                        (c.field_seed & 0xffffff) as f32,
                        d.count as f32,
                    ],
                    d.offset.extend(d.vortex).to_array(),
                ]);
                for (row, (lo, hi)) in data[6..].chunks_exact_mut(2).zip(&self.debris_boxes) {
                    row[0] = lo.extend(1.).to_array();
                    row[1] = hi.extend(0.).to_array();
                }
                r.queue()
                    .write_buffer(&state.params, 0, bytemuck::cast_slice(&data));
                let cmd = encoder
                    .get_or_insert_with(|| device.create_command_encoder(&Default::default()));
                let mut pass = cmd.begin_compute_pass(&w::ComputePassDescriptor {
                    label: Some("debris"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &state.group, &[]);
                pass.dispatch_workgroups(state.count.div_ceil(64), 1, 1);
                state.simulated = tick;
            }
            draws.push((state.buffer.clone(), state.indirect.clone()));
        }
        if let Some(cmd) = encoder {
            r.queue().submit([cmd.finish()]);
        }
        draws
    }
}

#[test]
fn gpu_debris_respects_thin_wall() {
    let r = Renderer::headless().unwrap();
    if !supported(&r) {
        return;
    }
    let solver = Solver::default();
    let extent = |wall: bool| {
        let mut v = Vfx::default();
        if wall {
            v.set_debris_boxes(&[(Vec3::new(0.45, -1., -15.), Vec3::new(0.452, 15., 15.))])
                .unwrap();
            assert!(v.set_debris_boxes(&[(Vec3::ZERO, Vec3::ZERO)]).is_err());
        }
        v.play(&Effect::eruption(), Vec3::ZERO, Vec3::ZERO, 3)
            .unwrap();
        for _ in 0..45 {
            v.advance(1. / 60.);
        }
        let draws = v.simulate(&r, &solver, false);
        let b = &draws[0].0;
        let d = r.device();
        let read = d.create_buffer(&w::BufferDescriptor {
            size: b.size(),
            label: None,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut cmd = d.create_command_encoder(&Default::default());
        cmd.copy_buffer_to_buffer(b, 0, &read, 0, b.size());
        r.queue().submit([cmd.finish()]);
        read.slice(..).map_async(w::MapMode::Read, |v| v.unwrap());
        d.poll(w::Maintain::Wait);
        let bytes = read.slice(..).get_mapped_range();
        bytemuck::cast_slice::<u8, f32>(&bytes)
            .chunks_exact(16)
            .map(|p| p[0])
            .fold(f32::NEG_INFINITY, f32::max)
    };
    assert!(extent(false) > 1.);
    assert!(extent(true) <= 0.45);
}
