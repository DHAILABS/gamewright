//! Named constraints. Distances use metres. Angular limits use degrees.
use super::*;
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joint {
    pub id: String,
    pub bodies: [String; 2],
    pub anchors: [[f32; 3]; 2],
    pub kind: Constraint,
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Constraint {
    Hinge {
        axis: [f32; 3],
        limits_deg: [f32; 2],
    },
    /// Local X, Y and Z swing limits. None leaves the joint free.
    Ball {
        limits_deg: Option<[[f32; 2]; 3]>,
    },
    Slider {
        axis: [f32; 3],
        limits: [f32; 2],
    },
    Spring {
        length: f32,
        stiffness: f32,
        damping: f32,
    },
}
fn angle([lo, hi]: [f32; 2]) -> Result<[f32; 2], &'static str> {
    if !(-180.0..=180.).contains(&lo) || !(-180.0..=180.).contains(&hi) || lo >= hi {
        return Err("invalid angular limits");
    }
    Ok([lo.to_radians(), hi.to_radians()])
}
impl World {
    pub fn joint(&mut self, spec: &Joint) -> Result<(), &'static str> {
        if spec.id.trim().is_empty()
            || self.joints.contains_key(&spec.id)
            || spec.bodies[0] == spec.bodies[1]
            || !spec.anchors.iter().flatten().all(|n| n.is_finite())
        {
            return Err("invalid joint");
        }
        let [Some(&a), Some(&b)] = spec.bodies.each_ref().map(|name| self.names.get(name)) else {
            return Err("unknown joint body");
        };
        if !self.sim.bodies[a].is_dynamic() && !self.sim.bodies[b].is_dynamic() {
            return Err("joint needs a dynamic body");
        }
        let [p, q] = spec.anchors.map(Vector::from_array);
        let unit = |v| {
            Vector::from_array(v)
                .try_normalize()
                .ok_or("invalid joint axis")
        };
        let joint: GenericJoint = match spec.kind {
            Constraint::Hinge { axis, limits_deg } => RevoluteJointBuilder::new(unit(axis)?)
                .limits(angle(limits_deg)?)
                .into(),
            Constraint::Slider {
                axis,
                limits: [lo, hi],
            } => {
                if !lo.is_finite() || !hi.is_finite() || lo >= hi {
                    return Err("invalid slider range");
                }
                PrismaticJointBuilder::new(unit(axis)?)
                    .limits([lo, hi])
                    .into()
            }
            Constraint::Spring {
                length,
                stiffness,
                damping,
            } => {
                if !positive(length) || !positive(stiffness) || !damping.is_finite() || damping < 0.
                {
                    return Err("invalid spring");
                }
                SpringJointBuilder::new(length, stiffness, damping).into()
            }
            Constraint::Ball { limits_deg } => {
                let mut builder = SphericalJointBuilder::new();
                if let Some(limits) = limits_deg {
                    for (axis, range) in [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ]
                        .into_iter()
                        .zip(limits)
                    {
                        builder = builder.limits(axis, angle(range)?);
                    }
                }
                builder.into()
            }
        };
        let mut joint = joint;
        joint
            .set_local_anchor1(p)
            .set_local_anchor2(q)
            .set_contacts_enabled(false);
        let handle = self.sim.insert_impulse_joint(a, b, joint);
        self.joints.insert(spec.id.clone(), (handle, [a, b]));
        self.preview = None;
        self.dirty = true;
        Ok(())
    }
    pub fn release_joint(&mut self, id: &str) -> bool {
        let Some((joint, _)) = self.joints.remove(id) else {
            return false;
        };
        self.preview = None;
        self.dirty = true;
        self.sim.remove_impulse_joint(joint).is_some()
    }
}
