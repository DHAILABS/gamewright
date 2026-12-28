use super::{Batch, Renderer, lighter, sections};
use glam::{Vec2, Vec3};

/// The vertex-colour program shares the ordinary distance haze, weather,
/// rooms and lamps. Zone air and panel lights are excluded at the call site.
pub(super) fn plain_light(u: &[f32]) -> bool {
    use super::{BANKS_AT, SKY_AT, SURFACE_AT};
    u[47] >= 0.                                            // no peat canopy
        && u[SURFACE_AT..SURFACE_AT + 3] == [0.; 3]        // no weathering
        && u[SURFACE_AT + 4] <= 0.                         // no water mist
        && u[SURFACE_AT + 6..SURFACE_AT + 8] == [0.; 2]    // no probes
        && u[SKY_AT + 8] == 0.                             // no puddles
        && u[BANKS_AT + 3] <= 0.                           // no fog banks
}

/// Wind in world XZ, leaf tint and a spherical displacement around an actor.
#[derive(Clone, Copy, Debug)]
pub struct Breeze {
    pub wind: Vec2,
    pub seconds: f32,
    /// Leaf-tip oscillations per gust.
    pub flutter: f32,
    pub tint: Vec3,
    pub centre: Vec3,
    pub radius: f32,
    pub push: f32,
}
impl Default for Breeze {
    fn default() -> Self {
        Self {
            wind: Vec2::ZERO,
            seconds: 0.,
            flutter: 13.,
            tint: Vec3::ONE,
            centre: Vec3::ZERO,
            radius: 0.,
            push: 0.,
        }
    }
}
impl Breeze {
    /// Radius about the placement after sway() in landscape.wgsl. All three
    /// weights are unorm, the gust is at most one, and the actor's push can
    /// add both branch and tip weights. Include the vertical drop from bend.
    pub(super) fn sway_radius(self, radius: f32) -> f32 {
        let speed = self.wind.length().min(1.);
        let force = (0.22 * speed + 1.85 * speed * speed * speed) * (0.28 + 1.32);
        let bend = radius * 0.145 * (0.48 + 0.34);
        let branch = (0.065 + 0.115 * radius).min(0.85) * (0.58 + 0.52);
        let push = if self.radius > 0. { self.push.abs() * 2. } else { 0. };
        let shift = (bend + branch + 0.065) * force + push;
        radius + shift + 0.065 * force + 0.05 * shift * shift
    }

    pub(super) fn pack(self, row: &mut [f32]) {
        row[..4].copy_from_slice(&[self.wind.x, self.wind.y, self.seconds, self.push]);
        row[4..8].copy_from_slice(&self.tint.extend(self.flutter).to_array());
        row[8..12].copy_from_slice(&self.centre.extend(self.radius).to_array());
    }
}
impl Batch {
    /// A graph layer on an existing painted or vertex-coloured asset. Root weights
    /// are optional. Keep the shared plain white surface immutable.
    pub fn layered_model(
        r: &Renderer,
        model: &gw_assets::rigid::Painted,
        slot: usize,
        wind: &[[f32;4]],
    ) -> anyhow::Result<Self> {
        Self::layered_surfaces(r, model, &vec![Some(slot); model.materials.len()], Some(slot), wind)
    }
    /// Graph slots parallel the imported materials. Select a separate fallback
    /// for plain vertex colours. Each surface receives its layer once even
    /// when several disjoint primitive runs use that surface.
    pub fn layered_surfaces(
        r: &Renderer,
        model: &gw_assets::rigid::Painted,
        slots: &[Option<usize>],
        plain: Option<usize>,
        wind: &[[f32;4]],
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(slots.len() == model.materials.len(), "missing surface assignments");
        let share = lighter::share() && [model.uv.len(), model.uv1.len(), model.normals.len(), wind.len()]
            .iter().all(|n| [0, model.mesh.len()].contains(n));
        if share {
            // Equal corners once, with their wind. The runs of vertices become runs of indices.
            let corner = lighter::corner(&model.mesh, &model.uv, &model.uv1, &model.normals);
            let (indices, first) = lighter::equal_corners(model.mesh.len(), |i| {
                let mut key = [0; 17];
                key[..13].copy_from_slice(&corner(i));
                key[13..].copy_from_slice(&wind.get(i).copied().unwrap_or_default().map(f32::to_bits));
                key
            });
            let batch = Self::bounded(r, &lighter::picked(&model.mesh, &first), Self::radius(&model.mesh))
                .sharing_corners(r, &indices);
            return batch.layered(r, model, slots, plain, [&lighter::picked(&model.uv, &first), &lighter::picked(&model.uv1, &first)],
                &lighter::picked(&model.normals, &first), &lighter::picked(wind, &first));
        }
        Self::new(r, &model.mesh).layered(r, model, slots, plain, [&model.uv, &model.uv1], &model.normals, wind)
    }
    /// The surfaces of `model` on a batch of its corners, whose streams the rest are.
    fn layered(
        mut self,
        r: &Renderer,
        model: &gw_assets::rigid::Painted,
        slots: &[Option<usize>],
        plain: Option<usize>,
        [uv, uv1]: [&[[f32; 2]]; 2],
        normals: &[[f32; 3]],
        wind: &[[f32; 4]],
    ) -> anyhow::Result<Self> {
        let mut runs = if model.textured() {
            let materials = crate::paint::load(r, &model.materials, &model.textures)?;
            for (surface, slot) in materials.iter().zip(slots) {
                if let Some(slot) = *slot {
                    surface.material_layer(r, slot)?;
                }
            }
            sections(&model.sections, &materials)?
        } else {
            vec![(0..self.count, None)]
        };
        if let Some(slot) = plain.filter(|_| runs.iter().any(|(_, s)| s.is_none())) {
            let blank = crate::paint::Surface::new(r, &Default::default());
            blank.material_layer(r, slot)?;
            for (_, surface) in &mut runs {
                if surface.is_none() {
                    *surface = Some(blank.clone());
                }
            }
        }
        let zero;
        let uv = if uv.is_empty() {
            zero = vec![[0.,0.]; self.vertices as usize];
            &zero
        } else { uv };
        self.sways = !wind.is_empty();
        let mut painted = crate::paint::Painted::weighted(
            r,self.vertices,self.count,uv,uv1,&runs,wind,
        ).map_err(anyhow::Error::msg)?;
        // Only this case owns the entire surface. An imported section can
        // have alpha, maps or other material settings in addition to its graph.
        if !model.textured() { painted.vertex_layer = plain; }
        self.painted = Some(painted);
        self.smooth(r,normals).map_err(anyhow::Error::msg)
    }
    /// Instanced Meshwright GLB. Uses the same weights in colour and shadow passes.
    pub fn vegetation(r: &Renderer, bytes: &[u8]) -> anyhow::Result<Self> {
        let (model, wind) = gw_assets::rigid::vegetation(bytes).map_err(anyhow::Error::msg)?;
        let mut batch = Self::new(r, &model.mesh);
        let materials = crate::paint::load(r, &model.materials, &model.textures)?;
        batch.sways = !wind.is_empty();
        batch.painted = Some(
            crate::paint::Painted::weighted(
                r,
                batch.vertices,
                batch.vertices,
                &model.uv,
                &model.uv1,
                &sections(&model.sections, &materials)?,
                &wind,
            )
            .map_err(anyhow::Error::msg)?,
        );
        if !model.normals.is_empty() {
            batch = batch
                .smooth(r, &model.normals)
                .map_err(anyhow::Error::msg)?;
        }
        Ok(batch)
    }
}
