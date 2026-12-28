//! One cell-centred, clamp-filtered ground lookup. Fold the static lighting
//! cues into RGB before filtering. Wetness is independent of RGB coverage.
use super::*;
use crate::materials::filter::SRGB;
use gw_assets::blockout::TerrainData;
use image::{Rgba, Rgba32FImage};

fn shoreline(t: &TerrainData) -> Vec<f32> {
    let g = &t.ground;
    let (w, h) = (g.width, g.depth);
    let mut wet = vec![0_f32; w*h];
    for i in 0..wet.len() {
        let Some(level) = t.water_level(i) else { continue };
        wet[i] = 1.;
        let (x,z) = (i%w, i/w);
        // Only shore cells have to spread dampness to the bank.
        if x>0 && z>0 && x+1<w && z+1<h &&
            [i-1,i+1,i-w,i+w].iter().all(|&j| t.water_level(j).is_some()) {
            continue;
        }
        for v in z.saturating_sub(3)..=(z+3).min(h-1) {
            for u in x.saturating_sub(3)..=(x+3).min(w-1) {
                let j = v*w+u;
                if wet[j]>=1. || t.hole(j) { continue; }
                let d2 = (x.abs_diff(u).pow(2)+z.abs_diff(v).pow(2)) as f32;
                let rise = (t.bed(j) as i64-level).abs() as f32*0.001;
                // A shelf high above the water stays dry, even on the rim.
                let damp = (1.-d2/12.25).max(0.)*(1.-rise/1.35).max(0.);
                wet[j] = wet[j].max(damp);
            }
        }
    }
    wet
}

// Eight horizons at logarithmic radii. The opposite rays also give a
// second difference: zero on a plane, positive at the bottom of a rut.
fn shade(bed: &[f32], width: i32, depth: i32, x: i32, z: i32, y: f32, horizons: bool) -> f32 {
    let mut curvature = 0.;
    let mut blocked = 0.;
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    for (dx,dz,scale) in [(1,0,1.),(0,1,1.),(1,1,diagonal),(1,-1,diagonal)] {
        let mut left = -1_f32;
        let mut right = -1_f32;
        for (r,weight) in [(1,0.50),(4,0.32),(12,0.18),(32,0.),(80,0.),(160,0.)] {
            if !horizons && weight == 0. { break; }
            let slope = |s:i32| {
                let u = x+s*dx;
                let v = z+s*dz;
                if u<0 || v<0 || u>=width || v>=depth { return f32::NAN; }
                (bed[(v*width+u) as usize]-y)*(scale/r as f32)
            };
            let a = slope(-r);
            let b = slope(r);
            left = left.max(a);
            right = right.max(b);
            if weight>0. && a.is_finite() && b.is_finite() {
                curvature += weight*((a+b)*2.).clamp(-1.,1.);
            }
        }
        if !horizons { continue; }
        // Subtract the downhill opening from the uphill horizon. This
        // avoids treating a tilted plane as the floor of a valley.
        let horizon = |s:f32| s/(0.55+s.abs());
        blocked += (horizon(left)+horizon(right)).max(0.);
    }
    (1.-0.055*curvature)*(1.-0.065*blocked)
}

fn bake(t: &TerrainData) -> Rgba32FImage {
    let (w,h) = (t.ground.width as u32,t.ground.depth as u32);
    let bed: Vec<_> = (0..t.regions.len()).map(|i| {
        if t.hole(i) { f32::NAN } else { t.bed(i) as f32*0.001 }
    }).collect();
    let wet = shoreline(t);
    // Fixed daylight already attenuates ambient light by the visible sky.
    // Keep local curvature in both cases.
    let horizons = !t.light.as_ref().is_some_and(|light| light.bake);
    let lut = &SRGB.decode;
    Rgba32FImage::from_fn(w,h,|x,z| {
        let i = (z*w+x) as usize;
        let gain = if bed[i].is_finite() {
            shade(&bed,w as i32,h as i32,x as i32,z as i32,bed[i],horizons)
        } else { 1. };
        // With no picture RGB stores just the gain, with headroom for
        // pale crests. The shader supplies the material means and tints.
        let ([r,g,b],water) = match &t.colour {
            Some(c) => {
                let [r,g,b,a] = c[i];
                ([r,g,b].map(|v|lut[v as usize] as f32/65535.),a as f32/255.)
            }
            None => ([0.5;3],0.),
        };
        Rgba([r*gain,g*gain,b*gain,water.max(wet[i])])
    })
}

