//! Diffuse light from nearby sunlit ground. The source is direct light
//! only, so spreading it along two axes is still a single bounce.
use super::{TerrainData, Vec3, vec3};
use crate::materials::filter::SRGB;

pub(super) fn bake(t: &TerrainData, sun: Vec3, direct: &[[u8;4]]) -> Vec<[u8;4]> {
    let w = t.ground.width;
    let d = t.ground.depth;
    let lut = &SRGB.decode;
    let bed: Vec<_> = (0..direct.len()).map(|i| {
        if t.hole(i) { f32::NEG_INFINITY } else { t.bed(i) as f32 * 0.001 }
    }).collect();
    let mut flux = Vec::with_capacity(direct.len());
    for (i, pixel) in direct.iter().enumerate() {
        if pixel[0]==0 || !bed[i].is_finite() || t.water_level(i).is_some() {
            flux.push(Vec3::ZERO);
            continue;
        }
        let albedo = if let Some(map) = &t.colour {
            let [r,g,b,wet] = map[i];
            Vec3::from([r,g,b].map(|v| lut[v as usize] as f32 / 65535.))
                * (1. - 0.38 * wet as f32 / 255.)
        } else {
            Vec3::from(t.materials[t.regions[i] as usize].tint)
        };
        let y = |j: usize| if bed[j].is_finite() { bed[j] } else { bed[i] };
        let x = i%w;
        let dx = y(i-usize::from(x>0)) - y(i+usize::from(x+1<w));
        let dz = y(if i>=w {i-w} else {i}) - y(if i+w<bed.len() {i+w} else {i});
        let cosine = vec3(dx,2.,dz).normalize().dot(sun).max(0.);
        flux.push(albedo * (cosine * pixel[0] as f32 / 255.));
    }

    // A separable tent approximates the footprint of a low diffuse probe.
    // Stop at holes and steps, including intervening cells: lit turf across
    // a wall must not leak through it. Missing directions return no light.
    let mut temp = vec![Vec3::ZERO; flux.len()];
    for (stride, len) in [(1,w), (w,d)] {
        for (i,out) in temp.iter_mut().enumerate() {
            let x = i/stride%len;
            let mut sum = flux[i]*4.;
            for (step, reach) in [(stride.wrapping_neg(), x), (stride, len-1-x)] {
                let mut j = i;
                for r in 1..=reach.min(3) {
                    let k = j.wrapping_add(step);
                    if (bed[k]-bed[j]).abs()>1.5 { break; }
                    sum += flux[k]*(4-r) as f32;
                    j = k;
                }
            }
            *out = sum / 16.;
        }
        std::mem::swap(&mut flux,&mut temp);
    }
    // A screen-space slope cannot tell which side sees the meadow.
    // Store exposure of steep faces in the spare channel and gather
    // distant emitters only there, using the already filtered direct flux.
    let sky_strength = t.environment.as_ref().and_then(|e|e.bounce)
        .map_or(0.,|b|b.sky.min(1.));
    flux.iter().enumerate().map(|(i,&local)| {
        let x = i%w;
        let z = i/w;
        let mut light = local;
        let mut exposure = 0.;
        if x>0 && z>0 && x+1<w && z+1<d && bed[i].is_finite() {
            let gradient = vec3(bed[i-1]-bed[i+1],2.,bed[i-w]-bed[i+w]);
            if gradient.is_finite() && gradient.length_squared()>8. {
                let n = gradient.normalize();
                let steep = ((0.707107-n.y)*2.4).clamp(0.,1.);
                let open = direct[i][1] as f32/255.;
                exposure = steep*open*open*sky_strength;
                light += downhill(i,w,&bed,&flux,n)*steep;
            }
        }
        let [r,g,b] = light.to_array().map(|x| (x.sqrt()*255.).round() as u8);
        [r,g,b,(255.*exposure).round() as u8]
    }).collect()
}

// Approximate the visible lower hemisphere in eight azimuths. Each
// emitter contributes only the new angular interval it subtends. A
// ridge closes the interval for surfaces hidden behind it.
fn downhill(i:usize,w:usize,bed:&[f32],flux:&[Vec3],n:Vec3)->Vec3 {
    let mut sum=Vec3::ZERO;
    for (dx,dz) in [(1,0),(1,1),(0,1),(-1,1),(-1,0),(-1,-1),(0,-1),(1,-1)] {
        let dir=vec3(dx as f32,0.,dz as f32);
        let facing=n.dot(dir.normalize());
        if facing<=0. {continue;}
        let mut horizon = -1.0_f32;
        let mut x=(i%w) as i32;
        let mut z=(i/w) as i32;
        for r in 1..=64 {
            x+=dx;
            z+=dz;
            if x<0 || z<0 || x>=w as i32 || z>=(bed.len()/w) as i32 {break;}
            let j=z as usize*w+x as usize;
            if !bed[j].is_finite() {break;}
            let dy=bed[j]-bed[i]-1.;
            if dy>=0. {break;}
            let elevation=dy/(dy*dy+(r*r) as f32*dir.length_squared()).sqrt();
            if elevation<=horizon {continue;}
            let cosine=(facing*(1.-elevation*elevation).sqrt()+n.y*elevation).max(0.);
            if dy< -3. {
                sum+=flux[j]*((elevation-horizon)*cosine);
            }
            horizon=elevation;
        }
    }
    // 2 pi / 8 per azimuth, divided by pi for diffuse irradiance.
    sum*0.25
}

#[test]
fn daylight_wall_sees_the_lower_field_but_not_through_a_ridge() {
    let mut bed=vec![0.;32*16];
    let i=8*32+2;
    bed[i]=9.;
    let light:Vec<_>=(0..bed.len()).map(|j| if j%32>6 {Vec3::X} else {Vec3::ZERO}).collect();
    assert!(downhill(i,32,&bed,&light,Vec3::X).x>0.1);
    assert_eq!(downhill(i,32,&bed,&light,-Vec3::X),Vec3::ZERO);
    for z in 0..16 {bed[z*32+5]=11.;}
    assert_eq!(downhill(i,32,&bed,&light,Vec3::X),Vec3::ZERO);
}
