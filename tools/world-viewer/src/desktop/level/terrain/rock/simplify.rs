//! Contract short edges in the tangent planes of the crag. A single
//! height field decimator would join opposite sides of a pinnacle.
use super::*;

// A single morph fraction for the tile. Each source vertex moves at
// most once, to a neighbour which survives that step. After the morph
// the next index list just omits the collapsed triangles.
pub(super) fn levels(tile: &mut Tile, t: &TerrainData) {
    let vertices = &mut tile.vertices;
    let pos: Vec<_> = vertices.iter().map(|v| Vec3::from_slice(v)).collect();
    let mut fan = vec![Vec::new();pos.len()];
    for (level,step) in [4.,8.,16.].into_iter().enumerate() {
        let (fine,coarse) = tile.indices.split_at_mut(level+1);
        let tris = fine[level].as_chunks::<3>().0;
        for f in &mut fan { f.clear(); }
        for &tri in tris {
            for k in 0..3 {
                fan[tri[k] as usize].push([tri[(k+1)%3],tri[(k+2)%3]]);
            }
        }
        // Collapse toward the middle of each 3D bin first. At open edges
        // (including material seams and tile borders) the fan has a gap.
        let mut order = Vec::new();
        for (i,f) in fan.iter().enumerate() {
            if f.len()<3 || f.len()>32 ||
                f.iter().any(|[a,_]| !f.iter().any(|[_,b]| a==b)) { continue; }
            let offset = pos[i]/step;
            let rank = (offset-offset.floor()-Vec3::splat(0.5)).length_squared();
            order.push((rank,i as u32));
        }
        order.sort_unstable_by(|a,b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut parent:Vec<_> = (0..pos.len() as u32).collect();
        let mut kept = vec![false;pos.len()];
        for (_,id) in order {
            let i = id as usize;
            if kept[i] { continue; }
            let mut best = None;
            let mut cost = (step*0.78).powi(2);
            for &[j,_] in &fan[i] {
                let k = j as usize;
                // Keep turf boundaries stable when the indices change.
                if parent[k]!=j || vertices[i][6]!=vertices[k][6] { continue; }
                let delta = pos[i]-pos[k];
                let score = delta.length_squared()*if kept[k] {0.8} else {1.};
                if score>=cost { continue; }
                // Only collapse a real manifold edge. A third common
                // neighbour would pinch two sheets into one.
                if fan[i].iter().filter(|[a,_]| fan[k].iter().any(|[b,_]| a==b)).count()!=2 {
                    continue;
                }
                let valid = fan[i].iter().all(|&[a,b]| {
                    let src = [id,a,b].map(|v| pos[v as usize]);
                    let dst = [j,parent[a as usize],parent[b as usize]].map(|v| pos[v as usize]);
                    safe(src,dst,t,step*0.15)
                });
                if valid {
                    best = Some(j);
                    cost = score;
                }
            }
            if let Some(j) = best {
                kept[j as usize] = true;
                parent[i] = j;
                vertices[i][3..6].copy_from_slice(&pos[j as usize].to_array());
                vertices[i][6] += 8.*(level+1) as f32;
            }
        }
        for &tri in tris {
            let [a,b,c] = tri.map(|i| parent[i as usize]);
            if a!=b && b!=c && c!=a { coarse[0].extend([a,b,c]); }
        }
    }
}

fn safe([a,b,c]: [Vec3;3], [p,q,r]: [Vec3;3], t: &TerrainData, error: f32) -> bool {
    let start = (b-a).cross(c-a);
    let end = (q-p).cross(r-p);
    // Keep sharp spines. The allowed distance from an incident plane
    // grows with the on-screen reduction of each successive level.
    if (p-a).dot(start).abs()>error*start.length() { return false; }
    // Project signed area onto the original face. Nonnegative middle
    // and end Bernstein coefficients exclude a fold during the morph.
    if p!=q && q!=r && p!=r && start.dot(end)<=0. { return false; }
    if start.dot((q-p).cross(c-a)+(b-a).cross(r-p))<0. { return false; }

    // Include both endpoints and the swept interior, even at concave
    // bends in the walk. Shrink the open upper edges to cell indices.
    let g = &t.ground;
    let origin = cell_min(g,0);
    let lo = (a.min(b).min(c).min(p).min(q).min(r).xz()-origin).floor().as_ivec2();
    let hi = (a.max(b).max(c).max(p).max(q).max(r).xz()-origin).ceil().as_ivec2();
    let pad = CLEAR as i32;
    if lo.x<pad || lo.y<pad || hi.x+pad>g.width as i32 || hi.y+pad>g.depth as i32 {
        return false;
    }
    (lo.y-pad..hi.y+pad).all(|z| (lo.x-pad..hi.x+pad).all(|x| {
        let i = z as usize*g.width+x as usize;
        !g.walkable(i) && !t.hole(i)
    }))
}
