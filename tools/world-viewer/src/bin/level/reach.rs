//! Which markers can a player reach on foot from the spawn? The flood uses the
//! viewer's own walking rules: a 0.3 m radius, 0.55 m steps, 1.8 m headroom,
//! falls onto the highest floor below, and no walking off the level's edge.
use super::*;
use std::collections::{HashMap, VecDeque};

/// Distance between flood points. Half a 0.5 m cell keeps a point inside the
/// free band of a 1 m passage.
pub(crate) const SPACING: f32 = 0.25;
const BUCKET: f32 = 2.;
const MAX_POINTS: usize = 6_000_000;

/// Boxes by 2 m column, each listed in every column within a body's radius.
pub(crate) struct Index<'a> {
    solids: &'a [Solid],
    columns: HashMap<(i32, i32), Vec<u32>>,
}

impl<'a> Index<'a> {
    pub(crate) fn new(solids: &'a [Solid]) -> Self {
        let mut columns: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        let cell = |v: f32| (v / BUCKET).floor() as i32;
        for (i, s) in solids.iter().enumerate() {
            for x in cell(s.lo.x - RADIUS)..=cell(s.hi.x + RADIUS) {
                for z in cell(s.lo.z - RADIUS)..=cell(s.hi.z + RADIUS) {
                    columns.entry((x, z)).or_default().push(i as u32);
                }
            }
        }
        Self { solids, columns }
    }
    pub(crate) fn near(&self, p: Vec2) -> impl Iterator<Item = &'a Solid> + '_ {
        let key = ((p.x / BUCKET).floor() as i32, (p.y / BUCKET).floor() as i32);
        let solids = self.solids;
        self.columns
            .get(&key)
            .into_iter()
            .flatten()
            .map(move |&i| &solids[i as usize])
    }
}

/// A flood point: grid column and feet height in centimetres.
pub(crate) type Point = (i32, i32, i32);

pub(crate) fn centre(x: i32, z: i32) -> Vec2 {
    vec2((x as f32 + 0.5) * SPACING, (z as f32 + 0.5) * SPACING)
}

pub(crate) fn point_world(p: Point) -> [f32; 3] {
    let c = centre(p.0, p.1);
    [c.x, p.2 as f32 / 100., c.y]
}

pub(crate) fn snap(p: Vec2) -> (i32, i32) {
    (
        (p.x / SPACING).floor() as i32,
        (p.y / SPACING).floor() as i32,
    )
}

/// Why no body can stand by a marker.
#[derive(Clone, Copy)]
pub(crate) enum Miss {
    /// There is floor, but every spot within reach is inside a solid.
    Solid,
    NoFloor,
}

/// The nearest spot within 1 m of `p` where a body stands on the highest
/// floor at most a step above `p`, so a marker on a post or in the air counts
/// by the floor beside or under it.
pub(crate) fn stand(index: &Index, p: Vec3) -> Result<Point, Miss> {
    let (x, z) = snap(p.xz());
    let mut floor = false;
    for ring in 0i32..=4 {
        let mut best: Option<(f32, Point)> = None;
        for dx in -ring..=ring {
            for dz in -ring..=ring {
                if dx.abs().max(dz.abs()) != ring {
                    continue;
                }
                let c = centre(x + dx, z + dz);
                let Some(feet) = ground(index.near(c), c, p.y + 0.01) else {
                    continue;
                };
                floor = true;
                let d = c.distance_squared(p.xz());
                if !blocked(index.near(c), c, feet) && best.is_none_or(|(b, _)| d < b) {
                    best = Some((d, (x + dx, z + dz, (feet * 100.).round() as i32)));
                }
            }
        }
        if let Some((_, point)) = best {
            return Ok(point);
        }
    }
    Err(if floor { Miss::Solid } else { Miss::NoFloor })
}

