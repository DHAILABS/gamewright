//! CPU-only tests, including optional counts at fixed reviewer eyes.
use super::*;
use glam::Mat4;
use gw_assets::blockout::SceneGrid;
use serde_json::json;

pub(super) fn fixture(dir: &Path, clear: bool) -> Result<TerrainData> {
    let (_,level) = build_fixture(dir,clear,false)?;
    Ok(std::sync::Arc::try_unwrap(level.terrain.unwrap()).unwrap())
}

fn build_fixture(dir: &Path, clear: bool, colour: bool) -> Result<(Plan,Level)> {
    let mut value = json!({
        "version":1,"unit":1,"steps":[],"palette":{"grass":[0.2,0.3,0.1],"rock":[0.1,0.1,0.1]},
        "models":{"a":{"path":"a.glb"},"b":{"path":"b.glb"}},
        "terrain":{"file":"unused","materials":["grass","rock"],"cover":{"seed":7,"rules":[
            {"id":"test","models":{"a":3,"b":1},"on":["grass"],"density":2,
             "spacing":0.38,"clumps":{"size":8,"fill":1},"tilt":1,"scale":[0.7,1.3],"tint":0.2}
        ]}}
    });
    if clear {
        value["terrain"]["cover"]["clear"] = json!("c");
        value["terrain"]["cover"]["rules"][0]["mask"] = json!("m.png");
    }
    if colour { value["terrain"]["colour"] = json!("colour.png"); }
    let plan: Plan = serde_json::from_value(value)?;
    let mut bytes = b"GWGROUND".to_vec();
    for v in [1i32,64,-16,-8,32,16,1000,0] { bytes.extend(v.to_le_bytes()); }
    bytes.resize(64+512*8,0);
    bytes.resize(64+512*9,1);
    let level = plan.build_with_ground(dir,Some(&bytes)).map_err(anyhow::Error::msg)?;
    Ok((plan,level))
}

fn roots(t: &TerrainData) -> Result<Vec<Root>> {
    let data = t.cover.as_ref().unwrap();
    let filter = Filter::new(data,0)?;
    let colours = Colours::load(t)?;
    let water = grow::water_distances(t);
    Ok([(0,0),(1,0)].into_iter().flat_map(|tile|
        filter.tile(t,&data.spec.rules[0],&water,tile,&colours)).collect())
}

#[test]
fn spacing_across_seams_and_revisiting_tiles() -> Result<()> {
    let mut t = fixture(Path::new("."),false)?;
    let a = roots(&t)?;
    assert!(a.len()>400 && a.len()<950);
    let count = a.iter().filter(|r|r.model==1).count();
    assert!(count>a.len()/6 && count<a.len()/3);
    for (i,r) in a.iter().enumerate() {
        let point = Vec3::from_slice(&r.data);
        assert_eq!(point.y,0.);
        assert!((0.7..=1.3).contains(&r.data[3]));
        assert_eq!(r.data[8..11],[0.2,0.3,0.1]);
        for other in &a[..i] {
            assert!(point.distance(Vec3::from_slice(&other.data))>=0.38);
        }
    }
    let data = t.cover.as_ref().unwrap();
    let mut window = Window { filter: Filter::new(data,0)?, heights:vec![1.,1.],
        tiles:BTreeMap::new(), previous:None };
    let colours = Colours::load(&t)?;
    let mut stream = |x| window.stream(&t,&data.spec.rules[0],&[],&colours,vec3(x,0.,0.),20.);
    let start = stream(1.).unwrap();
    assert!(stream(2.).is_none());
    assert!(stream(400.).unwrap().iter().all(Vec::is_empty));
    assert_eq!(start,stream(1.).unwrap());
    t.regions[2]=1;
    let right = |r: &Root| r.data[0]>0.;
    assert!(a.iter().copied().filter(right).eq(roots(&t)?.into_iter().filter(right)));
    t.cover.as_mut().unwrap().spec.rules[0].clumps.fill = 0.;
    assert!(roots(&t)?.is_empty());
    Ok(())
}

