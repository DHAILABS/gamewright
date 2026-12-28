//! Bake a small opaque mesh once. Scatter has no material bind groups.
//! Read the GLB's painted colour inside each face to avoid atlas gutters.
use super::*;
use gw_assets::Wrap;

fn linear(byte: u8) -> f32 {
    let v = byte as f32 / 255.;
    if v<=0.04045 { v/12.92 } else { ((v+0.055)/1.055).powf(2.4) }
}

fn texel(uv: f32, size: u32, wrap: Wrap) -> u32 {
    let v = match wrap {
        Wrap::Repeat => uv.rem_euclid(1.),
        Wrap::Mirror => 1.-(uv.rem_euclid(2.)-1.).abs(),
        Wrap::Clamp => uv.clamp(0.,1.),
    };
    ((v*size as f32) as u32).min(size-1)
}

fn bake(model: &Painted) -> Result<Vec<[f32;6]>> {
    let mut mesh = model.mesh.clone();
    let mut decoded = HashMap::new();
    for (span,material) in &model.sections {
        let Some(m) = material.map(|i| &model.materials[i as usize]) else { continue; };
        if m.blend || m.cutoff.is_some() { bail!("cover needs opaque triangles"); }
        let Some(index) = m.base else { continue; };
        let texture = &model.textures[index as usize];
        if let std::collections::hash_map::Entry::Vacant(e) = decoded.entry(index) {
            e.insert(crate::paint::Paint::decode(&texture.bytes)?);
        }
        let image = &decoded[&index];
        for i in (span.start as usize..span.end as usize).step_by(3) {
            let uv = |k:usize| Vec2::from(model.uv[i+k]);
            let centre = (uv(0)+uv(1)+uv(2))/3.;
            for k in 0..3 {
                let p = centre.lerp(uv(k),0.65);
                let x = texel(p.x,image.width(),texture.wrap[0]);
                let y = texel(p.y,image.height(),texture.wrap[1]);
                let rgb = image.get_pixel(x,y).0;
                for j in 0..3 { mesh[i+k][3+j] *= linear(rgb[j]); }
            }
        }
    }
    Ok(mesh)
}

pub(super) fn meshes(models: &Models, id: &str) -> Result<[Vec<[f32;6]>;2]> {
    let kind = models.kinds.iter().find(|k|k.id==id).context("cover model missing")?;
    let Shape::Rigid(model) = &kind.model else { bail!("cover needs a rigid model"); };
    let near = bake(model)?;
    let far = if let Some((_,Shape::Rigid(m))) = models.lods.get(id).and_then(|v|v.last()) {
        bake(m)?
    } else {
        // Keep the authored tips near the eye. Avoid vanishing thin clumps
        // if clustering collapses the entire silhouette.
        let target = (near.len()/3/4).clamp(20,160);
        let mut best = None;
        for cells in [12,8,6,5,4,3] {
            if near.len()/3<=target { break; }
            let Ok(mesh) = crate::landscape::detail::simplify(&near,cells) else { continue; };
            let n = mesh.len()/3;
            if n>=8 && n<near.len()/3 &&
                best.as_ref().is_none_or(|m:&Vec<_>| n.abs_diff(target)<(m.len()/3).abs_diff(target))
            {
                best = Some(mesh);
            }
            if n<=target { break; }
        }
        best.unwrap_or_else(||near.clone())
    };
    Ok([near,far])
}

// The fallback is each terrain material's average linear albedo, including
// its tint. Cell colours use the same centre convention as the terrain map.
#[derive(Default)]
pub(super) struct Colours {
    materials: Vec<[f32;3]>,
}

impl Colours {
    pub(super) fn load(t: &TerrainData) -> Result<Self> {
        if t.colour.is_some() { return Ok(Self::default()); }
        let mut materials = vec![];
        let table: [f32;256] = std::array::from_fn(|i| linear(i as u8));
        for m in &t.materials {
            let mut rgb = Vec3::from(m.tint);
            if let Some(path) = &m.maps[0] {
                let img = image::open(path)?.into_rgb8();
                let mut sum = glam::DVec3::ZERO;
                for pixel in img.pixels() {
                    sum += glam::DVec3::from_array(pixel.0.map(|u|table[u as usize] as f64));
                }
                rgb *= (sum / img.pixels().len() as f64).as_vec3();
            }
            materials.push(rgb.to_array());
        }
        Ok(Self { materials })
    }

    pub(super) fn at(&self, t: &TerrainData, p: Vec2) -> [f32;3] {
        let g = &t.ground;
        let Some(map) = &t.colour else {
            let region = t.regions[g.index(p.x,p.y).unwrap()] as usize;
            return self.materials[region];
        };
        // Sample the same unlit albedo as the ground bake. Alpha is wetness.
        let lut = &crate::materials::filter::SRGB.decode;
        let uv = (p - vec2(g.origin[0] as f32,g.origin[1] as f32)-Vec2::splat(0.5))
            .max(Vec2::ZERO);
        let f = uv - uv.floor();
        let colour = |x: usize,z: usize| {
            let i = (uv.y as usize+z).min(g.depth-1)*g.width + (uv.x as usize+x).min(g.width-1);
            let [r,g,b,_] = map[i];
            Vec3::from_array([r,g,b].map(|v|lut[v as usize] as f32/65535.))
        };
        colour(0,0).lerp(colour(1,0),f.x).lerp(colour(0,1).lerp(colour(1,1),f.x),f.y).to_array()
    }
}