/// Give every point walkable from `from` the region `region`. Returns false
/// when the flood stopped at the size limit.
fn flood(index: &Index, from: Point, region: usize, seen: &mut HashMap<Point, usize>) -> bool {
    if seen.contains_key(&from) {
        return true;
    }
    seen.insert(from, region);
    let mut queue = VecDeque::from([from]);
    while let Some((x, z, f)) = queue.pop_front() {
        let feet = f as f32 / 100.;
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let q = centre(x + dx, z + dz);
            if blocked(index.near(q), q, feet) {
                continue;
            }
            let Some(g) = ground(index.near(q), q, feet) else {
                continue;
            };
            let next = (x + dx, z + dz, (g * 100.).round() as i32);
            if !seen.contains_key(&next) {
                if seen.len() >= MAX_POINTS {
                    return false;
                }
                seen.insert(next, region);
                queue.push_back(next);
            }
        }
    }
    true
}

/// Breadth-first flood from `from`, returning step counts and predecessors.
pub(crate) fn flood_bfs(
    index: &Index,
    from: Point,
) -> (HashMap<Point, u32>, HashMap<Point, Point>, bool) {
    let mut dist = HashMap::new();
    let mut parent = HashMap::new();
    dist.insert(from, 0);
    let mut queue = VecDeque::from([from]);
    while let Some(cur @ (x, z, f)) = queue.pop_front() {
        let feet = f as f32 / 100.;
        let d = dist[&cur];
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let q = centre(x + dx, z + dz);
            if blocked(index.near(q), q, feet) {
                continue;
            }
            let Some(g) = ground(index.near(q), q, feet) else {
                continue;
            };
            let next = (x + dx, z + dz, (g * 100.).round() as i32);
            if !dist.contains_key(&next) {
                if dist.len() >= MAX_POINTS {
                    return (dist, parent, false);
                }
                dist.insert(next, d + 1);
                parent.insert(next, cur);
                queue.push_back(next);
            }
        }
    }
    (dist, parent, true)
}

fn place(p: Vec3) -> String {
    format!("x {:.1}  y {:.1}  z {:.1}", p.x, p.y, p.z)
}

// A zone's reachable set is a directed graph once exits are present.
// Mark a departure reached, but continue the flood only at its arrival.
fn zone_reach(t:&gw_assets::blockout::TerrainData, start:usize) -> Vec<bool> {
    let g = &t.ground;
    let mut reached = vec![false;g.height_mm.len()];
    let mut queued = reached.clone();
    let mut queue = VecDeque::from([start]);
    queued[start] = true;
    while let Some(i) = queue.pop_front() {
        reached[i] = true;
        let (x,z) = (i%g.width,i/g.width);
        for row in z.saturating_sub(1)..=(z+1).min(g.depth-1) {
            for col in x.saturating_sub(1)..=(x+1).min(g.width-1) {
                let j = row*g.width+col;
                if j==i || !g.can_step(i,j,t.travel) { continue; }
                reached[j] = true;
                let dest = t.transfers.get(&j).map_or(j,|m| {
                    g.standing_cell(m.position[0],m.position[2]).expect("validated transfer")
                });
                if !queued[dest] {
                    queued[dest] = true;
                    queue.push_back(dest);
                }
            }
        }
    }
    reached
}

