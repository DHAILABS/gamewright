//! A place file read for the place view: the level as the game builds it and
//! its rooms by id.
//!
//! A version 1 plan holds ids only. Each top-level `place` step stamps one
//! part, named by its id. A part carrying a `room` marker is a room, any other
//! is a join between rooms. The level's GLB has no parts, so it lists no
//! rooms. The plan's connections are its ways in, out and between floors.
use anyhow::Result;
use eframe::egui;
use glam::{IVec2, Vec2, Vec3, Vec3Swizzles, vec2, vec3};
use gw_assets::blockout::{Collider, Level, Plan, RoomBox, Snap, Step, Way};
use std::{collections::HashMap, path::Path};
pub use world_viewer::desktop::bvh::MeshBvh;

/// Highest step a player climbs, as the level viewer walks.
const STEP: f32 = 0.55;
/// Sample spacing for the heights inside a room, in metres.
const SAMPLE: f32 = 0.5;
/// Room a player needs above a floor, as the level viewer walks.
const HEADROOM: f32 = 1.8;

pub struct Room {
    pub id: String,
    /// The part carries a `room` marker. Other parts are joins.
    pub room: bool,
    /// Every box of the part.
    pub lo: Vec3,
    pub hi: Vec3,
    /// The inside's footprint in x and z, within the walls.
    pub min: Vec2,
    pub max: Vec2,
    pub marker: Option<Vec3>,
    /// Heights a player stands at inside the footprint, grouped into 0.25 m
    /// bands with their area in square metres, largest area first, leaving out
    /// bands under 1 m².
    pub heights: Vec<(f32, f32)>,
    /// Area of the footprint open to below the part: holes and shafts.
    pub open: f32,
    /// The underside of the part's own slab over most of its floor, if any.
    pub ceiling: Option<f32>,
    /// Ids of the models standing in it, one per placement.
    pub models: Vec<String>,
    /// `cut_outline` and `cut_sections` (lowest section) polygons of the part
    /// in world metres (x, z), empty when the part has none.
    pub outline: Vec<Vec<Vec2>>,
}

impl Room {
    /// The height with the most standing area, else the footprint's bottom.
    pub fn floor(&self) -> f32 {
        self.heights.first().map_or(self.lo.y, |h| h.0)
    }
    pub fn size(&self) -> Vec2 {
        self.max - self.min
    }
    pub fn centre(&self) -> Vec3 {
        let c = (self.min + self.max) * 0.5;
        vec3(c.x, self.floor(), c.y)
    }
}

/// A way into, out of or within the place, with where its ends stand.
pub struct Connection {
    pub id: String,
    pub way: Way,
    pub name: Option<String>,
    pub one_way: bool,
    pub leads_to: Option<String>,
    /// For a one-way link, the end it starts from comes first.
    pub ends: Vec<End>,
    /// What does not add up, as a one-way link whose `leads_to` is neither
    /// end's room.
    pub warning: Option<String>,
}

pub struct End {
    pub at: Vec3,
    /// The smallest room or join around it.
    pub room: Option<String>,
}

impl Connection {
    /// A one-way link's travel: down, up or along, by the ends' heights.
    fn drop(&self) -> &'static str {
        match self.ends.as_slice() {
            [a, b] if b.at.y < a.at.y - 1. => "down",
            [a, b] if b.at.y > a.at.y + 1. => "up",
            _ => "across",
        }
    }
    /// What the view writes beside it: kind, where it leads, its name.
    pub fn label(&self) -> String {
        let named = |s: String| match &self.name {
            Some(n) => format!("{s} · {n}"),
            None => s,
        };
        let other = self.leads_to.as_deref();
        match (self.way, other) {
            (Way::Entry, Some(o)) => named(format!("Entry from {o}")),
            (Way::Entry, None) => named(format!("Entry {}", self.id)),
            (Way::Exit, Some(o)) => named(format!("Exit to {o}")),
            (Way::Exit, None) => named(format!("Exit {}", self.id)),
            (Way::Link, _) if self.one_way => match &self.ends[1].room {
                Some(to) => format!("{} {} to {to}", self.id, self.drop()),
                None => format!("{} {}", self.id, self.drop()),
            },
            (Way::Link, _) => {
                let room = |e: &End| e.room.clone().unwrap_or_else(|| "?".into());
                format!(
                    "{} between {} and {}",
                    self.id,
                    room(&self.ends[0]),
                    room(&self.ends[1])
                )
            }
        }
    }
    /// The kind as the inspector heads it.
    pub fn kind(&self) -> &'static str {
        match self.way {
            Way::Entry => "ENTRY",
            Way::Exit => "EXIT",
            Way::Link => "LINK",
        }
    }
    /// How travel runs, in words.
    pub fn direction(&self) -> String {
        match (self.way, self.one_way) {
            (_, false) => "Both ways".into(),
            (Way::Entry, true) => "One way, in only".into(),
            (Way::Exit, true) => "One way, out only".into(),
            (Way::Link, true) => format!("One way, {}", self.drop()),
        }
    }
}

pub struct Model {
    /// With the solid models' boxes after the block-out's.
    pub level: Level,
    pub relief: Option<egui::ColorImage>,
    /// Metres per cell of the plan, or `1.0` for a GLB.
    pub unit: f32,
    /// The plan as written along with its tweak file and statuses, if a plan.
    pub read: Option<gw_assets::blockout::Read>,
    /// Collision boxes of the level and solid models, for walking.
    pub solids: Vec<world_viewer::desktop::level::Solid>,
    pub rooms: Vec<Room>,
    /// Shared room/join boxes for note placement and lookup.
    pub room_boxes: Vec<RoomBox>,
    pub low: Vec3,
    pub high: Vec3,
    pub models: world_viewer::desktop::level::Models,
    /// The room or join each placed model stands in, by index in `rooms`.
    pub homes: Vec<Option<usize>>,
    /// Each rigid model kind's triangles about its origin, to pick by; empty
    /// for skinned ones, which are picked by their bounds.
    shapes: Vec<Vec<[Vec3; 3]>>,
    /// BVH over the level's drawn triangles for snap casts.
    pub mesh_bvh: MeshBvh,
    /// How many of the level's boxes are the block-out's, before the models'.
    blocks: usize,
    pub surfaces: world_viewer::desktop::level::Surfaces,
    /// The lights its models and `light:` marks give, its ambient and fog.
    pub lighting: world_viewer::desktop::level::Lighting,
    /// Plan-placed visual effects (flames, drips, shafts, presets, recipes).
    pub effects: world_viewer::desktop::level::PlacedEffects,
    /// The level with and without its ceilings, for the view to switch.
    pub ceilings: world_viewer::desktop::level::Ceilings,
    pub connections: Vec<Connection>,
}

/// Options for placing a mark along a 3D ray.
#[derive(Clone, Copy, Debug)]
pub struct SnapOptions {
    pub snap: Snap,
    pub cut: Option<f32>,
    pub ceilings: bool,
    pub kind_hi_y: f32,
    pub snap_grid: bool,
}
/// A room comes in when the eye is this close to its box, in metres.
const NEAR: f32 = 4.;
/// Models outside every room and join are drawn this close to the eye.
const OUTSIDE: f32 = 25.;

