//! Closed ground only. Each wall follows its original metre grid around the
//! rim, but has new contours up the face. Never used for feet or ray tests.
use super::*;
use crate::landscape::rock::{Tile, boundary::stone};
use gw_assets::blockout::Rock;

const TILE: usize = 16;
const CLEAR: usize = 2;
mod simplify;

// Cut faces have no horizontal footprint in the boundary field.
// Preserve their authored stone index separately from the top mesh.
pub(super) fn join_tag(t: &TerrainData, i: usize) -> f32 {
    if t.rock.is_some_and(|r| r.skin) && stone(t,i) {
        (t.regions[i]+1) as f32/8.
    } else { 0. }
}

// The centred gradient is independent of the direction of the slope.
// A diagonal 45 degree bank stays turf even across a tall cell diagonal.
fn gradient(t: &TerrainData, i: usize) -> Vec2 {
    let [a,b,c,d] = samples(&t.ground,i).map(|k| t.bed(k) as f32);
    vec2((a-d)+(b-c),(a-b)+(d-c))*0.0005
}

// An eligible cell has four ordinary lattice corners. In particular, the
// terrain builder cannot have moved an outline or made a cut on its edges.
pub(super) fn replaces(t: &TerrainData, x: usize, z: usize) -> bool {
    if !t.rock.is_some_and(|r| r.skin) { return false; }
    let g = &t.ground;
    let i = z*g.width+x;
    if g.walkable(i) || x<CLEAR || z<CLEAR || x+CLEAR>=g.width || z+CLEAR>=g.depth {
        return false;
    }
    stone(t,i) && gradient(t,i).length_squared() >= 1.43*1.43 && clear(t,x,z,CLEAR)
}

/// Whether the rock drawn in cell `i` may stand out from its grid. It never does within two
/// cells of ground one stands on.
pub fn stands_out(t: &TerrainData, i: usize) -> bool {
    replaces(t, i%t.ground.width, i/t.ground.width)
}

fn clear(t: &TerrainData, x: usize, z: usize, r: usize) -> bool {
    let g = &t.ground;
    x>=r && z>=r && x+r<g.width && z+r<g.depth &&
        (z-r..=z+r).all(|row| (row*g.width+x-r..=row*g.width+x+r)
            .all(|k| !g.walkable(k) && !t.hole(k)))
}

struct Wall<'a> {
    t: &'a TerrainData,
    recipe: Rock,
    // Across the main joint set, tangent of dip, reciprocal bed thickness.
    frame: [f32;4],
    // Zero is ordinary terrain. Otherwise 1 + the allowed horizontal push.
    mask: Vec<u8>,
    step: f32,
}

impl<'a> Wall<'a> {
    fn new(t: &'a TerrainData, recipe: Rock) -> Self {
        let (s,c) = recipe.joints.rem_euclid(360.).to_radians().sin_cos();
        let frame = [c,s,recipe.dip.to_radians().tan(),1./recipe.ledge];
        let width = t.ground.width;
        let mut rise = 0.;
        let mask = (0..t.regions.len()).map(|i| {
            let (x,z) = (i%width,i/width);
            if !replaces(t,x,z) { return 0; }
            let h = samples(&t.ground,i).map(|k| t.bed(k));
            rise += h.iter().max().unwrap().abs_diff(*h.iter().min().unwrap()) as f64 * 0.001;
            1+u8::from(clear(t,x,z,CLEAR+1))
        }).collect();
        // Bound subdivision even for pathological alternating kilometre steps.
        Self { t, recipe, frame, mask, step: (rise/1_500_000.).max(1.) as f32 }
    }

