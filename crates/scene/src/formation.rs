//! Deterministic, presentation-only spacing at shared destinations. Reserve
//! fixed stops first, place waiting agents in stable identity order and
//! resolve approaching walkers against the result.
use glam::Vec2;
#[derive(Default)]
pub struct Spots {
    taken: Vec<Vec2>,
}
impl Spots {
    pub fn reserve(&mut self, point: Vec2) {
        if point.is_finite() {
            self.taken.push(point);
        }
    }
    /// Try the target, then up to four rings. Callers check the whole path
    /// from target to candidate, including walls and terrain restrictions.
    pub fn place(
        &mut self,
        target: Vec2,
        spacing: f32,
        clear: impl Fn(Vec2) -> bool,
    ) -> Option<Vec2> {
        if !target.is_finite() || !spacing.is_finite() || spacing <= 0. {
            return None;
        }
        let open = |q: Vec2| {
            q.is_finite()
                && self
                    .taken
                    .iter()
                    .all(|p| p.distance_squared(q) >= spacing * spacing)
                && clear(q)
        };
        let mut probes = std::iter::once(target).chain((1..=4).flat_map(|i| {
            let count = i * 6;
            (0..count).map(move |j| {
                let angle = std::f32::consts::TAU * j as f32 / count as f32;
                target + Vec2::from_angle(angle) * (spacing * 1.002 * i as f32)
            })
        }));
        let chosen = probes.find(|&q| open(q))?;
        self.reserve(chosen);
        Some(chosen)
    }
}
#[test]
fn shared_destination_avoids_other_actors_and_walls() {
    let mut spots = Spots::default();
    spots.reserve(Vec2::X);
    let mut all = vec![Vec2::X];
    for _ in 0..12 {
        let p = spots.place(Vec2::ZERO, 0.7, |p| p.x >= 0.).unwrap();
        assert!(p.x >= 0.);
        assert!(all.iter().all(|a| a.distance(p) >= 0.7));
        all.push(p);
    }
    assert_eq!(spots.place(Vec2::ZERO, 0.7, |_| false), None);
    assert_eq!(spots.place(Vec2::NAN, 0.7, |_| true), None);
}

/// One presentation sample in metres and metres per second. A zero velocity
/// anchors seats, work stops and other fixed actors.
#[derive(Debug, Clone, Copy)]
pub struct Walker {
    pub position: Vec2,
    pub velocity: Vec2,
}

/// Derive lateral offsets from the closest approach of short straight
/// trajectories. Uses a stable input order and absolute samples, so a replay
/// or late observer does not need to integrate the full history. Bounded to
/// one spacing from each source. A blocked pair keeps the original positions.
pub fn passing(walkers: &[Walker], spacing: f32, clear: impl Fn(Vec2, Vec2) -> bool) -> Vec<Vec2> {
    passing_with_limit(walkers, spacing, spacing, clear)
}

