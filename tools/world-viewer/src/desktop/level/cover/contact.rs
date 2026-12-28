//! A fixed field of ground shade, independent of resident tiles and draw ranges.
use super::*;
use gw_assets::blockout::Contact;
use image::GrayImage;

impl Cover {
    /// `boxes`: the placed models. `plants` false leaves out the shade of plants that are not drawn.
    pub(in crate::desktop::level) fn contact(&self, t: &TerrainData, boxes: &[(Vec3,Vec3)],
                                            settings: Contact, centre: Vec2, plants: bool) -> GrayImage {
        let g = &t.ground;
        let origin = vec2(g.origin[0] as f32,g.origin[1] as f32);
        let w = 4*g.width;
        let mut map = GrayImage::new(w as u32,4*g.depth as u32);
        if settings.cover>0. && let Some(data) = &t.cover {
            // Disjoint horizontal bands. Each worker owns its output, and
            // the feather runs across band boundaries after they all join.
            let workers = std::thread::available_parallelism().map_or(1,usize::from).min(6);
            let rows = g.depth.div_ceil(workers).max(32);
            std::thread::scope(|scope| {
                for (band,pixels) in map.as_mut().chunks_mut(4*w*rows).enumerate() {
                    scope.spawn(move || {
                        let mut active = Vec::with_capacity(self.grower.rules.len());
                        for (row,strip) in pixels.chunks_exact_mut(4*w).enumerate() {
                            let z = band*rows+row;
                            for x in 0..g.width {
                                let i = z*g.width+x;
                                active.clear();
                                for (window,rule) in self.grower.rules.iter().zip(&data.spec.rules) {
                                    if !plants && dresses(rule) { continue; }
                                    let rate = rule.density*window.filter.chance(t,rule,&self.grower.water,i);
                                    if rate>0. { active.push((&window.filter,rule,rate)); }
                                }
                                if active.is_empty() { continue; }
                                let cell = origin+vec2(x as f32,z as f32);
                                let mut surface = None;
                                let mut shade = |p| {
                                    let mut density = 0.;
                                    for &(filter,rule,rate) in &active {
                                        if !filter.in_bed(rule,p) { continue; }
                                        let ground = surface.get_or_insert_with(|| grow::Surface::new(t,x,z));
                                        if ground.root(rule,p).is_some() { density+=rate; }
                                    }
                                    // Expected coverage for a root patch of 1/3 m².
                                    let amount = settings.cover*(1.-(-density/3.).exp());
                                    (255.*amount+0.5) as u8
                                };
                                // Preserve every quarter-metre sample near the start.
                                // Farther out evaluate the same rules once per cell.
                                if (cell+0.5).distance_squared(centre)<=72.*72. {
                                    for j in 0..4 {
                                        for k in 0..4 {
                                            let p=cell+(vec2(k as f32,j as f32)+0.5)*0.25;
                                            strip[j*w+4*x+k]=shade(p);
                                        }
                                    }
                                } else {
                                    let value=shade(cell+0.5);
                                    for j in 0..4 { strip[j*w+4*x..j*w+4*x+4].fill(value); }
                                }
                            }
                        }
                    });
                }
            });
            soften(map.as_mut(),w);
        }
        if settings.strength>0. {
            for &(lo,hi) in boxes {
                let centre = (hi+lo).xz()*0.5-origin;
                stamp(&mut map,centre,hi-lo,settings);
            }
        }
        map
    }
}

// Separable quarter-metre feather on hard mask edges, one row of scratch.
fn soften(pixels: &mut [u8], w: usize) {
    let filter = |a:u8, b:u8, c:u8| ((a as u16+2*b as u16+c as u16+2)/4) as u8;
    for row in pixels.chunks_exact_mut(w) {
        let mut prev = row[0];
        for x in 0..w {
            let value = row[x];
            row[x] = filter(prev,value,row[(x+1).min(w-1)]);
            prev = value;
        }
    }
    let mut prev = pixels[..w].to_vec();
    for y in (0..pixels.len()).step_by(w) {
        let next = (y+w).min(pixels.len()-w);
        for x in 0..w {
            let value = pixels[y+x];
            pixels[y+x] = filter(prev[x],value,pixels[next+x]);
            prev[x] = value;
        }
    }
}

