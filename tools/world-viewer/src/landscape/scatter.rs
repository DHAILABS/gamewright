//! Small opaque ground cover. Two material-free triangle meshes, no shadow
//! casting or picking. Keep trees and interactive objects in ordinary batches.
use super::*;
use std::cell::Cell;
pub(crate) mod plant;
mod rules;
pub(crate) use rules::{Filled, RuleBatches, Slot};

#[derive(Clone)]
struct Compute {
    pipe: w::ComputePipeline,
    group: w::BindGroup,
    params: w::Buffer,
    input: w::Buffer,
    args: w::Buffer,
}
/// A bounded instance pool. Replace the placements when a stream publishes.
/// With compute and indirect execution the CPU never reads visible counts.
pub struct Scatter {
    meshes: [Batch; 2],
    capacity: usize,
    radius: f32,
    split: f32,
    limit: f32,
    output: w::Buffer,
    gpu: Option<Compute>,
    items: Vec<[f32; super::ROW]>,
    counts: Cell<[u32; 2]>,
    cover: [f32;4],
    /// The distance a rule's plants thin out by: `limit`, unless they are drawn less far.
    thins: f32,
    runs: Vec<crate::scene::Bounds>,
    plant: Option<plant::Plant>,
    /// A second input buffer, filled while the first is drawn from.
    spare: Option<(w::Buffer, w::BindGroup)>,
}
impl Scatter {
    pub fn new(
        r: &Renderer,
        meshes: [&[[f32; 6]]; 2],
        capacity: usize,
        split: f32,
        limit: f32,
    ) -> Result<Self, &'static str> {
        Self::with_pipeline(r,meshes,capacity,split,limit,None)
    }

    fn with_pipeline(r: &Renderer, meshes: [&[[f32;6]];2], capacity: usize, split: f32,
                     limit: f32, shared: Option<&w::ComputePipeline>) -> Result<Self,&'static str> {
        let device = r.device();
        let limits = device.limits();
        if !(1..=262144).contains(&capacity)
            || capacity as u64 * 8 * super::ROW as u64 > limits.max_buffer_size
            || !split.is_finite()
            || !limit.is_finite()
            || split <= 0.
            || limit <= 0.
            || meshes[0].is_empty()
            || meshes.iter().any(|m| {
                m.len() % 3 != 0 || !m.iter().flatten().all(|x| x.is_finite())
            })
        {
            return Err("invalid scatter batch");
        }
        let radius = meshes.iter().map(|m| Batch::radius(m)).fold(0., f32::max);
        let meshes = meshes.map(|m| Batch::new(r, m));
        let (output,gpu) = Self::buffers(r.device(),Self::may_compute(r),capacity,shared);
        Ok(Self {
            meshes,
            capacity,
            radius,
            split,
            limit,
            cover: [0.;4],
            thins: limit,
            runs: vec![],
            plant: None,
            spare: None,
            output,
            gpu,
            items: vec![],
            counts: Cell::new([0; 2]),
        })
    }

    fn may_compute(r: &Renderer) -> bool {
        r.indirect && r.info.backend != w::Backend::Gl
    }

    fn buffers(device: &w::Device, may_compute: bool, capacity: usize, shared: Option<&w::ComputePipeline>)
        -> (w::Buffer, Option<Compute>)
    {
        let limits = device.limits();
        let compute = may_compute
            && limits.max_storage_buffers_per_shader_stage >= 3
            && limits.max_compute_workgroup_size_x >= 64
            && limits.max_storage_buffer_binding_size as usize >= capacity * 128;
        use w::BufferUsages as U;
        let alloc = |size, usage, label| {
            device.create_buffer(&w::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | U::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let output = alloc(
            capacity as u64 * 8 * super::ROW as u64,
            if compute {
                U::VERTEX | U::STORAGE
            } else {
                U::VERTEX
            },
            "ground cover instances",
        );
        let gpu = compute.then(|| {
            let pipe = shared.cloned().unwrap_or_else(|| device.create_compute_pipeline(&w::ComputePipelineDescriptor {
                label: Some("ground cover visibility"),
                layout: None,
                module: &device.create_shader_module(w::include_wgsl!("scatter.wgsl")),
                entry_point: Some("gather"),
                compilation_options: Default::default(),
                cache: None,
            }));
            let input = alloc(capacity as u64 * 4 * super::ROW as u64, U::STORAGE, "ground cover input");
            let params = alloc(176, U::UNIFORM, "ground cover view");
            let args = alloc(
                32+4*(capacity as u64).div_ceil(32),
                U::STORAGE | U::INDIRECT | U::COPY_SRC,
                "ground cover draw counts",
            );
            let group = Self::group(device,&pipe,[&params,&input,&output,&args]);
            Compute {
                pipe,
                input,
                params,
                args,
                group,
            }
        });
        (output,gpu)
    }
    fn group(device: &w::Device, pipe: &w::ComputePipeline, buffers: [&w::Buffer;4]) -> w::BindGroup {
        device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("ground cover"),
            layout: &pipe.get_bind_group_layout(0),
            entries: &std::array::from_fn::<_, 4, _>(|i| w::BindGroupEntry {
                binding: i as u32,
                resource: buffers[i].as_entire_binding(),
            }),
        })
    }
    pub fn gpu_driven(&self) -> bool {
        self.gpu.is_some()
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    /// World XYZ, uniform scale, yaw in radians, linear tint RGB.
    pub fn replace(&mut self, r: &Renderer, placements: &[[f32; 8]]) -> Result<(), &'static str> {
        if placements.len() > self.capacity
            || placements
                .iter()
                .any(|p| p[3] <= 0. || !p.iter().all(|x| x.is_finite()))
        {
            return Err("invalid scatter instances or capacity exceeded");
        }
        self.items.clear();
        self.items
            .extend(placements.iter().map(|&[x, y, z, s, yaw, a, b, c]| {
                [x, y, z, s, s, s, yaw, 0., 0., 0., 0., 0., 0., a, b, c, 0., 0.]
            }));
        self.publish(r);
        Ok(())
    }
    fn publish(&self, r: &Renderer) {
        if let Some(g) = &self.gpu
            && !self.items.is_empty()
        {
            r.queue()
                .write_buffer(&g.input, 0, bytemuck::cast_slice(&self.items))
        }
    }
    pub(super) fn prepare(&self, r: &Renderer, vp: Mat4, eye: Vec3, breeze: Breeze) {
        if self.is_empty() { return; }
        if self.gpu.is_some() {
            let mut encoder = r.device().create_command_encoder(&Default::default());
            self.gather(r,vp,eye,breeze,false,Some(&mut encoder.begin_compute_pass(&Default::default())));
            r.queue().submit([encoder.finish()]);
        } else {
            self.gather(r,vp,eye,breeze,false,None);
        }
    }
    fn gather(&self, r: &Renderer, vp: Mat4, eye: Vec3, breeze: Breeze, pyramid: bool, pass: Option<&mut w::ComputePass>) {
        if self.is_empty() || self.limit <= 0. {
            return;
        }
        let planes =
            crate::scene::frustum(vp).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        let actor = breeze.centre.extend(breeze.radius.max(0.001));
        let q = r.queue();
        if let Some(g) = &self.gpu {
            let mut data = [[0f32; 4]; 11];
            data[9] = self.cover;
            data[10][0] = self.thins;
            for (row, p) in data.iter_mut().zip(planes) {
                *row = p.to_array()
            }
            data[6] = eye.extend(self.limit).to_array();
            data[7] = actor.to_array();
            if pyramid {data[7][3]=-1.;}
            data[8] = [
                self.len() as f32,
                self.radius,
                self.split,
                self.capacity as f32,
            ];
            q.write_buffer(&g.params, 0, bytemuck::cast_slice(&data));
            q.write_buffer(
                &g.args,
                0,
                bytemuck::cast_slice(&self.meshes.each_ref().map(|m| [m.count, 0, 0, 0])),
            );
            let pass = pass.expect("GPU scatter needs a compute pass");
            pass.set_pipeline(&g.pipe);
            pass.set_bind_group(0, &g.group, &[]);
            pass.dispatch_workgroups((self.len() as u32).div_ceil(64), 1, 1);
        } else {
            let mut streams: [Vec<_>; 2] = Default::default();
            for mut p in self.items.iter().copied() {
                let at = Vec3::from_slice(&p);
                let radius = p[3] * self.radius;
                let distance = at.distance(eye);
                if distance > self.limit + radius || !intersects_radius(&planes, at, radius) {
                    continue;
                }
                if self.plant.is_some() {
                    if let Some(lod) = rules::plant_lod(&mut p,self.cover,distance,self.limit,self.split,self.thins) {
                        streams[lod].push(p);
                    }
                    continue;
                }
                if self.cover[0]>0. {
                    for (level,mask) in rules::masks(p,self.cover,distance,self.limit,self.split,self.thins)
                        .into_iter().enumerate()
                    {
                        if let Some(mask) = mask {
                            p[12] = 8.+mask;
                            streams[level].push(p);
                        }
                    }
                    continue;
                }
                p[4] *= 1. - 0.82 * (1. - at.distance(actor.truncate()) / actor.w).max(0.);
                streams[usize::from(distance > p[3] * self.split)].push(p);
            }
            self.counts.set(streams.each_ref().map(|s| s.len() as u32));
            for (i, s) in streams.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
                q.write_buffer(
                    &self.output,
                    (i * self.capacity * 4 * super::ROW) as u64,
                    bytemuck::cast_slice(s),
                );
            }
        }
    }
    pub(super) fn draw(&self, pass: &mut w::RenderPass) {
        if self.is_empty() || self.limit <= 0. {
            return;
        }
        for (i, m) in self.meshes.iter().enumerate() {
            if m.count == 0 { continue; }
            let start = (i * self.capacity * 4 * super::ROW) as u64;
            pass.set_vertex_buffer(0, m.mesh.slice(..));
            pass.set_vertex_buffer(
                1,
                self.output.slice(start..start + (self.capacity * 4 * super::ROW) as u64),
            );
            if let Some(plant) = &self.plant {
                pass.set_vertex_buffer(2, plant.vertices[i].slice(..));
            }
            if let Some(g) = &self.gpu {
                pass.draw_indirect(&g.args, i as u64 * 16)
            } else {
                pass.draw(0..m.count, 0..self.counts.get()[i])
            }
        }
    }
}