#[test]
fn dense_carpet_spacing_and_legacy_streams() -> Result<()> {
    let mut t = fixture(Path::new("."),false)?;
    let rule = &mut t.cover.as_mut().unwrap().spec.rules[0];
    rule.density = 34.;
    rule.spacing = 0.072;
    rule.draw = Some(22.);
    assert!(visibility(rule,1000.,1.,1.).1>0.);
    rule.root = Some(0.5);
    assert_eq!(visibility(rule,1000.,1.,1.).1,-10.);
    let all = roots(&t)?;
    assert!(all.len()>12000);
    // Compare the two sides of the tile seam directly.
    for a in all.iter().filter(|p|(-0.072..0.).contains(&p.data[0])) {
        for b in all.iter().filter(|p|(0.0..0.072).contains(&p.data[0])) {
            assert!(Vec3::from_slice(&a.data).distance(Vec3::from_slice(&b.data))>=0.072);
        }
    }
    Ok(())
}

#[test]
fn mask_alignment_clear_and_exact_water_distance() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let mut clear = b"GWCLEAR1".to_vec();
    for v in [-16i32,-8,32,16] { clear.extend(v.to_le_bytes()); }
    clear.resize(24+512,0);
    for i in 0..512 { clear[24+i] = (i%32<8) as u8; }
    let mut mask = image::GrayImage::from_fn(32,16,|x,_|image::Luma([if x<20 {255} else {0}]));
    mask.save(dir.join("m.png"))?;
    for bad in [0,8,16,24] {
        clear[bad]^=8;
        std::fs::write(dir.join("c"),&clear)?;
        assert!(fixture(dir,true).is_err());
        clear[bad]^=8;
    }
    std::fs::write(dir.join("c"),&clear)?;
    let mut t = fixture(dir,true)?;
    let all = roots(&t)?;
    assert!(all.len()>100 && all.iter().all(|r|(-8.0..4.).contains(&r.data[0])));
    let wet = [12,11*32+19,10*32+6,15*32+9];
    for i in wet { t.ground.water_mm[i]=300; }
    let water = grow::water_distances(&t);
    for (i,&d) in water.iter().enumerate() {
        let expect = wet.iter().map(|&j| ((i%32).abs_diff(j%32).pow(2)+(i/32).abs_diff(j/32).pow(2)) as f32)
            .fold(f32::MAX,f32::min).sqrt();
        assert_eq!(d,expect);
    }
    t.cover.as_mut().unwrap().spec.rules[0].water = Some([1.,4.]);
    let near = roots(&t)?;
    assert!(!near.is_empty() && near.len()<all.len());
    for r in near {
        let i = t.ground.index(r.data[0],r.data[2]).unwrap();
        assert!((1.0..=4.).contains(&water[i]));
    }
    mask = image::GrayImage::new(16,32);
    mask.save(dir.join("m.png"))?;
    assert!(fixture(dir,true).is_err());
    Ok(())
}

#[test]
fn roots_follow_drawn_faces_and_reject_decks_holes_and_slopes() -> Result<()> {
    let mut t = fixture(Path::new("."),false)?;
    let mut scene = SceneGrid {
        height_mm:(0..512).map(|i|3000+100*(i%32)+50*(i/32)).collect(),
        holes:vec![0;512], water_level_mm:vec![i32::MIN;512],
    };
    scene.holes[..64].fill(1);
    t.ground.height_mm[128..160].fill(12000); // separate deck above scene bed
    t.ground.standable[8*32+16] = 0; // displaced lip
    t.scene = Some(scene);
    assert!(terrain::inside(&t,vec3(1.,1.65,2.)));
    let all = roots(&t)?;
    assert!(all.len()>200);
    let mut tilted = false;
    for r in &all {
        let p = Vec3::from_slice(&r.data);
        let i = t.ground.index(p.x,p.z).unwrap();
        assert!(i>=64 && !(128..160).contains(&i) && p.y>=3.);
        let mut matched = false;
        terrain::faces(&t,i%32,i/32,|q,_| {
            for j in [1,2] {
                let n = (q[j]-q[0]).cross(q[j+1]-q[0]).normalize_or_zero();
                if n.y>0. && n.dot(p-q[0]).abs()<1e-5 {
                    matched = true;
                    let rot = Quat::from_slice(&r.data[4..8]);
                    if n.y<0.999 && (rot*Vec3::Y-n).length()<0.001 {
                        let bits = r.data[11] as u32;
                        let up = vec2((bits&4095) as f32,(bits>>12) as f32)/2047.-Vec2::ONE;
                        assert!(up.distance(n.xz())<0.001);
                        tilted=true;
                    }
                }
            }
        });
        assert!(matched);
    }
    assert!(tilted);
    let rule = &mut t.cover.as_mut().unwrap().spec.rules[0];
    rule.height = Some([4.,5.]);
    rule.slope = [5.,7.];
    let subset = roots(&t)?;
    assert!(!subset.is_empty() && subset.len()<all.len());
    assert!(subset.iter().all(|r|(4.0..=5.).contains(&r.data[1])));
    t.cover.as_mut().unwrap().spec.rules[0].slope = [75.,90.];
    assert!(roots(&t)?.is_empty());
    Ok(())
}

