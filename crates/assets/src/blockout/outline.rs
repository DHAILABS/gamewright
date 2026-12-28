//! Walls that follow any closed outline. A cell an outline fills only in part
//! keeps the exact part as a flat region, and a level holding any is drawn
//! from the outline of each layer of cells rather than from cell faces.
use super::*;
use glam::{DVec2, Vec3};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::i_float::int::point::IntPoint;
use i_overlay::i_shape::int::shape::{IntContour, IntShape, IntShapes};
use i_triangle::int::triangulatable::IntTriangulatable;

/// Steps per cell for outline points: 2 mm at half-metre cells.
pub(super) const SUB: i32 = 256;
const MOST_POINTS: usize = 4096;
/// Walls meeting at less than this many degrees share their normal.
pub(super) const SMOOTH: f64 = 35.;
/// Collision boxes per cell side where an outline crosses a cell.
const QUARTERS: i32 = 4;
/// Side of a coarse block, in cells, used to clip an outline before per-cell
/// clipping.
const BLOCK: i32 = 8;

/// Flat regions in steps of 1/SUB cell: X as the points' x, Z as their y.
pub(super) type Region = IntShapes<i32>;
/// Disjoint painted regions covering one partial cell.
type Parts = Vec<(u16, Region)>;
/// The cells outlines fill in part, per Y layer, by paint, as disjoint regions.
pub(super) type Pieces = BTreeMap<i32, FastMap<[i32; 2], Parts>>;
/// Every outline's edges, under each cell they pass through.
pub(super) type Lines = FastMap<[i32; 2], Vec<Span>>;
/// How far, in steps, a wall may stray from the outline edge it follows:
/// where an edge crosses a cell's side, the crossing rounds to a step.
pub(super) const STRAY: f64 = 3.;
pub(super) type Xz = [i64; 2];

/// A line through lattice points: its smallest step, pointing +X or else +Z,
/// and where it crosses.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct Line {
    d: Xz,
    c: i64,
}
impl Line {
    /// The line through two distinct points, and whether a to b runs along it.
    fn through(a: Xz, b: Xz) -> (Self, bool) {
        let mut d = [b[0] - a[0], b[1] - a[1]];
        let g = gcd(d[0].abs(), d[1].abs()).max(1);
        d = [d[0] / g, d[1] / g];
        let along = d[0] > 0 || (d[0] == 0 && d[1] > 0);
        if !along {
            d = [-d[0], -d[1]];
        }
        let c = d[0] * a[1] - d[1] * a[0];
        (Self { d, c }, along)
    }
    /// How far along the line a point of it is, in units of its step squared.
    fn at(&self, p: Xz) -> i64 {
        self.d[0] * p[0] + self.d[1] * p[1]
    }
    fn step(&self) -> i64 {
        self.d[0] * self.d[0] + self.d[1] * self.d[1]
    }
}
fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// One edge of an outline: where it starts, which way it runs, how long it is
/// and how far round the outline it starts, in steps.
#[derive(Clone, Copy, Debug)]
pub(super) struct Span {
    from: DVec2,
    dir: DVec2,
    length: f64,
    round: f64,
}
impl Span {
    /// How far along the edge a point near it lies, if it does.
    fn along(&self, p: DVec2) -> Option<f64> {
        let d = p - self.from;
        let t = d.dot(self.dir);
        let off = d.perp_dot(self.dir).abs();
        (off <= STRAY && (-STRAY..=self.length + STRAY).contains(&t)).then_some(t)
    }
}

