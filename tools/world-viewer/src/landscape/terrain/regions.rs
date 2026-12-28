use super::Patch;
use crate::{landscape::tiles::Tiles, scene::Bounds};
use crate::{landscape::Landscape, renderer::Renderer};
use glam::{DVec2, Vec2};
use gw_assets::{
    queue::{Queue, UploadBudget},
    region::{Cell, Chunk, Region},
    streaming::Stream,
};
use std::collections::{BTreeMap, BTreeSet};

/// Signed ground sample for authored terrain. Codes <= -2 encode water depth
/// as -2-depth. Negative dry codes keep untiled floors and deck colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RichSample {
    pub height: f32,
    pub layer: f32,
    pub tint: [f32; 3],
    pub uv: [f32; 2],
}
type Pin = Box<dyn Fn(Cell) -> bool + Send + Sync>;

/// Stream square regions and commit complete views at frame boundaries.
/// Terrain samples always use global metres. Draw cameras and models relative
/// to the published origin, even while a replacement region is pending.
pub struct TerrainStream {
    region: Region,
    stream: Stream<Chunk, Patch>,
    published: BTreeSet<Chunk>,
    // A protected shoreline can change ring topology as the camera moves.
    // Only reuse the index buffer when the sorted row-major details match.
    pin: Option<Pin>,
    topology: Option<(wgpu::Buffer, Vec<std::ops::Range<u32>>)>,
    origin: DVec2,
    metres: f32,
    uploads: u64,
    bands: Option<[f32; 4]>,
}
impl TerrainStream {
    pub fn new(
        metres: f32,
        rings: Vec<u32>,
        budget: usize,
        workers: usize,
        sample: impl Fn(DVec2) -> (f32, u8) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::create(metres, rings, budget, workers, None, move |key, origin| {
            Patch::grid([0, 0], metres, key.detail, |p| {
                sample(origin + p.as_dvec2())
            })
        })
    }

    /// Stream floating point layers, authored UVs and tint without reusing any
    /// of them for height morphing. The callback sees (world X, world Z) in
    /// metres, i.e. (east, -north). Use the game's floor/deck sampler directly.
    /// Mark cells touching water, decks, cliffs or other hard edges with pin.
    /// The cell and its immediate neighbours stay at 64 subdivisions. Outside
    /// the protected area the normal rings apply with stitched LOD boundaries.
    pub fn rich(
        metres: f32,
        rings: Vec<u32>,
        budget: usize,
        workers: usize,
        sample: impl Fn(DVec2) -> RichSample + Send + Sync + 'static,
        pin: impl Fn(Cell) -> bool + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::create(
            metres,
            rings,
            budget,
            workers,
            Some(Box::new(pin)),
            move |key, _| sample_rich(metres, key, &sample),
        )
    }
    fn create(
        metres: f32,
        rings: Vec<u32>,
        budget: usize,
        workers: usize,
        pin: Option<Pin>,
        build: impl Fn(Chunk, DVec2) -> Result<Patch, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        if !(0.1..=8192.).contains(&metres) || rings.len() > 7 {
            return Err("invalid terrain configuration".into());
        }
        let mut bands = [f32::MAX; 4];
        let smooth = pin.is_none() && rings.len() > 1 && rings.len() <= 4 && rings[0] > 0;
        if smooth {
            bands[3] = metres;
            for i in 0..rings.len() - 1 {
                bands[i] = rings[i] as f32;
            }
        }
        let region = Region::new(metres.into(), rings, 0.1)?;
        let grid = region.clone();
        let queue = Queue::new(workers, move |key: Chunk| {
            crate::calm::thread();
            let origin = grid.origin(key.cell);
            let mut patch = build(key, origin)?;
            if smooth {
                encode_heights(&mut patch, key.detail);
            }
            let bytes = patch.vertices.capacity() * std::mem::size_of::<[f32; 9]>();
            Ok((bytes, patch))
        })
        .budget(workers.saturating_mul(2), vec![]);
        Ok(Self {
            region,
            pin,
            stream: Stream::new(queue, budget),
            published: BTreeSet::new(),
            topology: None,
            origin: DVec2::ZERO,
            metres,
            uploads: 0,
            bands: smooth.then_some(bands),
        })
    }
    pub fn origin(&self) -> DVec2 {
        self.origin
    }
    pub fn uploads(&self) -> u64 {
        self.uploads
    }
    pub fn bytes(&self) -> usize {
        self.stream.bytes()
    }
    pub fn local(&self, global: DVec2) -> Vec2 {
        (global - self.origin).as_vec2()
    }
    /// Returns true when the requested view is visible. A poll with identical
    /// demand consumes no GPU upload. Keep the old camera origin until commit.
    pub fn poll(
        &mut self,
        r: &Renderer,
        land: &mut Landscape,
        eye: DVec2,
        budget: &mut UploadBudget,
    ) -> Result<bool, String> {
        self.poll_with_lookahead(r, land, eye, None, budget)
    }

