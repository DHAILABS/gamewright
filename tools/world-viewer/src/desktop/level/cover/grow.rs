//! Placement never depends on the camera, traversal order, or adjacent tile residency.
use super::*;
use gw_assets::blockout::{CoverData, CoverRule, TerrainData};

pub(super) const TILE: i32 = 16;
pub(super) type Tile = (i32,i32);

fn hash(mut v: u32) -> u32 {
    v = (v ^ (v >> 16)).wrapping_mul(0x7feb352d);
    v = (v ^ (v >> 15)).wrapping_mul(0x846ca68b);
    v ^ (v >> 16)
}

fn key(seed: u32, x: i32, z: i32) -> u32 {
    hash(seed ^ hash(x as u32).rotate_left(13) ^ (z as u32).wrapping_mul(0x9e3779b9))
}

fn rand(seed: u32, stream: u32) -> f32 {
    (hash(seed ^ stream.wrapping_mul(0x85ebca6b)) >> 8) as f32 / 16777216.
}

fn noise(seed: u32, p: Vec2) -> f32 {
    let ij = p.floor().as_ivec2();
    let f = p - p.floor();
    let t = f*f*(Vec2::splat(3.) - 2.*f);
    let v = |x,z| rand(key(seed,ij.x.wrapping_add(x),ij.y.wrapping_add(z)),0);
    let a = v(0,0)*(1.-t.x) + v(1,0)*t.x;
    let b = v(0,1)*(1.-t.x) + v(1,1)*t.x;
    a*(1.-t.y) + b*t.y
}

// An elongated drift with a finer, differently oriented broken edge.
fn patch(seed: u32, p: Vec2, size: f32) -> f32 {
    let uv = vec2(0.8*p.x+0.6*p.y,0.8*p.y-0.6*p.x) / size;
    let run = noise(seed,uv*vec2(0.72,1.4));
    let bed = noise(!seed,p*(4./size));
    0.75*run+0.25*bed
}

// Approximate inverse CDF of the two smooth value fields mixed 3:1.
// A plain threshold on value noise would make fill=0.2 nearly barren.
fn threshold(fill: f32) -> f32 {
    const Q: [f32;21] = [0.,0.223,0.274,0.312,0.345,0.374,0.401,0.427,0.452,0.476,
        0.5,0.524,0.548,0.573,0.599,0.626,0.655,0.688,0.726,0.777,1.];
    let x = fill*20.;
    let i = (x as usize).min(19);
    Q[i]+(Q[i+1]-Q[i])*(x-i as f32)
}

// Exact distance between grid samples. Horizontal runs give squared X
// distance. For each column take the lower envelope of the parabolas
// dx² + (z-row)², appending and removing each source row at most once.
pub(super) fn water_distances(t: &TerrainData) -> Vec<f32> {
    let (w,h) = (t.ground.width,t.ground.depth);
    let mut d = vec![f32::INFINITY;w*h];
    for (z,row) in d.chunks_exact_mut(w).enumerate() {
        let mut dx = f32::INFINITY;
        for (x,v) in row.iter_mut().enumerate() {
            dx = if t.water_level(z*w+x).is_some() { 0. } else { dx+1. };
            *v = dx;
        }
        dx = f32::INFINITY;
        for v in row.iter_mut().rev() {
            dx = v.min(dx+1.);
            *v = dx*dx;
        }
    }
    let mut hull: Vec<(usize,f64,f64)> = Vec::new();
    for x in 0..w {
        hull.clear();
        for z in 0..h {
            let dx2 = d[z*w+x] as f64;
            if !dx2.is_finite() { continue; }
            let mut start = f64::NEG_INFINITY;
            while let Some(&(k,v,from)) = hull.last() {
                let at = (dx2-v)/(2.*(z-k) as f64) + (k+z) as f64*0.5;
                if at > from { start = at; break; }
                hull.pop();
            }
            hull.push((z,dx2,start));
        }
        if hull.is_empty() { continue; }
        let mut i = 0;
        for z in 0..h {
            while i+1<hull.len() && hull[i+1].2 <= z as f64 { i+=1; }
            let (row,dx2,_) = hull[i];
            d[z*w+x] = (dx2 + (row.abs_diff(z) as f64).powi(2)).sqrt() as f32;
        }
    }
    d
}