    fn node(&self, i: usize) -> Node {
        let w = self.t.ground.width;
        let h = |k| self.t.bed(k) as f32*0.001;
        let q = cell_min(&self.t.ground,i);
        let p = vec3(q.x,h(i),q.y);
        // Average the downhill direction over a 3x3 neighbourhood. Keep its
        // length small at spines where opposing faces meet.
        let dx = h(i-1-w)+2.*h(i-1)+h(i-1+w) - h(i+1-w)-2.*h(i+1)-h(i+1+w);
        let dz = h(i-w-1)+2.*h(i-w)+h(i-w+1) - h(i+w-1)-2.*h(i+w)-h(i+w+1);
        let dir = vec2(dx,dz);
        let cells = [i,i-1,i-w,i-1-w];
        let mask = cells.map(|j| self.mask[j]).into_iter().min().unwrap();
        let slope = dir.length()/8.;
        let dir = dir/dir.length().max(8.);
        // Correct metre-grid fluting towards the local tangent plane.
        let mean = (h(i-1)+h(i+1)+h(i-w)+h(i+w))*0.25;
        let fit = ((mean-p.y)/slope.max(1.)).clamp(-0.24,0.24);
        // Look back into the mass. If the opposite flank has already
        // dropped below this height, taper to zero at the spine.
        let mut shelf = 0;
        let mut support = 0.;
        let g = &self.t.ground;
        for r in 1..=6 {
            let offset = (-dir*r as f32).round();
            let x = (i%w) as i32+offset.x as i32;
            let z = (i/w) as i32+offset.y as i32;
            if x<0 || z<0 || x>=w as i32-1 || z>=g.depth as i32-1 { break; }
            let j = z as usize*w+x as usize;
            if self.t.hole(j) { break; }
            let rise = h(j)-p.y;
            if r==2 { support = (rise/(1.+slope)).clamp(0.,1.); }
            if rise < -0.25 { break; }
            let material = self.t.regions[j];
            if shelf==0 && !stone(self.t,j) && self.t.water_level(j).is_none()
                && gradient(self.t,j).length_squared()<1. {
                shelf = material+1;
            }
        }
        Node { p, dir:dir*support, mask, shelf, fit }
    }

    fn bed(&self, p: Vec3) -> f32 {
        let [c,s,dip,freq] = self.frame;
        (p.y+(c*p.x+s*p.z)*dip)*freq + 0.12*((s*p.x-c*p.z)*0.073+p.y*0.043).sin()
    }

    fn displace(&self, p: Vec3, dir: Vec2, room: u8, fit: f32) -> Vec3 {
        if room<=1 || self.recipe.roughness==0. { return p; }
        let [c,s,_,_] = self.frame;
        let across = c*p.x+s*p.z;
        let strike = s*p.x-c*p.z;
        // Match the two oblique joint sets in rock.wgsl. Linear
        // ramps give planes, with a short return at each fracture.
        let bed = self.bed(p);
        let joint = (across+0.095*p.y+0.72*(strike*0.31+p.y*0.12).sin())/3.8;
        let fault = (strike-0.19*p.y+across*0.23)/5.2;
        let ridge = |u: f32| {
            let f = u-u.floor();
            (1.-f) - (1.-f*6.).max(0.) - 0.42
        };
        // Shelf projects just below the bedding line and recesses above.
        let f = (bed+0.5).rem_euclid(1.)-0.5;
        let lip = f-(f*16.).clamp(-0.5,0.5);
        let push = fit + 0.53*ridge(joint) + 0.36*ridge(fault) + 0.67*lip;
        let d = (push*self.recipe.roughness).clamp(-0.55,0.55);
        p+vec3(dir.x*d,0.,dir.y*d)
    }

    fn tiles(&self) -> impl Iterator<Item=Tile> + '_ {
        let g = &self.t.ground;
        (0..g.depth).step_by(TILE).flat_map(move |z0| {
            (0..g.width).step_by(TILE).filter_map(move |x0| {
                let mut mesh = Builder::default();
                for z in z0..(z0+TILE).min(g.depth) {
                    for x in x0..(x0+TILE).min(g.width) {
                        let i = z*g.width+x;
                        if self.mask[i]!=0 { mesh.cell(self,i); }
                    }
                }
                if mesh.tile.indices[0].is_empty() { return None; }
                simplify::levels(&mut mesh.tile, self.t);
                Some(mesh.tile)
            })
        })
    }
}

