use anyhow::{Error, Result, ensure};
use gamewright::{
    save::{self, Checkpoint},
    script::{Module, Program, State},
};
use glam::{Vec2, vec2};
use gw_scene::crowd::{Streets, Walker};
use serde::{Deserialize, Serialize};
use std::path::Path;
pub const HZ: f32 = 30.;
use crate::{SIEGE, siege};
pub const TICKS: u32 = if SIEGE { 54000 } else { 36000 };
pub const SLOT: &str = if SIEGE { "shattered" } else { "kingdom" };
pub struct Stop(pub f32, pub f32, pub &'static str, pub &'static str);
impl Stop {
    pub fn pos(&self) -> Vec2 {
        vec2(self.0, self.1)
    }
    pub fn key(&self) -> u8 {
        match self.2 {
            "pass" => 0,
            "break" | "quench" | "clear" => 2,
            "light" | "finish" | "restore" => 3,
            _ => 1,
        }
    }
}
pub static ROUTE: &[Stop] = if SIEGE { siege::ROUTE } else { ORIGINAL };
const ORIGINAL: &[Stop] = &[
    Stop(0., 23., "charter", "Visit the bell keeper in the guildhall"),
    Stop(0., 0., "pass", "Walk to the market fountain"),
    Stop(-23., 0., "buy", "Buy lamp oil at the saffron stall"),
    Stop(-45., 0., "mount", "Meet Juniper at the west stables"),
    Stop(
        -162.,
        0.,
        "wages",
        "Deliver the keeper's letter to the mill",
    ),
    Stop(-260., -96., "rest", "Hitch Juniper at the orchard"),
    Stop(
        -399.,
        -80.,
        "wages",
        "Carry the millstone tally to the west watch",
    ),
    Stop(-305., -180., "break", "Open the thorn gate"),
    Stop(-350., -290., "light", "Wake the Orchard Bell"),
    Stop(-223., -300., "wages", "Collect honey for the innkeeper"),
    Stop(-115., -185., "mount", "Ride through the apple rows"),
    Stop(0., -102., "rest", "Leave Juniper by the south arch"),
    Stop(0., -24., "wages", "Bring the honey inside the inn"),
    Stop(0., 0., "pass", "Cross Kingsway"),
    Stop(22., 0., "buy", "Trade with the lamp maker"),
    Stop(0., 0., "pass", "Follow the road north"),
    Stop(0., 69., "wages", "Take the ferryman's message"),
    Stop(0., 156., "break", "Swim across and thaw the river seal"),
    Stop(-86., 246., "light", "Wake the Reed Bell"),
    Stop(-170., 308., "mount", "Meet the ridge patrol"),
    Stop(125., 332., "wages", "Ride to the windward watch"),
    Stop(272., 203., "buy", "Buy oil from the caravan"),
    Stop(236., 83., "rest", "Dismount at the high pass"),
    Stop(262., 0., "break", "Dispel the stone ward"),
    Stop(354., -38., "light", "Wake the Summit Bell"),
    Stop(261., -168., "wages", "Take the mason's blueprints"),
    Stop(151., -258., "mount", "Collect Juniper on the lower ridge"),
    Stop(0., -316., "rest", "Tether Juniper by the lantern quay"),
    Stop(-76., -342., "buy", "Find the night merchant"),
    Stop(-153., -357., "break", "Release the locked harbour gate"),
    Stop(-217., -376., "light", "Wake the Harbour Bell"),
    Stop(-73., -211., "mount", "Ride home before the morning chime"),
    Stop(0., -82., "rest", "Leave the mare at the south wall"),
    Stop(0., 23., "finish", "Return the four voices to the guild"),
];
pub fn hill(p: Vec2) -> f32 {
    let plateau = ((p.x - 85.) / 105.).clamp(0., 1.) * 32.;
    let depth = ((p.y - 76.).min(143. - p.y).min(110. - p.x.abs()) / 6.).clamp(0., 1.);
    let crypt = if SIEGE { siege::depth(p) } else { 0. };
    plateau - 1.86 * depth - crypt
}
pub const HALLS: [f32; 2] = [23., -24.];
pub fn inside(p: Vec2) -> bool {
    SIEGE && siege::depth(p) > 5.0 || p.x.abs() < 5.5 && HALLS.iter().any(|y| (p.y - y).abs() < 5.5)
}
pub fn blocks() -> impl Iterator<Item = (Vec2, Vec2)> {
    [-1., 1.].into_iter().flat_map(|i| {
        [-1., 1.].into_iter().flat_map(move |j| {
            [12., 23., 34.].into_iter().flat_map(move |x| {
                [12., 26.]
                    .into_iter()
                    .map(move |y| (vec2(i * x, j * y), vec2(3.65, 3.35)))
            })
        })
    })
}
pub fn free(p: Vec2) -> bool {
    if !p.is_finite() || p.abs().max_element() > 412. {
        return false;
    }
    if p.abs().max_element() > 45. {
        return true;
    }
    if blocks().any(|(c, h)| (p - c).abs().cmplt(h).all()) {
        return false;
    }
    for y in HALLS {
        let q = (p - vec2(0., y)).abs();
        if (q.x - 5.3).abs() < 0.55 && q.y < 5.7
            || q.x < 5.4 && q.x > 1.65 && (q.y - 5.25).abs() < 0.55
        {
            return false;
        }
    }
    true
}
pub fn rules() -> Result<Program> {
    let mut modules = vec![serde_json::from_str::<Module>(include_str!(
        "../guild.json"
    ))?];
    if SIEGE {
        modules.push(serde_json::from_str::<Module>(include_str!(
            "../siege.json"
        ))?)
    }
    Program::link(modules).map_err(Error::msg)
}
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Command {
    pub dir: Vec2,
    pub action: u8,
    pub run: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Game {
    pub pos: Vec2,
    pub facing: Vec2,
    pub tick: u32,
    pub stage: usize,
    pub bag: State,
    pub distance: f32,
    pub timer: u16,
    pub line: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub keeper: String,
    pub stalls: u16,
    pub indoor: u32,
    pub swim: u32,
    pub climb: u32,
    pub riding: u32,
    #[serde(default)]
    pub aid: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub damage: Option<gw_scene::hazard::Fire>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub village: Option<Village>,
}
impl Default for Game {
    fn default() -> Self {
        Self {
            pos: vec2(0., -9.),
            facing: Vec2::Y,
            tick: 0,
            stage: 0,
            bag: State::new(),
            distance: 0.,
            timer: 0,
            line: String::new(),
            keeper: String::new(),
            stalls: 0,
            indoor: 0,
            swim: 0,
            climb: 0,
            riding: 0,
            aid: 0,
            village: None,
            damage: SIEGE.then(gw_scene::hazard::Fire::default),
        }
    }
}
impl Game {
    pub fn count(&self, key: &str) -> i32 {
        self.bag.get(key).copied().unwrap_or(0)
    }
    pub fn next(&self) -> Option<&'static Stop> {
        ROUTE.get(self.stage)
    }
    pub fn mounted(&self) -> bool {
        self.count("riding") == 1 && !self.wet()
    }
    pub fn wet(&self) -> bool {
        hill(self.pos) < -0.92 && (!SIEGE || self.pos.x > -125.)
    }
    pub fn steep(&self) -> bool {
        (87.0..190.).contains(&self.pos.x) && !self.mounted() && !self.wet()
    }
    pub fn pilot(&self) -> Command {
        let Some(stop) = self.next() else {
            return Command::default();
        };
        if self.timer > 0 {
            return Command::default();
        }
        let delta = stop.pos() - self.pos;
        Command {
            dir: delta.normalize_or_zero(),
            action: if delta.length() < 0.48 { stop.key() } else { 0 },
            run: false,
        }
    }
    pub fn step(&mut self, input: Command, program: &Program) -> Result<Option<usize>> {
        self.tick = self.tick.saturating_add(1);
        self.timer = self.timer.saturating_sub(1);
        if let Some(d) = &mut self.damage {
            if self.tick % 30 == 0 {
                d.advance();
            }
            if input.action == 2 && self.bag.get("rain") == Some(&1) {
                for (i, p) in siege::FIRES.iter().enumerate() {
                    if self.pos.distance(*p) < 9. {
                        d.douse(i);
                    }
                }
            }
        }
        let dir = if input.dir.is_finite() {
            input.dir.clamp_length_max(1.)
        } else {
            Vec2::ZERO
        };
        let speed = if self.wet() {
            1.85
        } else if self.steep() {
            1.65
        } else if self.mounted() {
            5.2
        } else if input.run {
            4.8
        } else {
            2.754
        };
        let bonus = if self.aid > 0 { 1.2 } else { 1. };
        self.aid = self.aid.saturating_sub(1);
        let delta = dir * speed * bonus / HZ;
        let before = self.pos;
        for a in [0, 1] {
            let mut p = self.pos;
            p[a] += delta[a];
            if free(p) {
                self.pos = p
            }
        }
        if self.pos != before {
            self.facing = dir.normalize_or_zero();
            self.distance += self.pos.distance(before)
        }
        self.indoor += inside(self.pos) as u32;
        self.swim += self.wet() as u32;
        self.climb += self.steep() as u32;
        self.riding += self.mounted() as u32;
        let Some(stop) = self.next() else {
            return Ok(None);
        };
        if self.pos.distance(stop.pos()) > 2.35 || input.action != stop.key() {
            return Ok(None);
        }
        if stop.2 != "pass" {
            let lines = program.fire(stop.2, &mut self.bag).map_err(Error::msg)?;
            self.line = lines.join(" ");
            if stop.2 == "quench" && self.damage.as_ref().is_some_and(|f| f.saved() == 0) {
                self.line =
                    "Too late for the stalls. The rain clears a path through the ash.".into();
            }
            self.timer = 72;
            if stop.2 == "buy" {
                self.stalls += 1
            }
        }
        let i = self.stage;
        self.stage += 1;
        Ok(Some(i))
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        save::publish(
            path,
            &Checkpoint {
                game: SLOT.into(),
                version: 1,
                data: self,
            },
        )?;
        Ok(())
    }
    pub fn load(path: &Path, program: &Program) -> Result<Self> {
        let g: Game = save::read(path, SLOT, &[], 65536).map_err(Error::msg)?;
        ensure!(
            free(g.pos)
                && g.facing.is_finite()
                && g.stage <= ROUTE.len()
                && g.distance.is_finite()
                && g.distance >= 0.
                && g.keeper.len() <= 128
                && !g.keeper.chars().any(char::is_control)
                && g.timer <= 72
                && g.tick < 100_000_000,
            "invalid checkpoint"
        );
        ensure!(
            g.village.as_ref().is_none_or(Village::valid),
            "invalid village"
        );
        ensure!(
            g.damage.is_some() == SIEGE && g.damage.as_ref().is_none_or(|d| d.valid()),
            "invalid district damage"
        );
        let mut state = State::new();
        for stop in &ROUTE[..g.stage] {
            if stop.2 != "pass" {
                program.fire(stop.2, &mut state).map_err(Error::msg)?;
            }
        }
        ensure!(state == g.bag, "inconsistent inventory");
        Ok(g)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Village {
    villagers: Vec<Walker>,
    animals: Vec<gw_scene::herd::Grazer>,
}
impl Village {
    fn valid(&self) -> bool {
        self.villagers.len() == 32
            && self.animals.len() == 28
            && self.animals.iter().all(|a| a.valid())
            && self.villagers.iter().all(|a| {
                a.at.is_finite()
                    && a.target.is_finite()
                    && a.at.abs().max_element() < 49.
                    && a.target.abs().max_element() < 49.
                    && (0.1..=3.).contains(&a.speed)
                    && (0.1..=1.).contains(&a.radius)
            })
    }
}
pub struct Town {
    pub animals: Vec<gw_scene::herd::Grazer>,
    pub residents: Vec<Walker>,
    streets: [Streets; 2],
}
impl Town {
    pub fn new() -> Self {
        let streets = std::array::from_fn(|closed| {
            let mut streets = Streets::new(vec2(-48., -48.), [96, 96], 1.).unwrap();
            for (c, h) in blocks() {
                streets.block(c - h, c + h, true)
            }
            for y in HALLS {
                streets.block(vec2(-6., y - 6.), vec2(6., y + 6.), true)
            }
            if closed == 1 {
                streets.block(vec2(15., -4.), vec2(16., 0.), true)
            }
            // All thirty-two destinations are shared by every schedule shift.
            for i in 0..32 {
                streets.direction(Vec2::ZERO, Self::goal(i, 0));
            }
            streets
        });
        let residents = Self::spawn();
        Self {
            residents,
            streets,
            animals: Self::herd(),
        }
    }
    fn spawn() -> Vec<Walker> {
        (0..32)
            .map(|i| Walker {
                at: vec2(
                    (i % 8) as f32 * 9. - 31.,
                    (if i < 16 { -4. } else { 4. }) + (i / 8 % 2) as f32,
                ),
                target: Vec2::ZERO,
                radius: 0.42,
                speed: 1.2 + (i % 4) as f32 * 0.16,
            })
            .collect()
    }
    fn herd() -> Vec<gw_scene::herd::Grazer> {
        (0..28)
            .map(|i| {
                let a = i as f32 * 3.771;
                let q = ROUTE[(i + 5) % ROUTE.len()].pos() + Vec2::from_angle(a) * 13.;
                gw_scene::herd::Grazer::new(if q.length() < 51. || hill(q) < -0.2 {
                    Vec2::from_angle(a) * (65. + i as f32 * 3.)
                } else {
                    q
                })
            })
            .collect()
    }
    pub fn restore(&mut self, g: &mut Game) {
        if let Some(saved) = g.village.take() {
            self.residents = saved.villagers;
            self.animals = saved.animals;
        } else {
            self.residents = Self::spawn();
            self.animals = Self::herd();
        }
    }
    pub fn save(&self, g: &Game, path: &Path) -> Result<()> {
        let mut slot = g.clone();
        if SIEGE {
            slot.village = Some(Village {
                villagers: self.residents.clone(),
                animals: self.animals.clone(),
            })
        }
        slot.save(path)
    }
    fn goal(i: usize, shift: u32) -> Vec2 {
        let k = (i + shift as usize * 3) % 8;
        let a = [
            vec2(-39., 3.),
            vec2(-5., -8.),
            vec2(19., 3.),
            vec2(40., -3.),
            vec2(6., -39.),
            vec2(-6., 39.),
            vec2(28., -18.),
            vec2(-28., 18.),
        ][k];
        a + vec2(
            if (i / 8) % 2 == 0 { 1. } else { -1. },
            if i < 16 { -1. } else { 1. },
        )
    }
    pub fn advance(&mut self, g: &Game) {
        let tick = g.tick;
        if tick % 3 != 0 {
            return;
        }
        let mut hazards = Vec::new();
        if let Some(f) = &g.damage {
            for (i, &p) in siege::FIRES.iter().enumerate() {
                if f.burning(i) {
                    hazards.push(p)
                }
            }
            for (i, a) in self.animals.iter_mut().enumerate() {
                a.step(tick / 3, i, g.pos, &hazards, |q| free(q) && hill(q) > -0.2);
            }
        }
        for (i, b) in self.residents.iter_mut().enumerate() {
            b.target = if !hazards.is_empty() {
                Self::goal((i / 8) * 8 + if i % 2 == 0 { 4 } else { 5 }, 0)
            } else {
                Self::goal(i, tick / 1800)
            };
        }
        self.streets[(tick as usize / 450) % 2].advance(&mut self.residents, 0.1)
    }
}
pub fn check() -> Result<()> {
    let p = rules()?;
    let mut g = Game::default();
    let mut stops = vec![];
    for _ in 0..60000 {
        if let Some(i) = g.step(g.pilot(), &p)? {
            stops.push((i, g.tick))
        }
        if g.next().is_none() {
            break;
        }
    }
    println!(
        "{}",
        serde_json::json!({"state":g,"stops":stops,"seconds":g.tick as f32/HZ})
    );
    ensure!(g.next().is_none() && g.count("bells") == 4, "route failed");
    Ok(())
}

#[test]
fn complete_story_and_restore() -> Result<()> {
    let p = rules()?;
    let mut g = Game::default();
    let mut second = None;
    let mut town = Town::new();
    let path = std::env::temp_dir().join(format!("{SLOT}-{}.json", std::process::id()));
    for tick in 0..TICKS {
        let c = g.pilot();
        g.step(c, &p)?;
        if let Some(other) = &mut second {
            let other: &mut Game = other;
            other.step(c, &p)?;
            assert_eq!(*other, g)
        }
        if tick == 18111 {
            town.advance(&g);
            town.save(&g, &path)?;
            let mut slot = Game::load(&path, &p)?;
            let mut restored = Town::new();
            restored.restore(&mut slot);
            if SIEGE {
                assert_eq!(town.residents, restored.residents);
                assert_eq!(town.animals, restored.animals);
            }
            second = Some(slot);
            let mut broken = g.clone();
            broken.bag.insert("coins".into(), 987);
            broken.save(&path)?;
            assert!(Game::load(&path, &p).is_err());
            std::fs::remove_file(&path)?;
        }
    }
    assert!(g.next().is_none() && g.count("bells") == 4 && g.count("gates") == 4);
    assert!(g.swim > 800 && g.riding > 7500 && g.climb > 600 && g.indoor > 360 && g.stalls == 4);
    Ok(())
}