pub(super) struct Filter {
    seed: u32,
    materials: u8,
    threshold: f32,
    mask: Vec<u8>,
    weights: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Candidate {
    point: Vec3,
    normal: Vec3,
    seed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Root {
    pub model: usize,
    pub data: [f32;16],
}

// Use the same NW–SE split and the same displaced corners as the draw
// mesh. A displaced lip can leave a raw grid point outside its own top.
// Drop that point instead of borrowing an adjacent tread or cleared cell.
fn sample(top: [Vec3;4], p: Vec2) -> Option<(f32,Vec3)> {
    let a = top[0];
    let q = p-a.xz();
    for (b,c) in [(top[1],top[2]),(top[2],top[3])] {
        let (u,v) = (b-a,c-a);
        let n = u.cross(v);
        if n.y<=0. { continue; }
        let s = v.xz().perp_dot(q)/n.y;
        let t = q.perp_dot(u.xz())/n.y;
        if s>=0. && t>=0. && s+t<=1. {
            return Some((a.y + u.y*s + v.y*t,n.normalize()));
        }
    }
    None
}

// Reuse the same drawn triangles for placement and the contact bake.
pub(super) struct Surface {
    land: [Vec3;4],
    sheet: Option<[Vec3;4]>,
}

impl Surface {
    pub(super) fn new(t: &TerrainData, x: usize, z: usize) -> Self {
        let mut land = None;
        let mut sheet = None;
        terrain::faces(t,x,z,|q,layers| {
            if land.is_none() { land=Some(q); }
            else if layers[0]<0. { sheet=Some(q); }
        });
        Self { land: land.unwrap(), sheet }
    }

    pub(super) fn root(&self, r: &CoverRule, p: Vec2) -> Option<(f32,Vec3)> {
        let (y,normal) = sample(self.land,p)?;
        let slope = normal.y.clamp(0.,1.).acos().to_degrees();
        if slope<r.slope[0] || slope>r.slope[1]
            || r.height.is_some_and(|[a,b]| y<a || y>b)
            || (r.water.is_none_or(|w| w[0]>0.) &&
                self.sheet.and_then(|q| sample(q,p)).is_some_and(|(level,_)| level>y))
        { return None; }
        Some((y,normal))
    }
}

impl Filter {
    pub(super) fn new(data: &CoverData, index: usize) -> Result<Self> {
        let r = &data.spec.rules[index];
        let seed = r.id.bytes().fold(hash(data.spec.seed),|s,b|hash(s^b as u32));
        let mut materials = 0;
        for (i,name) in data.materials.iter().enumerate() {
            if r.on.contains(name) { materials |= 1 << i; }
        }
        let mask = if let Some(path) = &data.masks[index] {
            let img = image::open(path).with_context(||format!("Cover mask {}",path.display()))?;
            img.into_luma8().into_raw()
        } else { vec![] };
        let mut total = 0.;
        let weights = r.models.values().map(|w| { total+=w; total }).collect();
        Ok(Self { seed, materials, threshold: threshold(r.clumps.fill), mask, weights })
    }

    pub(super) fn chance(&self, t: &TerrainData, r: &CoverRule, water: &[f32], i: usize) -> f32 {
        let g = &t.ground;
        let data = t.cover.as_ref().unwrap();
        if self.materials & (1<<t.regions[i]) == 0 || t.hole(i)
            || data.clear.get(i) == Some(&1)
            || (g.walkable(i) && t.bed(i)<g.height_mm[i])
            || r.water.is_some_and(|[a,b]| water[i]<a || water[i]>b)
        { return 0.; }
        self.mask.get(i).copied().unwrap_or(255) as f32 / 255.
    }

    pub(super) fn in_bed(&self, r: &CoverRule, p: Vec2) -> bool {
        patch(self.seed,p,r.clumps.size) < self.threshold
    }

    fn cell(&self, t: &TerrainData, r: &CoverRule, water: &[f32], i: usize,
            out: &mut Vec<Candidate>) {
        let g = &t.ground;
        let chance = self.chance(t,r,water,i);
        if chance == 0. { return; }
        let (x,z) = (i%g.width,i/g.width);
        let cell = vec2(g.origin[0] as f32+x as f32,g.origin[1] as f32+z as f32);
        let base = key(self.seed,cell.x as i32,cell.y as i32);
        let mut surface = None;
        for k in 0..r.density.ceil() as u32 {
            let seed = hash(base ^ k.wrapping_mul(0x9e3779b9));
            if rand(seed,1) >= (r.density-k as f32).min(1.)*chance { continue; }
            let p = cell + vec2(rand(seed,2),rand(seed,3));
            if g.index(p.x,p.y)!=Some(i) { continue; }
            if !self.in_bed(r,p) { continue; }
            let ground = surface.get_or_insert_with(|| Surface::new(t,x,z));
            let Some((y,normal)) = ground.root(r,p) else { continue; };
            out.push(Candidate { point: vec3(p.x,y,p.y),normal,seed });
        }
    }

    pub(super) fn tile(&self, t: &TerrainData, r: &CoverRule, water: &[f32],
                       tile: Tile, colours: &Colours) -> Vec<Root> {
        let g = &t.ground;
        let (x,z) = (tile.0*TILE,tile.1*TILE);
        let apron = r.spacing.ceil().min(g.width.max(g.depth) as f32) as i32;
        let mut candidates = vec![];
        for row in (z-apron).max(0)..(z+TILE+apron).min(g.depth as i32) {
            for col in (x-apron).max(0)..(x+TILE+apron).min(g.width as i32) {
                self.cell(t,r,water,row as usize*g.width+col as usize,&mut candidates);
            }
        }
        // Matérn type II. A lower priority value owns the exclusion disc.
        // Compare to *all* candidates, including the apron, so decisions
        // never propagate through chains into another tile.
        let origin = vec2(g.origin[0] as f32+x as f32,g.origin[1] as f32+z as f32);
        // Dense tiles can have thousands of candidates. A flat linked
        // grid avoids a heap allocation per occupied bin and nine hash
        // lookups per candidate. Keep one border bin for each apron.
        if candidates.is_empty() { return vec![]; }
        let width = r.spacing.max(0.125);
        let stride = (TILE as f32/width).ceil() as usize+3;
        let bin = |c: &Candidate| {
            let ij = ((c.point.xz()-origin)/width).floor()+Vec2::ONE;
            let index = |x:f32| (x as usize).min(stride-1);
            index(ij.y)*stride+index(ij.x)
        };
        let mut heads = vec![];
        let mut next = vec![];
        if r.spacing>0. {
            heads.resize(stride*stride,usize::MAX);
            next.reserve(candidates.len());
            for (i,c) in candidates.iter().enumerate() {
                next.push(std::mem::replace(&mut heads[bin(c)],i));
            }
        }
        let mut roots = vec![];
        'points: for (i,c) in candidates.iter().enumerate() {
            let p = c.point.xz()-origin;
            if p.min_element()<0. || p.max_element()>=TILE as f32 { continue; }
            if r.spacing>0. {
                let centre = bin(c);
                for row in [centre-stride,centre,centre+stride] {
                    for &head in &heads[row-1..=row+1] {
                        let mut j = head;
                        while j!=usize::MAX {
                            let other = &candidates[j];
                            if (other.seed,j)<(c.seed,i)
                                && other.point.xz().distance_squared(c.point.xz())<r.spacing*r.spacing
                            { continue 'points; }
                            j = next[j];
                        }
                    }
                }
            }
            let f = |k| rand(c.seed,k);
            let scale = r.scale[0] + f(4)*(r.scale[1]-r.scale[0]);
            let normal = Vec3::Y.lerp(c.normal,r.tilt).normalize();
            let q = Quat::from_rotation_arc(Vec3::Y,normal) *
                Quat::from_rotation_y(f(5)*std::f32::consts::TAU);
            let hue = (f(6)*2.-1.)*r.tint*0.55;
            let v = 1.+(f(7)*2.-1.)*r.tint;
            let [a,b,d] = (v*vec3(1.+hue,1.-0.25*hue,1.-hue)).to_array();
            let [red,green,blue] = colours.at(t,c.point.xz());
            let choice = f(8)*self.weights.last().unwrap();
            let model = self.weights.partition_point(|&w| w<=choice).min(self.weights.len()-1);
            let [x,y,z] = c.point.to_array();
            // Plant meshes store normalized height per corner. Reuse the
            // old inverse-height slot for the actual ground normal (before
            // tilt), two 12-bit coordinates exactly representable in f32.
            let encode = |v:f32| ((v+1.)*2047.).round();
            let up = encode(c.normal.x) + 4096.*encode(c.normal.z);
            let data = [x,y,z,scale,q.x,q.y,q.z,q.w,red,green,blue,up,f(9),a,b,d];
            roots.push(Root { model, data });
        }
        roots
    }
}

#[test]
fn cover_beds_have_gaps_and_correlated_neighbours() {
    // Sample one species without masks or terrain filters. Compare a
    // one-metre neighbour with another at twice the broad field scale.
    let seed = b"tussock".iter().fold(hash(8554),|s,&b|hash(s^b as u32));
    for size in [12.,16.,20.] {
        for fill in [0.5,0.7] {
            let present = |p| patch(seed,p,size)<threshold(fill);
            let mut counts = [0;3];
            for x in -256..256 {
                for z in -256..256 {
                    let p = vec2(x as f32+0.5,z as f32+0.5);
                    let a = present(p);
                    counts[0] += a as usize;
                    counts[1] += (a!=present(p+Vec2::X)) as usize;
                    counts[2] += (a!=present(p+2.*size*Vec2::X)) as usize;
                }
            }
            let [grown,near,far] = counts.map(|n| n as f32/(512.*512.));
            eprintln!("tussock size={size} fill={fill} grown={grown:.3} edge1m={near:.3} edge2size={far:.3}");
            assert!((grown-fill).abs()<0.05);
            assert!(near>0.01 && near<far*0.35);
        }
    }
}
