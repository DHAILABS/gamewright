//! Headless tour of a block-out place: floods the walkable grid from the start,
//! frames every reached room (and optionally every doorway), writes PNGs,
//! `tour.json` with visibility and room facts per picture, and `tour.md`.
use super::*;
use crate::reach::{Index, Point, SPACING, centre, flood_bfs, point_world, snap, stand};
use glam::Mat4;
use gw_assets::blockout::{Fog, Plan, RoomBox, Way, rooms};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    time::Instant,
};
use world_viewer::desktop::bvh::MeshBvh;

pub struct TourOptions {
    pub dir: PathBuf,
    pub views: usize,
    pub doors: bool,
    pub rooms: Option<Vec<String>>,
    pub eyes: Option<PathBuf>,
    pub lit: bool,
    pub lantern: bool,
    pub size: [u32; 2],
    pub all_models: bool,
    pub no_parallax: bool,
    pub no_cull: bool,
    pub full_detail: bool,
    pub detail: f32,
    /// The share of their distance that the ground's plants are drawn to.
    pub cover: f32,
    pub cull_pixels: Option<f32>,
    pub no_cracks: bool,
    pub hour: Option<f32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TourReport {
    pub plan: String,
    #[serde(skip_serializing_if = "is_false")]
    pub lantern: bool,
    pub start: StartInfo,
    pub rooms: Vec<RoomReport>,
    pub doors: Vec<ViewReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StartInfo {
    pub at: [f32; 3],
    pub yaw: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomReport {
    pub id: String,
    pub reached: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<RouteReport>,
    pub air: Option<AirSpec>,
    pub facts: RoomFacts,
    pub views: Vec<ViewReport>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoomFacts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floor: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<Option<[f32; 2]>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<f32>,
    pub size: [f32; 2],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub water: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surfaces: Option<Vec<(String, f32)>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RouteReport {
    pub length: f32,
    pub points: Vec<[f32; 3]>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AirSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    pub colour: [f32; 3],
    pub strength: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fog: Option<Fog>,
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Debug, Clone, Serialize)]
pub struct ViewReport {
    pub file: String,
    pub room: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub join: Option<String>,
    pub eye: [f32; 3],
    pub feet: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub at: String,
    pub open: f32,
    #[serde(skip_serializing_if = "is_false")]
    pub blind: bool,
    /// For a doorway through a join: whether a walk that stays on the join's
    /// own floor gets from the near room's side to the far room's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub through: Option<bool>,
    /// Metres that walk got along the join's line from the near side: the
    /// whole crossing when `through`, else where it stopped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub through_m: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub median: Option<f32>,
    pub air: Option<AirSpec>,
    pub seen: Vec<Thing>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Thing {
    pub kind: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub at: [f32; 3],
    pub distance: f32,
    pub frame: [f32; 4],
}

/// Walk across a join from the points that touch the near room (`near`, join
/// point first) toward those that touch the far room, keeping to walkable
/// points inside the join's footprint `area` (grown by 0.3 m). It asks only
/// where the walk can stand, not which part owns the floor, since points on a
/// stair's risers belong to no part. Gives whether the walk reaches the far
/// side, and how far it got along `line` from the near side, in metres: the
/// whole crossing when it gets there.
fn cross_join<I: Iterator<Item = Point>>(
    area: ([f32; 2], [f32; 2]),
    near: &BTreeSet<(Point, Point)>,
    far: &BTreeSet<(Point, Point)>,
    line: Vec2,
    walkable: &HashMap<Point, u32>,
    steps_from: &impl std::ops::Fn(Point) -> I,
) -> (bool, f32) {
    let (lo, hi) = (Vec2::from(area.0) - 0.3, Vec2::from(area.1) + 0.3);
    let inside = |p: Point| {
        let xz = point_vec3(p).xz();
        xz.cmpge(lo).all() && xz.cmple(hi).all()
    };
    let along = |p: Point| point_vec3(p).xz().dot(line);
    let start = near.iter().map(|&(pj, _)| along(pj)).fold(f32::INFINITY, f32::min);
    let goal: HashSet<Point> = far.iter().map(|&(pj, _)| pj).collect();
    let goal_at = far.iter().map(|&(pj, _)| along(pj)).fold(f32::NEG_INFINITY, f32::max);
    let mut seen: HashSet<Point> = near.iter().map(|&(pj, _)| pj).collect();
    let mut queue: VecDeque<Point> = seen.iter().copied().collect();
    let mut furthest = start;
    while let Some(p) = queue.pop_front() {
        furthest = furthest.max(along(p));
        if goal.contains(&p) {
            return (true, (goal_at - start).max(0.));
        }
        for q in steps_from(p) {
            if walkable.contains_key(&q) && inside(q) && seen.insert(q) {
                queue.push_back(q);
            }
        }
    }
    (false, (furthest - start).max(0.))
}

fn round3(v: f32) -> f32 {
    let r = (v * 1000.).round() / 1000.;
    if r == 0. { 0. } else { r }
}

fn round2(v: f32) -> f32 {
    let r = (v * 100.).round() / 100.;
    if r == 0. { 0. } else { r }
}

fn round_vec3(v: Vec3) -> [f32; 3] {
    [round3(v.x), round3(v.y), round3(v.z)]
}

fn aspect_of(size: [u32; 2]) -> f32 {
    size[0] as f32 / size[1].max(1) as f32
}

fn view_projection(sight: Sight, aspect: f32, far: f32) -> Mat4 {
    Mat4::perspective_rh(Sight::FOV_Y, aspect, Sight::NEAR, far)
        * Mat4::look_to_rh(sight.eye, sight.forward, Vec3::Y)
}

/// Own-floor ownership of `feet`: prefers rooms over joins and then smaller area.
fn owner_of(parts: &[RoomBox], feet: [f32; 3]) -> Option<usize> {
    parts
        .iter()
        .enumerate()
        .filter(|(_, r)| r.stands_on(feet))
        .min_by(|(_, a), (_, b)| {
            b.room
                .cmp(&a.room)
                .then_with(|| a.area().total_cmp(&b.area()))
                .then_with(|| a.volume().total_cmp(&b.volume()))
        })
        .map(|(i, _)| i)
}

fn air_for_room(plan: Option<&Plan>, room_id: Option<&str>) -> Option<AirSpec> {
    let ambient = plan?.ambient.as_ref()?;
    if let Some(id) = room_id
        && let Some(entry) = ambient.rooms.iter().find(|r| r.rooms.iter().any(|n| n == id))
    {
        return Some(AirSpec {
            room: Some(id.to_owned()),
            colour: entry.colour,
            strength: entry.strength,
            fog: entry.fog.clone(),
        });
    }
    Some(AirSpec {
        room: None,
        colour: ambient.colour,
        strength: ambient.strength,
        fog: ambient.fog.clone(),
    })
}

fn air_at_eye(place: &level::Place, eye: Vec3) -> Option<AirSpec> {
    let air = place.lighting.air_at(eye);
    air_for_room(place.plan.as_ref(), air.room.as_deref())
}

fn point_vec3(p: Point) -> Vec3 {
    let w = point_world(p);
    vec3(w[0], w[1], w[2])
}

/// Reconstruct the BFS path from `start` to `goal` and collapse straight runs.
fn route_to(start: Point, goal: Point, parent: &HashMap<Point, Point>) -> RouteReport {
    let mut path = vec![goal];
    let mut cur = goal;
    while cur != start {
        let Some(&prev) = parent.get(&cur) else {
            break;
        };
        path.push(prev);
        cur = prev;
    }
    path.reverse();
    let mut length = 0.0_f32;
    for pair in path.windows(2) {
        length += point_vec3(pair[0]).distance(point_vec3(pair[1]));
    }
    let mut collapsed: Vec<[f32; 3]> = Vec::new();
    for (i, &pt) in path.iter().enumerate() {
        let keep = if i == 0 || i + 1 == path.len() {
            true
        } else {
            let prev = path[i - 1];
            let next = path[i + 1];
            let d1 = (pt.0 - prev.0, pt.1 - prev.1, pt.2 - prev.2);
            let d2 = (next.0 - pt.0, next.1 - pt.1, next.2 - pt.2);
            d1 != d2
        };
        if keep {
            collapsed.push(round_vec3(point_vec3(pt)));
        }
    }
    RouteReport {
        length: round2(length),
        points: collapsed,
    }
}

/// Spread up to `n` spots across `spots` by farthest-point sampling, starting
/// from the spot nearest `seed`.
fn spread_spots(spots: &[Point], seed: Vec3, n: usize) -> Vec<Point> {
    if spots.is_empty() || n == 0 {
        return vec![];
    }
    let positions: Vec<Vec3> = spots.iter().map(|&p| point_vec3(p)).collect();
    let first = positions
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.distance_squared(seed).total_cmp(&b.distance_squared(seed)))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let mut chosen = vec![first];
    let mut min_d2: Vec<f32> = positions
        .iter()
        .map(|p| p.distance_squared(positions[first]))
        .collect();
    let count = n.min(spots.len());
    while chosen.len() < count {
        let next = min_d2
            .iter()
            .enumerate()
            .filter(|(i, _)| !chosen.contains(i))
            .max_by(|(_, a), (_, b)| a.total_cmp(b))
            .map(|(i, _)| i);
        let Some(next) = next else { break };
        chosen.push(next);
        let added = positions[next];
        for (i, p) in positions.iter().enumerate() {
            let d2 = p.distance_squared(added);
            if d2 < min_d2[i] {
                min_d2[i] = d2;
            }
        }
    }
    chosen.into_iter().map(|i| spots[i]).collect()
}

/// Reject an eye when a two-sided cast in any of the 26 directions hits
/// block-out or a model within 0.45 m, or when most of the 6 axis rays first
/// hit a model triangle from its back (inside a model).
fn is_eye_clear(bvh: &MeshBvh, eye: Vec3) -> bool {
    const CLEARANCE: f32 = 0.45;
    let axes = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    let mut back_model_hits = 0u32;
    for dir in axes {
        if let Some(hit) = bvh.cast_two_sided(eye, dir, f32::INFINITY, None) {
            if hit.t < CLEARANCE {
                return false;
            }
            if hit.owner.is_some() && hit.back {
                back_model_hits += 1;
            }
        }
    }
    if back_model_hits >= 4 {
        return false;
    }
    for dx in -1i32..=1 {
        for dy in -1i32..=1 {
            for dz in -1i32..=1 {
                let sum = dx.abs() + dy.abs() + dz.abs();
                if sum <= 1 {
                    continue;
                }
                let dir = vec3(dx as f32, dy as f32, dz as f32).normalize();
                if bvh.cast_two_sided(eye, dir, CLEARANCE, None).is_some() {
                    return false;
                }
            }
        }
    }
    true
}

/// Share of a 16 x 10 grid of camera rays that travel further than 1.5 m
/// without hitting block-out or a model (two-sided).
fn view_openness(bvh: &MeshBvh, sight: Sight, aspect: f32) -> f32 {
    const COLS: usize = 16;
    const ROWS: usize = 10;
    const DIST: f32 = 1.5;
    let fwd = sight.forward.normalize();
    let right = fwd.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(fwd);
    let tan_y = (Sight::FOV_Y * 0.5).tan();
    let tan_x = tan_y * aspect;
    let mut far = 0usize;
    for iy in 0..ROWS {
        let ny = 1.0 - ((iy as f32 + 0.5) / ROWS as f32) * 2.0;
        for ix in 0..COLS {
            let nx = ((ix as f32 + 0.5) / COLS as f32) * 2.0 - 1.0;
            let dir = (fwd + right * (nx * tan_x) + up * (ny * tan_y)).normalize();
            if bvh.cast_two_sided(sight.eye, dir, DIST, None).is_none() {
                far += 1;
            }
        }
    }
    far as f32 / (COLS * ROWS) as f32
}

/// Box centre and 8 corners pulled 10% toward the centre.
fn box_samples(lo: Vec3, hi: Vec3) -> [Vec3; 9] {
    let c = (lo + hi) * 0.5;
    let mut out = [c; 9];
    for i in 0..8 {
        let corner = vec3(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        out[i + 1] = corner.lerp(c, 0.1);
    }
    out
}

/// Test a set of sample points against the camera frustum and BVH (block-out
/// and models). Returns `[x0, y0, x1, y1]` in 0..1 image coordinates when at
/// least one point is seen.
fn visible_frame(
    eye: Vec3,
    vp: Mat4,
    bvh: &MeshBvh,
    samples: &[Vec3],
    skip_owner: Option<usize>,
    allowance: f32,
) -> Option<[f32; 4]> {
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    let mut any = false;
    for &q in samples {
        let clip = vp * q.extend(1.);
        if clip.w <= Sight::NEAR {
            continue;
        }
        let ndc = clip.truncate() / clip.w;
        if !((-1.0..=1.0).contains(&ndc.x)
            && (-1.0..=1.0).contains(&ndc.y)
            && (0.0..=1.0).contains(&ndc.z))
        {
            continue;
        }
        let to = q - eye;
        let dist = to.length();
        if dist > allowance {
            let dir = to / dist;
            if bvh
                .cast_two_sided(eye, dir, dist - allowance, skip_owner)
                .is_some()
            {
                continue;
            }
        }
        let fx = (ndc.x * 0.5 + 0.5).clamp(0., 1.);
        let fy = (0.5 - ndc.y * 0.5).clamp(0., 1.);
        x0 = x0.min(fx);
        y0 = y0.min(fy);
        x1 = x1.max(fx);
        y1 = y1.max(fy);
        any = true;
    }
    any.then_some([round3(x0), round3(y0), round3(x1), round3(y1)])
}

/// Compute every marker and every room/join part visible from `sight`.
pub(crate) fn seen_from(
    place: &level::Place,
    parts: &[RoomBox],
    bvh: &MeshBvh,
    sight: Sight,
    aspect: f32,
) -> Vec<Thing> {
    const MARKER_ALLOWANCE: f32 = 0.3;
    const BOX_ALLOWANCE: f32 = 0.05;
    let vp = view_projection(sight, aspect, 4096.);
    let eye = sight.eye;
    let mut placed_by_marker: HashMap<usize, usize> = HashMap::new();
    for (pi, p) in place.models.placed.iter().enumerate() {
        // The model itself comes before its parts that move.
        placed_by_marker.entry(p.marker).or_insert(pi);
    }
    let mut out = Vec::new();
    for (i, marker) in place.level.markers.iter().enumerate() {
        let pos = Vec3::from(marker.position);
        let path = place
            .level
            .marker_sources
            .get(i)
            .and_then(|s| s.path.clone());
        let (kind, id, frame) = if let Some(model_id) = marker.model() {
            let frame = match placed_by_marker.get(&i).copied() {
                Some(pi) => {
                    let p = &place.models.placed[pi];
                    let samples = box_samples(p.lo, p.hi);
                    visible_frame(eye, vp, bvh, &samples, Some(pi), BOX_ALLOWANCE)
                }
                None => {
                    let samples = [pos, pos + Vec3::Y * 0.3];
                    visible_frame(eye, vp, bvh, &samples, None, MARKER_ALLOWANCE)
                }
            };
            ("model".to_owned(), model_id.to_owned(), frame)
        } else if let Some(light_id) = marker.light() {
            let samples = [pos, pos + Vec3::Y * 0.3];
            (
                "light".to_owned(),
                light_id.to_owned(),
                visible_frame(eye, vp, bvh, &samples, None, MARKER_ALLOWANCE),
            )
        } else if let Some(effect_id) = marker.effect() {
            let samples = [pos, pos + Vec3::Y * 0.3];
            (
                "effect".to_owned(),
                effect_id.to_owned(),
                visible_frame(eye, vp, bvh, &samples, None, MARKER_ALLOWANCE),
            )
        } else if let Some((way, conn_id)) = marker.way() {
            let kind = match way {
                Way::Entry => "entry",
                Way::Exit => "exit",
                Way::Link => "link",
            };
            let samples = [pos, pos + Vec3::Y * 0.3];
            (
                kind.to_owned(),
                conn_id.to_owned(),
                visible_frame(eye, vp, bvh, &samples, None, MARKER_ALLOWANCE),
            )
        } else if marker.kind == "room" {
            // The room itself is listed as a part; its marker adds nothing.
            continue;
        } else {
            let samples = [pos, pos + Vec3::Y * 0.3];
            (
                marker.kind.clone(),
                marker.kind.clone(),
                visible_frame(eye, vp, bvh, &samples, None, MARKER_ALLOWANCE),
            )
        };
        if let Some(frame) = frame {
            out.push(Thing {
                kind,
                id,
                path,
                at: round_vec3(pos),
                distance: round2(pos.distance(eye)),
                frame,
            });
        }
    }
    for part in parts {
        let lo = vec3(part.min[0], part.low, part.min[1]);
        let hi = vec3(part.max[0], part.high, part.max[1]);
        let samples = box_samples(lo, hi);
        if let Some(frame) = visible_frame(eye, vp, bvh, &samples, None, BOX_ALLOWANCE) {
            let at = Vec3::from(part.centre());
            out.push(Thing {
                kind: if part.room { "room" } else { "join" }.to_owned(),
                id: part.id.clone(),
                path: None,
                at: round_vec3(at),
                distance: round2(at.distance(eye)),
                frame,
            });
        }
    }
    out.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.id.cmp(&b.id))
    });
    out
}

#[derive(Clone, Copy)]
struct CameraPose {
    eye: Vec3,
    feet: f32,
    yaw: f32,
    pitch: f32,
}

#[allow(clippy::too_many_arguments)]
fn make_view(
    place: &level::Place,
    parts: &[RoomBox],
    bvh: &MeshBvh,
    aspect: f32,
    file: String,
    join: Option<String>,
    pose: CameraPose,
    open_override: Option<f32>,
) -> ViewReport {
    let sight = Sight {
        eye: pose.eye,
        forward: forward(pose.yaw, pose.pitch),
    };
    let open_raw = open_override.unwrap_or_else(|| view_openness(bvh, sight, aspect));
    let blind = open_raw < 0.5;
    let yaw_deg = round2(pose.yaw.to_degrees().rem_euclid(360.));
    let pitch_deg = round2(pose.pitch.to_degrees());
    let eye_r = round_vec3(pose.eye);
    let at = format!(
        "{},{},{},{},{}",
        eye_r[0], eye_r[1], eye_r[2], yaw_deg, pitch_deg
    );
    let room = owner_of(parts, [pose.eye.x, pose.feet, pose.eye.z]).map(|i| parts[i].id.clone());
    let air = air_at_eye(place, pose.eye);
    let seen = seen_from(place, parts, bvh, sight, aspect);
    ViewReport {
        file,
        room,
        join,
        eye: eye_r,
        feet: round3(pose.feet),
        yaw: yaw_deg,
        pitch: pitch_deg,
        at,
        open: round2(open_raw),
        blind,
        through: None,
        through_m: None,
        median: None,
        air,
        seen,
    }
}

/// Precomputed block-out triangle summary for fast per-room surface shares.
struct FaceSummary {
    centre: Vec3,
    area: f32,
    paint: u16,
}

fn summarize_faces(level: &Level) -> Vec<FaceSummary> {
    let has_paint = level.paint.len() * 3 == level.mesh.len();
    if !has_paint {
        return vec![];
    }
    let mut out = Vec::with_capacity(level.paint.len());
    for (i, t) in level.mesh.as_chunks::<3>().0.iter().enumerate() {
        let a = vec3(t[0][0], t[0][1], t[0][2]);
        let b = vec3(t[1][0], t[1][1], t[1][2]);
        let c = vec3(t[2][0], t[2][1], t[2][2]);
        let area = 0.5 * (b - a).cross(c - a).length();
        if area <= 0.0 {
            continue;
        }
        out.push(FaceSummary {
            centre: (a + b + c) * (1.0 / 3.0),
            area,
            paint: level.paint[i],
        });
    }
    out
}

fn unreached_facts(room: &RoomBox) -> RoomFacts {
    RoomFacts {
        floor: None,
        ceiling: None,
        open: None,
        size: [
            round2((room.max[0] - room.min[0]).max(0.)),
            round2((room.max[1] - room.min[1]).max(0.)),
        ],
        area: None,
        water: None,
        surfaces: None,
    }
}

fn compute_room_facts(
    spots: &[Point],
    bvh: &MeshBvh,
    faces: &[FaceSummary],
    palette: &[String],
) -> RoomFacts {
    let mut floor_lo = f32::INFINITY;
    let mut floor_hi = f32::NEG_INFINITY;
    let mut min_gx = i32::MAX;
    let mut max_gx = i32::MIN;
    let mut min_gz = i32::MAX;
    let mut max_gz = i32::MIN;
    let mut ceil_lo = f32::INFINITY;
    let mut ceil_hi = f32::NEG_INFINITY;
    let mut open_count = 0usize;

    for &p in spots {
        let w = point_vec3(p);
        floor_lo = floor_lo.min(w.y);
        floor_hi = floor_hi.max(w.y);
        min_gx = min_gx.min(p.0);
        max_gx = max_gx.max(p.0);
        min_gz = min_gz.min(p.1);
        max_gz = max_gz.max(p.1);
        if let Some(hit) = bvh.cast_blockout(vec3(w.x, w.y + 0.05, w.z), Vec3::Y, 100.0) {
            ceil_lo = ceil_lo.min(hit.point.y);
            ceil_hi = ceil_hi.max(hit.point.y);
        } else {
            open_count += 1;
        }
    }

    let all_open = open_count == spots.len();
    let ceiling = if all_open {
        Some(None)
    } else {
        Some(Some([round2(ceil_lo), round2(ceil_hi)]))
    };
    let open_share = open_count as f32 / spots.len() as f32;
    let open_r = round2(open_share);
    let open = (open_count > 0 && open_r > 0.0).then_some(open_r);
    let size = [
        round2((max_gx - min_gx + 1) as f32 * SPACING),
        round2((max_gz - min_gz + 1) as f32 * SPACING),
    ];
    let area = round2(spots.len() as f32 * SPACING * SPACING);

    let y_lo = floor_lo - 0.5;
    let y_hi = if all_open {
        floor_hi + 8.0
    } else {
        ceil_hi + 0.5
    };
    let gw = (max_gx - min_gx + 1) as usize;
    let gh = (max_gz - min_gz + 1) as usize;
    let mut grid = vec![false; gw * gh];
    for &p in spots {
        let ix = (p.0 - min_gx) as usize;
        let iz = (p.1 - min_gz) as usize;
        grid[iz * gw + ix] = true;
    }
    let min_x = min_gx as f32 * SPACING - 1.0;
    let max_x = (max_gx + 1) as f32 * SPACING + 1.0;
    let min_z = min_gz as f32 * SPACING - 1.0;
    let max_z = (max_gz + 1) as f32 * SPACING + 1.0;

    let mut by_paint = vec![0.0_f32; palette.len()];
    let mut total_area = 0.0_f32;
    for f in faces {
        let c = f.centre;
        if c.y < y_lo || c.y > y_hi || c.x < min_x || c.x > max_x || c.z < min_z || c.z > max_z {
            continue;
        }
        let (cx, cz) = snap(vec2(c.x, c.z));
        let x0 = (cx - 4).max(min_gx);
        let x1 = (cx + 4).min(max_gx);
        let z0 = (cz - 4).max(min_gz);
        let z1 = (cz + 4).min(max_gz);
        let c2 = vec2(c.x, c.z);
        let mut near = false;
        'outer: for gz in z0..=z1 {
            let row = (gz - min_gz) as usize * gw;
            for gx in x0..=x1 {
                if grid[row + (gx - min_gx) as usize]
                    && centre(gx, gz).distance_squared(c2) <= 1.0
                {
                    near = true;
                    break 'outer;
                }
            }
        }
        if near {
            if let Some(slot) = by_paint.get_mut(f.paint as usize) {
                *slot += f.area;
            }
            total_area += f.area;
        }
    }