fn point(p: Xz) -> IntPoint<i32> {
    IntPoint::new(p[0] as i32, p[1] as i32)
}
fn xz(p: &IntPoint<i32>) -> Xz {
    [p.x as i64, p.y as i64]
}
fn rect_pts(x0: i32, z0: i32, x1: i32, z1: i32) -> [IntPoint<i32>; 4] {
    let [x0, z0, x1, z1] = [x0 * SUB, z0 * SUB, x1 * SUB, z1 * SUB];
    [
        IntPoint::new(x0, z0),
        IntPoint::new(x1, z0),
        IntPoint::new(x1, z1),
        IntPoint::new(x0, z1),
    ]
}
fn clip_rect_contour(r: &[IntPoint<i32>; 4], c: &[IntPoint<i32>]) -> Region {
    let mut o = Overlay::new(c.len() + 4);
    o.add_contour(r, ShapeType::Subject);
    o.add_contour(c, ShapeType::Clip);
    o.overlay(OverlayRule::Intersect, FillRule::NonZero)
}
fn clip_rect_region(r: &[IntPoint<i32>; 4], b: &[IntShape<i32>], rule: OverlayRule) -> Region {
    let cap = b.iter().flatten().map(Vec::len).sum::<usize>() + 4;
    let mut o = Overlay::new(cap.max(16));
    o.add_contour(r, ShapeType::Subject);
    o.add_source(b, ShapeType::Clip);
    o.overlay(rule, FillRule::NonZero)
}
pub(super) fn boolean(a: &[IntShape<i32>], b: &[IntShape<i32>], rule: OverlayRule) -> Region {
    let cap = a.iter().flatten().map(Vec::len).sum::<usize>()
        + b.iter().flatten().map(Vec::len).sum::<usize>();
    let mut o = Overlay::new(cap.max(16));
    o.add_source(a, ShapeType::Subject);
    o.add_source(b, ShapeType::Clip);
    o.overlay(rule, FillRule::NonZero)
}
pub(super) fn xor_contours(a: &[IntPoint<i32>], b: &[IntPoint<i32>]) -> Region {
    let mut o = Overlay::new((a.len() + b.len()).max(16));
    o.add_contour(a, ShapeType::Subject);
    o.add_contour(b, ShapeType::Clip);
    o.overlay(OverlayRule::Xor, FillRule::NonZero)
}
pub(super) fn union(shapes: &[IntShape<i32>]) -> Region {
    let mut o = Overlay::new(shapes.len() * 4);
    o.add_source(shapes, ShapeType::Subject);
    o.overlay(OverlayRule::Subject, FillRule::NonZero)
}
/// Twice the signed area: outer contours count up, holes down.
fn area2(r: &Region) -> i128 {
    r.iter().flatten().map(contour_area2).sum()
}
fn contour_area2(c: &IntContour<i32>) -> i128 {
    let Some(o) = c.first() else { return 0 };
    let (ox, oz) = (o.x as i128, o.y as i128);
    (1..c.len().saturating_sub(1))
        .map(|i| {
            let (a, b) = (c[i], c[i + 1]);
            (a.x as i128 - ox) * (b.y as i128 - oz) - (b.x as i128 - ox) * (a.y as i128 - oz)
        })
        .sum()
}
/// Bitmask of the `QUARTERS × QUARTERS` quarter-cell middles inside `r`.
fn quarter_mask(r: &Region, x: i32, z: i32) -> u16 {
    let q = SUB as i64 / QUARTERS as i64;
    let x0 = x as i64 * SUB as i64 + q / 2;
    let z0 = z as i64 * SUB as i64 + q / 2;
    let xs = [x0, x0 + q, x0 + 2 * q, x0 + 3 * q];
    let zs = [z0, z0 + q, z0 + 2 * q, z0 + 3 * q];
    let mut mask = 0u16;
    for c in r.iter().flatten() {
        let n = c.len();
        for k in 0..n {
            let (a, b) = (xz(&c[k]), xz(&c[(k + 1) % n]));
            let (lo_z, hi_z) = (a[1].min(b[1]), a[1].max(b[1]));
            if hi_z <= zs[0] || lo_z > zs[3] {
                continue;
            }
            let dz = (b[1] - a[1]) as i128;
            let dx = (b[0] - a[0]) as i128;
            for (j, &pz) in zs.iter().enumerate() {
                if (a[1] > pz) != (b[1] > pz) {
                    let rhs = (pz - a[1]) as i128 * dx;
                    for (i, &px) in xs.iter().enumerate() {
                        let lhs = (px - a[0]) as i128 * dz;
                        if (dz > 0 && lhs < rhs) || (dz < 0 && lhs > rhs) {
                            mask ^= 1u16 << (j * QUARTERS as usize + i);
                        }
                    }
                }
            }
        }
    }
    mask
}

/// An outline in steps, placed and turned with its part, checked to be one
/// simple loop around some area, and given its outer winding.
pub(super) fn prepare(outline: &[[f64; 2]], pose: Pose) -> Result<IntContour<i32>, String> {
    if !(3..=MOST_POINTS).contains(&outline.len()) {
        return Err(format!("an outline needs 3 to {MOST_POINTS} points"));
    }
    let far = LIMIT as i64 * SUB as i64;
    let mut points: Vec<Xz> = vec![];
    for (i, &[x, z]) in outline.iter().enumerate() {
        if !(x.is_finite() && z.is_finite() && x.abs() <= LIMIT as f64 && z.abs() <= LIMIT as f64) {
            return Err(format!("outline point {i} is out of range"));
        }
        let [x, z] = [x, z].map(|v| (v * SUB as f64).round() as i64);
        let [x, z] = match pose.turn {
            0 => [x, z],
            1 => [z, -x],
            2 => [-x, -z],
            _ => [-z, x],
        };
        let p = [
            x + pose.at[0] as i64 * SUB as i64,
            z + pose.at[2] as i64 * SUB as i64,
        ];
        if p.iter().any(|v| v.abs() > far) {
            return Err("outline placed out of range".into());
        }
        if points.last() != Some(&p) {
            points.push(p);
        }
    }
    while points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let raw: IntContour<i32> = points.iter().map(|&p| point(p)).collect();
    let simple = Overlay::from_subj(&raw).overlay(OverlayRule::Subject, FillRule::NonZero);
    match simple.as_slice() {
        [] => Err("the outline encloses no area".into()),
        [shape] if shape.len() == 1 && area2(&simple) == contour_area2(&raw).abs() => {
            Ok(shape[0].clone())
        }
        _ => Err("the outline crosses or touches itself".into()),
    }
}

