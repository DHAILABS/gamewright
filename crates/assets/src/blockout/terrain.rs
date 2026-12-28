//! Authoring data that accompanies a zone ground file.
mod colour;
mod ground;
mod rock;
use super::{Level, Marker, Plan, Way};
use crate::zone_ground::{Ground, TravelParameters};
pub use ground::{Contact, GroundVary};
pub use rock::Rock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terrain {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<super::Cover>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub travel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vary: Option<GroundVary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contact: Option<Contact>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint_warp: Option<f32>,
    pub materials: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regions: Option<String>,
    /// Material index for vertical faces. Defaults to the higher cell's material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cliff: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rock: Option<Rock>,
}

#[derive(Debug, PartialEq)]
pub struct TerrainMaterial {
    /// Original palette key, before resolving maps and tint.
    pub name: String,
    pub tint: [f32; 3],
    pub size: f32,
    /// Albedo, normal and ORM, resolved relative to the plan.
    pub maps: [Option<PathBuf>; 3],
    pub height: Option<PathBuf>,
    /// Apparent depth in metres, as on the corresponding surface.
    pub depth: f32,
}

/// Scene-only overrides. The corresponding ground file always owns movement.
#[derive(Debug, PartialEq)]
pub struct SceneGrid {
    pub height_mm: Vec<i32>,
    pub water_level_mm: Vec<i32>,
    pub holes: Vec<u8>,
}

impl SceneGrid {
    fn parse(data: &[u8], ground: &Ground) -> Result<(Self, Vec<u8>), String> {
        let n = ground.height_mm.len();
        if data.len() != 24 + 10 * n || &data[..8] != b"GWSCENE1" {
            return Err(format!(
                "expected GWSCENE1 and exactly {} bytes",
                24 + 10 * n
            ));
        }
        let word = |i| i32::from_le_bytes(data[i..i + 4].try_into().unwrap());
        if [word(8), word(12)] != ground.origin
            || word(16) as usize != ground.width
            || word(20) as usize != ground.depth
        {
            return Err("origin, width or depth differs from ground".into());
        }
        let plane = |start| (0..n).map(|i| word(start + 4 * i)).collect::<Vec<_>>();
        let height_mm = plane(24);
        let water_level_mm = plane(24 + 4 * n);
        let holes = data[24 + 8 * n..24 + 9 * n].to_vec();
        for i in 0..n {
            if holes[i] > 1 {
                return Err(format!("hole at cell {i} must be 0 or 1"));
            }
            if water_level_mm[i] != i32::MIN && water_level_mm[i] <= height_mm[i] {
                return Err(format!(
                    "water level must exceed bed or be i32::MIN at cell {i}"
                ));
            }
        }
        Ok((
            Self {
                height_mm,
                water_level_mm,
                holes,
            },
            data[24 + 9 * n..].to_vec(),
        ))
    }
}

#[derive(Debug, PartialEq)]
pub struct TerrainData {
    /// Outdoor settings with plan-relative paths resolved.
    pub environment: Option<super::Environment>,
    pub cover: Option<super::CoverData>,
    pub light: Option<super::light::ZoneLight>,
    /// Local transfers keyed by the ground cell entered on foot.
    pub transfers: BTreeMap<usize, Marker>,
    pub travel: TravelParameters,
    pub paint_warp: f32,
    pub ground: Ground,
    pub scene: Option<SceneGrid>,
    /// North-first, one pixel per cell. sRGB albedo and linear wetness.
    pub colour: Option<Vec<[u8; 4]>>,
    pub vary: Option<GroundVary>,
    pub contact: Option<Contact>,
    pub haze_colour: Option<[f32; 3]>,
    pub materials: Vec<TerrainMaterial>,
    pub regions: Vec<u8>,
    pub cliff: Option<u8>,
    pub rock: Option<Rock>,
    pub distances: [f32; 3],
}

impl TerrainData {
    pub fn bed(&self, i: usize) -> i32 {
        self.scene
            .as_ref()
            .map_or_else(|| self.ground.height_mm[i], |s| s.height_mm[i])
    }
    pub fn hole(&self, i: usize) -> bool {
        self.scene.as_ref().is_some_and(|s| s.holes[i] != 0)
    }
    pub fn water_level(&self, i: usize) -> Option<i64> {
        if let Some(s) = &self.scene {
            let h = s.water_level_mm[i];
            return (s.holes[i] == 0 && h != i32::MIN).then_some(h as i64);
        }
        let d = self.ground.water_mm[i];
        (d != 0).then(|| self.ground.height_mm[i] as i64 + d as i64)
    }
}