pub fn run(path: &Path) -> Result<()> {
    let loaded = world_viewer::desktop::level::read_with_cracks(path, false)?;
    if let Some(line) = gw_assets::blockout::tweak::summary(&loaded.tweaks) {
        eprintln!("{line}");
    }
    let level = loaded.level;
    let plan = loaded.plan;
    let parts = plan.as_ref().map(gw_assets::blockout::rooms).unwrap_or_default();
    let name = |p: Vec3| {
        parts
            .iter()
            .find(|part| part.markers.iter().any(|&q| Vec3::from(q).distance(p) < 1e-3))
            .map(|part| format!("{} ", part.id))
            .unwrap_or_default()
    };
    let solids = solids(&level);
    let index = Index::new(&solids);
    let spawn = level
        .markers
        .iter()
        .find(|m| m.kind == "spawn")
        .context("The level has no marker of kind \"spawn\" to start from")?;
    let at = Vec3::from(spawn.position);
    if let Some(t) = &level.terrain {
        let g = &t.ground;
        let start = g.standing_cell(at.x,at.z).context("No standing cell at spawn")?;
        let reached = zone_reach(t,start);
        println!("{} terrain cells reached from spawn",reached.iter().filter(|&&v|v).count());
        for m in &level.markers {
            let [x,_,z] = m.position;
            if let Some(i) = g.standing_cell(x,z) {
                let status = if reached[i] {"reached"} else {"unreached"};
                println!("  {status} {} ({x}, {z}) floor {} mm",m.kind,g.height_mm[i]);
            } else {
                println!("  no standing cell {} ({x}, {z})",m.kind);
            }
        }
        return Ok(());
    }
    let start = stand(&index, at)
        .map_err(|_| anyhow::anyhow!("Nothing to stand on at the spawn ({})", place(at)))?;
    let mut seen = HashMap::new();
    let mut whole = flood(&index, start, 0, &mut seen);
    let mut regions = 1;
    // A room is reached where a player stands on its own floor. A room the
    // spawn's flood misses starts a region from a spot on its floor.
    let rooms: Vec<&gw_assets::blockout::RoomBox> = parts.iter().filter(|p| p.room).collect();
    let mut room_region: Vec<Option<usize>> = vec![];
    for room in &rooms {
        let region = |seen: &HashMap<Point, usize>| {
            seen.iter()
                .filter(|(p, _)| room.holds_point(point_world(**p)))
                .map(|(_, r)| *r)
                .min()
        };
        let mut found = region(&seen);
        if found.is_none() {
            let lo = snap(Vec2::from(room.min));
            let hi = snap(Vec2::from(room.max));
            let floor = (lo.0..=hi.0)
                .flat_map(|x| (lo.1..=hi.1).map(move |z| (x, z)))
                .filter_map(|(x, z)| {
                    let c = centre(x, z);
                    stand(&index, vec3(c.x, room.high - 0.8, c.y)).ok()
                })
                .find(|p| room.holds_point(point_world(*p)));
            if let Some(pt) = floor {
                whole &= flood(&index, pt, regions, &mut seen);
                regions += 1;
                found = region(&seen);
            }
        }
        room_region.push(found);
    }
    // Every other marker, and room markers, by the spot nearest them.
    let markers: Vec<_> = level
        .markers
        .iter()
        .filter(|m| m.kind != "spawn" && m.model().is_none())
        .collect();
    let mut where_: Vec<Result<usize, Miss>> = vec![];
    for m in &markers {
        let found = stand(&index, Vec3::from(m.position)).map(|pt| {
            if let Some(&region) = seen.get(&pt) {
                region
            } else {
                whole &= flood(&index, pt, regions, &mut seen);
                regions += 1;
                regions - 1
            }
        });
        where_.push(found);
    }
    println!(
        "Reach on foot from the spawn at {} in {}",
        place(at),
        path.display()
    );
    println!(
        "Rules: {RADIUS} m radius, steps up to {STEP} m, {HEIGHT} m headroom, falls to the floor below."
    );
    if rooms.is_empty() {
        let count = markers.iter().filter(|m| m.kind == "room").count();
        let reached = markers
            .iter()
            .zip(&where_)
            .filter(|(m, r)| m.kind == "room" && matches!(r, Ok(0)))
            .count();
        println!("{reached} of {count} room markers reached on foot from the spawn.");
    } else {
        let reached = room_region.iter().filter(|r| **r == Some(0)).count();
        println!(
            "{reached} of {} rooms reached on foot from the spawn. A room counts when a player stands on its own floor.",
            rooms.len()
        );
    }
    println!();
    for region in 0..regions {
        let size = seen.values().filter(|&&r| r == region).count();
        if size == 0 {
            continue;
        }
        let (lo, hi) = seen
            .iter()
            .filter(|(_, r)| **r == region)
            .fold((i32::MAX, i32::MIN), |(l, h), (p, _)| {
                (l.min(p.2), h.max(p.2))
            });
        println!(
            "Region {}{}: {:.0} m² walkable, floors {:.2} to {:.2} m",
            region + 1,
            if region == 0 { ", from the spawn" } else { "" },
            size as f32 * SPACING * SPACING,
            lo as f32 / 100.,
            hi as f32 / 100.
        );
        let names: Vec<&str> = rooms
            .iter()
            .zip(&room_region)
            .filter(|(_, r)| **r == Some(region))
            .map(|(room, _)| room.id.as_str())
            .collect();
        if !names.is_empty() {
            println!("  rooms: {}", names.join(" "));
        }
        for (m, r) in markers.iter().zip(&where_) {
            if (rooms.is_empty() || m.kind != "room") && matches!(r, Ok(g) if *g == region) {
                let p = Vec3::from(m.position);
                println!("  {} {}({})", m.kind, name(p), place(p));
            }
        }
    }
    let unfloored: Vec<&str> = rooms
        .iter()
        .zip(&room_region)
        .filter(|(_, r)| r.is_none())
        .map(|(room, _)| room.id.as_str())
        .collect();
    if !unfloored.is_empty() {
        println!(
            "Rooms with no spot to stand on their floor: {}",
            unfloored.join(" ")
        );
    }
    // Markers a player cannot stand at, or whose spot is well below them.
    let mut notes = vec![];
    for (m, r) in markers.iter().zip(&where_) {
        let p = Vec3::from(m.position);
        let why = match r {
            Err(Miss::Solid) => "inside a solid, with no spot to stand within 1 m".to_owned(),
            Err(Miss::NoFloor) => "no floor under it".to_owned(),
            Ok(_) => {
                let spot = stand(&index, p).ok().map(|pt| pt.2 as f32 / 100.);
                match spot {
                    Some(feet) if feet < p.y - 0.6 => format!(
                        "the floor under it is {:.1} m lower, at {feet:.2} m",
                        p.y - feet
                    ),
                    _ => continue,
                }
            }
        };
        notes.push(format!("  {} {}({}): {why}", m.kind, name(p), place(p)));
    }
    if !notes.is_empty() {
        println!("\nMarkers to check:");
        for n in notes {
            println!("{n}");
        }
    }
    // For each room the spawn cannot reach, the nearest point it can.
    let spawn_points: Vec<Vec3> = seen
        .iter()
        .filter(|(_, r)| **r == 0)
        .map(|(p, _)| {
            let c = centre(p.0, p.1);
            vec3(c.x, p.2 as f32 / 100., c.y)
        })
        .collect();
    let missed: Vec<(String, Vec3)> = if rooms.is_empty() {
        markers
            .iter()
            .zip(&where_)
            .filter(|(m, r)| m.kind == "room" && !matches!(r, Ok(0)))
            .map(|(m, _)| (name(Vec3::from(m.position)), Vec3::from(m.position)))
            .collect()
    } else {
        rooms
            .iter()
            .zip(&room_region)
            .filter(|(_, r)| **r != Some(0))
            .map(|(room, _)| {
                let c = (Vec2::from(room.min) + Vec2::from(room.max)) * 0.5;
                (format!("{} ", room.id), vec3(c.x, room.low, c.y))
            })
            .collect()
    };
    if !missed.is_empty() {
        println!("\nRooms not reached on foot, and the nearest point reached from the spawn:");
    }
    for (label, p) in missed {
        if let Some(q) = spawn_points
            .iter()
            .min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)))
        {
            println!(
                "  {label}(middle {}): {:.1} m across at {}, {:+.1} m in height",
                place(p),
                q.xz().distance(p.xz()),
                place(*q),
                q.y - p.y
            );
        }
    }
    if !whole {
        println!("\nThe flood stopped at {MAX_POINTS} points; the report is incomplete.");
    }
    Ok(())
}