fn stamp(map: &mut GrayImage, centre: Vec2, extent: Vec3, settings: Contact) {
    // RMS half-width for a circular footprint. Keep tiny props visible
    // even when their origin falls between the four nearest texel centres.
    let radius = extent.xz().length()*std::f32::consts::FRAC_1_SQRT_2*0.5;
    let reach = (radius*settings.reach*4.).max(1.);
    let strength = settings.strength*(0.55+0.45*extent.y.clamp(0.,1.));
    let c = centre*4.-0.5;
    let lo = (c-reach).ceil().as_uvec2();
    let hi = (c+reach+1.).floor().as_uvec2();
    for y in lo.y..hi.y.min(map.height()) {
        for x in lo.x..hi.x.min(map.width()) {
            let d = c.distance(vec2(x as f32,y as f32))/reach;
            if d>=1. { continue; }
            let shade = strength*(1.-d*d*(3.-2.*d));
            let pixel = &mut map.get_pixel_mut(x,y)[0];
            *pixel = (*pixel).max((255.*shade+0.5) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_soft_radius_and_height() {
        let mut map = GrayImage::new(16,16);
        let at = vec2(1.125,1.125);
        let settings = Contact { reach: 1., ..Default::default() };
        stamp(&mut map,at,vec3(2.,0.1,2.),settings);
        let low = map.get_pixel(4,4)[0];
        stamp(&mut map,at,vec3(2.,2.,2.),settings);
        assert!(low>0 && low<153);
        assert_eq!(map.get_pixel(4,4)[0],153);
        assert_eq!(map.get_pixel(8,4)[0],0);
        assert!((76..=77).contains(&map.get_pixel(6,4)[0]));
        stamp(&mut map,vec2(-0.125,0.),Vec3::ONE,settings);
        assert!(map.get_pixel(0,0)[0]>0);
    }

    fn filters(t: &TerrainData) -> Result<Cover> {
        let data = t.cover.as_ref().unwrap();
        let mut cover = Cover::default();
        cover.grower.water = grow::water_distances(t);
        for i in 0..data.spec.rules.len() {
            cover.grower.rules.push(Window { filter: Filter::new(data,i)?, heights: vec![],
                tiles: BTreeMap::new(), previous: None });
        }
        Ok(cover)
    }

    #[test]
    fn contact_density_respects_clear_and_clumps() -> Result<()> {
        let mut t = super::super::tests::fixture(Path::new("."),false)?;
        let settings = Contact::default();
        let bake = |t: &TerrainData| -> Result<_> { Ok(filters(t)?.contact(t,&[],settings,Vec2::ZERO,true)) };
        let full = bake(&t)?;
        assert_eq!(full.dimensions(),(128,64));
        assert!(full.as_raw().iter().all(|&v| (49..=50).contains(&v)));
        t.cover.as_mut().unwrap().clear = vec![0;512];
        t.cover.as_mut().unwrap().clear[0] = 1;
        assert_eq!(bake(&t)?.get_pixel(1,1)[0],0);
        t.cover.as_mut().unwrap().spec.rules[0].clumps.fill = 0.5;
        let beds = bake(&t)?;
        assert_eq!(beds,bake(&t)?);
        let distant = filters(&t)?.contact(&t,&[],settings,Vec2::splat(200.),true);
        assert_ne!(beds, distant);
        assert_eq!(distant,filters(&t)?.contact(&t,&[],settings,Vec2::splat(200.),true));
        assert_eq!(distant.get_pixel(1,1)[0],0);
        let shaded = beds.as_raw().iter().filter(|&&v|v>0).count();
        assert!((1000..8000).contains(&shaded));
        // With the plants switched off the ground has none of their shade, and keeps the stones'.
        let bare = filters(&t)?.contact(&t,&[],settings,Vec2::ZERO,false);
        assert!(bare.as_raw().iter().all(|&v| v==0));
        t.cover.as_mut().unwrap().spec.rules[0].two_sided = Some(false);
        assert_eq!(filters(&t)?.contact(&t,&[],settings,Vec2::ZERO,false),bake(&t)?);
        Ok(())
    }

    #[test]
    fn contact_real_plan() -> Result<()> {
        let Some(path) = std::env::var_os("GW_CONTACT_PLAN") else { return Ok(()); };
        let place = crate::desktop::level::read(Path::new(&path))?;
        let t = place.level.terrain.as_deref().unwrap();
        let cover = filters(t)?;
        let centre = crate::desktop::level::start(&place.level).map_or(Vec2::ZERO,|(p,_)|p.xz());
        let start = std::time::Instant::now();
        let map = cover.contact(t,&place.models.placed.iter().map(|p|(p.lo,p.hi)).collect::<Vec<_>>(),t.contact.unwrap(),centre,true);
        let elapsed = start.elapsed();
        let dark = map.as_raw().iter().filter(|&&x| x>0).count();
        assert!(dark>0 && dark<map.as_raw().len());
        let mut foreground = vec![];
        for z in -15..0 {
            for x in -8..8 {
                if let Some(i) = t.ground.index(x as f32,z as f32) {
                    let u = (i%t.ground.width) as u32*4;
                    let v = (i/t.ground.width) as u32*4;
                    for j in 0..16 { foreground.push(map.get_pixel(u+j%4,v+j/4)[0]); }
                }
            }
        }
        if !foreground.is_empty() {
            let sum: usize = foreground.iter().map(|&v| v as usize).sum();
            eprintln!("Foreground 16 x 15m, {} of {} shaded, mean {:.2}%, max {:.2}%",
                foreground.iter().filter(|&&v|v>0).count(),foreground.len(),
                sum as f32*100./(255.*foreground.len() as f32),
                *foreground.iter().max().unwrap() as f32*100./255.);
        }
        eprintln!("Contact {:?}, {} bytes, {} shaded, {} models in {elapsed:?}",
            map.dimensions(),map.as_raw().len(),dark,place.models.placed.len());
        Ok(())
    }
}
