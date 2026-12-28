//! Predictive steering on a horizontal plane. Gather nearby disks from the
//! same simulation snapshot, excluding the caller, and replan every tick.
use super::Failure;
use glam::Vec2;

#[derive(Clone, Copy, Debug)]
pub struct Disk {
    pub center: Vec2,
    pub radius: f32,
    pub velocity: Vec2,
}

/// Choose a velocity close to the desired one, capped at its speed. Tests
/// continuous relative motion for the whole horizon, assuming neighbors
/// maintain velocity. For existing overlaps require immediate separation
/// motion. The caller checks the swept segment against static geometry
/// (e.g. Navigator::clear). None means even waiting failed the sampled search.
pub fn steer(
    agent: Disk,
    neighbors: &[Disk],
    horizon: f32,
    clear: impl Fn(Vec2, Vec2) -> bool,
) -> Result<Option<Vec2>, Failure> {
    let valid = |d: &Disk| {
        d.center.is_finite() && d.velocity.is_finite() && d.radius.is_finite() && d.radius > 0.
    };
    if !valid(&agent) || !horizon.is_finite() || horizon <= 0. || !neighbors.iter().all(valid) {
        return Err(Failure::Invalid);
    }
    let preferred = agent.velocity;
    let safe = |v: Vec2| {
        let end = agent.center + v * horizon;
        end.is_finite()
            && neighbors.iter().all(|other| {
                let p = other.center.as_dvec2() - agent.center.as_dvec2();
                let dv = v.as_dvec2() - other.velocity.as_dvec2();
                let limit = (f64::from(agent.radius) + f64::from(other.radius)).powi(2);
                if p.length_squared() < limit {
                    return p.dot(dv) < 0. || (p == glam::DVec2::ZERO && dv != glam::DVec2::ZERO);
                }
                let t = if dv == glam::DVec2::ZERO {
                    0.
                } else {
                    (p.dot(dv) / dv.length_squared()).clamp(0., horizon.into())
                };
                (p - dv * t).length_squared() >= limit
            })
            && clear(agent.center, end)
    };
    if safe(preferred) {
        return Ok(Some(preferred));
    }
    if preferred == Vec2::ZERO {
        return Ok(None);
    }
    let mut best = None;
    let mut cost = f64::INFINITY;
    // Prefer the same local side in a symmetric head-on encounter.
    for i in 0..=24 {
        let angle = (i as f32 * 7.5).to_radians();
        for sign in [-1., 1.] {
            if sign > 0. && (i == 0 || i == 24) {
                continue;
            }
            let heading = Vec2::from_angle(sign * angle).rotate(preferred);
            for scale in [1., 0.75, 0.5, 0.25] {
                let v = heading * scale;
                let error = v.as_dvec2().distance_squared(preferred.as_dvec2());
                if error < cost && safe(v) {
                    best = Some(v);
                    cost = error;
                }
            }
        }
    }
    if preferred.as_dvec2().length_squared() < cost && safe(Vec2::ZERO) {
        return Ok(Some(Vec2::ZERO));
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn disk(center: Vec2, velocity: Vec2) -> Disk {
        Disk {
            center,
            velocity,
            radius: 0.4,
        }
    }
    #[test]
    fn crossing_between_endpoints_and_blocked_detour() {
        let a = disk(Vec2::ZERO, Vec2::X * 4.);
        let b = disk(Vec2::new(2., -2.), Vec2::Y * 4.);
        let v = steer(a, &[b], 1., |_, _| true).unwrap().unwrap();
        assert_ne!(v, a.velocity);
        for i in 0..=100 {
            let t = i as f32 / 100.;
            assert!((v * t).distance(b.center + b.velocity * t) >= 0.8);
        }
        assert_eq!(steer(a, &[b], 1., |p, q| p == q), Ok(Some(Vec2::ZERO)));
        assert_eq!(steer(a, &[b], 1., |_, _| false), Ok(None));
    }

    #[test]
    fn symmetric_walkers_pass_without_contact() {
        let mut a = disk(-Vec2::X * 2., Vec2::X);
        let mut b = disk(-a.center, -a.velocity);
        for _ in 0..100 {
            let va = steer(a, &[b], 2., |_, _| true).unwrap().unwrap();
            let vb = steer(b, &[a], 2., |_, _| true).unwrap().unwrap();
            a.center += va * 0.05;
            b.center += vb * 0.05;
            assert!(a.center.distance(b.center) >= 0.8);
        }
        assert!(a.center.x > 2. && b.center.x < -2.);
    }

    #[test]
    fn separating_and_invalid_input() {
        let a = disk(Vec2::ZERO, Vec2::X);
        let b = disk(-Vec2::X * 0.3, Vec2::ZERO);
        assert_eq!(steer(a, &[b], 1., |_, _| true), Ok(Some(Vec2::X)));
        assert_eq!(steer(a, &[b], f32::NAN, |_, _| true), Err(Failure::Invalid));
    }
}

/// Plan in priority order. Reserve stationary space for everyone yet to move,
/// then use the accepted velocities for those already planned.
pub fn crowd(
    agents: &[Disk],
    obstacles: &[Disk],
    horizon: f32,
    clear: impl Fn(usize, Vec2, Vec2) -> bool,
) -> Result<Vec<Vec2>, Failure> {
    let mut plans = vec![Vec2::ZERO; agents.len()];
    let mut neighbors = Vec::with_capacity(agents.len() + obstacles.len());
    for (i, &agent) in agents.iter().enumerate() {
        neighbors.clear();
        neighbors.extend_from_slice(obstacles);
        neighbors.extend(
            agents
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(j, d)| Disk {
                    velocity: plans[j],
                    ..*d
                }),
        );
        plans[i] =
            steer(agent, &neighbors, horizon, |a, b| clear(i, a, b))?.ok_or(Failure::Blocked)?;
    }
    Ok(plans)
}
#[test]
fn coordinated_head_on_plans_keep_clearance() {
    let agents = [-1., 1.].map(|x| Disk {
        center: Vec2::X * x,
        velocity: Vec2::X * (-2. * x),
        radius: 0.25,
    });
    let plan = crowd(&agents, &[], 1., |_, _, _| true).unwrap();
    for i in 0..=100 {
        let t = i as f32 / 100.;
        assert!(
            (agents[0].center + plan[0] * t).distance(agents[1].center + plan[1] * t) >= 0.4999
        );
    }
}
