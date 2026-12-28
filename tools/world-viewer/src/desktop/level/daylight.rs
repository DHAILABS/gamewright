//! Static outdoor lighting. The walking grid plays no part in visibility.
mod bounce;
use super::{Models, Shape};
use glam::{Vec2, Vec3, Vec3Swizzles, vec2, vec3};
use gw_assets::blockout::TerrainData;

const EMPTY: f32 = f32::NEG_INFINITY;

// Follow parallel rows from the sunward edge. A lane is the intercept on
// that edge, rounded once per row (no cumulative rounding or light leaks).
// Only the highest preceding intercept along each ray can cast a shadow.
fn sun_visibility(h: &[f32], w: usize, sun: Vec3) -> Vec<f32> {
    let d = h.len() / w;
    let mut sunlit = vec![1.; h.len()];
    let east_west = sun.x.abs() > sun.z.abs();
    let (major, minor, rows, cols) = if east_west {
        (sun.x, sun.z, w, d)
    } else {
        (sun.z, sun.x, d, w)
    };
    if major.abs() < 1e-5 { return sunlit; }
    let slope = minor / major.abs();
    let fall = sun.y / major.abs();
    let mut horizon = vec![EMPTY; rows + cols];
    for k in 0..rows {
        let row = if major > 0. { rows - 1 - k } else { k };
        let shift = (k as f32 * slope).round() as isize;
        let start = if slope < 0. { rows - shift.unsigned_abs() } else { shift as usize };
        let rise = k as f32 * fall;
        for (col, peak) in horizon[start..start + cols].iter_mut().enumerate() {
            let i = if east_west { col * w + row } else { row * w + col };
            if h[i] == EMPTY { continue; }
            let here = h[i] + rise;
            // Soften the last half metre at a grazing contact.
            sunlit[i] = (1. - (*peak - here - 0.04) * 2.).clamp(0., 1.);
            *peak = peak.max(here);
        }
    }
    sunlit
}

// A convex skyline stack per line. Each point enters the stack once and
// leaves at most once, even under a 200 m wall. Integrate the cosine-weighted
// visible hemisphere in eight azimuth slices: cos²(horizon elevation).
fn sky_visibility(h: &[f32], w: usize) -> Vec<f32> {
    let d = h.len() / w;
    let mut sky = vec![0.; h.len()];
    let mut stack: Vec<(i32, f32)> = Vec::new();
    for (dx, dz) in [(1,0), (0,1), (1,1), (1,-1), (-1,0), (0,-1), (-1,-1), (-1,1)] {
        let step_sq = (dx * dx + dz * dz) as f32;
        let mut line = |mut x: i32, mut z: i32| {
            stack.clear();
            let mut k = 0;
            while (x as usize) < w && (z as usize) < d {
                let i = z as usize * w + x as usize;
                let y = h[i];
                if y != EMPTY {
                    while stack.len() >= 2 {
                        let (a, ya) = stack[stack.len()-2];
                        let (b, yb) = stack[stack.len()-1];
                        if (ya - y) * ((k - b) as f32) < (yb - y) * ((k - a) as f32) { break; }
                        stack.pop();
                    }
                    let visible = if let Some(&(j, height)) = stack.last() {
                        let r2 = (k-j) as f32 * (k-j) as f32 * step_sq;
                        let dy = (height - y).max(0.);
                        r2 / (r2 + dy * dy)
                    } else { 1. };
                    sky[i] += visible / 8.;
                    stack.push((k, y));
                }
                x += dx;
                z += dz;
                k += 1;
            }
        };
        let x0 = if dx > 0 { 0 } else { w as i32 - 1 };
        let z0 = if dz > 0 { 0 } else { d as i32 - 1 };
        if dx != 0 {
            for z in 0..d as i32 { line(x0, z); }
        }
        if dz != 0 {
            for x in 0..w as i32 {
                if dx == 0 || x != x0 { line(x, z0); }
            }
        }
    }
    sky
}

