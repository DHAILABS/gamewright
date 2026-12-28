//! How a stiff thing comes to lie on a body: a bow slung on a back. It is pulled toward the body and
//! turns until it touches above its middle and below it, so there is neither air behind it nor cloth
//! in it, whoever wears it, in whatever clothes and in every pose.
use super::Skin;
use glam::{Affine3A, Mat4, Quat, Vec2, Vec3};

/// Between the places of a thing's side that are known, metres on the thing.
const CELL: f32 = 0.03;

/// The side of a thing that lies on the body: how far it stands out at each place.
/// x goes across, y up and z into the body, from the middle it is worn by.
pub struct Front {
    from: Vec2,
    wide: usize,
    out: Vec<f32>,
}
impl Front {
    pub fn of(corners: &[Vec3]) -> Self {
        let (lo, hi) = corners.iter().fold((Vec2::MAX, Vec2::MIN), |e, p| (e.0.min(p.truncate()), e.1.max(p.truncate())));
        let from = lo - Vec2::splat(1.5 * CELL);
        let size = if corners.is_empty() { Vec2::ZERO } else { (hi - from) / CELL + Vec2::splat(2.5) };
        let (wide, high) = (size.x as usize, size.y as usize);
        let mut out = vec![f32::NEG_INFINITY; wide * high];
        for t in corners.chunks_exact(3) {
            let long = t[0].distance(t[1]).max(t[1].distance(t[2])).max(t[2].distance(t[0]));
            let n = (long / (0.7 * CELL)).ceil().clamp(1., 200.) as usize;
            for (i, j) in (0..=n).flat_map(|i| (0..=n - i).map(move |j| (i, j))) {
                let p = t[0] + (t[1] - t[0]) * (i as f32 / n as f32) + (t[2] - t[0]) * (j as f32 / n as f32);
                let at = (p.truncate() - from) / CELL;
                // A place of the body stands for what is round it, so the thing reaches one place on.
                for (x, y) in (0..9).map(|k| (at.x as usize + k % 3, at.y as usize + k / 3)) {
                    if x > 0 && y > 0 && x <= wide && let Some(o) = out.get_mut((y - 1) * wide + x - 1) {
                        *o = o.max(p.z);
                    }
                }
            }
        }
        Self { from, wide, out }
    }
    fn at(&self, p: Vec2) -> Option<f32> {
        let at = (p - self.from) / CELL;
        if at.x < 0. || at.y < 0. || at.x as usize >= self.wide {
            return None;
        }
        self.out.get(at.y as usize * self.wide + at.x as usize).copied().filter(|o| o.is_finite())
    }
}

/// The places of a dressed body a thing can lie on, each with the bones that move it.
#[derive(Clone, Debug)]
pub struct Surface(Vec<[[f32; 4]; 3]>);
impl Surface {
    /// The outermost places behind: `on` says which joints' skin counts, `within` which places at rest.
    pub fn behind(rig: &Skin, on: impl Fn(&str) -> bool, within: impl Fn(Vec3) -> bool, cell: f32) -> Self {
        let on: Vec<bool> = rig.joint_names().iter().map(|n| on(n)).collect();
        let mut found = std::collections::BTreeMap::<(i32, i32), [[f32; 4]; 3]>::new();
        for v in &rig.vertices {
            let p = Vec3::from_slice(&v[0][..3]);
            let share: f32 = (0..4).filter(|&i| on.get(v[2][i] as usize) == Some(&true)).map(|i| v[3][i]).sum();
            if share <= 0.5 || !within(p) {
                continue;
            }
            let was = found.entry(((p.x / cell).floor() as i32, (p.y / cell).floor() as i32)).or_insert([v[0], v[2], v[3]]);
            if p.z < was[0][2] {
                *was = [v[0], v[2], v[3]];
            }
        }
        Self(found.into_values().collect())
    }
    /// Those places in this pose, as `joint` has them, in the metres of the body at rest.
    fn posed(&self, pose: &[Mat4], joint: usize) -> Option<Vec<Vec3>> {
        let back = Affine3A::from_mat4(*pose.get(joint)?).inverse();
        Some(self.0.iter().map(|[at, bones, weights]| {
            let at = Vec3::from_slice(&at[..3]);
            let sum = (0..4).filter(|&i| weights[i] > 0.)
                .filter_map(|i| Some(pose.get(bones[i] as usize)?.transform_point3(at) * weights[i])).sum::<Vec3>();
            back.transform_point3(sum)
        }).collect())
    }
    /// Where a thing of this `size` lies whose middle is behind `middle` on `joint`, leaning by `roll` in its
    /// own plane: the place of its middle, x across it, y up and z into the body.
    pub fn rest(&self, pose: &[Mat4], joint: usize, middle: Vec3, front: &Front, size: Vec3, roll: f32) -> Option<Affine3A> {
        /// No steeper than this in one step, as a slope.
        const STEEP: f32 = 1.;
        let places = self.posed(pose, joint)?;
        let lean = Quat::from_rotation_z(roll);
        // How far out each place holds the thing's middle, and how high above it that is.
        let held = |turn: Quat| -> Vec<(f32, f32)> {
            places.iter().filter_map(|p| {
                let p = turn.inverse() * (*p - middle);
                let on = lean.inverse() * p.with_z(0.);
                Some((front.at(on.truncate() / size.truncate())? * size.z - p.z, p.y))
            }).collect()
        };
        let out = |held: &[(f32, f32)], slope: f32| held.iter().map(|(out, y)| out - slope * y).fold(f32::NEG_INFINITY, f32::max);
        let mut turn = Quat::IDENTITY;
        // What it covers changes as it turns.
        for _ in 0..3 {
            let held = held(turn);
            let (mut lo, mut hi) = (-STEEP, STEEP);
            for _ in 0..12 {
                let (a, b) = (lo + (hi - lo) / 3., hi - (hi - lo) / 3.);
                if out(&held, a) < out(&held, b) { hi = b } else { lo = a }
            }
            turn *= Quat::from_rotation_x(-((lo + hi) * 0.5).atan());
        }
        let off = out(&held(turn), 0.);
        off.is_finite().then(|| Affine3A::from_rotation_translation(turn * lean, middle - turn * Vec3::Z * off))
    }
}