impl Model {
    /// Which rooms and joins have their models drawn: those `chosen`, those the
    /// eye is in or near, and the joins touching a room that is in, so its
    /// doorways are furnished.
    pub fn rooms_in(&self, eye: Vec3, chosen: &[usize]) -> Vec<bool> {
        let near = |r: &Room| {
            (eye.xz().cmpge(r.min - NEAR) & eye.xz().cmple(r.max + NEAR)).all()
                && eye.y >= r.lo.y - NEAR
                && eye.y <= r.hi.y + 2. * NEAR
        };
        let mut on: Vec<bool> = self
            .rooms
            .iter()
            .enumerate()
            .map(|(i, r)| chosen.contains(&i) || near(r))
            .collect();
        let touch = |a: &Room, b: &Room| (a.lo.cmple(b.hi + 0.5) & b.lo.cmple(a.hi + 0.5)).all();
        for j in 0..self.rooms.len() {
            if !self.rooms[j].room && !on[j] {
                on[j] = (0..self.rooms.len())
                    .any(|i| on[i] && self.rooms[i].room && touch(&self.rooms[i], &self.rooms[j]));
            }
        }
        on
    }
    /// Whether each placed model is drawn, by `rooms_in`; models outside every
    /// room and join by their distance from the eye.
    pub fn models_near(&self, eye: Vec3, chosen: &[usize], detail: f32) -> Vec<bool> {
        let on = self.rooms_in(eye, chosen);
        self.models
            .placed
            .iter()
            .zip(&self.homes)
            .enumerate()
            .map(|(i, (p, home))| {
                self.models.has_draw_range(i)
                    || match home {
                        Some(r) => on[*r],
                        None => Vec3::from(p.at.translation).distance(eye) < OUTSIDE * detail,
                    }
            })
            .chain(self.models.plant_positions().enumerate().map(|(i, p)| {
                self.models.has_draw_range(self.models.placed.len() + i)
                    || p.distance(eye) < OUTSIDE * detail
            }))
            .collect()
    }
    pub fn room(&self, id: &str) -> Option<&Room> {
        self.rooms.iter().find(|r| r.id == id)
    }
    pub fn connection(&self, id: &str) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == id)
    }
    /// The room a ray from `from` along `dir` meets first: the nearest box hit,
    /// then the smallest room around that point, rooms before connections.
    /// Boxes are cut off at `cut`, as the view draws them.
    pub fn pick(&self, from: Vec3, dir: Vec3, cut: Option<f32>) -> Option<&Room> {
        let t = self.first_hit(from, dir, cut)?;
        self.around(from + dir * t)
    }
    /// The placed model a ray meets first, among those `shown`, and how far
    /// along: rigid models by their triangles, skinned ones by their turned
    /// bounds. Models standing above `cut` are left out, as the view does.
    pub fn pick_model(
        &self,
        from: Vec3,
        dir: Vec3,
        cut: Option<f32>,
        shown: Option<&[bool]>,
    ) -> Option<(usize, f32)> {
        self.models
            .placed
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                shown.is_none_or(|s| s.get(*i).copied().unwrap_or(false))
                    && cut.is_none_or(|c| p.at.translation.y < c)
            })
            .filter_map(|(i, p)| {
                let near = hit(from, dir, p.lo, p.hi)?;
                let triangles = &self.shapes[p.kind];
                if triangles.is_empty() {
                    // Only skins use a box as their pick target. An empty rigid
                    // owner is picked through the triangles of its children.
                    return matches!(self.models.kinds[p.kind].model,
                        world_viewer::desktop::level::Shape::Skinned { .. }).then_some((i, near));
                }
                let inside = p.at.inverse();
                let (o, d) = (inside.transform_point3(from), inside.transform_vector3(dir));
                triangles
                    .iter()
                    .filter_map(|t| crossing(o, d, t))
                    .min_by(f32::total_cmp)
                    .map(|t| (i, t))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            // A part that moves by itself belongs to the model of its mark, which comes first.
            .map(|(i, t)| {
                let marker = self.models.placed[i].marker;
                (self.models.placed.iter().position(|p| p.marker == marker).unwrap_or(i), t)
            })
    }
    /// Whether a ray hits placed model `index`'s turned bounds.
    pub fn hits_placed(&self, index: usize, from: Vec3, dir: Vec3) -> bool {
        let Some(p) = self.models.placed.get(index) else {
            return false;
        };
        hit(
            from,
            dir,
            p.lo - Vec3::splat(0.05),
            p.hi + Vec3::splat(0.05),
        )
        .is_some()
    }
    /// The smallest room or join around `at`, rooms first.
    pub fn room_at(&self, at: Vec3) -> Option<&Room> {
        around(&self.rooms, at)
    }
    /// Place a mark along a 3D cursor ray according to its `snap` rule.
    /// Returns the world position and, for walls, the world yaw in radians.
    pub fn snap_cast(
        &self,
        from: Vec3,
        dir: Vec3,
        opts: SnapOptions,
    ) -> Option<(Vec3, Option<f32>)> {
        match opts.snap {
            Snap::Floor => {
                let hit =
                    self.mesh_bvh
                        .cast(from, dir, opts.cut, opts.ceilings, f32::INFINITY, |n| {
                            n.y > 0.6
                        })?;
                if !opts.snap_grid {
                    return Some((hit.point, None));
                }
                let x = snap_quarter(hit.point.x, self.unit);
                let z = snap_quarter(hit.point.z, self.unit);
                let y = self
                    .mesh_bvh
                    .cast(
                        vec3(x, hit.point.y + self.unit, z),
                        Vec3::NEG_Y,
                        opts.cut,
                        opts.ceilings,
                        self.unit * 2.5,
                        |n| n.y > 0.6,
                    )
                    .map_or(hit.point.y, |h| h.point.y);
                Some((vec3(x, y, z), None))
            }
            Snap::Wall => {
                let hit =
                    self.mesh_bvh
                        .cast(from, dir, opts.cut, opts.ceilings, f32::INFINITY, |n| {
                            n.y.abs() < 0.7
                        })?;
                let yaw = wall_yaw(hit.normal);
                if !opts.snap_grid {
                    return Some((hit.point, yaw));
                }
                let y = snap_quarter(hit.point.y, self.unit);
                if (y - hit.point.y).abs() > 1e-4
                    && let Some(y_rad) = yaw
                    && let Some((p, new_yaw)) = self.snap_wall_at_height(
                        vec3(hit.point.x, y, hit.point.z),
                        y_rad,
                        opts.cut,
                        opts.ceilings,
                    )
                {
                    return Some((p, Some(new_yaw)));
                }
                Some((vec3(hit.point.x, y, hit.point.z), yaw))
            }
            Snap::Ceiling => {
                let hit =
                    self.mesh_bvh
                        .cast(from, dir, opts.cut, opts.ceilings, f32::INFINITY, |n| {
                            n.y < -0.6
                        })?;
                if !opts.snap_grid {
                    return Some((
                        vec3(hit.point.x, hit.point.y - opts.kind_hi_y, hit.point.z),
                        None,
                    ));
                }
                let x = snap_quarter(hit.point.x, self.unit);
                let z = snap_quarter(hit.point.z, self.unit);
                let ceil_y = self
                    .mesh_bvh
                    .cast(
                        vec3(x, hit.point.y - self.unit, z),
                        Vec3::Y,
                        opts.cut,
                        opts.ceilings,
                        self.unit * 2.5,
                        |n| n.y < -0.6,
                    )
                    .map_or(hit.point.y, |h| h.point.y);
                Some((vec3(x, ceil_y - opts.kind_hi_y, z), None))
            }
        }
    }
    /// Cast horizontally from the room side at `at.y` along the old facing
    /// toward the wall to keep a wall mark on a leaning wall when raised or
    /// lowered.
    pub fn snap_wall_at_height(
        &self,
        at: Vec3,
        old_yaw: f32,
        cut: Option<f32>,
        ceilings: bool,
    ) -> Option<(Vec3, f32)> {
        let facing = vec3(old_yaw.sin(), 0., old_yaw.cos()).normalize_or(Vec3::Z);
        let standoff =
            match self
                .mesh_bvh
                .cast(at + facing * 0.05, facing, cut, ceilings, 1.0, |n| {
                    n.y.abs() < 0.7
                }) {
                Some(opp) => (0.05 + opp.t * 0.5).clamp(0.05, 0.75),
                None => 0.75,
            };
        let hit = self.mesh_bvh.cast(
            at + facing * standoff,
            -facing,
            cut,
            ceilings,
            standoff + 1.5,
            |n| n.y.abs() < 0.7,
        )?;
        Some((hit.point, wall_yaw(hit.normal).unwrap_or(old_yaw)))
    }
    /// Find the floor height under `(x, z)` near `near_y` for plan-view dragging.
    pub fn snap_floor_down(&self, x: f32, z: f32, near_y: f32) -> Option<f32> {
        if let Some(hit) = self.mesh_bvh.cast(
            vec3(x, near_y + 2.0, z),
            Vec3::NEG_Y,
            None,
            true,
            f32::INFINITY,
            |n| n.y > 0.6,
        ) {
            return Some(hit.point.y);
        }
        self.mesh_bvh
            .cast(
                vec3(x, self.high.y + 1.0, z),
                Vec3::NEG_Y,
                None,
                true,
                f32::INFINITY,
                |n| n.y > 0.6,
            )
            .map(|h| h.point.y)
    }
    /// Distance along a ray to the first of the block-out's own boxes, without
    /// the models', cut off at `cut`.
    pub fn level_hit(&self, from: Vec3, dir: Vec3, cut: Option<f32>) -> Option<f32> {
        let hit = boxes_hit(&self.level.solids[..self.blocks], from, dir, cut);
        self.mesh_bvh
            .terrain_hit(from, dir, cut, hit.unwrap_or(f32::INFINITY))
            .or(hit)
    }
    /// Distance along a ray to the first box, cut off at `cut`.
    pub fn first_hit(&self, from: Vec3, dir: Vec3, cut: Option<f32>) -> Option<f32> {
        let hit = boxes_hit(&self.level.solids, from, dir, cut);
        self.mesh_bvh
            .terrain_hit(from, dir, cut, hit.unwrap_or(f32::INFINITY))
            .or(hit)
    }
    fn around(&self, p: Vec3) -> Option<&Room> {
        let inside = |r: &&Room| (p.cmpge(r.lo - 0.02) & p.cmple(r.hi + 0.02)).all();
        let volume = |r: &Room| (r.hi - r.lo).element_product();
        self.rooms
            .iter()
            .filter(inside)
            .min_by(|a, b| b.room.cmp(&a.room).then(volume(a).total_cmp(&volume(b))))
    }
    /// Groups of rooms by floor height, split where the floors jump by 4 m or
    /// more, lowest first, as (lowest, highest) floor.
    pub fn bands(&self) -> Vec<(f32, f32)> {
        let mut floors: Vec<f32> = self
            .rooms
            .iter()
            .filter(|r| r.room)
            .map(Room::floor)
            .collect();
        floors.sort_by(f32::total_cmp);
        let mut bands: Vec<(f32, f32)> = vec![];
        for f in floors {
            match bands.last_mut() {
                Some(b) if f - b.1 < 4. => b.1 = f,
                _ => bands.push((f, f)),
            }
        }
        bands
    }
}

