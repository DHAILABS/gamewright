//! Camera-independent metre-grid simplification. Every step moves interior
//! samples to surviving grid neighbours. Tile borders never move, even when
//! the adjacent tile has a different level, or belongs to another page.
use super::*;
use crate::scene::{Bounds, frustum};
use std::{collections::BTreeMap, ops::Range};

type Vertex = [f32;9];
pub(super) struct Tile {
    pub bounds: Bounds,
    pub ranges: [Range<u32>;4],
    pub water: bool,
    // Rock uses the 3D midpoint of its bounds.
    center: Option<glam::Vec2>,
}

impl Tile {
    pub(super) fn origin(&self)->(i32,i32) {
        let c=self.center.unwrap();
        (c.x as i32-8,c.y as i32-8)
    }
    pub(super) fn patch(bounds:Bounds,range:Range<u32>)->Self {
        Self {bounds,ranges:std::array::from_fn(|_|range.clone()),water:false,
            center:Some(glam::Vec2::ZERO)}
    }

    pub(super) fn rock(bounds: Bounds, ranges: [Range<u32>;4]) -> Self {
        Self { bounds, ranges, water: false, center:None }
    }

    #[cfg(test)]
    pub fn level(&self, eye: Vec3, detail: f32) -> usize {
        self.lod(eye,detail,haze::Haze::default())
    }

    pub fn lod(&self,eye:Vec3,detail:f32,haze:haze::Haze)->usize {
        let Some(center) = self.center else {
            // Use the same anchor and capped detail as terrain_position.
            // Switch one distance unit after each morph has finished.
            let metres = rock::center(self.bounds).distance(eye);
            let d = haze.grid_distance(metres,detail.min(1.));
            return [40.,88.,184.].partition_point(|&end| d >= end);
        };
        let d=haze.grid_distance(center.distance(glam::vec2(eye.x,eye.z)),detail);
        [112.,208.,400.].partition_point(|&end| d >= end)
    }
}

pub(super) struct Geometry {
    pub targets: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub tiles: Vec<Tile>,
}

// Grid coordinates are integers except for chamfered lips and crossing joins.
// An interior candidate needs a complete, single-valued fan of top triangles.
fn key(v: Vertex) -> (i32,i32) { (v[0].round() as i32,v[2].round() as i32) }
const N: usize = 17;
fn slot(v: Vertex, x: i32, z: i32) -> usize {
    let (u,w) = key(v);
    ((w-z)*17 + u-x) as usize
}

impl Geometry {
    #[cfg(test)]
    pub fn build(vertices: &[Vertex], indices: &[u32]) -> Self {
        Self::for_view(vertices,indices,false)
    }

