//! All progress, decisions and weather run at 60 Hz, independent of the display.
use anyhow::{Error, Result, ensure};
use gamewright::save::{self, Checkpoint};
use glam::{Vec3, vec2, vec3};
use gw_physics::{
    Body, Layers, Mode, Shape, World,
    vehicle::{Drive, Vehicle},
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use world_viewer::atmosphere::{Climate, Fall, Sample as Weather};

pub const END: i32 = 1850;
pub fn hill(m: f32) -> f32 {
    let ramp = |s: f32, e: f32| ((m - s) / (e - s)).clamp(0., 1.);
    13. * ramp(680., 910.)
        + 37. * ramp(925., 1040.)
        + 42. * ramp(1060., 1110.)
        + 15. * ramp(1120., 1210.)
        - 29. * ramp(1250., 1430.)
        - 32. * ramp(1450., 1520.)
}
pub fn middle(m: f32) -> f32 {
    let bend = ((m - 425.) / 60.).clamp(0., 1.) * ((1510. - m) / 50.).clamp(0., 1.);
    bend * (9. * (m * 0.027).sin() + 5. * (m * 0.014).cos())
}
pub fn point(m: f32, x: f32) -> Vec3 {
    vec3(middle(m) + x, hill(m), -m)
}
pub fn district(m: f32) -> usize {
    [155., 425., 602., 678., 900., 1130., 1380., 1520., 1690.].partition_point(|&v| v <= m)
}
pub const NAMES: [&str; 10] = [
    "Goldfinch",
    "Orchard Line",
    "Briar Wood",
    "The Flood",
    "Foxfire Glen",
    "Stair of Pines",
    "High White",
    "Sunset Pass",
    "The Undercroft",
    "Vault of Noon",
];
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Task {
    Talk,
    Ride,
    Burn,
    Light,
    Frost,
    Climb,
    Open,
    Final,
}
pub struct Stop(pub i32, pub Task, pub &'static str, pub &'static str);
pub const STOPS: [Stop; 14] = [
    Stop(
        12,
        Task::Talk,
        "Meet the keeper",
        "Mira  /  Bring the last ember to the Vault of Noon.",
    ),
    Stop(
        110,
        Task::Light,
        "Kindle the orchard lantern",
        "The road remembers the light.",
    ),
    Stop(
        170,
        Task::Ride,
        "Board the wind cart",
        "Hold on. The cart stops at Briar Wood.",
    ),
    Stop(
        488,
        Task::Burn,
        "Burn through the briars",
        "An ember can clear a path.",
    ),
    Stop(
        585,
        Task::Talk,
        "Ask the ferryman",
        "Tor  /  The ferry sank. Swim to the blue bank.",
    ),
    Stop(
        746,
        Task::Frost,
        "Shatter the blue seal",
        "The fox has picked up the trail.",
    ),
    Stop(
        862,
        Task::Light,
        "Light the woodland shrine",
        "The last watchfire is high on the ridge.",
    ),
    Stop(
        991,
        Task::Burn,
        "Clear the fallen pines",
        "The old ascent is open.",
    ),
    Stop(
        1056,
        Task::Climb,
        "Secure the climbing line",
        "Follow the brass rungs up the ice.",
    ),
    Stop(
        1238,
        Task::Light,
        "Light the ridge beacon",
        "Three lights burn. The mountain answers.",
    ),
    Stop(
        1375,
        Task::Frost,
        "Crack the ice arch",
        "Downhill to the last door.",
    ),
    Stop(
        1500,
        Task::Open,
        "Open the buried gate",
        "The sky goes quiet.",
    ),
    Stop(
        1656,
        Task::Burn,
        "Break the roots",
        "One last fire. The sun is waiting.",
    ),
    Stop(
        END,
        Task::Final,
        "Return the last ember",
        "Dawn returns to Goldfinch.",
    ),
];
impl Task {
    pub fn key(self) -> u8 {
        match self {
            Self::Burn => 1,
            Self::Frost => 2,
            _ => 3,
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Self::Burn => "1   Ember",
            Self::Frost => "2   Frost",
            _ => "E   Interact",
        }
    }
}
#[derive(Default, Copy, Clone)]
pub struct Input {
    pub forward: i32,
    pub side: i32,
    pub action: u8,
    pub fast: bool,
}
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub struct Journey {
    pub tick: u64,
    pub distance: i32,
    pub lane: i32,
    pub stage: usize,
    pub delay: u16,
    pub since: u32,
    pub cart_ticks: u32,
    pub flecks: u64,
    pub stride: i64,
    pub ground: [[f32; 2]; 10],
    pub efforts: u32,
}
impl Journey {
    pub fn m(&self) -> f32 {
        self.distance as f32 * 0.001
    }
    pub fn x(&self) -> f32 {
        self.lane as f32 * 0.001
    }
    pub fn next(&self) -> Option<&'static Stop> {
        STOPS.get(self.stage)
    }
    pub fn ready(&self) -> bool {
        self.next()
            .is_some_and(|s| s.0 * 1000 - self.distance <= 2100)
    }
    pub fn riding(&self) -> bool {
        self.stage == 3 && self.distance < 425000
    }
    pub fn swimming(&self) -> bool {
        (609000..671000).contains(&self.distance)
    }
    pub fn climbing(&self) -> bool {
        (1060000..1110000).contains(&self.distance)
    }
    pub fn pilot(&self) -> Input {
        let goal = self.next().filter(|_| self.ready());
        let target = if self.climbing() || self.riding() {
            0
        } else {
            let n = ((self.distance + 19000) / 40000).max(1);
            if (n * 40000 - self.distance).abs() < 15000 {
                lane_for(n)
            } else {
                0
            }
        };
        Input {
            forward: 1,
            side: (target - self.lane).signum(),
            action: goal.map_or(0, |s| s.1.key()),
            fast: false,
        }
    }
    pub fn save(&self, path: &Path) -> Result<()> {
        Ok(save::publish(
            path,
            &Checkpoint {
                game: "long-road".into(),
                version: 1,
                data: self,
            },
        )?)
    }
    pub fn read(path: &Path) -> Result<Self> {
        let state: Self = save::read(path, "long-road", &[], 65536).map_err(Error::msg)?;
        ensure!(
            state.stage <= STOPS.len()
                && (0..=END * 1000).contains(&state.distance)
                && (-2750..=2750).contains(&state.lane)
                && state.delay <= 60
                && state.cart_ticks < 4800
                && state.tick < 1_000_000_000
                && (0..=150_000_000_000).contains(&state.stride)
                && state
                    .ground
                    .iter()
                    .flatten()
                    .all(|v| (0.0..=2000.).contains(v))
                && state.next().is_none_or(|s| state.distance <= s.0 * 1000)
                && (state.stage == 0 || state.distance >= STOPS[state.stage - 1].0 * 1000 - 2100)
                && (state.stage != 3 || state.distance >= 170000)
                && (!state.riding() || state.cart_ticks < 4600),
            "invalid road checkpoint"
        );
        Ok(state)
    }
    pub fn weather(&self, i: usize) -> (Weather, f32) {
        let wave = 0.5 + 0.5 * ((self.tick % 10800) as f32 * 0.0017).sin();
        let (kind, rate, temp, cloud) = match i {
            1 | 2 | 3 => (Fall::Rain, 7. + 14. * wave, 10., 0.78),
            5 | 6 => (Fall::Snow, 5. + 9. * wave, -7., 0.66),
            7 => (Fall::Drizzle, 1., 3., 0.43),
            _ => (Fall::Dry, 0., 15., 0.15),
        };
        (
            Weather {
                cloud,
                fog: 0.05 + cloud * 0.18,
                rate_mm_h: rate,
                kind,
                wind: vec2(0.7 + wave, 0.25),
            },
            temp,
        )
    }
    fn climate(&mut self) {
        // All districts keep aging when their mesh pages leave the cache.
        for i in 0..8 {
            let (s, t) = self.weather(i);
            let [water, ice] = self.ground[i];
            let mut c = Climate {
                water,
                ice,
                flash: 0.,
            };
            c.advance(s, t, 7.).expect("bounded weather");
            self.ground[i] = [c.water, c.ice]
        }
    }
}
pub fn lane_for(n: i32) -> i32 {
    if n % 2 == 0 { 1500 } else { -1500 }
}
pub fn collectible(n: i32) -> bool {
    (1..=46).contains(&n) && !(5..=10).contains(&n) && !(26..=28).contains(&n)
}
struct Cart {
    world: World,
    vehicle: Vehicle,
}
impl Cart {
    fn new() -> Result<Self> {
        let mut w = World::default();
        for (id, mode, position, size) in [
            ("rail", Mode::Fixed, [0., -0.5, -130.], [12., 1., 300.]),
            ("cart", Mode::Dynamic, [0., 0.78, 0.], [1.6, 0.44, 2.6]),
        ] {
            w.insert(&Body {
                id: id.into(),
                shape: Shape::Box { size },
                mode,
                position,
                velocity: [0.; 3],
                yaw_deg: 0.,
                roll_deg: 0.,
                sensor: false,
                layers: Layers::default(),
                continuous: true,
                restitution: 0.,
            })
            .map_err(Error::msg)?;
        }
        let vehicle = Vehicle::new(&w, "cart", 1.4, 1.95, 0.35, 0.45).map_err(Error::msg)?;
        Ok(Self { world: w, vehicle })
    }
    fn advance(&mut self) -> Result<(i32, f32)> {
        let v = self.world.state("cart").unwrap();
        let speed = (255. + v.position[2]).max(1.).sqrt().min(6.4);
        self.vehicle
            .drive(
                &mut self.world,
                Drive {
                    thrust: ((speed + v.velocity[2]) * 3.).clamp(-5., 5.),
                    ..Default::default()
                },
                Layers::default(),
            )
            .map_err(Error::msg)?;
        self.world.step();
        let s = self.world.state("cart").unwrap();
        Ok((
            170000 - (s.position[2] * 1000.).round() as i32,
            s.position[1],
        ))
    }
}
#[derive(Default)]
pub struct Run {
    pub j: Journey,
    cart: Option<Cart>,
    pub height: f32,
}
impl Run {
    pub fn restore(j: Journey) -> Result<Self> {
        let mut run = Self {
            j,
            ..Default::default()
        };
        if run.j.riding() {
            let mut cart = Cart::new()?;
            let mut d = 170000;
            for _ in 0..run.j.cart_ticks {
                (d, run.height) = cart.advance()?
            }
            ensure!(d == run.j.distance, "cart checkpoint does not match track");
            run.cart = Some(cart);
        }
        Ok(run)
    }
    /// Returns the index of the resolved encounter.
    pub fn step(&mut self, input: Input) -> Result<Option<usize>> {
        let j = &mut self.j;
        j.tick += 1;
        j.since = j.since.saturating_add(1);
        if j.tick % 60 == 0 {
            j.climate()
        }
        if j.delay > 0 {
            j.delay -= 1;
            return Ok(None);
        }
        let Some(stop) = j.next() else {
            return Ok(None);
        };
        if j.ready() && input.action > 0 {
            j.efforts = j.efforts.saturating_add(1);
            if input.action == stop.1.key() {
                j.stage += 1;
                j.since = 0;
                j.delay = 48;
                if stop.1 == Task::Ride {
                    j.distance = stop.0 * 1000;
                }
                if stop.1 == Task::Ride {
                    j.lane = 0;
                    self.cart = Some(Cart::new()?);
                    self.height = 0.78
                }
                return Ok(Some(j.stage - 1));
            }
        }
        let prev = j.distance;
        if j.riding() {
            (j.distance, self.height) = self.cart.as_mut().unwrap().advance()?;
            j.cart_ticks += 1;
            ensure!(j.cart_ticks < 4600, "cart left its track");
            if j.distance >= 425000 {
                j.distance = 425000;
                self.cart = None
            }
        } else {
            let speed = if j.swimming() {
                27
            } else if j.climbing() {
                25
            } else if input.fast {
                79
            } else {
                50
            };
            let lower = if j.stage == 0 {
                0
            } else if j.stage == 3 {
                425000
            } else {
                STOPS[j.stage - 1].0 * 1000 - 2100
            };
            j.distance =
                (j.distance + speed * input.forward.clamp(-1, 1)).clamp(lower, stop.0 * 1000);
            let dir = if j.climbing() {
                -j.lane.signum()
            } else {
                input.side.clamp(-1, 1)
            };
            j.lane = (j.lane + dir * 50).clamp(-2750, 2750);
            j.stride += i64::from((j.distance - prev).abs());
            let n = (j.distance + 20000) / 40000;
            if collectible(n)
                && (j.distance - n * 40000).abs() < 800
                && (j.lane - lane_for(n)).abs() < 800
            {
                j.flecks |= 1 << n
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn journey_and_mid_ride_resume() -> Result<()> {
        let mut r = Run::default();
        let mut duplicate = None;
        let mut stops = vec![];
        for i in 0..40000 {
            let input = r.j.pilot();
            if r.step(input)?.is_some() {
                stops.push(i)
            }
            if let Some(s) = &mut duplicate {
                let s: &mut Run = s;
                s.step(input)?;
                assert_eq!(s.j, r.j)
            }
            if r.j.cart_ticks == 275 && duplicate.is_none() {
                let path =
                    std::env::temp_dir().join(format!("gw-ride-{}.json", std::process::id()));
                r.j.save(&path)?;
                duplicate = Some(Run::restore(Journey::read(&path)?)?);
                std::fs::remove_file(path)?;
            }
            if r.j.next().is_none() {
                break;
            }
        }
        eprintln!(
            "stops {stops:?} cart {} lights {} tick {}",
            r.j.cart_ticks,
            r.j.flecks.count_ones(),
            r.j.tick
        );
        assert!(r.j.tick >= 36000 && r.j.tick < 39500 && r.j.next().is_none());
        assert!(r.j.ground[6][1] > 1. && r.j.ground[2][0] > 1.);
        assert!(r.j.flecks.count_ones() >= 34);
        Ok(())
    }
    #[test]
    fn wrong_spell_and_blocked_path() -> Result<()> {
        let mut r = Run::default();
        for _ in 0..500 {
            r.step(Input {
                forward: 1,
                action: 1,
                ..Default::default()
            })?;
        }
        assert_eq!(r.j.distance, 12000);
        assert_eq!(r.j.stage, 0);
        Ok(())
    }
}