/// Distance along `dir` at which a ray from `from` enters a box.
fn boxes_hit(solids: &[Collider], from: Vec3, dir: Vec3, cut: Option<f32>) -> Option<f32> {
    let ceiling = cut.unwrap_or(f32::MAX);
    solids
        .iter()
        .filter(|s| s.min[1] < ceiling)
        .filter_map(|s| {
            let mut top = Vec3::from(s.max);
            top.y = top.y.min(ceiling);
            hit(from, dir, Vec3::from(s.min), top)
        })
        .min_by(f32::total_cmp)
}

/// Where a ray crosses a triangle, either face, as a distance along it.
fn crossing(from: Vec3, dir: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (*b - *a, *c - *a);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let s = from - *a;
    let u = s.dot(p) / det;
    let q = s.cross(e1);
    let v = dir.dot(q) / det;
    let t = e2.dot(q) / det;
    (u >= 0. && v >= 0. && u + v <= 1. && t >= 0.).then_some(t)
}

fn hit(from: Vec3, dir: Vec3, lo: Vec3, hi: Vec3) -> Option<f32> {
    let inv = dir.recip();
    let (a, b) = ((lo - from) * inv, (hi - from) * inv);
    let near = a.min(b).max_element();
    let far = a.max(b).min_element();
    (far >= near.max(0.)).then_some(near.max(0.))
}

/// Snap a metre coordinate to the nearest quarter cell.
pub fn snap_quarter(v: f32, unit: f32) -> f32 {
    let q = unit * 0.25;
    (v / q).round() * q
}

/// World yaw in radians so local +Z faces out along the face's horizontal normal.
pub fn wall_yaw(normal: Vec3) -> Option<f32> {
    let h = normal.xz();
    (h.length_squared() > 1e-8).then(|| h.x.atan2(h.y))
}

#[cfg(test)]
pub fn load(path: &Path) -> Result<Model> {
    load_with_progress(path, None)
}

/// Read a place file with its models, and find its rooms.
pub fn load_with_progress(
    path: &Path,
    progress: Option<&world_viewer::waiting::Progress>,
) -> Result<Model> {
    let place = world_viewer::desktop::level::read_with_progress(path, true, progress)?;
    if let Some(p) = progress {
        p.step("Mapping rooms");
    }
    let ceilings = world_viewer::desktop::level::Ceilings::new(&place);
    let (level, plan, models, surfaces, lighting, effects, palette, read) = (
        place.level,
        place.plan,
        place.models,
        place.surfaces,
        place.lighting,
        place.effects,
        place.palette,
        place.read,
    );
    let unit = plan.as_ref().map_or(1., |p| p.unit);
    let mesh_bvh = MeshBvh::build(&level, &palette);
    let (low, high) = world_viewer::desktop::level::bounds(&level)?;
    // Rooms are measured on the block-out alone; models' boxes come last.
    let blocks = level.solids.len() - models.solids().count();
    let block = &level.solids[..blocks];
    let shapes = models
        .kinds
        .iter()
        .map(|k| match &k.model {
            world_viewer::desktop::level::Shape::Rigid(p) => p
                .mesh
                .as_chunks::<3>()
                .0
                .iter()
                .map(|t| t.map(|v| vec3(v[0], v[1], v[2])))
                .collect(),
            _ => vec![],
        })
        .collect();
    let columns = Columns::new(block);
    let mut rooms = vec![];
    if let Some(plan) = &plan {
        for step in &plan.steps {
            let Step::Place { part, at, turn, .. } = step else {
                continue;
            };
            let Ok(own) = plan.alone(step).build() else {
                continue;
            };
            if own.solids.is_empty() {
                continue;
            }
            let mut outline = vec![];
            outlines(
                plan,
                part,
                Pose {
                    at: *at,
                    turn: *turn % 4,
                },
                0,
                &mut outline,
            );
            rooms.push(room(part, &own, block, &columns, outline));
        }
    }
    // Each model belongs to the smallest part around its foot.
    let mut homes = vec![];
    for placed in &models.placed {
        let foot = Vec3::from(placed.at.translation);
        let around = rooms
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                (foot.xz().cmpge(r.min) & foot.xz().cmple(r.max)).all()
                    && foot.y >= r.lo.y - 0.6
                    && foot.y <= r.hi.y
            })
            .min_by(|(_, a), (_, b)| {
                a.size()
                    .element_product()
                    .total_cmp(&b.size().element_product())
            })
            .map(|(i, _)| i);
        if let Some(i) = around {
            rooms[i].models.push(models.kinds[placed.kind].id.clone());
        }
        homes.push(around);
    }
    let connections = plan
        .as_ref()
        .map(|plan| connections(plan, &level, &rooms))
        .unwrap_or_default();
    let room_boxes = plan
        .as_ref()
        .map(gw_assets::blockout::rooms)
        .unwrap_or_default();
    let solids = world_viewer::desktop::level::solids(&level);
    let relief = level.terrain.as_ref().map(|t| {
        if let Some(p) = progress {
            p.step("Shading the terrain map");
        }
        relief_map(t)
    });
    Ok(Model {
        level,
        relief,
        unit,
        read,
        solids,
        rooms,
        room_boxes,
        low,
        high,
        models,
        homes,
        shapes,
        mesh_bvh,
        blocks,
        surfaces,
        lighting,
        effects,
        ceilings,
        connections,
    })
}

