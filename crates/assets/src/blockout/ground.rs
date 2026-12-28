//! Uneven floors: a closed outline filled from a flat base up to a smooth
//! bicubic Catmull-Rom height field, resolved by cell column for solid and
//! collision and drawn as one continuous smooth surface.
use super::outline::{self, Pieces, SUB};
use super::*;
use glam::Vec3;

const MAX_GRID: usize = 256;
/// Minimum surface height above the base `y[0]`, in cells.
const MIN_ABOVE_BASE: f64 = 0.5;
/// Maximum surface height above `y[1]`, in cells.
const MAX_ABOVE_TOP: f64 = 2.0;
/// Maximum height difference between two side-sharing columns, in metres.
const MAX_STEP_M: f64 = 0.3;
/// Column top rounding step for solid and collision, in metres.
const QUANT_M: f64 = 0.02;

/// 1D uniform Catmull-Rom stencil indices, weights and derivatives for `n`
/// samples at `u`, clamping outside `[0, n - 1]` to the edge values.
fn cr_1d(n: usize, u: f64) -> ([usize; 4], [f64; 4], [f64; 4]) {
    if n <= 1 || u < 0. {
        return ([0; 4], [1., 0., 0., 0.], [0.; 4]);
    }
    let max = (n - 1) as f64;
    if u > max {
        return ([n - 1; 4], [1., 0., 0., 0.], [0.; 4]);
    }
    let i = (u.floor() as usize).min(n - 2);
    let t = u - i as f64;
    let t2 = t * t;
    let t3 = t2 * t;
    let idx = [i.saturating_sub(1), i, i + 1, (i + 2).min(n - 1)];
    let w = [
        0.5 * (-t + 2. * t2 - t3),
        0.5 * (2. - 5. * t2 + 3. * t3),
        0.5 * (t + 4. * t2 - 3. * t3),
        0.5 * (-t2 + t3),
    ];
    let dw = [
        0.5 * (-1. + 4. * t - 3. * t2),
        0.5 * (-10. * t + 9. * t2),
        0.5 * (1. + 8. * t - 9. * t2),
        0.5 * (-2. * t + 3. * t2),
    ];
    (idx, w, dw)
}

impl Rise {
    /// Evaluate the rise height in cells and its local `(dr/dx, dr/dz)`
    /// gradient at local cell coordinates `(x, z)`.
    pub(super) fn eval_grad(&self, x: f64, z: f64) -> (f64, f64, f64) {
        let rows = self.heights.len();
        let cols = self.heights[0].len();
        let u = (x - self.at[0]) / self.step;
        let v = (z - self.at[1]) / self.step;
        let (ix, wx, dwx) = cr_1d(cols, u);
        let (iz, wz, dwz) = cr_1d(rows, v);
        let mut h = 0.;
        let mut du = 0.;
        let mut dv = 0.;
        for r in 0..4 {
            let row = &self.heights[iz[r]];
            let mut rh = 0.;
            let mut rdu = 0.;
            for c in 0..4 {
                let val = row[ix[c]];
                rh += wx[c] * val;
                rdu += dwx[c] * val;
            }
            h += wz[r] * rh;
            du += wz[r] * rdu;
            dv += dwz[r] * rh;
        }
        (h, du / self.step, dv / self.step)
    }
}

fn world_to_local(pose: Pose, wx: f64, wz: f64) -> (f64, f64) {
    let dx = wx - pose.at[0] as f64;
    let dz = wz - pose.at[2] as f64;
    match pose.turn {
        0 => (dx, dz),
        1 => (-dz, dx),
        2 => (-dx, -dz),
        _ => (dz, -dx),
    }
}

fn local_normal_to_world(pose: Pose, gx: f64, gz: f64) -> [f32; 3] {
    let (nx, nz) = match pose.turn {
        0 => (-gx, -gz),
        1 => (-gz, gx),
        2 => (gx, gz),
        _ => (gz, -gx),
    };
    Vec3::new(nx as f32, 1., nz as f32).normalize().to_array()
}

struct GroundDef {
    rise: Rise,
    pose: Pose,
    y1_world: i32,
}

#[derive(Clone, Copy)]
pub(super) struct Column {
    /// Column centre top in metres, rounded to 2 cm (`>= layer * unit`).
    top_m: f32,
    paint: u16,
    def: usize,
}

/// All ground remainders collected while building a plan.
#[derive(Default)]
pub(super) struct Grounds {
    defs: Vec<GroundDef>,
    /// Remainders keyed by their world layer, then `[x, z]` column.
    columns: BTreeMap<i32, FastMap<[i32; 2], Column>>,
}