/// Use a larger lateral corridor for dense crossings. Only the visual
/// position changes. Each candidate must pass the caller's sweep from the
/// authoritative point. An infeasible group may still overlap.
pub fn passing_with_limit(
    walkers: &[Walker],
    spacing: f32,
    limit: f32,
    mut clear: impl FnMut(Vec2, Vec2) -> bool,
) -> Vec<Vec2> {
    let mut result: Vec<_> = walkers.iter().map(|w| w.position).collect();
    if !spacing.is_finite() || spacing <= 0. || !limit.is_finite() || limit <= 0. {
        return result;
    }
    let valid = |w: Walker| w.position.is_finite() && w.velocity.is_finite();
    let mut contacts = Vec::new();
    for (i, &a) in walkers.iter().enumerate() {
        if !valid(a) {
            continue;
        }
        for (j, &b) in walkers.iter().enumerate().skip(i + 1) {
            if !valid(b) || a.position.distance_squared(b.position) > 5. * spacing * spacing {
                continue;
            }
            let mobile_a = a.velocity.length_squared() > 1e-6;
            let mobile_b = b.velocity.length_squared() > 1e-6;
            if !mobile_a && !mobile_b {
                continue;
            }
            let difference = a.position - b.position;
            let relative = a.velocity - b.velocity;
            let (axis, along) = if relative.length_squared() > 1e-6 {
                let travel = relative.normalize();
                let normal = travel.perp();
                let axis = if difference.dot(normal) < -1e-4 {
                    -normal
                } else {
                    normal
                };
                (axis, difference.dot(travel))
            } else {
                // Same speed and direction. Separate coincident lanes in ID order.
                (
                    difference
                        .try_normalize()
                        .unwrap_or_else(|| a.velocity.normalize_or_zero().perp()),
                    0.,
                )
            };
            let u = along / (2. * spacing);
            let envelope = (1. - u * u).max(0.).powi(2);
            if envelope <= 0. {
                continue;
            }
            let need = (spacing - difference.dot(axis)) * envelope;
            if need > 0. && need.is_finite() && axis.is_finite() {
                contacts.push((i, j, axis, need));
            }
        }
    }
    if contacts.is_empty() {
        return result;
    }
    let mut mobile: Vec<_> = walkers
        .iter()
        .map(|w| valid(*w) && w.velocity.length_squared() > 1e-6)
        .collect();
    let mut shifts = vec![Vec2::ZERO; walkers.len()];
    // Accumulate independent pair corrections before moving any agent.
    // A single contact resolves exactly. Damping keeps several simultaneous
    // neighbours from pushing a walker too far in the same direction.
    let gain = if contacts.len() == 1 { 1. } else { 0.5 };
    for _ in 0..3 {
        for (point, w) in result.iter_mut().zip(walkers) {
            *point = w.position;
        }
        for _ in 0..96 {
            shifts.fill(Vec2::ZERO);
            for &(i, j, axis, need) in &contacts {
                let share = match (mobile[i], mobile[j]) {
                    (false, false) => continue,
                    (true, true) => 0.5,
                    (true, false) => 1.,
                    (false, true) => 0.,
                };
                let a = result[i] - walkers[i].position;
                let b = result[j] - walkers[j].position;
                let delta = need - (a - b).dot(axis);
                if delta <= spacing * 1e-5 {
                    continue;
                }
                shifts[i] += axis * (delta * share);
                shifts[j] -= axis * (delta * (1. - share));
            }
            let mut changed = false;
            for (i, &shift) in shifts.iter().enumerate() {
                if shift == Vec2::ZERO {
                    continue;
                }
                let p = walkers[i].position;
                let target = p + (result[i] - p + shift * gain).clamp_length_max(limit);
                if target.is_finite() && target != result[i] {
                    result[i] = target;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        // Check terrain once per proposed displacement. Freeze blocked
        // actors and redistribute their share in the next bounded pass.
        let mut blocked = false;
        for (i, p) in result.iter_mut().enumerate() {
            let source = walkers[i].position;
            if mobile[i] && *p != source && !clear(source, *p) {
                *p = source;
                mobile[i] = false;
                blocked = true;
            }
        }
        if !blocked {
            break;
        }
    }
    result
}

#[cfg(test)]
mod passing_tests {
    use super::*;
    fn walker(p: Vec2, v: Vec2) -> Walker {
        Walker {
            position: p,
            velocity: v,
        }
    }
    #[test]
    fn crossing_paths_clear_and_rejoin_at_all_sample_rates() {
        for fps in [24, 60, 144] {
            for heading in [-Vec2::X, Vec2::Y, Vec2::ZERO] {
                let mut previous = None;
                for i in -2 * fps..=2 * fps {
                    let t = i as f32 / fps as f32;
                    let a = walker(Vec2::X * t, Vec2::X);
                    let b = walker(heading * t, heading);
                    let xy = passing(&[a, b], 0.74, |_, _| true);
                    assert!(xy[0].distance(xy[1]) >= 0.7399, "{t}: {xy:?}");
                    if heading == Vec2::ZERO {
                        assert_eq!(xy[1], Vec2::ZERO);
                    }
                    if t.abs() == 2. {
                        assert_eq!(xy, [a.position, b.position]);
                    }
                    if let Some(p) = previous {
                        assert!(xy[0].distance(p) < 1.5 / fps as f32);
                    }
                    previous = Some(xy[0]);
                    let rev = passing(&[b, a], 0.74, |_, _| true);
                    assert_eq!(xy, [rev[1], rev[0]]);
                }
            }
        }
    }
    #[test]
    fn respects_fixed_people_and_blocked_sides() {
        let east = walker(Vec2::ZERO, Vec2::X);
        let west = walker(Vec2::ZERO, -Vec2::X);
        let still = walker(Vec2::ZERO, Vec2::ZERO);
        let pair = [east, west];
        assert_eq!(passing(&pair, 0.8, |_, _| false), [Vec2::ZERO; 2]);
        assert_eq!(
            passing(&pair, 0.8, |_, p| p.y <= 0.),
            [Vec2::ZERO, -0.8 * Vec2::Y]
        );
        assert_eq!(passing(&[still, still], 0.8, |_, _| true), [Vec2::ZERO; 2]);
        let parallel = passing(&[east, east], 0.8, |_, _| true);
        assert_eq!(parallel[0].distance(parallel[1]), 0.8);
    }
}

/// Count pairs whose horizontal separation is below a caller's tolerance.
/// This is presentation diagnostics and does not imply a physics contact.
pub fn overlaps(positions: &[Vec2], minimum: f32) -> usize {
    if !minimum.is_finite() || minimum <= 0. {
        return 0;
    }
    let mut count = 0;
    for (i, p) in positions.iter().enumerate() {
        count += positions[..i]
            .iter()
            .filter(|q| p.distance_squared(**q) < minimum * minimum)
            .count();
    }
    count
}

#[test]
fn simultaneous_crossings_clear_and_rejoin_without_popping() {
    for n in 2..=12 {
        let mut previous = Vec::<Vec2>::new();
        for frame in -120..=120 {
            let t = frame as f32 / 60.;
            let walkers = (0..n)
                .map(|i| {
                    let velocity = Vec2::from_angle(i as f32 * std::f32::consts::TAU / n as f32);
                    Walker {
                        position: velocity * t,
                        velocity,
                    }
                })
                .collect::<Vec<_>>();
            let mut probes = 0;
            let points = passing_with_limit(&walkers, 0.74, 1.48, |_, _| {
                probes += 1;
                true
            });
            assert!(probes <= n);
            assert_eq!(overlaps(&points, 0.739), 0, "{n} walkers at {t}");
            for (p, q) in previous.iter().zip(&points) {
                assert!(p.distance(*q) < 1.3 / 60.);
            }
            previous = points;
        }
    }
}
#[test]
fn narrow_corridor_preserves_walls_and_reports_remaining_overlap() {
    let walkers = [Vec2::X, -Vec2::X, Vec2::ZERO].map(|velocity| Walker {
        velocity,
        position: Vec2::ZERO,
    });
    let mut probes = 0;
    let positions = passing_with_limit(&walkers, 0.74, 1.48, |_, p| {
        probes += 1;
        p.y.abs() < 0.15
    });
    assert!(probes <= 9);
    assert_eq!(positions, [Vec2::ZERO; 3]);
    assert_eq!(overlaps(&positions, 0.739), 3);
}