    /// Once the current view is published, use the budget to warm one future
    /// view on the CPU. Readiness and errors refer only to the current view.
    pub fn poll_with_lookahead(
        &mut self,
        r: &Renderer,
        land: &mut Landscape,
        eye: DVec2,
        upcoming: Option<DVec2>,
        budget: &mut UploadBudget,
    ) -> Result<bool, String> {
        let wanted = protect(self.region.wanted(eye)?, self.pin.as_deref());
        if wanted == self.published {
            if let Some(next) = upcoming.and_then(|p| self.region.clone().wanted(p).ok()) {
                let next = protect(next, self.pin.as_deref());
                self.stream.prefetch(&next, budget);
                return Ok(true);
            }
        }
        let update = self.stream.poll(&wanted, budget);
        if let Some((k, e)) = update.failed {
            return Err(format!("terrain {k:?}: {e}"));
        }
        if let Some(key) = self.stream.failures().first() {
            return Err(format!("terrain unavailable {key:?}"));
        }
        if !update.ready {
            return Ok(false);
        }
        if wanted != self.published {
            let center = self.region.cell(eye)?;
            let origin = self.region.origin(center);
            if self.pin.is_some()
                && !self
                    .published
                    .iter()
                    .map(|k| k.detail)
                    .eq(wanted.iter().map(|k| k.detail))
            {
                self.topology = None;
            }
            let (mesh, tiles) = combine(
                self.stream
                    .visible()
                    .map(|(k, p)| (k.cell, (k.detail, p)))
                    .collect(),
                center,
                self.metres,
                self.topology.as_ref().map(|(_, ranges)| ranges.as_slice()),
                self.pin.is_some(),
            );
            let (indices, _) = self.topology.get_or_insert_with(|| {
                use wgpu::util::DeviceExt;
                let buffer = r
                    .device()
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("Terrain ring indices"),
                        contents: bytemuck::cast_slice(&mesh.indices),
                        usage: wgpu::BufferUsages::INDEX,
                    });
                let ranges = tiles.0.iter().map(|(_, range)| range.clone()).collect();
                (buffer, ranges)
            });
            land.replace_streamed(r, &mesh.vertices, indices.clone(), self.bands, tiles);
            self.origin = origin;
            self.published = wanted;
            self.uploads += 1;
        }
        Ok(true)
    }
}

// A streamed patch always has white tint. Reuse its three colour channels
// for the levels above base resolution. Every coordinate interpolates the
// same diagonal as Patch::build, even when the source is already coarse.
fn encode_heights(patch: &mut Patch, detail: u8) {
    let n = 64usize >> detail;
    for z in 0..=n {
        for x in 0..=n {
            let index = z * (n + 1) + x;
            for level in 1..=3u8 {
                let step = 1usize << level.saturating_sub(detail);
                let x0 = (x / step * step).min(n - step);
                let z0 = (z / step * step).min(n - step);
                let a = (x - x0) as f32 / step as f32;
                let b = (z - z0) as f32 / step as f32;
                let h = |dx: usize, dz: usize| {
                    patch.vertices[(z0 + dz * step) * (n + 1) + x0 + dx * step][1]
                };
                let y = if a + b <= 1. {
                    h(0usize, 0usize) * (1. - a - b) + h(1, 0) * a + h(0, 1) * b
                } else {
                    h(1, 1) * (a + b - 1.) + h(1, 0) * (1. - b) + h(0, 1) * (1. - a)
                };
                patch.vertices[index][2 + level as usize] = y;
            }
        }
    }
}

