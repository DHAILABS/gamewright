use super::*;
use gw_assets::{blockout::TerrainData, zone_ground::Ground as Grid};

mod rock;
pub use rock::stands_out as rock_stands_out;
#[cfg(test)]
mod submissions;

type Vertex = [f32; 9];

fn maps(t: &TerrainData) -> Result<[[Vec<u8>; 3]; 6]> {
    // The six materials share an array. Keep native 1K scans when supplied,
    // but don't quadruple the cost for levels made entirely from small tiles.
    let mut side = 512;
    for path in t.materials.iter().flat_map(|m| m.maps.iter().flatten().chain(m.height.iter())) {
        let (w,h) = image::ImageReader::open(path)
            .with_context(|| format!("Terrain material {}", path.display()))?
            .with_guessed_format()?.into_dimensions()?;
        if w.max(h)>512 { side = 1024; break; }
    }
    let mut maps: [[Vec<u8>; 3]; 6] = std::array::from_fn(|_| Default::default());
    for (i, set) in maps.iter_mut().enumerate() {
        let material = t.materials.get(i);
        for (j, channel) in set.iter_mut().enumerate() {
            let height = material.filter(|_| j==0).and_then(|m| m.height.as_ref());
            let mut pixels = if let Some(file) = material.and_then(|m| m.maps[j].as_ref()) {
                let bytes = std::fs::read(file).with_context(|| format!("Terrain material {}", file.display()))?;
                let reader = image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
                if reader.into_dimensions()? == (side, side) && height.is_none() {
                    *channel = bytes;
                    continue;
                }
                image::load_from_memory(&bytes)?
                    .resize_exact(side, side, image::imageops::FilterType::Triangle).into_rgba8()
            } else {
                let rgba = [[255; 4], [128, 128, 255, 255], [255, 230, 0, 255]][j];
                image::RgbaImage::from_pixel(side, side, image::Rgba(rgba))
            };
            // Opaque ground has a spare albedo lane. Mip generation already
            // treats it as linear, so the blend height costs no extra tap.
            if let Some(path) = height {
                let values = image::ImageReader::open(path)
                    .with_context(|| format!("Terrain height {}", path.display()))?
                    .with_guessed_format()?.decode()?
                    .resize_exact(side, side, image::imageops::FilterType::Triangle).into_luma8();
                for (pixel, h) in pixels.pixels_mut().zip(values.pixels()) {
                    pixel[3] = h[0];
                }
            }
            pixels.write_to(&mut std::io::Cursor::new(channel), image::ImageFormat::Png)?;
        }
    }
    Ok(maps)
}

pub(super) fn bounds(t: &TerrainData) -> (Vec3, Vec3) {
    let g = &t.ground;
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for (i, &h) in g.height_mm.iter().enumerate() {
        lo = lo.min(h.min(t.bed(i)) as f32 * 0.001);
        hi = hi.max(t.water_level(i).unwrap_or(t.bed(i) as i64).max(h as i64) as f32 * 0.001);
    }
    let [x, z] = g.origin.map(|v| v as f32);
    (vec3(x, lo, z), vec3(x + g.width as f32, hi, z + g.depth as f32))
}

// Upward winding, NW, SW, SE, NE. Extend the last sample to the outer rim.
fn samples(g: &Grid, i: usize) -> [usize; 4] {
    let east = usize::from(i % g.width + 1 < g.width);
    let south = if i / g.width + 1 < g.depth { g.width } else { 0 };
    [i, i+south, i+south+east, i+east]
}

// Ground v1 has no deck bit. A level dry tread above adjacent water
// ends at the cell edge. Look one sample back along the dry approach
// to distinguish a tread from a continuously rising bank.
fn tread(g: &Grid, dry: usize, wet: usize) -> bool {
    if g.water_mm[dry] != 0 || g.water_mm[wet] == 0 ||
        i64::from(g.height_mm[dry]) <= i64::from(g.height_mm[wet])+i64::from(g.water_mm[wet]) {
        return false;
    }
    let Some(back) = (2*dry).checked_sub(wet) else { return false; };
    back < g.height_mm.len() && (back % g.width).abs_diff(dry % g.width) <= 1
        && g.height_mm[back] == g.height_mm[dry] && g.water_mm[back] == 0
}

// Keep the NW sample exact. End a grade at a cut by extending the
// last sample on its own side. Only reach SE along uncut edges.
fn heights(t: &TerrainData, i: usize) -> [i32; 4] {
    let g = &t.ground;
    let ids = samples(g, i);
    let h = ids.map(|j| t.bed(j));
    let continuous = |u: usize, v: usize, a: i32, b: i32| {
        if t.hole(u) || t.hole(v) { return false; }
        // The height limit constrains feet. Inside a mass of blocked
        // rock the two samples belong to a single steep surface.
        if !g.walkable(u) && !g.walkable(v) { return true; }
        if a.abs_diff(b) > t.travel.step_mm { return false; }
        if t.scene.is_some() {
            // Never infer a tread on an explicitly authored bed, even
            // where its height coincides with the standing sample.
            return g.walkable(u)==g.walkable(v) || t.water_level(u).is_some()
                || t.water_level(v).is_some() || a!=g.height_mm[u] || b!=g.height_mm[v];
        }
        if g.water_mm[u]!=0 && g.water_mm[v]!=0 { return true; }
        g.walkable(u)==g.walkable(v) && !tread(g,u,v) && !tread(g,v,u)
    };
    let join = |a: usize,b: usize| continuous(ids[a],ids[b],h[a],h[b]);
    let south = join(0,1);
    let east = join(0,3);
    let se = if (south && join(1,2)) || (east && join(3,2)) { 2 }
        else if south { 1 } else if east { 3 } else { 0 };
    let mut result = [h[0], h[if south {1} else {0}], h[se], h[if east {3} else {0}]];
    if !g.walkable(i) {
        // All blocked cells sharing a rim corner must finish at the same
        // elevation there, including the two sides of a concave bend.
        for k in 1..4 {
            let j = ids[k];
            if !g.walkable(j) && !t.hole(j) { continue; }
            let west = if j%g.width>0 {j-1} else {j};
            let north = j.checked_sub(g.width).unwrap_or(j);
            if let Some(&r) = [west,north].iter().find(|&&r|
                !g.walkable(r) && !t.hole(r)) {
                result[k] = if continuous(r,j,t.bed(r),h[k]) { h[k] } else { t.bed(r) };
            }
        }
    }
    result
}

/// Standing height, independent of scene geometry. Coordinates are metres.
pub fn foot_height(g: &Grid, p: Vec2) -> Option<f32> {
    let i = g.standing_cell(p.x,p.y)?;
    Some(g.height_mm[i] as f32 / 1000.)
}

/// The height of a steep cell as drawn, for a body that goes down over it. None on every other
/// cell, and under a hill, where the ground drawn above the cell is the roof. The scene and the
/// grid round their heights apart by a millimetre.
pub fn steep_height(t: &TerrainData, at: Vec2) -> Option<f32> {
    let g = &t.ground;
    let i = g.surface_cell(at.x,at.y).filter(|&i| g.steep(i) && !t.hole(i) && t.bed(i).abs_diff(g.height_mm[i])<=1)?;
    let uv = at-cell_min(g,i);
    let h = heights(t,i).map(|h| h as f32*0.001);
    let (side,b,c) = if uv.x>uv.y { (h[3],uv.x,uv.y) } else { (h[1],uv.y,uv.x) };
    Some(h[0]*(1.-b) + side*(b-c) + h[2]*c)
}

/// Only the camera follows a grade. Use the drawn NW–SE triangles
/// where they carry feet. Never follow a separate bed or roof, or lean
/// into a blocked neighbour at the rim of a road.
pub fn walking_eye(t: Option<&TerrainData>, at: Vec2, feet: f32,
                   previous: Option<(Vec3,f32)>) -> f32 {
    let Some(t) = t else { return feet + EYE; };
    let g = &t.ground;
    let Some(i) = g.standing_cell(at.x,at.y) else { return feet + EYE; };
    let on_grade = |j: usize| g.walkable(j) && !t.hole(j) && t.bed(j)==g.height_mm[j];
    let mut target = feet + EYE;
    if on_grade(i) {
        let uv = at-cell_min(g,i);
        let ids = samples(g,i);
        let h = heights(t,i);
        let (a,b,c) = if uv.x>uv.y { (3,uv.x,uv.y) } else { (1,uv.y,uv.x) };
        let side = if on_grade(ids[a]) {h[a]} else {h[0]};
        let end = if on_grade(ids[2]) {h[2]} else {side};
        target = EYE + (h[0] as f32*(1.-b) + side as f32*(b-c) + end as f32*c)*0.001;
    }
    // Limit abrupt tread changes to 1.5 m in 0.2 s. Snap on spawn
    // and transfers so the camera cannot pass through a chamber roof.
    if let Some((eye,dt)) = previous
        && eye.xz().distance_squared(at)<=1. && (target-eye.y).abs()<=2. {
        let limit = 7.5*dt.max(0.);
        return target.clamp(eye.y-limit,eye.y+limit);
    }
    target
}