// Project triangles onto a grid, retaining the point nearest the sky or
// the sun. XY are grid coordinates, Z is depth towards the light in metres.
fn raster(depth: &mut [f32], w: usize, [a,b,c]: [Vec3;3]) {
    let lo = (a.min(b).min(c).truncate() - 0.5).ceil().as_uvec2();
    let hi = (a.max(b).max(c).truncate() + 0.5).floor().as_uvec2();
    let x1 = w.min(hi.x as usize);
    let y1 = (depth.len()/w).min(hi.y as usize);
    if lo.x as usize >= x1 || lo.y as usize >= y1 { return; }
    let ab = b-a;
    let ac = c-a;
    let det = ab.truncate().perp_dot(ac.truncate());
    if det.abs() < 1e-9 { return; }
    let du = vec2(ac.y, -ac.x) / det;
    let dv = vec2(-ab.y, ab.x) / det;
    for y in lo.y as usize..y1 {
        for x in lo.x as usize..x1 {
            let p = vec2(x as f32 + 0.5, y as f32 + 0.5) - a.truncate();
            let u = p.dot(du);
            let v = p.dot(dv);
            if u >= 0. && v >= 0. && u+v <= 1. {
                let top = &mut depth[y*w+x];
                *top = top.max(a.z + u * ab.z + v * ac.z);
            }
        }
    }
}

// Fit an orthographic shadow map around the receivers. Projecting the actual
// triangles instead of extruding model bounds leaves gaps under arches and
// avoids casting shadows from the empty centre of a scenery group.
fn model_shadows(t: &TerrainData, models: &Models, sun: Vec3, heights: &mut [f32], direct: &mut [f32]) {
    if models.placed.is_empty() { return; }
    let g = &t.ground;
    let origin = vec3(g.origin[0] as f32, 0., g.origin[1] as f32);
    let right = sun.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(sun);
    let project = |p: Vec3| vec3(p.dot(right), p.dot(up), p.dot(sun));
    let centre = |i: usize, y: f32| vec3((i%g.width) as f32 + 0.5, y, (i/g.width) as f32 + 0.5);
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = Vec2::splat(f32::NEG_INFINITY);
    for (i,&y) in heights.iter().enumerate() {
        if y == EMPTY { continue; }
        let uv = project(centre(i,y)).truncate();
        lo = lo.min(uv);
        hi = hi.max(uv);
    }
    if !lo.is_finite() { return; }
    let scale = (Vec2::splat(2046.) / (hi-lo).max(Vec2::ONE)).min(Vec2::splat(2.));
    let size = ((hi-lo)*scale).ceil().as_uvec2() + 2;
    let w = size.x as usize;
    let mut depth = vec![EMPTY; w * size.y as usize];
    let to_grid = |p: Vec3| {
        let q = project(p);
        ((q.truncate()-lo)*scale+0.5).extend(q.z)
    };
    let mut tops = vec![EMPTY; heights.len()];
    // A mobile caster belongs in the live shadow map only.
    let moving: std::collections::HashSet<_> = models.moves.iter().map(|m| m.placed).collect();
    for (i, placed) in models.placed.iter().enumerate() {
        if moving.contains(&i) { continue; }
        let Shape::Rigid(model) = &models.kinds[placed.kind].model else { continue; };
        for tri in model.mesh.chunks_exact(3) {
            let points = std::array::from_fn(|j| {
                let [x,y,z,..] = tri[j];
                placed.at.transform_point3(vec3(x,y,z)) - origin
            });
            raster(&mut depth, w, points.map(to_grid));
            raster(&mut tops, g.width, points.map(|p| p.xzy()));
        }
    }
    for (i,y) in heights.iter_mut().enumerate() {
        if *y == EMPTY { continue; }
        let q = to_grid(centre(i,*y));
        let z = depth[q.y as usize*w + q.x as usize];
        if z > q.z + 0.12 { direct[i] = 0.; }
        *y = y.max(tops[i]);
    }
}

/// RGBA = sun at ground, open sky, sun without static model self-shadow,
/// sky without the overhead object in the receiver's own cell.
pub(super) fn bake(t: &TerrainData, models: &Models, sun: Vec3, breaks: Option<&[u8]>) -> Vec<[u8;4]> {
    let w = t.ground.width;
    let height = |i| if t.hole(i) { EMPTY } else {
        t.water_level(i).unwrap_or_else(|| i64::from(t.bed(i))) as f32 * 0.001
    };
    let mut heights: Vec<_> = (0..t.ground.height_mm.len()).map(height).collect();
    let terrain = sun_visibility(&heights, w, sun);
    let mut direct = terrain.clone();
    model_shadows(t, models, sun, &mut heights, &mut direct);
    let sky = sky_visibility(&heights, w);
    let bounce = t.environment.as_ref().and_then(|e| e.bounce)
        .filter(|_| !crate::landscape::environment::OFF.bounce);
    let ambient = |open: f32| {
        // The renderer reserves 25% for indirect light. Scale the occluded
        // part once, keeping the existing ground/model distinction.
        let adjusted = bounce.map_or(open, |b| 255. - b.sky * (255. - open));
        adjusted.round() as u8
    };
    (0..heights.len()).map(|i| {
        let mask = breaks.map_or(255., |m| m[i] as f32);
        let open = 255. * sky[i];
        let ground_sky = if heights[i] > height(i) + 0.15 { open * 0.45 } else { open };
        [(direct[i] * mask).round() as u8, ambient(ground_sky),
         (terrain[i] * mask).round() as u8, ambient(open)]
    }).collect()
}