#[test]
fn indirect_lod_culls_outside_and_resets_counts() {
    let r = Renderer::headless().unwrap();
    let tri = [
        [0., 0., 0., 1., 1., 1.],
        [0.1, 0., 0., 1., 1., 1.],
        [0., 0.1, 0., 1., 1., 1.],
    ];
    let mut s = Scatter::new(&r, [&tri, &tri], 4, 0.5, 2.).unwrap();
    let item = |x| [x, 0., 0.1, 1., 0., 1., 1., 1.];
    s.replace(&r, &[item(0.), item(0.8), item(1.4), item(4.)])
        .unwrap();
    assert!(s.replace(&r, &[item(0.); 5]).is_err());
    for want in [[1, 1], [0, 1]] {
        s.prepare(&r, Mat4::IDENTITY, Vec3::ZERO, Breeze::default());
        if let Some(g) = &s.gpu {
            let d = r.device();
            let buf = d.create_buffer(&w::BufferDescriptor {
                size: 32,
                label: None,
                usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut cmd = d.create_command_encoder(&Default::default());
            cmd.copy_buffer_to_buffer(&g.args, 0, &buf, 0, 32);
            r.queue().submit([cmd.finish()]);
            buf.slice(..).map_async(w::MapMode::Read, |ok| ok.unwrap());
            d.poll(w::Maintain::Wait);
            let bytes = buf.slice(..).get_mapped_range();
            let args: &[u32] = bytemuck::cast_slice(&bytes);
            assert_eq!([args[1], args[5]], want);
        } else {
            assert_eq!(s.counts.get(), want)
        }
        s.replace(&r, &[item(0.9)]).unwrap();
    }
}
