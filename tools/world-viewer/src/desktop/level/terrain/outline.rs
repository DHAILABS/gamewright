//! Smooth simple, monotone runs in the standing boundary. Work on the
//! lattice, so the top, bottom and both pages agree on each moved vertex.
use super::*;

const DIR: [glam::IVec2;4] = [
    glam::IVec2::NEG_X, glam::IVec2::Y, glam::IVec2::X, glam::IVec2::NEG_Y,
];

fn edges(t:&TerrainData, p:glam::IVec2)->Option<[usize;2]> {
    let g=&t.ground;
    if p.x<=0 || p.y<=0 || p.x as usize>=g.width || p.y as usize>=g.depth {return None;}
    let s=samples(g,(p.y as usize-1)*g.width+p.x as usize-1);
    if s.iter().any(|&i|t.hole(i)) {return None;}
    let mut edges=[0;2];
    let mut n=0;
    for i in 0..4 {
        if g.walkable(s[i])!=g.walkable(s[(i+1)%4]) {
            if n==2 {return None;} // Saddle.
            edges[n]=i;
            n+=1;
        }
    }
    (n==2).then_some(edges)
}

// Fit a line parallel to the chord through the centroid of the eight
// edge midpoints. Collect relative coordinates to avoid cancellation.
fn fit(t:&TerrainData, x:usize, z:usize)->Option<(Vec2, f32)> {
    let start=glam::ivec2(x as i32,z as i32);
    let directions=edges(t,start)?;
    let mut ends=[glam::IVec2::ZERO;2];
    let mut twice_sum=glam::IVec2::ZERO;
    let mut turns=usize::from(directions[0]^directions[1]!=2);
    for (end,mut dir) in ends.iter_mut().zip(directions) {
        for i in 0..4 {
            if i!=0 {
                let [a,b]=edges(t,start+*end)?;
                let next=if a==(dir^2) {b} else {a};
                turns+=usize::from(next!=dir);
                dir=next;
            }
            twice_sum+=*end;
            *end+=DIR[dir];
            twice_sum+=*end;
        }
    }
    let delta=(ends[1]-ends[0]).abs();
    // Preserve true right angles, straight lines and tight switchbacks.
    if turns<2 || delta.x+delta.y!=8 {return None;}
    let normal=(ends[1]-ends[0]).as_vec2().perp().normalize();
    Some((normal,normal.dot(twice_sum.as_vec2())/16.))
}

pub(super) fn smooth(t:&TerrainData,x:usize,z:usize)->Option<Vec3> {
    let (normal,d)=fit(t,x,z)?;
    let limit=0.25*std::f32::consts::SQRT_2;
    let shift=normal*d.clamp(-limit,limit);
    Some(vec3(shift.x,0.,shift.y))
}

#[test]
fn road_boundary_deviation() -> Result<()> {
    let measure=|t:&TerrainData| {
        let g=&t.ground;
        let (mut n,mut before,mut after)=(0,0,0);
        for z in 1..g.depth {
            for x in 1..g.width {
                let Some((normal,d))=fit(t,x,z) else {continue};
                let origin=cell_min(g,z*g.width+x);
                let old=corner(t,x,z,false).xz()-origin;
                let new=outline(t,x,z).xz()-origin;
                assert!(new.length()<=0.354);
                n+=1;
                before+=usize::from((normal.dot(old)-d).abs()>0.10);
                after+=usize::from((normal.dot(new)-d).abs()>0.10);
            }
        }
        println!("{n} monotone boundary corners, >10 cm from local line: {before} before, {after} after");
        assert!(after<before);
    };
    let mut t=super::tests::patch(40,&[0;1600]);
    for i in 0..1600 {t.ground.standable[i]=u8::from(i%40<=i/120+6);}
    measure(&t);
    if let Some(path)=std::env::var_os("GW_ZONE_LOD_PLAN") {
        let place=crate::desktop::level::read(Path::new(&path))?;
        measure(place.level.terrain.as_deref().unwrap());
    }
    Ok(())
}
