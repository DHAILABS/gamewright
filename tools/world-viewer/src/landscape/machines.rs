//! A read-only vertex table shared by all passes, including the small WebGL
//! renderer. Integer texels preserve the float bits without filtering. Only
//! the short tail of shared clocks is rebased when the minute changes.
use super::*;
use crate::desktop::level::Move;
use glam::Affine3A;
use gw_assets::motion::{Heat, Motion, Period, Turns};
use std::sync::Arc;

pub(super) fn layout() -> w::BindGroupLayoutEntry {
    w::BindGroupLayoutEntry {
        binding: 16,
        visibility: w::ShaderStages::VERTEX,
        ty: w::BindingType::Texture {
            sample_type: w::TextureSampleType::Uint,
            view_dimension: w::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

pub(super) fn entry(view: &w::TextureView) -> w::BindGroupEntry<'_> {
    w::BindGroupEntry { binding: 16, resource: w::BindingResource::TextureView(view) }
}

fn texture(d: &w::Device, width: u32, height: u32) -> w::Texture {
    d.create_texture(&w::TextureDescriptor {
        label: Some("machine movements"),
        size: w::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: w::TextureDimension::D2,
        format: w::TextureFormat::Rgba32Uint,
        usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

pub(super) fn empty(d: &w::Device) -> w::TextureView {
    texture(d, 1, 1).create_view(&Default::default())
}

fn send(r: &Renderer, to: &w::Texture, y: u32, data: &[[f32; 4]]) {
    let width = to.width();
    r.queue().write_texture(
        w::TexelCopyTextureInfo { origin: w::Origin3d { x: 0, y, z: 0 }, ..to.as_image_copy() },
        bytemuck::cast_slice(data),
        w::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 16), rows_per_image: None },
        w::Extent3d { width, height: data.len() as u32 / width, depth_or_array_layers: 1 },
    );
}

#[derive(Default)]
pub(crate) struct Table {
    rows: Vec<[f32; 4]>,
    paths: FastMap<usize, usize>,
    periods: Vec<[f64; 2]>,
    clocks: FastMap<[u64; 2], usize>,
    inspect: FastMap<usize, (Arc<Move>, Affine3A)>,
}

impl Table {
    fn clock(&mut self, period: Period, from: f64) -> [f32; 2] {
        let [a, b] = match period { Turns::Whole(n) => [n, 1.], Turns::Of(ratio) => ratio };
        let index = *self.clocks.entry([a.to_bits(), b.to_bits()]).or_insert_with(|| {
            self.periods.push([a, b]);
            self.periods.len()
        });
        [index as f32, ((from * b).rem_euclid(a) / a) as f32]
    }

    fn heat(&mut self, heat: &Heat) -> f32 {
        let (period, from) = heat.clock();
        let [clock, phase] = self.clock(period, from);
        let start = self.rows.len();
        self.rows.push([clock, phase, heat.stops().len() as f32, 0.]);
        for (at, value) in heat.stops() {
            self.rows.push([(at / period.seconds()) as f32, value, 0., 0.]);
        }
        start as f32
    }

    // Instructions are applied inside out. A constant change of frame is
    // two texels. A timed step takes four, plus its shared path, if any.
    fn change_frame(code: &mut Vec<[f32; 4]>, at: Affine3A) {
        let z = at.matrix3.z_axis;
        code.push(Vec3::from(at.translation).extend(0.).to_array());
        code.push([z.x, z.z, 0., 0.]);
    }

    fn step(&mut self, code: &mut Vec<[f32; 4]>, pivot: Vec3, motion: Motion) {
        let beat = |table: &mut Self, period: Period, from: f64, near: f64, far: Option<f64>, up: Option<f64>| {
            let far = far.unwrap_or(near);
            let seconds = period.seconds();
            let travel = (seconds - near - far) / seconds;
            let out = travel * up.unwrap_or(0.5);
            let [clock, phase] = table.clock(period, from);
            (clock, phase, [out as f32, (out + far / seconds) as f32, (travel - out) as f32, 0.])
        };
        let (kind, axis, hinge, clock, phase, params) = match motion {
            Motion::Still => {
                if pivot != Vec3::ZERO { Self::change_frame(code, Affine3A::from_translation(pivot)); }
                return;
            }
            Motion::Turn(t) => {
                let [a, b] = match t.turns { Turns::Whole(a) => [a, 1.], Turns::Of(ratio) => ratio };
                let clock = if a == 0. { 0. } else { self.clock(Turns::Of([60. * b, a.abs()]), 0.)[0] };
                let (count, moving) = t.steps.map_or((0., 0.), |s|
                    (s.per_turn as f32, (s.seconds * a.abs() * f64::from(s.per_turn) / (60. * b)) as f32));
                (1., t.axis, t.at, clock, (t.from % 360.).to_radians() as f32,
                    [a.signum() as f32 * std::f32::consts::TAU, count, moving, 0.])
            }
            Motion::Slide(s) => {
                let (clock, phase, params) = beat(self, s.period, s.from, s.pause, s.pause_far, s.up_share);
                (2., s.by, [0.; 3], clock, phase, params)
            }
            Motion::Swing(s) => {
                let (clock, phase, mut params) = beat(self, s.period, s.from, s.pause, s.pause_far, s.up_share);
                params[3] = s.degrees.to_radians();
                (3., s.axis, s.at, clock, phase, params)
            }
            Motion::Cycle(c) => {
                let (period, from, axis, hinge) = c.frame();
                let [clock, phase] = self.clock(period, from);
                let start = *self.paths.entry(std::ptr::from_ref(c) as usize).or_insert_with(|| {
                    let start = self.rows.len();
                    for (at, by, angle, straight, jump) in c.stops() {
                        self.rows.push([(at / period.seconds()) as f32, straight as u8 as f32, jump as u8 as f32, 0.]);
                        self.rows.push(Vec3::from(by).extend(angle.to_radians() as f32).to_array());
                    }
                    start
                });
                (4., axis, hinge, clock, phase, [start as f32, c.stops().len() as f32, 0., 0.])
            }
            Motion::Track(t) => {
                let (period, from, axis, hinge) = t.frame();
                let [clock, phase] = self.clock(period, from);
                let start = *self.paths.entry(std::ptr::from_ref(t) as usize).or_insert_with(|| {
                    let start = self.rows.len();
                    for v in t.segments().iter().flatten() {
                        self.rows.push(v.truncate().as_vec3().extend(v.w.to_radians() as f32).to_array());
                    }
                    start
                });
                (5., axis, hinge, clock, phase, [start as f32, t.segments().len() as f32, 0., 0.])
            }
        };
        let axis = Vec3::from(axis);
        let axis = if kind == 2. { axis } else { axis.normalize() };
        code.push(pivot.extend(kind).to_array());
        code.push(axis.extend(clock).to_array());
        code.push(Vec3::from(hinge).extend(phase).to_array());
        code.push(params);
    }

    pub(crate) fn add(&mut self, what: &Arc<Move>, mark: Affine3A) -> usize {
        if self.rows.is_empty() { self.rows.push([0.; 4]); } // zero means no heat or motion
        let mut code = vec![];
        for &(pivot, motion) in what.steps.iter().rev() { self.step(&mut code, pivot, motion); }
        Self::change_frame(&mut code, mark);
        for c in what.carriers.iter().rev() {
            let start: Vec3 = c.steps.iter().map(|s| s.0).sum();
            Self::change_frame(&mut code, (c.mark * Affine3A::from_translation(start)).inverse());
            for &(pivot, motion) in c.steps.iter().rev() { self.step(&mut code, pivot, motion); }
            Self::change_frame(&mut code, c.mark);
        }
        let heat = what.heat.as_ref().map_or(0., |h| self.heat(h));
        let address = self.rows.len();
        self.inspect.insert(address, (what.clone(), mark));
        self.rows.push([code.len() as f32, heat, 0., 0.]);
        self.rows.extend(code);
        address
    }
}

pub(super) struct Machines {
    data: w::Texture,
    periods: Vec<[f64; 2]>,
    phases: Vec<[f32; 4]>,
    epoch: f64,
    inspect: FastMap<usize, (Arc<Move>, Affine3A)>,
}

impl Machines {
    pub(super) fn transform(&self, address: usize, elapsed: f32) -> Option<Affine3A> {
        let (m, mark) = self.inspect.get(&address)?;
        Some(m.at(*mark, self.epoch + f64::from(elapsed)))
    }
}

impl Landscape {
    pub(crate) fn install_machines(&mut self, r: &Renderer, mut table: Table) -> bool {
        let d = r.device();
        let side = d.limits().max_texture_dimension_2d as usize;
        let width = table.rows.len().max(1).min(side).min(1024);
        let body = table.rows.len().div_ceil(width);
        let tail = table.periods.len().div_ceil(width);
        // Keep integer addresses exact. Unrepresentable scenes use the host sampler.
        if body + tail > side || (body + tail) * width > 1 << 24 { return false; }
        let data = texture(d, width as u32, (body + tail).max(1) as u32);
        table.rows.resize(body * width, [0.; 4]);
        if body > 0 { send(r, &data, 0, &table.rows); }
        let view = data.create_view(&Default::default());
        self.machines = Some(Machines {
            data, periods: table.periods, phases: vec![[0.; 4]; tail * width],
            epoch: f64::NAN, inspect: table.inspect,
        });
        if let Some(compact) = &mut self.compact {
            compact.set_machines(d, &self.camera, view);
            return true;
        }
        let full = self.full.as_deref_mut().unwrap();
        full.bindings.machines = view;
        let bind = |p: &w::RenderPipeline| full.bindings.bind(d, p, 8, &full.decal_views);
        full.sun_group = bind(&full.sun);
        full.painted_sun_group = bind(&full.painted_sun[0]);
        if let Some((p, group)) = &mut full.prepass { *group = bind(p); }
        if let Some(depth) = &mut full.fallback_depth { depth.plain_group = bind(&depth.plain); }
        let face_layout = full.lamp_shadow.get_bind_group_layout(0);
        let face = |buffer: &w::Buffer, i| face_group(d, &face_layout, &self.camera, &full.bindings.machines, buffer, i);
        for (i, group) in full.lamp_groups.iter_mut().enumerate() { *group = face(&full.lamp_faces, i); }
        for (i, group) in full.cascade_groups.iter_mut().enumerate() { *group = face(&full.cascade_faces, i); }
        self.rebind_surfaces(d);
        true
    }

    pub(crate) fn machine_time(&mut self, r: &Renderer, seconds: f64) {
        let Some(m) = &mut self.machines else { return };
        let epoch = (seconds / 60.).floor() * 60.;
        self.wheel_seconds = (seconds - epoch) as f32;
        if m.epoch == epoch { return; }
        m.epoch = epoch;
        if m.periods.is_empty() { return; }
        for (dst, &[a,b]) in m.phases.iter_mut().rev().zip(&m.periods) {
            *dst = [((epoch * b).rem_euclid(a) / a) as f32, (b / a) as f32, 0., 0.];
        }
        let first = m.data.height() - m.phases.len() as u32 / m.data.width();
        send(r, &m.data, first, &m.phases);
    }
}

pub(super) fn face_group(d: &w::Device, layout: &w::BindGroupLayout, camera: &w::Buffer,
    machines: &w::TextureView, buffer: &w::Buffer, i: usize) -> w::BindGroup {
    d.create_bind_group(&w::BindGroupDescriptor {
        label: Some("shadow face"), layout,
        entries: &[w::BindGroupEntry { binding: 0, resource: camera.as_entire_binding() }, entry(machines),
            w::BindGroupEntry { binding: 6, resource: w::BindingResource::Buffer(w::BufferBinding {
                buffer, offset: (i * FACE_STEP) as u64, size: w::BufferSize::new(64),
            }) }],
    })
}