    let mut water = false;
    let mut surfaces: Vec<(String, f32)> = vec![];
    if total_area > 0.0 {
        for (i, &a) in by_paint.iter().enumerate() {
            if a <= 0.0 {
                continue;
            }
            let name = &palette[i];
            if name.to_ascii_lowercase().contains("water") {
                water = true;
            }
            let share = a / total_area;
            if share >= 0.01 {
                surfaces.push((name.clone(), round2(share)));
            }
        }
        surfaces.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }

    RoomFacts {
        floor: Some([round2(floor_lo), round2(floor_hi)]),
        ceiling,
        open,
        size,
        area: Some(area),
        water: Some(water),
        surfaces: Some(surfaces),
    }
}

struct EyeSpec {
    file: String,
    eye: Vec3,
    yaw: f32,
    pitch: f32,
    join: Option<String>,
}

fn parse_at_value(val: &serde_json::Value) -> Result<(Vec3, f32, f32)> {
    let nums: Vec<f32> = match val {
        serde_json::Value::String(s) => s
            .split(',')
            .map(|p| p.trim().parse::<f32>())
            .collect::<std::result::Result<Vec<_>, _>>()
            .with_context(|| format!("invalid `at` {s:?}: expected X,Y,Z,YAW,PITCH"))?,
        serde_json::Value::Array(arr) => arr
            .iter()
            .map(|v| {
                v.as_f64()
                    .map(|n| n as f32)
                    .context("expected numbers in `at` array")
            })
            .collect::<Result<Vec<_>>>()?,
        _ => bail!("`at` must be a string \"X,Y,Z,YAW,PITCH\" or an array of five numbers"),
    };
    if nums.len() != 5 || nums.iter().any(|v| !v.is_finite()) {
        bail!("`at` must give five finite numbers X,Y,Z,YAW,PITCH");
    }
    Ok((
        vec3(nums[0], nums[1], nums[2]),
        nums[3].to_radians(),
        nums[4].to_radians(),
    ))
}

