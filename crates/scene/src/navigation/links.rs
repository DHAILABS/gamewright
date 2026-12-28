//! Connect otherwise separate mesh islands by directed actions such as ferries.
use crate::navmesh::{Navmesh, Path};
use glam::Vec3;
#[derive(Clone, Copy, Debug)]
pub struct Link<K> {
    pub id: K,
    pub enter: Vec3,
    pub exit: Vec3,
    pub cost: f32,
}
pub enum Leg<K> {
    Walk(Path),
    Traverse(Link<K>),
}
/// Shortest route over walk segments and open links. Query each direction
/// separately. Costs are equivalent metres of walking. Intended for small hubs.
pub fn route<K: Copy>(
    mesh: &Navmesh,
    from: Vec3,
    to: Vec3,
    closed: &[u8],
    links: &[Link<K>],
) -> Result<Option<Vec<Leg<K>>>, &'static str> {
    if !from.is_finite()
        || !to.is_finite()
        || links.len() > 128
        || links.iter().any(|l| {
            !l.cost.is_finite()
                || l.cost < 0.
                || mesh.locate(l.enter).is_none()
                || mesh.locate(l.exit).is_none()
        })
    {
        return Err("invalid traversal request");
    }
    let n = links.len();
    let mut prev: Vec<Option<(usize, Path)>> = (0..n + 2).map(|_| None).collect();
    let mut cost = vec![f32::INFINITY; n + 2];
    let mut done = vec![false; n + 2];
    cost[n] = 0.;
    while let Some(i) = (0..=n + 1)
        .filter(|&k| !done[k] && cost[k].is_finite())
        .min_by(|&a, &b| cost[a].total_cmp(&cost[b]))
    {
        if i == n + 1 {
            let mut k = i;
            let mut legs = vec![];
            while let Some((parent, path)) = prev[k].take() {
                if k < n {
                    legs.push(Leg::Traverse(links[k]));
                }
                legs.push(Leg::Walk(path));
                k = parent;
            }
            legs.reverse();
            return Ok(Some(legs));
        }
        done[i] = true;
        let start = if i == n { from } else { links[i].exit };
        for j in 0..=n + 1 {
            if done[j] || j == n {
                continue;
            }
            let (end, extra) = if j == n + 1 {
                (to, 0.)
            } else {
                (links[j].enter, links[j].cost)
            };
            if cost[i] + extra >= cost[j] {
                continue;
            }
            if let Ok(path) = mesh.path(start, end, closed) {
                let total = cost[i] + path.length + extra;
                if total < cost[j] {
                    cost[j] = total;
                    prev[j] = Some((i, path));
                }
            }
        }
    }
    Ok(None)
}
#[test]
fn takes_two_one_way_ferries() {
    use crate::navmesh::{Settings, Soup};
    let mut soup = Soup::default();
    let p = |x| Vec3::new(x, 0., 0.);
    for x in [0., 10., 20.] {
        soup.floor(p(x) - Vec3::new(3., 0., 3.), p(x) + Vec3::new(3., 0., 3.));
    }
    let mesh = Navmesh::bake(&soup, &Settings::default()).unwrap();
    let links = [
        Link {
            id: 1,
            enter: p(1.),
            exit: p(9.),
            cost: 2.,
        },
        Link {
            id: 2,
            enter: p(11.),
            exit: p(19.),
            cost: 2.,
        },
        Link {
            id: 3,
            enter: p(0.),
            exit: p(20.),
            cost: 30.,
        },
    ];
    let legs = route(&mesh, p(0.), p(20.), &[], &links).unwrap().unwrap();
    assert!(
        matches!(legs.as_slice(),[Leg::Walk(_),Leg::Traverse(a),Leg::Walk(_),Leg::Traverse(b),Leg::Walk(_)] if a.id==1 && b.id==2)
    );
    assert!(route(&mesh, p(20.), p(0.), &[], &links).unwrap().is_none());
}
