//! Project one continuous image along a crack, keeping only the portions
//! supported by connected triangles of the finished (cut) block-out.
use super::*;
use crate::landscape::cracks::{Chunks, Vertex};
use crate::paint::{Look, Paint, Surface};
use gw_assets::blockout::{CrackOn, Layer};
use std::collections::{BTreeMap, HashSet};

const ROWS: &[u8] = include_bytes!("../../../assets/cracks/rows.json");
const BUILTIN: [&[u8]; 4] = [
    include_bytes!("../../../assets/cracks/albedo.png"),
    include_bytes!("../../../assets/cracks/normal.png"),
    include_bytes!("../../../assets/cracks/height.png"),
    include_bytes!("../../../assets/cracks/orm.png"),
];

#[derive(Default)]
pub(crate) struct Cracks {
    pub(super) count: usize,
    pub(super) plants: BTreeMap<String, Vec<Plant>>,
    pub(super) ceilings: Vec<u16>,
    atlases: BTreeMap<String, Atlas>,
}

pub(super) struct Plant {
    pub at: Affine3A,
    pub ceiling: bool,
}

struct Atlas {
    images: [image::RgbaImage; 4],
    vertices: Vec<Vertex>,
    chunks: Chunks,
}

impl Atlas {
    fn load(files: [&[u8]; 4]) -> Result<Self> {
        let [a, n, h, o] = files;
        let images = [Paint::decode(a)?, Paint::decode(n)?, Paint::decode(h)?, Paint::decode(o)?];
        Ok(Self { images, vertices: vec![], chunks: Chunks::default() })
    }

    fn surface(&self, r: &Renderer) -> Surface {
        // The paint holds ratios against 128 grey. All four maps are data.
        let [a, n, h, o] = self.images.each_ref().map(|i| Paint::linear(r, i, [gw_assets::Wrap::Clamp; 2]));
        Surface::new(r, &Look {
            base: Some(&a), normal: Some(&n), height: Some(&h), rough: Some(&o),
            ..Default::default()
        })
    }
}

#[derive(Clone, Copy)]
struct Face {
    p: [Vec3; 3],
    n: Vec3,
    area: f32,
    slot: u16,
}

impl Face {
    fn project(self, p: Vec3) -> Vec3 {
        p - self.n * self.n.dot(p - self.p[0])
    }

    fn contains(self, p: Vec3) -> bool {
        (0..3).all(|i| {
            let a = self.p[i];
            (self.p[(i+1)%3] - a).cross(p - a).dot(self.n) >= -1e-6
        })
    }

    fn nearest(self, p: Vec3) -> Vec3 {
        let q = self.project(p);
        if self.contains(q) { return q; }
        let mut best = self.p[0];
        for i in 0..3 {
            let a = self.p[i];
            let side = self.p[(i+1)%3] - a;
            let v = a + side * ((p-a).dot(side) / side.length_squared()).clamp(0., 1.);
            if v.distance_squared(p) < best.distance_squared(p) { best = v; }
        }
        best
    }

    fn weight(self, p: Vec3, edges: [bool; 3], level: &Level, columns: &Columns) -> f32 {
        let h = columns.heights(&level.solids, p, self.n, p)[0];
        let mut weight = 1. + 5. * (-h / 0.65).exp();
        for (i, edge) in edges.into_iter().enumerate() {
            if edge {
                let a = self.p[i];
                let d = (p - a).cross((self.p[(i+1)%3] - a).normalize()).length();
                weight += 4. * (-d / 0.4).exp();
            }
        }
        weight
    }

    fn sample(self, rng: &mut Dice) -> Vec3 {
        let [a, b, c] = self.p;
        a.lerp(b.lerp(c, rng.unit()), rng.unit().sqrt())
    }
}

fn key(p: Vec3) -> [u32; 3] {
    (p + Vec3::ZERO).to_array().map(f32::to_bits)
}

struct Faces {
    all: Vec<Face>,
    touching: HashMap<[u32; 3], Vec<usize>>,
}