/// The boxes over one point of the ground, lowest first, with the gaps
/// between them and the part each came from.
pub fn column(path: &Path, at: Vec2) -> Result<()> {
    let place = world_viewer::desktop::level::read_with_cracks(path, false)?;
    if let Some(line) = gw_assets::blockout::tweak::summary(&place.tweaks) {
        eprintln!("{line}");
    }
    let level = place.level;
    let parts = place.plan.as_ref().map(parts_boxes).unwrap_or_default();
    let over = |b: &Solid| at.x > b.lo.x && at.x < b.hi.x && at.y > b.lo.z && at.y < b.hi.z;
    let mut stack: Vec<Solid> = solids(&level).into_iter().filter(over).collect();
    stack.sort_by(|a, b| a.lo.y.total_cmp(&b.lo.y));
    println!("Boxes over x {:.2}  z {:.2}, lowest first:", at.x, at.y);
    let mut top = f32::MIN;
    for b in &stack {
        if top > f32::MIN && b.lo.y > top + 0.01 {
            println!("    {:.2} m clear", b.lo.y - top);
        }
        let owner: Vec<&str> = parts
            .iter()
            .filter(|(_, boxes)| {
                boxes.iter().any(|o| {
                    o.lo.distance(b.lo) < 1e-3
                        || (over(o) && o.lo.y <= b.lo.y + 1e-3 && o.hi.y >= b.hi.y - 1e-3)
                })
            })
            .map(|(name, _)| name.as_str())
            .collect();
        println!(
            "  {:7.2} to {:7.2} m  {}",
            b.lo.y,
            b.hi.y,
            if owner.is_empty() {
                "-".to_owned()
            } else {
                owner.join(", ")
            }
        );
        top = top.max(b.hi.y);
    }
    if stack.is_empty() {
        println!("  nothing");
    }
    // Models block as their turned boxes, which can reach past their marker.
    let models = &place.models;
    let near: Vec<_> = models
        .placed
        .iter()
        .filter(|p| {
            let (lo, hi) = (p.lo.xz(), p.hi.xz());
            at.clamp(lo, hi).distance(at) <= 3.
        })
        .collect();
    if !near.is_empty() {
        println!("Models within 3 m:");
    }
    for p in near {
        let at = p.at.translation;
        println!(
            "  {:<24} {}  at x {:.1}  y {:.1}  z {:.1}, box x {:.1} to {:.1}  y {:.1} to {:.1}  z {:.1} to {:.1}",
            models.kinds[p.kind].id,
            if p.solid { "solid" } else { "open " },
            at.x,
            at.y,
            at.z,
            p.lo.x,
            p.hi.x,
            p.lo.y,
            p.hi.y,
            p.lo.z,
            p.hi.z
        );
    }
    Ok(())
}