impl super::LevelStage {
    pub(super) fn bake_daylight(&mut self, r: &super::Renderer, models: &Models, progress: Option<&super::Progress>) {
        let Some(t) = self.terrain.as_deref() else { return; };
        let Some(light) = &t.light else { return; };
        let direction = light.bake.then(|| light.sun.map(|s| Vec3::from(s.direction()))
            .unwrap_or(self.land.key_direction).normalize());
        let pixels = direction.map(|sun| {
            if let Some(p) = progress { p.step("Baking outdoor light"); }
            bake(t, models, sun, light.breaks.as_deref())
        });
        let fill = direction.zip(pixels.as_deref())
            .filter(|_| !crate::landscape::environment::OFF.bounce)
            .filter(|_| t.environment.as_ref().and_then(|e| e.bounce).is_some_and(|b| b.strength > 0.))
            .map(|(sun, direct)| bounce::bake(t, sun, direct));
        self.land.install_daylight(r, &t.ground, light, direction, pixels, fill);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Kind, Placed};
    use glam::Affine3A;
    use gw_assets::{rigid::Painted, zone_ground::{Ground, TravelParameters}};

    #[test]
    fn daylight_low_sun_tracks_wall_in_each_direction() {
        // The wall casts a four-metre shadow at a 1:1 slope.
        let h = [0., 0., 0., 0., 4., 0., 0., 0., 0.];
        for (w, sun) in [(9, Vec3::X), (1, Vec3::Z)] {
            assert_eq!(sun_visibility(&h, w, sun+Vec3::Y), [1.,0.,0.,0.,1.,1.,1.,1.,1.]);
            assert_eq!(sun_visibility(&h, w, -sun+Vec3::Y), [1.,1.,1.,1.,1.,0.,0.,0.,1.]);
        }
        let mut grid = [0.; 25];
        grid[12] = 5.;
        let lit = sun_visibility(&grid, 5, vec3(1., 1., -1.));
        assert_eq!(lit[20], 0.);
        assert_eq!(lit[4], 1.);
        assert_eq!(lit[21], 1.);
        grid[4] = 20.;
        assert_eq!(sun_visibility(&grid, 5, vec3(1.,1.,-1.))[12],0.);
        assert_eq!(sun_visibility(&grid, 5, Vec3::Y), [1.;25]);
    }

    #[test]
    fn daylight_horizon_matches_exhaustive_scan() {
        let w = 13;
        let d = 9;
        let mut grid: Vec<_> = (0..w*d).map(|i| ((i*37)%23) as f32 * 0.3).collect();
        grid[49] = EMPTY;
        let sky = sky_visibility(&grid, w);
        for i in 0..grid.len() {
            if grid[i] == EMPTY { continue; }
            let mut expected = 0.;
            for (dx,dz) in [(1,0), (0,1), (1,1), (1,-1), (-1,0), (0,-1), (-1,-1), (-1,1)] {
                let mut slope = 0_f32;
                for j in 1.. {
                    let x = (i%w) as i32 + j*dx;
                    let z = (i/w) as i32 + j*dz;
                    if x < 0 || z < 0 || x >= w as i32 || z >= d as i32 { break; }
                    let dy = grid[z as usize*w+x as usize] - grid[i];
                    slope = slope.max(dy / (j as f32 * ((dx*dx+dz*dz) as f32).sqrt()));
                }
                expected += 0.125 / (1.+slope*slope);
            }
            assert!((sky[i]-expected).abs()<1e-5, "cell {i}: {} vs {expected}",sky[i]);
        }
    }