#[test]
fn coarse_levels_agree_at_all_shared_samples() {
    let sample = |v: Vec2| ((v.x * 2.7).cos() * v.y.sin(), 0);
    let mut fine = Patch::build([0, 0], 32., 0, 1, sample, |_| false).unwrap();
    encode_heights(&mut fine, 0);
    for d in 1..=3 {
        let mut other = Patch::build([0, 0], 32., d, 1, sample, |_| false).unwrap();
        encode_heights(&mut other, d);
        let n = 64usize >> d;
        for z in 0..=n {
            for x in 0..=n {
                let a = fine.vertices[(z * 65 + x) << d];
                let b = other.vertices[z * (n + 1) + x];
                assert_eq!(&a[3..6], &b[3..6]);
            }
        }
    }
    assert_eq!(
        fine.vertices[66][3],
        (fine.vertices[2][1] + fine.vertices[130][1]) * 0.5
    );
}

/// The finer side collapses alternate boundary vertices onto coarse endpoints.
/// Both sides then rasterize the very same edge. No skirts inside the grid.
fn combine(
    patches: BTreeMap<Cell, (u8, &Patch)>,
    center: Cell,
    metres: f32,
    ranges: Option<&[std::ops::Range<u32>]>,
    authored_uv: bool,
) -> (Patch, Tiles) {
    let mut tiles = Vec::with_capacity(patches.len());
    let mut all = Patch::default();
    let samples = patches
        .values()
        .map(|(d, _)| (1 + (64usize >> d)).pow(2))
        .sum();
    all.vertices.reserve_exact(samples);
    if ranges.is_none() {
        all.indices.reserve_exact(6 * samples);
    }
    let phase = |cell: i64| (cell as f64 * metres as f64).rem_euclid(2.) as f32;
    let (phase_x, phase_z) = (phase(center.x), phase(center.z));
    for (&cell, &(detail, patch)) in &patches {
        let n = 64u32 >> detail;
        let stride = n + 1;
        let offset = all.vertices.len() as u32;
        let start = all.indices.len() as u32;
        let mut bounds = Bounds::empty();
        let ox = cell.x - center.x;
        let oz = cell.z - center.z;
        for (i, v) in patch.vertices[..(stride * stride) as usize]
            .iter()
            .enumerate()
        {
            let mut vertex = *v;
            let x = (i as u32 % stride) as f32 / n as f32;
            let z = (i as u32 / stride) as f32 / n as f32;
            vertex[0] = (ox as f32 + x) * metres;
            vertex[2] = (oz as f32 + z) * metres;
            // Preserve the two-metre UV repeat across origin changes.
            if !authored_uv {
                vertex[7] = vertex[0] + phase_x;
                vertex[8] = vertex[2] + phase_z;
            }
            // Coarser heights are convex combinations of vertices in this cell.
            bounds.include(glam::Vec3::from_slice(&vertex));
            all.vertices.push(vertex);
        }
        if let Some(ranges) = ranges {
            tiles.push((bounds, ranges[tiles.len()].clone()));
            continue;
        }
        let coarse = |dx, dz| {
            patches
                .get(&Cell {
                    x: cell.x + dx,
                    z: cell.z + dz,
                })
                .is_some_and(|(d, _)| *d > detail)
        };
        let sides = [coarse(-1, 0), coarse(1, 0), coarse(0, -1), coarse(0, 1)];
        let remap = |i: u32| {
            let (x, z) = (i % stride, i / stride);
            if z % 2 == 1 && ((x == 0 && sides[0]) || (x == n && sides[1])) {
                offset + i - stride
            } else if x % 2 == 1 && ((z == 0 && sides[2]) || (z == n && sides[3])) {
                offset + i - 1
            } else {
                offset + i
            }
        };
        for tri in Patch::triangles(n) {
            let [a, b, c] = tri.map(remap);
            if a != b && b != c && a != c {
                all.indices.extend([a, b, c]);
            }
        }
        tiles.push((bounds, start..all.indices.len() as u32));
    }
    (all, Tiles(tiles))
}