fn parse_eye_entry(obj: &serde_json::Map<String, serde_json::Value>) -> Result<EyeSpec> {
    let file = obj
        .get("file")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .context("eye entry needs a non-empty string `file`")?
        .to_owned();
    let at_val = obj.get("at").context("eye entry needs `at`")?;
    let (eye, yaw, pitch) = parse_at_value(at_val)?;
    let join = obj
        .get("join")
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned());
    Ok(EyeSpec {
        file,
        eye,
        yaw,
        pitch,
        join,
    })
}

fn read_eyes_file(path: &Path) -> Result<Vec<EyeSpec>> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("Cannot read --eyes file {}", path.display()))?;
    let val: serde_json::Value = serde_json::from_str(&raw)
        .with_context(|| format!("Cannot parse --eyes JSON {}", path.display()))?;
    let mut specs = vec![];
    match val {
        serde_json::Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                // Other fields are ignored, so views copied whole from a
                // tour.json can be listed as they stand.
                let obj = item
                    .as_object()
                    .with_context(|| format!("--eyes entry {i}: expected JSON object"))?;
                specs.push(parse_eye_entry(obj).with_context(|| format!("--eyes entry {i}"))?);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(rooms) = map.get("rooms").and_then(|v| v.as_array()) {
                for room in rooms {
                    if let Some(views) = room.get("views").and_then(|v| v.as_array()) {
                        for view in views {
                            if let Some(obj) = view.as_object() {
                                specs.push(parse_eye_entry(obj)?);
                            }
                        }
                    }
                }
            }
            if let Some(doors) = map.get("doors").and_then(|v| v.as_array()) {
                for door in doors {
                    if let Some(obj) = door.as_object() {
                        specs.push(parse_eye_entry(obj)?);
                    }
                }
            }
        }
        _ => bail!(
            "--eyes {}: expected a tour.json object or an array of {{file, at}}",
            path.display()
        ),
    }
    Ok(specs)
}

/// Whether a `door-A-B.png` filename touches any room in `wanted`.
/// Matches against known part ids so hyphenated room ids (such as `U-EX`) work.
fn door_touches_wanted(
    file: &str,
    view_room: Option<&str>,
    parts: &[RoomBox],
    wanted: &HashSet<String>,
) -> bool {
    if let Some(stem) = file
        .strip_prefix("door-")
        .and_then(|s| s.strip_suffix(".png"))
    {
        for a in parts {
            if let Some(rest) = stem
                .strip_prefix(&a.id)
                .and_then(|s| s.strip_prefix('-'))
                && parts.iter().any(|b| b.id == rest)
            {
                return wanted.contains(&a.id) || wanted.contains(rest);
            }
        }
    }
    view_room.is_some_and(|r| wanted.contains(r))
}