/// North-west hillshade, computed once on the loader thread. Bound each
/// dimension for very long, thin grids.
fn relief_map(t: &gw_assets::blockout::TerrainData) -> egui::ColorImage {
    let g = &t.ground;
    let [w, d] = [g.width.min(2048), g.depth.min(2048)];
    let mut pixels = Vec::with_capacity(w * d);
    for row in 0..d {
        let z = row * g.depth / d;
        for col in 0..w {
            let x = col * g.width / w;
            let i = z * g.width + x;
            let y = |a: usize, b: usize| t.bed(b * g.width + a) as f32 * 0.001;
            let dx = y((x + 1).min(g.width - 1), z) - y(x.saturating_sub(1), z);
            let dz = y(x, (z + 1).min(g.depth - 1)) - y(x, z.saturating_sub(1));
            let light = vec3(-dx, 2., -dz).normalize().dot(vec3(-0.5, 0.707, -0.5));
            let shade = 0.65 + light * 0.46;
            if t.hole(i) {
                pixels.push(egui::Color32::TRANSPARENT);
                continue;
            }
            let base = if let Some(level) = t.water_level(i) {
                vec3(55., 133., 165.) / (1. + ((level - t.bed(i) as i64) as f32 * 0.0005).min(1.))
            } else if !g.walkable(i) {
                vec3(150., 129., 114.)
            } else {
                vec3(91., 118., 81.).lerp(vec3(186., 175., 148.), (y(x, z) / 250.).clamp(0., 1.))
            };
            let [r, g, b] = (base * shade).to_array().map(|c| c as u8);
            pixels.push(egui::Color32::from_rgb(r, g, b));
        }
    }
    egui::ColorImage {
        size: [w, d],
        pixels,
    }
}

/// The smallest room or join around a point, rooms first.
fn around(rooms: &[Room], at: Vec3) -> Option<&Room> {
    rooms
        .iter()
        .filter(|r| {
            (at.xz().cmpge(r.min - 0.5) & at.xz().cmple(r.max + 0.5)).all()
                && at.y >= r.lo.y - 0.6
                && at.y <= r.hi.y
        })
        .min_by(|a, b| {
            (!a.room, a.size().element_product())
                .partial_cmp(&(!b.room, b.size().element_product()))
                .unwrap()
        })
}