pub fn floor_at(t: Option<&TerrainData>, solids: &[Solid], p: Vec2, feet: f32) -> Option<f32> {
    match t {
        Some(t) => foot_height(&t.ground, p),
        None => ground(solids, p, feet),
    }
}

/// The floor at `p` nearest to the height `level`: the ground as it is drawn, or an upper floor.
pub fn floor_near(t: &TerrainData, p: Vec2, level: f32) -> Option<f32> {
    let g = &t.ground;
    let i = g.surface_cell(p.x,p.y)?;
    let ground = steep_height(t,p)
        .unwrap_or_else(|| walking_eye(Some(t),p,g.height_mm[i] as f32/1000.,None)-EYE);
    Some(g.slabs(i).filter(|s| s.stands).map(|s| s.surface_mm as f32/1000.)
        .fold(ground,|best,y| if (y-level).abs()<(best-level).abs() {y} else {best}))
}

pub fn step_on(t: Option<&TerrainData>, solids: &[Solid], at: Vec2, body: &mut Body,
               step: Vec2, dt: f32) -> Vec2 {
    walk_on(t,solids,at,body,step,dt,&mut 0.)
}

fn cell_min(g:&Grid, i:usize) -> Vec2 {
    vec2(g.origin[0] as f32+(i%g.width) as f32,g.origin[1] as f32+(i/g.width) as f32)
}

/// Trigger only on entering a new cell. Stop the move at the destination
/// so a large frame cannot skip an exit or bounce back along a link.
pub fn walk_on(t: Option<&TerrainData>, solids: &[Solid], mut at: Vec2, body: &mut Body,
               step: Vec2, dt: f32, yaw: &mut f32) -> Vec2 {
    let Some(t) = t else { return body.step(solids, at, step, dt); };
    let g = &t.ground;
    let Some(mut cell) = g.standing_cell(at.x,at.y) else { return at; };
    // Split the straight segment at actual grid lines. Equal crossing
    // times make one diagonal, never an arbitrary X-first detour.
    let start = at;
    let mut cuts = Vec::new();
    for (p,d,limit) in [(at.x,step.x,g.width),(at.y,step.y,g.depth)] {
        if d==0. { continue; }
        let mut line = if d>0. {p.floor()+1.} else {p.ceil()-1.};
        for _ in 0..=limit {
            if (line-p)/d >= 1. { break; }
            cuts.push((line-p)/d);
            line += d.signum();
        }
    }
    cuts.sort_unstable_by(f32::total_cmp);
    cuts.dedup();
    // The common case stays within a cell and needs no allocation.
    let mut last = 0.;
    let mut left = 1.;
    // The final point has its own boundary ownership, including when
    // wading consumes the frame exactly at an edge.
    let mut ends = cuts.into_iter().chain([1.]);
    loop {
        let next = if left>0. { ends.next() } else { None };
        let mid = next.map_or(at,|end| start + step*((last+end)*0.5));
        let Some(i) = g.standing_cell(mid.x,mid.y).filter(|&i|g.can_step(cell,i,t.travel)) else {
            // Stay on the last legal millimetre if the line itself is blocked.
            if g.standing_cell(at.x,at.y)!=Some(cell) {
                at = at.clamp(cell_min(g,cell),cell_min(g,cell)+Vec2::splat(0.999));
            }
            break;
        };
        if i!=cell && let Some(dest) = t.transfers.get(&i) {
            let pos = Vec3::from(dest.position).xz();
            body.feet = foot_height(g,pos).expect("validated link destination");
            body.fall = 0.;
            *yaw = -dest.angle();
            return pos;
        }
        cell = i;
        let Some(end) = next else { break; };
        // Spend the remaining frame time
        // at the pace of each piece, including the first wet one.
        let pace = g.pace_permille(i,t.travel) as f32 / 1000.;
        if end-last >= left*pace {
            at = start + step*(last+left*pace);
            left = 0.;
        } else {
            left -= (end-last)/pace;
            last = end;
            at = start + step*end;
        }
    }
    body.feet = g.height_mm[cell] as f32 / 1000.;
    body.fall = 0.;
    at
}

// A separate standing floor below an authored, closed hill is an
// interior. Decks have the opposite height ordering. Suppress only the
// outdoor terrain pass, including its water, for this camera.
pub fn inside(t: &TerrainData, eye: Vec3) -> bool {
    let g = &t.ground;
    t.scene.is_some() && g.standing_cell(eye.x,eye.z).is_some_and(|i| {
        !t.hole(i) && g.walkable(i) && t.bed(i)>g.height_mm[i]
            && eye.y < t.bed(i) as f32*0.001
    })
}

mod outline;

fn outline(t: &TerrainData, x: usize, z: usize) -> Vec3 {
    corner(t,x,z,true)
}

// Keep the quarter-metre chamfer at isolated bends, height-only ledges
// and short diagonals without enough context to fit a run.
fn corner(t: &TerrainData, x: usize, z: usize, smooth: bool) -> Vec3 {
    let g = &t.ground;
    let p = vec3(g.origin[0] as f32+x as f32,0.,g.origin[1] as f32+z as f32);
    if x==0 || z==0 || x>=g.width || z>=g.depth { return p; }
    let s = samples(g,(z-1)*g.width+x-1);
    let mask = s.map(|j| u8::from(g.walkable(j)));
    if mask==[0;4] || s.iter().any(|&j| t.hole(j)) { return p; }
    if smooth && mask!=[1;4] && let Some(shift)=outline::smooth(t,x,z) {
        return p+shift;
    }
    let h = s.map(|j| t.bed(j));
    for i in 0..4 {
        let (a,b,c) = ((i+1)%4,(i+2)%4,(i+3)%4);
        let bend = mask[i]!=mask[a] && mask[a]==mask[b] && mask[b]==mask[c];
        let ledge = h[i].abs_diff(h[a])>t.travel.step_mm && h[i].abs_diff(h[c])>t.travel.step_mm
            && h[a].abs_diff(h[b])<=t.travel.step_mm && h[b].abs_diff(h[c])<=t.travel.step_mm;
        if bend || ledge {
            return p+vec3(if i<2 {-0.25} else {0.25},0.,if i==1 || i==2 {0.25} else {-0.25});
        }
    }
    p
}

// One source for uploads and exact ray tests. Only the east and south
// joins belong to this cell, even on a page boundary.
pub(in crate::desktop) fn faces(t: &TerrainData, x: usize, z: usize,
                                mut emit: impl FnMut([Vec3;4], [f32;4])) {
    let g = &t.ground;
    let i = z*g.width+x;
    if t.hole(i) { return; }
    let ids = samples(g,i);
    let h = heights(t,i);
    let corners = [(x,z),(x,z+1),(x+1,z+1),(x+1,z)];
    let points = std::array::from_fn(|k| {
        let (x,z) = corners[k];
        outline(t,x,z)+Vec3::Y*(h[k] as f32*0.001)
    });
    emit(points, [t.regions[i] as f32;4]);
    for (j,a,b,c,d) in [(ids[3],3,2,0,1),(ids[1],2,1,3,0)] {
        if j == i || t.hole(j) { continue; }
        let other = heights(t,j);
        if h[a]==other[c] && h[b]==other[d] { continue; }
        let layer = [t.cliff.unwrap_or(t.regions[if h[0]>=other[0] {i} else {j}]) as f32;4];
        let (p,q) = (points[a],points[b]);
        let (mut r,mut s) = (q,p);
        r.y = other[d] as f32*0.001;
        s.y = other[c] as f32*0.001;
        if (p.y-s.y)*(q.y-r.y) < 0. {
            // Join the two triangles at the actual meeting of the edges.
            let meet = p.lerp(q,(p.y-s.y)/((p.y-s.y)-(q.y-r.y)));
            emit([p,meet,s,s],layer);
            emit([meet,q,r,r],layer);
            continue;
        }
        emit([p,q,r,s],layer);
    }
    // Extend the sheet over shoreline triangles. The bed itself clips the
    // dry part. Use the common landscape water material, including depth.
    let levels = ids.map(|j| t.water_level(j));
    if let Some(level) = levels.into_iter().flatten().next() {
        let mut sheet = points;
        let layers = std::array::from_fn(|k| {
            sheet[k].y = levels[k].unwrap_or(level) as f32*0.001;
            crate::landscape::water_layer(sheet[k].y-points[k].y)
        });
        if (0..4).any(|k| sheet[k].y>points[k].y) {
            emit(sheet,layers);
        }
    }
}

const PAGE: usize = 128;

#[derive(Default)]
pub(super) struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

// A smooth, repeatable displacement field in plan metres. Compute it
// during meshing so the shader never has to fetch the scene plane.
fn paint_noise(p: Vec2) -> Vec2 {
    let cell = p.floor().as_ivec2();
    let f = p-p.floor();
    let u = f*f*(Vec2::splat(3.)-2.*f);
    let hash = |dx: i32, dz: i32| {
        let mut v = (cell.x+dx) as u32 ^ ((cell.y+dz) as u32).wrapping_mul(0x9e3779b9);
        v = (v^(v>>16)).wrapping_mul(0x7feb352d);
        v = (v^(v>>15)).wrapping_mul(0x846ca68b);
        v ^= v>>16;
        vec2((v&65535) as f32,(v>>16) as f32)/32767.5-Vec2::ONE
    };
    hash(0,0).lerp(hash(1,0),u.x).lerp(hash(0,1).lerp(hash(1,1),u.x),u.y)
}