/// Plan the full tour (routes, room views, doorway views, visibility and room
/// facts) without opening a renderer.
pub(crate) fn plan_tour(
    place: &level::Place,
    plan_label: &str,
    opts: &TourOptions,
) -> Result<TourReport> {
    let (start_eye, start_yaw) = level::start(&place.level)
        .context("The level has no \"spawn\" or \"entry:\" marker to start from")?;
    let start_feet = start_eye - Vec3::Y * EYE;
    let solids = solids(&place.level);
    let index = Index::new(&solids);
    // Explicit eyes also work on bare ground. The room flood only knows
    // about box tops and cannot supply room routes from a terrain start.
    let (start_pt, dist, parent) = match stand(&index, start_feet) {
        Ok(pt) => {
            let (dist, parent, _) = flood_bfs(&index, pt);
            (pt, dist, parent)
        }
        Err(_) if opts.eyes.is_some() && place.level.terrain.is_some() => {
            (Default::default(), HashMap::new(), HashMap::new())
        }
        Err(_) => bail!(
            "Nothing to stand on at the start (x {:.1} y {:.1} z {:.1})",
            start_feet.x,
            start_feet.y,
            start_feet.z
        ),
    };
    let parts = place.plan.as_ref().map(rooms).unwrap_or_default();

    // Validate --rooms against known room ids.
    let wanted_rooms: Option<HashSet<String>> = if let Some(list) = &opts.rooms {
        let known: Vec<&str> = parts
            .iter()
            .filter(|p| p.room)
            .map(|p| p.id.as_str())
            .collect();
        let known_set: HashSet<&str> = known.iter().copied().collect();
        for id in list {
            if !known_set.contains(id.as_str()) {
                bail!(
                    "--rooms: unknown room {id:?}; known rooms: {}",
                    known.join(", ")
                );
            }
        }
        Some(list.iter().cloned().collect())
    } else {
        None
    };

    let bvh = MeshBvh::build_with_models(&place.level, &place.palette, &place.models);
    let aspect = aspect_of(opts.size);
    let faces = summarize_faces(&place.level);

    // Own-floor ownership for every reached walkable point.
    let mut owner: HashMap<Point, usize> = HashMap::with_capacity(dist.len());
    let mut spots_by_part: Vec<Vec<Point>> = vec![vec![]; parts.len()];
    for &p in dist.keys() {
        if let Some(pi) = owner_of(&parts, point_world(p)) {
            owner.insert(p, pi);
            spots_by_part[pi].push(p);
        }
    }
    // The walk's map has no order: sort, so the same plan gives the same eyes.
    for spots in &mut spots_by_part {
        spots.sort_unstable();
    }

    // `--eyes FILE` mode: retake the exact given eyes without clearance/blind retakes.
    if let Some(eyes_path) = &opts.eyes {
        let specs = read_eyes_file(eyes_path)?;
        let mut eyes_by_room: HashMap<String, Vec<ViewReport>> = HashMap::new();
        let mut other_eyes: Vec<ViewReport> = vec![];
        let mut door_views: Vec<ViewReport> = vec![];

        for spec in specs {
            let f0 = spec.eye.y - EYE;
            let feet = if owner_of(&parts, [spec.eye.x, f0, spec.eye.z]).is_some() {
                f0
            } else {
                ground(index.near(spec.eye.xz()), spec.eye.xz(), spec.eye.y - 0.1)
                    .filter(|&g| (f0 - g).abs() <= 0.5)
                    .unwrap_or(f0)
            };
            let view = make_view(
                place,
                &parts,
                &bvh,
                aspect,
                spec.file,
                spec.join,
                CameraPose {
                    eye: spec.eye,
                    feet,
                    yaw: spec.yaw,
                    pitch: spec.pitch,
                },
                None,
            );
            if view.file.starts_with("door-") {
                if let Some(wanted) = &wanted_rooms
                    && !door_touches_wanted(&view.file, view.room.as_deref(), &parts, wanted)
                {
                    continue;
                }
                door_views.push(view);
            } else {
                if let Some(wanted) = &wanted_rooms
                    && !view.room.as_deref().is_some_and(|r| wanted.contains(r))
                {
                    continue;
                }
                if let Some(r) = view.room.clone() {
                    eyes_by_room.entry(r).or_default().push(view);
                } else {
                    other_eyes.push(view);
                }
            }
        }

        let mut reached_rooms: Vec<(f32, RoomReport)> = vec![];
        let mut unreached_rooms: Vec<RoomReport> = vec![];
        for (pi, room) in parts.iter().enumerate() {
            if !room.room {
                continue;
            }
            if let Some(wanted) = &wanted_rooms {
                if !wanted.contains(&room.id) {
                    continue;
                }
            } else if !eyes_by_room.contains_key(&room.id) {
                continue;
            }
            let spots = &spots_by_part[pi];
            let air = air_for_room(place.plan.as_ref(), Some(&room.id));
            let views = eyes_by_room.remove(&room.id).unwrap_or_default();
            if spots.is_empty() {
                unreached_rooms.push(RoomReport {
                    id: room.id.clone(),
                    reached: false,
                    route: None,
                    air,
                    facts: unreached_facts(room),
                    views,
                });
                continue;
            }
            let seed = Vec3::from(room.room_marker.unwrap_or_else(|| room.centre()));
            let goal = spread_spots(spots, seed, 1)[0];
            let route = route_to(start_pt, goal, &parent);
            let route_len = route.length;
            let facts = compute_room_facts(spots, &bvh, &faces, &place.palette);
            reached_rooms.push((
                route_len,
                RoomReport {
                    id: room.id.clone(),
                    reached: true,
                    route: Some(route),
                    air,
                    facts,
                    views,
                },
            ));
        }
        reached_rooms.sort_by(|(la, a), (lb, b)| la.total_cmp(lb).then_with(|| a.id.cmp(&b.id)));
        let mut room_reports: Vec<RoomReport> = reached_rooms.into_iter().map(|(_, r)| r).collect();
        room_reports.extend(unreached_rooms);
        // Any remaining non-room eyes (e.g. join or outside) when --rooms is not set.
        if wanted_rooms.is_none() {
            let mut leftover: Vec<(String, Vec<ViewReport>)> = eyes_by_room.into_iter().collect();
            leftover.sort_by(|a, b| a.0.cmp(&b.0));
            for (id, views) in leftover {
                let facts = parts
                    .iter()
                    .find(|p| p.id == id)
                    .map(unreached_facts)
                    .unwrap_or(RoomFacts {
                        floor: None,
                        ceiling: None,
                        open: None,
                        size: [0., 0.],
                        area: None,
                        water: None,
                        surfaces: None,
                    });
                room_reports.push(RoomReport {
                    id,
                    reached: true,
                    route: None,
                    air: None,
                    facts,
                    views,
                });
            }
            if !other_eyes.is_empty() {
                room_reports.push(RoomReport {
                    id: "other".to_owned(),
                    reached: true,
                    route: None,
                    air: None,
                    facts: RoomFacts {
                        floor: None,
                        ceiling: None,
                        open: None,
                        size: [0., 0.],
                        area: None,
                        water: None,
                        surfaces: None,
                    },
                    views: other_eyes,
                });
            }
        }

        return Ok(TourReport {
            plan: plan_label.to_owned(),
            lantern: opts.lit && opts.lantern,
            start: StartInfo {
                at: round_vec3(start_eye),
                yaw: round2(start_yaw.to_degrees().rem_euclid(360.)),
            },
            rooms: room_reports,
            doors: door_views,
        });
    }

    // Standard tour: choose spots with clearance, blind test & retakes.
    let mut reached_rooms: Vec<(f32, RoomReport)> = vec![];
    let mut unreached_rooms: Vec<RoomReport> = vec![];
    let pitch_room = (-5.0_f32).to_radians();
    let yaw_offsets = [
        0.0_f32,
        45.0_f32.to_radians(),
        -45.0_f32.to_radians(),
        90.0_f32.to_radians(),
        -90.0_f32.to_radians(),
    ];

    for (pi, room) in parts.iter().enumerate() {
        if !room.room {
            continue;
        }
        if let Some(wanted) = &wanted_rooms
            && !wanted.contains(&room.id)
        {
            continue;
        }
        let spots = &spots_by_part[pi];
        let air = air_for_room(place.plan.as_ref(), Some(&room.id));
        if spots.is_empty() {
            unreached_rooms.push(RoomReport {
                id: room.id.clone(),
                reached: false,
                route: None,
                air,
                facts: unreached_facts(room),
                views: vec![],
            });
            continue;
        }
        let seed = Vec3::from(room.room_marker.unwrap_or_else(|| room.centre()));
        let count = opts.views.min(spots.len());
        let pool_size = (opts.views * 4).min(spots.len());
        let pool = spread_spots(spots, seed, pool_size);
        let spot_positions: Vec<Vec3> = spots.iter().map(|&p| point_vec3(p)).collect();
        let base_yaw = |p: Vec3| -> f32 {
            let far = spot_positions
                .iter()
                .max_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)))
                .copied()
                .unwrap_or(p);
            let d = (far - p).xz();
            if d.length_squared() > 1e-6 {
                d.x.atan2(-d.y)
            } else {
                0.
            }
        };

        let mut used_reserves: HashSet<usize> = HashSet::new();
        let mut chosen_spots: Vec<Point> = Vec::with_capacity(count);
        let mut views = Vec::with_capacity(count);
        for k in 0..count {
            let mut chosen_good: Option<(usize, CameraPose, f32)> = None;
            let mut best_clear: Option<(f32, usize, CameraPose)> = None;
            let mut best_any: Option<(f32, usize, CameraPose)> = None;

            let candidates = std::iter::once(k)
                .chain((count..pool.len()).filter(|i| !used_reserves.contains(i)));
            for ci in candidates {
                let p = point_vec3(pool[ci]);
                let eye = vec3(p.x, p.y + EYE, p.z);
                let clear = is_eye_clear(&bvh, eye);
                let y0 = base_yaw(p);
                for &dy in &yaw_offsets {
                    let pose = CameraPose {
                        eye,
                        feet: p.y,
                        yaw: y0 + dy,
                        pitch: pitch_room,
                    };
                    let sight = Sight {
                        eye,
                        forward: forward(pose.yaw, pose.pitch),
                    };
                    let open = view_openness(&bvh, sight, aspect);
                    if clear && open >= 0.5 {
                        chosen_good = Some((ci, pose, open));
                        break;
                    }
                    if clear && best_clear.is_none_or(|(b, _, _)| open > b) {
                        best_clear = Some((open, ci, pose));
                    }
                    if best_any.is_none_or(|(b, _, _)| open > b) {
                        best_any = Some((open, ci, pose));
                    }
                }
                if chosen_good.is_some() {
                    break;
                }
            }

            let (ci, pose, open) = chosen_good
                .or_else(|| best_clear.map(|(o, ci, pose)| (ci, pose, o)))
                .or_else(|| best_any.map(|(o, ci, pose)| (ci, pose, o)))
                .unwrap();
            if ci >= count {
                used_reserves.insert(ci);
            }
            chosen_spots.push(pool[ci]);
            let file = format!("{}-{}.png", room.id, k + 1);
            views.push(make_view(
                place,
                &parts,
                &bvh,
                aspect,
                file,
                None,
                pose,
                Some(open),
            ));
        }

        let route = route_to(start_pt, chosen_spots[0], &parent);
        let route_len = route.length;
        let facts = compute_room_facts(spots, &bvh, &faces, &place.palette);
        reached_rooms.push((
            route_len,
            RoomReport {
                id: room.id.clone(),
                reached: true,
                route: Some(route),
                air,
                facts,
                views,
            },
        ));
    }
    reached_rooms.sort_by(|(la, a), (lb, b)| la.total_cmp(lb).then_with(|| a.id.cmp(&b.id)));
    let mut room_reports: Vec<RoomReport> = reached_rooms.into_iter().map(|(_, r)| r).collect();
    room_reports.extend(unreached_rooms);

    // Doorways: joins produce room-A -> room-B views on the join's line; direct
    // room-room contacts with no join keep the middle-step method.
    let mut door_views: Vec<(u32, ViewReport)> = vec![];
    if opts.doors && !parts.is_empty() {
        let mut join_contacts: BTreeMap<usize, BTreeMap<usize, BTreeSet<(Point, Point)>>> =
            BTreeMap::new();
        let mut direct_steps: BTreeMap<(usize, usize), Vec<(Point, Point)>> = BTreeMap::new();

        // The walkable points one step from `p`, by the walk's own rules.
        let steps_from = |p: Point| {
            let index = &index;
            let feet = p.2 as f32 / 100.;
            [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().filter_map(move |(dx, dz)| {
                let q_xz = centre(p.0 + dx, p.1 + dz);
                if blocked(index.near(q_xz), q_xz, feet) {
                    return None;
                }
                let g = ground(index.near(q_xz), q_xz, feet)?;
                Some((p.0 + dx, p.1 + dz, (g * 100.).round() as i32))
            })
        };
        for (&p, &oa) in &owner {
            for q in steps_from(p) {
                let Some(&ob) = owner.get(&q) else { continue };
                if oa == ob {
                    continue;
                }
                match (parts[oa].room, parts[ob].room) {
                    (false, true) => {
                        join_contacts
                            .entry(oa)
                            .or_default()
                            .entry(ob)
                            .or_default()
                            .insert((p, q));
                    }
                    (true, false) => {
                        join_contacts
                            .entry(ob)
                            .or_default()
                            .entry(oa)
                            .or_default()
                            .insert((q, p));
                    }
                    (true, true) => {
                        if oa < ob {
                            direct_steps.entry((oa, ob)).or_default().push((p, q));
                        } else {
                            direct_steps.entry((ob, oa)).or_default().push((q, p));
                        }
                    }
                    (false, false) => {}
                }
            }
        }

        let try_backoff = |base_xz: Vec2,
                           through: Vec2,
                           target_eye: Vec3,
                           ref_y: f32,
                           require_owner: Option<usize>,
                           require_clear: bool|
         -> Option<(Vec2, f32)> {
            for back in [1.5_f32, 1.25, 1.0, 0.75, 0.5, 0.25, 0.0] {
                let cand = base_xz - through * back;
                if blocked(index.near(cand), cand, ref_y) {
                    continue;
                }
                let Some(g) = ground(index.near(cand), cand, ref_y) else {
                    continue;
                };
                if (g - ref_y).abs() > STEP {
                    continue;
                }
                if let Some(req) = require_owner
                    && owner_of(&parts, [cand.x, g, cand.y]) != Some(req)
                {
                    continue;
                }
                let cand_eye = vec3(cand.x, g + EYE, cand.y);
                let to_door = target_eye - cand_eye;
                let len = to_door.length();
                let clear_line = len <= 0.05
                    || bvh
                        .cast_two_sided(cand_eye, to_door / len, len - 0.05, None)
                        .is_none();
                if !clear_line {
                    continue;
                }
                if require_clear && !is_eye_clear(&bvh, cand_eye) {
                    continue;
                }
                return Some((cand, g));
            }
            None
        };

        let mut joined_pairs: HashSet<(usize, usize)> = HashSet::new();
        for (j, room_map) in join_contacts {
            let rlist: Vec<usize> = room_map.keys().copied().collect();
            let join_centre_xz = vec2(
                (parts[j].min[0] + parts[j].max[0]) * 0.5,
                (parts[j].min[1] + parts[j].max[1]) * 0.5,
            );
            for a_i in 0..rlist.len() {
                for b_i in (a_i + 1)..rlist.len() {
                    let r1 = rlist[a_i];
                    let r2 = rlist[b_i];
                    joined_pairs.insert((r1.min(r2), r1.max(r2)));
                    if let Some(wanted) = &wanted_rooms
                        && !wanted.contains(&parts[r1].id)
                        && !wanted.contains(&parts[r2].id)
                    {
                        continue;
                    }
                    let steps1 = &room_map[&r1];
                    let steps2 = &room_map[&r2];
                    let d1 = steps1
                        .iter()
                        .map(|&(_, pr)| dist.get(&pr).copied().unwrap_or(u32::MAX))
                        .min()
                        .unwrap_or(u32::MAX);
                    let d2 = steps2
                        .iter()
                        .map(|&(_, pr)| dist.get(&pr).copied().unwrap_or(u32::MAX))
                        .min()
                        .unwrap_or(u32::MAX);
                    let (room_a, room_b, steps_a, steps_b, order) = if d1 <= d2 {
                        (r1, r2, steps1, steps2, d1)
                    } else {
                        (r2, r1, steps2, steps1, d2)
                    };
                    let mean = |steps: &BTreeSet<(Point, Point)>| -> Vec3 {
                        let sum = steps.iter().fold(Vec3::ZERO, |acc, &(pj, pr)| {
                            acc + (point_vec3(pj) + point_vec3(pr)) * 0.5
                        });
                        sum / steps.len().max(1) as f32
                    };
                    let mean_a = mean(steps_a);
                    let mean_b = mean(steps_b);
                    let through = (mean_b - mean_a).xz().normalize_or(Vec2::NEG_Y);
                    let ref_y = mean_a.y;
                    let a_proj = (join_centre_xz - mean_a.xz()).dot(through).max(0.0);
                    let entry_xz = join_centre_xz - through * a_proj;
                    let door_eye_centre = vec3(join_centre_xz.x, ref_y + EYE, join_centre_xz.y);
                    let door_eye_entry = vec3(entry_xz.x, ref_y + EYE, entry_xz.y);

                    let (stand_xz, stand_feet) = try_backoff(
                        join_centre_xz,
                        through,
                        door_eye_centre,
                        ref_y,
                        Some(room_a),
                        true,
                    )
                    .or_else(|| {
                        try_backoff(
                            entry_xz,
                            through,
                            door_eye_entry,
                            ref_y,
                            Some(room_a),
                            true,
                        )
                    })
                    .or_else(|| {
                        try_backoff(join_centre_xz, through, door_eye_centre, ref_y, None, true)
                    })
                    .or_else(|| {
                        try_backoff(
                            entry_xz,
                            through,
                            door_eye_entry,
                            ref_y,
                            Some(room_a),
                            false,
                        )
                    })
                    .or_else(|| {
                        try_backoff(join_centre_xz, through, door_eye_centre, ref_y, None, false)
                    })
                    .unwrap_or((entry_xz, ref_y));

                    let eye = vec3(stand_xz.x, stand_feet + EYE, stand_xz.y);
                    let yaw = through.x.atan2(-through.y);
                    let file = format!("door-{}-{}.png", parts[room_a].id, parts[room_b].id);
                    let (crossed, crossed_m) = cross_join(
                        (parts[j].min, parts[j].max),
                        steps_a,
                        steps_b,
                        through,
                        &dist,
                        &steps_from,
                    );
                    let mut view = make_view(
                        place,
                        &parts,
                        &bvh,
                        aspect,
                        file,
                        Some(parts[j].id.clone()),
                        CameraPose {
                            eye,
                            feet: stand_feet,
                            yaw,
                            pitch: 0.,
                        },
                        None,
                    );
                    view.through = Some(crossed);
                    view.through_m = Some(round2(crossed_m));
                    door_views.push((order, view));
                }
            }
        }

        // Direct room-room contacts with no join between them.
        for ((ia, ib), mut steps) in direct_steps {
            steps.sort_unstable();
            if steps.is_empty() || joined_pairs.contains(&(ia.min(ib), ia.max(ib))) {
                continue;
            }
            if let Some(wanted) = &wanted_rooms
                && !wanted.contains(&parts[ia].id)
                && !wanted.contains(&parts[ib].id)
            {
                continue;
            }
            let sum = steps.iter().fold(Vec3::ZERO, |acc, &(p, q)| {
                acc + (point_vec3(p) + point_vec3(q)) * 0.5
            });
            let middle = sum / steps.len() as f32;
            let &(p, q) = steps
                .iter()
                .min_by(|&&(a0, a1), &&(b0, b1)| {
                    let ma = (point_vec3(a0) + point_vec3(a1)) * 0.5;
                    let mb = (point_vec3(b0) + point_vec3(b1)) * 0.5;
                    ma.distance_squared(middle)
                        .total_cmp(&mb.distance_squared(middle))
                })
                .unwrap();
            let da = dist.get(&p).copied().unwrap_or(u32::MAX);
            let db = dist.get(&q).copied().unwrap_or(u32::MAX);
            let (near_pt, far_pt, first, second, order) = if da <= db {
                (p, q, ia, ib, da)
            } else {
                (q, p, ib, ia, db)
            };
            let near_pos = point_vec3(near_pt);
            let far_pos = point_vec3(far_pt);
            let mid = (near_pos + far_pos) * 0.5;
            let through = (far_pos - near_pos).xz().normalize_or(Vec2::NEG_Y);
            let door_eye = vec3(mid.x, near_pos.y + EYE, mid.z);

            let (stand_xz, stand_feet) =
                try_backoff(mid.xz(), through, door_eye, near_pos.y, Some(first), true)
                    .or_else(|| try_backoff(mid.xz(), through, door_eye, near_pos.y, None, true))
                    .or_else(|| {
                        try_backoff(mid.xz(), through, door_eye, near_pos.y, Some(first), false)
                    })
                    .or_else(|| try_backoff(mid.xz(), through, door_eye, near_pos.y, None, false))
                    .unwrap_or((near_pos.xz(), near_pos.y));

            let eye = vec3(stand_xz.x, stand_feet + EYE, stand_xz.y);
            let yaw = through.x.atan2(-through.y);
            let file = format!("door-{}-{}.png", parts[first].id, parts[second].id);
            door_views.push((
                order,
                make_view(
                    place,
                    &parts,
                    &bvh,
                    aspect,
                    file,
                    None,
                    CameraPose {
                        eye,
                        feet: stand_feet,
                        yaw,
                        pitch: 0.,
                    },
                    None,
                ),
            ));
        }

        door_views.sort_by(|(da, a), (db, b)| da.cmp(db).then_with(|| a.file.cmp(&b.file)));
        let mut seen_files: HashSet<String> = HashSet::new();
        door_views.retain(|(_, v)| seen_files.insert(v.file.clone()));
    }

    Ok(TourReport {
        plan: plan_label.to_owned(),
        lantern: opts.lit && opts.lantern,
        start: StartInfo {
            at: round_vec3(start_eye),
            yaw: round2(start_yaw.to_degrees().rem_euclid(360.)),
        },
        rooms: room_reports,
        doors: door_views.into_iter().map(|(_, v)| v).collect(),
    })
}