#[derive(Clone,Copy)]
struct Node {
    p: Vec3,
    dir: Vec2,
    mask: u8,
    shelf: u8,
    fit: f32,
}

#[derive(Clone,Copy)]
struct Point {
    id: u32,
    y: f32,
}

#[derive(Default)]
struct Builder {
    tile: Tile,
    nodes: HashMap<(usize,u8),(Node,Point)>,
    edges: HashMap<(usize,usize,u8),Vec<Point>>,
    ring: Vec<(Point,u8)>,
}

impl Builder {
    fn vertex(&mut self, p: Vec3, layer: u8, shelf: u8) -> Point {
        let id = self.tile.vertices.len() as u32;
        // Leave two bits between the cliff and shelf for the morph step.
        self.tile.vertices.push([p.x,p.y,p.z,p.x,p.y,p.z,
            7.+layer as f32+32.*shelf as f32,0.,0.]);
        Point { id, y:p.y }
    }

    fn corner(&mut self, wall: &Wall, i: usize, layer: u8) -> (Node,Point) {
        if let Some(&v) = self.nodes.get(&(i,layer)) { return v; }
        let n = wall.node(i);
        let point = self.vertex(wall.displace(n.p,n.dir,n.mask,n.fit),layer,n.shelf);
        self.nodes.insert((i,layer),(n,point));
        (n,point)
    }

    // Canonical edge order makes duplicates on either side of a tile
    // identical. Tile boundaries keep all samples even in the coarse mesh.
    fn split(&mut self, wall: &Wall, a: usize, b: usize, layer: u8) -> Vec<Point> {
        let w = wall.t.ground.width;
        let along_x = b==a+1;
        let other = if along_x {a-w} else {a-1};
        let room = wall.mask[a].min(wall.mask[other]);
        if room==0 { return vec![]; }
        let (lo,_) = self.corner(wall,a,layer);
        let (hi,_) = self.corner(wall,b,layer);
        let rise = (lo.p.y-hi.p.y).abs();
        if rise<0.45 { return vec![]; }
        let mut points = vec![];
        let mut cut = |u:f32| {
            let p = lo.p+(hi.p-lo.p)*u;
            let dir = lo.dir.lerp(hi.dir,u);
            let fit = lo.fit+(hi.fit-lo.fit)*u;
            let q = wall.displace(p,dir,room,fit);
            let shelf = if u<0.5 {lo.shelf} else {hi.shelf};
            points.push(self.vertex(q,layer,shelf));
        };
        let start = wall.bed(lo.p);
        let span = wall.bed(hi.p)-start;
        // Cut both sides of the bedding line, even across short runs.
        // Bound work for extreme dips, thin beds and kilometre steps.
        let budget = (rise/wall.step).ceil().min(128.);
        if room>1 && wall.recipe.roughness>0. && span.abs()>0.001 &&
            span.abs()*2.<=budget && wall.recipe.ledge<=8. {
            let sign = span.signum();
            let first = (start*sign-0.032).ceil();
            for k in 0..=(span.abs().ceil() as usize) {
                for lip in [-0.032,0.032] {
                    let u = (first-start*sign+k as f32+lip)/span.abs();
                    if u*rise>0.07 && (1.-u)*rise>0.07 { cut(u); }
                }
            }
        } else {
            let count = (rise/2.).round().min(budget) as usize;
            for k in 1..count { cut(k as f32/count as f32); }
        }
        points
    }

