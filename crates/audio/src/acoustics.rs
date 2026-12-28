//! Portal acoustics in metres. Solve outside the mixer, then apply a path
//! to any point voice or environmental loop. Bands are low, mid and high.
use super::*;
type Point = [f32; 3];
#[derive(Clone, Copy, Debug)]
pub struct Material {
    pub absorption: Point,
    pub transmission: Point,
}
pub const STONE: Material = Material {
    absorption: [0.02, 0.04, 0.06],
    transmission: [0.06, 0.016, 0.003],
};
pub const WOOD: Material = Material {
    absorption: [0.14, 0.1, 0.12],
    transmission: [0.27, 0.09, 0.025],
};
pub const DRAPE: Material = Material {
    absorption: [0.12, 0.54, 0.76],
    transmission: [0.88, 0.55, 0.3],
};
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub size: Point,
    pub walls: Material,
    pub floor: Material,
    pub ceiling: Material,
}
#[derive(Clone, Copy, Debug)]
pub struct Door {
    pub rooms: [usize; 2],
    pub center: Point,
    pub open: f32,
    pub panel: Material,
}
#[derive(Clone, Copy, Debug)]
pub struct Path {
    pub apparent: Point,
    pub metres: f32,
    pub bands: Point,
    pub rt60: Point,
}
fn finite(p: Point) -> bool {
    p.iter().all(|v| v.is_finite())
}
fn unit(p: Point) -> bool {
    p.iter().all(|v| (0.0..=1.).contains(v))
}
fn dist(a: Point, b: Point) -> f32 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f32>()
        .sqrt()
}
impl Room {
    pub fn rt60(&self) -> Option<Point> {
        let [x, y, z] = self.size;
        if !finite(self.size)
            || self.size.iter().any(|v| *v <= 0.)
            || [self.walls, self.floor, self.ceiling]
                .iter()
                .any(|m| !unit(m.absorption))
        {
            return None;
        }
        let t = std::array::from_fn(|i| {
            let area = 2. * (x + z) * y * self.walls.absorption[i]
                + x * z * (self.floor.absorption[i] + self.ceiling.absorption[i]);
            (0.161 * x * y * z / area.max(0.001)).clamp(0.04, 8.)
        });
        finite(t).then_some(t)
    }
}
/// Dijkstra over directed door arrivals. Each edge includes air travel
/// plus the mid-band panel loss. The last aperture sets the apparent source.
pub fn propagate(
    rooms: &[Room],
    doors: &[Door],
    from: (usize, Point),
    to: (usize, Point),
    obstructions: &[Material],
) -> Option<Path> {
    if !finite(from.1)
        || !finite(to.1)
        || from.0 >= rooms.len()
        || doors.iter().any(|d| {
            d.rooms.iter().any(|i| *i >= rooms.len())
                || !finite(d.center)
                || !(0.0..=1.).contains(&d.open)
                || !unit(d.panel.transmission)
        })
        || obstructions.iter().any(|m| !unit(m.transmission))
    {
        return None;
    }
    let rt60 = rooms.get(to.0)?.rt60()?;
    let start = Path {
        apparent: from.1,
        metres: 0.,
        bands: [1.; 3],
        rt60,
    };
    let mut entries = vec![(f32::INFINITY, 0, start, false); doors.len() * 2 + 1];
    entries[0] = (0., from.0, start, false);
    let mut best = None;
    let mut cost = f32::INFINITY;
    while let Some(i) = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.3 && e.0 < cost)
        .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
        .map(|(i, _)| i)
    {
        let (g, room, p, _) = entries[i];
        entries[i].3 = true;
        if room == to.0 {
            let d = dist(p.apparent, to.1);
            if g + d < cost {
                cost = g + d;
                best = Some(Path {
                    metres: p.metres + d,
                    ..p
                })
            }
            continue;
        }
        for (j, d) in doors.iter().enumerate() {
            let Some(side) = d.rooms.iter().position(|&r| r == room) else {
                continue;
            };
            let index = 1 + 2 * j + side;
            let travel = dist(p.apparent, d.center);
            let transmission = d.panel.transmission.map(|x| x + (1. - x) * d.open.sqrt());
            let score = g + travel - 8. * transmission[1].ln();
            if score < entries[index].0 {
                let bands = std::array::from_fn(|b| p.bands[b] * transmission[b]);
                entries[index] = (
                    score,
                    d.rooms[1 - side],
                    Path {
                        apparent: d.center,
                        metres: p.metres + travel,
                        bands,
                        rt60,
                    },
                    false,
                );
            }
        }
    }
    let mut p = best?;
    for m in obstructions {
        for (x, y) in p.bands.iter_mut().zip(m.transmission) {
            *x *= y
        }
    }
    for (x, k) in p.bands.iter_mut().zip([0.0001, 0.0006, 0.003]) {
        *x *= (-k * p.metres).exp()
    }
    Some(p)
}
pub(super) struct Filter {
    delay: u64,
    gain: [Ramp; 3],
    low: f32,
    mid: f32,
}
impl Filter {
    pub(super) fn waiting(&mut self) -> bool {
        if self.delay == 0 {
            return false;
        }
        self.delay -= 1;
        true
    }
    pub(super) fn process(&mut self, sample: f32) -> f32 {
        self.low += 0.032 * (sample - self.low);
        self.mid += 0.325 * (sample - self.mid);
        let [lo, mid, hi] = self.gain.each_mut().map(Ramp::tick);
        self.low * lo + (self.mid - self.low) * mid + (sample - self.mid) * hi
    }
}
impl Mixer {
    /// Set arrival delay on first attachment only. Re-routing preserves phase.
    /// A disconnected path is silent. The listener's room sets the shared tail.
    pub fn route(&mut self, id: VoiceId, path: Option<Path>, fade: Duration) -> bool {
        let Some(p) = path else {
            return self.stop_voice(id, fade);
        };
        if !unit(p.bands)
            || !finite(p.rt60)
            || p.rt60.iter().any(|v| *v <= 0.)
            || !p.metres.is_finite()
            || p.metres < 0.
            || !finite(p.apparent)
        {
            return false;
        }
        let listener = self.listener.position;
        let d = dist(listener, p.apparent);
        let extra = (d.max(1.) / p.metres.max(1.)).min(1.);
        let Some(s) = self.voice(id).and_then(|v| v.spatial.as_mut()) else {
            return false;
        };
        let first = s.path.is_none();
        let f = s.path.get_or_insert_with(|| Filter {
            delay: (p.metres / 343. * RATE as f32).round() as u64,
            gain: Default::default(),
            low: 0.,
            mid: 0.,
        });
        for (band, g) in f.gain.iter_mut().zip(p.bands) {
            band.set(g * extra, if first { Duration::ZERO } else { fade })
        }
        let decay = 10f32.powf(-3. * 0.035 / p.rt60[1]);
        self.zones(
            &[Zone {
                center: listener,
                radius: 1.,
                blend: 0.1,
                send: (p.rt60[1] * 0.21).min(0.65),
                decay: decay / 0.96,
            }],
            fade,
        );
        self.move_emitter(id, p.apparent, fade)
    }
}
#[test]
fn a_door_changes_timbre_and_arrival_time() {
    let room = Room {
        size: [6., 3., 8.],
        walls: STONE,
        floor: WOOD,
        ceiling: STONE,
    };
    let soft = Room {
        walls: DRAPE,
        ..room
    };
    assert!(room.rt60().unwrap()[2] > soft.rt60().unwrap()[2]);
    let mut door = Door {
        rooms: [0, 1],
        center: [3., 0., 0.],
        open: 1.,
        panel: WOOD,
    };
    let solve = |door| {
        propagate(
            &[room, soft],
            &[door],
            (0, [6.86, 0., 0.]),
            (1, [0.; 3]),
            &[],
        )
        .unwrap()
    };
    let p = solve(door);
    door.open = 0.;
    let closed = solve(door);
    assert!(closed.bands[0] > closed.bands[2] * 5. && closed.bands[1] < p.bands[1]);
    let mut m = Mixer::default();
    let c = Clip::pcm(
        [8000i16; 2]
            .into_iter()
            .flat_map(i16::to_le_bytes)
            .collect(),
    )
    .unwrap();
    let v = m
        .play_at(
            Bus::Effects,
            &c,
            1.,
            Emitter {
                position: [0.; 3],
                near: 1.,
                far: 30.,
            },
        )
        .unwrap();
    assert!(m.route(v, Some(p), Duration::ZERO));
    let mut pcm = [[0; 2]; 970];
    m.render(&mut pcm);
    assert!(pcm[..960].iter().all(|p| *p == [0, 0]));
    assert!(pcm[960][1] > 100 && pcm[960][0] == 0);
}