fn format_air_md(air: Option<&AirSpec>) -> String {
    let Some(air) = air else {
        return "none".to_owned();
    };
    let mut s = format!(
        "{} (colour [{:.3}, {:.3}, {:.3}], strength {:.2}",
        match &air.room {
            Some(r) => format!("room {r}"),
            None => "place".to_owned(),
        },
        air.colour[0],
        air.colour[1],
        air.colour[2],
        air.strength
    );
    if let Some(fog) = &air.fog {
        s.push_str(&format!(", fog density {:.3}", fog.density));
    }
    s.push(')');
    s
}

fn fmt_dim(v: f32) -> String {
    if (v - v.round()).abs() < 0.05 {
        format!("{:.0}", v.round())
    } else {
        format!("{v:.1}")
    }
}

fn format_facts_md(facts: &RoomFacts) -> String {
    let Some(floor) = facts.floor else {
        return format!(
            "Size {} × {} m",
            fmt_dim(facts.size[0]),
            fmt_dim(facts.size[1])
        );
    };
    let mut segs: Vec<String> = vec![];
    if (floor[1] - floor[0]).abs() < 0.05 {
        segs.push(format!("Floor {:.1} m", floor[0]));
    } else {
        segs.push(format!("Floor {:.1}–{:.1} m", floor[0], floor[1]));
    }
    match facts.ceiling {
        Some(Some([lo, hi])) => {
            let mut c = if (hi - lo).abs() < 0.05 {
                format!("ceiling {lo:.1} m")
            } else {
                format!("ceiling {lo:.1}–{hi:.1} m")
            };
            if let Some(open) = facts.open {
                c.push_str(&format!(" ({:.0}% open)", open * 100.0));
            }
            segs.push(c);
        }
        Some(None) => segs.push("open sky".to_owned()),
        None => {}
    }
    let area = facts.area.unwrap_or(0.0);
    segs.push(format!(
        "{} × {} m, {} m²",
        fmt_dim(facts.size[0]),
        fmt_dim(facts.size[1]),
        fmt_dim(area)
    ));
    if facts.water == Some(true) {
        segs.push("water".to_owned());
    }
    if let Some(surfaces) = &facts.surfaces
        && !surfaces.is_empty()
    {
        let s = surfaces
            .iter()
            .map(|(name, share)| format!("{name} {:.0}%", share * 100.0))
            .collect::<Vec<_>>()
            .join(", ");
        segs.push(s);
    }
    segs.join(" · ")
}

fn format_seen_md(seen: &[Thing]) -> String {
    if seen.is_empty() {
        return "nothing".to_owned();
    }
    let mut counts: Vec<(String, usize)> = vec![];
    for t in seen {
        match counts.iter_mut().find(|(id, _)| id == &t.id) {
            Some((_, n)) => *n += 1,
            None => counts.push((t.id.clone(), 1)),
        }
    }
    counts
        .into_iter()
        .map(|(id, n)| if n > 1 { format!("{id} ×{n}") } else { id })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Median Rec. 709 luma of an sRGB picture as written, in 0..=1 rounded to two decimals.
fn median_luma(image: &image::RgbaImage) -> f32 {
    const BINS: usize = 4096;
    let mut hist = [0u32; BINS];
    let mut count = 0u64;
    for p in image.pixels() {
        let y = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0;
        let bin = ((y * (BINS - 1) as f32).round() as usize).min(BINS - 1);
        hist[bin] += 1;
        count += 1;
    }
    if count == 0 {
        return 0.0;
    }
    let at = |rank: u64| -> f32 {
        let mut acc = 0u64;
        for (bin, &n) in hist.iter().enumerate() {
            acc += n as u64;
            if acc > rank {
                return bin as f32 / (BINS - 1) as f32;
            }
        }
        1.0
    };
    let lo = at((count - 1) / 2);
    let hi = at(count / 2);
    round2((lo + hi) * 0.5)
}

fn write_view_md(out: &mut String, view: &ViewReport) {
    out.push_str(&format!("![{}]({})", view.file, view.file));
    if let Some(m) = view.median {
        out.push_str(&format!(" · median {m:.2}"));
    }
    if view.blind {
        out.push_str(" (blind: mostly one near surface)");
    }
    match (view.through, view.through_m) {
        (Some(true), Some(m)) => out.push_str(&format!(" (through: {m:.1} m across the join)")),
        (Some(false), Some(m)) => {
            out.push_str(&format!(" (NO WAY THROUGH: the join's floor stops {m:.1} m in)"))
        }
        _ => {}
    }
    out.push('\n');
    out.push_str(&format!("Seen: {}\n\n", format_seen_md(&view.seen)));
}

fn write_markdown(report: &TourReport) -> String {
    let mut out = format!("# Tour of {}\n\n", report.plan);
    out.push_str(&format!(
        "Start: `at {:.2},{:.2},{:.2}` yaw `{:.1}°`\n\n",
        report.start.at[0], report.start.at[1], report.start.at[2], report.start.yaw
    ));
    for room in &report.rooms {
        out.push_str(&format!("## {}\n\n", room.id));
        out.push_str(&format!("{}\n\n", format_facts_md(&room.facts)));
        if !room.reached {
            out.push_str(&format!(
                "Not reached on foot from the start. Air: {}.\n\n",
                format_air_md(room.air.as_ref())
            ));
            continue;
        }
        let len = room.route.as_ref().map_or(0., |r| r.length);
        out.push_str(&format!(
            "Route: {:.1} m · Air: {}\n\n",
            len,
            format_air_md(room.air.as_ref())
        ));
        for view in &room.views {
            write_view_md(&mut out, view);
        }
    }
    if !report.doors.is_empty() {
        out.push_str("## Doorways\n\n");
        for view in &report.doors {
            write_view_md(&mut out, view);
        }
    }
    out
}

fn check_empty_dir(dir: &Path) -> Result<()> {
    if dir.exists() {
        if !dir.is_dir() {
            bail!("--tour {}: exists and is not a directory", dir.display());
        }
        if std::fs::read_dir(dir)?.next().is_some() {
            bail!(
                "--tour {}: directory is not empty; refusing to overwrite files",
                dir.display()
            );
        }
    } else {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("Cannot create {}", dir.display()))?;
    }
    Ok(())
}