/// How an outline covers a cell it touches.
enum Cover {
    Whole,
    /// The cell's part inside the outline.
    Part(Region),
}

impl Builder<'_> {
    pub(super) fn outline(
        &mut self,
        outline: &[[f64; 2]],
        y: [i32; 2],
        paint: Option<&str>,
        pose: Pose,
    ) -> Result<(), String> {
        self.outline_inner(outline, y, paint, pose, true)?;
        Ok(())
    }

    pub(super) fn outline_inner(
        &mut self,
        outline: &[[f64; 2]],
        y: [i32; 2],
        paint: Option<&str>,
        pose: Pose,
        record_lines: bool,
    ) -> Result<IntContour<i32>, String> {
        if y[0] >= y[1] {
            return Err("an outline's y needs a lower height, then a higher".into());
        }
        let slot = match paint {
            Some(p) => Some(
                *self
                    .slots
                    .get(p)
                    .ok_or_else(|| format!("unknown paint {p}"))?,
            ),
            None => None,
        };
        self.charge(outline.len())?;
        let contour = prepare(outline, pose)?;
        let lo = pose.point([0, y[0], 0])?[1];
        let hi = pose.point([0, y[1], 0])?[1];
        // Each edge with how far round the outline it starts.
        let spans: Option<Vec<Span>> = record_lines.then(|| {
            let mut round = 0.;
            (0..contour.len())
                .map(|i| {
                    let (a, b) = (xz(&contour[i]), xz(&contour[(i + 1) % contour.len()]));
                    let from = DVec2::new(a[0] as f64, a[1] as f64);
                    let d = DVec2::new(b[0] as f64, b[1] as f64) - from;
                    let span = Span {
                        from,
                        dir: d.normalize(),
                        length: d.length(),
                        round,
                    };
                    round += d.length();
                    span
                })
                .collect()
        });
        let covers = self.covers(&contour, spans.as_deref())?;
        self.charge(covers.len().saturating_mul((hi - lo) as usize))?;
        let mut wholes: Vec<[i32; 2]> = vec![];
        let mut parts: Vec<([i32; 2], Region)> = vec![];
        for (xz, cover) in covers {
            match cover {
                Cover::Whole => wholes.push(xz),
                Cover::Part(inside) => parts.push((xz, inside)),
            }
        }
        let mut outsides: Vec<Option<Region>> = vec![None; parts.len()];
        let mut lasts: Vec<Option<(Parts, Parts)>> = vec![None; parts.len()];
        for y in lo..hi {
            if let Some(id) = slot {
                let layer = self.cells.entry(y).or_default();
                let mut lp = self.pieces.get_mut(&y);
                for &xz in &wholes {
                    if layer.insert(xz, id).is_none() {
                        self.cell_count += 1;
                        if self.cell_count > MAX_CELLS {
                            return Err("too many occupied cells".into());
                        }
                    } else if let Some(lp) = lp.as_deref_mut() {
                        lp.remove(&xz);
                    }
                }
            } else if let Some(layer) = self.cells.get_mut(&y) {
                let mut lp = self.pieces.get_mut(&y);
                for &xz in &wholes {
                    if layer.remove(&xz).is_some() {
                        self.cell_count -= 1;
                        if let Some(lp) = lp.as_deref_mut() {
                            lp.remove(&xz);
                        }
                    }
                }
            }
            if !parts.is_empty() {
                for (idx, (xz, inside)) in parts.iter().enumerate() {
                    self.cover_part(y, *xz, inside, &mut outsides[idx], &mut lasts[idx], slot)?;
                }
            }
            if slot.is_none() && self.cells.get(&y).is_some_and(HashMap::is_empty) {
                self.cells.remove(&y);
                self.pieces.remove(&y);
            }
        }
        Ok(contour)
    }

    /// The cells an outline touches and how: cells its edges pass through
    /// exactly, cells within by their centres.
    fn covers(
        &mut self,
        contour: &IntContour<i32>,
        spans: Option<&[Span]>,
    ) -> Result<Vec<([i32; 2], Cover)>, String> {
        let s = SUB as i64;
        let cell = |v: i64| v.div_euclid(s) as i32;
        let n = contour.len();
        let edge = |i: usize| (xz(&contour[i]), xz(&contour[(i + 1) % n]));
        let mut edges: FastSet<[i32; 2]> = FastSet::default();
        for i in 0..n {
            let (a, b) = edge(i);
            let (lo, hi) = (
                [a[0].min(b[0]) - 1, a[1].min(b[1]) - 1],
                [a[0].max(b[0]) + 1, a[1].max(b[1]) + 1],
            );
            let (cx, cz) = (cell(lo[0])..=cell(hi[0]), cell(lo[1])..=cell(hi[1]));
            self.charge(cx.clone().count() * cz.clone().count())?;
            for x in cx {
                for z in cz.clone() {
                    let (x0, z0) = (x as i64 * s - 1, z as i64 * s - 1);
                    let (x1, z1) = (x0 + s + 2, z0 + s + 2);
                    let side = |p: Xz| {
                        ((b[0] - a[0]) as i128 * (p[1] - a[1]) as i128
                            - (b[1] - a[1]) as i128 * (p[0] - a[0]) as i128)
                            .signum()
                    };
                    let sides = [[x0, z0], [x1, z0], [x1, z1], [x0, z1]].map(side);
                    if sides.iter().any(|&v| v >= 0) && sides.iter().any(|&v| v <= 0) {
                        edges.insert([x, z]);
                        if let Some(spans) = spans {
                            self.lines.entry([x, z]).or_default().push(spans[i]);
                        }
                    }
                }
            }
        }
        let mut out = vec![];
        let (z0, z1) = (
            cell(contour.iter().map(|p| p.y as i64).min().unwrap()),
            cell(contour.iter().map(|p| p.y as i64).max().unwrap()),
        );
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
                    if centre > pair[0] && centre < pair[1] && !edges.contains(&[x, z]) {
                        out.push(([x, z], Cover::Whole));
                    }
                }
            }
        }
        let whole = 2 * (SUB as i128).pow(2);
        let block_whole = 2 * (BLOCK as i128 * SUB as i128).pow(2);
        let mut blocks: FastMap<[i32; 2], Vec<[i32; 2]>> = FastMap::default();
        for [x, z] in edges {
            blocks
                .entry([x.div_euclid(BLOCK), z.div_euclid(BLOCK)])
                .or_default()
                .push([x, z]);
        }
        for ([bx, bz], cells) in blocks {
            let bsq = rect_pts(bx * BLOCK, bz * BLOCK, (bx + 1) * BLOCK, (bz + 1) * BLOCK);
            let block_in = clip_rect_contour(&bsq, contour);
            match area2(&block_in) {
                0 => continue,
                a if a == block_whole => {
                    for p in cells {
                        out.push((p, Cover::Whole));
                    }
                    continue;
                }
                _ => {}
            }
            let (mut bmin_x, mut bmin_z, mut bmax_x, mut bmax_z) =
                (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
            for p in block_in.iter().flatten().flatten() {
                bmin_x = bmin_x.min(p.x);
                bmin_z = bmin_z.min(p.y);
                bmax_x = bmax_x.max(p.x);
                bmax_z = bmax_z.max(p.y);
            }
            for [x, z] in cells {
                let (cx0, cz0, cx1, cz1) = (x * SUB, z * SUB, (x + 1) * SUB, (z + 1) * SUB);
                if cx1 <= bmin_x || cx0 >= bmax_x || cz1 <= bmin_z || cz0 >= bmax_z {
                    continue;
                }
                let cell = rect_pts(x, z, x + 1, z + 1);
                let inside = clip_rect_region(&cell, &block_in, OverlayRule::Intersect);
                match area2(&inside) {
                    0 => {}
                    a if a == whole => out.push(([x, z], Cover::Whole)),
                    _ => out.push(([x, z], Cover::Part(inside))),
                }
            }
        }
        Ok(out)
    }

    /// Fill (with a paint) or empty the part of a cell an outline covers.
    fn cover_part(
        &mut self,
        y: i32,
        xz: [i32; 2],
        inside: &Region,
        outside: &mut Option<Region>,
        last: &mut Option<(Parts, Parts)>,
        slot: Option<u16>,
    ) -> Result<(), String> {
        let existing_piece = self.pieces.get_mut(&y).and_then(|m| m.remove(&xz));
        let existing_cell = self.cells.get(&y).and_then(|m| m.get(&xz).copied());
        let kept: Parts = match (existing_piece, existing_cell) {
            (Some(pieces), _) => {
                if let Some((prev_in, prev_out)) = last
                    && *prev_in == pieces
                {
                    prev_out.clone()
                } else {
                    let mut next: Parts = pieces
                        .iter()
                        .map(|(q, r)| (*q, boolean(r, inside, OverlayRule::Difference)))
                        .filter(|(_, r)| !r.is_empty())
                        .collect();
                    if let Some(id) = slot {
                        match next.iter_mut().find(|(q, _)| *q == id) {
                            Some((_, r)) => *r = boolean(r, inside, OverlayRule::Union),
                            None => next.push((id, inside.clone())),
                        }
                    }
                    *last = Some((pieces, next.clone()));
                    next
                }
            }
            (None, Some(q)) if slot == Some(q) => return Ok(()),
            (None, Some(q)) => {
                let out = outside.get_or_insert_with(|| {
                    clip_rect_region(
                        &rect_pts(xz[0], xz[1], xz[0] + 1, xz[1] + 1),
                        inside,
                        OverlayRule::Difference,
                    )
                });
                let mut next = vec![(q, out.clone())];
                if let Some(id) = slot {
                    next.push((id, inside.clone()));
                }
                next
            }
            (None, None) => match slot {
                Some(id) => vec![(id, inside.clone())],
                None => vec![],
            },
        };
        let whole = 2 * (SUB as i128).pow(2);
        match kept.as_slice() {
            [] => {
                if let Some(layer) = self.cells.get_mut(&y)
                    && layer.remove(&xz).is_some()
                {
                    self.cell_count -= 1;
                }
            }
            [(id, r)] if area2(r) == whole => self.fill(y, xz, *id)?,
            _ => {
                let main = kept.iter().max_by_key(|(_, r)| area2(r)).unwrap().0;
                self.fill(y, xz, main)?;
                self.pieces.entry(y).or_default().insert(xz, kept);
            }
        }
        Ok(())
    }
    fn fill(&mut self, y: i32, xz: [i32; 2], id: u16) -> Result<(), String> {
        if self.cells.entry(y).or_default().insert(xz, id).is_none() {
            self.cell_count += 1;
            if self.cell_count > MAX_CELLS {
                return Err("too many occupied cells".into());
            }
        }
        Ok(())
    }
}