// Conservative footprint for a displaced tap. Don't jump a thin wall,
// hole or sealed lip even if the far side has the original height.
fn paint_connected(t: &TerrainData, i: usize, j: usize) -> bool {
    let g = &t.ground;
    let (x,z) = (i%g.width,i/g.width);
    let (u,v) = (j%g.width,j/g.width);
    let edge = |a: usize,b: usize| !g.walkable(i) ||
        t.bed(a).abs_diff(t.bed(b))<=t.travel.step_mm;
    for row in z.min(v)..=z.max(v) {
        for col in x.min(u)..=x.max(u) {
            let k = row*g.width+col;
            if t.hole(k) || g.walkable(k)!=g.walkable(i)
                || (col>x.min(u) && !edge(k,k-1))
                || (row>z.min(v) && !edge(k,k-g.width)) { return false; }
        }
    }
    true
}

// Four incident tops each contribute up to 63 per material. Three
// byte lanes per UV word remain exactly representable in an f32.
fn paint_cover(t: &TerrainData, i: usize) -> [u32;2] {
    let g = &t.ground;
    let local = t.regions[i] as usize;
    let mut cover = [0;2];
    if t.paint_warp==0. || t.materials.len()==1 {
        cover[local/3] = 63 << (local%3*8);
        return cover;
    }
    let p = cell_min(g,i)+Vec2::splat(0.5);
    let noise = paint_noise(p/9.)*0.78 + paint_noise(p/3.8)*0.22;
    let q = vec2((i%g.width) as f32,(i/g.width) as f32) + noise*t.paint_warp;
    let q = q.clamp(Vec2::ZERO,vec2((g.width-1) as f32,(g.depth-1) as f32));
    let f = q-q.floor();
    let ids = samples(g,q.y as usize*g.width+q.x as usize);
    let mut weights = [0_f32;6];
    for (j,w) in ids.into_iter().zip([(1.-f.x)*(1.-f.y),(1.-f.x)*f.y,f.x*f.y,f.x*(1.-f.y)]) {
        let tap = t.regions[j] as usize;
        if tap!=local && paint_connected(t,i,j) {
            // A bank can be walkable and still sit well above the track.
            // Don't drag its material metres across the level ground below.
            // Shared corners still blend the actual neighbours at the lip.
            let mut displaced = w;
            if t.vary.is_some() {
                let rise = t.bed(i).abs_diff(t.bed(j)) as f32;
                displaced *= ((200.-rise)/150.).clamp(0.,1.);
            }
            weights[tap] += displaced;
            weights[local] += w-displaced;
        } else {
            weights[local] += w;
        }
    }
    for (m,w) in weights.into_iter().enumerate() {
        cover[m/3] |= ((w*63.).round() as u32) << (m%3*8);
    }
    cover
}

#[derive(Default)]
struct Corner {
    normal: Vec3,
    // Even where their lips meet at the same elevation, keep the
    // paint on the standing and sealed sides of a wall separate.
    cover: [[u32;2];2],
}

fn pages(t: &TerrainData) -> impl Iterator<Item=Mesh> + '_ {
    let g = &t.ground;
    (0..g.depth).step_by(PAGE).flat_map(move |z0| {
        (0..g.width).step_by(PAGE).map(move |x0| {
            let mut mesh = Mesh::default();
            let mut shared = std::collections::HashMap::new();
            let x1 = (x0+PAGE).min(g.width);
            let z1 = (z0+PAGE).min(g.depth);
            // Average top normals only. Include a one-cell apron on each
            // page so duplicated boundary vertices receive identical light.
            let mut corners = HashMap::<[u32;3],Corner>::new();
            for z in z0.saturating_sub(1)..(z1+1).min(g.depth) {
                for x in x0.saturating_sub(1)..(x1+1).min(g.width) {
                    let mut first = true;
                    let mut bed = [0.; 4];
                    let side = usize::from(g.walkable(z*g.width+x));
                    faces(t,x,z,|points,layers| {
                        let top = std::mem::take(&mut first);
                        if top {
                            bed = points.map(|p| p.y);
                            let cover = paint_cover(t,z*g.width+x);
                            for p in points {
                                let v = corners.entry(p.to_array().map(f32::to_bits)).or_default();
                                v.cover[side][0] += cover[0];
                                v.cover[side][1] += cover[1];
                            }
                            for [a,b,c] in [[0,1,2],[0,2,3]] {
                                let n = (points[b]-points[a]).cross(points[c]-points[a]).normalize_or_zero();
                                for k in [a,b,c] {
                                    corners.get_mut(&points[k].to_array().map(f32::to_bits)).unwrap().normal += n;
                                }
                            }
                        }
                        if x<x0 || z<z0 || x>=x1 || z>=z1 { return; }
                        // Remove the top before zone simplification builds all four
                        // index ranges. Keep its rim weights and any water above it.
                        if top && rock::replaces(t,x,z) { return; }
                        let tag = if !top && layers[0]>=0. { rock::join_tag(t,z*g.width+x) } else { 0. };
                        let [a,b,c,d] = std::array::from_fn(|k| {
                            let p = points[k];
                            let layer = layers[k]+tag;
                            // Until normal resolution, 0 marks a wall or
                            // sheet and 1/2 select a top's paint weights.
                            let group = if top { side+1 } else { 0 };
                            // A sheet extends onto the dry bank. Keep the negative
                            // part of depth until interpolation so depth reaches
                            // zero exactly where the two triangles intersect.
                            let dry = if layer == -2. && t.environment.is_some() {
                                (p.y-bed[k]).min(0.)
                            } else { 0. };
                            let seam = if dry < 0. { dry.to_bits() as usize } else { group };
                            let key = ([p.x,p.y,p.z,layer].map(f32::to_bits),seam);
                            *shared.entry(key).or_insert_with(|| {
                                let id = mesh.vertices.len() as u32;
                                // Zone terrain reuses the tint lanes for top
                                // normals. Zero selects a hard face normal.
                                mesh.vertices.push([p.x,p.y,p.z,dry,group as f32,0.,layer,p.x,p.z]);
                                id
                            })
                        });
                        mesh.indices.extend([a,b,c,a,c,d]);
                    });
                }
            }
            for v in &mut mesh.vertices {
                if v[4]!=0. {
                    let corner = &corners[&[v[0],v[1],v[2]].map(f32::to_bits)];
                    let side = v[4] as usize - 1;
                    // Moving a corner onto a diagonal can stand a top triangle
                    // on edge. The shader reads a positive Y as "this is a top
                    // with paint". A level normal would lose the paint and
                    // show as plain white.
                    let mut n = corner.normal.normalize_or(Vec3::Y);
                    n.y = n.y.max(0.001);
                    v[3..6].copy_from_slice(&n.to_array());
                    // Closed tops carry paint in the two packed lanes. Reserve
                    // layer 6 for the shader's steep-face normal selection.
                    if side==0 { v[6]=6.; }
                    v[7..9].copy_from_slice(&corner.cover[side].map(|c|c as f32));
                }
            }
            mesh
        })
    })
}

pub(super) fn upload(r: &Renderer, land: &mut Landscape, level: &Level, progress: Option<&Progress>) {
    if let Some(t) = &level.terrain {
        if let Some(p) = progress {
            p.step("Meshing zone ground");
            p.total(t.ground.width.div_ceil(PAGE)*t.ground.depth.div_ceil(PAGE));
        }
        land.replace_pages(r,t,pages(t).map(|mesh| {
            if let Some(p) = progress { p.advance(1); }
            (mesh.vertices,mesh.indices)
        }));
        rock::upload(r,land,t);
    }
}

pub(super) fn has_water(level: &Level) -> bool {
    level.terrain.as_ref().is_some_and(|t| (0..t.regions.len()).any(|i| t.water_level(i).is_some()))
}

pub(super) fn prepare(level: &Level, low: Vec3, high: Vec3, progress: Option<&Progress>)
    -> Result<([[Vec<u8>; 3]; 6], Mesh)>
{
    if let Some(t) = &level.terrain {
        if let Some(p) = progress { p.step("Preparing ground materials"); }
        return Ok((maps(t)?, Mesh::default()));
    }
    let extent = (high - low).xz().max_element().max(20.);
    let centre = (low + high) * 0.5;
    let floor = Ground::Stone
        .floor(extent * 3., low.y - 0.5, [0.32, 0.33, 0.36])
        .map(|mut v| {
            v[0] += centre.x;
            v[2] += centre.z;
            v[7] = v[0];
            v[8] = v[2];
            v
        });
    Ok((super::super::maps()?, Mesh {
        vertices: floor.into(), indices: vec![0, 1, 2, 0, 2, 3],
    }))
}

