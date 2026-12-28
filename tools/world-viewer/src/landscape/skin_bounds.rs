//! Conservative bounds for linear blend skinning. Compute each joint's
//! influence box once. Per pose, transform boxes instead of reading back
//! the GPU mesh. Each camera and shadow pass tests its own frustum.
use glam::{Mat4, Vec3};
use gw_assets::skin::Skin;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
};

struct Influence {
    joint: usize,
    center: Vec3,
    half: Vec3,
}

pub(super) struct Shape {
    influences: Vec<Influence>,
    weight: f32,
    valid: AtomicBool,
}

impl Shape {
    pub(super) fn measure(skin: &Skin) -> Option<Arc<Self>> {
        let mut boxes = vec![(Vec3::INFINITY, Vec3::NEG_INFINITY); skin.joint_names().len()];
        let mut weight = 0_f32;
        for vertex in &skin.vertices {
            let p = Vec3::from_slice(&vertex[0]);
            if vertex[0][3] != 1. || !p.is_finite() {
                return None;
            }
            let mut sum = 0.;
            for (&index, &w) in vertex[2].iter().zip(&vertex[3]) {
                if w == 0. {
                    continue;
                }
                if !w.is_finite() || !index.is_finite() || index < 0. {
                    return None;
                }
                let (lo, hi) = boxes.get_mut(index as usize)?;
                *lo = lo.min(p);
                *hi = hi.max(p);
                sum += w.abs();
            }
            weight = weight.max(sum);
        }
        let influences = boxes
            .into_iter()
            .enumerate()
            .filter_map(|(joint, (lo, hi))| {
                lo.is_finite().then(|| Influence {
                    joint,
                    center: (lo + hi) * 0.5,
                    half: (hi - lo) * 0.5,
                })
            })
            .collect();
        Some(Arc::new(Self {
            influences,
            weight,
            valid: AtomicBool::new(true),
        }))
    }

    /// The radius around the origin, and where the body is seen from above: the middle
    /// and the half width of a rectangle, `[x, z, half x, half z]`, and how high it reaches.
    fn extent(&self, palette: &[Mat4]) -> Option<(f32, [f32; 5])> {
        let mut largest = 0_f32;
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for b in &self.influences {
            let m = palette.get(b.joint)?;
            // abs(M) * half encloses every rotated, stretched or sheared corner.
            let extent = m.x_axis.truncate().abs() * b.half.x
                + m.y_axis.truncate().abs() * b.half.y
                + m.z_axis.truncate().abs() * b.half.z;
            let center = (*m * b.center.extend(1.)).truncate();
            let squared = (center.abs() + extent).length_squared();
            if !squared.is_finite() {
                return None;
            }
            largest = largest.max(squared);
            // The middles alone: the boxes are generous, a patch on the ground is not.
            low = low.min(center - extent * 0.5);
            high = high.max(center + extent * 0.5);
        }
        // The shader adds the weighted points. Bound their sum by the
        // triangle inequality, allowing for non-normalized weights and rounding.
        let foot = if self.influences.is_empty() { [0.; 5] } else {
            let (middle, half) = ((low + high) * 0.5, (high - low) * 0.5);
            [middle.x, middle.z, half.x, half.z, high.y]
        };
        Some((largest.sqrt() * self.weight * 1.0001 + 0.001, foot))
    }
}

/// The animator writes the radius for its own GPU output, shared only with
/// that batch. A missing or invalid bound always keeps the actor visible.
pub(super) struct Pose {
    shape: Arc<Shape>,
    radius: AtomicU32,
    foot: [AtomicU32; 5],
}

impl Pose {
    pub(super) fn new(shape: &Arc<Shape>) -> Arc<Self> {
        Arc::new(Self {
            shape: shape.clone(),
            radius: AtomicU32::new(f32::INFINITY.to_bits()),
            foot: Default::default(),
        })
    }

    pub(super) fn update(&self, palette: &[Mat4]) {
        if self.shape.valid.load(Relaxed) {
            let (r, foot) = self.shape.extent(palette).unwrap_or((f32::INFINITY, [0.; 5]));
            self.radius.store(r.to_bits(), Relaxed);
            for (to, v) in self.foot.iter().zip(foot) { to.store(v.to_bits(), Relaxed); }
        }
    }

    pub(super) fn radius(&self) -> Option<f32> {
        let r = f32::from_bits(self.radius.load(Relaxed));
        (r.is_finite() && self.shape.valid.load(Relaxed)).then_some(r)
    }

    /// See `Shape::extent`. Kept through a reshaping: a patch need not be exact.
    pub(super) fn foot(&self) -> [f32; 5] {
        self.foot.each_ref().map(|v| f32::from_bits(v.load(Relaxed)))
    }

    pub(super) fn reshaped(&self) {
        // The vertex buffer is shared. Never use the old shape's bounds
        // for any variant after a character creator edits the mesh.
        self.shape.valid.store(false, Relaxed);
    }
}