impl Faces {
    fn new(level: &Level) -> Self {
        let mut all = Vec::new();
        let mut touching = HashMap::<_, Vec<_>>::new();
        for (t, &slot) in level.mesh.as_chunks::<3>().0.iter().zip(&level.paint) {
            let p = t.map(|v| vec3(v[0], v[1], v[2]));
            let cross = (p[1]-p[0]).cross(p[2]-p[0]);
            let Some(n) = cross.try_normalize() else { continue };
            for v in p { touching.entry(key(v)).or_default().push(all.len()); }
            all.push(Face { p, n, slot, area: cross.length() * 0.5 });
        }
        Self { all, touching }
    }

    // A sharp return, including a door reveal, but never the diagonal
    // that divides a flat quad into two triangles.
    fn returns(&self, face: Face) -> [bool; 3] {
        [0, 1, 2].map(|i| {
            let (a, b) = (face.p[i], face.p[(i+1)%3]);
            self.touching[&key(a)].iter().any(|&j| {
                let other = self.all[j];
                other.n.dot(face.n).abs() < 0.75 && other.p.contains(&b)
            })
        })
    }

    // A wall may be one big quad or dozens of narrow courses. Weight both
    // the allocation among faces and the location within each face. Keep
    // the expected count per palette entry unchanged.
    fn wall_areas(&self, level: &Level, columns: &Columns, walls: &[bool]) -> Vec<f32> {
        let mut totals = vec![(0., 0.); walls.len()];
        let mut areas = Vec::with_capacity(self.all.len());
        for &face in &self.all {
            let slot = face.slot as usize;
            if !walls[slot] || face.n.y.abs() >= 0.5 {
                areas.push(face.area);
                continue;
            }
            let edges = self.returns(face);
            let centre = face.p.into_iter().sum::<Vec3>() / 3.;
            let avg = face.p.into_iter().map(|p|
                face.weight(centre.lerp(p, 0.5), edges, level, columns)
            ).sum::<f32>() / 3.;
            totals[slot].0 += face.area;
            totals[slot].1 += avg * face.area;
            areas.push(avg * face.area);
        }
        for (face, area) in self.all.iter().zip(&mut areas) {
            let (plain, weighted) = totals[face.slot as usize];
            if face.n.y.abs() < 0.5 && weighted > 0. {
                *area *= plain / weighted;
            }
        }
        areas
    }

    fn weathered(&self, face: Face, level: &Level, columns: &Columns, rng: &mut Dice) -> Vec3 {
        let edges = self.returns(face);
        let mut pick = Vec3::ZERO;
        let mut total = 0.;
        for _ in 0..4 {
            let p = face.sample(rng);
            let weight = face.weight(p, edges, level, columns);
            total += weight;
            if rng.unit() * total < weight { pick = p; }
        }
        pick
    }
}

struct Dice(u32);
impl Dice {
    fn feed(&mut self, x: u32) {
        self.0 = (self.0 ^ x).wrapping_mul(16777619);
    }
    fn unit(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e3779b9);
        let mut x = self.0;
        x = (x ^ (x >> 16)).wrapping_mul(0x7feb352d);
        x = (x ^ (x >> 15)).wrapping_mul(0x846ca68b);
        ((x ^ (x >> 16)) >> 8) as f32 / 16777216.
    }
    fn range(&mut self, [a, b]: [f32; 2]) -> f32 { a + (b-a) * self.unit() }
    fn pick<'a>(&mut self, list: &'a [String]) -> &'a str {
        &list[(self.unit() * list.len() as f32) as usize]
    }
}

struct Art {
    atlas: String,
    v: f32,
    dv: f32,
    aspect: f32,
    colour: [f32; 4],
    stepped: bool,
}

impl Models {
    /// Draw calls and triangles submitted for crack strips at a walk eye,
    /// before the vertex shader rejects individual strips.
    pub fn crack_draws(&self, sight: Sight) -> (usize, usize) {
        let vp = sight.view_projection(Sight::REACH);
        let mut draws = 0;
        let mut triangles = 0;
        for atlas in self.cracks.atlases.values() {
            atlas.chunks.submit(sight.eye, vp, |range| {
                draws += 1;
                triangles += range.len()/3;
            });
        }
        (draws, triangles)
    }
}