const TERRAIN_NEAR: f32 = 0.2;

// Like Landscape::draw_view with no window target, --record keeps the
// design aspect ratio even when the recorded image has a different size.
#[cfg(test)]
pub(super) fn recording_projection(t: &TerrainData) -> glam::Mat4 {
    let size = crate::renderer::DESIGN_SIZE;
    glam::Mat4::perspective_rh(Sight::FOV_Y, size.x/size.y, TERRAIN_NEAR, t.distances[2])
}

pub(super) fn configure(land: &mut Landscape, level: &Level, low: Vec3, high: Vec3) {
    use crate::palette::Origin;
    land.tile_tints = [Vec3::ONE; 6];
    land.palette.horizon = crate::palette::Palette::default().horizon;
    if let Some(t) = &level.terrain {
        let mut sizes = [1.; 6];
        for (i, m) in t.materials.iter().enumerate() {
            sizes[i] = m.size;
            land.tile_tints[i] = m.tint.into();
        }
        land.terrain_sizes = Some(sizes);
        land.palette.haze.origin = Origin::Camera;
        if let Some(rgb) = t.haze_colour { land.palette.horizon = rgb.into(); }
        [land.palette.haze.near, land.palette.haze.far, land.draw_distance] = t.distances;
        land.near_distance = TERRAIN_NEAR;
    } else {
        let extent = (high-low).xz().max_element().max(20.);
        land.terrain_sizes = None;
        land.palette.haze.origin = Origin::Player;
        land.palette.haze.near = extent*1.5;
        land.palette.haze.far = extent*5.;
        land.draw_distance = (extent*4.).max(150.);
        land.near_distance = Sight::NEAR;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn patch(width: usize, heights: &[i32]) -> TerrainData {
        let n = heights.len();
        TerrainData {
            environment: None,
            cover: None,
            light: None,
            ground: Grid {
                width, depth: n / width, origin: [0,0],
                height_mm: heights.to_vec(), water_mm: vec![0;n], standable: vec![1;n], tops: None, upper: vec![],
            },
            vary: None, contact: None,
            rock: None,
            paint_warp: 0., travel: TravelParameters::NON_ZONE, transfers: Default::default(), scene: None, colour: None, haze_colour: None, regions: vec![0;n], materials: vec![], cliff: Some(1), distances: [40.,230.,240.],
        }
    }

    // A sealed mass above a diagonal, stepped standing edge. The chamfer
    // puts three corners of a sealed cell in one vertical plane.
    #[test]
    fn a_top_stood_on_edge_keeps_its_paint() {
        let heights: Vec<_> = (0..144).map(|i: i32| {
            let (x,z) = (i%12,i/12);
            if z>x {0} else {4000-90*x}
        }).collect();
        let mut t = patch(12,&heights);
        for i in 0..144 { t.ground.standable[i] = u8::from(i/12>i%12); }
        let mut upright = 0;
        for z in 0..12 {
            for x in 0..12 {
                let mut top = true;
                faces(&t,x,z,|p,_| {
                    if !std::mem::take(&mut top) { return; }
                    for [a,b,c] in [[0,1,2],[0,2,3]] {
                        let n = (p[b]-p[a]).cross(p[c]-p[a]);
                        upright += usize::from(n.length()>0.01 && n.normalize().y<0.001);
                    }
                });
            }
        }
        assert!(upright>0,"the fixture no longer stands a triangle on edge");
        for mesh in pages(&t) {
            for v in mesh.vertices.iter().filter(|v| v[6]==6.) {
                assert!(v[4]>0.,"{v:?}");
                assert!(v[7]+v[8]>0.,"{v:?}");
            }
        }
    }

    #[test]
    fn cliff_is_vertical_and_the_foot_and_crown_do_not_round_over() {
        let t = patch(2, &[0,450000,0,450000]);
        let m = pages(&t).next().unwrap();
        let mut area = 0.;
        for tri in m.indices.as_chunks::<3>().0 {
            let v = tri.map(|i| m.vertices[i as usize]);
            let [a,b,c] = v.map(|p| Vec3::from_slice(&p));
            let n = (b-a).cross(c-a);
            if n.y == 0. {
                assert!(v.iter().all(|p| p[0]==1. && p[6]==1.));
                area += n.length()*0.5;
            } else {
                assert!(n.y>0. && n.x==0. && n.z==0.);
            }
        }
        assert!((area-900.).abs()<0.01);
        for (x,h) in [(0.999,0.),(1.,450.)] {
            let p = vec2(x,0.7);
            assert!((floor_at(Some(&t),&[],p,0.).unwrap()-h).abs()<0.001);
        }
        let t = patch(2, &[450000,0,0,0]);
        let m = pages(&t).next().unwrap();
        assert!(m.vertices.iter().any(|v| v[0]==0.75 && v[2]==0.75 && v[6]==1.));
    }

    #[test]
    fn steep_rock_has_no_internal_joins_and_diagonal_lips_line_up() {
        let mut t = patch(6,&[0;36]);
        for i in 0..36 {
            t.ground.height_mm[i] = 4000*(i%6) as i32 + 3000*(i/6) as i32;
        }
        t.ground.standable.fill(0);
        let mesh = pages(&t).next().unwrap();
        assert_eq!(mesh.indices.len(),36*6);
        assert!(mesh.vertices.iter().all(|v| v[4]>0.));
        for i in 0..36 {
            if i%6<=i/6 {
                t.ground.standable[i]=1;
                t.ground.height_mm[i]=0;
            }
        }
        // The wall is the line x-z=0.5 for both lips, even though the
        // source mask alternates between horizontal and vertical edges.
        let mut walls = 0;
        for z in 1..4 {
            for x in [z,z+1] {
                faces(&t,x,z,|points,layers| {
                    if layers[0]==1. {
                        walls += 1;
                        for p in points { assert_eq!(p.x-p.z,0.5); }
                    }
                });
            }
        }
        assert_eq!(walls,6);
    }

    /// Steep ground (2) is drawn as closed ground (0) is: one surface, with no step in it.
    #[test]
    fn steep_ground_is_drawn_as_closed_ground_is() {
        let heights: Vec<_> = (0..36).map(|i: i32| 4000*(i%6).max(1)).collect();
        let drawn = |value: u8| {
            let mut t = patch(6,&heights);
            for i in 0..36 { if i%6>1 { t.ground.standable[i] = value; } }
            let mesh = pages(&t).next().unwrap();
            (t,mesh.vertices,mesh.indices)
        };
        let (closed,steep) = (drawn(0),drawn(2));
        assert_eq!((&closed.1,&closed.2),(&steep.1,&steep.2));
        // Between two samples the feet are on the slope, not on the cell's own height.
        assert!((steep_height(&steep.0,vec2(3.5,2.25)).unwrap()-14.).abs()<1e-3);
        assert!(steep_height(&closed.0,vec2(3.5,2.25)).is_none());
        assert!(steep_height(&steep.0,vec2(0.5,2.25)).is_none());
    }

    #[test]
    fn blocked_edges_stay_closed_up_to_wet_rims_and_holes() {
        // At SE the west side can meet the wet sample, the north cannot.
        // All three rock tops still need one common endpoint there.
        let mut t = patch(2,&[7000,3000,400,-100]);
        t.ground.standable = vec![0,0,0,1];
        t.scene = Some(gw_assets::blockout::SceneGrid {
            height_mm: t.ground.height_mm.clone(),
            water_level_mm: vec![i32::MIN,i32::MIN,i32::MIN,0],
            holes: vec![0;4],
        });
        for (hole,expected) in [(0,-100),(1,400)] {
            t.scene.as_mut().unwrap().holes[3] = hole;
            for (i,k) in [(0,2),(1,1),(2,3)] {
                assert_eq!(heights(&t,i)[k],expected);
            }
            let mut count = 0;
            faces(&t,0,0,|_,layers| if layers[0]>=0. {count+=1});
            assert_eq!(count,1);
        }
    }

    #[test]
    fn displaced_paint_keeps_the_bank_off_the_track() {
        let mut t = patch(12,&[0;144]);
        t.ground.origin = [-6,-6];
        t.paint_warp = 3.;
        t.vary = Some(Default::default());
        let i = 4*12+4;
        t.regions.fill(1);
        t.regions[i] = 0;
        assert_eq!(paint_cover(&t,i)[0],63<<8);
        for (height,expected) in [(50,0),(125,32),(200,63)] {
            t.ground.height_mm[i] = height;
            let packed = paint_cover(&t,i)[0];
            assert!((packed & 255).abs_diff(expected)<=1);
            assert!(((packed>>8)&255).abs_diff(63-expected)<=1);
        }
        t.vary = None;
        assert_eq!(paint_cover(&t,i)[0],63<<8);
    }

    #[test]
    fn displaced_paint_respects_walls_holes_and_page_seams() {
        let mut t = patch(PAGE+8,&vec![0;(PAGE+8)*16]);
        let n = t.regions.len();
        let width = t.ground.width;
        for j in 0..n { t.regions[j] = u8::from(j%width>=PAGE); }
        t.paint_warp = 3.;
        let original = t.regions.clone();
        assert!((0..n).any(|i| paint_cover(&t,i)[0] != 63 << (8*t.regions[i])));
        let mut meshes = pages(&t);
        let (a,b) = (meshes.next().unwrap(),meshes.next().unwrap());
        for p in a.vertices.iter().filter(|v|v[0]==PAGE as f32) {
            let q = b.vertices.iter().find(|v|v[..3]==p[..3]).unwrap();
            assert_eq!(p[7..9],q[7..9]);
        }
        drop(meshes);
        assert_eq!(t.regions,original);
        for j in (PAGE..n).step_by(width) { t.ground.height_mm[j] = 5000; }
        assert!(!(0..n).any(|i| paint_cover(&t,i)[0] != 63 << (8*t.regions[i])));
        t.ground.height_mm.fill(0);
        t.ground.standable[PAGE] = 0;
        assert!(!paint_connected(&t,PAGE-1,PAGE+1));
        let m = pages(&t).next().unwrap();
        let rim = m.vertices.iter().find(|p|p[0]==PAGE as f32 && p[2]==0.).unwrap();
        assert_eq!(rim[7],63.);
        t.ground.standable[PAGE] = 1;
        let mut holes = vec![0;n];
        holes[PAGE] = 1;
        t.scene = Some(gw_assets::blockout::SceneGrid {
            height_mm: vec![0;n], water_level_mm: vec![i32::MIN;n], holes,
        });
        assert!(!paint_connected(&t,PAGE-1,PAGE+1));
    }

    #[test]
    fn paint_shares_coverage_across_pages_but_not_cliff_lips() {
        let mut t = patch(PAGE+1,&vec![0;PAGE+1]);
        t.regions[PAGE]=5;
        for m in pages(&t) {
            let seam=m.vertices.iter().find(|v|v[0]==PAGE as f32).unwrap();
            assert_eq!(&seam[7..9],&[63.,63.*65536.]);
        }
        assert_eq!(t.regions[PAGE-1],0);
        t.ground.height_mm[PAGE]=4000;
        let m=pages(&t).next().unwrap();
        let rim=m.vertices.iter().find(|v|v[0]==PAGE as f32 && v[4]>0.).unwrap();
        assert_eq!(&rim[7..9],&[63.,0.]);
    }

    #[test]
    fn apron_lights_both_sides_of_page_seam_identically() {
        let width = PAGE+2;
        let mut t = patch(width,&vec![0;width*3]);
        for i in 0..width*3 {
            t.ground.height_mm[i] = if i%width==PAGE {500} else {0};
        }
        let mut mesh = pages(&t);
        let at_seam = |m:Mesh| *m.vertices.iter().find(|v|v[0]==PAGE as f32 && v[2]==1.).unwrap();
        let a = at_seam(mesh.next().unwrap());
        let b = at_seam(mesh.next().unwrap());
        assert_eq!(a,b);
        assert!(a[4]>0.999);
    }

    #[test]
    fn scene_overrides_tread_even_at_matching_heights() {
        let mut t = patch(3,&[350,350,-300]);
        t.ground.water_mm[2] = 300;
        t.scene = Some(gw_assets::blockout::SceneGrid {
            height_mm: t.ground.height_mm.clone(),
            water_level_mm: vec![i32::MIN,i32::MIN,0],
            holes: vec![0;3],
        });
        assert_eq!(foot_height(&t.ground,vec2(1.,0.)).map(|v|(1000.*v).round() as i32).unwrap(),350);
        assert_eq!(heights(&t,1)[3],-300);
        t.scene.as_mut().unwrap().height_mm[1] = -100;
        t.scene.as_mut().unwrap().water_level_mm[1] = 0;
        assert_eq!(heights(&t,1),[-100,-100,-300,-300]);
        assert!((foot_height(&t.ground,vec2(1.5,0.)).unwrap()-0.35).abs()<1e-5);
    }

    #[test]
    fn step_limit_in_both_directions_and_a_blocked_corner() {
        let mut t = patch(3, &[0,1500,3001,0,0,0]);
        t.ground.standable[3] = 0;
        let mut body = Body::default();
        let mut p = vec2(0.5,0.);
        p = step_on(Some(&t), &[], p, &mut body, Vec2::X, 0.2);
        assert!((body.feet-1.5).abs()<1e-5);
        p = step_on(Some(&t), &[], p, &mut body, Vec2::X, 0.2);
        assert!(p.x<2.);
        let mut body = Body {feet:3.001,fall:0.};
        p = step_on(Some(&t), &[], vec2(2.5,0.5), &mut body, -Vec2::X, 0.2);
        assert!(p.x>=2.);
        t.ground.standable[1] = 0;
        p = step_on(Some(&t), &[], vec2(0.5,0.5), &mut Body::default(), Vec2::ONE, 0.2);
        assert_eq!(p,vec2(1.5,1.5)); // both sides blocked, direct step is level
        assert!(floor_at(Some(&t),&[],vec2(0.5,1.1),0.).is_none());
        assert!(floor_at(Some(&t),&[],vec2(3.1,0.),0.).is_none());
    }

    #[test]
    fn water_and_collision_are_grid_only() {
        let mut t = patch(4, &[-500,-600,-601,350]);
        t.ground.water_mm = vec![500,600,601,0];
        t.ground.standable[2] = 0;
        let boxes = [Solid { lo:vec3(0.,-2.,0.), hi:vec3(4.,4.,1.) }];
        let mut body = Body::default();
        let p = step_on(Some(&t),&boxes,Vec2::ZERO,&mut body,3.*Vec2::X,0.2);
        assert!((p.x-1.35).abs()<0.001);
        t.travel.wade_permille = 250;
        let p = step_on(Some(&t),&boxes,Vec2::ZERO,&mut body,3.*Vec2::X,0.2);
        assert_eq!(p.x,0.75);
        assert!(floor_at(Some(&t),&boxes,vec2(2.1,0.),0.).is_none());
        assert_eq!(floor_at(Some(&t),&boxes,vec2(1.,0.),0.),Some(-0.6));
        t.scene = Some(gw_assets::blockout::SceneGrid {
            height_mm: vec![12000,0,-601,-500],
            water_level_mm: vec![i32::MIN,i32::MIN,0,0],
            holes: vec![0,1,0,0],
        });
        for (i,y) in [(0,-0.5),(1,-0.6),(3,0.35)] {
            assert!((foot_height(&t.ground,vec2(i as f32,0.)).unwrap()-y).abs()<0.001);
        }
        let m = pages(&t).next().unwrap();
        assert!(m.vertices.iter().any(|v| v[0]==0. && (v[1]-12.).abs()<0.001));
        assert!(m.vertices.iter().any(|v| v[0]==3. && v[1]==0. && v[6]==-2.5));
        faces(&t,1,0,|_,_| panic!("hole drew a face"));
        assert!(inside(&t,vec3(0.5,1.15,0.5)));
        assert!(!inside(&t,vec3(0.5,13.,0.5)));
        assert!(!inside(&t,vec3(3.5,2.,0.5)));
    }

    #[test]
    fn no_scene_draws_level_tread_and_feet_stay_on_cell() {
        let mut t = patch(3, &[350,350,-300]);
        t.ground.water_mm[2] = 300;
        let p = vec2(1.5,0.);
        assert!((foot_height(&t.ground,p).unwrap()-0.35).abs()<1e-5);
        assert_eq!(heights(&t,1)[3],350);
        t.ground.height_mm[0] = 700;
        assert_eq!(heights(&t,1)[3],-300);
        assert_eq!(foot_height(&t.ground,p),Some(0.35));
        let mut wet = false;
        faces(&t,1,0,|points,layers| {
            if layers[0]<=-2. {
                wet = true;
                assert!(points.iter().all(|p| p.y==0.));
                assert_eq!(layers[0],-2.);
                assert_eq!(layers[3],-2.3);
            }
        });
        assert!(wet);
    }

    #[test]
    fn outdoor_water_reaches_zero_depth_at_the_shore() {
        let mut t = patch(2, &[200,-600]);
        t.ground.water_mm[1] = 600;
        let depth = |t: &TerrainData, x: f32| {
            let mesh = pages(t).next().unwrap();
            let v = mesh.vertices.iter().find(|v| v[0]==x && v[6]<=-2.).unwrap();
            -2. - v[6] + v[3]
        };
        assert_eq!(depth(&t, 0.), 0.);
        t.environment = Some(Default::default());
        let dry = depth(&t, 0.);
        let wet = depth(&t, 1.);
        assert!((dry + 0.2).abs() < 1e-5);
        assert!((dry * 0.75 + wet * 0.25).abs() < 1e-5);
    }

    #[test]
    fn eye_climbs_both_triangles_without_cell_jumps() {
        let t = patch(3, &[0,420,840,100,620,1040]);
        for (x,z,h) in [(0.5,0.25,0.26),(0.25,0.5,0.18),(1.,0.25,0.47)] {
            let at = vec2(x,z);
            let feet = foot_height(&t.ground,at).unwrap();
            assert!((walking_eye(Some(&t),at,feet,None)-EYE-h).abs()<0.0001);
        }
        let mut eye = vec3(0.,EYE,0.);
        let mut body = Body::default();
        for _ in 0..40 {
            let at = step_on(Some(&t),&[],eye.xz(),&mut body,Vec2::X*0.05,0.02);
            let y = walking_eye(Some(&t),at,body.feet,Some((eye,0.02)));
            assert!((y-eye.y-0.021).abs()<0.0001);
            eye = vec3(at.x,y,at.y);
        }
    }

    #[test]
    fn standing_samples_have_no_interpolation() {
        let t = patch(2, &[0,500,1000,1200]);
        for (x,z,h) in [(0.5,0.5,0.),(1.,1.,1.2),(0.75,0.25,0.),
                        (0.25,0.75,0.),(0.,0.,0.),(1.9,0.,0.5)] {
            assert!((foot_height(&t.ground,vec2(x,z)).unwrap()-h).abs()<1e-5);
        }
    }
    #[test]
    fn walk_agreement_and_host_ref() -> Result<()> {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/assets/tests/data/walk-agreement");
        let path = dir.join("walk.plan.json");
        let data = std::fs::read(dir.join("walk.ground"))?;
        let read = |id| super::super::read_with_ground_and_travel(&path,&data,id,TravelParameters::NON_ZONE,None);
        assert!(read("wrong").is_err());
        assert!(super::super::read_with_ground(&path,&data,None).is_err());
        let place = read("walk-test")?;
        let t = place.level.terrain.as_deref().unwrap();
        let table: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.join("expected.json"))?)?;
        for row in table["feet"].as_array().unwrap() {
            let p = |k:usize| row["point"][k].as_f64().unwrap() as f32/1000.;
            let h = floor_at(Some(t),&[],vec2(p(0),p(1)),0.).unwrap();
            assert_eq!((h*1000.).round() as i64,row["height_mm"].as_i64().unwrap(),"{row}");
        }
        for (p,h) in [(vec2(1.5,0.5),0.35),(vec2(8.5,4.5),2.5)] {
            assert_eq!(walking_eye(Some(t),p,h,None),h+EYE);
        }
        let mut body = Body::default();
        let walk = |at,delta,body:&mut Body| step_on(Some(t),&[],at,body,delta,1.);
        // An X-first slice would hit the tall east cell. The south route works.
        assert_eq!(walk(vec2(0.5,2.5),Vec2::ONE,&mut body),vec2(1.5,3.5));
        assert_eq!(body.feet,2.);
        let stop = walk(vec2(3.5,2.5),Vec2::ONE,&mut body);
        assert!(stop.x<4. && stop.y<3.);
        let mixed = walk(vec2(3.5,2.5),vec2(-1.,1.),&mut body);
        assert!(mixed.x>=3. && mixed.y<3.); // blocked west, south too high
        assert_eq!(walk(vec2(6.5,2.5),Vec2::ONE,&mut body),vec2(7.5,3.5));
        assert_eq!(body.feet,1.5);
        assert_eq!(walk(vec2(8.5,4.5),Vec2::ZERO,&mut body),vec2(8.5,4.5));
        assert_eq!(body.feet,2.5);
        Ok(())
    }

    #[test]
    fn zone_lod_mesh() -> Result<()> {
        let tally=|t:&TerrainData,views:&mut [(Vec3,glam::Mat4,[usize;2])]| {
            let mut counts=[0usize;4];
            for page in pages(t) {
                let n=crate::landscape::zone::check_mesh(&page.vertices,&page.indices,views);
                for i in 0..4 {counts[i]+=n[i];}
            }
            counts
        };
        let mut t=patch(32,&[0;32*32]);
        let flat=tally(&t,&mut []);
        println!("Flat terrain triangles by level {flat:?}");
        assert!(flat.windows(2).all(|pair|pair[0]>pair[1]));
        for i in 0..32*32 {
            if i%32>i/64+6 {
                t.ground.standable[i]=0;
                t.ground.height_mm[i]=40000;
            }
        }
        tally(&t,&mut []);
        if let Some(path)=std::env::var_os("GW_ZONE_LOD_PLAN") {
            let place=super::super::read(Path::new(&path))?;
            let terrain=place.level.terrain.as_deref().unwrap();
            let mut views=vec![];
            if let Some(eyes)=std::env::var_os("GW_ZONE_LOD_EYES") {
                let data:Vec<serde_json::Value>=serde_json::from_slice(&std::fs::read(eyes)?)?;
                let projection=recording_projection(terrain);
                for item in data {
                    let at=item["at"].as_str().unwrap().split(',').map(str::parse::<f32>)
                        .collect::<std::result::Result<Vec<_>,_>>()?;
                    let eye=Vec3::from_slice(&at);
                    let dir=forward(at[3].to_radians(),at[4].to_radians());
                    views.push((eye,projection*glam::Mat4::look_to_rh(eye,dir,Vec3::Y),[0;2]));
                }
            }
            let counts=tally(terrain,&mut views);
            for (eye,_,[before,after]) in views {
                println!("Eye {eye:?} before occlusion: {before} -> {after} triangles");
                assert!(after<=before);
            }
            println!("Zone terrain triangles by level {counts:?}");
            assert!(counts.windows(2).all(|pair|pair[0]>=pair[1]));
        }
        Ok(())
    }

    #[test]
    fn ground_height_pack_preserves_resolution_and_linear_height() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let base = dir.path().join("stone.png");
        let height = dir.path().join("stone-height.png");
        image::RgbImage::from_pixel(1024,1024,image::Rgb([42,80,101])).save(&base)?;
        image::GrayImage::from_fn(1024,1024,|x,y| image::Luma([(x+y) as u8])).save(&height)?;
        let mut t = patch(1,&[0]);
        t.materials.push(gw_assets::blockout::TerrainMaterial {
            name: "stone".into(), tint: [1.;3], size: 2., maps: [Some(base),None,None], height: Some(height), depth: 0.04,
        });
        let sets = maps(&t)?;
        let packed = image::load_from_memory(&sets[0][0])?.into_rgba8();
        assert_eq!(packed.dimensions(),(1024,1024));
        assert_eq!(packed.get_pixel(80,70).0,[42,80,101,150]);
        let default = image::load_from_memory(&sets[5][2])?.into_rgba8();
        assert_eq!(default.dimensions(),packed.dimensions());
        Ok(())
    }

    #[test]
    fn projected_terrain_shader_is_valid() {
        let wgpu::ShaderSource::Wgsl(src) = crate::landscape::shader().source else { unreachable!() };
        let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
        use naga::valid::{Validator, ValidationFlags, Capabilities};
        Validator::new(ValidationFlags::all(),Capabilities::all()).validate(&module)
            .unwrap_or_else(|e| panic!("{}",e.emit_to_string(&src)));
    }

    /// Four samples change edges and nothing else: the ground's depth
    /// pyramid, mist and light shafts all read the depth of the scene.
    #[test]
    fn four_samples_smooth_a_zone_and_keep_the_rest() -> Result<()> {
        use crate::renderer::Edges;
        use gw_assets::blockout::{light::ZoneLight, environment::{Mist, Shaft}};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("zone.plan.json");
        std::fs::write(&path, r#"{
            "version":1,"unit":1,"palette":{"rock":[0.6,0.4,0.2]},
            "terrain":{"zone":"ridge","travel":"test","materials":["rock"]},"steps":[],
            "draw_distance":1000,"haze_start":120,"haze_full":900,"haze_colour":[0.4,0.5,0.6],
            "environment":{"sky":{"kind":"overcast"}}
        }"#)?;
        let mut bytes = b"GWGROUND".to_vec();
        for n in [1_i32,64,-128,-4,256,8,1000,0] { bytes.extend(n.to_le_bytes()); }
        bytes.resize(64,0);
        for i in 0..2048_i32 {
            let y = if i/256<4 {2000+i%256*100} else {0};
            bytes.extend(y.to_le_bytes());
        }
        bytes.resize(64+8*2048,0);
        bytes.extend([1;2048]);
        let place = super::super::read_with_ground_and_travel(&path,&bytes,"test",TravelParameters::NON_ZONE,None)?;
        let light = ZoneLight {
            sun: None, breaks: None, bake: false,
            shafts: vec![Shaft { at: [2.,9.,1.], toward: [0.,-1.,0.], radius: 1., length: 9., colour: [1.;3], strength: 3. }],
            mist: vec![Mist { line: vec![[-20.,1.],[20.,1.]], height: 4., thickness: 3., width: 4., density: 3., colour: [2.;3] }],
        };
        let picture = |edges,air:bool| -> Result<_> {
            let mut r = Renderer::headless()?;
            r.resize_frame(192,128);
            r.set_edges(edges);
            let mut stage = LevelStage::new(&mut r,&place.level,Quality::Low)?;
            if air { stage.land.install_daylight(&r,&place.level.terrain.as_ref().unwrap().ground,&light,None,None,None); }
            let sight = Sight { eye: vec3(0.,9.,30.), forward: forward(0.,-0.05) };
            for _ in 0..3 { stage.draw(&r,None,sight,0.,|_| {}); }
            Ok((r.readback()?,stage.land.terrain_submission()))
        };
        let differ = |a:&image::RgbaImage,b:&image::RgbaImage,by:u8| a.pixels().zip(b.pixels())
            .filter(|(a,b)|(0..3).any(|c|a[c].abs_diff(b[c])>by)).count();
        let (one,drawn) = picture(Edges::Off,true)?;
        let (four,same) = picture(Edges::Samples,true)?;
        assert_eq!(drawn,same);
        let air = differ(&one,&picture(Edges::Off,false)?.0,6);
        let same = differ(&four,&picture(Edges::Samples,false)?.0,6);
        assert!(air>500 && air.abs_diff(same)<air/5, "mist and shafts change {air} and {same}");
        let total = 192*128;
        let edges = differ(&one,&four,6);
        assert!((20..total/25).contains(&edges), "{edges} of {total} differ");
        Ok(())
    }

    /// Equal models drawn together, or each by itself after the test behind
    /// the ground, give the same picture. A ridge hides some of them.
    #[test]
    fn equal_models_drawn_together_keep_the_picture() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("zone.plan.json");
        std::fs::write(dir.path().join("box.glb"),include_bytes!("../../bin/room/archive.glb"))?;
        let mut steps = vec![];
        for x in 0..8 {
            for z in 0..4 {
                let z = if z<2 { 4+z*3 } else { 14+z*3 };
                steps.push(serde_json::json!({"op":"mark","kind":"model:box","at":[x*3-10,0,z]}));
            }
        }
        std::fs::write(&path, serde_json::json!({
            "version":1,"unit":1,"palette":{"rock":[0.6,0.4,0.2]},
            "terrain":{"zone":"ridge","travel":"test","materials":["rock"]},"steps":steps,
            "models":{"box":{"path":"box.glb","solid":false}},
            "draw_distance":1000,"haze_start":120,"haze_full":900,"haze_colour":[0.4,0.5,0.6],
            "environment":{"sky":{"kind":"overcast"}}
        }).to_string())?;
        let mut bytes = b"GWGROUND".to_vec();
        for n in [1_i32,64,-128,-4,256,32,1000,0] { bytes.extend(n.to_le_bytes()); }
        bytes.resize(64,0);
        for i in 0..256*32_i32 {
            let y: i32 = if (14..16).contains(&(i/256)) {4000} else {0};
            bytes.extend(y.to_le_bytes());
        }
        bytes.resize(64+8*256*32,0);
        bytes.extend([1;256*32]);
        let place = super::super::read_with_ground_and_travel(&path,&bytes,"test",TravelParameters::NON_ZONE,None)?;
        let mut r = Renderer::headless()?;
        r.resize_frame(320,200);
        let mut stage = LevelStage::new(&mut r,&place.level,Quality::Low)?;
        stage.set_models(&r,&place.models)?;
        let sight = Sight { eye: vec3(0.,2.,27.), forward: forward(0.,0.) };
        let mut picture = |limit| -> Result<_> {
            stage.land.model_batches = Some(limit);
            for _ in 0..3 { stage.draw(&r,None,sight,0.,|_| {}); }
            let stats = stage.model_stats();
            Ok((r.readback()?,stats.models_sent,stats.model_draws,stage.land.terrain_submission().1))
        };
        let (single,sent,many,tested) = picture(0)?;
        let (joined,same,few,_) = picture(u32::MAX)?;
        assert_eq!(sent,same);
        assert!(sent>8,"only {sent} models in view");
        assert!(single==joined,"the picture changed");
        // A card without indirect draws has always drawn them together.
        if tested { assert!(many>=sent && few<many/4,"{many} draws became {few}"); }
        // The small programs of `lean-models` come later and change nothing.
        stage.land.finish_programs();
        assert!(!stage.land.programs_pending());
        for _ in 0..2 { stage.draw(&r,None,sight,0.,|_| {}); }
        let small = r.readback()?;
        let far = joined.pixels().zip(small.pixels()).filter(|(a,b)| (0..3).any(|k| a.0[k].abs_diff(b.0[k])>2)).count();
        assert!(far<=6,"{far} pixels changed with the small programs");
        Ok(())
    }

    /// Names, bars and signs over heads are drawn after the filter.
    #[test]
    fn what_is_written_over_a_scene_stays_sharp() -> Result<()> {
        use crate::renderer::Edges;
        for compact in [false,true] {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("p.plan.json");
            std::fs::write(&path, r#"{"version":1,"unit":1,"palette":{"a":[0.5,0.5,0.5]},
                "steps":[{"op":"add","min":[0,-1,0],"max":[20,0,20],"paint":"a"}]}"#)?;
            let place = super::super::read(&path)?;
            let mut r = if compact { Renderer::headless_compact()? } else { Renderer::headless()? };
            r.resize_frame(320,200);
            let mut stage = LevelStage::new(&mut r,&place.level,Quality::Low)?;
            // Looking up, so that only the sky is behind the writing.
            let sight = Sight { eye: vec3(10.,5.,10.), forward: forward(0.,1.2) };
            let mut picture = |edges,write:bool| -> Result<_> {
                r.set_edges(edges);
                stage.draw(&r,None,sight,0.,|ui| if write {
                    ui.text(glam::vec2(30.,40.),"Sigrid the Tall",[1.;3]);
                    ui.line(glam::vec2(30.,80.),glam::vec2(200.,83.),1.,[1.,0.2,0.1],1.);
                    ui.line(glam::vec2(30.,90.),glam::vec2(200.,90.),2.,[0.1,0.9,0.2],1.);
                });
                Ok(r.readback()?)
            };
            let plain = picture(Edges::Off,false)?;
            let sharp = picture(Edges::Off,true)?;
            let filtered = picture(Edges::Filter,true)?;
            let written = plain.pixels().zip(sharp.pixels()).filter(|(a,b)|a!=b).count();
            assert!(written>300,"{written}");
            for ((x,y,a),b) in sharp.enumerate_pixels().zip(filtered.pixels()) {
                assert!((0..3).all(|c|a[c].abs_diff(b[c])<=1),"compact {compact}, {x},{y}: {a:?} became {b:?}");
            }
        }
        Ok(())
    }

    #[test]
    fn headless_zone_pages_and_view() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("zone.plan.json");
        std::fs::write(&path, r#"{
            "version":1,"unit":1,"palette":{"rock":[0.6,0.4,0.2]},
            "terrain":{"zone":"ridge","travel":"test","materials":["rock"]},"steps":[],
            "draw_distance":1000,"haze_start":120,"haze_full":900,"haze_colour":[0.4,0.5,0.6]
        }"#)?;
        let mut bytes = b"GWGROUND".to_vec();
        for n in [1_i32,64,-128,-4,256,8,1000,0] { bytes.extend(n.to_le_bytes()); }
        bytes.resize(64,0);
        for i in 0..2048 {
            let y = if i/256<4 {450000_i32} else {0};
            bytes.extend(y.to_le_bytes());
        }
        bytes.resize(64+8*2048,0);
        bytes.extend([1;2048]);
        let place = super::super::read_with_ground_and_travel(&path,&bytes,"test",TravelParameters::NON_ZONE,None)?;
        let mut renderer = Renderer::headless()?;
        renderer.resize_frame(96,64);
        let progress = Progress::new();
        let mut stage = LevelStage::new_with_progress(&mut renderer,&place.level,Quality::Low,Some(&progress))?;
        let load = progress.snapshot();
        assert_eq!((load.done,load.total),(2,2));
        assert_eq!(stage.land.draw_distance,1000.);
        assert_eq!(stage.land.palette.haze.at(120.),0.);
        assert_eq!(stage.land.palette.haze.at(900.),1.);
        assert_eq!(stage.land.palette.horizon,vec3(0.4,0.5,0.6));
        let sight = Sight { eye: vec3(0.,5.,3.), forward: forward(0.,0.) };
        stage.draw(&renderer,None,sight,0.,|_| {});
        let wall = renderer.readback()?;
        stage.set_cut(&renderer,Some(1.));
        stage.draw(&renderer,None,sight,0.,|_| {});
        let sky = renderer.readback()?;
        // The centre of the frame straddles the page seam.
        for x in [42,54] {
            assert_ne!(wall.get_pixel(x,32),sky.get_pixel(x,32));
        }
        if let Some(path) = std::env::var_os("GW_REAL_PLAN") {
            let real = super::super::read(Path::new(&path))?;
            stage.set_cut(&renderer,None);
            stage.replace(&renderer,&real.level)?;
            let (eye,yaw) = start(&real.level).unwrap();
            let view = Sight { eye, forward: forward(yaw,0.) };
            stage.draw(&renderer,None,view,0.,|_| {});
            renderer.readback()?;
            if let Some(landing) = real.level.markers.iter().find(|m| m.kind=="site:Barrow chamber landing") {
                let p = Vec3::from(landing.position);
                let h = floor_at(real.level.terrain.as_deref(), &[], p.xz(), p.y).unwrap();
                let eye = vec3(p.x,h+EYE,p.z);
                stage.draw(&renderer,None,Sight {eye,forward:-Vec3::Z},0.,|_| {});
                assert!(stage.land.inside_terrain);
                renderer.readback()?;
            }
        }
        if let Some(path) = std::env::var_os("GW_TERRAIN_PLAN") {
            let fixture = super::super::read(Path::new(&path))?;
            stage.replace(&renderer,&fixture.level)?;
            let view = Sight {eye:vec3(-310.,4.15,350.),forward:-Vec3::Z};
            stage.draw(&renderer,None,view,0.,|_| {});
            assert!(stage.land.inside_terrain);
            renderer.readback()?;
            let outside = Sight {eye:vec3(-65.,6.65,42.),..view};
            stage.draw(&renderer,None,outside,0.,|_| {});
            assert!(!stage.land.inside_terrain);
            renderer.readback()?;
        }
        Ok(())
    }

    fn measure(name: &str, t: &TerrainData) {
        let mut v = 0;
        let mut n = 0;
        let mut largest = [0,0];
        let mut joins = 0;
        for m in pages(t) {
            assert!(m.indices.iter().all(|&id| (id as usize)<m.vertices.len()));
            for quad in m.indices.chunks_exact(6) {
                let a = m.vertices[quad[0] as usize];
                if a[4]==0. && a[6]>=0. { joins += 1; }
            }
            v += m.vertices.len();
            n += m.indices.len();
            largest[0] = largest[0].max(m.vertices.len()*36);
            largest[1] = largest[1].max(m.indices.len()*4);
        }
        assert!(largest[0]<=PAGE*PAGE*6*4*36 && largest[1]<=PAGE*PAGE*6*6*4);
        println!("{name}: {v} vertices, {n} indices, {} + {} bytes, max {largest:?}, {joins} side quads", v*36,n*4);
    }

    #[test]
    fn dense_steps() {
        let side = if std::env::var_os("GW_REAL_PLAN").is_some() {1000} else {PAGE+1};
        let mut t = patch(side,&vec![0;side*side]);
        for (i,h) in t.ground.height_mm.iter_mut().enumerate() {
            *h = ((i/side+i%side)%2) as i32 * 40000;
        }
        measure("checkerboard",&t);
    }

    #[test]
    fn barrow_round_trip() -> Result<()> {
        let Some(path) = std::env::var_os("GW_BARROW_PLAN") else { return Ok(()); };
        let place = super::super::read(Path::new(&path))?;
        let level = &place.level;
        let t = level.terrain.as_deref().unwrap();
        let mut body = Body::default();
        let mut yaw = 0.;
        let boxes = solids(level);
        let p = walk_on(Some(t),&boxes,vec2(-131.5,-225.5),&mut body,-Vec2::Y*4.,1.,&mut yaw);
        assert_eq!(p,vec2(346.,373.));
        assert_eq!(body.feet,2.5);
        let bvh = crate::desktop::bvh::MeshBvh::build(level,&place.palette);
        for m in level.markers.iter().filter(|m|m.kind.starts_with("site:Barrow chamber ") && m.position[0]>0.) {
            let eye = Vec3::from(m.position)+Vec3::Y*EYE;
            assert!(inside(t,eye));
            assert!(bvh.terrain_hit(eye,Vec3::Y,None,500.).is_none());
            assert!(bvh.cast_blockout(eye,Vec3::Y,10.).is_some());
        }
        // The bright interval in the review eye was a sunlit wall, not sky.
        let heart = vec3(348.,4.15,327.);
        for degree in 115..=133 {
            let ray = forward((degree as f32).to_radians(),0.);
            assert!(bvh.cast_blockout(heart,ray,50.).is_some(),"heart ray {degree}");
        }
        let p = walk_on(Some(t),&boxes,vec2(345.5,378.5),&mut body,Vec2::Y*4.,1.,&mut yaw);
        assert_eq!(p,vec2(-131.5,-229.5));
        assert!(!inside(t,vec3(p.x,body.feet+EYE,p.y)));
        Ok(())
    }

    #[test]
    fn flock_road_camera() -> Result<()> {
        let Some(path) = std::env::var_os("GW_FLOCK_ROAD_PLAN") else { return Ok(()); };
        let place = super::super::read(Path::new(&path))?;
        let t = place.level.terrain.as_deref().unwrap();
        let mut at = vec2(-62.,-86.);
        let mut yaw = 71_f32.to_radians();
        let mut body = Body { feet: foot_height(&t.ground,at).unwrap(), fall: 0. };
        let mut eye = vec3(at.x,walking_eye(Some(t),at,body.feet,None),at.y);
        let mut max_step = 0_f32;
        let mut rise = (f32::MAX,f32::MIN);
        for _ in 0..120 {
            let feet = body.feet;
            let step = forward(yaw,0.).xz().normalize()*2.8/60.;
            at = walk_on(Some(t),&[],at,&mut body,step,1./60.,&mut yaw);
            let y = walking_eye(Some(t),at,body.feet,Some((eye,1./60.)));
            rise = (rise.0.min(y-eye.y),rise.1.max(y-eye.y));
            max_step = max_step.max((feet-body.feet).abs());
            eye = vec3(at.x,y,at.y);
        }
        println!("Road A at 60 fps: eye rise {rise:?}, max foot change {max_step}");
        assert!(rise.0>0.018 && rise.1<0.022 && max_step>0.39);
        Ok(())
    }

    #[test]
    fn kilometre_fixture() -> Result<()> {
        if let Some(path) = std::env::var_os("GW_REAL_PLAN") {
            let place = super::super::read(Path::new(&path))?;
            let t = place.level.terrain.as_ref().unwrap();
            let g = &t.ground;
            let mut steep = 0;
            for i in 0..g.standable.len() {
                if g.walkable(i) || t.hole(i) { continue; }
                let ids = samples(g,i);
                let a = heights(t,i);
                for (j,k,l) in [(ids[1],1,3),(ids[3],3,1)] {
                    if j==i || g.walkable(j) || t.hole(j) { continue; }
                    let b = heights(t,j);
                    assert_eq!([a[k],a[2]],[b[0],b[l]],"blocked edge {i} to {j}");
                    steep += usize::from(a[0].abs_diff(b[0])>t.travel.step_mm);
                }
            }
            println!("designer: {steep} continuous steep blocked edges");
            measure("designer",t);
            if let Some(other) = std::env::var_os("GW_PASS1_PLAN") {
                let first = super::super::read(Path::new(&other))?;
                measure("pass1", first.level.terrain.as_ref().unwrap());
            }
        }
        let Some(path) = std::env::var_os("GW_TERRAIN_PLAN") else { return Ok(()); };
        let path = Path::new(&path);
        let data = std::fs::read(path.with_file_name("moor.ground"))?;
        let place = super::super::read_with_ground_and_travel(path,&data,"walk-test",TravelParameters::NON_ZONE,None)?;
        let level = &place.level;
        let t = level.terrain.as_ref().unwrap();
        assert_eq!(t.ground.width*t.ground.depth,1_000_000);
        assert!(level.cells < 100_000);
        measure("fixture",t);
        let bvh = crate::desktop::bvh::MeshBvh::build(level,&place.palette);
        let wall = bvh.terrain_hit(vec3(20.,50.,-230.),-Vec3::Z,None,100.).unwrap();
        assert!((wall-40.).abs()<0.001);
        assert!(bvh.terrain_hit(vec3(20.,50.,-230.),-Vec3::Z,Some(40.),100.).is_none());
        let mut body = Body::default();
        let mut yaw = 0.;
        let enter = walk_on(Some(t),&[],vec2(-62.5,42.5),&mut body,-Vec2::Y*4.,1.,&mut yaw);
        assert_eq!(enter,vec2(-309.5,355.5));
        assert_eq!(body.feet,2.5);
        let chamber_eye = vec3(enter.x,body.feet+EYE,enter.y);
        assert!(inside(t,chamber_eye));
        assert!(bvh.terrain_hit(chamber_eye,Vec3::Y,None,500.).is_none());
        assert!(bvh.cast_blockout(chamber_eye,Vec3::Y,10.).is_some());
        let leave = walk_on(Some(t),&[],enter,&mut body,Vec2::Y*4.,1.,&mut yaw);
        assert_eq!(leave,vec2(-62.5,42.5));
        assert_eq!(body.feet,5.);
        assert!((yaw+std::f32::consts::PI).abs()<0.001);
        let (eye,_) = start(level).unwrap();
        let mut body = Body { feet:eye.y-EYE, fall:0. };
        assert_eq!(body.feet,5.);
        let boxes = solids(level);
        let mut at = eye.xz();
        for sign in [1.,-1.] {
            for _ in 0..180 {
                at = step_on(Some(t),&boxes,at,&mut body,Vec2::Y*sign*0.1,0.035);
            }
            let target = if sign>0. {60.} else {42.};
            assert!((at.y-target).abs()<0.01,"stopped at {at:?}");
        }
        assert_eq!(body.feet,5.);
        Ok(())
    }
}