impl Terrain {
    pub(super) fn resolve_travel(
        &self,
        binding: Option<(&str, TravelParameters)>,
    ) -> Result<TravelParameters, String> {
        Ok(match (&self.travel, binding) {
            (Some(id), Some((given, p))) if id == given => p,
            (Some(id), Some((given, _))) => {
                return Err(format!(
                    "terrain travel '{id}' does not match supplied Ref '{given}'"
                ));
            }
            (Some(id), None) => {
                return Err(format!(
                    "terrain travel '{id}' needs its step, wade and pace from the host: pass --travel {id}=STEP_MM,WADE_MM,WADE_PERMILLE"
                ));
            }
            (None, _) => TravelParameters::NON_ZONE,
        })
    }
}

impl Plan {
    pub(super) fn distances(&self) -> [f32; 3] {
        // A format 1 View can summarise a curve only by its endpoints.
        if let Some(stops) = self.environment.as_ref().and_then(|e| e.haze.as_ref())
            && let (Some(a), Some(b)) = (stops.first(), stops.last())
        {
            return [a.at, b.at, self.draw_distance.unwrap_or(240.)];
        }
        // The format 1 View for a plain block-out has no terrain horizon.
        if self.terrain.is_none()
            && self.draw_distance.is_none()
            && self.haze_start.is_none()
            && self.haze_full.is_none()
        {
            return [8., 18., 20.];
        }
        [
            self.haze_start.unwrap_or(40.),
            self.haze_full.unwrap_or(230.),
            self.draw_distance.unwrap_or(240.),
        ]
    }

    pub(super) fn validate_terrain(&self) -> Result<(), String> {
        if let Some(env) = &self.environment {
            env.validate(self)
                .map_err(|e| format!("environment: {e}"))?;
        }
        let [start, full, far] = self.distances();
        if !(0. <= start && start < full && full <= far && (10.0..=16384.).contains(&far)) {
            return Err("expected 0 <= haze_start < haze_full <= draw_distance, draw_distance in 10..=16384 metres".into());
        }
        if self
            .haze_colour
            .is_some_and(|rgb| rgb.iter().any(|c| !c.is_finite() || *c < 0.))
        {
            return Err("haze_colour requires three finite non-negative linear RGB values".into());
        }
        let Some(t) = &self.terrain else {
            return Ok(());
        };
        if let Some(cover) = &t.cover {
            cover.validate(self, t)?;
        }
        if let Some(vary) = t.vary {
            vary.validate()?;
        }
        if let Some(contact) = t.contact {
            contact.validate()?;
        }
        if let Some(rock) = t.rock {
            rock.validate()?;
        }
        if t.paint_warp.is_some_and(|v| !(0.0..=16.0).contains(&v)) {
            return Err("terrain paint_warp must be in 0..=16 metres".into());
        }
        if let Some(zone) = &t.zone
            && t.travel.as_ref().is_none_or(|s| s.trim().is_empty())
        {
            return Err(format!("terrain zone '{zone}' needs a travel Ref"));
        }
        if t.travel.as_ref().is_some_and(|s| s.trim().is_empty()) {
            return Err("empty terrain travel Ref".into());
        }
        if t.file.is_none() && t.zone.is_none() {
            return Err("terrain needs file or zone".into());
        }
        if t.scene.is_some() && t.regions.is_some() {
            return Err("terrain.scene already contains regions".into());
        }
        if [&t.file, &t.zone, &t.scene, &t.regions, &t.colour]
            .into_iter()
            .flatten()
            .any(|s| s.trim().is_empty())
        {
            return Err("terrain: empty file name".into());
        }
        if !(1..=6).contains(&t.materials.len()) {
            return Err("terrain: expected 1 to 6 materials".into());
        }
        if t.cliff.is_some_and(|i| i as usize >= t.materials.len()) {
            return Err("terrain: cliff index outside materials".into());
        }
        for name in &t.materials {
            if !self.palette.contains_key(name)
                || self.surfaces.get(name).is_some_and(|s| s.water.is_some())
            {
                return Err(format!(
                    "terrain material {name:?}: expected a non-water palette entry"
                ));
            }
        }
        Ok(())
    }