fn connections(plan: &Plan, level: &Level, rooms: &[Room]) -> Vec<Connection> {
    plan.connections
        .iter()
        .filter_map(|(id, c)| {
            let mut way = None;
            let mut local = false;
            let mut ends: Vec<End> = level
                .markers
                .iter()
                .filter_map(|m| {
                    let (w, of) = m.way()?;
                    (of == id).then(|| {
                        // Validation allows mixed marks only for an exit/entry pair.
                        local |= way.is_some_and(|previous| previous != w);
                        way = Some(w);
                        let at = Vec3::from(m.position);
                        End {
                            at,
                            room: around(rooms, at).map(|r| r.id.clone()),
                        }
                    })
                })
                .collect();
            let mut way = way?;
            if local {
                // The last mark determines whether the exit came second.
                if way == Way::Exit {
                    ends.swap(0, 1);
                }
                way = Way::Link;
            }
            let mut warning = None;
            if way == Way::Link
                && c.one_way
                && let Some(to) = &c.leads_to
            {
                let lands = |e: &End| e.room.as_deref() == Some(to.as_str());
                match ends.as_slice() {
                    [a, b] if lands(a) && !lands(b) => ends.swap(0, 1),
                    [a, b] if lands(b) && !lands(a) => {}
                    _ => {
                        warning = Some(format!(
                            "leads_to {to} is not the room of exactly one end, so its direction is unknown"
                        ))
                    }
                }
            }
            Some(Connection {
                id: id.clone(),
                way,
                name: c.name.clone(),
                one_way: local || c.one_way,
                leads_to: c.leads_to.clone(),
                ends,
                warning,
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Pose {
    at: [i32; 3],
    turn: u8,
}

impl Pose {
    fn child(self, at: [i32; 3], turn: u8) -> Self {
        let [x, y, z] = at;
        let local = match self.turn % 4 {
            0 => [x, y, z],
            1 => [z, y, -x],
            2 => [-x, y, -z],
            _ => [-z, y, x],
        };
        Self {
            at: [
                self.at[0] + local[0],
                self.at[1] + local[1],
                self.at[2] + local[2],
            ],
            turn: (self.turn + turn) % 4,
        }
    }
    fn world(self, [x, z]: [f64; 2], unit: f32) -> Vec2 {
        let [rx, rz] = match self.turn % 4 {
            0 => [x, z],
            1 => [z, -x],
            2 => [-x, -z],
            _ => [-z, x],
        };
        vec2(
            ((rx + self.at[0] as f64) * unit as f64) as f32,
            ((rz + self.at[2] as f64) * unit as f64) as f32,
        )
    }
}

/// Collect `cut_outline` and `cut_sections` (lowest section) polygons of `part`
/// in world metres, following nested `place` steps.
fn outlines(plan: &Plan, part: &str, pose: Pose, depth: usize, out: &mut Vec<Vec<Vec2>>) {
    if depth >= 32 {
        return;
    }
    let Some(steps) = plan.parts.get(part) else {
        return;
    };
    for step in steps {
        match step {
            Step::CutOutline { outline, .. } => {
                out.push(outline.iter().map(|&p| pose.world(p, plan.unit)).collect());
            }
            Step::CutSections {
                sections, outline, ..
            } => {
                if let Ok(pts) =
                    gw_assets::blockout::lowest_section_outline(sections, outline.as_deref())
                {
                    out.push(pts.iter().map(|&p| pose.world(p, plan.unit)).collect());
                }
            }
            Step::Place { part, at, turn, .. } => {
                outlines(plan, part, pose.child(*at, *turn), depth + 1, out);
            }
            _ => {}
        }
    }
}

fn room(
    id: &str,
    own: &Level,
    all: &[Collider],
    columns: &Columns,
    outline: Vec<Vec<Vec2>>,
) -> Room {
    let lo = own
        .solids
        .iter()
        .fold(Vec3::MAX, |a, s| a.min(s.min.into()));
    let hi = own
        .solids
        .iter()
        .fold(Vec3::MIN, |a, s| a.max(s.max.into()));
    // Wall tops are no floor: a surface near the part's top counts only when
    // the part has nothing lower, as a corridor's floor slab.
    let top = hi.y - 0.75;
    let lower = own.solids.iter().any(|s| s.max[1] < top);
    let floor_like = |t: f32| (!lower || t < top) && t >= lo.y - STEP;
    // The inside: samples of the part's own boxes with somewhere to stand, or
    // nothing at all, trimmed at edges that are mostly wall.
    let own_columns = Columns::new(&own.solids);
    let cells = ((hi.xz() - lo.xz()) / SAMPLE)
        .ceil()
        .as_ivec2()
        .max(IVec2::ONE);
    let at = |i: i32, j: i32| lo.xz() + (vec2(i as f32, j as f32) + 0.5) * SAMPLE;
    let in_outline: Vec<bool> = if outline.is_empty() {
        vec![]
    } else {
        (0..cells.x)
            .flat_map(|i| (0..cells.y).map(move |j| (i, j)))
            .map(|(i, j)| {
                let p = at(i, j);
                outline.iter().any(|poly| point_in_polygon(p, poly))
            })
            .collect()
    };
    let outlined = |i: i32, j: i32| in_outline.is_empty() || in_outline[(i * cells.y + j) as usize];
    let inside: Vec<bool> = (0..cells.x)
        .flat_map(|i| (0..cells.y).map(move |j| (i, j)))
        .map(|(i, j)| {
            if !outlined(i, j) {
                return false;
            }
            let stack = stack(&own.solids, &own_columns, at(i, j));
            stack.is_empty() || surfaces(&stack).any(floor_like)
        })
        .collect();
    let cell = |i: i32, j: i32| inside[(i * cells.y + j) as usize];
    let full = |n: i32, in_poly: &dyn Fn(i32) -> bool, of: &dyn Fn(i32) -> bool| {
        let total = (0..n).filter(|&k| in_poly(k)).count();
        total > 0 && (0..n).filter(|&k| of(k)).count() * 2 >= total
    };
    let column = |i: i32| full(cells.y, &|j| outlined(i, j), &|j| cell(i, j));
    let row = |j: i32| full(cells.x, &|i| outlined(i, j), &|i| cell(i, j));
    let first = |n: i32, f: &dyn Fn(i32) -> bool| (0..n).find(|&k| f(k));
    let last = |n: i32, f: &dyn Fn(i32) -> bool| (0..n).rev().find(|&k| f(k));
    let (i0, i1, j0, j1) = match (
        first(cells.x, &column),
        last(cells.x, &column),
        first(cells.y, &row),
        last(cells.y, &row),
    ) {
        (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
        _ => (0, cells.x - 1, 0, cells.y - 1),
    };
    let min = lo.xz() + vec2(i0 as f32, j0 as f32) * SAMPLE;
    let max = lo.xz() + vec2((i1 + 1) as f32, (j1 + 1) as f32) * SAMPLE;
    // Heights inside, from the whole level: a corridor cuts a doorway, a shaft
    // opens the floor.
    let mut areas: HashMap<i32, f32> = HashMap::new();
    let mut unroofed: HashMap<i32, f32> = HashMap::new();
    let mut open = 0.;
    let area = SAMPLE * SAMPLE;
    for i in i0..=i1 {
        for j in j0..=j1 {
            if !cell(i, j) {
                continue;
            }
            let stack = stack(all, columns, at(i, j));
            let mut any = false;
            for t in surfaces(&stack).filter(|&t| floor_like(t) && t <= hi.y) {
                let roofed = stack.iter().any(|o| o.0 > t + 0.01);
                let to = if roofed { &mut areas } else { &mut unroofed };
                *to.entry((t * 100.).round() as i32).or_default() += area;
                any = true;
            }
            if !any {
                open += area;
            }
        }
    }
    // In a room with a roof, a top with nothing over it is the outside of a
    // shell leaning over it, as a dome's. A room open to the sky keeps them.
    if areas.is_empty() {
        areas = unroofed;
    }
    // Group standing heights into 0.25 m bands, so a lumpy floor reads as one
    // floor instead of many small ones.
    let mut sorted: Vec<(i32, f32)> = areas.into_iter().collect();
    sorted.sort_by_key(|&(h, _)| h);
    let mut bands: Vec<(i32, f64, f64)> = vec![];
    for (h, a) in sorted {
        match bands.last_mut() {
            Some(b) if h - b.0 < 25 => {
                b.0 = h;
                b.1 += h as f64 * a as f64;
                b.2 += a as f64;
            }
            _ => bands.push((h, h as f64 * a as f64, a as f64)),
        }
    }
    // Under a square metre is a post or a rail top, not somewhere to stand.
    let mut heights: Vec<(f32, f32)> = bands
        .into_iter()
        .filter(|&(_, _, a)| a >= 1.)
        .map(|(_, sum, a)| ((sum / a).round() as i32 as f32 / 100., a as f32))
        .collect();
    heights.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.total_cmp(&b.0)));
    let floor = heights.first().map_or(lo.y, |h| h.0);
    let ceiling = ceiling(own, floor, min, max);
    let marker = own
        .markers
        .iter()
        .find(|m| m.kind == "room")
        .map(|m| Vec3::from(m.position));
    Room {
        id: id.to_owned(),
        room: marker.is_some(),
        lo,
        hi,
        min,
        max,
        marker,
        heights,
        open,
        ceiling,
        models: vec![],
        outline,
    }
}

/// The lowest height at which the part's own boxes cover at least half the
/// footprint, a metre or more above the floor.
fn ceiling(own: &Level, floor: f32, min: Vec2, max: Vec2) -> Option<f32> {
    let whole = (max - min).element_product();
    let mut cover: Vec<(i32, f32)> = vec![];
    for s in own.solids.iter().filter(|s| s.min[1] > floor + 1.) {
        let lo = vec2(s.min[0], s.min[2]).max(min);
        let hi = vec2(s.max[0], s.max[2]).min(max);
        let area = (hi - lo).max(Vec2::ZERO).element_product();
        let at = (s.min[1] * 100.).round() as i32;
        match cover.iter_mut().find(|c| c.0 == at) {
            Some(c) => c.1 += area,
            None => cover.push((at, area)),
        }
    }
    cover
        .into_iter()
        .filter(|c| whole > 0. && c.1 >= whole * 0.5)
        .map(|c| c.0)
        .min()
        .map(|at| at as f32 / 100.)
}

/// Whether `p` lies inside the closed polygon `poly`, by ray crossings.
pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// The boxes over a point of the ground, as their bottoms and tops.
fn stack(solids: &[Collider], columns: &Columns, p: Vec2) -> Vec<(f32, f32)> {
    columns
        .near(p)
        .map(|k| &solids[k])
        // Half open, so a point on the line between two boxes is in one.
        .filter(|s| p.x >= s.min[0] && p.x < s.max[0] && p.y >= s.min[2] && p.y < s.max[2])
        .map(|s| (s.min[1], s.max[1]))
        .collect()
}

/// Tops in a stack with room for a player above them.
fn surfaces(stack: &[(f32, f32)]) -> impl Iterator<Item = f32> + '_ {
    stack.iter().map(|b| b.1).filter(|&t| {
        !stack
            .iter()
            .any(|o| o.0 < t + HEADROOM - 0.01 && o.1 > t + 0.01)
    })
}

/// Boxes by 2 m column of x and z.
struct Columns(HashMap<(i32, i32), Vec<usize>>);

impl Columns {
    const SIZE: f32 = 2.;
    fn new(solids: &[Collider]) -> Self {
        let mut map: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
        let cell = |v: f32| (v / Self::SIZE).floor() as i32;
        for (i, s) in solids.iter().enumerate() {
            for x in cell(s.min[0])..=cell(s.max[0]) {
                for z in cell(s.min[2])..=cell(s.max[2]) {
                    map.entry((x, z)).or_default().push(i);
                }
            }
        }
        Self(map)
    }
    fn near(&self, p: Vec2) -> impl Iterator<Item = usize> + '_ {
        let key = (
            (p.x / Self::SIZE).floor() as i32,
            (p.y / Self::SIZE).floor() as i32,
        );
        self.0.get(&key).into_iter().flatten().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two rooms on two floors and a corridor, as a generator writes them.
    const PLAN: &str = r#"{
      "version": 1, "unit": 0.5,
      "palette": {"room": [0.4, 0.4, 0.4], "pool": [0.1, 0.3, 0.6], "hall": [0.2, 0.2, 0.3]},
      "parts": {
        "A01": [
          {"op":"add","min":[0,-1,0],"max":[20,0,24],"paint":"room"},
          {"op":"add","min":[-1,-1,-1],"max":[21,8,0],"paint":"room"},
          {"op":"add","min":[-1,-1,24],"max":[21,8,25],"paint":"room"},
          {"op":"add","min":[-1,-1,0],"max":[0,8,24],"paint":"room"},
          {"op":"add","min":[20,-1,0],"max":[21,8,24],"paint":"room"},
          {"op":"cut","min":[4,-1,4],"max":[8,0,8]},
          {"op":"add","min":[4,-2,4],"max":[8,-1,8],"paint":"pool"},
          {"op":"mark","kind":"room","at":[10,0,12]}
        ],
        "B01": [
          {"op":"add","min":[0,-1,0],"max":[16,0,16],"paint":"hall"},
          {"op":"add","min":[-1,-1,-1],"max":[17,6,0],"paint":"hall"},
          {"op":"add","min":[-1,6,-1],"max":[17,7,17],"paint":"hall"},
          {"op":"mark","kind":"room","at":[8,0,8]}
        ],
        "J01": [
          {"op":"cut","min":[20,0,10],"max":[21,5,14]},
          {"op":"add","min":[20,-1,10],"max":[24,0,14],"paint":"room"}
        ]
      },
      "steps": [
        {"op":"place","part":"A01","at":[0,0,0]},
        {"op":"place","part":"B01","at":[0,-50,0]},
        {"op":"place","part":"J01","at":[0,0,0]}
      ]
    }"#;

    fn model() -> Model {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.plan.json");
        std::fs::write(&path, PLAN).unwrap();
        load(&path).unwrap()
    }

    #[test]
    fn rooms_have_ids_footprints_and_heights() {
        let m = model();
        let ids: Vec<_> = m.rooms.iter().map(|r| (r.id.as_str(), r.room)).collect();
        assert_eq!(ids, [("A01", true), ("B01", true), ("J01", false)]);
        let a = m.room("A01").unwrap();
        assert_eq!(
            (a.min, a.max),
            (vec2(0., 0.), vec2(10., 12.)),
            "the floor, without walls"
        );
        assert_eq!(a.floor(), 0.);
        assert_eq!(
            a.heights,
            [(0., 116.), (-0.5, 4.)],
            "the floor and the sunken pool"
        );
        assert_eq!(a.hi.y, 4.);
        assert_eq!(a.ceiling, None);
        let b = m.room("B01").unwrap();
        assert_eq!(
            (b.floor(), b.ceiling),
            (-25., Some(-22.)),
            "a slab over the hall"
        );
        assert_eq!(m.bands(), [(-25., -25.), (0., 0.)]);
    }

    #[test]
    fn a_click_picks_the_room_it_lands_in() {
        let m = model();
        let down = Vec3::NEG_Y;
        assert_eq!(m.pick(vec3(5., 30., 6.), down, None).unwrap().id, "A01");
        assert_eq!(m.pick(vec3(11., 30., 6.), down, None).unwrap().id, "J01");
        // Outside every part, and from below the upper floor.
        assert_eq!(
            m.pick(vec3(6., 30., -2.), down, None)
                .map(|r| r.id.as_str()),
            None
        );
        assert_eq!(m.pick(vec3(2., -20., 2.), down, None).unwrap().id, "B01");
        // With the upper floor cut away, the click goes through to the lower.
        assert_eq!(
            m.pick(vec3(2., 30., 2.), down, Some(-10.)).unwrap().id,
            "B01"
        );
    }

    #[test]
    fn connections_know_their_rooms_and_direction() {
        // A shaft from A01 down to B01, written from B01's end first, and an
        // entry into A01.
        // The marks stand inside the room parts, as a generator writes them.
        let mut plan: serde_json::Value = serde_json::from_str(PLAN).unwrap();
        let mark = |kind: &str, at: [i32; 3]| serde_json::json!({"op":"mark","kind":kind,"at":at});
        let b01 = plan["parts"]["B01"].as_array_mut().unwrap();
        b01.push(mark("link:V1", [4, 0, 4]));
        let a01 = plan["parts"]["A01"].as_array_mut().unwrap();
        a01.push(mark("link:V1", [4, 0, 20]));
        a01.push(mark("entry:moor", [10, 0, 2]));
        plan["connections"] = serde_json::json!({
            "V1": {"name": "Flooded shaft", "one_way": true, "leads_to": "B01"},
            "moor": {"leads_to": "High Moor", "one_way": true}
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.plan.json");
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();
        // Rooms are still measured part by part.
        assert_eq!(m.rooms.len(), 3);
        let v1 = m.connection("V1").unwrap();
        let rooms: Vec<_> = v1.ends.iter().map(|e| e.room.as_deref()).collect();
        assert_eq!(rooms, [Some("A01"), Some("B01")], "from first");
        assert_eq!(v1.label(), "V1 down to B01");
        assert_eq!(v1.direction(), "One way, down");
        assert!(v1.warning.is_none());
        let moor = m.connection("moor").unwrap();
        assert_eq!(moor.label(), "Entry from High Moor");
        assert_eq!(moor.direction(), "One way, in only");
        // A one-way link landing in neither end's room is flagged.
        plan["connections"]["V1"]["leads_to"] = "J01".into();
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();
        assert!(m.connection("V1").unwrap().warning.is_some());
    }

    #[test]
    fn rooms_come_in_when_chosen_or_near_with_the_joins_beside_them() {
        let m = model();
        let ids: Vec<_> = m.rooms.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["A01", "B01", "J01"]);
        // From high above, nothing.
        assert_eq!(m.rooms_in(vec3(5., 80., 6.), &[]), [false, false, false]);
        // A01 chosen brings the corridor at its door.
        assert_eq!(m.rooms_in(vec3(5., 80., 6.), &[0]), [true, false, true]);
        // Standing in B01, below, only B01.
        assert_eq!(m.rooms_in(vec3(4., -24., 4.), &[]), [false, true, false]);
        // Just outside A01's wall is near enough.
        assert_eq!(m.rooms_in(vec3(-3., 1.7, 6.), &[]), [true, false, true]);
    }

    #[test]
    fn a_click_picks_the_model_in_front_of_the_floor() {
        // The archive is a furnished room 6 m by 10 m with a roof at 3.7 m,
        // placed with its middle at x 5, z 6 in A01.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("archive.glb"),
            include_bytes!("../../world-viewer/src/bin/room/archive.glb"),
        )
        .unwrap();
        let mut plan: serde_json::Value = serde_json::from_str(PLAN).unwrap();
        plan["models"] = serde_json::json!({"archive": {"path": "archive.glb", "solid": false}});
        plan["parts"]["A01"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"op":"mark","kind":"model:archive","at":[10,0,12]}));
        let path = dir.path().join("p.plan.json");
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();
        assert_eq!(m.homes, [Some(0)], "it stands in A01");
        let (down, over) = (Vec3::NEG_Y, vec3(5., 10., 6.));
        // Straight down, its roof comes before the floor.
        let (got, t) = m.pick_model(over, down, None, None).unwrap();
        assert_eq!(got, 0);
        assert!((t - 6.3).abs() < 0.2, "{t}");
        assert_eq!(m.level_hit(over, down, None), Some(10.));
        // Beside it, the floor alone; hidden or cut away, nothing.
        assert!(
            m.pick_model(vec3(9.5, 10., 11.5), down, None, None)
                .is_none()
        );
        assert!(m.pick_model(over, down, None, Some(&[false])).is_none());
        assert!(m.pick_model(over, down, Some(-0.5), None).is_none());
    }

    #[test]
    fn rooms_carry_their_turned_cut_outlines() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("outline.plan.json");
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "parts": {
                "R01": [
                    {"op": "add", "min": [0, 0, 0], "max": [10, 6, 8], "paint": "stone"},
                    {"op": "cut_outline", "outline": [[1.0, 1.0], [9.0, 1.0], [9.0, 5.5], [1.0, 7.0]], "y": [1, 5]},
                    {"op": "place", "part": "Alcove", "at": [2, 0, 4], "turn": 1},
                    {"op": "mark", "kind": "room", "at": [5, 1, 4]}
                ],
                "Alcove": [
                    {"op": "cut_outline", "outline": [[0.0, 0.0], [2.0, 0.0], [2.0, 1.0], [0.0, 1.0]], "y": [1, 4]}
                ],
                "R02": [
                    {"op": "add", "min": [0, 0, 0], "max": [6, 6, 6], "paint": "stone"},
                    {"op": "cut", "min": [1, 1, 1], "max": [5, 5, 5]},
                    {"op": "mark", "kind": "room", "at": [3, 1, 3]}
                ]
            },
            "steps": [
                {"op": "place", "part": "R01", "at": [20, 0, 10], "turn": 1},
                {"op": "place", "part": "R02", "at": [0, 0, 0]}
            ]
        });
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();
        let r1 = m.room("R01").unwrap();
        assert_eq!(r1.outline.len(), 2);
        // Turn 1 maps local (x, z) to (z, -x), then adds at [20, 10], then * 0.5.
        let expected_main = vec![
            vec2(10.5, 4.5),
            vec2(10.5, 0.5),
            vec2(12.75, 0.5),
            vec2(13.5, 4.5),
        ];
        assert_eq!(r1.outline[0], expected_main);
        // Nested place: child at [2, 0, 4] turn 1 inside parent at [20, 0, 10] turn 1
        // gives world pose at [24, 0, 8], turn 2 (which maps (x, z) to (-x, -z)).
        let expected_alcove = vec![
            vec2(12.0, 4.0),
            vec2(11.0, 4.0),
            vec2(11.0, 3.5),
            vec2(12.0, 3.5),
        ];
        assert_eq!(r1.outline[1], expected_alcove);
        assert!(m.room("R02").unwrap().outline.is_empty());
    }

    #[test]
    fn outline_shell_room_measures_only_inside_its_outline() {
        let circle = |r: f64, sides: usize| -> Vec<[f64; 2]> {
            (0..sides)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / sides as f64;
                    [r * a.cos(), r * a.sin()]
                })
                .collect()
        };
        // Outer shell radius 14 cells (7 m), inner room radius 12 cells (6 m).
        let outer = circle(14.0, 48);
        let inner = circle(12.0, 48);
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {
                "floor": [0.4, 0.4, 0.4],
                "wall": [0.3, 0.3, 0.3],
                "ceiling_stone": [0.2, 0.2, 0.2]
            },
            "parts": {
                "R01": [
                    {"op": "add_outline", "outline": outer, "y": [-1, 0], "paint": "floor"},
                    {"op": "add_outline", "outline": outer, "y": [0, 8], "paint": "wall"},
                    {"op": "add_outline", "outline": outer, "y": [8, 9], "paint": "ceiling_stone"},
                    {"op": "cut_outline", "outline": inner, "y": [0, 8]},
                    {"op": "mark", "kind": "room", "at": [0, 0, 0]}
                ]
            },
            "steps": [
                {"op": "place", "part": "R01", "at": [0, 0, 0]}
            ]
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shell.plan.json");
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();
        let r = m.room("R01").unwrap();
        let inner_area: f32 = {
            let poly = &r.outline[0];
            let sum: f32 = (0..poly.len())
                .map(|i| {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    a.x * b.y - b.x * a.y
                })
                .sum();
            sum.abs() * 0.5
        };
        let standing = r
            .heights
            .iter()
            .find(|(h, _)| (*h - 0.0).abs() < 0.02)
            .map(|(_, a)| *a)
            .unwrap_or(0.);
        assert!(
            (standing - inner_area).abs() / inner_area < 0.05,
            "standing {standing} m² vs inner outline {inner_area} m²"
        );
        assert!(r.open < 1., "open {} m² should be below 1 m²", r.open);
    }

    #[test]
    fn cut_sections_room_gets_its_lowest_section_as_outline() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sections.plan.json");
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "parts": {
                "C01": [
                    {"op": "add", "min": [-12, -1, -12], "max": [12, 7, 12], "paint": "stone"},
                    {
                        "op": "cut_sections",
                        "outline": [[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]],
                        "sections": [
                            {"y": 0, "inset": 2.0, "shift": [1.0, 0.0]},
                            {"y": 6, "inset": 5.0}
                        ]
                    },
                    {"op": "mark", "kind": "room", "at": [0, 0, 0]}
                ]
            },
            "steps": [
                {"op": "place", "part": "C01", "at": [20, 0, 10], "turn": 1}
            ]
        });
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();
        let r = m.room("C01").unwrap();
        assert_eq!(r.outline.len(), 1);
        // Lowest section: square [-10, 10]^2 inset by 2 -> [-8, 8]^2, shifted +1 in X -> [-7, 9] x [-8, 8].
        // Turn 1 maps (x, z) -> (z, -x), add [20, 10], * 0.5:
        // (-7, -8) -> (12, 17)*0.5 = (6.0, 8.5)
        // ( 9, -8) -> (12,  1)*0.5 = (6.0, 0.5)
        // ( 9,  8) -> (28,  1)*0.5 = (14.0, 0.5)
        // (-7,  8) -> (28, 17)*0.5 = (14.0, 8.5)
        let expected = vec![
            vec2(6.0, 8.5),
            vec2(6.0, 0.5),
            vec2(14.0, 0.5),
            vec2(14.0, 8.5),
        ];
        assert_eq!(r.outline[0].len(), expected.len());
        for (got, want) in r.outline[0].iter().zip(&expected) {
            assert!((*got - *want).length() < 1e-4, "got {got:?}, want {want:?}");
        }
    }

    #[test]
    fn a_domed_room_stands_on_its_floor_not_on_its_shell() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("dome.plan.json");
        let square = |r: f64| vec![[-r, -r], [r, -r], [r, r], [-r, r]];
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4]},
            "parts": {
                "D01": [
                    {"op": "add_outline", "outline": square(13.0), "y": [-1, 0], "paint": "stone"},
                    {"op": "add_sections", "paint": "stone", "sections": [
                        {"y": 0, "outline": square(13.0)},
                        {"y": 4, "outline": square(12.0)},
                        {"y": 8, "outline": square(5.0)}
                    ]},
                    {"op": "cut_sections", "sections": [
                        {"y": 0, "outline": square(12.0)},
                        {"y": 4, "outline": square(11.0)},
                        {"y": 7, "outline": square(4.0)}
                    ]},
                    {"op": "mark", "kind": "room", "at": [0, 0, 0]}
                ]
            },
            "steps": [{"op": "place", "part": "D01", "at": [0, 0, 0]}]
        });
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();
        let r = m.room("D01").unwrap();
        // The shell's stepped outside over the room is no floor.
        assert_eq!(r.heights.len(), 1, "{:?}", r.heights);
        assert!(r.heights[0].0.abs() < 0.01, "{:?}", r.heights);
    }

    #[test]
    fn lumpy_ground_room_reports_one_standing_band_near_base_height() {
        let circle = |r: f64, sides: usize| -> Vec<[f64; 2]> {
            (0..sides)
                .map(|i| {
                    let a = std::f64::consts::TAU * i as f64 / sides as f64;
                    [r * a.cos(), r * a.sin()]
                })
                .collect()
        };
        let outer = circle(14.0, 48);
        let inner = circle(12.0, 48);
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {
                "floor": [0.4, 0.4, 0.4],
                "wall": [0.3, 0.3, 0.3],
                "ceiling_stone": [0.2, 0.2, 0.2]
            },
            "parts": {
                "G01": [
                    {
                        "op": "add_ground",
                        "outline": outer,
                        "y": [-2, 0],
                        "paint": "floor",
                        "rise": {
                            "step": 6,
                            "at": [-6, -6],
                            "heights": [
                                [0.0, 0.2, 0.0],
                                [0.2, 0.8, 0.2],
                                [0.0, 0.2, 0.0]
                            ]
                        }
                    },
                    {"op": "add_outline", "outline": outer, "y": [0, 8], "paint": "wall"},
                    {"op": "add_outline", "outline": outer, "y": [8, 9], "paint": "ceiling_stone"},
                    {"op": "cut_outline", "outline": inner, "y": [0, 8]},
                    {"op": "mark", "kind": "room", "at": [0, 0, 0]}
                ]
            },
            "steps": [{"op": "place", "part": "G01", "at": [0, 0, 0]}]
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ground.plan.json");
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();
        let r = m.room("G01").unwrap();
        let inner_area: f32 = {
            let poly = &r.outline[0];
            let sum: f32 = (0..poly.len())
                .map(|i| {
                    let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                    a.x * b.y - b.x * a.y
                })
                .sum();
            sum.abs() * 0.5
        };
        assert_eq!(r.heights.len(), 1, "expected one band, got {:?}", r.heights);
        let (h, a) = r.heights[0];
        assert!(
            (0.0..=0.4).contains(&h),
            "band height {h} should be near base height"
        );
        assert!(
            (a - inner_area).abs() / inner_area < 0.08,
            "band area {a} m² vs inner outline {inner_area} m²"
        );
    }

    #[test]
    fn snap_casts_find_floor_wall_ceiling_and_leaning_walls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("room.plan.json");
        // Enclosed room: interior x in [0.5, 4.5], y in [0.5, 3.5], z in [0.5, 4.5] (unit 0.5).
        // Plus a leaning cave beside it at x in [6..14] via cut_sections.
        let plan = serde_json::json!({
            "version": 1,
            "unit": 0.5,
            "palette": {"stone": [0.4, 0.4, 0.4], "ceiling_stone": [0.2, 0.2, 0.2]},
            "steps": [
                {"op": "add", "min": [0, 0, 0], "max": [10, 8, 10], "paint": "stone"},
                {"op": "cut", "min": [1, 1, 1], "max": [9, 7, 9]},
                {"op": "add", "min": [12, 0, 0], "max": [28, 8, 16], "paint": "stone"},
                {
                    "op": "cut_sections",
                    "sections": [
                        {"y": 1, "outline": [[14.0, 2.0], [26.0, 2.0], [26.0, 14.0], [14.0, 14.0]]},
                        {"y": 7, "outline": [[16.0, 4.0], [24.0, 4.0], [24.0, 12.0], [16.0, 12.0]]}
                    ]
                }
            ]
        });
        std::fs::write(&path, plan.to_string()).unwrap();
        let m = load(&path).unwrap();

        let opts = |snap: Snap, kind_hi_y: f32, snap_grid: bool| SnapOptions {
            snap,
            cut: None,
            ceilings: true,
            kind_hi_y,
            snap_grid,
        };

        // Floor: ray straight down inside the room hits the floor top at y = 0.5.
        let (p, yaw) = m
            .snap_cast(
                vec3(2.3, 2.0, 2.4),
                Vec3::NEG_Y,
                opts(Snap::Floor, 1.2, false),
            )
            .unwrap();
        assert!((p.y - 0.5).abs() < 1e-4, "floor y {}", p.y);
        assert!(yaw.is_none());
        // With grid snap on, X and Z snap to quarter cells (0.125 m).
        let (ps, _) = m
            .snap_cast(
                vec3(2.31, 2.0, 2.44),
                Vec3::NEG_Y,
                opts(Snap::Floor, 1.2, true),
            )
            .unwrap();
        assert!(
            (ps.x - 2.25).abs() < 1e-4 && (ps.z - 2.5).abs() < 1e-4,
            "{ps:?}"
        );

        // Wall: ray toward the north interior wall (z = 0.5, outward normal = +Z -> yaw 0).
        let (pw, yaw_n) = m
            .snap_cast(
                vec3(2.5, 2.0, 2.5),
                Vec3::NEG_Z,
                opts(Snap::Wall, 0., false),
            )
            .unwrap();
        assert!((pw.z - 0.5).abs() < 1e-4, "north wall z {}", pw.z);
        let yn = yaw_n.unwrap().to_degrees().rem_euclid(360.);
        assert!(
            yn.abs() < 1e-3 || (yn - 360.).abs() < 1e-3,
            "north wall yaw {yn}"
        );

        // Wall: ray toward the west interior wall (x = 0.5, outward normal = +X -> yaw 90°).
        let (pw, yaw_w) = m
            .snap_cast(
                vec3(2.5, 2.0, 2.5),
                Vec3::NEG_X,
                opts(Snap::Wall, 0., false),
            )
            .unwrap();
        assert!((pw.x - 0.5).abs() < 1e-4, "west wall x {}", pw.x);
        let yw = yaw_w.unwrap().to_degrees().rem_euclid(360.);
        assert!((yw - 90.).abs() < 1e-3, "west wall yaw {yw}");

        // Ceiling: ray straight up inside the room hits underside at y = 3.5;
        // a model of height 1.2 hangs at y = 3.5 - 1.2 = 2.3.
        let (pc, yaw_c) = m
            .snap_cast(
                vec3(2.5, 2.0, 2.5),
                Vec3::Y,
                opts(Snap::Ceiling, 1.2, false),
            )
            .unwrap();
        assert!((pc.y - 2.3).abs() < 1e-4, "ceiling hang y {}", pc.y);
        assert!(yaw_c.is_none());

        // Leaning wall: casting horizontally at a higher y moves inward along the slope.
        let (low_w, low_yaw) = m
            .snap_cast(
                vec3(10.0, 1.0, 4.0),
                Vec3::NEG_X,
                opts(Snap::Wall, 0., false),
            )
            .unwrap();
        let (high_w, _) = m
            .snap_wall_at_height(vec3(low_w.x, 2.5, low_w.z), low_yaw.unwrap(), None, true)
            .unwrap();
        assert!(
            high_w.x > low_w.x + 0.3,
            "leaning wall should shift inward: low x {} vs high x {}",
            low_w.x,
            high_w.x
        );

        // Plan-view downward floor cast finds the floor at y = 0.5.
        assert!((m.snap_floor_down(2.5, 2.5, 0.5).unwrap() - 0.5).abs() < 1e-4);
    }
}
