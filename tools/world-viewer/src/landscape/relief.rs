//! Only keep quarter-metre geometry around the camera. Source corners come
//! from the actual page mesh, including the shared normals and warped paint.
//! The GPU reads the tile heights in both predicted depth and colour.
use super::*;
use crate::scene::Bounds;
use gw_assets::blockout::TerrainData;

// Where the quarter-metre geometry has faded into the metre grid, before the
// detail setting. Its height fades from two thirds of this distance. Beyond
// some fifteen metres its triangles are only a few pixels high, and the card
// shades every pixel along their edges more than once.
const END: f32 = 15.;
/// Metres. `GW_NEAR_GROUND=30` gives the former, longer reach.
pub(super) fn end()->f32 {
    static END_AT: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *END_AT.get_or_init(|| parse_end(std::env::var("GW_NEAR_GROUND").ok().as_deref()))
}
fn parse_end(value:Option<&str>)->f32 {
    value.and_then(|v|v.trim().parse::<f32>().ok()).filter(|v|v.is_finite())
        .map_or(END,|v|v.clamp(6.,60.))
}
// Patches move in steps of four metres, so the eye may be 2 * sqrt(2) metres
// from their centre. The spare four metres keep the open edge past the fade.
fn patch_reach(end:f32,detail:f32)->i32 {(end*detail).ceil() as i32+4}

type Vertex = [f32;9];
type Key = (i32,i32);
type Quad = [u32;4];

struct Source {
    page: usize,
    tile: usize,
    start: u32,
    end: u32,
    // One bit per 4 m square, plus a one-square apron for stitching.
    mask: u64,
    cells: std::sync::Arc<Vec<Quad>>,
    resident: Option<TerrainPage>,
}

pub(super) struct Cache {
    vertices: Vec<std::sync::Arc<Vec<Vertex>>>,
    tiles: Vec<Source>,
    eligible: std::sync::Arc<Vec<bool>>,
    appended: usize,
    last: Option<(Key,i32)>,
    /// Building the next patch on its own thread, and where that one belongs.
    building: Option<((Key,i32),std::thread::JoinHandle<Patch>)>,
}
/// New tiles by their place in `Cache::tiles`. None takes a tile away.
type Patch = Vec<(usize,u64,Option<TerrainPage>)>;

fn eligible(t:&TerrainData, v:[Vertex;4]) -> Option<usize> {
    let g=&t.ground;
    let [x,_,z,..]=v[0];
    if x.fract()!=0. || z.fract()!=0. {return None;}
    let i=g.index(x,z)?;
    let offsets=[(0.,0.),(0.,1.),(1.,1.),(1.,0.)];
    if v.iter().zip(offsets).any(|(p,(u,w))|
        p[0]!=x+u || p[2]!=z+w || p[4]<0.8 || !(0. ..6.).contains(&p[6]) || p[6].fract()!=0.
        || (p[1]-v[0][1]).abs()>0.6) {return None;}
    // Each corner must actually be the original sample. In particular two
    // adjacent tops can occupy different heights on the same XZ edge.
    if v.iter().any(|p|g.index(p[0],p[2]).is_none_or(|j|
        !g.walkable(j) || t.hole(j) || t.bed(j)!=g.height_mm[j] || t.water_level(j).is_some()
        || t.bed(j) as f32*0.001!=p[1]))
        || t.cover.as_ref().is_some_and(|c| c.clear.get(i)==Some(&1)) {return None;}
    Some(i)
}

impl Cache {
    pub fn new(t:&TerrainData)->Option<Self> {
        t.materials.iter().any(|m|m.height.is_some() && m.depth>0.).then(||Self {
            vertices:vec![], tiles:vec![], eligible:vec![false;t.regions.len()].into(), appended:0, last:None,
            building:None,
        })
    }