#[test]
fn mixed_grid_has_no_unpaired_interior_edges() {
    use std::collections::BTreeMap;
    let ground = |p: Vec2| (p.y.cos() * 0.25, 0);
    let fine = Patch::build([0, 0], 16., 0, 0, ground, |_| false).unwrap();
    let coarse = Patch::build([0, 0], 16., 1, 0, ground, |_| false).unwrap();
    let mut pieces = BTreeMap::new();
    for x in -1..=1 {
        for z in -1..=1 {
            pieces.insert(
                Cell { x, z },
                if x == 0 && z == 0 {
                    (0, &fine)
                } else {
                    (1, &coarse)
                },
            );
        }
    }
    let (mesh, tiles) = combine(pieces.clone(), Cell { x: 0, z: 0 }, 16., None, false);
    let ranges: Vec<_> = tiles.0.iter().map(|(_, r)| r.clone()).collect();
    let (cached, reused) = combine(pieces, Cell { x: 0, z: 0 }, 16., Some(&ranges), false);
    assert!(cached.indices.is_empty());
    assert_eq!(cached.vertices, mesh.vertices);
    assert!(reused.0.iter().map(|(_, r)| r).eq(&ranges));
    assert_eq!(tiles.0.len(), 9);
    assert_eq!(
        tiles.0.iter().map(|(_, r)| r.len()).sum::<usize>(),
        mesh.indices.len()
    );
    let mut edges = BTreeMap::new();
    let mut area = 0;
    for tri in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = tri.map(|i| {
            let v = mesh.vertices[i as usize];
            ((v[0] * 4.) as i32, (v[2] * 4.) as i32)
        });
        let signed = (c.0 - a.0) * (b.1 - a.1) - (c.1 - a.1) * (b.0 - a.0);
        assert!(signed >= 0);
        area += signed;
        for (p, q) in [(a, b), (b, c), (c, a)] {
            *edges.entry((p.min(q), p.max(q))).or_insert(0) += 1;
        }
    }
    assert_eq!(area, 2 * 192 * 192);
    for ((a, b), n) in edges {
        let boundary =
            (a.0 == b.0 && [-64, 128].contains(&a.0)) || (a.1 == b.1 && [-64, 128].contains(&a.1));
        assert_eq!(n, if boundary { 1 } else { 2 }, "{a:?} {b:?}");
    }
}

fn sample_rich(
    metres: f32,
    key: Chunk,
    sample: &impl Fn(DVec2) -> RichSample,
) -> Result<Patch, String> {
    let mut patch = Patch::default();
    let n = 64i64 >> key.detail;
    patch.vertices.reserve_exact(((n + 1) * (n + 1)) as usize);
    // Form global integer sample coordinates before scaling. Both owners of
    // a seam sample exactly the same point, even west of the world origin.
    let step = f64::from(metres) / n as f64;
    for z in 0..=n {
        for x in 0..=n {
            let p = DVec2::new((key.cell.x * n + x) as f64, (key.cell.z * n + z) as f64) * step;
            let RichSample {
                height,
                layer,
                tint: [r, g, b],
                uv: [u, v],
            } = sample(p);
            let vertex = [
                (x as f64 * step) as f32,
                height,
                (z as f64 * step) as f32,
                r,
                g,
                b,
                layer,
                u,
                v,
            ];
            if layer > 5. || !vertex.iter().all(|v| v.is_finite()) {
                return Err(format!("invalid authored terrain at {p:?}"));
            }
            patch.vertices.push(vertex);
        }
    }
    Ok(patch)
}

fn protect(
    wanted: BTreeSet<Chunk>,
    pin: Option<&(dyn Fn(Cell) -> bool + Send + Sync)>,
) -> BTreeSet<Chunk> {
    let Some(pin) = pin else { return wanted };
    let mut grid: BTreeMap<Cell, u8> = wanted.iter().map(|k| (k.cell, k.detail)).collect();
    let mut work = std::collections::VecDeque::new();
    for c in wanted.iter().map(|k| k.cell).filter(|&c| pin(c)) {
        for x in c.x - 1..=c.x + 1 {
            for z in c.z - 1..=c.z + 1 {
                let cell = Cell { x, z };
                if let Some(d) = grid.get_mut(&cell) {
                    if *d > 0 {
                        *d = 0;
                        work.push_back(cell);
                    }
                }
            }
        }
    }
    // Stitch remapping assumes at most a 2:1 step between adjacent grids.
    while let Some(c) = work.pop_front() {
        let max = grid[&c] + 1;
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let cell = Cell {
                x: c.x + dx,
                z: c.z + dz,
            };
            if let Some(d) = grid.get_mut(&cell) {
                if *d > max {
                    *d = max;
                    work.push_back(cell);
                }
            }
        }
    }
    grid.into_iter()
        .map(|(cell, detail)| Chunk { cell, detail })
        .collect()
}

