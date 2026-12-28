//! Optional fixed-eye CPU counters for the designer's dressed Moor.
//! Count both sides of camera fades, before GPU occlusion and depth tests.
use super::*;
use crate::landscape::{cascade_matrix,haze::Haze,relief};
use glam::Mat4;

#[test]
fn arrival_submissions()->Result<()> {
    let Some(path)=std::env::var_os("GW_DETAIL_PLAN") else {return Ok(())};
    let place=super::super::read(Path::new(&path))?;
    let t=place.level.terrain.as_deref().unwrap();
    let eye=vec3(0.,2.75,0.);
    let view=Mat4::look_to_rh(eye,forward(0.,-6f32.to_radians()),Vec3::Y);
    let vp=recording_projection(t)*view;
    relief::submissions(t,eye,vp,pages(t).map(|m|(m.vertices,m.indices)),rock::submission_tiles(t));
    let models=&place.models;
    let (roots,plants)=super::super::cover::submission_count(t,models,eye,vp)?;
    eprintln!("detail cover instances={roots} triangles={plants}");
    let light=t.environment.as_ref().unwrap().sun.unwrap().direction().into();
    let sun=cascade_matrix(eye,light,24.).0;
    let mut meshes=vec![];
    for k in &models.kinds {
        // The rigid-prop counter excludes animated placements. Preserve
        // kind indices even when the arrival plan also includes animals.
        let Shape::Rigid(m)=&k.model else {meshes.push(None);continue;};
        let far=Batch::prop_mesh(m,k.surface.is_some()).map(|v|v.mesh.len()/3);
        meshes.push(Some((Batch::radius(&m.mesh),m.mesh.len()/3,far)));
    }
    assert!(models.lods.is_empty());
    assert!(models.cracks.plants.is_empty());
    let focal=720./(Sight::FOV_Y*0.5).tan();
    let mut tris:Vec<_>=place.level.mesh.as_chunks::<3>().0.iter().copied()
        .enumerate().map(|(i,tri)|(place.level.paint[i],tri)).collect();
    let level=tris.len();
    let cells=Cells::sort(&mut tris);
    for (tag,matrix) in [("camera",vp),("sun",sun)] {
        let planes=crate::scene::frustum(matrix).map(|p|p/p.truncate().length());
        for fine in [false,true] {
            let haze=Haze::new(t.environment.as_ref(),eye.y,fine);
            let (mut instances,mut triangles)=(0,0);
            for (i,p) in models.placed.iter().enumerate() {
                let Some((r,near,far))=meshes[p.kind] else {continue};
                let at:Vec3=p.at.translation.into();
                let d=at.distance(eye);
                let range=models.ranges[i].unwrap();
                if range.coverage(d,1.,1.5)<=0. || haze.hidden(d-r)
                    || planes.iter().any(|plane|plane.dot(at.extend(1.)) < -r) {continue;}
                let px=focal*r*haze.model_scale(d)/d;
                if let Some(n)=far.filter(|_|d>r && px<48.) {
                    instances+=1;
                    triangles+=n;
                    if px<=36. || tag=="sun" {continue;}
                }
                triangles+=near;
                instances+=1;
            }
            let level=if fine {
                let air=if tag=="sun" {Haze::default()} else {haze};
                cells.zone_ranges(matrix,eye,air,true).iter().flatten().map(|s|s.len()/3).sum()
            } else {level};
            eprintln!("detail {tag} fine={fine} rigid instances={instances} triangles={triangles} blockout={level}");
        }
    }
    Ok(())
}

#[test]
fn relief_water_keeps_shallow_and_sloping_sheets() {
    use crate::landscape::zone::water_count;
    let mut t=super::tests::patch(16,&[0;256]);
    let triangles=|t:&TerrainData,fine| {
        let m=pages(t).next().unwrap();
        water_count(&m.vertices,&m.indices,fine)
    };
    t.ground.water_mm.fill(2000);
    assert_eq!(triangles(&t,false),512);
    assert!(triangles(&t,true)<256);
    t.ground.water_mm[100]=2500;
    assert_eq!(triangles(&t,true),512);
    t.ground.water_mm.fill(500);
    assert_eq!(triangles(&t,true),512);
}