pub fn run(path: &Path, opts: &TourOptions) -> Result<()> {
    let started = Instant::now();
    check_empty_dir(&opts.dir)?;
    let place = level::read_with_cracks(path, !opts.no_cracks)?;
    if let Some(line) = gw_assets::blockout::tweak::summary(&place.tweaks) {
        eprintln!("{line}");
    }
    let plan_label = path.to_string_lossy().into_owned();
    let mut report = plan_tour(&place, &plan_label, opts)?;

    let mut renderer = Renderer::headless()?;
    renderer.resize_frame(opts.size[0], opts.size[1]);
    let mut stage = LevelStage::new(&mut renderer, &place.level, Quality::High)?;
    stage.set_models(&renderer, &place.models)?;
    stage.set_surfaces(&renderer, &place.surfaces);
    stage.set_lighting(&place.lighting);
    stage.set_placed_effects(&renderer, &place.effects);
    stage.set_effects(level::Effects::All);
    stage.set_all_effects(opts.all_models);
    stage.set_lit(opts.lit);
    stage.set_lantern(opts.lantern);
    stage.set_shadows(false);
    stage.set_water_reflection(true);
    stage.set_parallax(!opts.no_parallax);
    stage.set_culling(!opts.no_cull);
    stage.set_detail_levels(!opts.full_detail);
    stage.set_detail(opts.detail);
    stage.land.plant_reach = opts.cover;
    stage.set_all_models(opts.all_models);
    if let Some(pixels) = opts.cull_pixels {
        stage.set_cull_pixels(pixels);
    }
    stage.set_cut(&renderer, None);
    if let Some(hour) = opts.hour {
        let (dark, evening) = super::hour_light(hour);
        stage.land.set_hour(dark, evening);
    }
    let model_positions = feet(&place.models);
    // Advance effects 2.5 s (150 fixed 60 Hz ticks) per view so flames are full,
    // smoke has risen, drips have fallen and dust motes are in mid-air.
    const TOUR_WARM_SECONDS: f32 = 2.5;

    let sites = std::env::var_os("GW_LEVEL_SITES").is_some_and(|s|s=="1")
        .then(||site_marks(&place.level));
    let mut draw_view = |view: &ViewReport| -> Result<f32> {
        let eye = Vec3::from(view.eye);
        let shown = (!opts.all_models).then(|| {
            model_positions
                .iter()
                .map(|at| at.is_none_or(|p| p.distance(eye) < MODELS_NEAR * stage.land.detail))
                .collect()
        });
        stage.show_models(&renderer, shown);
        if opts.lit {
            // Reset air blend so each camera pose immediately gets its room air.
            stage.set_lit(false);
            stage.set_lit(true);
        }
        if !place.effects.is_empty() {
            stage.warm_effects(eye, TOUR_WARM_SECONDS);
        }
        let sight = Sight {
            eye,
            forward: forward(view.yaw.to_radians(), view.pitch.to_radians()),
        };
        stage.reset_culling();
        stage.draw(&renderer, None, sight, 0., |o| {
            if let Some(sites) = &sites {
                let inside = place.level.terrain.as_deref().is_some_and(|t|level::inside_terrain(t,eye));
                draw_sites(o,sites,eye,None,inside);
            }
        });
        let image = renderer.readback()?;
        let median = median_luma(&image);
        let out_path = opts.dir.join(&view.file);
        image
            .save(&out_path)
            .with_context(|| format!("Writing {}", out_path.display()))?;
        Ok(median)
    };

    let mut room_view_count = 0usize;
    for room in &mut report.rooms {
        for view in &mut room.views {
            view.median = Some(draw_view(view)?);
            room_view_count += 1;
        }
    }
    for view in &mut report.doors {
        view.median = Some(draw_view(view)?);
    }

    let json_path = opts.dir.join("tour.json");
    let mut json = serde_json::to_string_pretty(&report)?;
    json.push('\n');
    std::fs::write(&json_path, json)?;

    let md_path = opts.dir.join("tour.md");
    std::fs::write(&md_path, write_markdown(&report))?;

    let reached = report.rooms.iter().filter(|r| r.reached).count();
    println!(
        "{} rooms, {} reached, {} views, {} doors in {:.1} s",
        report.rooms.len(),
        reached,
        room_view_count,
        report.doors.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Affine3A;
    use gw_assets::rigid::Painted;
    use std::sync::atomic::{AtomicU64, Ordering};
    use world_viewer::desktop::level::{Kind, Models, Placed, Shape};

    fn default_opts() -> TourOptions {
        TourOptions {
            dir: PathBuf::from("unused"),
            views: 2,
            doors: true,
            rooms: None,
            eyes: None,
            lit: false,
            lantern: false,
            size: [640, 400],
            all_models: false,
            no_parallax: false,
            no_cull: false,
            full_detail: false,
            detail: 1.,
            cover: 1.,
            cull_pixels: None,
            no_cracks: false,
            hour: None,
        }
    }

    fn place_from_json(val: serde_json::Value) -> level::Place {
        let plan: Plan = serde_json::from_value(val).unwrap();
        let built = plan.build().unwrap();
        let lighting = level::Lighting::load(&plan, &built);
        let palette = plan.palette.keys().cloned().collect();
        level::Place {
            level: built,
            plan: Some(plan),
            models: Models::default(),
            surfaces: level::Surfaces::default(),
            palette,
            lighting,
            effects: level::PlacedEffects::default(),
            tweaks: vec![],
            read: None,
        }
    }

    /// Build a closed box mesh (outward CCW faces) spanning `lo..hi` in model space.
    fn box_mesh(lo: Vec3, hi: Vec3) -> Vec<[f32; 6]> {
        let v = |x: f32, y: f32, z: f32| [x, y, z, 0.5, 0.5, 0.5];
        let mut m = Vec::with_capacity(36);
        let mut quad = |a: [f32; 6], b: [f32; 6], c: [f32; 6], d: [f32; 6]| {
            m.extend([a, b, c, a, c, d]);
        };
        // +Z
        quad(
            v(lo.x, lo.y, hi.z),
            v(hi.x, lo.y, hi.z),
            v(hi.x, hi.y, hi.z),
            v(lo.x, hi.y, hi.z),
        );
        // -Z
        quad(
            v(hi.x, lo.y, lo.z),
            v(lo.x, lo.y, lo.z),
            v(lo.x, hi.y, lo.z),
            v(hi.x, hi.y, lo.z),
        );
        // +X
        quad(
            v(hi.x, lo.y, hi.z),
            v(hi.x, lo.y, lo.z),
            v(hi.x, hi.y, lo.z),
            v(hi.x, hi.y, hi.z),
        );
        // -X
        quad(
            v(lo.x, lo.y, lo.z),
            v(lo.x, lo.y, hi.z),
            v(lo.x, hi.y, hi.z),
            v(lo.x, hi.y, lo.z),
        );
        // +Y
        quad(
            v(lo.x, hi.y, hi.z),
            v(hi.x, hi.y, hi.z),
            v(hi.x, hi.y, lo.z),
            v(lo.x, hi.y, lo.z),
        );
        // -Y
        quad(
            v(lo.x, lo.y, lo.z),
            v(hi.x, lo.y, lo.z),
            v(hi.x, lo.y, hi.z),
            v(lo.x, lo.y, hi.z),
        );
        m
    }

    fn add_rigid_box(
        place: &mut level::Place,
        id: &str,
        marker_idx: usize,
        at: Vec3,
        lo: Vec3,
        hi: Vec3,
    ) {
        let kind_idx = place.models.kinds.len();
        place.models.kinds.push(Kind {
            id: id.into(),
            path: PathBuf::new(),
            model: Shape::Rigid(Painted {
                mesh: box_mesh(lo, hi),
                ..Painted::default()
            }),
            surface: None,
            lo,
            hi,
        });
        place.models.placed.push(Placed {
            kind: kind_idx,
            marker: marker_idx,
            at: Affine3A::from_translation(at),
            yaw: 0.,
            solid: false,
            lo: at + lo,
            hi: at + hi,
        });
    }

    fn two_storey_place() -> level::Place {
        // Wrap two-storey.json into a Hall room plus an Entry room beyond the
        // north doorway, with markers in front of and behind the north wall.
        let mut base: serde_json::Value =
            serde_json::from_str(include_str!("two-storey.json")).unwrap();
        let mut hall_steps = base["steps"].as_array().unwrap().clone();
        // Remove the top-level spawn from hall_steps and add room + visible prop mark.
        let spawn = hall_steps.pop().unwrap();
        hall_steps.push(serde_json::json!({
            "op": "mark", "id": "room-1", "kind": "room", "at": [6, 0, 10]
        }));
        hall_steps.push(serde_json::json!({
            "op": "mark", "id": "in-front", "kind": "beacon", "at": [6, 2, 4]
        }));
        let entry_steps = serde_json::json!([
            {"op": "add", "min": [0, -1, -10], "max": [24, 0, 0], "paint": "floor"},
            {"op": "add", "min": [0, 0, -10], "max": [24, 8, 0], "paint": "wall"},
            {"op": "cut", "min": [1, 0, -9], "max": [23, 8, 0]},
            {"op": "mark", "id": "room-1", "kind": "room", "at": [12, 0, -5]},
            {"op": "mark", "id": "behind-wall", "kind": "secret", "at": [4, 2, -4]}
        ]);
        base["parts"] = serde_json::json!({
            "Hall": hall_steps,
            "Entry": entry_steps
        });
        base["steps"] = serde_json::json!([
            {"op": "place", "part": "Hall", "at": [0, 0, 0]},
            {"op": "place", "part": "Entry", "at": [0, 0, 0]},
            spawn
        ]);
        place_from_json(base)
    }

    #[test]
    fn the_same_plan_gives_the_same_eyes() {
        // Each walk map gets its own random order: plan five times over.
        let place = two_storey_place();
        let opts = TourOptions {
            doors: true,
            ..default_opts()
        };
        let eyes = || {
            let report = plan_tour(&place, "two-storey.json", &opts).unwrap();
            let rooms = report.rooms.iter().flat_map(|r| r.views.iter());
            rooms
                .chain(report.doors.iter())
                .map(|v| v.at.clone())
                .collect::<Vec<_>>()
        };
        let first = eyes();
        assert!(first.len() > 2);
        for _ in 0..4 {
            assert_eq!(eyes(), first);
        }
    }

    #[test]
    fn tour_reaches_every_room_respects_view_count_and_visibility() {
        let place = two_storey_place();
        let opts = default_opts();
        let report = plan_tour(&place, "two-storey.json", &opts).unwrap();
        assert_eq!(report.rooms.len(), 2);
        assert!(report.rooms.iter().all(|r| r.reached));
        assert_eq!(report.rooms[0].id, "Hall");
        assert_eq!(report.rooms[1].id, "Entry");
        assert!(
            report.rooms[0].route.as_ref().unwrap().length
                < report.rooms[1].route.as_ref().unwrap().length
        );
        assert_eq!(report.rooms[0].views.len(), 2);
        assert_eq!(report.rooms[1].views.len(), 2);
        assert_eq!(report.doors.len(), 1);
        assert_eq!(report.doors[0].file, "door-Hall-Entry.png");

        let parts = rooms(place.plan.as_ref().unwrap());
        let bvh = MeshBvh::build_with_models(&place.level, &place.palette, &place.models);
        let sight = Sight {
            eye: vec3(2.5, EYE, 5.0),
            forward: forward(0., 0.),
        };
        let seen = seen_from(&place, &parts, &bvh, sight, aspect_of(opts.size));
        assert!(
            seen.iter()
                .any(|t| t.path.as_deref() == Some("Hall/in-front")),
            "marker in front of the wall should be seen: {seen:?}"
        );
        assert!(
            !seen
                .iter()
                .any(|t| t.path.as_deref() == Some("Entry/behind-wall")),
            "marker behind the wall must not be seen: {seen:?}"
        );
        assert!(seen.windows(2).all(|w| w[0].distance <= w[1].distance));
    }

    #[test]
    fn overlapping_boxes_stay_on_own_floor_and_report_own_room() {
        // L-shaped room A wraps around square room B so A's axis-aligned box
        // completely encloses B's footprint. Every view of A must stand on A's
        // own floor and report room "A".
        let place = place_from_json(serde_json::json!({
            "version": 1, "unit": 0.5,
            "palette": {"floor": [0.4, 0.4, 0.4], "wall": [0.5, 0.5, 0.5]},
            "parts": {
                "A": [
                    {"op": "add", "min": [0, -1, 0], "max": [20, 0, 8], "paint": "floor"},
                    {"op": "add", "min": [0, -1, 8], "max": [8, 0, 20], "paint": "floor"},
                    {"op": "add", "min": [0, 0, 0], "max": [20, 8, 1], "paint": "wall"},
                    {"op": "add", "min": [0, 0, 0], "max": [1, 8, 20], "paint": "wall"},
                    {"op": "mark", "id": "r", "kind": "room", "at": [4, 0, 4]}
                ],
                "B": [
                    {"op": "add", "min": [8, -1, 8], "max": [20, 0, 20], "paint": "floor"},
                    {"op": "add", "min": [19, 0, 8], "max": [20, 8, 20], "paint": "wall"},
                    {"op": "add", "min": [8, 0, 19], "max": [20, 8, 20], "paint": "wall"},
                    {"op": "mark", "id": "r", "kind": "room", "at": [14, 0, 14]}
                ]
            },
            "steps": [
                {"op": "place", "part": "A", "at": [0, 0, 0]},
                {"op": "place", "part": "B", "at": [0, 0, 0]},
                {"op": "mark", "kind": "spawn", "at": [4, 0, 4]}
            ]
        }));
        let parts = rooms(place.plan.as_ref().unwrap());
        let room_a = parts.iter().find(|p| p.id == "A").unwrap();
        let mut opts = default_opts();
        opts.views = 4;
        let report = plan_tour(&place, "overlap.json", &opts).unwrap();
        let rep_a = report.rooms.iter().find(|r| r.id == "A").unwrap();
        assert_eq!(rep_a.views.len(), 4);
        for v in &rep_a.views {
            assert_eq!(v.room.as_deref(), Some("A"), "view {v:?} left room A");
            assert!(
                room_a.stands_on([v.eye[0], v.feet, v.eye[2]]),
                "view {v:?} is not on A's own floor"
            );
        }
    }

    #[test]
    fn blind_view_retakes_around_model_and_tiny_room_is_marked_blind() {
        // Big room with a slab model enclosing its first candidate spot (the room marker).
        let mut place = place_from_json(serde_json::json!({
            "version": 1, "unit": 0.5,
            "palette": {"floor": [0.4, 0.4, 0.4], "wall": [0.5, 0.5, 0.5]},
            "models": {"arch": {"path": "unused.glb", "solid": false}},
            "parts": {
                "Big": [
                    {"op": "add", "min": [0, -1, 0], "max": [20, 0, 20], "paint": "floor"},
                    {"op": "add", "min": [0, 0, 0], "max": [20, 8, 1], "paint": "wall"},
                    {"op": "add", "min": [0, 0, 19], "max": [20, 8, 20], "paint": "wall"},
                    {"op": "add", "min": [0, 0, 0], "max": [1, 8, 20], "paint": "wall"},
                    {"op": "add", "min": [19, 0, 0], "max": [20, 8, 20], "paint": "wall"},
                    {"op": "mark", "id": "r", "kind": "room", "at": [10, 0, 10]},
                    {"op": "mark", "id": "arch-1", "kind": "model:arch", "at": [10, 0, 10]}
                ],
                "Tiny": [
                    {"op": "add", "min": [20, -1, 8], "max": [24, 0, 12], "paint": "floor"},
                    {"op": "add", "min": [20, 0, 8], "max": [24, 6, 12], "paint": "wall"},
                    {"op": "cut", "min": [21, 0, 9], "max": [23, 5, 11]},
                    {"op": "cut", "min": [19, 0, 9], "max": [21, 5, 11]},
                    {"op": "mark", "id": "r", "kind": "room", "at": [22, 0, 10]}
                ]
            },
            "steps": [
                {"op": "place", "part": "Big", "at": [0, 0, 0]},
                {"op": "place", "part": "Tiny", "at": [0, 0, 0]},
                {"op": "mark", "kind": "spawn", "at": [4, 0, 4]}
            ]
        }));
        // Place a big hollow stone block right around Big's room marker (5, 0, 5)
        // so the first spot is inside the model and blind.
        let arch_marker = place
            .level
            .markers
            .iter()
            .position(|m| m.model() == Some("arch"))
            .unwrap();
        add_rigid_box(
            &mut place,
            "arch",
            arch_marker,
            vec3(5.0, 0.0, 5.0),
            vec3(-1.2, 0.0, -1.2),
            vec3(1.2, 3.0, 1.2),
        );
        // Also close Tiny's doorway with a non-solid model curtain? Actually
        // Tiny's interior is only 1 m x 1 m (walls 0.5 m away on 3 sides),
        // and we add a non-solid model on the 4th side at x=10.5 so Tiny has
        // walls within 0.6 m on all 4 sides and cannot get an open view.
        let mut opts = default_opts();
        opts.views = 1;
        opts.doors = false;
        let report = plan_tour(&place, "blind.json", &opts).unwrap();
        let big = report.rooms.iter().find(|r| r.id == "Big").unwrap();
        assert_eq!(big.views.len(), 1);
        assert!(
            !big.views[0].blind && big.views[0].open >= 0.5,
            "Big view should be retaken clear of the model: {:?}",
            big.views[0]
        );
        // And verify the eye moved away from the model at (5, 1.65, 5).
        assert!(
            Vec3::from(big.views[0].eye).distance(vec3(5.0, EYE, 5.0)) > 1.2,
            "eye should not remain inside the model: {:?}",
            big.views[0].eye
        );

        // Tiny room: build a 1 m x 1 m enclosed room (spawn inside) with no open sightline.
        let tiny_place = place_from_json(serde_json::json!({
            "version": 1, "unit": 0.5,
            "palette": {"floor": [0.4, 0.4, 0.4], "wall": [0.5, 0.5, 0.5]},
            "parts": {
                "Cupboard": [
                    {"op": "add", "min": [0, -1, 0], "max": [4, 0, 4], "paint": "floor"},
                    {"op": "add", "min": [0, 0, 0], "max": [4, 6, 4], "paint": "wall"},
                    {"op": "cut", "min": [1, 0, 1], "max": [3, 5, 3]},
                    {"op": "mark", "id": "r", "kind": "room", "at": [2, 0, 2]}
                ]
            },
            "steps": [
                {"op": "place", "part": "Cupboard", "at": [0, 0, 0]},
                {"op": "mark", "kind": "spawn", "at": [2, 0, 2]}
            ]
        }));
        let tiny_report = plan_tour(&tiny_place, "tiny.json", &opts).unwrap();
        let cup = &tiny_report.rooms[0];
        assert_eq!(cup.views.len(), 1);
        assert!(cup.views[0].blind, "tiny room must be marked blind: {cup:?}");
        assert!(cup.views[0].open < 0.5);
        let md = write_markdown(&tiny_report);
        assert!(md.contains("(blind: mostly one near surface)"), "{md}");
    }

    #[test]
    fn join_doorway_view_stands_on_join_line_with_join_id() {
        let place = place_from_json(serde_json::json!({
            "version": 1, "unit": 0.5,
            "palette": {"floor": [0.4, 0.4, 0.4], "wall": [0.5, 0.5, 0.5]},
            "parts": {
                "A": [
                    {"op": "add", "min": [0, -1, 0], "max": [12, 0, 12], "paint": "floor"},
                    {"op": "add", "min": [0, 0, 0], "max": [12, 8, 12], "paint": "wall"},
                    {"op": "cut", "min": [1, 0, 1], "max": [11, 8, 11]},
                    {"op": "mark", "id": "r", "kind": "room", "at": [6, 0, 6]}
                ],
                "B": [
                    {"op": "add", "min": [12, -1, 0], "max": [24, 0, 12], "paint": "floor"},
                    {"op": "add", "min": [12, 0, 0], "max": [24, 8, 12], "paint": "wall"},
                    {"op": "cut", "min": [13, 0, 1], "max": [23, 8, 11]},
                    {"op": "mark", "id": "r", "kind": "room", "at": [18, 0, 6]}
                ],
                "J07": [
                    {"op": "cut", "min": [10, 0, 4], "max": [14, 6, 8]},
                    {"op": "add", "min": [11, -1, 4], "max": [13, 0, 8], "paint": "floor"}
                ]
            },
            "steps": [
                {"op": "place", "part": "A", "at": [0, 0, 0]},
                {"op": "place", "part": "B", "at": [0, 0, 0]},
                {"op": "place", "part": "J07", "at": [0, 0, 0]},
                {"op": "mark", "kind": "spawn", "at": [4, 0, 6]}
            ]
        }));
        let report = plan_tour(&place, "join.json", &default_opts()).unwrap();
        assert_eq!(report.doors.len(), 1, "doors: {:?}", report.doors);
        let door = &report.doors[0];
        assert_eq!(door.file, "door-A-B.png");
        assert_eq!(door.join.as_deref(), Some("J07"));
        assert_eq!(door.room.as_deref(), Some("A"));
        // J07 spans x 5.5..6.5, z 2.0..4.0 -> centre (6.0, 3.0), line along +X (yaw 90°).
        assert!(
            (door.eye[2] - 3.0).abs() <= 0.3,
            "eye should be within 0.3 m of join line z=3.0: {:?}",
            door.eye
        );
        assert!(door.eye[0] < 6.0, "eye should stand in A: {:?}", door.eye);
        assert!(
            (door.yaw - 90.0).abs() < 5.0,
            "should face along +X (yaw 90°): {}",
            door.yaw
        );
    }

    #[test]
    fn a_door_view_says_whether_its_join_can_be_crossed() {
        let plan = |walled: bool| {
            let mut join = vec![
                serde_json::json!({"op": "cut", "min": [10, 0, 4], "max": [18, 6, 8]}),
                serde_json::json!({"op": "add", "min": [11, -1, 4], "max": [17, 0, 8], "paint": "floor"}),
            ];
            if walled {
                join.push(serde_json::json!({"op": "add", "min": [13, 0, 4], "max": [15, 6, 8], "paint": "wall"}));
            }
            place_from_json(serde_json::json!({
                "version": 1, "unit": 0.5,
                "palette": {"floor": [0.4, 0.4, 0.4], "wall": [0.5, 0.5, 0.5]},
                "parts": {
                    "A": [
                        {"op": "add", "min": [0, -1, 0], "max": [12, 0, 12], "paint": "floor"},
                        {"op": "add", "min": [0, 0, 0], "max": [12, 8, 12], "paint": "wall"},
                        {"op": "cut", "min": [1, 0, 1], "max": [11, 8, 11]},
                        {"op": "mark", "id": "r", "kind": "room", "at": [6, 0, 6]}
                    ],
                    "B": [
                        {"op": "add", "min": [16, -1, 0], "max": [28, 0, 12], "paint": "floor"},
                        {"op": "add", "min": [16, 0, 0], "max": [28, 8, 12], "paint": "wall"},
                        {"op": "cut", "min": [17, 0, 1], "max": [27, 8, 11]},
                        {"op": "mark", "id": "r", "kind": "room", "at": [22, 0, 6]}
                    ],
                    "J07": join,
                    "ROUND": [
                        {"op": "cut", "min": [10, 0, 9], "max": [18, 6, 11]},
                        {"op": "add", "min": [11, -1, 9], "max": [17, 0, 11], "paint": "floor"}
                    ]
                },
                "steps": [
                    {"op": "place", "part": "A", "at": [0, 0, 0]},
                    {"op": "place", "part": "B", "at": [0, 0, 0]},
                    {"op": "place", "part": "J07", "at": [0, 0, 0]},
                    {"op": "place", "part": "ROUND", "at": [0, 0, 0]},
                    {"op": "mark", "kind": "spawn", "at": [4, 0, 6]}
                ]
            }))
        };
        let door = |walled: bool| {
            let report = plan_tour(&plan(walled), "join.json", &default_opts()).unwrap();
            assert!(report.rooms.iter().all(|r| r.reached), "both rooms reached: {walled}");
            report.doors.into_iter().find(|d| d.join.as_deref() == Some("J07")).unwrap()
        };
        let open = door(false);
        assert_eq!(open.through, Some(true));
        let across = open.through_m.unwrap();
        assert!((1.0..=3.5).contains(&across), "crossing {across} m");
        let shut = door(true);
        assert_eq!(shut.through, Some(false), "{shut:?}");
        assert!(shut.through_m.unwrap() < across, "{shut:?}");
        let json = serde_json::to_value(&shut).unwrap();
        assert_eq!(json["through"], serde_json::json!(false));
        let mut md = String::new();
        write_view_md(&mut md, &shut);
        assert!(md.contains("NO WAY THROUGH"), "{md}");
    }

    #[test]
    fn seen_hides_marker_behind_model_shows_model_and_light_inside_lamp() {
        let mut place = place_from_json(serde_json::json!({
            "version": 1, "unit": 0.5,
            "palette": {"floor": [0.4, 0.4, 0.4]},
            "models": {
                "screen": {"path": "unused.glb", "solid": false},
                "lamp": {"path": "unused.glb", "solid": false}
            },
            "lights": {
                "flame": {"colour": [1.0, 0.8, 0.5], "strength": 5.0, "reach": 8.0}
            },
            "parts": {
                "Hall": [
                    {"op": "add", "min": [-10, -1, -20], "max": [10, 0, 10], "paint": "floor"},
                    {"op": "mark", "id": "r", "kind": "room", "at": [0, 0, 0]},
                    {"op": "mark", "id": "screen-1", "kind": "model:screen", "at": [0, 0, -4]},
                    {"op": "mark", "id": "hidden", "kind": "secret", "at": [0, 2, -10]},
                    {"op": "mark", "id": "lamp-1", "kind": "model:lamp", "at": [8, 2, -6]},
                    {"op": "mark", "id": "flame-1", "kind": "light:flame", "at": [8, 2, -6]}
                ]
            },
            "steps": [
                {"op": "place", "part": "Hall", "at": [0, 0, 0]},
                {"op": "mark", "kind": "spawn", "at": [0, 0, 4]}
            ]
        }));
        let screen_m = place
            .level
            .markers
            .iter()
            .position(|m| m.model() == Some("screen"))
            .unwrap();
        // Wide solid box at (0, 0, -2) blocking the secret marker at (0, 1, -5).
        add_rigid_box(
            &mut place,
            "screen",
            screen_m,
            vec3(0., 0., -2.),
            vec3(-2., 0., -0.2),
            vec3(2., 3., 0.2),
        );
        let lamp_m = place
            .level
            .markers
            .iter()
            .position(|m| m.model() == Some("lamp"))
            .unwrap();
        // Small lamp housing (radius 0.2 m < 0.3 m allowance) around the flame at (4, 1, -3),
        // clear of the screen at x in -2..2.
        add_rigid_box(
            &mut place,
            "lamp",
            lamp_m,
            vec3(4., 1., -3.),
            vec3(-0.2, -0.2, -0.2),
            vec3(0.2, 0.2, 0.2),
        );

        let parts = rooms(place.plan.as_ref().unwrap());
        let bvh = MeshBvh::build_with_models(&place.level, &place.palette, &place.models);
        let sight = Sight {
            eye: vec3(0., EYE, 2.0),
            forward: forward(0., 0.),
        };
        let seen = seen_from(&place, &parts, &bvh, sight, 1.6);
        assert!(
            !seen.iter().any(|t| t.path.as_deref() == Some("Hall/hidden")),
            "marker behind rigid model must be hidden: {seen:?}"
        );
        assert!(
            seen.iter().any(|t| t.path.as_deref() == Some("Hall/screen-1")),
            "model itself must be seen: {seen:?}"
        );
        assert!(
            seen.iter().any(|t| t.path.as_deref() == Some("Hall/flame-1")),
            "light inside its lamp model (within 0.3 m) must be seen: {seen:?}"
        );
    }

    #[test]
    fn room_facts_floor_ceiling_open_size_area_surfaces_and_water() {
        // 8 m x 6 m open floor (unit 0.5 -> 16 x 12 cells), half roofed at y=4.0,
        // half open sky, with a 0.5 m raised step and a water patch.
        let place = place_from_json(serde_json::json!({
            "version": 1, "unit": 0.5,
            "palette": {
                "stone_floor": [0.4, 0.4, 0.4],
                "bog_water": [0.1, 0.2, 0.3],
                "roof_slab": [0.5, 0.5, 0.5]
            },
            "parts": {
                "Pool": [
                    {"op": "add", "min": [0, -1, 0], "max": [12, 0, 12], "paint": "stone_floor"},
                    {"op": "add", "min": [12, -1, 0], "max": [16, 0, 12], "paint": "bog_water"},
                    {"op": "add", "min": [0, 0, 0], "max": [4, 1, 12], "paint": "stone_floor"},
                    {"op": "add", "min": [0, 8, 0], "max": [8, 9, 12], "paint": "roof_slab"},
                    {"op": "mark", "id": "r", "kind": "room", "at": [8, 0, 6]}
                ]
            },
            "steps": [
                {"op": "place", "part": "Pool", "at": [0, 0, 0]},
                {"op": "mark", "kind": "spawn", "at": [8, 0, 6]}
            ]
        }));
        let mut opts = default_opts();
        opts.views = 1;
        opts.doors = false;
        let report = plan_tour(&place, "facts.json", &opts).unwrap();
        let f = &report.rooms[0].facts;
        assert_eq!(f.floor, Some([0.0, 0.5]));
        assert_eq!(f.ceiling, Some(Some([4.0, 4.0])));
        let open = f.open.expect("half of room is open sky");
        assert!((open - 0.5).abs() < 0.05, "open={open}");
        assert!((f.size[0] - 8.0).abs() <= 0.5, "size={:?}", f.size);
        assert!((f.size[1] - 6.0).abs() <= 0.5, "size={:?}", f.size);
        let area = f.area.unwrap();
        assert!((area - 48.0).abs() <= 6.0, "area={area}");
        assert_eq!(f.water, Some(true));
        let surfs = f.surfaces.as_ref().unwrap();
        assert!(surfs.iter().any(|(n, _)| n == "stone_floor"));
        assert!(surfs.iter().any(|(n, _)| n == "bog_water"));
        assert!(surfs.windows(2).all(|w| w[0].1 >= w[1].1));
        assert!(surfs.iter().all(|(_, s)| *s >= 0.01));
    }

    #[test]
    fn fixed_eyes_work_without_box_floors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let plan = dir.path().join("place.json");
        let eyes = dir.path().join("eyes.json");
        std::fs::write(&plan, r#"{"version":1,"unit":0.1,"palette":{"soil":[1,1,1]},
            "steps":[],"terrain":{"file":"ground","materials":["soil"]}}"#)?;
        let mut bytes = b"GWGROUND".to_vec();
        for n in [1i32,64,0,0,1,1,1000,0] { bytes.extend(n.to_le_bytes()); }
        bytes.resize(64,0);
        bytes.extend(250000_i32.to_le_bytes());
        bytes.extend([0,0,0,0,1]);
        std::fs::write(dir.path().join("ground"),bytes)?;
        std::fs::write(&eyes, r#"[{"file":"hill.png","at":"0.5,251.65,0.5,0,0"}]"#)?;
        let mut opts = default_opts();
        opts.eyes = Some(eyes);
        let report = plan_tour(&level::read(&plan)?, "place.json", &opts)?;
        assert_eq!(report.rooms[0].views[0].file, "hill.png");
        Ok(())
    }

    #[test]
    fn eyes_from_tour_json_plain_list_and_rooms_filter() {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "gw-tour-eyes-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let place = two_storey_place();
        let full = plan_tour(&place, "two-storey.json", &default_opts()).unwrap();
        let tour_json = dir.join("tour.json");
        std::fs::write(&tour_json, serde_json::to_string_pretty(&full).unwrap()).unwrap();

        // 1) --eyes from tour.json reproduces the exact same eyes and file names.
        let mut retake_opts = default_opts();
        retake_opts.eyes = Some(tour_json.clone());
        let retake = plan_tour(&place, "two-storey.json", &retake_opts).unwrap();
        let full_views: Vec<_> = full
            .rooms
            .iter()
            .flat_map(|r| r.views.iter())
            .chain(full.doors.iter())
            .map(|v| (&v.file, &v.at))
            .collect();
        let retake_views: Vec<_> = retake
            .rooms
            .iter()
            .flat_map(|r| r.views.iter())
            .chain(retake.doors.iter())
            .map(|v| (&v.file, &v.at))
            .collect();
        assert_eq!(retake_views, full_views);

        // 2) Plain JSON list (both string `at` and numeric array `at`) works.
        let plain_json = dir.join("plain.json");
        std::fs::write(
            &plain_json,
            r#"[
                {"file": "custom-1.png", "at": "2.0,1.65,9.0,0,0"},
                {"file": "door-Hall-Entry.png", "at": [6.0, 1.65, 1.0, 0.0, 0.0]}
            ]"#,
        )
        .unwrap();
        let mut plain_opts = default_opts();
        plain_opts.eyes = Some(plain_json);
        let plain = plan_tour(&place, "two-storey.json", &plain_opts).unwrap();
        assert_eq!(plain.rooms.len(), 1);
        assert_eq!(plain.rooms[0].id, "Hall");
        assert_eq!(plain.rooms[0].views[0].file, "custom-1.png");
        assert_eq!(plain.doors.len(), 1);
        assert_eq!(plain.doors[0].file, "door-Hall-Entry.png");

        // 2b) A view copied whole from tour.json, with every field it has, works too.
        let copied = dir.join("copied.json");
        let view = serde_json::to_value(&full.rooms[0].views[0]).unwrap();
        assert!(view.as_object().unwrap().len() > 3, "{view}");
        std::fs::write(&copied, serde_json::to_string(&[view]).unwrap()).unwrap();
        let mut copied_opts = default_opts();
        copied_opts.eyes = Some(copied);
        let again = plan_tour(&place, "two-storey.json", &copied_opts).unwrap();
        assert_eq!(again.rooms[0].views[0].at, full.rooms[0].views[0].at);

        // 3) --rooms limits rooms (and doors touching them) and rejects unknown ids.
        let mut room_opts = default_opts();
        room_opts.rooms = Some(vec!["Hall".into()]);
        let only_hall = plan_tour(&place, "two-storey.json", &room_opts).unwrap();
        assert_eq!(only_hall.rooms.len(), 1);
        assert_eq!(only_hall.rooms[0].id, "Hall");
        assert_eq!(only_hall.doors.len(), 1);

        room_opts.rooms = Some(vec!["NoSuch".into()]);
        let err = plan_tour(&place, "two-storey.json", &room_opts)
            .unwrap_err()
            .to_string();
        assert!(err.contains("Hall") && err.contains("Entry"), "{err}");

        // 4) Three rooms in a chain A - B - C: --rooms A keeps door-A-B and drops door-B-C.
        let chain = place_from_json(serde_json::json!({
            "version": 1, "unit": 0.5,
            "palette": {"floor": [0.4, 0.4, 0.4]},
            "parts": {
                "A": [
                    {"op": "add", "min": [0, -1, 0], "max": [10, 0, 10], "paint": "floor"},
                    {"op": "mark", "id": "r", "kind": "room", "at": [5, 0, 5]}
                ],
                "B": [
                    {"op": "add", "min": [10, -1, 0], "max": [20, 0, 10], "paint": "floor"},
                    {"op": "mark", "id": "r", "kind": "room", "at": [15, 0, 5]}
                ],
                "C": [
                    {"op": "add", "min": [20, -1, 0], "max": [30, 0, 10], "paint": "floor"},
                    {"op": "mark", "id": "r", "kind": "room", "at": [25, 0, 5]}
                ]
            },
            "steps": [
                {"op": "place", "part": "A", "at": [0, 0, 0]},
                {"op": "place", "part": "B", "at": [0, 0, 0]},
                {"op": "place", "part": "C", "at": [0, 0, 0]},
                {"op": "mark", "kind": "spawn", "at": [5, 0, 5]}
            ]
        }));
        let mut chain_opts = default_opts();
        let all_chain = plan_tour(&chain, "chain.json", &chain_opts).unwrap();
        assert_eq!(all_chain.doors.len(), 2);
        chain_opts.rooms = Some(vec!["A".into()]);
        let only_a = plan_tour(&chain, "chain.json", &chain_opts).unwrap();
        assert_eq!(only_a.rooms.len(), 1);
        assert_eq!(only_a.rooms[0].id, "A");
        assert_eq!(only_a.doors.len(), 1);
        assert_eq!(only_a.doors[0].file, "door-A-B.png");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lantern_flag_and_median_luma_report_in_json_and_markdown() {
        let black = image::RgbaImage::from_pixel(4, 4, image::Rgba([0, 0, 0, 255]));
        assert_eq!(median_luma(&black), 0.0);
        let white = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 255, 255, 255]));
        assert_eq!(median_luma(&white), 1.0);
        let red = image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]));
        assert_eq!(median_luma(&red), 0.21);
        let green = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 255, 0, 255]));
        assert_eq!(median_luma(&green), 0.72);
        let blue = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 255, 255]));
        assert_eq!(median_luma(&blue), 0.07);
        // Mixed image: 3 black, 1 mid-grey (128), 1 white -> median is 0.0; 2 black, 1 mid, 2 white -> 0.50.
        let mut mixed = image::RgbaImage::from_pixel(5, 1, image::Rgba([0, 0, 0, 255]));
        mixed.put_pixel(2, 0, image::Rgba([128, 128, 128, 255]));
        mixed.put_pixel(3, 0, image::Rgba([255, 255, 255, 255]));
        mixed.put_pixel(4, 0, image::Rgba([255, 255, 255, 255]));
        assert_eq!(median_luma(&mixed), 0.5);

        let place = two_storey_place();
        let mut opts = default_opts();
        opts.lit = true;
        opts.lantern = false;
        let off_report = plan_tour(&place, "two-storey.json", &opts).unwrap();
        let off_json = serde_json::to_value(&off_report).unwrap();
        assert!(off_json.get("lantern").is_none(), "{off_json}");

        opts.lantern = true;
        let mut on_report = plan_tour(&place, "two-storey.json", &opts).unwrap();
        on_report.rooms[0].views[0].median = Some(0.24);
        let on_json = serde_json::to_value(&on_report).unwrap();
        assert_eq!(on_json.get("lantern"), Some(&serde_json::json!(true)));
        let m = on_json["rooms"][0]["views"][0]["median"].as_f64().unwrap();
        assert!((m - 0.24).abs() < 1e-6, "median {m}");
        assert!(serde_json::to_string(&on_report).unwrap().contains("\"median\":0.24"));
        let md = write_markdown(&on_report);
        assert!(md.contains("![Hall-1.png](Hall-1.png) · median 0.24"), "{md}");
    }
}