    pub fn for_view(vertices:&[Vertex],indices:&[u32],fine:bool)->Self {
        let mut bins = BTreeMap::<_,Vec<u32>>::new();
        for q in indices.chunks_exact(6) {
            let (x,z) = key(vertices[q[0] as usize]);
            let wet = vertices[q[0] as usize][6] <= -2.;
            // The small land program has no water in it.
            debug_assert!(q.iter().all(|&i| (vertices[i as usize][6]<=-2.)==wet),"half a quad under water");
            bins.entry((wet,z.div_euclid(16)*16,x.div_euclid(16)*16)).or_default().extend(q);
        }
        let mut out = Self { targets: vec![[0.;9];vertices.len()], indices:Vec::new(), tiles:Vec::new() };
        for ((water,z,x), ids) in bins {
            let mut bounds = Bounds::empty();
            let mut grid = [None;N*N];
            let mut count = [0u8;N*N];
            let mut pinned = [false;N*N];
            for q in ids.chunks_exact(6) {
                for k in [0,1,2,5] {
                    let id = q[k];
                    let v = vertices[id as usize];
                    bounds.include(Vec3::from_slice(&v));
                    let (u,w) = key(v);
                    // A wall owned by the neighbouring square can extend to
                    // the west or north of its bin. Never simplify that wall.
                    if u<x || w<z || u>x+16 || w>z+16 { continue; }
                    let j = slot(v,x,z);
                    // Deep, level water has no silhouette or visible bed.
                    // Preserve the complete shore and all non-planar sheets.
                    pinned[j] |= (v[4]<=0. && !(fine && water && v[6]<=-3.)) || v[0]!=u as f32 || v[2]!=w as f32
                        || u==x || w==z || u==x+16 || w==z+16;
                    if let Some(other) = grid[j] {
                        let p: Vertex = vertices[other as usize];
                        // Fractional land layers carry a rock tag. On water
                        // the same lane stores depth, which can vary by shore.
                        pinned[j] |= p[1]!=v[1] || (!water &&
                            ((p[6]>=6.)!=(v[6]>=6.) || p[6].fract()!=v[6].fract()));
                    }
                    grid[j] = Some(id);
                    count[j] = count[j].saturating_add(1);
                }
            }
            let start = out.indices.len() as u32;
            out.indices.extend(&ids);
            let mut ranges = std::array::from_fn(|_| start..out.indices.len() as u32);
            if !water || (fine && bounds.min.y==bounds.max.y) {
                let mut map = Vec::new();
                // Local grid mapping. Duplicate vertices with different
                // material IDs share paint weights and collapse together.
                let mut current = ids;
                for (lod,step) in [1i32,2,4].into_iter().enumerate() {
                    let mut parent = [None;N*N];
                    for j in 0..N*N {
                        let Some(id) = grid[j] else { continue };
                        if pinned[j] || count[j]!=4 { continue; }
                        let (u,w) = ((j%N) as i32,(j/N) as i32);
                        if u%step!=0 || w%step!=0 { continue; }
                        // Contract the first row and column *inward*. Rounding
                        // them down would collapse faces onto pinned borders.
                        let shift = |n| if n==step {-step} else {n%(2*step)};
                        let (dx,dz) = (shift(u),shift(w));
                        if dx==0 && dz==0 { continue; }
                        let offset = dz*17+dx;
                        let (from,to)=((j as i32-offset) as usize,(j as i32+offset) as usize);
                        let (Some(a),Some(b)) = (grid[from],grid[to]) else { continue };
                        if pinned[from] || count[from]!=4 { continue; }
                        let v = vertices[id as usize];
                        let (p,q) = (vertices[a as usize],vertices[b as usize]);
                        let rock = v[6]>=6.;
                        if water {
                            if p[6]>-3. || q[6]>-3. {continue;}
                        } else {
                            if p[4]<=0. || q[4]<=0. || (p[6]>=6.)!=rock || (q[6]>=6.)!=rock { continue; }
                            if p[6].fract()!=v[6].fract() || q[6].fract()!=v[6].fract() { continue; }
                        }
                        if p[0]!=v[0]-dx as f32 || p[2]!=v[2]-dz as f32
                            || q[0]!=v[0]+dx as f32 || q[2]!=v[2]+dz as f32 { continue; }
                        let error = (v[1]-(p[1]+q[1])*0.5).abs();
                        // Resist cutting into ridges or lifting roads. Stop
                        // a collapse across discontinuities and sharp crests.
                        let tolerance=match (fine,rock) {
                            (true,true)=>0.36, (true,false)=>0.10,
                            (false,true)=>0.22, (false,false)=>0.055,
                        };
                        if error>tolerance*step as f32 {continue;}
                        parent[j] = Some(a);
                    }
                    // Reject folds and T-junctions. Signed area is quadratic
                    // throughout the simultaneous linear contraction. Check
                    // its three Bernstein coefficients, including the mixed
                    // term, before accepting any edge removal.
                    let vertex = |id:u32| vertices[id as usize];
                    let index = |id| {
                        let v = vertex(id);
                        if !water && v[4]<=0. { 0 } else { slot(v,x,z) }
                    };
                    loop {
                        let mut changed = false;
                        for &tri in current.as_chunks::<3>().0 {
                            let js = tri.map(index);
                            if js.iter().all(|&j| parent[j].is_none()) { continue; }
                            let dst = std::array::from_fn(|k| parent[js[k]].unwrap_or(tri[k]));
                            if !safe(tri.map(vertex),dst.map(vertex)) {
                                for j in js { parent[j] = None; }
                                changed = true;
                            }
                        }
                        if !changed { break; }
                    }
                    map.clear();
                    for &tri in current.as_chunks::<3>().0 {
                        let dst = tri.map(|id| {
                            if let Some(to) = parent[index(id)] {
                                let mut target = vertex(to);
                                target[6] = (lod+1) as f32;
                                out.targets[id as usize] = target;
                                to
                            } else { id }
                        });
                        if dst!=tri && duplicate(dst.map(vertex)) { continue; }
                        map.extend(dst);
                    }
                    for (j,p) in parent.iter().enumerate() {
                        if p.is_some() { grid[j] = None; }
                    }
                    if map != current {
                        let start = out.indices.len() as u32;
                        out.indices.extend(&map);
                        ranges[lod+1] = start..out.indices.len() as u32;
                        std::mem::swap(&mut current,&mut map);
                    } else {
                        ranges[lod+1] = ranges[lod].clone();
                    }
                }
            }
            out.tiles.push(Tile { bounds, ranges, water, center:Some(glam::vec2(x as f32+8.,z as f32+8.)) });
        }
        out
    }
}
fn duplicate([a,b,c]: [Vertex;3]) -> bool {
    a[..3]==b[..3] || b[..3]==c[..3] || c[..3]==a[..3]
}
fn safe(src: [Vertex;3], dst: [Vertex;3]) -> bool {
    let xy = |v:Vertex| glam::vec2(v[0],v[2]);
    let [a,b,c] = src.map(xy);
    let [p,q,r] = dst.map(xy);
    let end = (r-p).perp_dot(q-p);
    (end>0. || (end==0. && duplicate(dst)))
        && (c-a).perp_dot(q-p)+(r-p).perp_dot(b-a)>=0.
}

impl Landscape {
    /// Main-view triangle candidates after detail and frustum selection,
    /// and whether the depth pyramid further filters them on the GPU.
    pub fn terrain_submission(&self) -> (u32,bool) {
        self.zone_counts.get()
    }