impl Cracks {
    pub(super) fn upload(&self, r: &Renderer, land: &mut Landscape) {
        land.set_cracks(r, self.atlases.values().filter(|a| !a.vertices.is_empty())
            .map(|a| (a.surface(r), a.vertices.as_slice(), a.chunks.clone())));
    }

    pub(super) fn triangles(&self) -> usize {
        self.atlases.values().map(|a| a.vertices.len()/3).sum()
    }

    #[cfg(test)]
    pub(super) fn build(plan: &Plan, level: &Level, dir: &Path, progress: Option<&crate::waiting::Progress>) -> Result<Self> {
        Self::build_for(plan, level, dir, progress, false)
    }
    pub(super) fn build_for(plan: &Plan, level: &Level, dir: &Path, progress: Option<&crate::waiting::Progress>, zone: bool) -> Result<Self> {
        if let Some(p) = progress { p.step("Building cracks"); }
        let mut out = Self::generate(plan, level, dir, zone)?;
        for atlas in out.atlases.values_mut() {
            atlas.chunks = Chunks::group(&mut atlas.vertices);
        }
        Ok(out)
    }

    fn generate(plan: &Plan, level: &Level, dir: &Path, zone: bool) -> Result<Self> {
        let mut out = Self::default();
        if plan.cracks_on == Some(false) { return Ok(out); }
        let slots: Vec<_> = plan.palette.keys().map(|id| plan.surfaces.get(id)).collect();
        let hands = level.cracks();
        let mut names = std::collections::BTreeSet::new();
        for c in &hands { names.insert(c.style.as_str()); }
        let layers = slots.iter().map(|s| s.iter().flat_map(|s| &s.layers).filter_map(|layer| {
            let Layer::Cracks(l) = layer else { return None };
            if l.cracks == 0. { return None; }
            names.extend(l.styles.iter().map(String::as_str));
            Some(l)
        }).collect::<Vec<_>>()).collect::<Vec<_>>();
        if names.is_empty() { return Ok(out); }
        let rows: BTreeMap<String, [u32; 4]> = serde_json::from_slice(ROWS)?;
        let mut arts = HashMap::new();
        for name in names {
            let style = plan.cracks.get(name);
            let like = style.map_or(Some(name), |s| s.like.as_deref());
            let (atlas, v, dv, aspect) = if let Some(row) = like {
                if !out.atlases.contains_key("") {
                    out.atlases.insert(String::new(), Atlas::load(BUILTIN)?);
                }
                let [_, y, w, h] = rows[row];
                let height = out.atlases[""].images[0].height() as f32;
                (String::new(), y as f32/height, h as f32/height, w as f32/h as f32)
            } else {
                let files = style.unwrap().pictures().map(|path| {
                    let path = dir.join(path.unwrap());
                    std::fs::read(&path).with_context(|| format!("Crack {name}: {}", path.display()))
                });
                let [a, n, h, o] = files;
                let load = || Atlas::load([&a?, &n?, &h?, &o?]).with_context(|| format!("Crack {name}"));
                let art = match load() {
                    Err(e) if zone => {
                        eprintln!("{e:#}. Crack left out");
                        continue;
                    }
                    result => result?,
                };
                let (w, h) = art.images[0].dimensions();
                out.atlases.insert(name.into(), art);
                (name.into(), 0., 1., w as f32/h as f32)
            };
            let [r,g,b] = style.and_then(|s| s.tint).unwrap_or([1.;3]);
            let colour = [r,g,b,style.and_then(|s| s.lip).unwrap_or(1.)];
            arts.insert(name, Art { atlas, v, dv, aspect, colour, stepped: like == Some("stepped") });
        }
        out.ceilings = plan.palette.keys().enumerate().filter_map(|(i, name)|
            is_ceiling(name).then_some(i as u16)).collect();
        let faces = Faces::new(level);
        let water = |f: Face| slots[f.slot as usize].is_some_and(|s| s.water.is_some());
        let mut budget = 250_000usize;
        for c in &hands {
            let mark = &level.markers[c.points[0]];
            let p = Vec3::from(mark.position);
            // At a wall foot the first point may lie on two faces. Prefer the
            // one the rest of the line follows, then the editor snap hint.
            let end = Vec3::from(level.markers[*c.points.last().unwrap()].position);
            let distance = |f: &Face| {
                let snap = match mark.snap {
                    gw_assets::blockout::Snap::Wall => f.n.y.abs() < 0.5,
                    gw_assets::blockout::Snap::Floor => f.n.y >= 0.5,
                    gw_assets::blockout::Snap::Ceiling => f.n.y <= -0.5,
                };
                f.nearest(p).distance_squared(p)
                    + f.n.dot(end - p).abs().min(1.) * 0.0001
                    + if snap { 0. } else { 0.000001 }
            };
            let Some((start, &face)) = faces.all.iter().enumerate().min_by(|(_, a), (_, b)|
                distance(a).total_cmp(&distance(b))) else { continue };
            if water(face) { continue; }
            let Some(art) = arts.get(c.style.as_str()) else { continue };
            let mut path: Vec<_> = c.points.iter().map(|&i|
                face.project(level.markers[i].position.into())).collect();
            path.dedup_by(|a,b| a.distance_squared(*b) < 1e-8);
            if path.len() == 1 {
                let x = baseline(face.n);
                let half = Quat::from_axis_angle(face.n, mark.angle()) * x * (art.aspect*c.width*0.5);
                path = vec![path[0]-half, path[0]+half];
            }
            let mut rng = Dice(0);
            for b in c.id.bytes() { rng.feed(b.into()); }
            out.strip(&faces, start, &path, c.width, art, plan.cracks.get(&c.style)
                .and_then(|s| s.plants.as_ref()), 1., rng, &mut budget)?;
        }
        if layers.iter().all(Vec::is_empty) { return Ok(out); }
        let walls: Vec<_> = layers.iter().map(|slot| slot.iter().any(|l|
            l.on != Some(CrackOn::Floors))).collect();
        let columns = if walls.contains(&true) { Columns::new(&level.solids) } else { Columns::default() };
        let areas = faces.wall_areas(level, &columns, &walls);
        for (i, &face) in faces.all.iter().enumerate() {
            let wall = face.n.y.abs() < 0.5;
            for layer in &layers[face.slot as usize] {
                if water(face) || matches!((wall, layer.on),
                    (true, Some(CrackOn::Floors)) | (false, Some(CrackOn::Walls))) { continue; }
                let mut rng = Dice(layer.seed.unwrap_or(0));
                for word in face.p.into_iter().flat_map(key) { rng.feed(word); }
                let count = (layer.cracks * areas[i] + rng.unit()).floor() as usize;
                budget = budget.checked_sub(count).context("too many cracks in this level")?;
                for _ in 0..count {
                    let centre = if wall { faces.weathered(face, level, &columns, &mut rng) }
                        else { face.sample(&mut rng) };
                    let name = rng.pick(&layer.styles);
                    let Some(art) = arts.get(name) else { continue };
                    let width = rng.range(layer.width.unwrap_or([0.12, 0.45]));
                    let length = width * art.aspect * rng.range([0.65, 1.55]);
                    let angle = if !wall { rng.unit() * 360. }
                        else if art.stepped { rng.range([-4., 4.]) }
                        else { rng.range([30., 150.]) };
                    let angle = angle + if rng.unit() < 0.5 { 180. } else { 0. };
                    let half = Quat::from_axis_angle(face.n, angle.to_radians()) * baseline(face.n) * (length*0.5);
                    out.strip(&faces, i, &[centre-half, centre+half], width, art,
                        plan.cracks.get(name).and_then(|s| s.plants.as_ref()),
                        layer.plants.unwrap_or(1.), Dice(rng.unit().to_bits()), &mut budget)?;
                }
            }
        }
        Ok(out)
    }