/// Ground remainders that survived later steps: cell at `layer` is still empty
/// and cell at `layer - 1` is still solid.
pub(super) struct Surviving<'a> {
    defs: &'a [GroundDef],
    layers: BTreeMap<i32, BTreeMap<[i32; 2], Column>>,
    by_def: FastSet<([i32; 2], usize)>,
    count: usize,
}

impl Grounds {
    pub(super) fn filter(&self, cells: &Cells) -> Surviving<'_> {
        let mut layers: BTreeMap<i32, BTreeMap<[i32; 2], Column>> = BTreeMap::new();
        let mut by_def: FastSet<([i32; 2], usize)> = FastSet::default();
        let mut count = 0usize;
        for (&layer, map) in &self.columns {
            let Some(below) = cells.get(&(layer - 1)) else {
                continue;
            };
            let at_layer = cells.get(&layer);
            let mut kept = BTreeMap::new();
            for (&xz, &col) in map {
                let empty_at = at_layer.is_none_or(|m| !m.contains_key(&xz));
                if empty_at && below.contains_key(&xz) {
                    kept.insert(xz, col);
                    by_def.insert((xz, col.def));
                    count += 1;
                }
            }
            if !kept.is_empty() {
                layers.insert(layer, kept);
            }
        }
        Surviving {
            defs: &self.defs,
            layers,
            by_def,
            count,
        }
    }
}

