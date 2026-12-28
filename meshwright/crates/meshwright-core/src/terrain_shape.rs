//! Slice 23c: a terrain of the author's own shape, and a faster `height_at`.
//!
//! - `mw.terrain(..., heights=...)`: a grid of heights (rows from the back edge to the front,
//!   columns from `x = -width/2` to `+width/2`, any size, read bilinearly) or a function
//!   `(x, z) -> y` called at every vertex, in place of the noise kinds. The film's valley set its
//!   heights with 20,000 tiny `flatten` circles, and its mountain peak needed `mw.cage`.
//! - `blend=` (metres) on `mw.terrain`: how far each `flatten` footprint blends into the ground
//!   (it was fixed at 0.6 m).
//! - `height_at`: the triangles of the parts asked are kept in a grid by part, and the binding
//!   keeps those grids per Part or Group object, so 300 calls on a 55,000-triangle ground no
//!   longer build its mesh 300 times.

use crate::math::Vec3;
use crate::scene::{Part, SceneNode};

/// Heights over the tile, `rows × cols`, row-major (row 0 at the back edge, `z = -depth/2`).
#[derive(Debug, Clone, PartialEq)]
pub struct HeightGrid {
    pub rows: usize,
    pub cols: usize,
    pub values: Vec<f64>,
}

impl HeightGrid {
    pub fn new(rows: usize, cols: usize, values: Vec<f64>) -> Result<Self, String> {
        if rows < 2 || cols < 2 {
            return Err(format!("heights: give at least 2 rows and 2 columns (got {rows} x {cols})"));
        }
        if values.len() != rows * cols {
            return Err(format!("heights: every row must have {cols} values"));
        }
        if let Some(v) = values.iter().find(|v| !v.is_finite()) {
            return Err(format!("heights: every height must be a finite number of metres (got {v})"));
        }
        Ok(Self { rows, cols, values })
    }

    /// The height at `(x, z)` on a tile `width × depth` centred on the origin.
    pub fn sample(&self, x: f64, z: f64, width: f64, depth: f64) -> f64 {
        let fx = ((x / width + 0.5) * (self.cols - 1) as f64).clamp(0.0, (self.cols - 1) as f64);
        let fz = ((z / depth + 0.5) * (self.rows - 1) as f64).clamp(0.0, (self.rows - 1) as f64);
        let (i, j) = ((fx.floor() as usize).min(self.cols - 2), (fz.floor() as usize).min(self.rows - 2));
        let (tx, tz) = (fx - i as f64, fz - j as f64);
        let at = |c: usize, r: usize| self.values[r * self.cols + c];
        let a = at(i, j) + (at(i + 1, j) - at(i, j)) * tx;
        let b = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * tx;
        a + (b - a) * tz
    }
}

/// The vertex grid a terrain of this size and `cell` uses: `(columns, rows)` of vertices.
pub fn vertex_grid(width: f64, depth: f64, cell: Option<f64>) -> (usize, usize) {
    let cell = cell.unwrap_or_else(|| (width.max(depth) / 64.0).clamp(0.04, 0.5));
    let nx = ((width / cell).round() as usize).clamp(2, 512);
    let nz = ((depth / cell).round() as usize).clamp(2, 512);
    (nx + 1, nz + 1)
}

// ---------------------------------------------------------------------------------------------
// height_at
// ---------------------------------------------------------------------------------------------

/// A part's triangles binned on the ground plane.
pub struct ColumnGrid {
    tris: Vec<[Vec3; 3]>,
    min: (f64, f64),
    cell: f64,
    nx: usize,
    nz: usize,
    bins: Vec<Vec<u32>>,
}

impl ColumnGrid {
    fn new(tris: Vec<[Vec3; 3]>) -> Self {
        let (mut lo, mut hi) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
        for t in &tris {
            for v in t {
                lo = (lo.0.min(v.x), lo.1.min(v.z));
                hi = (hi.0.max(v.x), hi.1.max(v.z));
            }
        }
        if tris.is_empty() {
            return Self { tris, min: (0.0, 0.0), cell: 1.0, nx: 1, nz: 1, bins: vec![Vec::new()] };
        }
        let span = (hi.0 - lo.0).max(hi.1 - lo.1).max(1e-6);
        let n = ((tris.len() as f64).sqrt() * 0.5).clamp(1.0, 512.0);
        let cell = (span / n).max(1e-4);
        let nx = (((hi.0 - lo.0) / cell).floor() as usize + 1).max(1);
        let nz = (((hi.1 - lo.1) / cell).floor() as usize + 1).max(1);
        let mut bins = vec![Vec::new(); nx * nz];
        for (ti, t) in tris.iter().enumerate() {
            let (mut a, mut b) = ((f64::INFINITY, f64::INFINITY), (f64::NEG_INFINITY, f64::NEG_INFINITY));
            for v in t {
                a = (a.0.min(v.x), a.1.min(v.z));
                b = (b.0.max(v.x), b.1.max(v.z));
            }
            let i0 = (((a.0 - lo.0) / cell).floor() as usize).min(nx - 1);
            let i1 = (((b.0 - lo.0) / cell).floor() as usize).min(nx - 1);
            let j0 = (((a.1 - lo.1) / cell).floor() as usize).min(nz - 1);
            let j1 = (((b.1 - lo.1) / cell).floor() as usize).min(nz - 1);
            for j in j0..=j1 {
                for i in i0..=i1 {
                    bins[j * nx + i].push(ti as u32);
                }
            }
        }
        Self { tris, min: lo, cell, nx, nz, bins }
    }

    /// Highest surface straight above or below `(x, z)`.
    pub fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        let fi = (x - self.min.0) / self.cell;
        let fj = (z - self.min.1) / self.cell;
        let eps = 1e-6;
        if fi < -eps || fj < -eps || fi > self.nx as f64 + eps || fj > self.nz as f64 + eps {
            return None;
        }
        let i = (fi.max(0.0).floor() as usize).min(self.nx - 1);
        let j = (fj.max(0.0).floor() as usize).min(self.nz - 1);
        let mut best: Option<f64> = None;
        for &ti in &self.bins[j * self.nx + i] {
            if let Some(y) = crate::terrain::tri_height_at(&self.tris[ti as usize], x, z) {
                best = Some(best.map_or(y, |b: f64| b.max(y)));
            }
        }
        best
    }
}

impl ColumnGrid {
    /// A part's triangles, placed, binned on the ground plane.
    pub fn of_part(p: &Part) -> Self {
        let mesh = p.build_mesh(p.name.clone().unwrap_or_default(), String::new());
        Self::new(mesh.triangles.iter().map(|t| t.v).collect())
    }
}

/// Column grids for every part under `nodes` (build once, ask many times; the Python binding
/// keeps them per Part or Group object, which cannot change).
pub fn column_grids(nodes: &[SceneNode]) -> Vec<ColumnGrid> {
    let mut parts = Vec::new();
    crate::terrain::collect_parts(nodes, &mut parts);
    parts.into_iter().map(ColumnGrid::of_part).collect()
}

/// Highest surface of any of `grids` at `(x, z)`.
pub fn grids_height_at(grids: &[ColumnGrid], x: f64, z: f64) -> Option<f64> {
    grids.iter().filter_map(|g| g.height_at(x, z)).fold(None, |b: Option<f64>, y| Some(b.map_or(y, |b| b.max(y))))
}