    // Partition the original 1 m range in place. The other levels can alias
    // it only when identical, and never read the shortened range.
    pub fn add(&mut self,t:&TerrainData,vertices:Vec<Vertex>,mesh:&mut zone::Geometry) {
        let page=self.vertices.len();
        let known=std::sync::Arc::get_mut(&mut self.eligible).expect("pages are added before any patch");
        for (tile,b) in mesh.tiles.iter().enumerate() {
            if b.water {continue;}
            let r=&b.ranges[0];
            let ids=&mut mesh.indices[r.start as usize..r.end as usize];
            let mut cells=Vec::new();
            let mut k=0;
            for j in (0..ids.len()).step_by(6) {
                let q=[ids[j],ids[j+1],ids[j+2],ids[j+5]];
                if let Some(i)=eligible(t,q.map(|n|vertices[n as usize])) {
                    known[i]=true;
                    cells.push(q);
                } else {
                    ids.copy_within(j..j+6,k);
                    k+=6;
                }
            }
            if cells.is_empty() {continue;}
            for (dst,&[a,b,c,d]) in ids[k..].chunks_exact_mut(6).zip(&cells) {
                dst.copy_from_slice(&[a,b,c,a,c,d]);
            }
            self.tiles.push(Source {page,tile,start:r.start+k as u32,end:r.end,
                mask:0,cells:cells.into(),resident:None});
        }
        self.vertices.push(vertices.into());
    }

    // Another thread builds and sends a new patch. The old one is drawn until
    // all of the new is there, as neighbouring tiles are stitched together. The
    // first patch, and one far from the last, are waited for.
    fn update(&mut self,r:&Renderer,t:&std::sync::Arc<TerrainData>,pages:&mut Vec<TerrainPage>,eye:Vec3,detail:f32) {
        if let Some((state,job))=self.building.take() {
            if !job.is_finished() {
                self.building=Some((state,job));
                return;
            }
            let patch=job.join().unwrap_or_else(|e|std::panic::resume_unwind(e));
            self.last=Some(state);
            self.replace(pages,patch);
        }
        let snap=((eye.x/4.).round() as i32*4,(eye.z/4.).round() as i32*4);
        let reach=patch_reach(end(),detail);
        let state=(snap,reach);
        if self.last==Some(state) {return;}
        let near=self.last.is_some_and(|((x,z),old)|old==reach && (snap.0-x).abs()<=8 && (snap.1-z).abs()<=8);
        let window=Window {snap,reach,t,eligible:&self.eligible};
        let wanted:Vec<_>=self.tiles.iter().enumerate().filter_map(|(i,src)|{
            let origin=pages[src.page].tiles[src.tile].origin();
            let mask=window.mask(origin);
            (mask!=src.mask).then(||(i,mask,origin,self.vertices[src.page].clone(),src.cells.clone()))
        }).collect();
        let (d,t,eligible)=(r.device().clone(),t.clone(),self.eligible.clone());
        let build=move||{
            let window=Window {snap,reach,t:&t,eligible:&eligible};
            wanted.into_iter().map(|(i,mask,origin,vertices,cells)|
                (i,mask,(mask!=0).then(||window.build(origin,mask,&vertices,&cells).upload(&d)))
            ).collect::<Patch>()
        };
        if near {
            self.building=Some((state,r.helpers.spawn(build)));
        } else {
            self.last=Some(state);
            self.replace(pages,build());
        }
    }

    fn replace(&mut self,pages:&mut Vec<TerrainPage>,patch:Patch) {
        // The old appended pages and slots have identical ordering.
        for (src,page) in self.tiles.iter_mut().filter(|s|s.mask!=0)
            .zip(pages.drain(pages.len()-self.appended..)) { src.resident=Some(page); }
        self.appended=0;
        for (i,mask,page) in patch {
            let src=&mut self.tiles[i];
            (src.mask,src.resident)=(mask,page);
            pages[src.page].tiles[src.tile].ranges[0].end=if mask==0 {src.end} else {src.start};
        }
        for src in &mut self.tiles {
            if let Some(page)=src.resident.take() {
                pages.push(page);
                self.appended+=1;
            }
        }
    }
}

impl Landscape {
    pub(crate) fn update_relief(&mut self,r:&Renderer,t:&std::sync::Arc<TerrainData>,eye:Vec3) {
        if let Some(cache)=&mut self.relief {
            cache.update(r,t,&mut self.pages,eye,self.detail);
        }
    }
}