impl Surviving<'_> {
    pub(super) fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub(super) fn has_column(&self, layer: i32, xz: [i32; 2]) -> bool {
        self.layers.get(&layer).is_some_and(|m| m.contains_key(&xz))
    }
    pub(super) fn layer(&self, layer: i32) -> Option<&BTreeMap<[i32; 2], Column>> {
        self.layers.get(&layer)
    }
    fn has_neighbour_surface(&self, layer: i32, nb: [i32; 2], def: usize) -> bool {
        self.by_def.contains(&(nb, def)) || self.has_column(layer, nb)
    }
    fn corner(&self, def: usize, cx: i32, cz: i32, unit: f32) -> (Vec3, [f32; 3]) {
        let d = &self.defs[def];
        let (lx, lz) = world_to_local(d.pose, cx as f64, cz as f64);
        let (r, gx, gz) = d.rise.eval_grad(lx, lz);
        let y = ((d.y1_world as f64 + r) * unit as f64) as f32;
        let pos = Vec3::new(cx as f32 * unit, y, cz as f32 * unit);
        let norm = local_normal_to_world(d.pose, gx, gz);
        (pos, norm)
    }

    /// One collider box per surviving non-zero remainder, from its layer to its
    /// rounded column top.
    pub(super) fn solids(&self, unit: f32) -> Vec<Collider> {
        let mut out = vec![];
        for (&layer, map) in &self.layers {
            let y_bot = layer as f32 * unit;
            for (&[x, z], &col) in map {
                if col.top_m > y_bot {
                    out.push(Collider {
                        min: [x as f32 * unit, y_bot, z as f32 * unit],
                        max: [(x + 1) as f32 * unit, col.top_m, (z + 1) as f32 * unit],
                    });
                }
            }
        }
        out
    }

    /// Emit the smooth top surface quads and upright open-edge side faces for
    /// every surviving ground column.
    pub(super) fn emit_mesh(
        &self,
        cells: &Cells,
        pieces: &Pieces,
        unit: f32,
        colors: &[[f32; 3]],
        out: &mut Level,
    ) -> Result<(), String> {
        let push_tri = |out: &mut Level,
                        v: [Vec3; 3],
                        n: [[f32; 3]; 3],
                        uv: [[f32; 2]; 3],
                        paint: u16|
         -> Result<(), String> {
            let face = (v[1] - v[0]).cross(v[2] - v[0]);
            if face.try_normalize().is_none() {
                return Ok(());
            }
            if out.mesh.len() >= 3 * MAX_TRIANGLES {
                return Err("level face budget exceeded".into());
            }
            let [r, g, b] = colors[paint as usize];
            for k in 0..3 {
                out.mesh.push([v[k].x, v[k].y, v[k].z, r, g, b]);
                out.normals.push(n[k]);
                out.uv.push(uv[k]);
            }
            out.paint.push(paint);
            Ok(())
        };

        for (&layer, map) in &self.layers {
            let y_bot = layer as f32 * unit;
            let layer_cells = cells.get(&layer);
            let layer_pieces = pieces.get(&layer);
            for (&[x, z], &col) in map {
                let (p00, n00) = self.corner(col.def, x, z, unit);
                let (p10, n10) = self.corner(col.def, x + 1, z, unit);
                let (p11, n11) = self.corner(col.def, x + 1, z + 1, unit);
                let (p01, n01) = self.corner(col.def, x, z + 1, unit);
                let top_uv = |p: Vec3| [p.x, p.z];
                push_tri(
                    out,
                    [p00, p01, p11],
                    [n00, n01, n11],
                    [top_uv(p00), top_uv(p01), top_uv(p11)],
                    col.paint,
                )?;
                push_tri(
                    out,
                    [p00, p11, p10],
                    [n00, n11, n10],
                    [top_uv(p00), top_uv(p11), top_uv(p10)],
                    col.paint,
                )?;

                let sides = [
                    ([x + 1, z], p11, p10, [1., 0., 0.], 0usize, 1f32),
                    ([x - 1, z], p00, p01, [-1., 0., 0.], 0, -1.),
                    ([x, z + 1], p01, p11, [0., 0., 1.], 2, 1.),
                    ([x, z - 1], p10, p00, [0., 0., -1.], 2, -1.),
                ];
                for (nb, pa, pb, norm, axis, sign) in sides {
                    if self.has_neighbour_surface(layer, nb, col.def) {
                        continue;
                    }
                    let nb_whole_solid = layer_cells.is_some_and(|m| m.contains_key(&nb))
                        && layer_pieces.is_none_or(|m| !m.contains_key(&nb));
                    if nb_whole_solid {
                        continue;
                    }
                    let ta = pa.y.max(y_bot);
                    let tb = pb.y.max(y_bot);
                    if ta <= y_bot + 1e-6 && tb <= y_bot + 1e-6 {
                        continue;
                    }
                    let a0 = Vec3::new(pa.x, y_bot, pa.z);
                    let b0 = Vec3::new(pb.x, y_bot, pb.z);
                    let b1 = Vec3::new(pb.x, tb, pb.z);
                    let a1 = Vec3::new(pa.x, ta, pa.z);
                    let wall_uv = |p: Vec3| {
                        if axis == 0 {
                            [-p.z * sign, -p.y]
                        } else {
                            [p.x * sign, -p.y]
                        }
                    };
                    push_tri(
                        out,
                        [a0, b0, b1],
                        [norm; 3],
                        [wall_uv(a0), wall_uv(b0), wall_uv(b1)],
                        col.paint,
                    )?;
                    push_tri(
                        out,
                        [a0, b1, a1],
                        [norm; 3],
                        [wall_uv(a0), wall_uv(b1), wall_uv(a1)],
                        col.paint,
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl Builder<'_> {
    pub(super) fn ground(
        &mut self,
        outline: &[[f64; 2]],
        y: [i32; 2],
        paint: &str,
        rise: &Rise,
        pose: Pose,
    ) -> Result<(), String> {
        if y[0] >= y[1] {
            return Err("an outline's y needs a lower height, then a higher".into());
        }
        let slot = *self
            .slots
            .get(paint)
            .ok_or_else(|| format!("unknown paint {paint}"))?;
        if !(rise.step.is_finite() && rise.step >= 1.) {
            return Err("ground rise step must be a finite number of at least 1".into());
        }
        if !rise
            .at
            .iter()
            .all(|v| v.is_finite() && v.abs() <= LIMIT as f64)
        {
            return Err("ground rise origin is out of range".into());
        }
        let rows = rise.heights.len();
        if !(1..=MAX_GRID).contains(&rows) {
            return Err(format!("ground rise needs 1 to {MAX_GRID} rows"));
        }
        let cols = rise.heights[0].len();
        if !(1..=MAX_GRID).contains(&cols) {
            return Err(format!("ground rise needs 1 to {MAX_GRID} columns"));
        }
        for (r, row) in rise.heights.iter().enumerate() {
            if row.len() != cols {
                return Err(format!(
                    "ground rise row {r} has {} values, expected {cols}",
                    row.len()
                ));
            }
            if row.iter().any(|v| !v.is_finite()) {
                return Err(format!("ground rise row {r} has a non-finite height"));
            }
        }
        self.charge(rows * cols)?;
        self.charge(outline.len())?;
        let contour = outline::prepare(outline, pose)?;
        let y0 = pose.point([0, y[0], 0])?[1];
        let y1 = pose.point([0, y[1], 0])?[1];

        // Resolve all cell columns whose centre lies inside the posed outline.
        let s = SUB as i64;
        let cell = |v: i64| v.div_euclid(s) as i32;
        let n = contour.len();
        let edge = |i: usize| {
            let a = contour[i];
            let b = contour[(i + 1) % n];
            ([a.x as i64, a.y as i64], [b.x as i64, b.y as i64])
        };
        let (z0, z1) = (
            cell(
                contour
                    .iter()
                    .map(|p| p.y as i64)
                    .min()
                    .ok_or("the outline encloses no area")?,
            ),
            cell(
                contour
                    .iter()
                    .map(|p| p.y as i64)
                    .max()
                    .ok_or("the outline encloses no area")?,
            ),
        );
        let mut columns: Vec<[i32; 2]> = vec![];
        for z in z0..=z1 {
            let middle = z as i64 * s + s / 2;
            let mut crossings: Vec<f64> = (0..n)
                .map(edge)
                .filter(|(a, b)| (a[1] <= middle) != (b[1] <= middle))
                .map(|(a, b)| {
                    a[0] as f64
                        + (middle - a[1]) as f64 * (b[0] - a[0]) as f64 / (b[1] - a[1]) as f64
                })
                .collect();
            crossings.sort_by(f64::total_cmp);
            for pair in crossings.as_chunks::<2>().0 {
                let first = ((pair[0] - (s / 2) as f64) / s as f64).floor() as i32;
                let last = ((pair[1] - (s / 2) as f64) / s as f64).ceil() as i32;
                self.charge((last - first).max(0) as usize)?;
                for x in first..=last {
                    let centre = (x as i64 * s + s / 2) as f64;
                    if centre > pair[0] && centre < pair[1] {
                        columns.push([x, z]);
                    }
                }
            }
        }
        if columns.is_empty() {
            return Ok(());
        }

        // Evaluate column surfaces, check height bounds and quantize to 2 cm.
        let unit = self.plan.unit as f64;
        let min_surf = y0 as f64 + MIN_ABOVE_BASE;
        let max_surf = y1 as f64 + MAX_ABOVE_TOP;
        let mut col_data: Vec<([i32; 2], i32, f64)> = Vec::with_capacity(columns.len());
        let mut tops: FastMap<[i32; 2], f64> =
            FastMap::with_capacity_and_hasher(columns.len(), Default::default());
        for &[x, z] in &columns {
            let (lx, lz) = world_to_local(pose, x as f64 + 0.5, z as f64 + 0.5);
            let (r, _, _) = rise.eval_grad(lx, lz);
            let surf_cells = y1 as f64 + r;
            if surf_cells < min_surf - 1e-9 {
                return Err(format!(
                    "ground at x {x}, z {z} (cells) is below half a cell above base y {}",
                    y[0]
                ));
            }
            if surf_cells > max_surf + 1e-9 {
                return Err(format!(
                    "ground at x {x}, z {z} (cells) rises more than 2 cells above y {}",
                    y[1]
                ));
            }
            let surf_m = surf_cells * unit;
            let mut top_m = (surf_m / QUANT_M).round() * QUANT_M;
            let q = top_m / unit;
            let nearest = q.round();
            let layer = if (q - nearest).abs() < 1e-6 {
                let l = nearest as i32;
                top_m = l as f64 * unit;
                l
            } else {
                q.floor() as i32
            };
            if top_m == 0. {
                top_m = 0.;
            }
            tops.insert([x, z], top_m);
            col_data.push(([x, z], layer, top_m));
        }

        // Walkability check: side-sharing columns must not differ by more than 0.3 m.
        for &([x, z], _, top_a) in &col_data {
            for nb @ [nx, nz] in [[x + 1, z], [x, z + 1]] {
                if let Some(&top_b) = tops.get(&nb) {
                    let diff = (top_b - top_a).abs();
                    if diff > MAX_STEP_M + 1e-6 {
                        let (lx, lz) = if top_a <= top_b { (x, z) } else { (nx, nz) };
                        return Err(format!(
                            "ground at x {lx}, z {lz} (cells) rises {diff:.2} m to its neighbour, past 0.3 m"
                        ));
                    }
                }
            }
        }

        // Fill whole cells from y[0] up to the remainder layer and store remainders.
        let def = self.grounds.defs.len();
        self.grounds.defs.push(GroundDef {
            rise: rise.clone(),
            pose,
            y1_world: y1,
        });
        for ([x, z], layer, top_m) in col_data {
            if layer > y0 {
                self.charge((layer - y0) as usize)?;
                for cy in y0..layer {
                    let cell_layer = self.cells.entry(cy).or_default();
                    if cell_layer.insert([x, z], slot).is_none() {
                        self.cell_count += 1;
                        if self.cell_count > MAX_CELLS {
                            return Err("too many occupied cells".into());
                        }
                    } else if let Some(lp) = self.pieces.get_mut(&cy) {
                        lp.remove(&[x, z]);
                    }
                }
            }
            self.grounds.columns.entry(layer).or_default().insert(
                [x, z],
                Column {
                    top_m: top_m as f32,
                    paint: slot,
                    def,
                },
            );
        }
        Ok(())
    }
}