    // Bisectors at joints partition the strip. U advances by arc length,
    // V by signed distance, so adjacent spans meet with matching UVs.
    fn strip(
        &mut self, faces: &Faces, start: usize, path: &[Vec3], width: f32,
        art: &Art, growth: Option<&gw_assets::blockout::CrackPlants>,
        multiplier: f32, mut rng: Dice, budget: &mut usize,
    ) -> Result<()> {
        let base = faces.all[start];
        self.count += 1;
        let ceiling = self.ceilings.contains(&base.slot);
        // The sign of the row height tags ceiling strips for the roof toggle.
        let row = if ceiling { -art.dv } else { art.dv };
        let length: f32 = path.windows(2).map(|w| w[1].distance(w[0])).sum();
        let mut sprouts = Vec::new();
        if let Some(g) = growth.filter(|g| g.chance * multiplier > 0.) {
            let count = (length / g.every + rng.unit()).floor() as usize;
            *budget = budget.checked_sub(count).context("too many crack plants in this level")?;
            for i in 0..count {
                if rng.unit() < g.chance * multiplier {
                    let at = length * (i as f32 + rng.range([0.3, 0.7])) / count as f32;
                    sprouts.push((at, rng.pick(&g.models), rng.range(g.scale), rng.range([-0.13, 0.13])));
                }
            }
        }
        let vertices = &mut self.atlases.get_mut(&art.atlas).unwrap().vertices;
        let first = vertices.len();
        let mut offset = 0.;
        let mut seed = start;
        for (i, w) in path.windows(2).enumerate() {
            let (a, b) = (w[0], w[1]);
            let span = a.distance(b);
            let x = (b-a) / span;
            let y = base.n.cross(x);
            let head = if i == 0 { x } else { (x + (a-path[i-1]).normalize()).normalize_or(x) };
            let tail = if i+2 == path.len() { x } else { (x + (path[i+2]-b).normalize()).normalize_or(x) };
            let mut todo = vec![seed];
            let mut seen = HashSet::new();
            let mut nearest = f32::INFINITY;
            while let Some(j) = todo.pop() {
                if !seen.insert(j) { continue; }
                let face = faces.all[j];
                if face.slot != base.slot || face.n.dot(base.n) < 0.85 { continue; }
                let mut poly = face.p.map(|p| p.extend(1.)).to_vec();
                for (origin, inward) in [(a, head), (b, -tail), (a-y*width*0.5, y), (a+y*width*0.5, -y)] {
                    poly = clip_poly(&poly, |p| (p.truncate()-origin).dot(inward));
                    if poly.is_empty() { break; }
                }
                if poly.len() < 3 { continue; }
                for p in face.p {
                    todo.extend(faces.touching[&key(p)].iter().filter(|k| !seen.contains(*k)));
                }
                let d = face.nearest(b).distance_squared(b);
                if d < nearest { seed = j; nearest = d; }
                let tangent = (x - face.n*x.dot(face.n)).normalize();
                let vertex = |p: Vec3| {
                    let s = (p-a).dot(head);
                    let t = (b-p).dot(tail);
                    let u = (offset + span * s / (s+t).max(1e-7)) / length;
                    let v = art.v + art.dv * (0.5 - (p-a).dot(y)/width);
                    let [px,py,pz] = (p + face.n*0.002).to_array();
                    let [r,g,b,lip] = art.colour;
                    [px,py,pz,face.n.x,face.n.y,face.n.z,tangent.x,tangent.y,tangent.z,
                     u,v,r,g,b,lip,row,0.,0.,0.,0.,width]
                };
                for pair in poly[1..].windows(2) {
                    let tri = [poly[0], pair[0], pair[1]].map(|p| p.truncate());
                    if (tri[1]-tri[0]).cross(tri[2]-tri[0]).length_squared() > 1e-16 {
                        anyhow::ensure!(vertices.len() < 3_000_000, "crack mesh exceeds one million triangles");
                        vertices.extend(tri.map(vertex));
                    }
                }
                // Project each root back onto the actual face. A candidate in
                // a doorway or beyond the end of the wall never gets planted.
                sprouts.retain(|&(at, id, size, yaw)| {
                    if at < offset || at >= offset+span { return true; }
                    let p = a + x * (at-offset);
                    let q = p - base.n * ((p-face.p[0]).dot(face.n) / base.n.dot(face.n));
                    if !face.contains(q) { return true; }
                    let frame = glam::Mat3::from_cols(tangent, face.n, tangent.cross(face.n));
                    let rot = Quat::from_mat3(&frame) * Quat::from_rotation_y(yaw);
                    let at = Affine3A::from_scale_rotation_translation(Vec3::splat(size), rot, q);
                    self.plants.entry(id.to_string()).or_default().push(Plant { at, ceiling });
                    false
                });
            }
            offset += span;
        }
        let strip = &mut vertices[first..];
        if !strip.is_empty() {
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = -lo;
            for v in strip.iter() {
                let p = Vec3::from_slice(v);
                lo = lo.min(p);
                hi = hi.max(p);
            }
            let centre = (lo + hi) * 0.5;
            let sphere = centre.extend(centre.distance(hi)).to_array();
            for v in strip { v[16..20].copy_from_slice(&sphere); }
        }
        Ok(())
    }
}