/// Each top-level part's boxes, as built alone.
fn parts_boxes(plan: &Plan) -> Vec<(String, Vec<Solid>)> {
    use gw_assets::blockout::Step;
    plan.steps
        .iter()
        .filter_map(|step| {
            let Step::Place { part, .. } = step else {
                return None;
            };
            let alone = plan.alone(step);
            alone.build().ok().map(|l| (part.clone(), solids(&l)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_uses_ground_and_transfers() -> Result<()> {
        let Some(path) = std::env::var_os("GW_TERRAIN_PLAN") else { return Ok(()); };
        let level = level::read(Path::new(&path))?.level;
        let t = level.terrain.as_deref().unwrap();
        let g = &t.ground;
        let seen = zone_reach(t,g.standing_cell(-65.,42.).unwrap());
        assert!(seen[g.index(-310.,350.).unwrap()]);
        assert!(!seen[g.index(-321.,350.).unwrap()]);
        Ok(())
    }

    #[test]
    fn the_flood_climbs_the_stair_falls_into_the_pit_and_stops_at_walls() {
        let plan: Plan = serde_json::from_str(include_str!("two-storey.json")).unwrap();
        let solids = solids(&plan.build().unwrap());
        let index = Index::new(&solids);
        let start = stand(&index, vec3(1., 0., 5.)).ok().unwrap();
        let mut seen = HashMap::new();
        assert!(flood(&index, start, 0, &mut seen));
        let at = |x: f32, y: f32, z: f32| {
            stand(&index, vec3(x, y, z))
                .ok()
                .is_some_and(|p| seen.contains_key(&p))
        };
        assert!(at(6., 2.5, 9.), "the gallery, by the stair");
        assert!(at(9., -2., 2.), "the pit floor, by falling");
        assert!(at(6., 0., -0.1), "through the doorway");
        // A marker in a wall counts by the floor beside it; one off the level has none.
        assert!(stand(&index, vec3(0.25, 0., 3.)).is_ok());
        assert!(matches!(
            stand(&index, vec3(30., 0., 30.)),
            Err(Miss::NoFloor)
        ));
        // Out of the pit, the edge holds: nothing outside it is walkable at 0 m.
        let mut pit = HashMap::new();
        let bottom = stand(&index, vec3(9., -2., 2.)).ok().unwrap();
        flood(&index, bottom, 0, &mut pit);
        assert!(
            pit.keys().all(|p| p.2 == -200),
            "a pit with 2 m walls is a region of its own"
        );
    }
}
