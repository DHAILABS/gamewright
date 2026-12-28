//! Two-bone inverse kinematics over a sampled skinning palette.
//! All positions, including the bend guide, are in posed model space.
use super::*;

impl Skin {
    pub(super) fn unique(&self, name: &str) -> Result<usize, String> {
        let mut matches = self
            .joints
            .iter()
            .enumerate()
            .filter(|(_, j)| j.name == name);
        let (i, _) = matches
            .next()
            .ok_or_else(|| format!("missing joint {name}"))?;
        if matches.next().is_some() {
            return Err(format!("ambiguous joint {name}"));
        }
        Ok(i)
    }

    /// Rest-pose location of a named pivot in model space.
    pub fn bind_position(&self, name: &str) -> Result<Vec3, String> {
        Ok(self.joints[self.unique(name)?].pivot)
    }
    /// Position of a named joint after animation, before instance placement.
    pub fn joint_position(&self, matrices: &[Mat4], name: &str) -> Result<Vec3, String> {
        let i = self.unique(name)?;
        if matrices.len() != self.joints.len() {
            return Err("palette size mismatch".into());
        }
        let p = matrices[i].transform_point3(self.joints[i].pivot);
        if !p.is_finite() {
            return Err("non-finite joint position".into());
        }
        Ok(p)
    }

    /// Build an orthonormal frame from three bind landmarks. The first
    /// two form the horizontal axis, the third lies above their midpoint.
    pub fn bind_frame(&self, left: &str, right: &str, top: &str) -> Result<Quat, String> {
        let pivot = |name| self.unique(name).map(|i| self.joints[i].pivot);
        let (a, b, c) = (pivot(left)?, pivot(right)?, pivot(top)?);
        let x = (b - a).try_normalize().ok_or("coincident landmarks")?;
        let z = x
            .cross(c - (a + b) * 0.5)
            .try_normalize()
            .ok_or("collinear landmarks")?;
        Ok(Quat::from_mat3(&glam::Mat3::from_cols(x, z.cross(x), z)).normalize())
    }

    /// Align the bind-space axes at a posed joint with a target model-space
    /// rotation, keeping the pivot stationary and moving all descendants.
    pub fn orient(
        &self,
        matrices: &mut [Mat4],
        name: &str,
        target: Quat,
        weight: f32,
    ) -> Result<(), String> {
        let index = self.unique(name)?;
        let pivot = self.joint_position(matrices, name)?;
        if !(0.0..=1.).contains(&weight) || !target.is_normalized() {
            return Err("invalid orientation".into());
        }
        if weight == 0. {
            return Ok(());
        }
        let m = matrices[index];
        if !m.is_finite() || m.determinant() <= 0. {
            return Err("invalid palette rotation".into());
        }
        let (_, current, _) = m.to_scale_rotation_translation();
        let turn = Quat::IDENTITY
            .slerp(target * current.normalize().inverse(), weight)
            .normalize();
        let adjust =
            Mat4::from_translation(pivot) * Mat4::from_quat(turn) * Mat4::from_translation(-pivot);
        if !adjust.is_finite() {
            return Err("invalid rotation".into());
        }
        for (i, matrix) in matrices.iter_mut().enumerate().skip(index) {
            let mut parent = Some(i);
            while let Some(p) = parent {
                if p == index {
                    *matrix = adjust * *matrix;
                    break;
                }
                parent = self.joints[p].parent;
            }
        }
        Ok(())
    }