    fn transfers(
        &self,
        markers: &[Marker],
        ground: &Ground,
    ) -> Result<BTreeMap<usize, Marker>, String> {
        let mut transfers = BTreeMap::new();
        let mut rooms = None;
        let cell = |m: &Marker| {
            let [x, _, z] = m.position;
            ground
                .standing_cell(x, z)
                .ok_or_else(|| format!("terrain: {} at ({x}, {z}) needs a walkable cell", m.kind))
        };
        let mut add = |a: &Marker, b: &Marker| -> Result<(), String> {
            let from = cell(a)?;
            if from == cell(b)? {
                return Err(format!("terrain: {} needs two distinct cells", a.kind));
            }
            if transfers.insert(from, b.clone()).is_some() {
                return Err(format!("terrain: multiple transfers from cell {from}"));
            }
            Ok(())
        };
        for (id, connection) in &self.connections {
            let mut ends = markers.iter().filter_map(|m| {
                let (way, name) = m.way()?;
                (name == id).then_some((way, m))
            });
            match (ends.next(), ends.next()) {
                (Some((Way::Exit, a)), Some((Way::Entry, b)))
                | (Some((Way::Entry, b)), Some((Way::Exit, a))) => add(a, b)?,
                (Some((Way::Link, a)), Some((Way::Link, b))) => {
                    if connection.one_way {
                        let boxes = rooms.get_or_insert_with(|| super::rooms(self));
                        let target = |m: &Marker| {
                            super::rooms_at(boxes, m.position)
                                .is_some_and(|r| Some(&r.id) == connection.leads_to.as_ref())
                        };
                        match (target(a), target(b)) {
                            (true, false) => add(b, a)?,
                            (false, true) => add(a, b)?,
                            _ => {
                                return Err(format!(
                                    "terrain: link {id} needs exactly one end in its leads_to room"
                                ));
                            }
                        }
                    } else {
                        add(a, b)?;
                        add(b, a)?;
                    }
                }
                _ => {}
            }
        }
        Ok(transfers)
    }

    /// Build the block-out and resolve the plan's metre grid once for every view.
    pub fn build_in(&self, dir: &Path) -> Result<Level, String> {
        self.build_with_ground(dir, None)
    }

    /// Host bytes take precedence over a local fallback. The host resolves the zone ID.
    pub fn build_with_ground(&self, dir: &Path, bytes: Option<&[u8]>) -> Result<Level, String> {
        self.build_with_travel(dir, bytes, None)
    }

    pub fn build_with_travel(
        &self,
        dir: &Path,
        bytes: Option<&[u8]>,
        binding: Option<(&str, TravelParameters)>,
    ) -> Result<Level, String> {
        self.build_scene(dir, bytes, binding, false)
    }