fn baseline(n: Vec3) -> Vec3 {
    if n.y.abs() < 0.5 { Vec3::Y.cross(n).normalize() }
    else { (Vec3::X - n*n.x).normalize() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // A tiny custom set exercises relative paths and aspect without decoding
    // four full-size atlases on each build.
    fn fixture() -> Result<(tempfile::TempDir, Plan)> {
        let dir = tempfile::tempdir()?;
        image::RgbaImage::new(40, 10).save(dir.path().join("map.png"))?;
        let plan = serde_json::from_value(json!({
            "version":1, "unit":1, "palette":{"stone":[1,1,1],"water":[0,0,1]},
            "models":{"fern":{"path":"fern.glb","solid":true}},
            "cracks":{"ivy":{"albedo":"map.png","normal":"map.png","height":"map.png","orm":"map.png",
                "lip":0,"tint":[1,0.8,0.7],"plants":{"every":1,"chance":1,"scale":[0.7,1.2],"models":["fern"]}}},
            "surfaces":{"stone":{"albedo":"map.png"},"water":{"albedo":"map.png","water":{}}},
            "steps":[{"op":"add","min":[0,0,0],"max":[22,1,20],"paint":"stone"}]
        }))?;
        Ok((dir, plan))
    }

    fn build(p: &Plan, dir: &Path) -> Result<Cracks> {
        Cracks::build(p, &p.build().map_err(anyhow::Error::msg)?, dir, None)
    }

    #[test]
    fn chunk_submission_rejects_behind_side_and_distant_strips() -> Result<()> {
        let (dir, mut p) = fixture()?;
        p.steps[0] = serde_json::from_value(json!(
            {"op":"add","min":[0,0,0],"max":[22,1,60],"paint":"stone"}
        ))?;
        for (id,x,z) in [("behind",10,2),("near",10,9),("next",10,15),("side",19,10),("far",10,47)] {
            p.steps.push(serde_json::from_value(json!(
                {"op":"mark","kind":"crack:ivy","id":id,"at":[x,1,z]}
            ))?);
        }
        let sight = Sight { eye: vec3(10.,1.25,6.), forward: Vec3::Z };
        let mut models = Models::default();
        assert_eq!(models.crack_draws(sight), (0, 0));
        models.cracks = build(&p, dir.path())?;
        let atlas = &models.cracks.atlases["ivy"];
        let mut shown = vec![];
        atlas.chunks.submit(sight.eye, sight.view_projection(Sight::REACH), |range| {
            shown.extend_from_slice(&atlas.vertices[range.start as usize..range.end as usize]);
        });
        let expected = atlas.vertices.iter().copied()
            .filter(|v| v[18] == 9. || v[18] == 15.).collect::<Vec<_>>();
        assert!(!expected.is_empty());
        assert_eq!(shown, expected);
        // Two adjacent visible cells share one call.
        assert_eq!(models.crack_draws(sight), (1, expected.len()/3));
        let high = Sight { eye: vec3(10.,48.,0.), forward: vec3(0.,-1.,0.2).normalize() };
        assert_eq!(models.crack_draws(high), (0, 0));
        Ok(())
    }

    #[test]
    fn long_strip_keeps_a_common_sphere_and_uses_actual_bounds() -> Result<()> {
        let (dir, mut p) = fixture()?;
        p.steps.extend(serde_json::from_value::<Vec<gw_assets::blockout::Step>>(json!([
            {"op":"mark","kind":"crack:ivy","id":"split","at":[1,1,10],"width":0.35},
            {"op":"mark","kind":"crack:ivy","id":"split.p.1","at":[21,1,10]}
        ]))?);
        let mut models = Models::default();
        models.cracks = build(&p, dir.path())?;
        let v = &models.cracks.atlases["ivy"].vertices;
        for vertex in v {
            assert_eq!(vertex[16..], v[0][16..]);
            assert_eq!(vertex[20], 0.35);
            let centre = Vec3::from_slice(&vertex[16..]);
            assert!(centre.distance(Vec3::from_slice(vertex)) <= vertex[19]+1e-5);
        }
        // Only the very end is both in range and inside the frustum.
        let sight = Sight { eye: vec3(-38.,1.5,10.), forward: Vec3::X };
        assert_eq!(models.crack_draws(sight), (1, v.len()/3));
        let side = Sight { eye: vec3(1.,1.5,9.), forward: Vec3::Z };
        assert_eq!(models.crack_draws(side), (1, v.len()/3));
        Ok(())
    }

    #[test]
    fn hand_strip_turn_and_plants_follow_the_line() -> Result<()> {
        let (dir, mut p) = fixture()?;
        let dir = dir.path();
        p.steps.extend(serde_json::from_value::<Vec<gw_assets::blockout::Step>>(json!([
            {"op":"mark","kind":"crack:ivy","id":"line","at":[1,1,10]},
            {"op":"mark","kind":"crack:ivy","id":"line.p.1","at":[21,1,10]}
        ]))?);
        let c = build(&p, dir)?;
        assert_eq!(c.plants["fern"].len(), 20);
        for plant in &c.plants["fern"] {
            let a = plant.at;
            let root = Vec3::from(a.translation);
            assert!((root.y-1.).abs() < 1e-5 && (root.z-10.).abs() < 1e-5);
            let x = a.transform_vector3(Vec3::X);
            assert!(x.normalize().x > 0.99 && (0.7..=1.2).contains(&x.length()));
            assert!(a.transform_vector3(Vec3::Y).normalize().y > 0.999);
        }
        fn growth(p: &mut Plan) -> &mut gw_assets::blockout::CrackPlants {
            p.cracks.get_mut("ivy").unwrap().plants.as_mut().unwrap()
        }
        growth(&mut p).every = 2.;
        assert_eq!(build(&p, dir)?.plants["fern"].len(), 10);
        growth(&mut p).chance = 0.;
        assert!(build(&p, dir)?.plants.is_empty());
        p.steps.truncate(1);
        p.steps.push(serde_json::from_value(json!({"op":"mark","kind":"crack:ivy","id":"one","at":[6,1,5],"turn":1}))?);
        let one = build(&p, dir)?;
        let vertices = &one.atlases["ivy"].vertices;
        assert!(!vertices.is_empty());
        for v in vertices {
            assert!((v[2] - (5.5-v[9])).abs() < 1e-4);
            assert!((v[1]-1.002).abs() < 1e-5);
            assert_eq!(v[11..15], [1.,0.8,0.7,0.]);
        }
        p.cracks_on = Some(false);
        assert!(build(&p, dir)?.atlases.is_empty());
        Ok(())
    }

    #[test]
    fn ceiling_growth_is_instanced_without_collision_and_switch_skips_loading() -> Result<()> {
        let (dir, mut p) = fixture()?;
        let dir = dir.path();
        p.palette.insert("ceiling".into(), [1.; 3]);
        p.steps.extend(serde_json::from_value::<Vec<gw_assets::blockout::Step>>(json!([
            {"op":"add","min":[0,4,0],"max":[22,5,20],"paint":"ceiling"},
            {"op":"mark","kind":"crack:ivy","id":"ceiling-gap","at":[1,4,3],"snap":"ceiling"},
            {"op":"mark","kind":"crack:ivy","id":"ceiling-gap.p.1","at":[5,4,3],"snap":"ceiling"}
        ]))?);
        let path = dir.join("test.plan.json");
        std::fs::write(&path, serde_json::to_vec(&p)?)?;
        assert!(read_with_cracks(&path, false)?.models.kinds.is_empty());
        let error = read(&path).err().unwrap();
        assert!(error.to_string().contains("fern"));
        std::fs::write(dir.join("fern.glb"), include_bytes!("../../bin/room/archive.glb"))?;
        let loaded = read(&path)?;
        let models = loaded.models;
        assert_eq!(models.kinds.len(), 1);
        assert!(models.placed.is_empty());
        assert_eq!(models.solids().count(), 0);
        assert_eq!(models.plant_positions().count(), 4);
        for plant in &models.cracks.plants["fern"] {
            assert!(plant.ceiling && plant.at.transform_vector3(Vec3::Y).y < 0.);
        }
        // A skinned plant uses the same affine placements.
        std::fs::write(dir.join("fern.glb"), include_bytes!("../../../../../crates/gw/templates/forest/fox.glb"))?;
        let skinned = read(&path)?.models;
        assert!(matches!(skinned.kinds[0].model, Shape::Skinned { .. }));
        assert_eq!(skinned.plant_positions().count(), 4);
        Ok(())
    }

    #[test]
    fn seeded_density_doorway_water_and_layer_multiplier() -> Result<()> {
        let (dir, mut p) = fixture()?;
        let dir = dir.path();
        p.steps = serde_json::from_value(json!([
            {"op":"add","min":[0,0,0],"max":[20,10,1],"paint":"stone"},
            {"op":"cut","min":[8,0,0],"max":[12,5,1]},
            {"op":"add","min":[0,0,1],"max":[20,1,12],"paint":"water"},
            {"op":"mark","kind":"crack:ivy","id":"pool","at":[4,1,5]}
        ]))?;
        p.surfaces.get_mut("stone").unwrap().layers = serde_json::from_value(json!([
            {"cracks":1,"styles":["ivy"],"on":"walls","width":[0.4,0.6],"seed":42,"plants":0}
        ]))?;
        let first = build(&p, dir)?;
        let second = build(&p, dir)?;
        assert!(first.plants.is_empty());
        let v = &first.atlases["ivy"].vertices;
        assert_eq!(v, &second.atlases["ivy"].vertices);
        // Two sides minus door, ends and reveals, minus the bottom 16 m²
        // of the front side in contact with the water solid.
        let area = 2 * (200 - 20) + 20 + 10 - 16;
        assert!(first.count.abs_diff(area) < 6, "{} splits on {area} m²", first.count);
        for a in v {
            assert!(a[1].abs() <= 10.001 && a[2] <= 1.003);
            if a[5].abs() > 0.99 && a[1] < 4.999 {
                assert!(a[0] <= 8.001 || a[0] >= 11.999);
            }
        }
        let Layer::Cracks(l) = &mut p.surfaces.get_mut("stone").unwrap().layers[0] else { unreachable!() };
        l.seed = Some(56);
        l.plants = Some(1.);
        let changed = build(&p, dir)?;
        assert_ne!(&changed.atlases["ivy"].vertices, v);
        assert!(changed.plants["fern"].len() > 100);
        for plant in &changed.plants["fern"] {
            let a = plant.at;
            assert!(a.transform_vector3(Vec3::Y).y.abs() < 1e-5);
        }
        Ok(())
    }
}