    /// Steer a shoulder, elbow and wrist (or hip, knee and ankle) toward a
    /// target, clamping to the reach of the sampled bones. The pole is a
    /// point on the preferred bending side. Return the actual final tip.
    pub fn reach(
        &self,
        matrices: &mut [Mat4],
        chain: [&str; 3],
        target: Vec3,
        pole: Vec3,
        weight: f32,
    ) -> Result<Vec3, String> {
        let [root, middle, tip] = chain;
        let (i, j, k) = (self.unique(root)?, self.unique(middle)?, self.unique(tip)?);
        if self.joints[j].parent != Some(i) || self.joints[k].parent != Some(j) {
            return Err("expected three consecutive joints".into());
        }
        if matrices.len() != self.joints.len()
            || !target.is_finite()
            || !pole.is_finite()
            || !(0.0..=1.0).contains(&weight)
        {
            return Err("invalid IK inputs".into());
        }
        let position = |idx: usize| matrices[idx].transform_point3(self.joints[idx].pivot);
        let (a, b, c) = (position(i), position(j), position(k));
        let (upper, lower) = (b - a, c - b);
        let (l, r) = (upper.length(), lower.length());
        let goal = target - a;
        if !goal.length().is_finite() || !l.is_finite() || !r.is_finite() || l < 1e-6 || r < 1e-6 {
            return Err("invalid IK chain or target".into());
        }
        if weight == 0. {
            return Ok(c);
        }
        let axis = goal
            .try_normalize()
            .or_else(|| (c - a).try_normalize())
            .unwrap_or(upper / l);
        let perpendicular = |v: Vec3| (v - axis * v.dot(axis)).try_normalize();
        let bend = perpendicular(pole - a)
            .or_else(|| perpendicular(upper))
            .unwrap_or_else(|| axis.any_orthonormal_vector());
        let d = goal.length().clamp((l - r).abs(), l + r);
        let along = if d > 0. {
            ((l - r) * (l + r) + d * d) / (2. * d)
        } else {
            0.
        };
        let elbow = axis * along + bend * (l * l - along * along).max(0.).sqrt();
        let upper_turn = Quat::from_rotation_arc(upper / l, elbow.normalize());
        let lower_turn = Quat::from_rotation_arc(
            lower / r,
            upper_turn.inverse() * (axis * d - elbow).normalize(),
        );
        let first = Quat::IDENTITY.slerp(upper_turn, weight).normalize();
        // Move the elbow in the parent frame before rotating its children.
        let second = first * Quat::IDENTITY.slerp(lower_turn, weight);
        let proximal =
            Mat4::from_translation(a) * Mat4::from_quat(first) * Mat4::from_translation(-a);
        let distal = Mat4::from_translation(a + first * upper)
            * Mat4::from_quat(second.normalize())
            * Mat4::from_translation(-b);
        if !proximal.is_finite() || !distal.is_finite() {
            return Err("invalid IK solution".into());
        }
        for (idx, matrix) in matrices.iter_mut().enumerate().skip(i) {
            let mut parent = Some(idx);
            while let Some(p) = parent {
                if p == j || p == i {
                    *matrix = if p == j { distal } else { proximal } * *matrix;
                    break;
                }
                parent = self.joints[p].parent;
            }
        }
        Ok(matrices[k].transform_point3(self.joints[k].pivot))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ARM: [&str; 3] = ["arm", "elbow", "hand"];
    fn rig(length: f32) -> Skin {
        let make = |name: &str, x: f32, parent| Joint {
            name: name.into(),
            pivot: Vec3::X * x,
            bind: Mat4::from_translation(Vec3::X * x),
            parent,
        };
        Skin {
            joints: vec![
                make("arm", 0., None),
                make("elbow", 1., Some(0)),
                make("hand", 1. + length, Some(1)),
                make("prop", 1.5 + length, Some(2)),
                make("other", 0., None),
            ],
            ..Default::default()
        }
    }
    fn near(a: Vec3, b: Vec3) {
        assert!(a.distance(b) < 0.0002, "{a:?} vs {b:?}");
    }
    #[test]
    fn reaches_from_animated_pose_and_preserves_descendants() {
        let skin = rig(1.);
        let original = skin.matrices(|name| match name {
            "arm" => Quat::from_rotation_y(-0.5),
            "elbow" => Quat::from_rotation_z(-0.3),
            _ => Quat::IDENTITY,
        });
        for pole in [Vec3::Y, -Vec3::Y] {
            for step in 0..=10 {
                let mut pose = original.clone();
                let point = skin
                    .reach(&mut pose, ARM, Vec3::X, pole, step as f32 / 10.)
                    .unwrap();
                if step == 0 {
                    assert_eq!(pose, original);
                }
                let elbow = skin.joint_position(&pose, "elbow").unwrap();
                let prop = skin.joint_position(&pose, "prop").unwrap();
                assert!((elbow.length() - 1.).abs() < 1e-5);
                assert!((point.distance(elbow) - 1.).abs() < 1e-5);
                near(prop - point, (point - elbow) * 0.5);
                assert_eq!(pose[4], original[4]);
                if step == 10 {
                    near(point, Vec3::X);
                    assert!(elbow.dot(pole) > 0.85);
                }
            }
        }
    }
    #[test]
    fn clamp_and_singular_targets() {
        for length in [0.5, 1., 2.] {
            let skin = rig(length);
            for x in [-4., 0., 0.25, 0.8, 2., 4.] {
                let mut pose = skin.matrices(|_| Quat::IDENTITY);
                let point = skin
                    .reach(&mut pose, ARM, Vec3::X * x, Vec3::X, 1.)
                    .unwrap();
                let expected = x.abs().clamp((1. - length).abs(), 1. + length);
                near(point, Vec3::X * x.signum() * expected);
            }
        }
    }
    #[test]
    fn malformed_chain_does_not_touch_palette() {
        let mut skin = rig(1.);
        let mut m = skin.matrices(|_| Quat::IDENTITY);
        let before = m.clone();
        for chain in [
            ["hand", "elbow", "arm"],
            ["arm", "hand", "prop"],
            ["arm", "bad", "hand"],
        ] {
            assert!(skin.reach(&mut m, chain, Vec3::X, Vec3::Y, 1.).is_err());
        }
        assert!(skin.reach(&mut m, ARM, Vec3::NAN, Vec3::Y, 1.).is_err());
        assert!(skin.reach(&mut m, ARM, Vec3::X, Vec3::Y, 1.1).is_err());
        skin.joints[4].name = "hand".into();
        assert!(skin.reach(&mut m, ARM, Vec3::X, Vec3::Y, 1.).is_err());
        assert_eq!(m, before);
    }

    #[test]
    fn orient_changes_only_the_joint_frame_and_its_children() {
        let mut skin = rig(1.);
        assert!(skin.bind_frame("arm", "elbow", "hand").is_err());
        skin.joints[4].pivot = Vec3::Y;
        assert!(
            skin.bind_frame("arm", "hand", "other")
                .unwrap()
                .abs_diff_eq(Quat::IDENTITY, 0.0001)
        );
        let mut m = skin.matrices(|_| Quat::from_rotation_z(0.5));
        let old = m.clone();
        let hand = skin.joint_position(&m, "hand").unwrap();
        skin.orient(
            &mut m,
            "hand",
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            1.,
        )
        .unwrap();
        near(skin.joint_position(&m, "hand").unwrap(), hand);
        near(
            skin.joint_position(&m, "prop").unwrap(),
            hand - Vec3::Z * 0.5,
        );
        assert_eq!(m[..2], old[..2]);
        assert_eq!(m[4], old[4]);
        let old = m.clone();
        assert!(skin.orient(&mut m, "hand", Quat::NAN, 1.).is_err());
        assert_eq!(m, old);
    }
}