    /// The ground, travel agreement, geometry and transfers are always required.
    /// Hosts playing a built scene may omit individual decorative maps that fail.
    pub fn build_scene(
        &self,
        dir: &Path,
        bytes: Option<&[u8]>,
        binding: Option<(&str, TravelParameters)>,
        allow_missing_art: bool,
    ) -> Result<Level, String> {
        let mut level = self.compile(self.resolve_for(None, allow_missing_art)?)?;
        let Some(t) = &self.terrain else {
            if bytes.is_some() {
                return Err("supplied ground requires plan terrain".into());
            }
            return Ok(level);
        };
        let travel = t.resolve_travel(binding)?;
        let ground = match (bytes, &t.file) {
            (Some(data), _) => Ground::parse(data).map_err(|e| format!("terrain: {e}"))?,
            (None, Some(path)) => Ground::read(&dir.join(path))?,
            _ => {
                return Err(format!(
                    "terrain zone {:?} requires ground from host",
                    t.zone
                ));
            }
        };
        ground.check_travel(travel).map_err(|e| {
            format!(
                "terrain travel '{}': {e}",
                t.travel.as_deref().unwrap_or("non-zone")
            )
        })?;
        let n = ground.height_mm.len();
        if n == 0 {
            return Err("terrain footprint must have positive width and depth".into());
        }
        for m in &level.markers {
            if m.kind == "spawn"
                || m.kind == "site"
                || m.kind.starts_with("site:")
                || matches!(m.way(), Some((Way::Entry | Way::Exit, _)))
                || m.route().is_some()
            {
                let [x, _, z] = m.position;
                ground.standing_cell(x, z).ok_or_else(|| {
                    format!(
                        "terrain: {} at ({x}, {z}) outside grid or on non-standable ground",
                        m.kind
                    )
                })?;
            }
        }
        let (scene, regions) = if let Some(file) = t.scene.as_ref().or(t.regions.as_ref()) {
            let path = dir.join(file);
            let mut data = Vec::new();
            let size = if t.scene.is_some() { 24 + 10 * n } else { n };
            File::open(&path)
                .and_then(|f| f.take(size as u64 + 1).read_to_end(&mut data))
                .map_err(|e| format!("terrain {}: {e}", path.display()))?;
            if data.len() != size {
                return Err(format!("terrain {file}: expected exactly {size} bytes"));
            }
            if t.scene.is_some() {
                let (grid, indices) =
                    SceneGrid::parse(&data, &ground).map_err(|e| format!("terrain {file}: {e}"))?;
                (Some(grid), indices)
            } else {
                (None, data)
            }
        } else {
            (None, vec![0; n])
        };
        if let Some(i) = regions
            .iter()
            .position(|&v| v as usize >= t.materials.len())
        {
            return Err(format!(
                "terrain material {} outside list at cell {i}",
                regions[i]
            ));
        }
        let materials = t
            .materials
            .iter()
            .map(|name| {
                if let Some(s) = self.surfaces.get(name) {
                    TerrainMaterial {
                        name: name.clone(),
                        tint: s.tint.unwrap_or([1.; 3]),
                        size: s.size,
                        height: s.height.as_ref().map(|p| dir.join(p)),
                        depth: s.depth(),
                        maps: [
                            Some(dir.join(&s.albedo)),
                            s.normal.as_ref().map(|p| dir.join(p)),
                            s.orm.as_ref().map(|p| dir.join(p)),
                        ],
                    }
                } else {
                    TerrainMaterial {
                        name: name.clone(),
                        tint: self.palette[name],
                        size: 1.,
                        maps: Default::default(),
                        height: None,
                        depth: 0.,
                    }
                }
            })
            .collect();
        let mut environment = self.environment.as_ref().map(|env| {
            match env.resolve(dir) {
                Err(e) if allow_missing_art => {
                    eprintln!("{e}. Sky panorama left out");
                    let mut plain = env.clone();
                    if let Some(sky) = &mut plain.sky { sky.panorama = None; }
                    plain.resolve(dir)
                }
                result => result,
            }
        }).transpose()?;
        let light = match &mut environment {
            Some(env) => match env.load_light(&ground) {
                Err(e) if allow_missing_art => {
                    eprintln!("{e}. Light map left out");
                    if let Some(light) = &mut env.light { light.breaks = None; }
                    env.load_light(&ground)?
                }
                result => result?,
            },
            None => None,
        };
        let cover = match t.cover.as_ref().map(|c| c.load(dir, &ground, t, allow_missing_art)).transpose() {
            Err(e) if allow_missing_art => {
                eprintln!("{e}. Ground cover left out");
                None
            }
            result => result?,
        };
        let colour = match t.colour.as_ref().map(|file| {
            colour::read(&dir.join(file), ground.width, ground.depth)
                .map_err(|e| format!("terrain.colour {file}: {e}"))
        }).transpose() {
            Err(e) if allow_missing_art => {
                eprintln!("{e}. Ground colour map left out");
                None
            }
            result => result?,
        };
        level.terrain = Some(
            TerrainData {
                light,
                environment,
                cover,
                travel,
                paint_warp: t.paint_warp.unwrap_or(3.),
                transfers: self.transfers(&level.markers, &ground)?,
                colour,
                ground,
                scene,
                haze_colour: self.haze_colour,
                materials,
                regions,
                cliff: t.cliff,
                vary: t.vary,
                contact: t.contact,
                rock: t.rock,
                distances: self.distances(),
            }
            .into(),
        );
        Ok(level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    #[test]
    fn shared_walk_agreement() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/walk-agreement");
        let table: serde_json::Value =
            serde_json::from_slice(&fs::read(dir.join("expected.json")).unwrap()).unwrap();
        let read = |name: &str| {
            serde_json::from_slice::<Plan>(&fs::read(dir.join(name)).unwrap()).unwrap()
        };
        let mut plan = read("walk.plan.json");
        let params = TravelParameters {
            step_mm: table["travel"]["step_mm"].as_u64().unwrap() as u32,
            wade_permille: table["travel"]["wade_permille"].as_u64().unwrap() as u32,
            wade_mm: table["travel"]["wade_mm"].as_u64().unwrap() as u32,
        };
        let binding = Some((table["travel"]["id"].as_str().unwrap(), params));
        let t = plan
            .build_with_travel(&dir, None, binding)
            .unwrap()
            .terrain
            .unwrap();
        assert_eq!(t.paint_warp, 3.);
        for invalid in [0, 1001] {
            let p = TravelParameters {
                wade_permille: invalid,
                ..params
            };
            assert!(
                plan.build_with_travel(&dir, None, Some(("walk-test", p)))
                    .unwrap_err()
                    .contains("wade_permille")
            );
        }
        plan.terrain.as_mut().unwrap().paint_warp = Some(-1.);
        assert!(
            plan.build_with_travel(&dir, None, binding)
                .unwrap_err()
                .contains("paint_warp")
        );
        plan.terrain.as_mut().unwrap().paint_warp = Some(0.);
        assert_eq!(
            plan.build_with_travel(&dir, None, binding)
                .unwrap()
                .terrain
                .unwrap()
                .paint_warp,
            0.
        );
        let g = &t.ground;
        let cell = |v: &serde_json::Value| {
            v[1].as_u64().unwrap() as usize * g.width + v[0].as_u64().unwrap() as usize
        };
        for row in table["moves"].as_array().unwrap() {
            assert_eq!(
                g.can_step(cell(&row["from"]), cell(&row["to"]), t.travel),
                row["legal"].as_bool().unwrap(),
                "{row}"
            );
        }
        for row in table["feet"].as_array().unwrap() {
            let p = |i: usize| row["point"][i].as_f64().unwrap() as f32 / 1000.;
            let i = g.standing_cell(p(0), p(1)).unwrap();
            assert_eq!(i, cell(&row["cell"]), "{row}");
            assert_eq!(
                g.pace_permille(i, params),
                row["pace_permille"].as_u64().unwrap() as u32
            );
            assert_eq!(
                g.height_mm[i] as i64,
                row["height_mm"].as_i64().unwrap(),
                "{row}"
            );
        }
        assert!(!g.can_step(
            8,
            9,
            TravelParameters {
                step_mm: 1499,
                ..params
            }
        ));
        assert!(g.can_step(
            50,
            51,
            TravelParameters {
                step_mm: 1501,
                ..params
            }
        ));
        assert_eq!(t.bed(48), 100000);
        assert_eq!(t.water_level(1), Some(0));
        assert!(
            read("deep.plan.json")
                .build_with_travel(&dir, None, binding)
                .unwrap_err()
                .contains("601 mm")
        );
        assert!(plan.build_in(&dir).unwrap_err().contains("walk-test"));
        assert!(
            plan.build_with_travel(&dir, None, Some(("other", params)))
                .unwrap_err()
                .contains("walk-test")
        );
        assert!(
            plan.build_with_travel(
                &dir,
                None,
                Some((
                    "walk-test",
                    TravelParameters {
                        wade_mm: 599,
                        ..params
                    }
                ))
            )
            .unwrap_err()
            .contains("600 mm")
        );
        plan.terrain.as_mut().unwrap().travel = None;
        assert!(
            plan.build_with_travel(&dir, None, binding)
                .unwrap_err()
                .contains("walk-agreement")
        );
    }

    #[test]
    fn paired_exits_are_local_and_have_unique_walkable_cells() {
        let bytes = include_bytes!("../../tests/data/ground-sample-v1.ground");
        let build = |ends: Vec<(&str, i32, i32)>| {
            let steps: Vec<_> = ends
                .iter()
                .map(|(kind, x, z)| json!({"op":"mark","kind":kind,"at":[x,0,z]}))
                .collect();
            let p: Plan = serde_json::from_value(json!({
                "version":1,"unit":1,"palette":{"peat":[0.1,0.1,0.1]},
                "terrain":{"zone":"moor","travel":"test","materials":["peat"]},
                "connections":{"gate":{}},"steps":steps
            }))
            .unwrap();
            p.build_with_travel(
                Path::new("."),
                Some(bytes),
                Some(("test", TravelParameters::NON_ZONE)),
            )
        };
        let exit = ("exit:gate", -3, -2);
        let entry = ("entry:gate", -2, -2);
        let level = build(vec![entry, exit]).unwrap();
        let t = level.terrain.unwrap();
        assert_eq!(t.transfers.len(), 1);
        assert_eq!(t.transfers[&0].kind, "entry:gate");
        assert!(build(vec![entry, exit, exit]).is_err());
        assert!(build(vec![exit, ("entry:gate", -3, -2)]).is_err());
        assert!(build(vec![exit, ("link:gate", -2, -2)]).is_err());
        assert!(build(vec![("link:gate", -3, -2), ("link:gate", 10, -2)]).is_err());
    }

    #[test]
    fn host_grid_and_scene() {
        let p: Plan = serde_json::from_value(json!({
            "version":1,"unit":1,"palette":{"peat":[0.1,0.1,0.1]},
            "terrain":{"zone":"moor","travel":"test","materials":["peat"]},"steps":[],
            "draw_distance":1000,"haze_start":120,"haze_full":900,"haze_colour":[0.2,0.4,0.6]
        }))
        .unwrap();
        let dir = Path::new(".");
        assert!(p.build_in(dir).unwrap_err().contains("host"));
        let bytes = include_bytes!("../../tests/data/ground-sample-v1.ground");
        let t = p
            .build_with_travel(dir, Some(bytes), Some(("test", TravelParameters::NON_ZONE)))
            .unwrap()
            .terrain
            .unwrap();
        assert_eq!(t.distances, [120., 900., 1000.]);
        assert_eq!(t.haze_colour, Some([0.2, 0.4, 0.6]));
        let mut data = b"GWSCENE1".to_vec();
        data.extend(&bytes[16..32]);
        for v in [-500_i32; 30].into_iter().chain([0; 30]) {
            data.extend(v.to_le_bytes());
        }
        data.extend([0; 60]);
        let parse = |b: &[u8]| SceneGrid::parse(b, &t.ground);
        assert_eq!(parse(&data).unwrap().0.height_mm[5], -500);
        assert!(parse(&data[..323]).is_err());
        for (i, b) in [(0, 0), (8, 0), (12, 0), (16, 0), (20, 0), (264, 2), (25, 0)] {
            let mut bad = data.clone();
            bad[i] = b;
            if i == 25 {
                bad[24..28].fill(0);
            }
            assert!(parse(&bad).is_err());
        }
    }
    #[test]
    fn terrain_only_and_faults() {
        let dir = std::env::temp_dir().join(format!("gw-terrain-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let mut p: Plan = serde_json::from_value(json!({
            "version":1,"unit":0.25,"palette":{"stone":[0.3,0.2,0.1]},
            "terrain":{"file":"ground","regions":"paint","materials":["stone"]},
            "steps":[{"op":"mark","kind":"spawn","at":[-2,0,2]}]
        }))
        .unwrap();
        let fault = |p: &Plan, msg: &str| {
            let e = p.build_in(&dir).unwrap_err();
            assert!(e.contains(msg), "{e}");
        };
        fault(&p, "ground");
        let mut bytes = b"GWGROUND".to_vec();
        for v in [1_i32, 64, -1, 0, 2, 1, 1000, 0] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.resize(80, 0);
        bytes.extend([1, 0]);
        fs::write(dir.join("ground"), bytes).unwrap();
        fault(&p, "paint");
        for (data, msg) in [
            (vec![0], "exactly"),
            (vec![0, 0, 0], "exactly"),
            (vec![0, 1], "material"),
        ] {
            fs::write(dir.join("paint"), data).unwrap();
            fault(&p, msg);
        }
        fs::write(dir.join("paint"), [0, 0]).unwrap();
        let l = p.build_in(&dir).unwrap();
        assert!(l.mesh.is_empty() && l.solids.is_empty() && l.cells == 0);
        assert_eq!(l.terrain.unwrap().distances, [40., 230., 240.]);
        p.haze_start = Some(240.);
        fault(&p, "haze_start");
        p.haze_start = None;
        p.terrain.as_mut().unwrap().cliff = Some(1);
        fault(&p, "cliff");
        p.terrain.as_mut().unwrap().cliff = None;
        p.terrain.as_mut().unwrap().materials.push("unknown".into());
        fault(&p, "unknown");
        p.terrain.as_mut().unwrap().materials.pop();
        for kind in ["site:camp", "spawn", "route:a"] {
            p.steps =
                serde_json::from_value(json!([{"op":"mark","kind":kind,"at":[2,0,2]}])).unwrap();
            fault(&p, "non-standable");
        }
        p.connections = serde_json::from_value(json!({"gate":{}})).unwrap();
        for kind in ["entry:gate", "exit:gate"] {
            p.steps =
                serde_json::from_value(json!([{"op":"mark","kind":kind,"at":[2,0,2]}])).unwrap();
            fault(&p, "non-standable");
        }
        p.steps = serde_json::from_value(json!([{"op":"mark","kind":"entry:gate","at":[4,0,2]}]))
            .unwrap();
        fault(&p, "outside grid");
        fs::remove_dir_all(dir).unwrap();
    }
}
