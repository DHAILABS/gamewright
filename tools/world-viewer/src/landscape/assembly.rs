//! Scrubbable rigid glTF construction. One dynamic batch per independent clock.
use super::{Batch, Renderer};
use anyhow::{Result, ensure};
use glam::{Affine3A, Quat, Vec3};
use gw_assets::rigid;
use std::{collections::HashMap, ops::Range};

pub enum Order<'a> {
    Height,
    /// Complete list of unique mesh node names.
    Names(&'a [&'a str]),
}
#[derive(Clone, Copy, Debug)]
pub enum Start {
    /// Place the top of this part below model-space y=0 by this distance.
    Below(f32),
    Offset(Vec3),
    Grow,
}
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub delay: f32,
    pub duration: f32,
    pub start: Start,
    pub arc: f32,
}
impl Default for Motion {
    fn default() -> Self {
        Self {
            delay: 0.,
            duration: 0.6,
            start: Start::Grow,
            arc: 0.,
        }
    }
}
pub struct Part {
    name: String,
    vertices: Range<usize>,
    center: Vec3,
    top: f32,
    pub motion: Motion,
    /// Additional model-space transform after the construction pose.
    pub transform: Affine3A,
    /// Authored node origin in model space.
    pub pivot: Vec3,
}
impl Part {
    /// Set absolute rotation about the authored pivot. Axis in model space.
    pub fn rotate(&mut self, axis: Vec3, radians: f32) -> Result<()> {
        let axis = axis
            .try_normalize()
            .ok_or_else(|| anyhow::anyhow!("invalid rotation axis"))?;
        ensure!(radians.is_finite(), "invalid rotation angle");
        let q = Quat::from_axis_angle(axis, radians);
        self.transform = Affine3A::from_rotation_translation(q, self.pivot - q * self.pivot);
        Ok(())
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn center(&self) -> Vec3 {
        self.center
    }
}
pub struct Assembly {
    rest: rigid::Mesh,
    scratch: rigid::Mesh,
    buffer: wgpu::Buffer,
    normals: Vec<[f32; 3]>,
    posed_normals: Vec<[f32; 3]>,
    parts: Vec<Part>,
}
impl Assembly {
    /// Load the static rest pose. Sample once before drawing. Times in seconds.
    pub fn new(
        r: &Renderer,
        bytes: &[u8],
        order: Order<'_>,
        stagger: f32,
        motion: Motion,
    ) -> Result<(Self, Batch)> {
        Self::grouped(r, bytes, &[], order, stagger, motion)
    }
    /// Treat every selected node and its descendants as one part.
    pub fn grouped(
        r: &Renderer,
        bytes: &[u8],
        groups: &[&str],
        order: Order<'_>,
        stagger: f32,
        motion: Motion,
    ) -> Result<(Self, Batch)> {
        ensure!(stagger.is_finite() && stagger >= 0., "invalid stagger");
        let mut nodes = vec![];
        let model = rigid::import_groups(bytes, groups, |name, range, pivot| {
            nodes.push((name.to_owned(), range, pivot))
        })
        .map_err(anyhow::Error::msg)?;
        let mut parts = Vec::with_capacity(nodes.len());
        for (name, vertices, pivot) in nodes {
            let mut low = Vec3::splat(f32::INFINITY);
            let mut high = -low;
            for v in &model.mesh[vertices.clone()] {
                let p = Vec3::from_slice(v);
                low = low.min(p);
                high = high.max(p);
            }
            parts.push(Part {
                name,
                vertices,
                center: low * 0.5 + high * 0.5,
                top: high.y,
                motion,
                transform: Affine3A::IDENTITY,
                pivot: Vec3::from_array(pivot),
            });
        }
        match order {
            Order::Height => parts.sort_by(|a, b| a.center.y.total_cmp(&b.center.y)),
            Order::Names(names) => {
                ensure!(names.len() == parts.len(), "expected one name per part");
                let rank: HashMap<_, _> = names.iter().copied().zip(0..).collect();
                ensure!(
                    rank.len() == names.len(),
                    "duplicate name in assembly order"
                );
                let mut seen = vec![false; parts.len()];
                for p in &parts {
                    let i = *rank
                        .get(p.name())
                        .ok_or_else(|| anyhow::anyhow!("missing part in order: {}", p.name()))?;
                    ensure!(!seen[i], "ambiguous mesh node name: {}", p.name());
                    seen[i] = true;
                }
                parts.sort_by_key(|p| rank[p.name()]);
            }
        }
        for (i, p) in parts.iter_mut().enumerate() {
            p.motion.delay += i as f32 * stagger;
        }
        let mut batch = Batch::upload(
            r,
            &model.mesh,
            Batch::radius(&model.mesh),
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        )
        .with_materials(r, &model, &[])?;
        if !model.normals.is_empty() {
            use wgpu::util::DeviceExt;
            batch = batch.smooth_by(
                r,
                r.device()
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("assembly normals"),
                        contents: bytemuck::cast_slice(&model.normals),
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    }),
            );
        }
        Ok((
            Self {
                scratch: model.mesh.clone(),
                rest: model.mesh,
                posed_normals: model.normals.clone(),
                normals: model.normals,
                parts,
                buffer: batch.mesh.buffer().clone(),
            },
            batch,
        ))
    }
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
    pub fn parts_mut(&mut self) -> &mut [Part] {
        &mut self.parts
    }
    /// Rebuild from rest including transformed smooth normals.
    pub fn sample(&mut self, r: &Renderer, batch: &mut Batch, seconds: f32) -> Result<()> {
        ensure!(self.buffer == *batch.mesh.buffer(), "wrong assembly batch");
        ensure!(seconds.is_finite(), "invalid assembly time");
        self.scratch.copy_from_slice(&self.rest);
        self.posed_normals.copy_from_slice(&self.normals);
        for p in &self.parts {
            ensure!(
                p.transform.is_finite() && p.transform.matrix3.determinant() > 1e-9,
                "invalid part transform"
            );
            if !self.normals.is_empty() && p.transform != Affine3A::IDENTITY {
                let normal = p.transform.matrix3.inverse().transpose();
                for n in &mut self.posed_normals[p.vertices.clone()] {
                    *n = (normal * glam::Vec3A::from_array(*n))
                        .normalize_or_zero()
                        .to_array();
                }
            }
            let m = p.motion;
            ensure!(
                m.delay.is_finite()
                    && m.duration.is_finite()
                    && m.duration > 0.
                    && m.arc.is_finite(),
                "invalid motion for {}",
                p.name()
            );
            let (offset, grow) = match m.start {
                Start::Below(depth) => {
                    ensure!(depth.is_finite() && depth >= 0., "invalid depth");
                    (-Vec3::Y * (p.top + depth), false)
                }
                Start::Offset(v) => {
                    ensure!(v.is_finite(), "invalid offset");
                    (v, false)
                }
                Start::Grow => (Vec3::ZERO, true),
            };
            if seconds >= m.delay + m.duration && p.transform == Affine3A::IDENTITY {
                continue;
            }
            let t = ((seconds - m.delay) / m.duration).clamp(0., 1.);
            let ease = t * t * (3. - 2. * t);
            let shift = offset * (1. - ease) + Vec3::Y * (4. * m.arc * ease * (1. - ease));
            for v in &mut self.scratch[p.vertices.clone()] {
                let rest = Vec3::from_slice(v);
                let pos = if grow {
                    p.center + (rest - p.center) * ease
                } else {
                    rest
                };
                v[..3].copy_from_slice(&p.transform.transform_point3(pos + shift).to_array());
            }
        }
        let radius = Batch::radius(&self.scratch);
        ensure!(radius.is_finite(), "invalid assembly bounds");
        if let Some(buffer) = &batch.normals {
            r.queue()
                .write_buffer(buffer.buffer(), 0, bytemuck::cast_slice(&self.posed_normals));
        }
        batch.groups.take();
        batch.radius = Some(radius);
        r.queue()
            .write_buffer(&self.buffer, 0, bytemuck::cast_slice(&self.scratch));
        Ok(())
    }
}