// Average in linear light, without premultiplying by wetness. Non-square
// and odd dimensions retain their entire footprint (the Moor is 1000²).
fn pyramid(mut pixels: Rgba32FImage) -> Vec<image::RgbaImage> {
    let mut levels = Vec::new();
    let table = &SRGB.encode;
    loop {
        let (w,h) = pixels.dimensions();
        levels.push(image::RgbaImage::from_fn(w,h,|x,y| {
            let [r,g,b,a] = pixels.get_pixel(x,y).0;
            let [r,g,b] = [r,g,b].map(|v|table[(v.clamp(0.,1.)*65535.+0.5) as usize]);
            Rgba([r,g,b,(a*255.+0.5) as u8])
        }));
        if w==1 && h==1 { break; }
        pixels = image::imageops::resize(&pixels,(w/2).max(1),(h/2).max(1),image::imageops::FilterType::Triangle);
    }
    levels
}

// Only a dense rule can blanket the material. The contact field uses
// 1-exp(-density/3), so nine roots/m² can reach 95% of its cover term.
// Sparse rules on the track and stone must not switch off their relief.
fn cover_params(t: &TerrainData) -> [f32;4] {
    let (Some(data), Some(contact)) = (&t.cover, t.contact) else { return [0.;4] };
    let mut mask = 0u32;
    for (i,m) in t.materials.iter().enumerate() {
        if data.spec.rules.iter().any(|r| r.density>=9. && r.on.contains(&m.name)) {
            mask |= 1<<i;
        }
    }
    [mask as f32,contact.cover,0.,0.]
}

pub(super) struct GroundColour {
    pub painted: bool,
    pub view: w::TextureView,
    pub sampler: w::Sampler,
    pub contact: w::Texture,
    pub contact_view: w::TextureView,
    pub data: w::Buffer,
}