struct Window<'a> {
    snap:Key, reach:i32,
    t:&'a TerrainData, eligible:&'a [bool],
}
fn bit(u:i32,w:i32)->u64 {1<<((w.div_euclid(4)+1)*6+u.div_euclid(4)+1)}

impl Window<'_> {
    fn mask(&self,(x,z):Key)->u64 {
        let dx=(x+8-self.snap.0).abs();
        let dz=(z+8-self.snap.1).abs();
        if dx>self.reach+8 || dz>self.reach+8 {return 0;}
        let mut mask=0;
        let mut any=false;
        for w in (-4..=16).step_by(4) {
            for u in (-4..=16).step_by(4) {
                let dx=((x+u+2-self.snap.0).abs()-2).max(0);
                let dz=((z+w+2-self.snap.1).abs()-2).max(0);
                if dx*dx+dz*dz<=self.reach*self.reach {
                    mask|=bit(u,w);
                    any|=(0..16).contains(&u) && (0..16).contains(&w);
                }
            }
        }
        if any {mask} else {0}
    }

    fn build(&self,(x,z):Key,mask:u64,vertices:&[Vertex],cells:&[Quad])->Mesh {
        let mut mesh=Mesh::default();
        let mut shared=[u32::MAX;65*65];
        let mut chunks:[Vec<u32>;16]=Default::default();
        let fine=|u:i32,w:i32| mask&bit(u,w)!=0 && self.t.ground.index((x+u) as f32,(z+w) as f32)
            .is_some_and(|i| self.eligible[i]);
        for q in cells {
            let v=q.map(|i|vertices[i as usize]);
            let (u,w)=(v[0][0] as i32-x,v[0][2] as i32-z);
            let indices=&mut chunks[(u/4+w/4*4) as usize];
            let split=mask&bit(u,w)!=0;
            let mut id=|a:i32,b:i32| {
                let (i,j)=(u*4+a,w*4+b);
                let slot=&mut shared[(i+j*65) as usize];
                if *slot==u32::MAX {
                    *slot=mesh.vertices.len() as u32;
                    let safe=|i:i32,j:i32| {
                        [i-1,i].into_iter().all(|m|[j-1,j].into_iter().all(|n|fine(m,n)))
                    };
                    // Bilinear clearance from the four incident fans. It is
                    // exactly zero along a track, ledge or the outer join.
                    let mut gain=0.;
                    for (du,dw) in [(0,0),(0,1),(1,1),(1,0)] {
                        if safe(u+du,w+dw) {
                            gain+=((4-(a-4*du).abs())*(4-(b-4*dw).abs())) as f32/16.;
                        }
                    }
                    mesh.vertices.push(interpolate(v,a,b,gain));
                }
                *slot
            };
            if !split {
                let (a,b,c,d)=(id(0,0),id(0,4),id(4,4),id(4,0));
                indices.extend([a,b,c,a,c,d]);
                continue;
            }
            let join=[!fine(u-1,w),!fine(u+1,w),!fine(u,w-1),!fine(u,w+1)];
            let grid=std::array::from_fn::<_,25,_>(|k|{
                let (a,b)=stitch(k as i32%5,k as i32/5,join);
                id(a,b)
            });
            for j in 0..4 {
                for i in 0..4 {
                    let k=j*5+i;
                    for [a,b,c] in [[k,k+5,k+6],[k,k+6,k+1]].map(|tri|tri.map(|p|grid[p])) {
                        if a!=b && b!=c && a!=c {indices.extend([a,b,c]);}
                    }
                }
            }
        }
        for chunk in chunks {
            if chunk.is_empty() {continue;}
            let mut bounds=Bounds::empty();
            for &i in &chunk {bounds.include(Vec3::from_slice(&mesh.vertices[i as usize]));}
            bounds.min.y-=0.4;
            bounds.max.y+=0.4;
            let start=mesh.indices.len() as u32;
            mesh.indices.extend(chunk);
            let range=start..mesh.indices.len() as u32;
            mesh.tiles.push(zone::Tile::patch(bounds,range));
        }
        mesh
    }
}