    fn cell(&mut self, wall: &Wall, i: usize) {
        let layer = wall.t.regions[i];
        let ids = samples(&wall.t.ground,i);
        self.ring.clear();
        for k in 0..4 {
            let (a,b) = (ids[k],ids[(k+1)%4]);
            let (_,point) = self.corner(wall,a,layer);
            let side = 1<<k;
            self.ring.push((point,side | 1<<((k+3)%4)));
            let key = (a.min(b),a.max(b),layer);
            let mut edge = self.edges.remove(&key).unwrap_or_else(|| self.split(wall,key.0,key.1,layer));
            if a>b { edge.reverse(); }
            self.ring.extend(edge.iter().map(|&v| (v,side)));
            if a>b { edge.reverse(); }
            // Only cache for the cell immediately east or south of this one.
            if k==1 || k==2 { self.edges.insert(key,edge); }
        }
        #[cfg(test)]
        {
            // Check the full convex envelope, including both ends of
            // every morph, on the real plan as well as the fixtures.
            let origin = cell_min(&wall.t.ground,i);
            let reach = (wall.mask[i]-1) as f32;
            for (point,_) in &self.ring {
                let v = self.tile.vertices[point.id as usize];
                for p in [vec2(v[0],v[2]),vec2(v[3],v[5])] {
                    assert!((p-origin).min_element()>=-reach &&
                        (p-origin).max_element()<=1.+reach,"cell {i}, point {p}");
                }
            }
        }
        self.stitch();
    }

    // Zip the perimeter from low to high by the shortest vertical span.
    // The side bits forbid diagonals that would cut off part of a split
    // edge, leaving a T-junction where the neighbour follows its contour.
    fn stitch(&mut self) {
        let ring = &self.ring;
        let n = ring.len();
        let start = (0..n).filter(|&k| ring[k].1.count_ones()==2)
            .min_by(|&a,&b| ring[a].0.y.total_cmp(&ring[b].0.y)).unwrap();
        let tile = &mut self.tile;
        let (mut l,mut r) = (start+1,start+n-1);
        Self::triangle(tile,ring[start].0,ring[l%n].0,ring[r%n].0);
        while r-l>2 {
            let (a,b) = (ring[(l+1)%n],ring[(r-1)%n]);
            let (left,right) = (ring[l%n],ring[r%n]);
            if a.1 & right.1==0 && (b.1 & left.1!=0 ||
                (a.0.y-right.0.y).abs() <= (b.0.y-left.0.y).abs()) {
                l+=1;
                Self::triangle(tile,left.0,a.0,right.0);
            } else {
                r-=1;
                Self::triangle(tile,left.0,b.0,right.0);
            }
        }
        Self::triangle(tile,ring[l%n].0,ring[(l+1)%n].0,ring[r%n].0);
    }

    fn triangle(tile: &mut Tile, a: Point, b: Point, c: Point) {
        tile.indices[0].extend([a.id,b.id,c.id]);
    }
}

pub(super) fn upload(r: &Renderer, land: &mut Landscape, t: &TerrainData) {
    let Some(recipe) = t.rock.filter(|v| v.skin) else { return; };
    let wall = Wall::new(t,recipe);
    land.append_rock(r,wall.frame,wall.tiles());
}

