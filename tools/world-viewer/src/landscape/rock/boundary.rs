//! The metre mesh and the displaced crags need one continuous edge in
//! world space, independent of triangulation, tile LOD and paint warp.
use gw_assets::blockout::TerrainData;
use glam::{Vec3,vec3};
use image::Rgba32FImage;

pub(crate) fn stone(t: &TerrainData, i: usize) -> bool {
    let m = t.regions[i];
    Some(m)==t.cliff || t.materials.get(m as usize)
        .is_some_and(|v| matches!(v.name.as_str(),"rock"|"scree"))
}

// One area-weighted normal for the two NW-SE triangles. Holes cannot
// lend the height of an underground chamber to the edge of a crag.
fn normal(t: &TerrainData, i: usize) -> Vec3 {
    let w = t.ground.width;
    let east = usize::from(i%w+1<w);
    let south = if i+w<t.regions.len() { w } else { 0 };
    let a = t.bed(i) as f32;
    let [b,c,d] = [i+south,i+south+east,i+east].map(|j|
        if t.hole(j) {a} else {t.bed(j) as f32});
    vec3(a-d+b-c,2000.,a-b+d-c).normalize()
}

#[derive(Clone,Copy,Default)]
struct Cell {
    n: Vec3,
    // One-based index. Bit six marks loose scree.
    material: u8,
}

// RGB stores the upper hemisphere in octahedral coordinates and the
// amount of painted stone. Read alpha unfiltered at level zero. Its
// two three-bit indices identify the stone and the adjoining ground.
pub(in crate::landscape) fn bake(t: &TerrainData, paint: &mut Rgba32FImage) -> Rgba32FImage {
    let (w,h) = (t.ground.width,t.ground.depth);
    let cells: Vec<_> = (0..w*h).map(|i| {
        if t.hole(i) { return Cell::default(); }
        let n = normal(t,i);
        let m = t.regions[i];
        let scree = t.materials.get(m as usize).is_some_and(|v| v.name=="scree");
        let material = if stone(t,i) { (m+1) | (u8::from(scree)<<6) } else { 0 };
        Cell { n, material }
    }).collect();
    let original = paint.clone();
    let mut rim = Vec::new();
    let mut field = Rgba32FImage::new(w as u32,h as u32);
    for z in 0..h {
        for x in 0..w {
            let i = z*w+x;
            if t.hole(i) { continue; }
            let mut n = Vec3::ZERO;
            let mut colour = Vec3::ZERO;
            let mut total = 0.;
            let mut exposure = 0.;
            let mut best = [0.;2];
            let mut pair = [0;2];
            // A separable 1:4:1 footprint, followed by bilinear sampling.
            // A straight edge crosses from 1/6 to 5/6 in one metre.
            for v in z.saturating_sub(1)..=(z+1).min(h-1) {
                for u in x.saturating_sub(1)..=(x+1).min(w-1) {
                    let c = cells[v*w+u];
                    if c.n==Vec3::ZERO { continue; }
                    let weight = (if u==x {4.} else {1.})*(if v==z {4.} else {1.});
                    n += c.n*weight;
                    total += weight;
                    if c.material!=0 { exposure += weight; }
                    colour += Vec3::from_slice(&original.get_pixel(u as u32,v as u32).0)*weight;
                    let side = usize::from(c.material==0);
                    if weight>best[side] {
                        pair[side] = if side==0 { c.material } else { (t.regions[v*w+u]+1)<<3 };
                        best[side] = weight;
                    }
                }
            }
            let (x,z) = (x as u32,z as u32);
            if exposure>0. && exposure<total {
                rim.push((x,z,pair[0]|pair[1]));
                // Filter in linear light after the curvature/occlusion bake.
                // Preserve the independent wetness channel byte for byte.
                paint.get_pixel_mut(x,z).0[..3].copy_from_slice(&(colour/total).to_array());
            }
            n /= n.abs().element_sum();
            field.get_pixel_mut(x,z).0 = [0.5+0.5*n.x,0.5+0.5*n.z,exposure/total,(pair[0]|pair[1]) as f32/255.];
        }
    }
    // A bilinear tap (including the first coarser mip) can reach
    // beyond the rim. Extend only the missing ID, never coverage.
    for radius in 1..=2 {
        for &(x,z,pair) in &rim {
            for v in z.saturating_sub(radius)..=(z+radius).min(h as u32-1) {
                for u in x.saturating_sub(radius)..=(x+radius).min(w as u32-1) {
                    let a = &mut field.get_pixel_mut(u,v)[3];
                    let id = (*a*255.).round() as u8;
                    if id==0 { continue; }
                    let missing = if id&7==0 { pair&0x47 } else if id&0x38==0 { pair&0x38 } else { 0 };
                    *a = (id|missing) as f32/255.;
                }
            }
        }
    }
    field
}