impl GroundColour {
    pub fn new(r: &Renderer, terrain: Option<&TerrainData>, means: &[[f32;3]], packed: bool) -> Result<Self,String> {
        let d = r.device();
        let mut params = [[0_f32;4];9];
        let mut boundary = None;
        let levels = if let Some(t) = terrain {
            if t.ground.width.max(t.ground.depth)>d.limits().max_texture_dimension_2d as usize {
                return Err("terrain colour grid exceeds the device texture size".into());
            }
            let [x,z] = t.ground.origin;
            params[0] = [x as f32,z as f32,t.colour.is_some() as u8 as f32,t.contact.is_some() as u8 as f32];
            if let Some(v) = t.vary {
                params[7] = [v.cell.recip(),v.turn*std::f32::consts::TAU,v.blend,packed as u8 as f32];
            }
            for (i,m) in t.materials.iter().enumerate() {
                let [r,g,b] = means[i];
                let depth = if m.height.is_some() { m.depth/m.size } else { -1. };
                params[1+i] = [r,g,b,depth];
            }
            params[8] = cover_params(t);
            let mut paint = bake(t);
            if t.rock.is_some_and(|r| r.skin) {
                boundary = Some(pyramid(rock::boundary::bake(t,&mut paint)));
            }
            pyramid(paint)
        } else {
            vec![image::RgbaImage::new(1,1)]
        };
        let texture = d.create_texture(&w::TextureDescriptor {
            label: Some("Ground albedo and wetness"),
            size: w::Extent3d { width: levels[0].width(), height: levels[0].height(), depth_or_array_layers: 1+u32::from(boundary.is_some()) },
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: w::TextureFormat::Rgba8UnormSrgb,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let upload = |layer, mip, pixels:&image::RgbaImage| {
            let (width,height) = pixels.dimensions();
            let mut dest = texture.as_image_copy();
            dest.mip_level = mip;
            dest.origin.z = layer;
            r.queue().write_texture(dest, pixels.as_raw(), w::TexelCopyBufferLayout {
                offset: 0, bytes_per_row: Some(4*width), rows_per_image: None,
            }, w::Extent3d { width, height, depth_or_array_layers: 1 });
        };
        for (mip,pixels) in levels.iter().enumerate() {
            upload(0,mip as u32,pixels);
            if let Some(field) = &boundary { upload(1,mip as u32,&field[mip]); }
        }
        // Keep the same normalised coordinates as the colour field. Only
        // exceptionally long grids need a coarser contact level on this GPU.
        let mut size = if params[0][3]>0. { 4 } else { 1 };
        let (width,height) = if params[0][3]>0. { levels[0].dimensions() } else { (1,1) };
        while width.max(height)*size>d.limits().max_texture_dimension_2d { size/=2; }
        let contact = d.create_texture(&w::TextureDescriptor {
            label: Some("Ground contact shade"),
            size: w::Extent3d { width: width*size, height: height*size, depth_or_array_layers: 1 },
            mip_level_count: size.ilog2()+1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: w::TextureFormat::R8Unorm,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Ok(Self {
            painted: params[0][2]>0.,
            contact_view: contact.create_view(&Default::default()),
            contact,
            view: texture.create_view(&w::TextureViewDescriptor {
                dimension: Some(w::TextureViewDimension::D2Array), ..Default::default()
            }),
            sampler: d.create_sampler(&w::SamplerDescriptor {
                label: Some("Ground field, clamped at zone edges"),
                mag_filter: w::FilterMode::Linear,
                min_filter: w::FilterMode::Linear,
                mipmap_filter: w::FilterMode::Linear,
                anisotropy_clamp: if terrain.is_some_and(|t| t.vary.is_some()) { 8 } else { 1 },
                ..Default::default()
            }),
            data: d.create_buffer_init(&w::util::BufferInitDescriptor {
                label: Some("Ground colour origin, material means and relief"),
                contents: bytemuck::cast_slice(&params),
                usage: w::BufferUsages::UNIFORM | w::BufferUsages::COPY_DST,
            }),
        })
    }
}

pub(super) fn load(
    renderer: &Renderer, maps: &[[&[u8]; 3]; 6], zone: Option<&TerrainData>, progress: Option<&Progress>,
) -> Result<(w::Texture, w::Sampler, GroundColour), String> {
    let d = renderer.device();
    let dimensions = image::ImageReader::new(std::io::Cursor::new(maps[0][0]))
        .with_guessed_format().map_err(|e|e.to_string())?
        .into_dimensions().map_err(|e|e.to_string())?;
    let side = match dimensions {
        (512,512) | (1024,1024) => dimensions.0,
        _ => return Err("expected terrain maps of 512x512 or 1024x1024".into()),
    };
    let (material_array, repeat, means, packed) = crate::materials::create_array(
        d,
        renderer.queue(),
        maps,
        side,
        renderer.info.backend == w::Backend::Gl,
        renderer.material_cache.as_deref(),
        progress,
        zone.is_some_and(|t| t.vary.is_some()),
    )?;
    // Looking along a cliff leaves very different pixel footprints
    // along and across the wall. Preserve detail on the short axis.
    let repeat = if zone.is_some() {
        d.create_sampler(&w::SamplerDescriptor {
            address_mode_u: w::AddressMode::Repeat,
            address_mode_v: w::AddressMode::Repeat,
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            mipmap_filter: w::FilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        })
    } else { repeat };
    let colour = GroundColour::new(renderer,zone,&means,packed)?;
    Ok((material_array, repeat, colour))
}

fn contact_mip(pixels: &image::GrayImage) -> image::GrayImage {
    let (w,h) = pixels.dimensions();
    let src = pixels.as_raw();
    image::GrayImage::from_fn(w/2,h/2,|x,y| {
        let i = (2*y*w+2*x) as usize;
        let j = i+w as usize;
        let sum = src[i] as u16+src[i+1] as u16+src[j] as u16+src[j+1] as u16;
        image::Luma([((sum+2)/4) as u8])
    })
}

impl Landscape {
    // Individual live replacements upload ordinary three-layer materials.
    // Return the whole set to separate ORM until the next full map load.
    pub(super) fn unpack_ground(&self, queue: &w::Queue) {
        let Some(full) = &self.full else { return };
        queue.write_buffer(&full.bindings.colour.data, 7*16+12, &0_f32.to_ne_bytes());
    }

    pub(crate) fn set_ground_contact(&self, r: &Renderer, mut pixels: image::GrayImage) {
        let Some(full) = &self.full else { return };
        let texture = &full.bindings.colour.contact;
        while pixels.width()>texture.width() { pixels = contact_mip(&pixels); }
        for mip in 0..texture.mip_level_count() {
            if mip>0 { pixels = contact_mip(&pixels); }
            let (width,height) = pixels.dimensions();
            let mut dest = texture.as_image_copy();
            dest.mip_level = mip;
            r.queue().write_texture(dest,pixels.as_raw(),w::TexelCopyBufferLayout {
                offset: 0, bytes_per_row: Some(width), rows_per_image: None,
            },w::Extent3d { width,height,depth_or_array_layers: 1 });
        }
    }

    // Reload may change the grid, origin, authored colours or tile resolution.
    // Keep the decal images already installed on this stage.
    pub(crate) fn replace_ground_maps(&mut self, r: &Renderer, maps: &[[&[u8];3];6], zone: Option<&TerrainData>) -> Result<(),String> {
        let (array, repeat, colour) = load(r,maps,zone,None)?;
        let full = self.full.as_deref_mut().ok_or("expected the full landscape for a zone")?;
        full.bindings.textures = array.create_view(&Default::default());
        full.bindings.repeat = repeat;
        full.bindings.colour = colour;
        full.material_array = array;
        self.rebind_surfaces(r.device());
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use gw_assets::blockout::{Plan, SceneGrid};

    pub(in crate::landscape) fn flat(width: i32, depth: i32) -> TerrainData {
        let plan: Plan = serde_json::from_str(r#"{
            "version":1,"unit":1,"palette":{"turf":[0.1,0.2,0.3]},
            "terrain":{"zone":"test","travel":"foot","materials":["turf"]},"steps":[]
        }"#).unwrap();
        let mut data = b"GWGROUND".to_vec();
        for value in [1,64,-31,-10,width,depth,1000,0] { data.extend(value.to_le_bytes()); }
        let n = (width*depth) as usize;
        data.resize(64+8*n,0);
        data.resize(64+9*n,1);
        let level = plan.build_with_travel(std::path::Path::new("."),Some(&data),
            Some(("foot",gw_assets::zone_ground::TravelParameters::NON_ZONE))).unwrap();
        std::sync::Arc::try_unwrap(level.terrain.unwrap()).unwrap()
    }

    #[test]
    fn march_only_uses_contact_on_carpet_materials() {
        use gw_assets::blockout::{CoverData,Contact};
        let mut t = flat(1,1);
        t.contact = Some(Contact::default());
        t.cover = Some(CoverData {
            spec: serde_json::from_str(r#"{"rules":[
                {"id":"mat","on":["turf"],"models":{"blade":1},"density":34},
                {"id":"flowers","on":["clay"],"models":{"flower":1},"density":1.5}
            ]}"#).unwrap(),
            masks: vec![None,None], clear: vec![0], materials: vec!["turf".into(),"clay".into()],
        });
        t.materials.push(gw_assets::blockout::TerrainMaterial {
            name:"clay".into(), tint:[1.;3], size:2., maps:[None,None,None], height:None, depth:0.04,
        });
        assert_eq!(cover_params(&t),[1.,0.4,0.,0.]);
        t.materials.swap(0,1);
        assert_eq!(cover_params(&t)[0],2.);
        t.contact = None;
        assert_eq!(cover_params(&t),[0.;4]);
    }

    #[test]
    fn unpainted_bake_models_crest_rut_horizon_and_holes() {
        let mut t = flat(101,101);
        let i = 50*101+50;
        let centre = |t:&TerrainData| bake(t).get_pixel(50,50)[0];
        assert_eq!(centre(&t),0.5);
        t.ground.height_mm[i] = -250;
        assert!(centre(&t)<0.45);
        t.ground.height_mm[i] = 250;
        assert!(centre(&t)>0.55);
        let mut scene = SceneGrid { height_mm: vec![0;10201], water_level_mm: vec![i32::MIN;10201], holes: vec![0;10201] };
        for (k,h) in scene.height_mm.iter_mut().enumerate() {
            if (k%101).abs_diff(50)>20 { *h = 80000; }
        }
        t.scene = Some(scene);
        assert!(centre(&t)<0.45);
        t.light = Some(gw_assets::blockout::light::ZoneLight {
            sun: None, bake: true, breaks: None, shafts: vec![], mist: vec![],
        });
        assert_eq!(centre(&t),0.5);
        t.scene.as_mut().unwrap().height_mm[i] = -250;
        assert!(centre(&t)<0.45);
        t.scene.as_mut().unwrap().height_mm[i] = 0;
        t.light = None;
        for (k,h) in t.scene.as_mut().unwrap().holes.iter_mut().enumerate() {
            if (k%101).abs_diff(50)>20 { *h = 1; }
        }
        assert_eq!(centre(&t),0.5);
    }

    #[test]
    fn wetness_tracks_scene_banks_and_preserves_painted_dry_rgb() {
        let mut t = flat(9,3);
        t.ground.water_mm[0] = 150;
        assert_eq!(shoreline(&t)[0],1.);
        let mut scene = SceneGrid { height_mm: vec![0;27], water_level_mm: vec![i32::MIN;27], holes: vec![0;27] };
        scene.water_level_mm[13] = 80;
        scene.height_mm[14] = 2200;
        t.scene = Some(scene);
        t.colour = Some(vec![[64,128,32,0];27]);
        t.colour.as_mut().unwrap()[26][3] = 124;
        let raster = bake(&t);
        assert_eq!(raster.get_pixel(0,0)[3],0.);
        assert!(raster.get_pixel(3,1)[3]>0.8);
        assert_eq!(raster.get_pixel(4,1)[3],1.);
        assert_eq!(raster.get_pixel(5,1)[3],0.);
        assert_eq!(raster.get_pixel(8,2)[3],124./255.);
        let mut t = flat(9,3);
        t.colour = Some(vec![[64,128,32,0];27]);
        let levels = pyramid(bake(&t));
        assert_eq!(levels.last().unwrap().dimensions(),(1,1));
        assert!(levels.iter().all(|l|l.pixels().all(|p|p.0==[64,128,32,0])));
    }

    #[test]
    fn contact_mips_keep_cell_centres() {
        let pixels = image::GrayImage::from_fn(12,4,|x,y|image::Luma([(x+12*y) as u8]));
        let half = contact_mip(&pixels);
        assert_eq!(half.dimensions(),(6,2));
        assert_eq!(contact_mip(&half).as_raw(),&[20,24,28]);
    }

    #[test]
    fn crag_rim_shares_paint_normal_and_materials_across_steep_turf() {
        let mut t = flat(12,10);
        t.cliff = Some(1);
        for (i,h) in t.ground.height_mm.iter_mut().enumerate() { *h = (i/12) as i32*3000; }
        let mut paint = Rgba32FImage::from_fn(12,10,|x,_| {
            if x<6 { Rgba([0.,1.,0.,0.2]) } else { Rgba([1.,0.,0.,0.8]) }
        });
        let before = paint.clone();
        let turf = rock::boundary::bake(&t,&mut paint);
        assert!(turf.pixels().all(|p| p[2]==0.));
        assert_eq!(paint,before);
        for (i,m) in t.regions.iter_mut().enumerate() { *m = u8::from(i%12>=6); }
        let field = rock::boundary::bake(&t,&mut paint);
        for (x,w) in [(4,0.),(5,1./6.),(6,5./6.),(7,1.)] {
            let [nx,nz,weight,pair] = field.get_pixel(x,4).0;
            assert!((nx-0.5).abs()<1e-6 && (nz-0.125).abs()<1e-6);
            assert!((weight-w).abs()<1e-6);
            assert_eq!((pair*255.).round() as u8,2|(1<<3));
            let [r,g,_,wet] = paint.get_pixel(x,4).0;
            assert!((r-w).abs()<1e-6 && (g+w-1.).abs()<1e-6);
            assert_eq!(wet,before.get_pixel(x,4)[3]);
        }
        let levels = pyramid(field);
        assert_eq!(levels[0].get_pixel(5,4)[3],10);
        let a = levels[1].get_pixel(2,2)[2];
        let b = levels[1].get_pixel(3,2)[2];
        assert!(0<a && a<b && b<255);
        // Material coverage is unchanged on a level bench.
        t.ground.height_mm.fill(0);
        let bench = rock::boundary::bake(&t,&mut paint);
        assert_eq!(bench.get_pixel(6,4)[2],5./6.);
    }

    #[test]
    fn real_grid_bake_if_supplied() -> anyhow::Result<()> {
        let Some(path) = std::env::var_os("GW_COLOUR_PLAN") else {return Ok(())};
        let place = crate::desktop::level::read(std::path::Path::new(&path))?;
        let t = place.level.terrain.unwrap();
        let start = std::time::Instant::now();
        let mut pixels = bake(&t);
        if t.rock.is_some_and(|r| r.skin) {
            let now = std::time::Instant::now();
            let field = rock::boundary::bake(&t,&mut pixels);
            let mixed = field.pixels().filter(|p| p[2]>0. && p[2]<1.).count();
            let levels = pyramid(field);
            eprintln!("{mixed} crag boundary cells including mip chain {:?}",now.elapsed());
            assert_eq!(levels.last().unwrap().dimensions(),(1,1));
        }
        let baked = start.elapsed();
        let levels = pyramid(pixels);
        eprintln!("{}x{} bake {:?}, including mip chain {:?}",t.ground.width,t.ground.depth,baked,start.elapsed());
        assert_eq!(levels.last().unwrap().dimensions(),(1,1));
        Ok(())
    }
}