/// Collision boxes for the cells outlines cross: each cut in quarters a side,
/// the quarters whose middles are solid kept, joined into boxes.
pub(super) fn solids(pieces: &Pieces, unit: f32) -> Vec<Collider> {
    let mut ordered: Vec<(Point, &Parts)> = vec![];
    for (&y, layer) in pieces {
        for (&[x, z], parts) in layer {
            ordered.push(([x, y, z], parts));
        }
    }
    ordered.sort_unstable_by_key(|([x, y, z], _)| (*x, *z, *y));
    let mut layers: BTreeMap<i32, Vec<(i32, i32)>> = BTreeMap::new();
    let mut prev: Option<([i32; 2], &Parts, u16)> = None;
    for ([x, y, z], parts) in ordered {
        let mask = match prev {
            Some((xz, prev_parts, m)) if xz == [x, z] && prev_parts == parts => m,
            _ => {
                let mut m = 0u16;
                for (_, r) in parts {
                    m |= quarter_mask(r, x, z);
                }
                prev = Some(([x, z], parts, m));
                m
            }
        };
        if mask == 0 {
            continue;
        }
        let layer = layers.entry(y).or_default();
        for j in 0..QUARTERS {
            for i in 0..QUARTERS {
                if mask & (1u16 << (j * QUARTERS + i)) != 0 {
                    layer.push((z * QUARTERS + j, x * QUARTERS + i));
                }
            }
        }
    }
    super::mesh::boxes(layers, unit / QUARTERS as f32, unit)
}