#[test]
fn class_reach_and_ground_colour() -> Result<()> {
    let t = fixture(Path::new("."),false)?;
    let mut rule = t.cover.as_ref().unwrap().spec.rules[0].clone();
    assert_eq!(visibility(&rule,1000.,1.,1.).0,60.);
    assert_eq!(visibility(&rule,1000.,0.5,1.).0,30.);
    rule.class = CoverClass::Middle;
    assert_eq!(visibility(&rule,1000.,1.,1.).0,200.);
    rule.class = CoverClass::Large;
    assert_eq!(visibility(&rule,1000.,0.5,1.).0,1000.);
    rule.draw = Some(42.);
    assert_eq!(visibility(&rule,1000.,2.,1.).0,84.);
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("colour.png");
    let mut map = image::RgbaImage::new(32,16);
    map.put_pixel(0,0,image::Rgba([255,128,0,0]));
    map.save(&path)?;
    let (_,level) = build_fixture(tmp.path(),false,true)?;
    std::fs::remove_file(path)?;
    let t = level.terrain.as_deref().unwrap();
    let colours = Colours::load(t)?;
    let rgb = colours.at(t,vec2(-15.,-7.5));
    assert_eq!(rgb[0],0.5);
    assert!((rgb[1]-0.108).abs()<0.001);
    Ok(())
}

#[test]
fn cover_only_models_have_no_placement_ranges() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    for file in ["a.glb","b.glb"] {
        std::fs::write(tmp.path().join(file),include_bytes!("../../../bin/room/archive.glb"))?;
    }
    let (plan,level) = build_fixture(tmp.path(),false,false)?;
    let models = Models::load(&plan,&level,tmp.path())?;
    assert_eq!(models.kinds.len(),2);
    assert!(models.placed.is_empty() && models.ranges.is_empty());
    Ok(())
}

