//! Static mesh variants revealed by height. Keep the original full mesh in
//! source order. Each partial draw uses a prefix of one shared index buffer.
use super::*;

pub struct Progressive<const N: usize> {
    vertices: Vec<[f32; 6]>,
    indices: Vec<u32>,
    counts: [u32; N],
    radius: f32,
    paint: Option<Paint>,
    normals: Vec<[f32; 3]>,
    /// The whole model's triangles, once equal corners are shared.
    whole: Option<Vec<u32>>,
}
/// Coordinates, then sections as runs of vertices and as runs of the shared indices.
struct Paint {
    uv1: Vec<[f32; 2]>,
    uv: Vec<[f32; 2]>,
    whole: Vec<(std::ops::Range<u32>, Option<u32>)>,
    parts: Vec<(std::ops::Range<u32>, Option<u32>)>,
}
impl<const N: usize> Progressive<N> {
    /// Run on an import worker. Each cutoff includes all triangles whose
    /// three vertices lie at or below that height.
    pub fn prepare(vertices: Vec<[f32; 6]>, levels: [f32; N]) -> Result<Self, &'static str> {
        if !levels.is_sorted()
            || !levels.iter().all(|x| x.is_finite())
            || !vertices.len().is_multiple_of(3)
            || vertices.is_empty()
            || vertices.len() > u32::MAX as usize
            || !vertices.iter().flatten().all(|v| v.is_finite())
        {
            return Err("expected a finite triangle list and increasing height cutoffs");
        }
        let mut lists: [Vec<u32>; N] = std::array::from_fn(|_| Vec::new());
        for (i, triangle) in vertices.as_chunks::<3>().0.iter().enumerate() {
            let top = triangle
                .iter()
                .map(|v| v[1])
                .fold(f32::NEG_INFINITY, f32::max);
            if let Some(list) = lists.get_mut(levels.partition_point(|&h| h < top)) {
                let first = (3 * i) as u32;
                list.extend([first, first + 1, first + 2]);
            }
        }
        let mut indices = Vec::with_capacity(lists.iter().map(Vec::len).sum());
        let counts = lists.map(|list| {
            indices.extend(list);
            indices.len() as u32
        });
        let radius = Batch::radius(&vertices);
        Ok(Self {
            vertices,
            indices,
            counts,
            radius,
            paint: None,
            normals: vec![],
            whole: None,
        })
    }
    /// Send each corner that several triangles have alike only once, for the whole model and
    /// its steps. Looks the same. Run on the import worker, after `smooth` and `painted`.
    pub fn sharing_corners(mut self) -> Self {
        if !lighter::share() || self.whole.is_some() { return self; }
        let (uv, uv1): (&[_], &[_]) = self.paint.as_ref().map_or((&[], &[]), |p| (&p.uv, &p.uv1));
        let corner = lighter::corner(&self.vertices, uv, uv1, &self.normals);
        let (whole, first) = lighter::equal_corners(self.vertices.len(), corner);
        self.vertices = lighter::picked(&self.vertices, &first);
        self.normals = lighter::picked(&self.normals, &first);
        if let Some(p) = &mut self.paint {
            p.uv = lighter::picked(&p.uv, &first);
            p.uv1 = lighter::picked(&p.uv1, &first);
        }
        for i in &mut self.indices { *i = whole[*i as usize]; }
        self.whole = Some(whole);
        self
    }
    /// Shade every step by the model's own normals, as `Batch::smooth` does:
    /// one per vertex, or none for a faceted model.
    pub fn smooth(mut self, normals: Vec<[f32; 3]>) -> Result<Self, &'static str> {
        if !normals.is_empty() && normals.len() != self.vertices.len() {
            return Err("expected one normal per vertex");
        }
        if !normals.iter().flatten().all(|v| v.is_finite()) {
            return Err("normal is not finite");
        }
        self.normals = normals;
        Ok(self)
    }
    /// Keep a textured model's coordinates and sections, as `rigid::import_painted`
    /// gives them for the same vertices. Run on the import worker. Within each
    /// height step the triangles are regrouped by material.
    pub fn painted(
        self,
        uv: Vec<[f32; 2]>,
        sections: &[(std::ops::Range<u32>, Option<u32>)],
    ) -> Result<Self, &'static str> {
        self.painted_uvs(uv, Vec::new(), sections)
    }
    /// Preserve the unique second unwrap when splitting tiled models by height.
    pub fn painted_uvs(
        mut self,
        uv: Vec<[f32; 2]>,
        uv1: Vec<[f32; 2]>,
        sections: &[(std::ops::Range<u32>, Option<u32>)],
    ) -> Result<Self, &'static str> {
        if !uv1.is_empty() && uv1.len() != uv.len() {
            return Err("expected a second coordinate for every vertex");
        }
        let mut material = vec![None; self.vertices.len() / 3];
        let mut next = 0;
        for (run, name) in sections {
            if run.start != next || run.end < run.start || !run.end.is_multiple_of(3) {
                return Err("expected sections of whole triangles that follow each other");
            }
            next = run.end;
            material
                .get_mut(run.start as usize / 3..run.end as usize / 3)
                .ok_or("section outside the mesh")?
                .fill(*name);
        }
        if next as usize != self.vertices.len() || uv.len() != self.vertices.len() {
            return Err("expected sections and coordinates for every vertex");
        }
        let mut parts: Vec<(std::ops::Range<u32>, Option<u32>)> = Vec::new();
        let mut start = 0;
        for end in self.counts {
            let step = &mut self.indices[start as usize..end as usize];
            let mut triangles: Vec<u32> = step.iter().step_by(3).map(|first| first / 3).collect();
            triangles.sort_by_key(|&t| material[t as usize]);
            for (i, t) in triangles.iter().enumerate() {
                step[3 * i..3 * i + 3].copy_from_slice(&[3 * t, 3 * t + 1, 3 * t + 2]);
                let at = start + 3 * i as u32;
                match parts.last_mut() {
                    Some((run, name)) if *name == material[*t as usize] && run.end == at => {
                        run.end = at + 3
                    }
                    _ => parts.push((at..at + 3, material[*t as usize])),
                }
            }
            start = end;
        }
        self.paint = Some(Paint {
            uv,
            uv1,
            whole: sections.to_vec(),
            parts,
        });
        Ok(self)
    }
    /// As `upload` after `painted`. `surfaces` are the model's materials from
    /// `paint::surfaces` or `paint::load`.
    pub fn upload_painted(
        mut self,
        r: &Renderer,
        surfaces: &[crate::paint::Surface],
    ) -> anyhow::Result<(Batch, [Batch; N])> {
        let Some(paint) = self.paint.take() else {
            return Ok(self.upload(r));
        };
        let (vertices, indices) = (self.vertices.len() as u32, self.indices.len() as u32);
        let (whole, parts) = self.upload(r);
        let stream = crate::paint::Painted::new(
            r,
            vertices,
            indices,
            &paint.uv,
            &paint.uv1,
            &sections(&paint.parts, surfaces)?,
        )
        .map_err(anyhow::Error::msg)?;
        let whole = whole
            .paint_uvs(r, &paint.uv, &paint.uv1, &sections(&paint.whole, surfaces)?)
            .map_err(anyhow::Error::msg)?;
        Ok((whole, parts.map(|part| part.painted_as(&stream))))
    }
    pub fn bytes(&self) -> usize {
        self.vertices.len() * std::mem::size_of::<[f32; 6]>()
            + (self.indices.len() + self.whole.as_ref().map_or(0, Vec::len)) * 4
    }
    pub fn upload(self, r: &Renderer) -> (Batch, [Batch; N]) {
        let whole = Batch::bounded(r, &self.vertices, self.radius);
        let whole = match &self.whole {
            Some(indices) => whole.sharing_corners(r, indices),
            None => whole,
        };
        let whole = whole
            .smooth(r, &self.normals)
            .expect("normals were checked when they were given");
        let stream = whole.normals.as_ref().map(|_| {
            crate::paint::Painted::plain(r, whole.vertices, self.indices.len() as u32)
        });
        let indices = (!self.indices.is_empty()).then(|| {
            r.device()
                .create_buffer_init(&w::util::BufferInitDescriptor {
                    label: Some("progressive triangle indices"),
                    contents: bytemuck::cast_slice(&self.indices),
                    usage: w::BufferUsages::INDEX,
                })
        });
        let parts = self.counts.map(|count| Batch {
            own_light: whole.own_light,
            mesh: whole.mesh.clone(),
            indices: indices.as_ref().map(Into::into),
            joined: false,
            count,
            source: None,
            scenery: false,
            casts_sun_shadow: true,
            instances: vec![],
            placed: 0,
            range_at: None,
            spinning: false,
            sways: whole.sways,
            groups: Default::default(),
            tints: vec![],
            dimmed: vec![],
            radius: whole.radius,
            pose: None,
            guest: false,
            demand: None,
            masks: vec![],
            coverage: vec![],
            haze_scale: vec![],
            changes: Default::default(),
            pose_sphere: None,
            hiding: Default::default(),
            cells: None,
            vertices: whole.vertices,
            painted: stream.clone(),
            normals: whole.normals.clone(),
            stand_ins: vec![],
            still: None,
            kept: None,
        });
        (whole, parts)
    }
}
#[test]
fn partial_draws_share_indices_and_keep_complete_triangles() {
    let vertices = [2., 0., 1., 3.]
        .into_iter()
        .flat_map(|y| {
            [
                [0., y, 0., 1., 1., 1.],
                [1., 0., 0., 1., 1., 1.],
                [0., 0., 1., 1., 1., 1.],
            ]
        })
        .collect();
    let parts = Progressive::prepare(vertices, [-1., 0., 1.5, 2.]).unwrap();
    assert_eq!(parts.counts, [0, 3, 6, 9]);
    assert_eq!(parts.indices, [3, 4, 5, 6, 7, 8, 0, 1, 2]);
    assert_eq!(parts.bytes(), 12 * 24 + 9 * 4);
    assert!(Progressive::prepare(parts.vertices, [1., 0.]).is_err());
}