    pub(super) fn draw_zone(&self, pass:&mut w::RenderPass, vp:Mat4, eye:Vec3,
                            water:Option<bool>, fixed:Option<usize>) -> u32 {
        if self.inside_terrain { return 0; }
        let planes = frustum(vp);
        let mut total = 0;
        let haze=self.haze_lod(self.rock.eye.get());
        for page in &self.pages {
            pass.set_vertex_buffer(0,page.vertices.slice(..));
            pass.set_vertex_buffer(1,page.targets.slice(..));
            pass.set_index_buffer(page.indices.slice(..),w::IndexFormat::Uint32);
            for tile in &page.tiles {
                if water.is_some_and(|w| w!=tile.water) || !tile.bounds.visible(&planes) { continue; }
                if fixed.is_none() && haze.hidden(tile.bounds.distance_squared(eye).sqrt()) {continue;}
                // Shadow cascades may coarsen the grid independently. The skin
                // always uses the eye that drives its shader morph, even in probes.
                let level = if tile.center.is_none() {
                    tile.lod(self.rock.eye.get(),self.detail,haze)
                } else {
                    fixed.unwrap_or_else(|| tile.lod(eye,self.detail,haze))
                };
                let range = tile.ranges[level].clone();
                total += range.len() as u32/3;
                pass.draw_indexed(range,0,0..1);
            }
        }
        total
    }
}

#[cfg(test)]
pub(crate) fn projected_areas(vertices:&[Vertex],indices:&[u32])->[f32;4] {
    let g=Geometry::build(vertices,indices);
    std::array::from_fn(|level| {
        g.tiles.iter().filter(|tile| !tile.water).map(|tile| {
            let range=&tile.ranges[level];
            g.indices[range.start as usize..range.end as usize].as_chunks::<3>().0.iter().map(|tri| {
                let [a,b,c]=tri.map(|id| {
                    let v=vertices[id as usize];
                    glam::vec2(v[0],v[2])
                });
                (b-a).perp_dot(c-a).abs()*0.5
            }).sum::<f32>()
        }).sum()
    })
}

#[cfg(test)]
pub(crate) fn check_mesh(vertices:&[Vertex],indices:&[u32],views:&mut [(Vec3, Mat4, [usize;2])])->[usize;4] {
    let g=Geometry::build(vertices,indices);
    let mut counts=[0;4];
    for (eye,vp,pair) in views {
        let planes=frustum(*vp);
        for tile in &g.tiles {
            if tile.bounds.visible(&planes) {
                pair[0]+=tile.ranges[0].len()/3;
                pair[1]+=tile.ranges[tile.level(*eye,1.)].len()/3;
            }
        }
    }
    for tile in &g.tiles {
        for (lod,range) in tile.ranges.iter().enumerate() {
            let tris=g.indices[range.start as usize..range.end as usize].as_chunks::<3>().0;
            counts[lod]+=tris.len();
            if lod==3 {continue;}
            let next=&tile.ranges[lod+1];
            let mut expected=g.indices[next.start as usize..next.end as usize].as_chunks::<3>().0.iter();
            for tri in tris {
                let dst=tri.map(|id| {
                    let v=vertices[id as usize];
                    let target=g.targets[id as usize];
                    if target[6]==0. {return v;}
                    assert!(target[6]>lod as f32);
                    assert!(v[4]>0. && v[0]%16.!=0. && v[2]%16.!=0.);
                    if target[6]==(lod+1) as f32 {target} else {v}
                });
                let src=tri.map(|id| vertices[id as usize]);
                if src!=dst {
                    assert!(safe(src,dst));
                    if duplicate(dst) {continue;}
                }
                let after=expected.next().unwrap().map(|id| vertices[id as usize]);
                for (v,p) in dst.iter().zip(after) {
                    assert_eq!(v[..6],p[..6]);
                    assert_eq!(v[7..],p[7..]);
                }
            }
            assert!(expected.next().is_none());
        }
    }
    assert_eq!(counts[0],indices.len()/3);
    counts
}

#[test]
fn zone_distance_bands() {
    let tile=Tile {center:Some(glam::Vec2::ZERO),bounds:Bounds::empty(),
        ranges:Default::default(),water:false};
    let rock=Tile::rock(Bounds {min:Vec3::ZERO,max:Vec3::ZERO},Default::default());
    for detail in [0.5_f32,1.,2.] {
        for (d,expected) in [(39.,0),(40.,1),(88.,2),(184.,3)] {
            assert_eq!(rock.level(Vec3::Y*d*detail.min(1.),detail),expected);
        }
        for (d,expected) in [(64.,0),(112.,1),(208.,2),(400.,3)] {
            assert_eq!(tile.level(Vec3::X*d*detail,detail),expected);
        }
    }
}

#[cfg(test)]
pub(crate) fn water_count(vertices:&[Vertex],indices:&[u32],fine:bool)->usize {
    let g=Geometry::for_view(vertices,indices,fine);
    g.tiles.iter().filter(|b|b.water).map(|b|b.ranges[3].len()/3).sum()
}