#[test]
fn fixed_eyes_without_a_device() -> Result<()> {
    let (Ok(path),Ok(eyes)) = (std::env::var("GW_COVER_PLAN"),std::env::var("GW_COVER_EYES"))
        else { return Ok(()); };
    let path = Path::new(&path);
    let plan = gw_assets::blockout::read(path).map_err(anyhow::Error::msg)?.plan;
    let travel = TravelBinding::take(&mut vec![]).map_err(anyhow::Error::msg)?;
    let dir = path.parent().unwrap();
    let mut level = plan.build_with_travel(dir,None,travel.as_ref().map(TravelBinding::pair))
        .map_err(anyhow::Error::msg)?;
    // Check that cover models load even with no model markers.
    level.markers.clear();
    let models = Models::load_with_surfaces(&plan,&level,&Surfaces::default(),dir)?;
    assert!(models.placed.is_empty());
    let t = level.terrain.as_deref().unwrap();
    let data = t.cover.as_ref().unwrap();
    let colours = Colours::load(t)?;
    let start = std::time::Instant::now();
    let water = grow::water_distances(t);
    eprintln!("cover water transform {:?}",start.elapsed());
    let eyes: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(eyes)?)?;
    for (i,rule) in data.spec.rules.iter().enumerate() {
        let pairs: Vec<_> = rule.models.keys().map(|id|art::meshes(&models,id)).collect::<Result<_>>()?;
        let mut window = Window { filter: Filter::new(data,i)?, heights:vec![1.;pairs.len()],
            tiles:BTreeMap::new(), previous:None };
        let settings = visibility(rule,t.distances[2],1.,1.);
        let mut items = vec![];
        eprintln!("{} near/far {:?}",rule.id,pairs.iter().map(|m|[m[0].len()/3,m[1].len()/3]).collect::<Vec<_>>());
        for v in &eyes {
            let a = v["at"].as_str().unwrap().split(',').map(|s|s.parse::<f32>().unwrap()).collect::<Vec<_>>();
            let eye = Vec3::from_slice(&a);
            let dir = forward(a[3].to_radians(),a[4].to_radians());
            let start = std::time::Instant::now();
            if let Some(p) = window.stream(t,rule,&water,&colours,eye,settings.0) { items = p; }
            let elapsed = start.elapsed();
            let vp = terrain::recording_projection(t)*Mat4::look_to_rh(eye,dir,Vec3::Y);
            let mut total = [[0;3];4];
            let mut area = 0.;
            for (m,roots) in pairs.iter().zip(&items) {
                for p in roots {
                    let i = t.ground.index(p[0],p[2]).unwrap();
                    assert_ne!(data.clear.get(i),Some(&1));
                    assert!(!t.hole(i));
                }
                let (bins,projected) = RuleBatches::estimate(m,roots,vp,eye,settings,rule.plant_shading());
                area+=projected;
                for (sum,bin) in total.iter_mut().zip(bins) {
                    for i in 0..3 { sum[i]+=bin[i]; }
                }
            }
            eprintln!("{} {} instances={} triangles={} stream={elapsed:?} screens={area:.4} bins={total:?}",
                v["file"].as_str().unwrap(),rule.id,total[3][1],total[3][2]);
        }
    }
    Ok(())
}

fn planted(r: &Renderer, t: &TerrainData) -> Result<(Cover,RuleBatches)> {
    let data = t.cover.as_ref().unwrap();
    let mut cover = Cover::default();
    cover.grower.colours = Colours::load(t)?;
    cover.grower.rules.push(Window { filter: Filter::new(data,0)?, heights:vec![1.,1.],
        tiles:BTreeMap::new(), previous:None });
    let blade = vec![[0.,0.,0.,1.,1.,1.],[0.1,0.,0.,1.,1.,1.],[0.,1.,0.,1.,1.,1.]];
    let mut batches = RuleBatches::default();
    batches.add(r,&data.spec.rules[0],&[[blade.clone(),blade.clone()],[blade.clone(),blade]])?;
    Ok((cover,batches))
}

#[test]
fn the_old_plants_stay_until_the_same_new_ones_are_whole() -> Result<()> {
    let r = Renderer::headless()?;
    let t = Arc::new(fixture(Path::new("."),false)?);
    let load = || planted(&r,&t);
    // A short reach, so that a step of one tile changes what grows.
    let step = |c: &mut Cover,b: &mut RuleBatches,x: f32| c.update(&r,&t,b,vec3(x,1.7,0.),1.,1.,None);
    let copy = |b: &RuleBatches| -> Vec<(Vec<[f32;crate::landscape::ROW]>,usize)> {
        b.roots().into_iter().map(|(v,n)|(v.to_vec(),n)).collect()
    };
    let (mut walked,mut batches) = load()?;
    step(&mut walked,&mut batches,-90.);
    assert!(walked.growing.is_none(),"the first window is waited for");
    for x in [-74.,-58.,-42.,-58.] {
        let before = copy(&batches);
        step(&mut walked,&mut batches,x);
        assert!(walked.growing.is_some());
        assert_eq!(copy(&batches),before);
        while !walked.growing.as_ref().unwrap().is_finished() { std::thread::yield_now(); }
        step(&mut walked,&mut batches,x);
        assert!(walked.growing.is_none());
        let (mut fresh,mut whole) = load()?;
        step(&mut fresh,&mut whole,x);
        assert_eq!(copy(&batches),copy(&whole));
    }
    assert!(copy(&batches).iter().any(|(v,_)|!v.is_empty()));
    step(&mut walked,&mut batches,10.);
    assert!(walked.growing.is_none(),"a jump is waited for");
    Ok(())
}

