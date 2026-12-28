//! Bind an ordinary world graph to a reusable Cinema mesh atlas.
use super::*;
use crate::world::{Components, Graph, Handle, Transform};
use glam::{Mat4, Vec3, Vec4};
use serde::Deserialize;
use std::ops::Range;
mod pages;
mod visibility;
pub use pages::Pages;
mod production;
pub use production::{Character, Checkpoint, Production, Runtime};
pub use visibility::{Pyramid, Resolution};
const STAGE: usize = 698;
// 32,768 current/previous joint pairs. Keep the browser allocation in sync.
const PALETTE: usize = 32768;
mod rooms;
pub use rooms::{Room, Rooms};
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mesh {
    /// LOD zero first. Each range addresses indices, not bytes.
    pub levels: Vec<Range<u32>>,
    pub center: Vec3,
    /// Include all animation, water and wind displacement. Negative disables culling.
    pub radius: f32,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Emitter {
    pub color: Vec3,
    pub spread: f32,
    pub duration: f32,
}
#[derive(Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Atlas {
    pub meshes: BTreeMap<String, Mesh>,
    pub effects: BTreeMap<String, Emitter>,
}
#[derive(Default)]
pub struct Binding {
    previous: BTreeMap<(Handle, String, String), Transform>,
    births: BTreeMap<(Handle, String), f32>,
    time: f32,
}
#[derive(Default, Serialize)]
pub struct Packet {
    pub(super) stage: Vec<[f32; 4]>,
    instances: Vec<[f32; 12]>,
    #[serde(skip)]
    paths: Vec<String>,
    skins: Vec<u32>,
    palettes: Vec<[[f32; 16]; 2]>,
    bounds: Vec<[f32; 4]>,
    hidden: Vec<bool>,
    pub(super) batches: Vec<[u32; 4]>,
}
impl Packet {
    /// Assign an independent palette to all draws on one node, after LOD sorting.
    /// Omit the previous pose on a cut, teleport or first appearance. Unassigned
    /// nodes keep the legacy frame skin. Bind once per node per packet.
    pub fn pose(&mut self, path: &str, now: &[Mat4], prior: Option<&[Mat4]>) -> Result<()> {
        self.morphed_pose(path, now, prior, &[], None)
    }
    /// Apply object-space deltas before skinning. For this opt-in path the
    /// fourth instance component of a vertex selects a 1-based delta (0 = none).
    /// Keep the selector stable across LODs. Four deltas fit in a matrix slot.
    pub fn morphed_pose(
        &mut self,
        path: &str,
        now: &[Mat4],
        prior: Option<&[Mat4]>,
        offsets: &[Vec3],
        last_offsets: Option<&[Vec3]>,
    ) -> Result<()> {
        let old = prior.unwrap_or(now);
        let last = last_offsets.unwrap_or(offsets);
        ensure!(
            last.len() == offsets.len()
                && offsets.len() <= 4092
                && offsets.iter().chain(last).all(|v| v.is_finite()),
            "invalid morph data at {path}"
        );
        let blocks = offsets.len().div_ceil(4);
        ensure!(
            (1..=gw_spatial::cinema::BONES).contains(&now.len())
                && now.len() == old.len()
                && now.iter().chain(old).all(|m| m.is_finite()),
            "invalid pose at {path}"
        );
        let base = self.palettes.len();
        ensure!(
            base + now.len() + blocks <= PALETTE,
            "joint budget exceeded"
        );
        let mut found = false;
        for (i, n) in self.paths.iter().enumerate() {
            if n == path {
                ensure!(self.skins[i] == 0, "duplicate pose at {path}");
                found = true;
            }
        }
        ensure!(found, "missing drawable at {path}");
        self.palettes.extend(
            now.iter()
                .zip(old)
                .map(|(a, b)| [a.to_cols_array(), b.to_cols_array()]),
        );
        for k in 0..blocks {
            let mut columns = [[0f32; 16]; 2];
            for (side, values) in [offsets, last].iter().enumerate() {
                for (column, v) in values[4 * k..].iter().take(4).enumerate() {
                    columns[side][4 * column..4 * column + 3].copy_from_slice(&v.to_array());
                }
            }
            self.palettes.push(columns);
        }
        for (i, n) in self.paths.iter().enumerate() {
            if n == path {
                self.skins[i] = ((blocks as u32) << 22) | ((base as u32) << 7) | now.len() as u32;
            }
        }
        Ok(())
    }
    pub fn counts(&self) -> [usize; 3] {
        [
            self.instances.len(),
            self.batches.len(),
            self.hidden.iter().filter(|&&x| x).count(),
        ]
    }
    /// Override material wind waves with the same spectrum as the buoyancy solver.
    /// Draw the undeformed plane at the ocean's mean height.
    pub fn ocean(&mut self, w: &gw_scene::water::Water) -> Result<()> {
        use gw_scene::water::Water;
        let Water::Ocean { waves, drift, .. } = w else {
            anyhow::bail!("expected ocean")
        };
        ensure!(
            w.valid() && self.stage.len() == STAGE && waves.len() <= 16,
            "invalid ocean or spectrum too large"
        );
        self.stage[665] = [drift.x, drift.y, waves.len() as f32, 1.];
        for (i, wave) in waves.iter().enumerate() {
            let k = wave.direction.normalize() * (std::f32::consts::TAU / wave.wavelength);
            self.stage[666 + i] = [k.x, k.y, wave.amplitude, wave.phase];
        }
        Ok(())
    }
    pub fn wake(&mut self, x: f32, z: f32, time: f32, amplitude: f32) -> Result<()> {
        ensure!(
            self.stage.len() == STAGE
                && self.stage[0][2] < 16.
                && [x, z, time, amplitude].iter().all(|v| v.is_finite()),
            "invalid or full wake list"
        );
        let id = self.stage[0][2] as usize;
        self.stage[129 + id] = [x, z, time, amplitude];
        self.stage[0][2] += 1.;
        Ok(())
    }
}
impl Atlas {
    pub fn validate(&self, indices: u32) -> Result<()> {
        for (name, m) in &self.meshes {
            ensure!(
                !name.is_empty()
                    && m.center.is_finite()
                    && m.radius.is_finite()
                    && !m.levels.is_empty()
                    && m.levels.iter().all(|r| !r.is_empty()
                        && r.start % 3 == 0
                        && r.end % 3 == 0
                        && r.end <= indices),
                "invalid mesh {name}"
            );
        }
        for (name, e) in &self.effects {
            ensure!(
                !name.is_empty()
                    && e.color.is_finite()
                    && e.color.min_element() >= 0.
                    && e.spread.is_finite()
                    && e.spread >= 0.
                    && e.duration.is_finite()
                    && e.duration > 0.,
                "invalid effect {name}"
            );
        }
        Ok(())
    }
}
impl Binding {
    /// Build off to the side. An unresolved component never advances motion history.
    /// Supply an occlusion pyramid only from the current camera and solid surfaces.
    pub fn sync(
        &mut self,
        graph: &Graph<Components>,
        atlas: &Atlas,
        f: &mut Frame,
        height: u32,
        depth: Option<&Pyramid>,
    ) -> Result<Packet> {
        atlas.validate(u32::MAX)?;
        ensure!(
            height > 0 && f.time.is_finite() && f.view.is_finite() && f.projection.is_finite(),
            "invalid camera"
        );
        let mut next = Self {
            time: f.time,
            ..Default::default()
        };
        let mut out = Packet {
            stage: vec![[0.; 4]; STAGE],
            ..Default::default()
        };
        let mut lamps = vec![];
        let mut bins: BTreeMap<(u32, u32), Vec<_>> = BTreeMap::new();
        let eye = f.view.inverse().w_axis.truncate();
        let vp = f.projection * f.view;
        for (h, n, c) in graph.active() {
            let path = n.path();
            let t = n.world();
            let (sin, cos) = t.yaw_deg.to_radians().sin_cos();
            let key = (h, path.to_owned());
            let start = if self.time <= f.time {
                self.births.get(&key).copied().unwrap_or(f.time)
            } else {
                f.time
            };
            next.births.insert(key, start);
            let age = f.time - start;
            if let Some(size) = c.solid
                && c.data.get("shadow") != Some(&serde_json::Value::Bool(false))
            {
                ensure!(
                    size.is_finite() && size.min_element() > 0.,
                    "invalid solid at {path}"
                );
                let k = out.stage[0][0] as usize;
                ensure!(k < 32, "world shadow volume budget exceeded at {path}");
                out.stage[1 + 2 * k] = t.position.extend(cos).to_array();
                out.stage[2 + 2 * k] = (size * t.scale * 0.5).extend(sin).to_array();
                out.stage[0][0] += 1.;
            }
            if let Some(l) = &c.light {
                lamps.push((
                    t.position,
                    l.color,
                    l.range * t.scale,
                    l.shadow,
                    0.1,
                    [0.; 4],
                ));
            }
            if let Some(l) = &c.rect_light {
                let radius = l.size.length() * t.scale * 0.25;
                let axis = t
                    .pose()
                    .vector3(l.normal)
                    .try_normalize()
                    .context("zero panel normal")?;
                lamps.push((
                    t.position,
                    l.color,
                    l.range * t.scale,
                    l.shadow,
                    radius,
                    axis.extend(if l.two_sided { -1. } else { 1. }).to_array(),
                ));
            }
            if let Some(p) = &c.effect {
                let e = atlas
                    .effects
                    .get(&p.name)
                    .with_context(|| format!("{path}: missing emitter {}", p.name))?;
                if p.repeat || age < e.duration {
                    let k = out.stage[0][1] as usize;
                    ensure!(k < 16, "world emitter budget exceeded at {path}");
                    out.stage[81 + k * 3] = t.position.extend(age / e.duration).to_array();
                    out.stage[82 + k * 3] = (t.point(p.target) - t.position)
                        .extend((p.seed % 65536) as f32)
                        .to_array();
                    out.stage[83 + k * 3] = e.color.extend(e.spread * t.scale).to_array();
                    out.stage[0][1] += 1.;
                }
            }
            let animated = if let Some(a) = &c.animation {
                ensure!(
                    !a.frames.is_empty() && a.fps > 0. && a.fps.is_finite(),
                    "invalid animation at {path}"
                );
                Some(&a.frames[(age * a.fps) as usize % a.frames.len()])
            } else {
                None
            };
            for name in c.mesh.iter().chain(animated) {
                let m = atlas
                    .meshes
                    .get(name)
                    .with_context(|| format!("{path}: missing mesh {name}"))?;
                let id = (h, path.to_string(), name.clone());
                let prior = if f.time >= self.time {
                    self.previous.get(&id).copied().unwrap_or(t)
                } else {
                    t
                };
                next.previous.insert(id, t);
                let center = t.point(m.center);
                let radius = m.radius * t.scale;
                let pixels = radius * f.projection.y_axis.y.abs() * height as f32
                    / (vp * center.extend(1.)).w.max(0.001);
                let level = if radius < 0. || pixels >= 100. {
                    0
                } else {
                    (100. / pixels.max(0.01)).log2().floor() as usize + 1
                };
                let range = &m.levels[level.min(m.levels.len() - 1)];
                let hidden = radius >= 0. && depth.is_some_and(|d| d.occluded(vp, center, radius));
                let (s, c) = prior.yaw_deg.to_radians().sin_cos();
                let row = [
                    t.position.x,
                    t.position.y,
                    t.position.z,
                    t.scale,
                    prior.position.x,
                    prior.position.y,
                    prior.position.z,
                    prior.scale,
                    cos,
                    sin,
                    c,
                    s,
                ];
                bins.entry((range.start, range.end)).or_default().push((
                    row,
                    center.extend(radius).to_array(),
                    hidden,
                    path.to_string(),
                ));
            }
        }
        let mut lights = [[0.; 8]; 16];
        lamps.sort_by(|a, b| {
            a.0.distance_squared(eye)
                .total_cmp(&b.0.distance_squared(eye))
        });
        for (i, (p, color, range, shadow, width, panel)) in lamps.into_iter().take(16).enumerate() {
            ensure!(
                range.is_finite() && range > 0. && color.is_finite() && width.is_finite(),
                "invalid light"
            );
            lights[i] = [p.x, p.y, p.z, width, color.x, color.y, color.z, 1.];
            out.stage[682 + i] = panel;
            // Outside this sphere no proxy can intersect a ray between
            // the light panel and a receiver in range. Compute this once
            // per lamp, before the fragment shader traces its shadow taps.
            let mask = lamp_blockers(&out.stage, p, range.max(width) + 0.01);
            // Two exact 16-bit numeric halves survive JSON and WGSL.
            // Reserve a zero low word for old packets without masks.
            out.stage[65 + i] = [
                range,
                shadow as u8 as f32,
                (mask & 65535) as f32 + 1.,
                (mask >> 16) as f32,
            ];
        }
        for ((first, end), list) in bins {
            out.batches.push([
                first,
                end - first,
                out.instances.len() as u32,
                list.len() as u32,
            ]);
            for (row, b, h, path) in list {
                out.paths.push(path);
                out.skins.push(0);
                out.instances.push(row);
                out.bounds.push(b);
                out.hidden.push(h);
            }
        }
        ensure!(
            out.stage
                .iter()
                .flatten()
                .chain(out.instances.iter().flatten())
                .chain(out.bounds.iter().flatten())
                .all(|x| x.is_finite()),
            "nonfinite packet"
        );
        f.lamps = lights;
        *self = next;
        Ok(out)
    }
}
pub(super) struct Gpu {
    pub(super) stage: w::Buffer,
    pub(super) palettes: w::Buffer,
    pipeline: w::ComputePipeline,
    views: w::Buffer,
    buffers: Option<Buffers>,
    offsets: Vec<u32>,
    count: u32,
    reset: Vec<[u32; 5]>,
}
struct Buffers {
    capacity: usize,
    candidates: w::Buffer,
    commands: w::Buffer,
    visible: w::Buffer,
    group: w::BindGroup,
}
fn buffer(d: &w::Device, size: u64, usage: w::BufferUsages) -> w::Buffer {
    d.create_buffer(&w::BufferDescriptor {
        label: Some("world placements"),
        size,
        usage: usage | w::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
impl Gpu {
    pub(super) fn new(d: &w::Device) -> Self {
        let module = d.create_shader_module(w::ShaderModuleDescriptor {
            label: Some("world culling"),
            source: w::ShaderSource::Wgsl(include_str!("cull.wgsl").into()),
        });
        let pipeline = d.create_compute_pipeline(&w::ComputePipelineDescriptor {
            label: Some("compact instances"),
            layout: None,
            module: &module,
            entry_point: Some("compact"),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            pipeline,
            palettes: buffer(d, (PALETTE * 128) as u64, w::BufferUsages::STORAGE),
            stage: buffer(d, (STAGE * 16) as u64, w::BufferUsages::UNIFORM),
            views: buffer(d, 208, w::BufferUsages::UNIFORM),
            buffers: None,
            offsets: vec![],
            count: 0,
            reset: vec![],
        }
    }
    pub(super) fn cull(&self, q: &w::Queue, enc: &mut w::CommandEncoder, data: &[f32]) {
        if self.count == 0 {
            return;
        }
        let b = self.buffers.as_ref().unwrap();
        let vp = Mat4::from_cols_slice(data);
        let sun = Mat4::from_cols_slice(&data[3112..]);
        let mirror = Mat4::from_cols(
            Vec4::X,
            -Vec4::Y,
            Vec4::Z,
            Vec4::new(0., 2. * data[3362], 0., 1.),
        );
        let mut views = [0.; 52];
        for (j, m) in [sun, vp * mirror, vp].iter().enumerate() {
            views[j * 16..j * 16 + 16].copy_from_slice(&m.to_cols_array());
        }
        views[48] = f32::from_bits(self.count);
        views[49] = f32::from_bits(self.offsets.len() as u32);
        q.write_buffer(&self.views, 0, bytemuck::cast_slice(&views));
        q.write_buffer(&b.commands, 0, bytemuck::cast_slice(&self.reset));
        let mut pass = enc.begin_compute_pass(&w::ComputePassDescriptor {
            label: Some("world visibility"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &b.group, &[]);
        pass.dispatch_workgroups(self.count.div_ceil(64), 1, 1);
    }
    pub(super) fn draw(&self, pass: &mut w::RenderPass<'_>, view: usize) {
        if let Some(b) = &self.buffers {
            for (i, offset) in self.offsets.iter().enumerate() {
                pass.set_vertex_buffer(
                    1,
                    b.visible
                        .slice((view as u64 * self.count as u64 + *offset as u64) * 64..),
                );
                pass.draw_indexed_indirect(
                    &b.commands,
                    ((view * self.offsets.len() + i) * 20) as u64,
                );
            }
        }
    }
}
impl Scene {
    /// One packet per submission, before encode. Empty packets retire all draws.
    pub fn place_world(&mut self, packet: &Packet) -> Result<()> {
        let g = self
            .district
            .as_mut()
            .context("use WORLD_EFFECTS when compiling this recipe")?;
        let d = &self.device;
        let n = packet.instances.len();
        ensure!(
            packet.stage.len() == STAGE
                && packet.batches.iter().all(|a| a[0] + a[1] <= self.indices),
            "invalid packet or atlas range"
        );
        let cap = n.max(1).next_power_of_two();
        ensure!(
            cap as u64 * 192 <= d.limits().max_storage_buffer_binding_size as u64,
            "world instance budget exceeded"
        );
        if n > 0 && g.buffers.as_ref().is_none_or(|b| b.capacity < n) {
            let size = cap as u64;
            let candidates = buffer(d, size * 80, w::BufferUsages::STORAGE);
            let visible = buffer(
                d,
                size * 192,
                w::BufferUsages::STORAGE | w::BufferUsages::VERTEX,
            );
            let commands = buffer(
                d,
                size * 60,
                w::BufferUsages::STORAGE | w::BufferUsages::INDIRECT,
            );
            let group = d.create_bind_group(&w::BindGroupDescriptor {
                label: None,
                layout: &g.pipeline.get_bind_group_layout(0),
                entries: &[
                    w::BindGroupEntry {
                        binding: 0,
                        resource: candidates.as_entire_binding(),
                    },
                    w::BindGroupEntry {
                        binding: 1,
                        resource: visible.as_entire_binding(),
                    },
                    w::BindGroupEntry {
                        binding: 2,
                        resource: commands.as_entire_binding(),
                    },
                    w::BindGroupEntry {
                        binding: 3,
                        resource: g.views.as_entire_binding(),
                    },
                ],
            });
            g.buffers = Some(Buffers {
                capacity: cap,
                visible,
                candidates,
                commands,
                group,
            });
        }
        let mut rows = vec![[0f32; 20]; n];
        g.offsets.clear();
        g.reset.clear();
        for (j, &[first, size, offset, count]) in packet.batches.iter().enumerate() {
            g.offsets.push(offset);
            g.reset.push([size, 0, first, 0, 0]);
            for id in offset..offset + count {
                let k = id as usize;
                rows[k][..12].copy_from_slice(&packet.instances[k]);
                rows[k][12..16].copy_from_slice(&packet.bounds[k]);
                rows[k][16] = f32::from_bits(j as u32);
                rows[k][17] = f32::from_bits(offset);
                rows[k][18] = f32::from_bits(packet.hidden[k] as u32);
                rows[k][19] = f32::from_bits(packet.skins[k]);
            }
        }
        g.reset = g.reset.repeat(3);
        g.count = n as u32;
        if !packet.palettes.is_empty() {
            self.queue
                .write_buffer(&g.palettes, 0, bytemuck::cast_slice(&packet.palettes));
        }
        self.queue
            .write_buffer(&g.stage, 0, bytemuck::cast_slice(&packet.stage));
        if n > 0 {
            self.queue.write_buffer(
                &g.buffers.as_ref().unwrap().candidates,
                0,
                bytemuck::cast_slice(&rows),
            );
        }
        Ok(())
    }
}

fn lamp_blockers(stage: &[[f32; 4]], p: Vec3, radius: f32) -> u32 {
    let mut mask = 0;
    for k in 0..stage[0][0] as usize {
        let origin = Vec4::from(stage[1 + 2 * k]);
        let half = Vec4::from(stage[2 + 2 * k]);
        let d = p - origin.truncate();
        let local = Vec3::new(
            origin.w * d.x + half.w * d.z,
            d.y,
            origin.w * d.z - half.w * d.x,
        );
        let closest = (local.abs() - half.truncate()).max(Vec3::ZERO);
        if closest.length_squared() <= radius * radius {
            mask |= 1 << k
        }
    }
    mask
}
#[test]
fn rotated_blocker_includes_tangent_and_last_bit() {
    let mut stage = vec![[0.; 4]; STAGE];
    stage[0][0] = 32.;
    for i in 0..32 {
        stage[1 + i * 2] = [10., 0., 0., 1.];
        stage[2 + i * 2] = [2., 0.2, 0.3, 0.];
    }
    stage[63] = [0., 0., 2.5, 0.];
    stage[64] = [2., 0.2, 0.3, 1.];
    assert_eq!(lamp_blockers(&stage, Vec3::ZERO, 0.5), 1 << 31);
    assert_eq!(lamp_blockers(&stage, Vec3::ZERO, 0.4), 0);
    assert_eq!(lamp_blockers(&stage, Vec3::ZERO, 12.), u32::MAX);
}