    #[test]
    fn daylight_model_blocks_cells_but_not_its_whole_box() {
        let mut t = TerrainData {
            vary: None, contact: None,
            ground: Ground { origin: [-8,2], width: 6, depth: 6, height_mm: vec![0;36],
                             water_mm: vec![0;36], standable: vec![1;36], tops: None, upper: vec![] },
            travel: TravelParameters::NON_ZONE, paint_warp: 0., transfers: Default::default(),
            environment: None, cover: None, colour: None, rock: None,
            scene: None, haze_colour: None, regions: vec![0;36], materials: vec![], cliff: None,
            distances: [1.,2.,10.], light: None,
        };
        let mut models = Models::default();
        models.kinds.push(Kind {
            id: "roof".into(), path: Default::default(), surface: None,
            lo: Vec3::ZERO, hi: Vec3::splat(4.),
            model: Shape::Rigid(Painted {
                mesh: vec![[0.,2.,0.,1.,1.,1.], [4.,2.,0.,1.,1.,1.], [0.,2.,4.,1.,1.,1.]],
                ..Default::default()
            }),
        });
        models.placed.push(Placed {
            kind: 0, marker: 0, solid: false, yaw: 0.,
            at: Affine3A::from_translation(vec3(-7.,0.,3.)),
            lo: vec3(-7.,2.,3.), hi: vec3(-3.,2.,7.),
        });
        let mut mask = [255;36];
        mask[4] = 100;
        mask[5] = 0;
        let light = bake(&t, &models, Vec3::Y, Some(&mask));
        assert_eq!(light[7][0],0);
        assert_eq!(light[7][2],255);
        assert!(light[7][1] < light[7][3]);
        assert!(light[6][1] < 255);
        assert_eq!(light[28][0],255);
        assert_eq!(light[4][0],100);
        assert_eq!(light[5][0],0);
        let tilted = bake(&t, &models, vec3(1.,1.,0.).normalize(), None);
        assert_eq!(tilted[6][0],0);
        assert_eq!(tilted[9][0],255);

        t.environment = Some(serde_json::from_str(r#"{"bounce":{"strength":1,"sky":2}}"#).unwrap());
        let dark = bake(&t, &models, Vec3::Y, Some(&mask));
        assert!(dark[7][1] < light[7][1]);
        t.environment.as_mut().unwrap().bounce.as_mut().unwrap().sky = 0.;
        let open = bake(&t, &models, Vec3::Y, Some(&mask));
        assert_eq!(open[7], [0,255,255,255]);

        // Red ground illuminated through one break fills the next cell.
        // A 2 m intervening wall cuts off that transfer.
        t.colour = Some(vec![[255,0,0,0];36]);
        mask.fill(0);
        mask[13] = 255;
        let direct = bake(&t, &Models::default(), Vec3::Y, Some(&mask));
        let fill = bounce::bake(&t,Vec3::Y,&direct);
        assert!(fill[14][0] > fill[15][0] && fill[15][0] > 0);
        assert_eq!(&fill[14][1..], &[0,0,0]);
        t.ground.height_mm[14] = 2000;
        assert_eq!(bounce::bake(&t,Vec3::Y,&direct)[15], [0;4]);
        assert!(bounce::bake(&t,Vec3::Y,&[[0;4];36]).iter().all(|p| *p == [0;4]));
    }

    #[test]
    fn daylight_real_plan() -> anyhow::Result<()> {
        let Some(path) = std::env::var_os("GW_DAYLIGHT_PLAN") else { return Ok(()); };
        let place = super::super::read(std::path::Path::new(&path))?;
        let t = place.level.terrain.as_deref().unwrap();
        let light = t.light.as_ref().unwrap();
        let sun = light.sun.unwrap().direction().into();
        let start = std::time::Instant::now();
        let pixels = bake(t, &place.models, sun, light.breaks.as_deref());
        let elapsed = start.elapsed();
        if t.environment.as_ref().is_some_and(|e| e.bounce.is_some()) {
            let start = std::time::Instant::now();
            let fill = bounce::bake(t,sun,&pixels);
            let elapsed = start.elapsed();
            let shaded = fill.iter().zip(&pixels).filter(|(v,p)| p[0]<32 && v[0]>8).count();
            println!("Bounce {elapsed:?}, {shaded} shaded cells receive fill");
            assert_eq!(fill.len(), pixels.len());
            // Optional CPU-only inspection of the two RGBA8 grid planes.
            if let Some(path) = std::env::var_os("GW_DAYLIGHT_DUMP") {
                use std::io::Write;
                let mut out = std::fs::File::create(path)?;
                out.write_all(pixels.as_flattened())?;
                out.write_all(fill.as_flattened())?;
            }
        }
        assert_eq!(pixels.len(), t.ground.height_mm.len());
        let shadow = pixels.iter().filter(|p| p[0]==0).count();
        let models = pixels.iter().filter(|p| p[0]<p[2]).count();
        let bright = pixels.iter().filter(|p| p[0]>200).count();
        println!("Baked {} cells with {} placements in {elapsed:?}, {shadow} dark, {models} model shadows, {bright} bright",
            pixels.len(), place.models.placed.len());
        Ok(())
    }
}