#[test]
fn a_chosen_share_shortens_the_plants_and_nothing_else() -> Result<()> {
    let t = fixture(Path::new("."),false)?;
    let mut rule = t.cover.as_ref().unwrap().spec.rules[0].clone();
    for share in [1.,0.6,0.4,0.] {
        assert_eq!(visibility(&rule,1000.,1.,share).0,60.*share);
    }
    // A short carpet keeps its kind and its thinning, only the end comes nearer.
    let mut carpet = rule.clone();
    (carpet.density,carpet.draw,carpet.root) = (34.,Some(22.),Some(0.85));
    assert_eq!(visibility(&carpet,1000.,1.,1.),(22.,-10.,1.));
    assert_eq!(visibility(&carpet,1000.,1.,0.4),(22.*0.4,-10.,1.));
    rule.class = CoverClass::Middle;
    assert_eq!(visibility(&rule,1000.,1.,0.4).0,200.*0.4);
    // Stone and what gives a place its outline stand as far as ever, also with no plants.
    rule.two_sided = Some(false);
    assert_eq!(visibility(&rule,1000.,1.,0.).0,200.);
    rule.two_sided = None;
    rule.class = CoverClass::Large;
    assert_eq!(visibility(&rule,1000.,1.,0.).0,1000.);
    Ok(())
}

#[test]
fn plants_switched_off_grow_nothing_and_come_back() -> Result<()> {
    let r = Renderer::headless()?;
    let t = Arc::new(fixture(Path::new("."),false)?);
    let (mut cover,mut batches) = planted(&r,&t)?;
    let at = vec3(-58.,1.7,0.);
    cover.update(&r,&t,&mut batches,at,1.,1.,None);
    let full: Vec<usize> = batches.roots().iter().map(|(v,_)|v.len()).collect();
    assert!(batches.limits().iter().all(|&l|l==60.) && full.iter().sum::<usize>()>0);
    // Low ends the plants at 0.4 of that, past the half that `detail` stops at.
    cover.update(&r,&t,&mut batches,at,1.,0.4,None);
    assert!(batches.limits().iter().all(|&l|l==60.*0.4));
    cover.update(&r,&t,&mut batches,at,1.,0.,None);
    assert!(batches.limits().iter().all(|&l|l==0.) && batches.bounds().count()==0);
    assert!(cover.growing.is_none() && cover.grower.rules[0].tiles.is_empty());
    // Back on: the window is waited for, so no plants of another place show.
    cover.update(&r,&t,&mut batches,vec3(-26.,1.7,0.),1.,0.,None);
    cover.update(&r,&t,&mut batches,at,1.,1.,None);
    assert!(cover.growing.is_none());
    assert_eq!(batches.roots().iter().map(|(v,_)|v.len()).collect::<Vec<_>>(),full);
    Ok(())
}

#[test]
fn leaving_the_zone_or_closing_while_plants_grow() -> Result<()> {
    let t = Arc::new(fixture(Path::new("."),false)?);
    for close in [false,true] {
        let r = Renderer::headless()?;
        let busy = r.helpers.busy();
        let (mut cover,mut batches) = planted(&r,&t)?;
        cover.update(&r,&t,&mut batches,vec3(-58.,1.7,0.),1.,1.,None);
        cover.update(&r,&t,&mut batches,vec3(-42.,1.7,0.),1.,1.,None);
        assert!(cover.growing.is_some());
        // As LevelStage::replace does, here with the plants of the next zone.
        (cover,batches) = planted(&r,&t)?;
        cover.update(&r,&t,&mut batches,vec3(-42.,1.7,0.),1.,1.,None);
        assert!(cover.growing.is_none() && batches.roots().iter().any(|(v,_)|!v.is_empty()));
        cover.update(&r,&t,&mut batches,vec3(-26.,1.7,0.),1.,1.,None);
        if close { drop(r); assert_eq!(*busy.0.lock().unwrap(),0); }
    }
    Ok(())
}