/// Merge whole cells `(z, x, paint)` into 2D rectangles per paint.
fn merge_whole_rects(mut row: Vec<(i32, i32, u16)>, out: &mut BTreeMap<u16, Vec<IntShape<i32>>>) {
    row.sort_unstable();
    let mut runs: Vec<(u16, i32, i32, i32)> = vec![];
    let mut i = 0;
    while i < row.len() {
        let (z, x, id) = row[i];
        let mut end = i + 1;
        while end < row.len() && row[end] == (z, x + (end - i) as i32, id) {
            end += 1;
        }
        runs.push((id, x, x + (end - i) as i32, z));
        i = end;
    }
    runs.sort_unstable();
    let mut r = 0;
    while r < runs.len() {
        let (id, x0, x1, z0) = runs[r];
        let mut end = r + 1;
        while end < runs.len() && runs[end] == (id, x0, x1, z0 + (end - r) as i32) {
            end += 1;
        }
        let z1 = z0 + (end - r) as i32;
        out.entry(id)
            .or_default()
            .push(vec![rect_pts(x0, z0, x1, z1).to_vec()]);
        r = end;
    }
}

/// One layer of cells as flat regions per paint.
struct Layer {
    paints: Vec<(u16, Region)>,
}

/// A stretch of wall in one layer, solid on its left looking from a to b.
struct Seg {
    a: Xz,
    b: Xz,
    paint: u16,
}

/// A wall face, possibly several layers high.
struct Wall {
    a: Xz,
    b: Xz,
    paint: u16,
    normals: [[f32; 2]; 2],
    u: [f32; 2],
    y: [i32; 2],
}