// Contract boundary edges to the original metre endpoints. No T-junctions,
// even when two orthogonal neighbours are both coarse.
fn stitch(mut a:i32,mut b:i32,[left,right,top,bottom]:[bool;4])->Key {
    if (a==0 && left)||(a==4 && right) {b=if b<2 {0} else {4};}
    if (b==0 && top)||(b==4 && bottom) {a=if a<2 {0} else {4};}
    (a,b)
}

fn interpolate(v:[Vertex;4],a:i32,b:i32,gain:f32)->Vertex {
    let (k,h,l)=if a>b {(3,a,b)} else {(1,b,a)};
    let weights=[(4-h) as f32,(h-l) as f32,l as f32];
    let mix=|j:usize| (v[0][j]*weights[0]+v[k][j]*weights[1]+v[2][j]*weights[2])*0.25;
    let mut p=[mix(0),mix(1),mix(2),mix(3),mix(4),mix(5),-0.5-0.5*gain,0.,0.];
    for j in 7..9 {
        let mut packed=0;
        for shift in [0,8,16] {
            let [x,y,z]=[0,k,2].map(|i|((v[i][j] as u32>>shift)&255) as f32);
            let c=(x*weights[0]+y*weights[1]+z*weights[2])*0.25;
            packed|=(c.round() as u32)<<shift;
        }
        p[j]=packed as f32;
    }
    p
}

#[derive(Default)]
struct Mesh {
    vertices:Vec<Vertex>, indices:Vec<u32>, tiles:Vec<zone::Tile>,
}
impl Mesh {
    fn upload(self,d:&w::Device)->TerrainPage {
        let upload=|contents:&[u8],usage|d.create_buffer_init(&w::util::BufferInitDescriptor {
            label:Some("Near ground"),contents,usage,
        });
        let vertices=upload(bytemuck::cast_slice(&self.vertices),w::BufferUsages::VERTEX);
        TerrainPage {targets:vertices.clone(),vertices,tiles:self.tiles,
            indices:upload(bytemuck::cast_slice(&self.indices),w::BufferUsages::INDEX)}
    }
}

#[cfg(test)]
pub(crate) fn submissions(t:&TerrainData,eye:Vec3,vp:Mat4,
                          pages:impl Iterator<Item=(Vec<Vertex>,Vec<u32>)>,
                          rock:Vec<rock::Tile>) {
    let planes=crate::scene::frustum(vp);
    let mut cache=Cache::new(t).unwrap();
    let mut tiles=vec![];
    let mut counts=[[0usize;4];2];
    let mut land=[0usize;3];
    let air=haze::Haze::new(t.environment.as_ref(),eye.y,true);
    let mut add=|b:&zone::Tile,kind:usize,after:usize| {
        if !b.bounds.visible(&planes) {return;}
        let h=if after==1 {air} else {haze::Haze::default()};
        if h.hidden(b.bounds.distance_squared(eye).sqrt()) {return;}
        let triangles=b.ranges[b.lod(eye,1.,h)].len()/3;
        counts[after][kind]+=triangles;
        if after==1 && !b.water {
            let nearest=b.bounds.distance_squared(eye);
            land[[235.*235.,470.*470.].partition_point(|&r| nearest>=r)]+=triangles;
        }
    };
    for (vertices,indices) in pages {
        if indices.is_empty() {continue;}
        let baseline=zone::Geometry::build(&vertices,&indices);
        for b in &baseline.tiles {add(b,b.water as usize,0);}
        let mut mesh=zone::Geometry::for_view(&vertices,&indices,true);
        cache.add(t,vertices,&mut mesh);
        tiles.push(mesh.tiles);
    }
    let window=Window {snap:((eye.x/4.).round() as i32*4,(eye.z/4.).round() as i32*4),
        reach:patch_reach(END,1.),t,eligible:&cache.eligible};
    let now=std::time::Instant::now();
    let mut verts=0;
    for src in &cache.tiles {
        let b=&mut tiles[src.page][src.tile];
        let origin=b.origin();
        let mask=window.mask(origin);
        if mask==0 {continue;}
        b.ranges[0].end=src.start;
        let fine=window.build(origin,mask,&cache.vertices[src.page],&src.cells);
        verts+=fine.vertices.len();
        for chunk in &fine.tiles {add(chunk,2,1);}
    }
    eprintln!("detail cold near mesh {:?} vertices={verts}",now.elapsed());
    for b in tiles.iter().flatten() {add(b,b.water as usize,1);}
    // Both variants use the four rock levels, with haze only in the second.
    for skin in rock {
        let mut bounds=Bounds::empty();
        for v in &skin.vertices {bounds.include(Vec3::from_slice(v));}
        let b=zone::Tile::rock(bounds,skin.indices.map(|ids|0..ids.len() as u32));
        add(&b,3,0);
        add(&b,3,1);
    }
    for (i,n) in counts.iter().enumerate() {
        eprintln!("detail variant={i} grid={} water={} near={} rock={} depth={}",
            n[0],n[1],n[2],n[3],n.iter().sum::<usize>());
    }
    eprintln!("land triangles by nearest tile bound (<235, 235..470, >=470 m) {land:?}");
    assert!(counts[1][2]>0);
}