/// A tuft of eleven leaning blades, sixty centimetres tall.
fn tuft() -> Vec<u8> {
    let mut bin = vec![];
    let mut put = |p: Vec3| p.to_array().iter().for_each(|v| bin.extend(v.to_le_bytes()));
    let blades = 11;
    let at = |i: usize| {
        let (s,c) = (i as f32*2.4).sin_cos();
        (vec3(c,0.,s)*0.02*i as f32,vec3(-s,0.,c),vec3(c,0.,s))
    };
    for i in 0..blades {
        let (root,side,out) = at(i);
        put(root-side*0.02);
        put(root+side*0.02);
        put(root+out*0.2+Vec3::Y*(0.35+0.025*i as f32));
    }
    for i in 0..blades { for _ in 0..3 { put(at(i).2); } }
    let count = blades*3;
    let half = bin.len()/2;
    let mut doc = json!({"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],
        "nodes":[{"mesh":0}],"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1},"material":0}]}],
        "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[0.16,0.24,0.07,1.],"metallicFactor":0.}}],
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":half},{"buffer":0,"byteOffset":half,"byteLength":half}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":count,"type":"VEC3","min":[-0.5,0.,-0.5],"max":[0.5,0.7,0.5]},
            {"bufferView":1,"componentType":5126,"count":count,"type":"VEC3"}]}).to_string().into_bytes();
    while doc.len()%4!=0 { doc.push(b' '); }
    let mut glb = b"glTF".to_vec();
    glb.extend(2u32.to_le_bytes());
    glb.extend(((28+doc.len()+bin.len()) as u32).to_le_bytes());
    glb.extend((doc.len() as u32).to_le_bytes());
    glb.extend(b"JSON");
    glb.extend(&doc);
    glb.extend((bin.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(&bin);
    glb
}

/// Hills of two materials with plants and a lamp, in the Moor's air. The small
/// programs for plain land and for plants must draw what the general ones do,
/// in a low sun and a high one, towards the light and away from it.
#[test]
fn small_programs_draw_the_general_picture() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    std::fs::write(tmp.path().join("a.glb"),tuft())?;
    let side = 128;
    let mut ground = b"GWGROUND".to_vec();
    for v in [1i32,64,-side/2,-side/2,side,side,1000,0] { ground.extend(v.to_le_bytes()); }
    ground.resize(64,0);
    let cells = || (0..side).flat_map(move |z| (0..side).map(move |x| (x as f32,z as f32)));
    for (x,z) in cells() {
        let y = 1800.*(x*0.11).sin()*(z*0.09).cos()+700.*(z*0.31).sin();
        ground.extend((y as i32).to_le_bytes());
    }
    let n = (side*side) as usize;
    ground.resize(64+8*n,0); // dry
    ground.extend(vec![1u8;n]);
    let paint: Vec<_> = cells().map(|(x,z)| u8::from((x*0.21).sin()+(z*0.17).cos()>0.3)).collect();
    std::fs::write(tmp.path().join("paint"),paint)?;
    for elevation in [17,58] {
        let path = tmp.path().join(format!("hills-{elevation}.plan.json"));
        let rule = |id:&str,density:f32,two:bool| json!({"id":id,"models":{"a":1},"on":["grass","rock"],
            "density":density,"spacing":0.2,"clumps":{"size":8,"fill":1},"tilt":0.5,"scale":[0.7,1.3],"tint":0.14,
            "two_sided":two,"normal_up":0.6,"root":0.8,"tip":0.3,"draw":60});
        std::fs::write(&path,serde_json::to_vec(&json!({
            "version":1,"unit":1,"steps":[],"draw_distance":1000,
            "palette":{"grass":[0.12,0.17,0.06],"rock":[0.16,0.14,0.12]},
            "models":{"a":{"path":"a.glb"}},
            "terrain":{"zone":"hills","travel":"test","regions":"paint","materials":["grass","rock"],
                "vary":{"cell":4.,"turn":1.,"blend":0.25},"contact":{"strength":0.6,"reach":1.3,"cover":0.4},
                "cover":{"seed":7,"rules":[rule("thin",3.,true),rule("solid",1.,false)]}},
            "environment":{
                "sun":{"bearing":236,"elevation":elevation,"colour":[1.,0.83,0.58],"strength":2.85},
                "ambient":{"upper":[0.31,0.33,0.445],"lower":[0.23,0.176,0.17],"strength":1.},
                "sky":{"kind":"vault","zenith":[0.035,0.043,0.076],"horizon":[0.295,0.295,0.35]},
                "haze":[{"at":0,"colour":[0.212,0.222,0.29],"amount":0},{"at":20,"colour":[0.245,0.25,0.315],"amount":0.1},
                    {"at":90,"colour":[0.32,0.314,0.36],"amount":0.64}],
                "height_fog":[{"floor":1,"density":0.004,"falloff":7,"colour":[0.28,0.29,0.355]}],
                "air":{"lit":[1.2,1.05,0.8],"shade":[0.4,0.45,0.55],"forward":0.2},
                "bounce":{"strength":1.,"sky":1.}}
        }))?)?;
        let place = super::super::read_with_ground_and_travel(&path,&ground,"test",TravelParameters::NON_ZONE,None)?;
        let mut r = Renderer::headless()?;
        r.resize_frame(640,360);
        let mut stage = LevelStage::new(&mut r,&place.level,Quality::High)?;
        stage.set_models(&r,&place.models)?;
        let lamp = [crate::lights::Light::point(vec3(2.,2.5,-7.),9.,vec3(3.,1.6,0.6))];
        let views = [(236f32,-6f32),(56.,-14.)].map(|(yaw,pitch)| Sight {
            eye: vec3(0.,4.6,0.), forward: forward(yaw.to_radians(),pitch.to_radians()) });
        let shoot = |stage:&mut LevelStage| views.map(|sight| {
            // The second frame has a visibility history, like any frame in play.
            for _ in 0..2 {
                let guests = Guests { models: &mut vec![], lights: &lamp, focus: sight.eye };
                stage.draw_with(&r,None,sight,0.,guests,|_| {});
            }
            (r.readback().unwrap(),stage.land.zone_programs.get())
        });
        let small = shoot(&mut stage);
        let again = shoot(&mut stage);
        assert!(stage.land.general_plants() || !crate::landscape::cheaper::on("plant-light"));
        let plants = shoot(&mut stage);
        assert!(!stage.land.terrain_submission().1 || stage.land.general_ground()
            || !crate::landscape::cheaper::on("open-land"));
        let general = shoot(&mut stage);
        for i in 0..2 {
            let compare = |name:&str,a:&image::RgbaImage,b:&image::RgbaImage| {
                let mut steps = [0usize;4];
                let mut most = 0;
                for (p,q) in a.pixels().zip(b.pixels()) {
                    let d = (0..3).map(|k| p.0[k].abs_diff(q.0[k])).max().unwrap();
                    most = most.max(d);
                    steps[match d { 0 => 0, 1 => 1, 2..=4 => 2, _ => 3 }] += 1;
                }
                println!("sun {elevation} view {i} {name}: same {} one step {} up to four {} more {} largest {most}",
                    steps[0],steps[1],steps[2],steps[3]);
                steps
            };
            println!("tiles by program {:?}, then {:?}",small[i].1,general[i].1);
            assert_eq!(compare("the same twice",&small[i].0,&again[i].0)[3],0);
            let ground = compare("ground",&plants[i].0,&general[i].0);
            let leaves = compare("plants",&small[i].0,&plants[i].0);
            // A pixel on a shadow's edge may fall to the other side.
            for steps in [ground,leaves] { assert!(steps[3]*1000<=640*360,"{steps:?}"); }
            if stage.land.terrain_submission().1 && crate::landscape::cheaper::on("open-land") {
                assert!(small[i].1[1]>0 && general[i].1[1]==0);
            }
        }
    }
    Ok(())
}