/// Draw a level that has outlines: per layer of cells, the caps where it has
/// nothing above or below, and walls along its outline, smoothed where they
/// bend by shallow angles and measured along their length.
pub(super) fn faces(
    cells: &Cells,
    pieces: &Pieces,
    lines: &Lines,
    skins: &super::sections::Skins,
    grounds: &super::ground::Surviving<'_>,
    unit: f32,
    colors: &[[f32; 3]],
) -> Result<Level, String> {
    // Whole cells as 2D rectangles, then the pieces, by layer and paint.
    let mut input: BTreeMap<i32, BTreeMap<u16, Vec<IntShape<i32>>>> = BTreeMap::new();
    for (&y, layer_cells) in cells {
        let lp = pieces.get(&y);
        let row: Vec<(i32, i32, u16)> = layer_cells
            .iter()
            .filter(|(xz, _)| lp.is_none_or(|m| !m.contains_key(*xz)))
            .map(|(&[x, z], &id)| (z, x, id))
            .collect();
        let entry = input.entry(y).or_default();
        if !row.is_empty() {
            merge_whole_rects(row, entry);
        }
        if let Some(lp) = lp {
            let mut list: Vec<([i32; 2], &Parts)> =
                lp.iter().map(|(&xz, parts)| (xz, parts)).collect();
            list.sort_unstable_by_key(|(xz, _)| *xz);
            for (_, parts) in list {
                for (id, r) in parts {
                    entry.entry(*id).or_default().extend(r.iter().cloned());
                }
            }
        }
    }
    let mut prev_paint: FastMap<u16, (Vec<IntShape<i32>>, Region)> = FastMap::default();
    let mut layers: BTreeMap<i32, Layer> = BTreeMap::new();
    for (y, paints_in) in input {
        let mut paints: Vec<(u16, Region)> = Vec::with_capacity(paints_in.len());
        for (id, shapes) in paints_in {
            let reg = match prev_paint.get(&id) {
                Some((prev_s, prev_r)) if *prev_s == shapes => prev_r.clone(),
                _ => {
                    let r = union(&shapes);
                    prev_paint.insert(id, (shapes, r.clone()));
                    r
                }
            };
            if !reg.is_empty() {
                paints.push((id, reg));
            }
        }
        layers.insert(y, Layer { paints });
    }

    let mut out = Level {
        terrain: None,
        mesh: vec![],
        uv: vec![],
        solids: vec![],
        markers: vec![],
        marker_sources: vec![],
        cells: 0,
        paint: vec![],
        normals: vec![],
    };
    let metres = |v: i64| (v as f64 * unit as f64 / SUB as f64) as f32;
    let emit = |out: &mut Level,
                mut v: [Vec3; 3],
                mut n: [[f32; 3]; 3],
                mut uv: [[f32; 2]; 3],
                facing: Vec3,
                paint: u16|
     -> Result<(), String> {
        let face = (v[1] - v[0]).cross(v[2] - v[0]);
        if face.try_normalize().is_none() {
            return Ok(());
        }
        if face.dot(facing) < 0. {
            v.swap(1, 2);
            n.swap(1, 2);
            uv.swap(1, 2);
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

    // Floors and ceilings: per-cell exposed caps, unioned by layer, side and paint.
    let cap_strips = skins.cap_strips();
    for (&y, layer_cells) in cells {
        let lp = pieces.get(&y);
        for (up, dy) in [(true, 1), (false, -1)] {
            let side_cells = cells.get(&(y + dy));
            let side_pieces = pieces.get(&(y + dy));
            let ground_layer = if up { grounds.layer(y + 1) } else { None };
            let mut whole_row: Vec<(i32, i32, u16)> = vec![];
            let mut part_map: BTreeMap<u16, Vec<([i32; 2], Region)>> = BTreeMap::new();
            for (&xz @ [x, z], &id) in layer_cells {
                if ground_layer.is_some_and(|g| g.contains_key(&xz)) {
                    continue;
                }
                let p_parts = lp.and_then(|m| m.get(&xz));
                let q_occupied = side_cells.is_some_and(|m| m.contains_key(&xz));
                let q_parts = if q_occupied {
                    side_pieces.and_then(|m| m.get(&xz))
                } else {
                    None
                };
                if q_occupied && q_parts.is_none() {
                    continue;
                }
                match (p_parts, q_parts) {
                    (None, None) => whole_row.push((z, x, id)),
                    (Some(parts), None) => {
                        for (paint, r) in parts {
                            part_map.entry(*paint).or_default().push((xz, r.clone()));
                        }
                    }
                    (None, Some(qp)) => {
                        let sq = rect_pts(x, z, x + 1, z + 1);
                        let diff = if qp.len() == 1 {
                            clip_rect_region(&sq, &qp[0].1, OverlayRule::Difference)
                        } else {
                            let all_q: Vec<IntShape<i32>> =
                                qp.iter().flat_map(|(_, r)| r.iter().cloned()).collect();
                            clip_rect_region(&sq, &all_q, OverlayRule::Difference)
                        };
                        if !diff.is_empty() {
                            part_map.entry(id).or_default().push((xz, diff));
                        }
                    }
                    (Some(parts), Some(qp)) => {
                        if parts == qp {
                            continue;
                        }
                        let all_q: Option<Vec<IntShape<i32>>> = (qp.len() > 1)
                            .then(|| qp.iter().flat_map(|(_, r)| r.iter().cloned()).collect());
                        let q_slice: &[IntShape<i32>] = match &all_q {
                            Some(v) => v,
                            None => &qp[0].1,
                        };
                        for (paint, r) in parts {
                            if qp.iter().any(|(_, qr)| qr == r) {
                                continue;
                            }
                            let diff = boolean(r, q_slice, OverlayRule::Difference);
                            if !diff.is_empty() {
                                part_map.entry(*paint).or_default().push((xz, diff));
                            }
                        }
                    }
                }
            }
            if whole_row.is_empty() && part_map.is_empty() {
                continue;
            }
            let mut shapes_by_paint: BTreeMap<u16, Vec<IntShape<i32>>> = BTreeMap::new();
            if !whole_row.is_empty() {
                merge_whole_rects(whole_row, &mut shapes_by_paint);
            }
            for (paint, mut list) in part_map {
                list.sort_unstable_by_key(|(xz, _)| *xz);
                let dst = shapes_by_paint.entry(paint).or_default();
                for (_, r) in list {
                    dst.extend(r);
                }
            }
            let cap_h = if up { y + 1 } else { y };
            let height = cap_h as f32 * unit;
            let facing = if up { Vec3::Y } else { Vec3::NEG_Y };
            let strip = cap_strips.get(&cap_h);
            for (id, shapes) in shapes_by_paint {
                let mut cap = union(&shapes);
                if let Some(strip) = strip
                    && !cap.is_empty()
                {
                    cap = boolean(&cap, strip, OverlayRule::Difference);
                }
                if cap.is_empty() {
                    continue;
                }
                let t = cap.triangulate().into_triangulation::<u32>();
                for k in t.indices.as_chunks::<3>().0 {
                    let p = [0, 1, 2].map(|i| t.points[k[i] as usize]);
                    let v = p.map(|p| Vec3::new(metres(p.x as i64), height, metres(p.y as i64)));
                    let uv = v.map(|v| [v.x, if up { v.z } else { -v.z }]);
                    emit(&mut out, v, [facing.to_array(); 3], uv, facing, id)?;
                }
            }
        }
    }

    // Walls: each paint's outline, less where another paint's meets it.
    let mut walls: Vec<Wall> = vec![];
    let mut open: FastMap<(Xz, Xz, u16), usize> = FastMap::default();
    let smooth = SMOOTH.to_radians().cos();
    let mut prev_wall_layer: Option<(i32, &Parts, Vec<usize>)> = None;
    #[derive(Clone, Copy)]
    enum Slot {
        One(usize),
        Many,
    }
    struct Edge {
        paint: u16,
        lo: i64,
        hi: i64,
        along: bool,
        a: Xz,
        b: Xz,
        from: Xz,
    }
    let mut by_line: Vec<(Line, Edge)> = vec![];
    let mut segs: Vec<Seg> = vec![];
    let mut hidden: Vec<(i64, i64)> = vec![];
    let mut shown: Vec<(i64, i64)> = vec![];
    let mut starts: FastMap<Xz, Slot> = FastMap::default();
    let mut ends: FastMap<Xz, Slot> = FastMap::default();
    for (&y, layer) in &layers {
        let has_skin = skins.has_layer(y);
        if !has_skin
            && let Some((py, prev_paints, ref prev_ids)) = prev_wall_layer
            && y == py + 1
            && *prev_paints == layer.paints
        {
            for &i in prev_ids {
                walls[i].y[1] = y + 1;
            }
            prev_wall_layer = Some((y, &layer.paints, prev_ids.clone()));
            continue;
        }
        // In order, so the same plan always gives the same level.
        by_line.clear();
        for (id, r) in &layer.paints {
            for c in r.iter().flatten() {
                for i in 0..c.len() {
                    let (a, b) = (xz(&c[i]), xz(&c[(i + 1) % c.len()]));
                    if a == b {
                        continue;
                    }
                    let (line, along) = Line::through(a, b);
                    let (ta, tb) = (line.at(a), line.at(b));
                    by_line.push((
                        line,
                        Edge {
                            paint: *id,
                            lo: ta.min(tb),
                            hi: ta.max(tb),
                            along,
                            a,
                            b,
                            from: if ta < tb { a } else { b },
                        },
                    ));
                }
            }
        }
        by_line.sort_by_key(|(line, _)| *line);
        segs.clear();
        let mut g0 = 0;
        while g0 < by_line.len() {
            let line = by_line[g0].0;
            let mut g1 = g0 + 1;
            while g1 < by_line.len() && by_line[g1].0 == line {
                g1 += 1;
            }
            if g1 - g0 == 1 {
                let e = &by_line[g0].1;
                segs.push(Seg {
                    a: e.a,
                    b: e.b,
                    paint: e.paint,
                });
            } else {
                let group = &by_line[g0..g1];
                let step = line.step();
                for (_, e) in group {
                    hidden.clear();
                    for (_, o) in group {
                        if o.paint != e.paint && o.along != e.along {
                            let (a, b) = (o.lo.max(e.lo), o.hi.min(e.hi));
                            if a < b {
                                hidden.push((a, b));
                            }
                        }
                    }
                    if hidden.is_empty() {
                        segs.push(Seg {
                            a: e.a,
                            b: e.b,
                            paint: e.paint,
                        });
                        continue;
                    }
                    hidden.sort_unstable();
                    shown.clear();
                    let mut at = e.lo;
                    for &(a, b) in &hidden {
                        if a > at {
                            shown.push((at, a));
                        }
                        at = at.max(b);
                    }
                    if at < e.hi {
                        shown.push((at, e.hi));
                    }
                    let p = |t: i64| {
                        let k = (t - e.lo) / step;
                        [e.from[0] + line.d[0] * k, e.from[1] + line.d[1] * k]
                    };
                    for &(s0, s1) in &shown {
                        let (a, b) = if e.along {
                            (p(s0), p(s1))
                        } else {
                            (p(s1), p(s0))
                        };
                        segs.push(Seg {
                            a,
                            b,
                            paint: e.paint,
                        });
                    }
                }
            }
            g0 = g1;
        }
        // Neighbours along the outline, where it does not branch.
        starts.clear();
        ends.clear();
        for (i, s) in segs.iter().enumerate() {
            starts
                .entry(s.a)
                .and_modify(|v| *v = Slot::Many)
                .or_insert(Slot::One(i));
            ends.entry(s.b)
                .and_modify(|v| *v = Slot::Many)
                .or_insert(Slot::One(i));
        }
        let only = |m: &FastMap<Xz, Slot>, p: &Xz| match m.get(p) {
            Some(&Slot::One(i)) => Some(i),
            _ => None,
        };
        let normal = |s: &Seg| {
            let d = DVec2::new((s.b[0] - s.a[0]) as f64, (s.b[1] - s.a[1]) as f64).normalize();
            DVec2::new(d.y, -d.x)
        };
        let mut touched: Vec<usize> = Vec::with_capacity(segs.len());
        for s in &segs {
            if has_skin && let Some(band) = skins.match_seg(y, s.a, s.b) {
                skins.emit_band(&band, y, s.a, s.b, s.paint, unit, &mut |v, n, uv, f, p| {
                    emit(&mut out, v, n, uv, f, p)
                })?;
                continue;
            }
            let n = normal(s);
            let blend = |other: Option<usize>| {
                let m = match other {
                    Some(j) if normal(&segs[j]).dot(n) > smooth => {
                        (normal(&segs[j]) + n).normalize()
                    }
                    _ => n,
                };
                [m.x as f32, m.y as f32]
            };
            let before = only(&ends, &s.a).filter(|_| only(&starts, &s.a).is_some());
            let after = only(&starts, &s.b).filter(|_| only(&ends, &s.b).is_some());
            let normals = [blend(before), blend(after)];
            // Lengthwise texture position, increasing rightwards seen from
            // outside: round its outline where it lies on one.
            let right = -DVec2::new((s.b[0] - s.a[0]) as f64, (s.b[1] - s.a[1]) as f64).normalize();
            let (a, b) = (
                DVec2::new(s.a[0] as f64, s.a[1] as f64),
                DVec2::new(s.b[0] as f64, s.b[1] as f64),
            );
            let middle = ((a + b) / 2. / SUB as f64).floor();
            let span = lines
                .get(&[middle.x as i32, middle.y as i32])
                .and_then(|v| {
                    v.iter()
                        .find(|p| p.along(a).is_some() && p.along(b).is_some())
                });
            let along = |p: DVec2| -> f32 {
                let steps = match span {
                    Some(sp) => {
                        let sign = if sp.dir.dot(right) >= 0. { 1. } else { -1. };
                        sign * (sp.round + sp.along(p).unwrap_or(0.))
                    }
                    None => p.dot(right),
                };
                (steps * unit as f64 / SUB as f64) as f32
            };
            let u = [along(a), along(b)];
            let key = (s.a, s.b, s.paint);
            let idx = match open.get(&key) {
                Some(&i)
                    if walls[i].y[1] == y && walls[i].normals == normals && walls[i].u == u =>
                {
                    walls[i].y[1] = y + 1;
                    i
                }
                _ => {
                    let i = walls.len();
                    open.insert(key, i);
                    walls.push(Wall {
                        a: s.a,
                        b: s.b,
                        paint: s.paint,
                        normals,
                        u,
                        y: [y, y + 1],
                    });
                    i
                }
            };
            touched.push(idx);
        }
        prev_wall_layer = if has_skin {
            None
        } else {
            Some((y, &layer.paints, touched))
        };
    }
    for w in &walls {
        let [y0, y1] = w.y.map(|y| y as f32 * unit);
        let at = |p: Xz, y: f32| Vec3::new(metres(p[0]), y, metres(p[1]));
        let [na, nb] = w.normals.map(|n| [n[0], 0., n[1]]);
        let d = at(w.b, 0.) - at(w.a, 0.);
        let facing = Vec3::new(d.z, 0., -d.x);
        let (a0, b0, b1, a1) = (at(w.a, y0), at(w.b, y0), at(w.b, y1), at(w.a, y1));
        let [ua, ub] = w.u;
        emit(
            &mut out,
            [a0, b0, b1],
            [na, nb, nb],
            [[ua, -y0], [ub, -y0], [ub, -y1]],
            facing,
            w.paint,
        )?;
        emit(
            &mut out,
            [a0, b1, a1],
            [na, nb, na],
            [[ua, -y0], [ub, -y1], [ua, -y1]],
            facing,
            w.paint,
        )?;
    }
    if !grounds.is_empty() {
        grounds.emit_mesh(cells, pieces, unit, colors, &mut out)?;
    }
    Ok(out)
}