#[test]
fn relief_edge_stitching_preserves_winding_and_area() {
    for bits in 0..16 {
        let edge=std::array::from_fn(|i|bits&(1<<i)!=0);
        let mut area=0;
        for j in 0..4 {
            for i in 0..4 {
                let [a,b,c,d]=[(i,j),(i,j+1),(i+1,j+1),(i+1,j)].map(|(u,w)|stitch(u,w,edge));
                for [p,q,r] in [[a,b,c],[a,c,d]] {
                    if p==q || q==r || p==r {continue;}
                    let det=(q.1-p.1)*(r.0-p.0)-(q.0-p.0)*(r.1-p.1);
                    assert!(det>0);
                    area+=det;
                }
            }
        }
        assert_eq!(area,32);
    }
}

#[test]
fn near_ground_has_faded_before_its_patch_ends() {
    assert_eq!([None,Some("30"),Some("x"),Some("NaN"),Some("0")].map(parse_end),[END,30.,END,END,6.]);
    assert_eq!(patch_reach(30.,1.),34);
    for end in [6.,END,30.] {
        for detail in [0.4,1.,1.6] {
            // The farthest the eye gets from the centre before the patch moves.
            assert!(patch_reach(end,detail) as f32-8f32.sqrt()>=end*detail);
        }
    }
}

#[test]
fn relief_diagonal_and_material_interpolation() {
    let p=|x:f32,z:f32,h:f32,w:f32|[x,h,z,0.,1.,0.,0.,w,0.];
    let quad=[p(0.,0.,0.,252.),p(0.,1.,0.4,252.),p(1.,1.,0.2,252.*256.),p(1.,0.,0.,252.)];
    let v=interpolate(quad,2,2,0.);
    assert_eq!(v,[0.5,0.1,0.5,0.,1.,0.,-0.5,126.*257.,0.]);
    assert_eq!(interpolate(quad,1,3,1.)[1],0.25);
    assert_eq!(interpolate(quad,3,1,1.)[1],0.05);
}

#[test]
fn relief_depth_uses_the_colour_height_bindings() {
    let w::ShaderSource::Wgsl(src)=shader().source else {unreachable!()};
    let module=naga::front::wgsl::parse_str(&src).unwrap_or_else(|e|panic!("{}",e.emit_to_string(&src)));
    use naga::valid::{Validator,ValidationFlags,Capabilities};
    let info=Validator::new(ValidationFlags::all(),Capabilities::all()).validate(&module)
        .unwrap_or_else(|e|panic!("{}",e.emit_to_string(&src)));
    for name in ["vs_zone","vs_zone_depth"] {
        let i=module.entry_points.iter().position(|p|p.name==name).unwrap();
        let usage=info.get_entry_point(i);
        let mut bindings=vec![];
        for (h,g) in module.global_variables.iter() {
            if !usage[h].is_empty() && let Some(b)=&g.binding {bindings.push((b.group,b.binding));}
        }
        bindings.sort_unstable();
        assert_eq!(bindings,[(0,0),(0,3),(0,4),(0,21)]);
    }
}