/// The hour dims the lamps of the plan and nothing else. A plan that names no
/// number keeps its lamps and its picture bit for bit.
#[test]
fn the_hour_dims_only_the_lamps_of_the_plan() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let side = 32;
    let mut ground = b"GWGROUND".to_vec();
    for v in [1i32,64,-side/2,-side/2,side,side,1000,0] { ground.extend(v.to_le_bytes()); }
    ground.resize(64,0);
    let n = (side*side) as usize;
    ground.resize(64+8*n,0); // flat and dry
    ground.extend(vec![1u8;n]);
    let mut r = Renderer::headless()?;
    r.resize_frame(160,90);
    let sight = Sight { eye: vec3(0.,1.7,8.), forward: forward(0.,-0.3) };
    let guest = [crate::lights::Light::point(vec3(-3.,1.,0.),4.,vec3(0.4,0.6,2.))];
    // Each hour's lights and picture for one plan: no lamp, one that follows the
    // hours, or one that burns at all of them.
    let mut shoot = |name:&str, lamp:Option<bool>, day:Option<f32>, night:Option<f32>| -> Result<Vec<_>> {
        let mut env = json!({
            "sun":{"bearing":236,"elevation":17,"colour":[1.,0.83,0.58],"strength":1.},
            "ambient":{"upper":[0.31,0.33,0.445],"lower":[0.23,0.176,0.17],"strength":1.},
            "times":{"night":{"sun":{"strength":0.2}}}});
        if let Some(v) = day { env["lamps"] = json!(v); }
        if let Some(v) = night { env["times"]["night"]["lamps"] = json!(v); }
        let steps = if lamp.is_some() { json!([{"op":"mark","kind":"light:post","at":[2,2,0]}]) } else { json!([]) };
        let mut post = json!({"colour":[1.,0.5,0.2],"strength":4.,"reach":8.,"shadow":false});
        if lamp==Some(true) { post["all_hours"] = json!(true); }
        let path = tmp.path().join(format!("{name}.plan.json"));
        std::fs::write(&path,serde_json::to_vec(&json!({
            "version":1,"unit":1,"steps":steps,"draw_distance":1000,"palette":{"grass":[0.12,0.17,0.06]},
            "lights":{"post":post},
            "terrain":{"zone":name,"travel":"test","materials":["grass"]},"environment":env}))?)?;
        let place = super::super::read_with_ground_and_travel(&path,&ground,"test",TravelParameters::NON_ZONE,None)?;
        let mut stage = LevelStage::new(&mut r,&place.level,Quality::Low)?;
        stage.set_models(&r,&place.models)?;
        stage.set_lighting(&place.lighting);
        [0.,1.].into_iter().map(|dark| {
            stage.land.set_hour(dark,1.);
            let guests = Guests { models: &mut vec![], lights: &guest, focus: sight.eye };
            stage.draw_with(&r,None,sight,0.,guests,|_| {});
            let lights: Vec<_> = stage.land.lights.iter().map(|l| l.color).collect();
            Ok((lights,r.readback()?.into_raw()))
        }).collect()
    };
    let full = vec3(1.,0.5,0.2)*4.;
    let plain = shoot("plain",Some(false),None,None)?;
    let dark = shoot("dark",None,None,None)?;
    for hour in 0..2 {
        assert_eq!(plain[hour].0,[full,guest[0].color]);
        assert!(plain[hour].1!=dark[hour].1,"the lamp shows");
    }
    assert!(plain[0].1!=plain[1].1,"the hour shows");
    assert!(shoot("ones",Some(false),Some(1.),Some(1.))?==plain,"a factor of one changes nothing");
    let dimmed = shoot("dimmed",Some(false),Some(0.25),Some(1.))?;
    assert_eq!(dimmed[0].0,[full*0.25,guest[0].color]);
    assert!(dimmed[0].1!=plain[0].1 && dimmed[1]==plain[1]);
    // At zero the lamp is not even looked at, and the picture is the one without it.
    let out = shoot("out",Some(false),Some(0.),Some(1.))?;
    assert_eq!(out[0].0,[guest[0].color]);
    assert!(out[0]==dark[0] && out[1]==plain[1]);
    for day in [0.,0.25] {
        assert!(shoot("hall",Some(true),Some(day),Some(1.))?==plain,"a lamp of all hours never dims");
    }
    Ok(())
}