#[cfg(test)]
mod authored {
    use super::*;
    fn shore(p: DVec2) -> RichSample {
        let north = -p.y;
        let deck = (-5.0..=-3.0).contains(&p.x) && north < 6.;
        let height = if deck {
            2.5
        } else if p.x < -12. {
            8.
        } else {
            (north * 0.03125).max(0.) as f32
        };
        let layer = if deck {
            -1.
        } else if north < 0. {
            -2. + north as f32 * 0.5
        } else {
            2.375
        };
        RichSample {
            height,
            layer,
            tint: [0.35, 0.6, 1.25],
            uv: [(p.x * 0.3) as f32, (north * 0.42) as f32],
        }
    }
    #[test]
    fn deck_shore_and_slope_keep_authored_channels_across_negative_boundaries() {
        let center = Cell { x: -1, z: -1 };
        let mut patches = BTreeMap::new();
        for x in -2..=0 {
            for z in -1..=0 {
                let cell = Cell { x, z };
                let detail = if x == 0 { 1 } else { 0 };
                patches.insert(
                    cell,
                    (
                        detail,
                        sample_rich(8., Chunk { cell, detail }, &shore).unwrap(),
                    ),
                );
            }
        }
        let (mesh, _) = combine(
            patches.iter().map(|(&c, (d, p))| (c, (*d, p))).collect(),
            center,
            8.,
            None,
            true,
        );
        let mut found = [false; 4];
        let mut edges = BTreeMap::new();
        let mut shared = 0;
        for v in mesh.vertices {
            let p = DVec2::new(v[0] as f64 - 8., v[2] as f64 - 8.);
            let want = shore(p);
            assert_eq!(v[1], want.height);
            assert_eq!(v[6], want.layer);
            assert_eq!(v[3..6], want.tint);
            assert_eq!(v[7..9], want.uv);
            for (f, b) in found
                .iter_mut()
                .zip([v[1] == 2.5, v[1] == 8., v[6] < -2., v[6] == 2.375])
            {
                *f |= b;
            }
            if let Some(prev) = edges.insert((v[0].to_bits(), v[2].to_bits()), v) {
                assert_eq!(prev, v);
                shared += 1;
            }
        }
        assert!(shared > 200 && found.into_iter().all(|x| x));
        assert_eq!(mesh.indices[..6], [0, 65, 1, 1, 65, 66]);
        let key = Chunk {
            cell: center,
            detail: 0,
        };
        assert!(sample_rich(8., key, &|p| RichSample {
            uv: [f32::NAN, 0.],
            ..shore(p)
        })
        .is_err());
    }
    #[test]
    fn pinned_detail_has_halo_and_stitchable_neighbours() {
        let mut grid = Region::new(8., vec![0, 1, 2, 3, 5], 0.1).unwrap();
        let cells = protect(
            grid.wanted(DVec2::ZERO).unwrap(),
            Some(&|c| c.x == -4 && c.z == 2),
        );
        let levels: BTreeMap<_, _> = cells.iter().map(|k| (k.cell, k.detail)).collect();
        assert_eq!(levels.len(), 121);
        for (&c, &d) in &levels {
            if (c.x + 4).abs() <= 1 && (c.z - 2).abs() <= 1 {
                assert_eq!(d, 0);
            }
            for n in [Cell { x: c.x + 1, ..c }, Cell { z: c.z + 1, ..c }] {
                if let Some(other) = levels.get(&n) {
                    assert!(d.abs_diff(*other) <= 1);
                }
            }
        }
    }
    #[test]
    fn authored_stream_rebuilds_indices_after_crossing_shore_and_back() {
        let r = Renderer::headless_compact().unwrap();
        let mut land =
            Landscape::try_configured(&r, &[], &[], &[[&[]; 3]; 6], false, false).unwrap();
        let mut s = TerrainStream::rich(8., vec![0, 1], 8 << 20, 2, shore, |c| c.x == -1).unwrap();
        for (i, x) in [-4., 36., -4.].into_iter().enumerate() {
            let eye = DVec2::new(x, -4.);
            let start = std::time::Instant::now();
            while !s
                .poll_with_lookahead(
                    &r,
                    &mut land,
                    eye,
                    Some(-eye),
                    &mut UploadBudget::new(1 << 20),
                )
                .unwrap()
            {
                assert!(start.elapsed().as_secs() < 8);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            assert_eq!(s.local(eye), Vec2::splat(4.));
            assert_eq!(s.uploads(), i as u64 + 1);
            assert!(land.terrain_bands.is_none());
            assert_eq!(land.count == 9 * 64 * 64 * 6, i != 1);
            let mut budget = UploadBudget::new(0);
            assert!(s.poll(&r, &mut land, eye, &mut budget).unwrap());
            assert_eq!(s.uploads(), i as u64 + 1);
        }
    }
}
