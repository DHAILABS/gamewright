//! Combat runs independently of visibility, sound, effect admission and capture rate.
use glam::{Vec3, vec3};
pub const HZ: u32 = 120;
pub const SECONDS: u32 = 28;
pub const COUNT: usize = 32;
pub const WIND: u32 = 110;
pub const AIR: u32 = 112;
pub const HOLD: u32 = 146;
pub const WALL: u32 = 315;
pub const NOVA: u32 = 2760;
pub fn smooth(t: f32) -> f32 {
    let f = t.clamp(0., 1.);
    f * f * (3. - 2. * f)
}
pub fn side(i: usize) -> f32 {
    if i < 16 { 1. } else { -1. }
}
pub fn tint(i: usize) -> Vec3 {
    if i < 16 {
        vec3(0.09, 1.8, 3.8)
    } else {
        vec3(4., 0.53, 0.075)
    }
}
fn node(x: f32, z: f32) -> f32 {
    0.14 * (x * 0.91 + z * 0.21).sin()
        + 0.11 * (z * 1.24 - x * 0.25).cos()
        + 0.036 * (x * 2. + z).sin()
        + 0.004 * (x * x + z * z).min(300.)
}
// Half-metre grid, same diagonal as the renderer.
pub fn floor(x: f32, z: f32) -> f32 {
    let (a, b) = ((x * 2.).floor() * 0.5, (z * 2.).floor() * 0.5);
    let (u, v) = ((x - a) * 2., (z - b) * 2.);
    if u + v <= 1. {
        node(a, b) * (1. - u - v) + u * node(a + 0.5, b) + v * node(a, b + 0.5)
    } else {
        node(a + 0.5, b + 0.5) * (u + v - 1.)
            + (1. - u) * node(a, b + 0.5)
            + (1. - v) * node(a + 0.5, b)
    }
}
pub fn at(x: f32, z: f32) -> Vec3 {
    vec3(x, floor(x, z), z)
}
pub fn home(i: usize) -> Vec3 {
    let k = i % 16;
    if k == 0 {
        return at(0., side(i) * 2.05);
    }
    let row = (k - 1) / 5;
    let col = ((k - 1) % 5) as f32 - 2.;
    at(
        col * 2.85 + 0.56 * (row % 2) as f32,
        side(i) * (4.15 + row as f32 * 2.37 + 0.22 * col.abs()),
    )
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spell {
    Shot,
    Beam,
    Ward,
    Mend,
    Wave,
}
use Spell::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub who: usize,
    pub to: usize,
    pub when: u32,
    pub spell: Spell,
}
impl Order {
    pub fn end(self) -> u32 {
        self.when
            + match self.spell {
                Shot => AIR,
                Beam => HOLD,
                _ => 0,
            }
    }
}
fn script() -> Vec<Order> {
    let mut orders = vec![];
    let mut add = |who, to, when, spell| {
        orders.push(Order {
            who,
            to,
            when,
            spell,
        })
    };
    // Opening duel. The first hit breaks the opposing captain's invocation.
    add(0, 16, 528, Shot);
    add(16, 0, 692, Beam);
    add(16, 0, 853, Shot);
    for i in 1..16 {
        add(
            16 + i,
            if i % 4 == 0 { 0 } else { i },
            752 + (i * 13 % 118) as u32,
            Shot,
        );
        add(
            i,
            if i % 3 == 0 { 16 } else { 16 + i },
            828 + (i * 17 % 121) as u32,
            Shot,
        );
    }
    add(0, 0, 847, Ward);
    for i in [2, 4, 8, 11, 15] {
        add(i, i, 632, Ward);
    }
    for i in [17, 19, 21, 25, 27] {
        add(i, i, 550, Ward);
    }
    add(16, 0, 1260, Beam);
    for i in 1..16 {
        let j = if i % 2 == 0 { i } else { i + 16 };
        add(j, j ^ 16, 1168 + (i * 19 % 130) as u32, Beam);
    }
    add(0, 16, 1319, Shot);
    add(3, 0, 1652, Mend);
    for i in [6, 7, 9, 10, 13, 15] {
        add(i, i - 5, 1582 + (i * 25 % 170) as u32, Mend);
    }
    for i in 0..32 {
        let k = i % 16;
        let target = 1 + (k * 7 + 2) % 15;
        add(
            i,
            if i < 16 { target + 16 } else { target },
            1915 + (i * 31 % 117) as u32,
            if k % 4 == 1 { Beam } else { Shot },
        );
    }
    // A concentrated salvo. The last standing ward absorbs the volley.
    for i in 16..32 {
        add(i, 0, 2330 + (i * 29 % 112) as u32, Shot);
    }
    add(0, 0, 2424, Ward);
    add(0, 16, NOVA, Wave);
    orders.sort_by_key(|o| o.when);
    orders
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Wind(Order),
    Release(Order),
    Break(Order),
    Hit(Order, bool),
    Step(usize),
    Pulse(usize),
}
#[derive(Clone, Copy, Debug)]
pub struct Fighter {
    pub order: Option<Order>,
    pub interrupted: Option<(Order, u32)>,
    pub hit: Option<u32>,
    pub ward_until: u32,
    pub hp: u32,
    pub turn: usize,
    pub face: Vec3,
}
pub struct Battle {
    pub units: [Fighter; COUNT],
    orders: Vec<Order>,
    flights: Vec<Order>,
    pub tick: u32,
    pub events: Vec<Event>,
    pub resolved: u32,
    pub interrupted: u32,
    pub blocked: u32,
    pub healed: u32,
    pub launched: u32,
    pub fallen: u32,
    pulse: Option<u32>,
}
impl Battle {
    pub fn new() -> Self {
        Self {
            units: std::array::from_fn(|i| Fighter {
                order: None,
                interrupted: None,
                hit: None,
                ward_until: 0,
                hp: 100,
                turn: i ^ 16,
                face: Vec3::NEG_Z * side(i),
            }),
            orders: script(),
            flights: vec![],
            tick: 0,
            events: vec![],
            resolved: 0,
            interrupted: 0,
            blocked: 0,
            healed: 0,
            launched: 0,
            fallen: 0,
            pulse: None,
        }
    }
    fn strike(&mut self, i: usize, damage: u32) {
        let u = &mut self.units[i];
        u.hit = Some(self.tick);
        u.hp = u.hp.saturating_sub(damage);
        if u.hp == 0 {
            self.fallen += 1;
        }
        if let Some(o) = u.order
            && self.tick < o.when
        {
            self.events.push(Event::Break(o));
            u.interrupted = Some((o, self.tick));
            u.order = None;
            self.interrupted += 1;
        }
    }
    pub fn step(&mut self) {
        self.tick += 1;
        let t = self.tick;
        self.events.clear();
        for i in 0..COUNT {
            let u = &mut self.units[i];
            let step = t.saturating_sub((i * 7 % 28) as u32);
            if step > 0 && step <= 312 && step.is_multiple_of(52) {
                self.events.push(Event::Step(i));
            }
            if u.order
                .is_some_and(|o| t > o.when + if o.spell == Beam { HOLD + 50 } else { 74 })
            {
                u.order = None;
            }
        }
        for &o in self.orders.iter().filter(|o| o.when == t + WIND) {
            let u = &mut self.units[o.who];
            if u.hp == 0 {
                continue;
            }
            assert!(u.order.is_none(), "overlapping choreography {o:?}");
            u.turn = if o.who == o.to { o.who ^ 16 } else { o.to };
            u.interrupted = None;
            u.order = Some(o);
            self.events.push(Event::Wind(o));
        }
        for (i, u) in self.units.iter_mut().enumerate() {
            let want = (home(u.turn) - home(i)).with_y(0.).normalize();
            u.face = u.face.lerp(want, 0.055).normalize();
            if let Some(o) = u.order
                && o.when == t
            {
                self.events.push(Event::Release(o));
                match o.spell {
                    Ward => u.ward_until = t + WALL,
                    Mend => {
                        self.healed += 1;
                    }
                    Shot | Beam => {
                        self.flights.push(o);
                        self.launched += 1;
                    }
                    Wave => self.pulse = Some(t),
                }
            }
        }
        for e in &self.events {
            if let Event::Release(Order {
                spell: Mend, to, ..
            }) = *e
            {
                let u = &mut self.units[to];
                u.hp = (u.hp + 28).min(100);
            }
        }
        let mut j = 0;
        while j < self.flights.len() {
            let o = self.flights[j];
            if o.end() == t {
                self.flights.remove(j);
                self.resolved += 1;
                let blocked = self.units[o.to].ward_until > t;
                self.events.push(Event::Hit(o, blocked));
                if blocked {
                    self.blocked += 1;
                } else {
                    self.strike(o.to, if o.spell == Beam { 24 } else { 10 });
                }
            } else {
                j += 1;
            }
        }
        for i in 16..32 {
            if self
                .pulse
                .is_some_and(|start| t == start + ((home(i) - home(0)).length() * 11.) as u32)
            {
                self.strike(i, 100);
                self.events.push(Event::Pulse(i));
            }
        }
    }
}
pub fn shield(i: usize) -> Vec3 {
    home(i) + Vec3::Y * 1.12 + Vec3::NEG_Z * side(i) * 0.87
}
pub fn contact_point(b: &Battle, o: Order) -> Vec3 {
    let target = o.to;
    if b.tick < b.units[target].ward_until {
        let origin = home(o.who);
        shield(target)
            + vec3(
                (origin.x - home(target).x).clamp(-6., 6.) * 0.084,
                0.35 * (o.who as f32 * 2.4).sin() + 0.13,
                0.,
            )
    } else {
        super::pose::Pose::sample(b, target).heart()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ledger() {
        let mut b = Battle::new();
        let mut cancelled = vec![];
        let mut hits = vec![];
        let mut released = [false; 32];
        for _ in 0..SECONDS * HZ {
            b.step();
            for e in &b.events {
                match *e {
                    Event::Release(o) => released[o.who] = true,
                    Event::Break(o) => cancelled.push(o),
                    Event::Hit(o, _) => {
                        assert!(!cancelled.contains(&o) && !hits.contains(&o));
                        hits.push(o)
                    }
                    _ => {}
                }
            }
        }
        assert!(released.iter().all(|x| *x));
        assert_eq!(b.launched, b.resolved);
        assert!(b.interrupted > 0 && b.blocked >= 16 && b.healed > 0);
        assert_eq!(b.fallen, 16);
        assert!(b.units[..16].iter().all(|u| u.hp > 0));
    }
}