#[cfg(test)]
mod streaming {
    use super::*;
    use std::sync::Arc;

    fn field() -> (Arc<TerrainData>,Cache,Vec<TerrainPage>) {
        let mut t=colour::tests::flat(96,96);
        t.materials[0].height=Some("height.png".into());
        t.materials[0].depth=0.05;
        let [ox,oz]=t.ground.origin;
        let mut vertices=vec![];
        for z in 0..95 {
            for x in 0..95 {
                vertices.push([(ox+x) as f32,0.,(oz+z) as f32,0.,1.,0.,0.,252.,0.]);
            }
        }
        let mut indices=vec![];
        for z in 0..94u32 {
            for x in 0..94u32 {
                let [a,b,c,d]=[(x,z),(x,z+1),(x+1,z+1),(x+1,z)].map(|(x,z)|x+z*95);
                indices.extend([a,b,c,a,c,d]);
            }
        }
        let r=Renderer::headless().unwrap();
        let buffer=||r.device().create_buffer(&w::BufferDescriptor {label:None,size:4,
            usage:w::BufferUsages::VERTEX,mapped_at_creation:false});
        let mut cache=Cache::new(&t).unwrap();
        let mut mesh=zone::Geometry::for_view(&vertices,&indices,true);
        cache.add(&t,vertices,&mut mesh);
        let page=TerrainPage {vertices:buffer(),indices:buffer(),targets:buffer(),tiles:mesh.tiles};
        (Arc::new(t),cache,vec![page])
    }
    // All that decides the picture: what is drawn of the metre grid, and each
    // near tile's size, place and runs of triangles.
    fn state(pages:&[TerrainPage])->Vec<(Option<[u64;2]>,Vec<(Vec3,Vec3,[std::ops::Range<u32>;4])>)> {
        pages.iter().enumerate().map(|(i,p)|(
            (i>0).then(||[p.vertices.size(),p.indices.size()]),
            p.tiles.iter().map(|t|(t.bounds.min,t.bounds.max,t.ranges.clone())).collect(),
        )).collect()
    }

    #[test]
    fn the_old_patch_stays_until_the_same_new_one_is_whole() {
        let r=Renderer::headless().unwrap();
        let (t,mut walked,mut pages)=field();
        let at=|x:f32|Vec3::new(x,1.7,30.);
        walked.update(&r,&t,&mut pages,at(10.),1.);
        assert!(walked.building.is_none() && pages.len()>1,"the first patch is waited for");
        for x in [14.,18.,22.,14.] {
            let before=state(&pages);
            walked.update(&r,&t,&mut pages,at(x),1.);
            assert!(walked.building.is_some());
            assert_eq!(state(&pages),before);
            while !walked.building.as_ref().unwrap().1.is_finished() {std::thread::yield_now();}
            walked.update(&r,&t,&mut pages,at(x),1.);
            assert!(walked.building.is_none());
            let (t,mut fresh,mut whole)=field();
            fresh.update(&r,&t,&mut whole,at(x),1.);
            assert_eq!(state(&pages),state(&whole));
            assert_ne!(state(&pages),before);
        }
        // Far from the last place there is nothing worth drawing meanwhile.
        walked.update(&r,&t,&mut pages,at(50.),1.);
        assert!(walked.building.is_none() && walked.last.unwrap().0.0>40);
    }

    #[test]
    fn leaving_the_zone_or_closing_while_a_patch_is_built() {
        for close in [false,true] {
            let r=Renderer::headless().unwrap();
            let busy=r.helpers.busy();
            let (t,mut cache,mut pages)=field();
            cache.update(&r,&t,&mut pages,Vec3::new(10.,1.7,30.),1.);
            cache.update(&r,&t,&mut pages,Vec3::new(14.,1.7,30.),1.);
            assert!(cache.building.is_some());
            if close {drop(r); assert_eq!(*busy.0.lock().unwrap(),0);}
            drop((cache,pages,t));
        }
    }
}
