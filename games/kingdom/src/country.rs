use crate::game::*;
use anyhow::{Error, Result, ensure};
use gamewright::loading::{Budget, Bytes, Lease};
use glam::{Vec2, Vec3, vec2, vec3};
use gw_assets::{
    queue::{Queue, UploadBudget},
    streaming::Stream,
};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};
use world_viewer::{
    desktop::architecture::Mesh,
    landscape::{Landscape, Scatter},
    renderer::Renderer,
};
type Key = (i32, i32);
pub fn point(p: Vec2) -> Vec3 {
    vec3(p.x, hill(p), -p.y)
}
pub fn road(p: Vec2) -> f32 {
    let mut best = f32::MAX;
    let mut a = vec2(0., -9.);
    for stop in ROUTE {
        let b = stop.pos();
        let d = b - a;
        let projected = a + d * ((p - a).dot(d) / d.length_squared()).clamp(0., 1.);
        best = best.min(projected.distance_squared(p));
        a = b;
    }
    best.sqrt()
}
const POOL: usize = 25 * 500;
struct Page {
    terrain: Vec<[f32; 9]>,
    foliage: Vec<[f32; 8]>,
    trees: Vec<(usize, Vec2, f32)>,
    _lease: Lease,
}
fn page((x, y): Key, budget: &Budget) -> Result<(usize, Page), String> {
    let mut seed = (x as u32).wrapping_mul(310719).wrapping_add(y as u32);
    let mut rand = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 8) as f32 / 16777216.
    };
    let bytes = 441 * 36 + 500 * 32 + 48 * std::mem::size_of::<(usize, Vec2, f32)>();
    let lease = budget
        .reserve(Bytes { cpu: bytes, gpu: 0 })
        .ok_or("page memory bound")?;
    let mut page = Page {
        terrain: Vec::with_capacity(441),
        foliage: Vec::with_capacity(500),
        trees: Vec::with_capacity(48),
        _lease: lease,
    };
    let base = vec2(x as f32, y as f32) * 40.;
    for j in 0..21 {
        for i in 0..21 {
            let p = base + vec2(i as f32, j as f32) * 2.;
            let at = point(p);
            let d = road(p);
            let town = p.abs().max_element() < 43.;
            let tile = if town && (p.x.abs() < 6. || p.y.abs() < 6.) {
                2.
            } else if d < 2.6 {
                5.
            } else if p.x > 194. {
                4.
            } else if p.y < -295. {
                1.
            } else {
                0.
            };
            let tone = if d < 2.6 {
                1.
            } else {
                0.87 + 0.13 * (p.x * 0.23 + p.y * 0.12).sin()
            };
            page.terrain.push([
                at.x,
                at.y - 0.02,
                at.z,
                tone,
                tone,
                if p.x > 190. { 1. } else { 0.88 },
                tile,
                at.x,
                at.z,
            ]);
        }
    }
    for i in 0..500 {
        let p = base + vec2(rand(), rand()) * 40.;
        let q = point(p);
        let d = road(p);
        if d < 2.65 || q.y < -0.01 {
            continue;
        }
        if p.abs().max_element() < 43. && (i < 48 || !free(p) || p.abs().min_element() < 5.) {
            continue;
        }
        if i < 48 && d > 5. && p.y > -284. {
            let kind = if p.x < -80. {
                1
            } else if p.x > 140. {
                2
            } else {
                0
            };
            let size = 0.47 + rand() * 0.99;
            page.trees.push((kind, p, size));
        } else {
            let tint = 0.7 + 0.5 * rand();
            page.foliage.push([
                q.x,
                q.y - 0.05,
                q.z,
                0.56 + rand(),
                rand() * 6.28,
                tint,
                tint,
                0.74,
            ])
        }
    }
    Ok((bytes, page))
}
pub struct Country {
    stream: Stream<Key, Page>,
    last: Option<Key>,
    pub trees: Vec<(usize, Vec2, f32)>,
    pub budget: Budget,
    pub changes: u32,
    _buffers: Lease,
}
impl Country {
    pub fn new(r: &Renderer, s: &mut Landscape) -> Result<Self> {
        let budget = Budget::new(Bytes {
            cpu: 6 << 20,
            gpu: 5 << 20,
        });
        let b = budget.clone();
        let stream = Stream::new(Queue::new(2, move |k| page(k, &b)), 2 << 20);
        let payload = 25 * (441 * 36 + 20 * 20 * 6 * 4);
        let buffers = budget
            .reserve(Bytes {
                cpu: payload + POOL * 96,
                gpu: payload + POOL * 192,
            })
            .ok_or_else(|| Error::msg("terrain buffer budget"))?;
        let mut near = Mesh::default();
        let mut far = Mesh::default();
        for i in 0..3 {
            let p = vec3(0.13 * (i as f32 - 1.), 0., 0.);
            near.turn(
                p,
                3,
                &[(0.09, 0.), (0.01, 0.31 + i as f32 * 0.17)],
                [0.28, 0.52, 0.088],
            );
        }
        near.block(vec3(0.13, 0.66, 0.), Vec3::splat(0.115), [1., 0.65, 0.094]);
        far.turn(Vec3::ZERO, 3, &[(0.22, 0.), (0., 0.64)], [0.24, 0.43, 0.06]);
        s.scatter = Some(Scatter::new(r, [&near.0, &far.0], POOL, 14., 49.).map_err(Error::msg)?);
        Ok(Self {
            stream,
            last: None,
            trees: vec![],
            budget,
            changes: 0,
            _buffers: buffers,
        })
    }
    pub fn sync(&mut self, r: &Renderer, s: &mut Landscape, p: Vec2, dir: Vec2) -> Result<()> {
        let key = ((p.x / 40.).floor() as i32, (p.y / 40.).floor() as i32);
        let changed = self.last != Some(key);
        let lead = if dir.x.abs() > dir.y.abs() {
            (dir.x.signum() as i32, 0)
        } else {
            (0, dir.y.signum() as i32)
        };
        let mut wanted = BTreeSet::new();
        for i in -2..=2 {
            for j in -2..=2 {
                wanted.insert((key.0 + i, key.1 + j));
                if !changed {
                    wanted.insert((key.0 + i + lead.0, key.1 + j + lead.1));
                }
            }
        }
        let start = Instant::now();
        loop {
            let mut uploads = UploadBudget::new(3);
            let result = if changed {
                self.stream.poll(&wanted, &mut uploads)
            } else {
                self.stream.prefetch(&wanted, &mut uploads)
            };
            if let Some((_, e)) = result.failed {
                return Err(Error::msg(e));
            }
            ensure!(result.excess_bytes == 0, "page cache over budget");
            if !changed {
                break;
            }
            if result.ready {
                let mut v = Vec::with_capacity(25 * 441);
                let mut grass = Vec::with_capacity(POOL);
                self.trees.clear();
                for (_, page) in self.stream.visible() {
                    v.extend_from_slice(&page.terrain);
                    grass.extend_from_slice(&page.foliage);
                    self.trees.extend_from_slice(&page.trees)
                }
                s.replace_grid(r, &v, 21).map_err(Error::msg)?;
                s.scatter
                    .as_mut()
                    .unwrap()
                    .replace(r, &grass)
                    .map_err(Error::msg)?;
                self.last = Some(key);
                self.changes += 1;
                break;
            }
            if self
                .last
                .is_some_and(|old| (old.0 - key.0).abs().max((old.1 - key.1).abs()) <= 1)
            {
                break;
            }
            ensure!(
                start.elapsed() < Duration::from_secs(6),
                "timed out preparing terrain"
            );
            std::thread::sleep(Duration::from_millis(1))
        }
        Ok(())
    }
}
#[test]
fn all_edges_match() {
    let budget = Budget::new(Bytes {
        cpu: 200000,
        gpu: 0,
    });
    for x in -10..10 {
        let a = page((x, -2), &budget).unwrap().1;
        let b = page((x + 1, -2), &budget).unwrap().1;
        for j in 0..21 {
            assert_eq!(a.terrain[j * 21 + 20], b.terrain[j * 21])
        }
    }
}