#[cfg(test)]
pub(super) fn submission_tiles(t:&TerrainData)->Vec<Tile> {
    let Some(recipe)=t.rock.filter(|v| v.skin) else {return vec![];};
    Wall::new(t,recipe).tiles().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp() -> TerrainData {
        let width=32;
        let n=width*16;
        let heights: Vec<_>=(0..n).map(|i| (i/width) as i32*14_000).collect();
        let ground = Grid {
            width, depth:16, origin:[-18,-9], height_mm:heights,
            water_mm:vec![0;n], standable:vec![0;n], tops: None, upper: vec![],
        };
        TerrainData {
            vary: None, contact: None,
            ground, scene:None, environment:None, light:None, cover:None, colour:None, regions:vec![0;n], materials:vec![], transfers:Default::default(),
            travel:TravelParameters::NON_ZONE, paint_warp:0., haze_colour:None,
            cliff:Some(0), distances:[40.,230.,240.], rock:Some(Rock {
                skin:true, roughness:2., ..Default::default()
            }),
        }
    }

    fn check_morph(tile:&Tile) {
        let pos = |id:u32| Vec3::from_slice(&tile.vertices[id as usize]);
        for level in 1..4 {
            let target = |id:u32| {
                let v = &tile.vertices[id as usize];
                let stage = (v[6] as usize-7)/8%4;
                assert!(stage==0 || stage>=level);
                if stage==level {Vec3::from_slice(&v[3..])} else {pos(id)}
            };
            let mut far = tile.indices[level].chunks_exact(3);
            for tri in tile.indices[level-1].as_chunks::<3>().0 {
                let v=tri.map(target);
                if v[0]==v[1] || v[0]==v[2] || v[1]==v[2] { continue; }
                let ids=far.next().unwrap();
                for j in 0..3 {
                    assert_eq!(v[j],pos(ids[j]));
                    assert_eq!(v[j],target(ids[j]));
                }
            }
            assert_eq!(far.next(),None);
        }
    }

    #[test]
    fn banks_crests_and_grass_shelves() {
        let mut t = ramp();
        let w = t.ground.width;
        for (i,h) in t.ground.height_mm.iter_mut().enumerate() {
            *h = (i/w+i%w) as i32*707;
        }
        assert_eq!(Wall::new(&t,t.rock.unwrap()).tiles().count(),0);
        for (i,h) in t.ground.height_mm.iter_mut().enumerate() {
            *h = if i/w==8 { 10000 } else { 0 };
        }
        t.regions.fill(1);
        assert_eq!(Wall::new(&t,t.rock.unwrap()).tiles().count(),0);
        assert_eq!(join_tag(&t,7*w),0.);
        t.regions.fill(0);
        assert_eq!(join_tag(&t,7*w),0.125);
        let needle = Wall::new(&t,t.rock.unwrap());
        assert_eq!(needle.node(8*w+7).dir,Vec2::ZERO);
        assert_eq!(needle.node(7*w+7).dir,Vec2::ZERO);
        for (i,h) in t.ground.height_mm.iter_mut().enumerate() {
            *h = (i/w).clamp(4,11) as i32*3000;
            if i/w>=11 { t.regions[i]=1; }
        }
        let mut recipe=t.rock.unwrap();
        recipe.ledge=3.6;
        recipe.roughness=1.;
        let wall=Wall::new(&t,recipe);
        let mut grass=0;
        for tile in wall.tiles() {
            check_morph(&tile);
            for tri in tile.indices[0].as_chunks::<3>().0 {
                let [a,b,c]=tri.map(|i| Vec3::from_slice(&tile.vertices[i as usize]));
                if (b-a).cross(c-a).normalize().y>0.8 &&
                    tri.iter().all(|&i| (39.0..263.0).contains(&tile.vertices[i as usize][6])) {
                    grass+=1;
                }
            }
        }
        assert!(grass>10,"only {grass} grass ledge triangles");
    }

    #[test]
    fn rim_clearance_and_page_hook() {
        let mut t=ramp();
        let g=&mut t.ground;
        for z in 0..g.depth {
            g.standable[z*g.width+10]=1;
        }
        let mut holes=vec![0;t.regions.len()];
        holes[13*g.width+26]=1;
        t.scene=Some(gw_assets::blockout::SceneGrid {
            height_mm:g.height_mm.clone(), water_level_mm:vec![i32::MIN;t.regions.len()], holes,
        });
        let before=t.ground.clone();
        let wall=Wall::new(&t,t.rock.unwrap());
        let count=wall.mask.iter().filter(|&&v|v>0).count();
        assert!(count>100);
        let visible=pages(&t).map(|m| m.indices.len()).sum::<usize>();
        for tile in wall.tiles() {
            for v in tile.vertices {
                for p in [&v[..3],&v[3..6]] {
                    assert!(p[0]<=-10. || p[0]>=-5.,"road: {p:?}");
                    assert!(p[0]<=6. || p[0]>=11. || p[2]<=2. || p[2]>=7.,"hole: {p:?}");
                }
            }
        }
        assert_eq!(t.ground,before);
        t.rock=None;
        let full=pages(&t).map(|m| m.indices.len()).sum::<usize>();
        assert_eq!(full-visible,6*count);
        t.rock=Some(Rock::default());
        assert_eq!(pages(&t).map(|m| m.indices.len()).sum::<usize>(),full);
    }

    #[test]
    fn replaced_strip_stays_open_at_all_grid_levels() {
        let mut t = ramp();
        let width = t.ground.width;
        for (i,h) in t.ground.height_mm.iter_mut().enumerate() {
            *h = if i/width>=8 { 14000 } else { 0 };
        }
        // The only steep row runs from z = -2 to -1. The two cells
        // at either end stay closed by the clearance margin.
        let mesh = pages(&t).next().unwrap();
        let area = crate::landscape::zone::projected_areas(&mesh.vertices,&mesh.indices);
        let expected = (t.regions.len() - (width-2*CLEAR)) as f32;
        assert_eq!(area,[expected;4]);
    }

    #[test]
    fn four_resolutions_share_edges_and_displace_both_ways() {
        let t=ramp();
        let wall=Wall::new(&t,t.rock.unwrap());
        let tiles:Vec<_>=wall.tiles().collect();
        assert_eq!(tiles.len(),2);
        let mut edges=vec![];
        for tile in tiles {
            assert!(tile.indices.windows(2).all(|p|p[0].len()>p[1].len()));
            check_morph(&tile);
            let offset=|v:&[f32;9]| v[2]+9.-v[1]/14.;
            assert!(tile.vertices.iter().any(|v| offset(v) < -0.4));
            assert!(tile.vertices.iter().any(|v| offset(v) > 0.4));
            let mut border=vec![];
            for v in tile.vertices {
                if (v[0]+2.).abs()<0.0001 {
                    assert_eq!(v[..3],v[3..6]);
                    border.push(v[..7].to_vec().into_iter().map(f32::to_bits).collect::<Vec<_>>());
                }
            }
            border.sort_unstable();
            assert!(border.len()>40);
            edges.push(border);
        }
        assert_eq!(edges[0],edges[1]);
    }

    #[test]
    fn relief_skin_keeps_shared_edges_at_mixed_levels() {
        let t=ramp();
        let tiles=submission_tiles(&t);
        assert_eq!(tiles.len(),2);
        // Adjacent tiles can morph independently. Every index list must
        // still draw the same fixed seam, including the bedding cuts.
        let edge=|tile:&Tile,level:usize| {
            let mut points:Vec<_>=tile.indices[level].iter().map(|&i|tile.vertices[i as usize])
                .filter(|v|(v[0]+2.).abs()<0.0001).map(|v|v.map(f32::to_bits)).collect();
            points.sort_unstable();
            points.dedup();
            points
        };
        let seam=edge(&tiles[0],0);
        assert!(!seam.is_empty());
        for tile in &tiles {
            for level in 0..4 {assert_eq!(edge(tile,level),seam);}
        }
    }

    #[test]
    fn zero_roughness_and_steep_saddles() {
        let mut t=ramp();
        t.rock.as_mut().unwrap().roughness=0.;
        for (i,h) in t.ground.height_mm.iter_mut().enumerate() {
            if (i+i/t.ground.width)%2==0 { *h=0; }
        }
        let wall=Wall::new(&t,t.rock.unwrap());
        for tile in wall.tiles() {
            check_morph(&tile);
            for tri in tile.indices[0].as_chunks::<3>().0 {
                let [a,b,c]=tri.map(|i| Vec3::from_slice(&tile.vertices[i as usize]));
                assert!((b-a).cross(c-a).y>0.,"{a} {b} {c}");
            }
        }
    }

    #[test]
    fn plan_mesh_without_gpu() -> Result<()> {
        let Some(path)=std::env::var_os("GW_ROCK_PLAN") else {return Ok(())};
        let mut place=crate::desktop::level::read(Path::new(&path))?;
        let t=std::sync::Arc::get_mut(place.level.terrain.as_mut().unwrap()).unwrap();
        let now=std::time::Instant::now();
        let wall=Wall::new(t,t.rock.unwrap());
        let projection=glam::Mat4::perspective_rh(Sight::FOV_Y,1280./720.,0.2,t.distances[2]);
        let mut views=[(vec3(0.,2.75,0.),0_f32,-6_f32),(vec3(-44.,5.615,-58.),286.,15.)]
            .map(|(eye,yaw,pitch)| {
                let dir=forward(yaw.to_radians(),pitch.to_radians());
                (eye,projection*glam::Mat4::look_to_rh(eye,dir,Vec3::Y),[0;2])
            });
        let mut skin=[[0;4];2];
        let mut by_material=[0;6];
        for (i,&m) in wall.mask.iter().enumerate() {
            if m!=0 {
                let layer=t.regions[i];
                assert!(Some(layer)==t.cliff || matches!(t.materials[layer as usize].name.as_str(),"rock"|"scree"));
                by_material[layer as usize]+=1;
            }
        }
        println!("Replaced cells by material {by_material:?}");
        let mut stats=[0;6];
        let mut shelves=[0;4];
        for mut tile in wall.tiles() {
            assert!(tile.vertices.iter().flatten().all(|f| f.is_finite()));
            check_morph(&tile);
            stats[0]+=1;
            stats[1]+=tile.vertices.len();
            for (i,ids) in tile.indices.iter().enumerate() {
                assert!(ids.iter().all(|&id| (id as usize)<tile.vertices.len()));
                stats[2+i]+=ids.len()/3;
                for tri in ids.as_chunks::<3>().0 {
                    let [a,b,c]=tri.map(|id| Vec3::from_slice(&tile.vertices[id as usize]));
                    if (b-a).cross(c-a).normalize().y>0.8 &&
                        tri.iter().all(|&id| (39.0..263.0).contains(&tile.vertices[id as usize][6])) {
                        shelves[i]+=1;
                    }
                }
            }
            for (j,&(eye,vp,_)) in views.iter().enumerate() {
                if let Some((lod,count))=crate::landscape::rock::submission(&mut tile,eye,vp) {
                    skin[j][lod]+=count;
                }
            }
        }
        let cells=wall.mask.iter().filter(|&&m|m!=0).count();
        println!("{cells} replaced cells, [tiles, vertices, triangles by level] {stats:?} in {:?}",now.elapsed());
        println!("Upward triangles supplied by a bench {shelves:?}");
        assert!(stats[2]>stats[5] && stats[5]>0);
        let mut control = views;
        for eyes in [&mut views,&mut control] {
            for page in pages(t) {
                crate::landscape::zone::check_mesh(&page.vertices,&page.indices,eyes);
            }
            t.rock=None;
        }
        for (j,(eye,_,counts)) in views.iter().enumerate() {
            let total = counts[1]+skin[j].iter().sum::<usize>();
            println!("Eye {eye:?} before occlusion: {} -> {total}, skin {:?}",control[j].2[1],skin[j]);
        }
        if let Some(i)=t.cliff {
            let name=&place.plan.as_ref().unwrap().terrain.as_ref().unwrap().materials[i as usize];
            if let Some(s)=place.surfaces.get(name) {
                assert_eq!(s.lay_for_model().vary[7],1.);
                assert_eq!(s.lay_for_relief(1.,0.8).vary[7],1.);
            }
        }
        Ok(())
    }
}
