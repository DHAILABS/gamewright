//! Procedural body rules ported from the reference's `rules.py` and `body.py` (slice 61):
//! hips width, eye lid insets, old face ageing, hunch posture, soft-mass gravity with volume
//! conservation, mesh self-check (folds, open edges, coincident points), and cage edge stretch.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::f64::consts::PI;

use serde::{Deserialize, Serialize};

use crate::math::{round4, Vec3};
use crate::person_data::{PersonBodyData, SexAnatomyPatch};

const DOWN: Vec3 = Vec3 {
    x: 0.0,
    y: -1.0,
    z: 0.0,
};
const OUT: f64 = 0.15;
const FLAT: f64 = 0.25;
const AGE0: f64 = 0.35;

const HIPS_SCALE: f64 = 0.25;
const HUNCH_RAD: f64 = 60.0 * PI / 180.0;
const NECK_BACK: f64 = 0.75;
const ARM_RAMP: f64 = 1.0;

const EYE_IN: f64 = 0.35;
const EYE_BACK: f64 = 0.002;

const OLD_FROM: f64 = 40.0;
const OLD_TO: f64 = 90.0;

pub const STRETCH_MIN: f64 = 0.3;
pub const STRETCH_MAX: f64 = 2.5;

/// Stage 4f: one breast's shape. The six dials run 0 to 1 with 0.5 the default shape.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BustShape {
    /// 0 a wide shallow base, 1 a narrow base projecting far.
    pub projection: f64,
    /// 0 a straight to slightly hollow upper slope, 1 a full round upper half.
    pub upper: f64,
    /// 0 a tight lower half, 1 a full round lower half.
    pub lower: f64,
    /// 0 set low on the chest, 1 set high.
    pub height: f64,
    /// 0 close to the midline, 1 wide apart.
    pub spacing: f64,
    /// 0 pointing straight ahead, 1 pointing apart.
    pub outward: f64,
    /// This side's size against the pair's (1 = matched).
    pub size: f64,
    /// This side's extra height, metres on the default woman.
    pub lift_m: f64,
    /// This side's extra outward turn, degrees.
    pub turn_deg: f64,
}

impl Default for BustShape {
    fn default() -> Self {
        Self {
            projection: 0.5,
            upper: 0.5,
            lower: 0.5,
            height: 0.5,
            spacing: 0.5,
            outward: 0.5,
            size: 1.0,
            lift_m: 0.0,
            turn_deg: 0.0,
        }
    }
}

impl BustShape {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LeverValues {
    /// Left and right breast (the asset's left is +X).
    pub bust_shape: [BustShape; 2],
    pub age: f64,
    pub weight: f64,
    pub muscle: f64,
    pub height: f64,
    pub head: f64,
    pub frame: f64,
    pub bust: f64,
    pub firmness: f64,
    pub penis: f64,
    pub hips: f64,
    pub legs: f64,
    pub hunch: f64,
}

impl Default for LeverValues {
    fn default() -> Self {
        Self {
            bust_shape: [BustShape::default(); 2],
            age: 25.0,
            weight: 0.5,
            muscle: 0.5,
            height: 0.5,
            head: 0.0,
            frame: 0.0,
            bust: 0.5,
            firmness: 0.5,
            penis: 0.5,
            hips: 0.0,
            legs: 0.0,
            hunch: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelfCheckReport {
    pub open_edges: usize,
    pub coincident: usize,
    pub total_folds: usize,
    pub total_faces: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StretchReport {
    pub edges: usize,
    pub faults: usize,
    pub worst_ratio: f64,
    pub worst_part: String,
    pub worst_region: String,
    pub worst_height_m: f64,
}

#[inline]
fn smoothstep(t: f64) -> f64 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

#[inline]
fn age01(years: f64) -> f64 {
    ((years - 25.0) / 65.0).clamp(0.0, 1.0)
}

fn fan_triangles(faces: &[Vec<usize>]) -> Vec<[usize; 3]> {
    let mut tris = Vec::with_capacity(faces.len() * 2);
    for f in faces {
        if f.len() < 3 {
            continue;
        }
        for i in 1..(f.len() - 1) {
            tris.push([f[0], f[i], f[i + 1]]);
        }
    }
    tris
}

fn vertex_normals(verts: &[Vec3], tris: &[[usize; 3]]) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; verts.len()];
    for &[a, b, c] in tris {
        let n = verts[b].sub(verts[a]).cross(verts[c].sub(verts[a]));
        acc[a] = acc[a].add(n);
        acc[b] = acc[b].add(n);
        acc[c] = acc[c].add(n);
    }
    for n in &mut acc {
        let l = n.length();
        *n = n.scale(1.0 / (l + 1e-12));
    }
    acc
}

fn mesh_volume(verts: &[Vec3], tris: &[[usize; 3]]) -> f64 {
    let mut sum = 0.0;
    for &[a, b, c] in tris {
        sum += verts[a].dot(verts[b].cross(verts[c]));
    }
    sum / 6.0
}

fn newell_normal(pts: &[Vec3]) -> Vec3 {
    let mut n = Vec3::ZERO;
    let m = pts.len();
    for i in 0..m {
        let a = pts[i];
        let b = pts[(i + 1) % m];
        n.x += (a.y - b.y) * (a.z + b.z);
        n.y += (a.z - b.z) * (a.x + b.x);
        n.z += (a.x - b.x) * (a.y + b.y);
    }
    let l = n.length();
    n.scale(1.0 / (l + 1e-12))
}

fn is_arm_region(r: &str) -> bool {
    r.starts_with("upperarm")
        || r.starts_with("forearm")
        || r.starts_with("hand")
        || r.starts_with("finger")
}

/// Wider (`v > 0`) or narrower (`v < 0`) hips: X scaled about the midline, arms excluded.
pub fn apply_hips(verts: &mut [Vec3], joints: &mut [Vec3], data: &PersonBodyData, v: f64) {
    if v == 0.0 {
        return;
    }
    let yh = joints[data.joint_index["l-upper-leg"]].y;
    let top = joints[data.joint_index["spine-3"]].y;
    let bot = yh - 0.35 * (yh - joints[data.joint_index["l-knee"]].y);

    let weight_y = |y: f64| -> f64 {
        if y >= yh {
            smoothstep((top - y) / (top - yh))
        } else {
            smoothstep((y - bot) / (yh - bot))
        }
    };

    for (i, p) in verts.iter_mut().enumerate() {
        let r = &data.region_names[data.point_region[i] as usize];
        if !is_arm_region(r) {
            p.x *= 1.0 + HIPS_SCALE * v * weight_y(p.y);
        }
    }
    for (ji, jname) in data.joint_names.iter().enumerate() {
        if !(jname.contains("shoulder")
            || jname.contains("elbow")
            || jname.contains("hand")
            || jname.contains("finger")
            || jname.contains("clavicle")
            || jname.contains("scapula"))
        {
            joints[ji].x *= 1.0 + HIPS_SCALE * v * weight_y(joints[ji].y);
        }
    }
}

/// Shift leg-to-torso proportion (`legs` in `-1..1`, soft-extrapolated beyond) while keeping total
/// height, feet, shoulders, arms, and head fixed (reference design.md §3.1: short- to long-legged at
/// the same height; hips, knees, and spine move while feet and upper chest stay anchored).
pub fn apply_legs_rule(
    verts: &mut [Vec3],
    joints: &mut [Vec3],
    data: &PersonBodyData,
    legs: f64,
    stature: f64,
) {
    if legs.abs() <= 1e-12 {
        return;
    }
    let v = if legs.abs() <= 1.0 {
        legs
    } else {
        legs.signum() * (1.0 + 0.45 * ((legs.abs() - 1.0) / 0.45).tanh())
    };
    let k = (stature / REF_H).max(0.25);
    let y_an = 0.5
        * (joints[data.joint_index["l-ankle"]].y + joints[data.joint_index["r-ankle"]].y);
    let y_hip = 0.5
        * (joints[data.joint_index["l-upper-leg"]].y + joints[data.joint_index["r-upper-leg"]].y);
    let y_pel = joints[data.joint_index["pelvis"]].y;
    let y_sh = 0.5
        * (joints[data.joint_index["l-shoulder"]].y + joints[data.joint_index["r-shoulder"]].y);
    let y_bot = y_an - 0.015 * k;
    // Keep the entire crotch-to-pelvis block [y_pel_lo, y_pel_hi] moving rigidly by `dy_pel`
    // so groin/hip-crease triangles undergo zero rest shear or compression when legs change.
    let y_pel_lo = (y_hip - 0.085 * k).max(y_bot + 0.10 * k);
    let y_pel_hi = y_pel.max(y_pel_lo);
    let y_top = (y_sh - 0.030 * k).max(y_pel_hi + 0.18 * k);
    if y_pel_lo <= y_bot + 0.05 || y_top <= y_pel_hi + 0.05 {
        return;
    }

    // ±5.0% of stature pelvis shift (~±8.8 cm at 1.75 m) spans crotch_share ~0.30..0.41 cleanly
    // while keeping max |dy/dy| <= 0.27 (strictly invertible C1 diffeomorphism, 0 turned tris).
    let dy_pel = v * 0.050 * stature;
    let shift_y = |y: f64| -> f64 {
        if y <= y_bot || y >= y_top {
            0.0
        } else if y < y_pel_lo {
            dy_pel * smoothstep(((y - y_bot) / (y_pel_lo - y_bot)).clamp(0.0, 1.0))
        } else if y <= y_pel_hi {
            dy_pel
        } else {
            dy_pel * (1.0 - smoothstep(((y - y_pel_hi) / (y_top - y_pel_hi)).clamp(0.0, 1.0)))
        }
    };

    for (i, p) in verts.iter_mut().enumerate() {
        let r = &data.region_names[data.point_region[i] as usize];
        if !is_arm_region(r) && !is_head_region(r) {
            p.y += shift_y(p.y);
        }
    }
    for (ji, jname) in data.joint_names.iter().enumerate() {
        if !(jname.contains("shoulder")
            || jname.contains("elbow")
            || jname.contains("hand")
            || jname.contains("finger")
            || jname.contains("clavicle")
            || jname.contains("scapula")
            || jname == "head"
            || jname == "neck")
        {
            joints[ji].y += shift_y(joints[ji].y);
        }
    }
}

/// Set each eye's inner lid ring inward and slightly back from its outer eye loop.
pub fn apply_eyes(verts: &mut [Vec3], data: &PersonBodyData, back_scale: f64) {
    let eye_back = EYE_BACK * back_scale;
    for (loop_ids, inner_ids) in [(&data.eye_l, &data.lid_l), (&data.eye_r, &data.lid_r)] {
        if loop_ids.is_empty() || inner_ids.is_empty() {
            continue;
        }
        let loop_pts: Vec<Vec3> = loop_ids.iter().map(|&i| verts[i]).collect();
        let mut c = Vec3::ZERO;
        for &p in &loop_pts {
            c = c.add(p);
        }
        c = c.scale(1.0 / (loop_pts.len() as f64));
        let mut n = newell_normal(&loop_pts);
        if n.z < 0.0 {
            n = n.scale(-1.0);
        }
        let ratio = (inner_ids.len() as f64) / (loop_ids.len() as f64);
        for (k, &iid) in inner_ids.iter().enumerate() {
            let src_idx = if (ratio - 1.0).abs() > 1e-12 {
                (((k as f64) / ratio).round() as usize) % loop_ids.len()
            } else {
                k
            };
            let src = loop_pts[src_idx];
            verts[iid] = src.add(c.sub(src).scale(EYE_IN)).sub(n.scale(eye_back));
        }
    }
}

/// Procedural facial ageing (`40..90` years) in the head's eye-IPD frame (`rules.old_face`).
pub fn apply_old_face(verts: &mut [Vec3], joints: &[Vec3], data: &PersonBodyData, years: f64) {
    let a = ((years - OLD_FROM) / (OLD_TO - OLD_FROM))
        .clamp(0.0, 1.0)
        .powf(1.2);
    if a == 0.0 {
        return;
    }
    let le = joints[data.joint_index["l-eye"]];
    let re = joints[data.joint_index["r-eye"]];
    let eye_mid = le.add(re).scale(0.5);
    let ipd = le.sub(re).length();
    let ex = le.sub(re).scale(1.0 / ipd);
    let up = eye_mid.sub(joints[data.joint_index["neck"]]);
    let ey = up.sub(ex.scale(up.dot(ex))).normalize();
    let ez = ex.cross(ey);

    let ym = joints[data.joint_index["mouth"]].sub(eye_mid).dot(ey) / ipd;
    let tris = fan_triangles(&data.faces);
    let normals = vertex_normals(verts, &tris);

    let mut q = Vec::with_capacity(verts.len());
    for &p in verts.iter() {
        let d = p.sub(eye_mid);
        q.push([d.dot(ex) / ipd, d.dot(ey) / ipd, d.dot(ez) / ipd]);
    }

    // Find nose tip: most forward point near midline between eyes and mouth.
    let mut nose_tip: Option<[f64; 3]> = None;
    for &qi in &q {
        if qi[0].abs() < 0.2 && qi[1] < -0.2 && qi[1] > 0.9 * ym {
            if nose_tip.is_none_or(|best| qi[2] > best[2]) {
                nose_tip = Some(qi);
            }
        }
    }

    let p0 = [0.32, 0.62 * ym];
    let p1 = [0.47, ym - 0.05];
    let seg = [p1[0] - p0[0], p1[1] - p0[1]];
    let seg_len2 = seg[0] * seg[0] + seg[1] * seg[1];
    let jaw_y = ym - 0.45;

    for i in 0..verts.len() {
        let qi = q[i];
        let n = normals[i];
        let nz = n.dot(ez);
        let ny = n.dot(ey);
        let front = ((nz - 0.1) / 0.4).clamp(0.0, 1.0) * if qi[2] > -0.6 { 1.0 } else { 0.0 };
        let ax = qi[0].abs();

        let mut inward = 0.0;
        let mut down = 0.0;

        // Cheek hollow
        inward += 0.009
            * (-(((ax - 0.78) / 0.32).powi(2) + ((qi[1] - 0.55 * ym) / 0.32).powi(2))).exp()
            * front;
        // Temple hollow
        let side = ((n.dot(ex).abs() - 0.3) / 0.4).clamp(0.0, 1.0);
        inward += 0.007
            * (-(((ax - 1.1) / 0.28).powi(2)
                + ((qi[1] - 0.3) / 0.3).powi(2)
                + ((qi[2] + 0.3) / 0.45).powi(2)))
            .exp()
            * side;
        // Thinning upper & lower lip
        inward += 0.0028
            * (-((ax / 0.45).powi(2) + ((qi[1] - (ym + 0.17)) / 0.11).powi(2))).exp()
            * front;
        inward += 0.0015
            * (-((ax / 0.4).powi(2) + ((qi[1] - (ym - 0.15)) / 0.1).powi(2))).exp()
            * front;
        // Drooping mouth corners
        down += 0.0025 * (-(((ax - 0.42) / 0.12).powi(2) + ((qi[1] - ym) / 0.12).powi(2))).exp();
        // Deep-set eyes & hooded upper lids
        inward +=
            0.0025 * (-(((ax - 0.5) / 0.28).powi(2) + (qi[1] / 0.2).powi(2))).exp() * front;
        down +=
            0.003 * (-(((ax - 0.5) / 0.3).powi(2) + ((qi[1] - 0.17) / 0.1).powi(2))).exp() * front;
        // Platysmal neck cords
        if qi[1] < ym - 0.9 && qi[1] > ym - 2.6 && nz > 0.3 {
            inward -= 0.003 * (-((ax - 0.3) / 0.1).powi(2)).exp();
            inward += 0.5 * 0.003 * (-(ax / 0.12).powi(2)).exp();
        }
        // Nose tip droop
        if let Some(tip) = nose_tip {
            let d2 = (qi[0] - tip[0]).powi(2) + (qi[1] - tip[1]).powi(2) + (qi[2] - tip[2]).powi(2);
            down += 0.0035 * (-(d2 / (0.16 * 0.16))).exp();
        }
        // Nasolabial line & cheek fold
        let t = (((ax - p0[0]) * seg[0] + (qi[1] - p0[1]) * seg[1]) / seg_len2).clamp(0.0, 1.0);
        let fx = p0[0] + t * seg[0];
        let fy = p0[1] + t * seg[1];
        let d = ((ax - fx).powi(2) + (qi[1] - fy).powi(2)).sqrt();
        inward += 0.0035 * (-(d / 0.09).powi(2)).exp() * front;
        if ax > fx {
            inward -= 0.0025 * (-((d - 0.16) / 0.09).powi(2)).exp() * front;
        }
        // Jowls & under-chin wattle
        if qi[2] > -0.8 {
            down += 0.009
                * (-(((ax - 0.85) / 0.3).powi(2) + ((qi[1] - jaw_y) / 0.3).powi(2))).exp();
        }
        let under = (-ny / 0.5).clamp(0.0, 1.0)
            * if qi[2] > -0.9 && ax < 1.0 { 1.0 } else { 0.0 };
        let front_neck = if qi[2] > -0.2 && qi[1] < ym - 0.6 {
            0.4
        } else {
            0.0
        };
        down += 0.012
            * (-((qi[1] - (ym - 0.95)) / 0.45).powi(2)).exp()
            * under.max(front_neck);

        verts[i] = verts[i]
            .sub(n.scale(a * inward))
            .sub(ey.scale(a * down));
    }
}

struct SpineCurve {
    ya: f64,
    zr: f64,
    ds: f64,
    phi: Vec<f64>,
    cy: Vec<f64>,
    cz: Vec<f64>,
}

impl SpineCurve {
    fn build(
        joints: &[Vec3],
        data: &PersonBodyData,
        h: f64,
    ) -> Self {
        let s2 = joints[data.joint_index["spine-2"]];
        let s1 = joints[data.joint_index["spine-1"]];
        let neck = joints[data.joint_index["neck"]];
        let ya = s2.y;
        let yc = neck.y;
        let yb = s1.y + 0.5 * (yc - s1.y);
        let zr = 0.5 * (s2.z + s1.z);
        let ds = 0.0005;
        let n = (1.5 / ds) as usize;
        let l1 = yb - ya;
        let l2 = yc - yb;

        let mut k = vec![0.0; n];
        for i in 0..n {
            let s = (i as f64) * ds;
            if s < l1 {
                let sn = (PI * s / l1).sin();
                k[i] = HUNCH_RAD * h * (2.0 / l1) * sn * sn;
            } else if s < l1 + l2 {
                let sn = (PI * (s - l1) / l2).sin();
                k[i] = -NECK_BACK * HUNCH_RAD * h * (2.0 / l2) * sn * sn;
            }
        }
        let mut phi = vec![0.0; n];
        let mut cy = vec![ya; n];
        let mut cz = vec![zr; n];
        for i in 1..n {
            phi[i] = phi[i - 1] + 0.5 * (k[i] + k[i - 1]) * ds;
            let mid_phi = 0.5 * (phi[i] + phi[i - 1]);
            cy[i] = cy[i - 1] + mid_phi.cos() * ds;
            cz[i] = cz[i - 1] + mid_phi.sin() * ds;
        }
        Self {
            ya,
            zr,
            ds,
            phi,
            cy,
            cz,
        }
    }

    fn interp(arr: &[f64], ds: f64, s: f64) -> f64 {
        if s <= 0.0 {
            return arr[0];
        }
        let idx_f = s / ds;
        let i = idx_f as usize;
        if i + 1 >= arr.len() {
            return *arr.last().unwrap();
        }
        let t = idx_f - (i as f64);
        arr[i] * (1.0 - t) + arr[i + 1] * t
    }

    fn bend_point(&self, p: Vec3, rigid_from: Option<f64>) -> Vec3 {
        if p.y <= self.ya {
            return p;
        }
        let mut si = p.y - self.ya;
        let mut along = 0.0;
        if let Some(cap) = rigid_from {
            if si > cap {
                along = si - cap;
                si = cap;
            }
        }
        let ph = Self::interp(&self.phi, self.ds, si);
        let y = Self::interp(&self.cy, self.ds, si);
        let z = Self::interp(&self.cz, self.ds, si);
        let d = self.zr - p.z;
        let mut out_y = y + d * ph.sin();
        let mut out_z = z - d * ph.cos();
        if rigid_from.is_some() {
            out_y += along * ph.cos();
            out_z += along * ph.sin();
        }
        Vec3::new(p.x, out_y, out_z)
    }
}

/// Upper-back hunch (`rules.hunch`) with rigid head and smoothly carried arms.
pub fn apply_hunch(
    verts: &mut [Vec3],
    joints: &mut [Vec3],
    data: &PersonBodyData,
    h: f64,
) {
    if h == 0.0 {
        return;
    }
    let orig_verts = verts.to_vec();
    let orig_joints = joints.to_vec();
    let sp = SpineCurve::build(&orig_joints, data, h);
    let neck_cap = orig_joints[data.joint_index["neck"]].y - sp.ya;

    for i in 0..verts.len() {
        let reg = &data.region_names[data.point_region[i] as usize];
        let part = &data.part_names[data.point_part[i] as usize];
        let is_head = reg == "head" || matches!(part.as_str(), "face" | "head" | "ears");
        let cap = if is_head { Some(neck_cap) } else { None };
        verts[i] = sp.bend_point(orig_verts[i], cap);
    }
    for j in 0..joints.len() {
        joints[j] = sp.bend_point(orig_joints[j], None);
    }

    for side in ["l", "r"] {
        let sh_idx = data.joint_index[&format!("{side}-shoulder")];
        let el_idx = data.joint_index[&format!("{side}-elbow")];
        let sh = orig_joints[sh_idx];
        let el = orig_joints[el_idx];
        let mv = joints[sh_idx].sub(sh);
        let axis = el.sub(sh);
        let axis_len2 = axis.length_sq();
        let suffix = format!("_{side}");
        let prefix = format!("{side}-");

        for i in 0..verts.len() {
            let reg = &data.region_names[data.point_region[i] as usize];
            if reg.ends_with(&suffix) && is_arm_region(reg) {
                let t = orig_verts[i].sub(sh).dot(axis) / axis_len2;
                let w = smoothstep(t / ARM_RAMP);
                let rigid_p = orig_verts[i].add(mv);
                verts[i] = verts[i].scale(1.0 - w).add(rigid_p.scale(w));
            }
        }
        for (ji, jname) in data.joint_names.iter().enumerate() {
            if jname.starts_with(&prefix)
                && (jname.contains("elbow") || jname.contains("hand") || jname.contains("finger"))
            {
                joints[ji] = orig_joints[ji].add(mv);
            }
        }
    }
}

fn mass_size_firmness(name: &str, lv: &LeverValues) -> (f64, f64) {
    let (w, m, cup, fir) = (lv.weight, lv.muscle, lv.bust, lv.firmness);
    // Exact reference formula for 0 <= w <= 1 (zero clamp on 0.7 * fir so hag firmness=0.05 -> 0.035
    // stays bit-for-bit 0.0000 mm!). Gentle bounded continuation above 1.0.
    if w <= 1.0 {
        let w0 = w.max(0.0);
        if name.starts_with("breast") {
            return (0.15 + 0.45 * cup + 0.4 * w0, 0.7 * fir);
        } else if name.starts_with("chest") {
            return (((w0 - 0.45) / 0.55).max(0.0), 0.25 + 0.5 * m);
        } else if name == "belly" {
            return (((w0 - 0.35) / 0.65).max(0.0), 0.25 + 0.5 * m);
        } else {
            return (0.3 + 0.7 * w0, 0.35 + 0.4 * m);
        }
    }
    let w_grav = 1.0 + 0.22 * (w - 1.0).min(1.0);
    let extra_soft = (w - 1.0).clamp(0.0, 1.0) * 0.12;
    if name.starts_with("breast") {
        ((0.15 + 0.45 * cup + 0.4 * w_grav).max(0.05), (0.7 * fir - extra_soft).clamp(0.03, 0.95))
    } else if name.starts_with("chest") {
        let base_s = ((w_grav - 0.45) / 0.55).max(0.0);
        (base_s, (0.25 + 0.5 * m - extra_soft).clamp(0.05, 0.95))
    } else if name == "belly" {
        let base_s = ((w_grav - 0.35) / 0.65).max(0.0);
        (base_s, (0.25 + 0.5 * m - extra_soft).clamp(0.08, 0.95))
    } else {
        ((0.3 + 0.7 * w_grav).max(0.05), (0.35 + 0.4 * m - extra_soft).clamp(0.05, 0.95))
    }
}

/// Soft masses hanging under gravity with secant volume preservation (`rules.gravity`).
/// `sag_scale` is `1.0` for exact reference parity, and `> 1.0` for enhanced stage-2 aging when
/// `hunch` was not explicitly specified.
/// Returns crease vertex indices per mass name (ordered right-to-left by X).
pub fn apply_gravity(
    verts: &mut [Vec3],
    data: &PersonBodyData,
    is_male: bool,
    lv: &LeverValues,
    vol_faces: &[Vec<usize>],
    extra_vol_verts: &[Vec3],
    sag_scale: f64,
    auto_age: bool,
) -> HashMap<String, Vec<usize>> {
    let tris = fan_triangles(vol_faces);
    let age = age01(lv.age);
    let mut creases = HashMap::new();

    // (mass_name, sag_m, male_ok, female_ok) — reads the 7 exact L/R mass maps from levers.npz
    let specs: [(&str, f64, bool, bool); 7] = [
        ("breast_l", 0.075, false, true),
        ("breast_r", 0.075, false, true),
        ("chest_l", 0.040, true, false),
        ("chest_r", 0.040, true, false),
        ("belly", 0.060, true, true),
        ("buttock_l", 0.035, true, true),
        ("buttock_r", 0.035, true, true),
    ];

    let n = verts.len();
    let mut work = Vec::with_capacity(n + extra_vol_verts.len());
    work.extend_from_slice(verts);
    work.extend_from_slice(extra_vol_verts);

    for (name, sag_max, male_ok, female_ok) in specs {
        if (is_male && !male_ok) || (!is_male && !female_ok) {
            continue;
        }
        let w = &data.mass_maps[name];
        let mut w_sum = 0.0;
        let mut cen = Vec3::ZERO;
        for i in 0..n {
            if w[i] > 0.0 {
                w_sum += w[i];
                cen = cen.add(work[i].scale(w[i]));
            }
        }
        if w_sum <= 1e-12 {
            continue;
        }
        cen = cen.scale(1.0 / w_sum);

        let (size, firm) = mass_size_firmness(name, lv);
        // When `!auto_age` (explicit hunch / reference parity path), keep 100% exact reference formula!
        // On the engine's `auto_age` path, attenuate sharp mass-map droop on heavy/obese builds
        // where `apply_overweight_rule` & `apply_old_body` already model smooth fold-free soft
        // tissue — eliminating the horizontal male chest slit, rigid belly/buttock shelf rim,
        // and pointed female breast cone flaps while keeping natural age sag on thin/average!
        let excess_g = (lv.weight - 1.0).clamp(0.0, 1.0);
        let eff_scale = if !auto_age {
            1.0
        } else if name.starts_with("chest") {
            let w_atten = 1.0 - 0.75 * excess_g;
            sag_scale.min(0.18) * w_atten
        } else if name == "belly" {
            let w_atten = 1.0 - 0.82 * excess_g;
            sag_scale.min(0.55) * w_atten
        } else if name.starts_with("buttock") {
            let w_atten = 1.0 - 0.80 * excess_g;
            sag_scale.min(0.45) * w_atten
        } else {
            // Fade out cage gravity as the surface drape takes over.
            let bust_present = smoothstep((lv.bust / 0.45).clamp(0.0, 1.0));
            let b_sculpt = smoothstep(((lv.bust - 0.50) / 0.16).clamp(0.0, 1.0))
                .max(smoothstep(((lv.weight - 0.60) / 0.30).clamp(0.0, 1.0)) * bust_present);
            sag_scale.min(1.15) * bust_present * (1.0 - b_sculpt)
        };
        let sag = sag_max * size * (1.0 - firm) * (AGE0 + (1.0 - AGE0) * age) * eff_scale;
        let mut out_dir = Vec3::new(cen.x, 0.0, cen.z);
        let out_len = out_dir.length();
        out_dir = out_dir.scale(1.0 / (out_len + 1e-12));

        let before = mesh_volume(&work, &tris);
        let dir = DOWN.add(out_dir.scale(OUT - FLAT * (1.0 - firm) * age));
        for i in 0..n {
            if w[i] > 0.0 {
                work[i] = work[i].add(dir.scale(w[i] * sag));
            }
        }

        let normals = vertex_normals(&work, &tris);
        let mut k0 = 0.0_f64;
        let mut k1 = 0.002_f64;
        let mut e0 = mesh_volume(&work, &tris) - before;
        let mut trial = work.clone();
        for _ in 0..4 {
            for i in 0..n {
                trial[i] = if w[i] > 0.0 {
                    work[i].add(normals[i].scale(k1 * w[i]))
                } else {
                    work[i]
                };
            }
            let e1 = mesh_volume(&trial, &tris) - before;
            if (e1 - e0).abs() < 1e-12 {
                break;
            }
            let k_next = k1 - e1 * (k1 - k0) / (e1 - e0);
            k0 = k1;
            k1 = k_next;
            e0 = e1;
        }
        for i in 0..n {
            if w[i] > 0.0 {
                work[i] = work[i].add(normals[i].scale(k0 * w[i]));
            }
        }

        // Crease points: 0.05 < w < 0.5 below weighted centroid y, sorted by x.
        let mut cy_num = 0.0;
        let mut cy_den = 0.0;
        for i in 0..n {
            if w[i] > 0.04 {
                cy_num += work[i].y * w[i];
                cy_den += w[i];
            }
        }
        let cy = if cy_den > 0.0 { cy_num / cy_den } else { 0.0 };
        let mut ids: Vec<usize> = (0..n)
            .filter(|&i| w[i] > 0.05 && w[i] < 0.5 && work[i].y < cy)
            .collect();
        ids.sort_by(|&a, &b| work[a].x.total_cmp(&work[b].x).then(a.cmp(&b)));
        creases.insert(name.to_string(), ids);
    }

    verts.copy_from_slice(&work[..n]);
    creases
}

/// Port of `rules.self_check`: open edges, coincident vertices (`< 1e-5 m`), and face folds
/// (adjacent face normal dot product `< -0.2`).
pub fn self_check_poly(verts: &[Vec3], faces: &[Vec<usize>]) -> SelfCheckReport {
    let nf = faces.len();
    let mut normals = Vec::with_capacity(nf);
    let mut edges: HashMap<(usize, usize), Vec<usize>> = HashMap::with_capacity(nf * 4);
    for (fi, f) in faces.iter().enumerate() {
        let mut n = Vec3::ZERO;
        if f.len() == 4 {
            let p0 = verts[f[0]];
            let p1 = verts[f[1]];
            let p2 = verts[f[2]];
            let p3 = verts[f[3]];
            n = p1.sub(p0).cross(p2.sub(p0)).add(p3.sub(p2).cross(p0.sub(p2)));
        } else if f.len() >= 3 {
            let pts: Vec<Vec3> = f.iter().map(|&v| verts[v]).collect();
            n = newell_normal(&pts);
        }
        let l = n.length();
        normals.push(n.scale(1.0 / (l + 1e-15)));

        let m = f.len();
        for k in 0..m {
            let a = f[k];
            let b = f[(k + 1) % m];
            let key = if a < b { (a, b) } else { (b, a) };
            edges.entry(key).or_default().push(fi);
        }
    }

    let mut folded = vec![false; nf];
    let mut open_edges = 0usize;
    for fs in edges.values() {
        if fs.len() != 2 {
            open_edges += 1;
            continue;
        }
        if normals[fs[0]].dot(normals[fs[1]]) < -0.2 {
            folded[fs[0]] = true;
            folded[fs[1]] = true;
        }
    }
    let total_folds = folded.iter().filter(|&&b| b).count();

    // Spatial hash check for coincident vertices within 1e-5 m.
    let cell = 1e-5_f64;
    let inv = 1.0 / cell;
    let mut grid: HashMap<(i64, i64, i64), Vec<usize>> = HashMap::with_capacity(verts.len());
    for (i, p) in verts.iter().enumerate() {
        let k = (
            (p.x * inv).floor() as i64,
            (p.y * inv).floor() as i64,
            (p.z * inv).floor() as i64,
        );
        grid.entry(k).or_default().push(i);
    }
    let mut coincident = 0usize;
    let tol2 = cell * cell;
    for (i, p) in verts.iter().enumerate() {
        let kx = (p.x * inv).floor() as i64;
        let ky = (p.y * inv).floor() as i64;
        let kz = (p.z * inv).floor() as i64;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(bucket) = grid.get(&(kx + dx, ky + dy, kz + dz)) {
                        for &j in bucket {
                            if j > i && p.sub(verts[j]).length_sq() < tol2 {
                                coincident += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    SelfCheckReport {
        open_edges,
        coincident,
        total_folds,
        total_faces: nf,
    }
}

/// Port of `body.stretch`: cage edge lengths compared to the base cage of the same sex/anatomy.
pub fn cage_stretch(
    verts: &[Vec3],
    base_verts: &[Vec3],
    faces: &[Vec<usize>],
    data: &PersonBodyData,
) -> StretchReport {
    let mut edge_set: Vec<(usize, usize)> = Vec::with_capacity(faces.len() * 4);
    for f in faces {
        let m = f.len();
        for k in 0..m {
            let a = f[k];
            let b = f[(k + 1) % m];
            edge_set.push(if a < b { (a, b) } else { (b, a) });
        }
    }
    edge_set.sort_unstable();
    edge_set.dedup();

    let mut faults = 0usize;
    let mut worst_abs_log = -1.0_f64;
    let mut worst_ratio = 1.0_f64;
    let mut worst_v = 0usize;

    for &(a, b) in &edge_set {
        let l0 = base_verts[a].sub(base_verts[b]).length().max(1e-9);
        let l1 = verts[a].sub(verts[b]).length();
        let r = l1 / l0;
        if r < STRETCH_MIN || r > STRETCH_MAX {
            faults += 1;
        }
        let al = r.max(1e-9).ln().abs();
        if al > worst_abs_log {
            worst_abs_log = al;
            worst_ratio = r;
            worst_v = a;
        }
    }

    let min_y = verts
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);

    let ht = crate::person_head::head_topo();
    let (worst_part, worst_region) = if worst_v < data.n_verts {
        (
            data.part_names[data.point_part[worst_v] as usize].clone(),
            data.region_names[ht.point_region[worst_v] as usize].clone(),
        )
    } else if worst_v < ht.n_body_verts {
        (
            "head".to_string(),
            data.region_names[ht.point_region[worst_v] as usize].clone(),
        )
    } else {
        ("genitals".to_string(), "torso".to_string())
    };

    StretchReport {
        edges: edge_set.len(),
        faults,
        worst_ratio: round4(worst_ratio),
        worst_part,
        worst_region,
        worst_height_m: round4(verts[worst_v].y - min_y),
    }
}

// ---------------------------------------------------------------------------
// CC0 genital patch (`anatomy=True`, exact port of reference `ccgen.py`).
// ---------------------------------------------------------------------------

const REF_H: f64 = 1.75;
const SIX: [(i32, i32); 6] = [(-1, -1), (0, -1), (1, -1), (1, 1), (0, 1), (-1, 1)];
const PENIS0: [usize; 6] = [1087, 850, 280, 593, 797, 1401];
const SCROTUM0: [usize; 6] = [1087, 850, 280, 594, 47, 1402];

fn unit_vec(v: Vec3) -> Vec3 {
    let n = v.length();
    if n > 1e-12 {
        v.scale(1.0 / n)
    } else {
        Vec3::ZERO
    }
}

struct HolePatch {
    p: [[Vec3; 3]; 2],
    n: Vec3,
    bulge: f64,
}

impl HolePatch {
    fn new(ring_pts: &[Vec3; 6], normal: Vec3, bulge: f64) -> Self {
        let mut p = [[Vec3::ZERO; 3]; 2];
        for (idx, &(sd, rw)) in SIX.iter().enumerate() {
            let ri = if rw < 0 { 0 } else { 1 };
            let si = (sd + 1) as usize;
            p[ri][si] = ring_pts[idx];
        }
        Self { p, n: normal, bulge }
    }

    fn at(&self, s: f64, r: f64, lift: f64, chord: f64) -> Vec3 {
        let mid_top = self.p[0][1]
            .scale(1.0 - chord)
            .add(self.p[0][0].add(self.p[0][2]).scale(0.5 * chord));
        let mid_bot = self.p[1][1]
            .scale(1.0 - chord)
            .add(self.p[1][0].add(self.p[1][2]).scale(0.5 * chord));

        let (a_top, a_bot, b_top, b_bot, t) = if s <= 0.0 {
            (self.p[0][0], self.p[1][0], mid_top, mid_bot, s + 1.0)
        } else {
            (mid_top, mid_bot, self.p[0][2], self.p[1][2], s)
        };
        let w = (r + 1.0) * 0.5;
        let top = a_top.scale(1.0 - t).add(b_top.scale(t));
        let bot = a_bot.scale(1.0 - t).add(b_bot.scale(t));
        let base = top.scale(1.0 - w).add(bot.scale(w));
        let disp = self.bulge * (1.0 - r * r) * (1.0 - s * s * 0.5) + lift;
        base.add(self.n.scale(disp))
    }
}

/// Match reference `ccgen.build("f")`'s exact female hole-loop boundary smoothing (3 rounds x 0.5)
/// using only the 12 virtual ring-1 points around `PENIS0`/`SCROTUM0` (no 96-point tube stored).
/// Returns the 6 virtual upper-collar points for exact belly gravity volume parity.
pub fn apply_female_hole_border_smooth(
    verts: &mut [Vec3],
    data: &PersonBodyData,
    stature: f64,
) -> [Vec3; 6] {
    let k = stature / REF_H;
    let hole: [Vec3; 6] = std::array::from_fn(|i| verts[PENIS0[i]]);
    let mut n0 = newell_normal(&hole);
    if n0.z < 0.0 {
        n0 = n0.scale(-1.0);
    }
    let sh: [Vec3; 6] = std::array::from_fn(|i| verts[SCROTUM0[i]]);
    let mut ns = newell_normal(&sh);
    if ns.y > 0.0 {
        ns = ns.scale(-1.0);
    }

    // Virtual ring-1 of mons (6 pts) and vulva (6 pts)
    let pt_m = HolePatch::new(&hole, n0, 0.006 * k);
    let f_m = 0.15_f64;
    let t_m = f_m / 0.94_f64;
    let bump_m = 0.004 * k * t_m * t_m * (3.0 - 2.0 * t_m);
    let p1_pts: [Vec3; 6] = std::array::from_fn(|i| {
        let (sd, rw) = SIX[i];
        pt_m.at((sd as f64) * (1.0 - f_m), (rw as f64) * (1.0 - f_m), bump_m, 0.0)
    });

    let pt_v = HolePatch::new(&sh, ns, 0.005 * k);
    let f_v = 0.15_f64;
    let h_v = 0.005_f64;
    let chord_v = (f_v / 0.30_f64).min(1.0);
    let s1_pts: [Vec3; 6] = std::array::from_fn(|i| {
        let (sd_i, rw_i) = SIX[i];
        let sd = sd_i as f64;
        let rw = rw_i as f64;
        let g = if sd_i == 0 { 0.15 * f_v } else { 0.50 * f_v };
        let r = rw * (1.0 - g);
        let lift = if sd_i == 0 {
            h_v * 0.25
        } else {
            h_v * (1.0 - 0.80 * r * r)
        };
        pt_v.at(sd * (1.0 - f_v), r, lift * k, chord_v)
    });

    let base_n = verts.len();
    let mut p = Vec::with_capacity(base_n + 12);
    p.extend_from_slice(verts);
    p.extend_from_slice(&p1_pts);
    p.extend_from_slice(&s1_pts);

    let mut nb: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for &i in PENIS0.iter().chain(SCROTUM0.iter()) {
        nb.entry(i).or_default();
    }
    for f in &data.faces[..data.n_body_faces] {
        let m = f.len();
        for idx in 0..m {
            let a = f[idx];
            let b = f[(idx + 1) % m];
            if let Some(s) = nb.get_mut(&a) {
                s.insert(b);
            }
            if let Some(s) = nb.get_mut(&b) {
                s.insert(a);
            }
        }
    }
    for idx in 0..6 {
        nb.get_mut(&PENIS0[idx]).unwrap().insert(base_n + idx);
        nb.get_mut(&SCROTUM0[idx]).unwrap().insert(base_n + 6 + idx);
        let next = (idx + 1) % 6;
        let prev = (idx + 5) % 6;
        nb.get_mut(&PENIS0[idx]).unwrap().insert(PENIS0[next]);
        nb.get_mut(&PENIS0[idx]).unwrap().insert(PENIS0[prev]);
        nb.get_mut(&SCROTUM0[idx]).unwrap().insert(SCROTUM0[next]);
        nb.get_mut(&SCROTUM0[idx]).unwrap().insert(SCROTUM0[prev]);
    }

    for _ in 0..3 {
        let mut updates: Vec<(usize, Vec3)> = Vec::with_capacity(nb.len());
        for (&i, nbs) in &nb {
            let mut mean = Vec3::ZERO;
            for &j in nbs {
                mean = mean.add(p[j]);
            }
            mean = mean.scale(1.0 / (nbs.len() as f64));
            updates.push((i, p[i].add(mean.sub(p[i]).scale(0.5))));
        }
        for (i, v) in updates {
            p[i] = v;
        }
    }
    verts.copy_from_slice(&p[..base_n]);
    p1_pts
}

/// Compute the 6 male root-ring collar points (`penis1` in reference `genitals.py`) so male `belly`
/// gravity volume-preservation matches reference `ccgen.build("m")` to `< 0.0005 mm` across all levers.
pub fn male_gravity_collar_pts(verts: &[Vec3], stature: f64) -> [Vec3; 6] {
    let k = stature / REF_H;
    let hole: [Vec3; 6] = std::array::from_fn(|i| verts[PENIS0[i]]);
    let mut c0 = Vec3::ZERO;
    for p in hole {
        c0 = c0.add(p);
    }
    c0 = c0.scale(1.0 / 6.0);
    let mut n0 = newell_normal(&hole);
    if n0.z < 0.0 {
        n0 = n0.scale(-1.0);
    }
    let x_dir = unit_vec(Vec3::new(1.0, 0.0, 0.0).sub(n0.scale(n0.x)));
    let v_dir = n0.cross(x_dir);
    let lower = hole[0].add(hole[2]).scale(0.5);
    let root = lower.add(c0.sub(lower).scale(0.15));
    let rad = 0.0150 * k * 1.25;
    let flat = 0.70_f64;
    const SIX_ANGLE: [f64; 6] = [-150.0, -90.0, -30.0, 30.0, 90.0, 150.0];
    std::array::from_fn(|i| {
        let a = SIX_ANGLE[i].to_radians();
        root.add(x_dir.scale(rad * a.cos()))
            .add(v_dir.scale(rad * flat * a.sin()))
    })
}

/// Build the 6-quad collar around `PENIS0` using the 6 virtual upper ring-1 points at `base_n..base_n+6`.
pub fn female_gravity_collar_faces(data: &PersonBodyData) -> Vec<Vec<usize>> {
    let base_n = data.n_verts;
    let mut faces = Vec::with_capacity(data.n_body_faces + 6);
    faces.extend_from_slice(&data.faces[..data.n_body_faces]);
    for i in 0..6 {
        let j = (i + 1) % 6;
        faces.push(vec![PENIS0[i], PENIS0[j], base_n + j, base_n + i]);
    }
    faces
}

/// Exact port of reference `ccgen._hole_frame`: returns `([Ex, Ev, En], [lx, lv])` from the 8 `HOLE_LOOP` points.
fn hole_frame(p_hole: &[Vec3; 8]) -> ([Vec3; 3], [f64; 2]) {
    let right = p_hole[0].add(p_hole[1]).add(p_hole[2]).scale(1.0 / 3.0);
    let left = p_hole[4].add(p_hole[5]).add(p_hole[6]).scale(1.0 / 3.0);
    let top = p_hole[7];
    let back = p_hole[3];
    let vx = left.sub(right);
    let lx = vx.length();
    let ex = vx.scale(1.0 / lx.max(1e-12));
    let vv = top.sub(back);
    let lv = vv.length();
    let ev = unit_vec(vv.sub(ex.scale(vv.dot(ex))));
    let mut en = unit_vec(ev.cross(ex));
    if en.z - en.y < 0.0 {
        en = en.scale(-1.0);
    }
    ([ex, ev, en], [lx, lv])
}

/// Place the single smooth crotch cap center vertex (`850`) smoothly on the convex continuation
/// of the 8-point crotch hole (`HOLE_LOOP`) for `anatomy=False`, preventing the inward dimple
/// present in the raw male base table while keeping all other 1,620 body points untouched.
pub fn place_smooth_cap_center(verts: &mut [Vec3], data: &PersonBodyData, stature: f64) {
    let h: [Vec3; 8] = std::array::from_fn(|i| verts[data.hole_loop[i]]);
    let ([_, _, en], _) = hole_frame(&h);
    // Average of the 4 mid-edge points of HOLE_LOOP (1087, 47, 280, 797) + gentle outward bulge
    let mids = h[1].add(h[3]).add(h[5]).add(h[7]).scale(0.25);
    let bulge = 0.012 * (stature / REF_H);
    verts[850] = mids.add(en.scale(bulge));
}

/// Exact port of reference `ccgen.build`: splice the sex-specific CC0 pure-quad genital cage onto the
/// 1,621 body vertices (`0..1620`), reusing point 850 as an interior genital point and appending
/// the sex's genital vertices (`1,961` total for male, `1,893` for female).
pub fn apply_ccgen_patch(
    body_verts: &[Vec3],
    body_faces: &[Vec<usize>],
    patch: &SexAnatomyPatch,
) -> (Vec<Vec3>, Vec<Vec<usize>>) {
    let mut verts = vec![Vec3::ZERO; patch.n_total];
    verts[..body_verts.len()].copy_from_slice(body_verts);

    let p_hole: [Vec3; 8] = std::array::from_fn(|i| verts[patch.hole_ids[i]]);
    let ([ex, ev, en], cur_len) = hole_frame(&p_hole);
    let sx = cur_len[0] / patch.base_len[0].max(1e-9);
    let sv = cur_len[1] / patch.base_len[1].max(1e-9);
    let sn = 0.5 * (sx + sv);

    for (fi, &vid) in patch.free_ids.iter().enumerate() {
        let w = &patch.weights[fi];
        let mut anchor = Vec3::ZERO;
        for j in 0..8 {
            anchor = anchor.add(p_hole[j].scale(w[j]));
        }
        let off = patch.offsets[fi];
        let disp = ex
            .scale(off.x * sx)
            .add(ev.scale(off.y * sv))
            .add(en.scale(off.z * sn));
        verts[vid] = anchor.add(disp);
    }

    let mut faces = Vec::with_capacity(body_faces.len() + patch.gen_faces.len());
    faces.extend_from_slice(body_faces);
    faces.extend_from_slice(&patch.gen_faces);
    (verts, faces)
}

/// Deform the adult male `ccgen` genital cage (`1,961` vertices) according to the `penis=` dial
/// (`0..1` across Veale et al. 2015 flaccid length & girth) combined with an optional
/// `regions["penis"]` dial (`size`, `length`, `girth`, `width`, `depth`, `move`).
///
/// - When `auto_age == false` (explicit `hunch=`, reference parity mode) AND `penis == 0.5` AND
///   `penis_region` is identity: strict `0.0000 mm` no-op preserving exact reference `ccgen.build`
///   parity (`<= 0.01 mm`).
/// - On the engine's default path (`auto_age == true`), drapes the flaccid shaft under gravity
///   along a smooth C² centerline curve close in front of a naturally proportioned scrotum, with
///   large sizes (`penis=3, 5`, `length=3x`) hanging smoothly downward against the front of the
///   thighs rather than jutting forward like a stiff rod.
pub fn apply_penis_dial_and_region(
    verts: &mut [Vec3],
    penis: f64,
    penis_region: Option<&RegionDial>,
    auto_age: bool,
    stature: f64,
) {
    if verts.len() < 1961 {
        return;
    }
    let reg = penis_region.copied().unwrap_or_default();
    if !auto_age && (penis - 0.5).abs() <= 1e-12 && reg.is_identity() {
        return;
    }

    let k = (stature / REF_H).max(0.25);

    // Veale et al. 2015 adult flaccid range (5th-95th pct around 9.16 cm length / 9.31 cm girth):
    // penis=0.0 -> 0.72x length, 0.84x girth; penis=0.5 -> 1.00x; penis=1.0 -> 1.28x length, 1.16x girth.
    let len_d = (1.0 + 0.56 * (penis - 0.5)).max(0.20);
    let girth_d = (1.0 + 0.32 * (penis - 0.5)).max(0.30);

    let base_len_boost = if auto_age { 1.12 } else { 1.0 };
    let len_s = (base_len_boost * len_d * reg.size * reg.length).max(0.20);
    let rad_x = (girth_d * reg.size * reg.girth * reg.width).max(0.30);
    let rad_z = (girth_d * reg.size * reg.girth * reg.depth).max(0.30);
    let mv = reg.move_xyz;

    const RING0: [usize; 12] = [
        1646, 1647, 1648, 1649, 1654, 1655, 1650, 1658, 1659, 1651, 1652, 1653,
    ];
    const ROOT_EXTRA: [usize; 4] = [1656, 1657, 1660, 1661];
    const TIP_CAP: [usize; 3] = [1818, 1819, 1820];
    const SCROTUM_BORDER: [usize; 11] = [
        1822, 1823, 1824, 1825, 1826, 1830, 1833, 1834, 1837, 1838, 1841,
    ];

    let orig = verts.to_vec();
    let mut rings: [[usize; 12]; 14] = [[0; 12]; 14];
    rings[0] = RING0;
    for r in 1..14 {
        let base = 1662 + (r - 1) * 12;
        for j in 0..12 {
            rings[r][j] = base + j;
        }
    }

    let mut c_old = [Vec3::ZERO; 14];
    let mut r_old = [0.0_f64; 14];
    for r in 0..14 {
        let mut s = Vec3::ZERO;
        for &vid in &rings[r] {
            s = s.add(orig[vid]);
        }
        c_old[r] = s.scale(1.0 / 12.0);
        let mut rad = 0.0;
        for &vid in &rings[r] {
            rad += orig[vid].sub(c_old[r]).length();
        }
        r_old[r] = rad / 12.0;
    }

    // 1. Scrotum (1821..=1960) FIRST so the hanging shaft drapes cleanly right in front of it.
    let size_metric = 0.5 * (len_d * reg.size * reg.length.powf(0.65) + 0.5 * (rad_x + rad_z));
    let s_scr = (1.0 + 0.42 * (size_metric - 1.0)).clamp(0.50, 2.35);
    let mut c_scr = Vec3::ZERO;
    for &b in &SCROTUM_BORDER {
        c_scr = c_scr.add(orig[b]);
    }
    c_scr = c_scr.scale(1.0 / (SCROTUM_BORDER.len() as f64));

    for vid in 1821..=1960 {
        let p = orig[vid];
        let mut min_d = f64::INFINITY;
        for &b in &SCROTUM_BORDER {
            min_d = min_d.min(p.sub(orig[b]).length());
        }
        let w = smoothstep((min_d / (0.015 * k)).clamp(0.0, 1.0));
        if w <= 1e-6 {
            continue;
        }
        if auto_age {
            let rel = p.sub(c_scr);
            let u_low = smoothstep(((c_scr.y - p.y) / (0.015 * k)).clamp(0.0, 1.0));
            let u_fwd = smoothstep(((p.z - (c_scr.z - 0.010 * k)) / (0.028 * k)).clamp(0.0, 1.0));
            let sx = 1.0 + w * (0.14 + 0.28 * (s_scr - 1.0));
            let sy = 1.0 + w * (0.78 + 0.45 * (s_scr - 1.0));
            let sz = 1.0 + w * (0.18 + 0.24 * (s_scr - 1.0));
            // Hang smoothly downward underneath the pubic base (not jutting forward into the shaft!).
            let drop_y = -0.025 * k * s_scr * (0.30 + 0.70 * u_low) * w;
            let fwd_z = 0.008 * k * (0.65 + 0.35 * s_scr.min(1.5)) * (0.25 + 0.75 * u_fwd) * w;
            verts[vid] = Vec3::new(
                c_scr.x + rel.x * sx,
                c_scr.y + rel.y * sy + drop_y,
                c_scr.z + rel.z * sz + fwd_z,
            )
            .add(mv.scale(0.35 * w));
        } else {
            let sc = 1.0 + w * (s_scr - 1.0);
            verts[vid] = c_scr.add(p.sub(c_scr).scale(sc)).add(mv.scale(0.35 * w));
        }
    }

    // 2. Measure the deformed scrotum front & anterior thigh surface from `verts[0..1621]` so
    //    the flaccid shaft hangs flush against them with zero cantilever gap or thigh clipping.
    let droop_w = if auto_age {
        1.0
    } else {
        smoothstep(((len_s - 1.0) / 0.55).clamp(0.0, 1.0))
    };

    // Baseline anterior thigh plane z_thigh_front (upper-to-mid thigh front surface in standing pose).
    let y_c0 = c_old[0].y;
    let mut thigh_zs: Vec<f64> = Vec::new();
    for &bp in &verts[..1621] {
        if bp.y >= y_c0 - 0.40 * k && bp.y <= y_c0 - 0.04 * k && bp.x.abs() <= 0.13 * k && bp.z > 0.0 {
            thigh_zs.push(bp.z);
        }
    }
    thigh_zs.sort_by(|a, b| a.total_cmp(b));
    let z_thigh_plane = if thigh_zs.is_empty() {
        c_old[0].z - 0.012 * k
    } else {
        thigh_zs[(thigh_zs.len() * 88) / 100]
    };

    // Support surface directly behind the hanging shaft: scrotum upper-front + anterior thigh plane.
    let support_front_z = |y: f64, half_x: f64| -> f64 {
        let mut z_scr = f64::NEG_INFINITY;
        for &sp in &verts[1821..=1960] {
            if (sp.y - y).abs() <= 0.018 * k && sp.x.abs() <= half_x + 0.012 * k {
                if sp.z > z_scr {
                    z_scr = sp.z;
                }
            }
        }
        // Cap scrotum push-out gently behind the anterior pubic plane so thick shafts hug the body.
        let z_scr_eff = if z_scr.is_finite() {
            z_scr.min(c_old[0].z + 0.002 * k)
        } else {
            f64::NEG_INFINITY
        };
        let mut z_body = f64::NEG_INFINITY;
        for &bp in &verts[..1621] {
            if (bp.y - y).abs() <= 0.028 * k && bp.x.abs() <= half_x + 0.018 * k && bp.z > 0.0 {
                if bp.z > z_body {
                    z_body = bp.z;
                }
            }
        }
        let z_base = z_scr_eff.max(z_body);
        let below_scr = smoothstep(((c_scr.y - 0.030 * k - y) / (0.040 * k)).clamp(0.0, 1.0));
        let z_th = z_thigh_plane - 0.003 * k;
        if z_base.is_finite() {
            z_base.max(z_base + below_scr * (z_th - z_base))
        } else {
            z_th
        }
    };

    // 3. Build C² gravity-draped centerline `c_new[0..14]` hugging the scrotum & front of the thighs.
    let mut ds = [0.0_f64; 14];
    let mut cum = [0.0_f64; 14];
    for r in 1..14 {
        ds[r] = c_old[r].sub(c_old[r - 1]).length() * len_s;
        cum[r] = cum[r - 1] + ds[r];
    }
    let l_tot = cum[13].max(1e-6);

    let mut c_lin = [Vec3::ZERO; 14];
    c_lin[0] = c_old[0];
    for r in 1..14 {
        c_lin[r] = c_lin[r - 1].add(c_old[r].sub(c_old[r - 1]).scale(len_s));
    }

    let mut c_grav = [Vec3::ZERO; 14];
    c_grav[0] = c_old[0];
    for r in 1..14 {
        let ramp = match r {
            0 => 0.18,
            1 => 0.58,
            2 => 0.86,
            _ => 1.0,
        };
        let rx_r = r_old[r] * (1.0 + ramp * (rad_x - 1.0));
        let rz_r = r_old[r] * (1.0 + ramp * (rad_z - 1.0));
        // Estimate provisional y straight down from previous ring, then target flush resting z!
        let y_est = c_grav[r - 1].y - ds[r];
        let z_sup = support_front_z(y_est, rx_r);
        // Natural resting z: posterior shaft wall gently contacts scrotum/thighs (1-2 mm clearance),
        // with a smooth ramp from pubic root `c_old[0].z` over the first ~35 mm of arc so there is
        // NEVER a horizontal cantilever step!
        let z_rest = z_sup + rz_r + 0.0015 * k;
        let root_blend = smoothstep((cum[r] / (0.042 * k).min(0.45 * l_tot).max(0.015 * k)).clamp(0.0, 1.0));
        let z_target = c_old[0].z * (1.0 - root_blend) + z_rest * root_blend;
        // Limit step slope so the shaft curves gracefully downward without kinking.
        let max_dz_fwd = ds[r] * 0.42;
        let max_dz_back = ds[r] * 0.28;
        let dz = (z_target - c_grav[r - 1].z).clamp(-max_dz_back, max_dz_fwd);
        let dy = -(ds[r] * ds[r] - dz * dz).max((0.60 * ds[r]).powi(2)).sqrt();
        let mut cand = Vec3::new(c_old[r].x, c_grav[r - 1].y + dy, c_grav[r - 1].z + dz);
        // Guarantee posterior wall never penetrates body/thighs.
        let z_floor = support_front_z(cand.y, rx_r) + rz_r + 0.0010 * k;
        if cand.z < z_floor {
            let dz2 = (z_floor - c_grav[r - 1].z).min(ds[r] * 0.65);
            let dy2 = -(ds[r] * ds[r] - dz2 * dz2).max((0.50 * ds[r]).powi(2)).sqrt();
            cand.y = c_grav[r - 1].y + dy2;
            cand.z = (c_grav[r - 1].z + dz2).max(z_floor);
        }
        c_grav[r] = cand;
    }

    // Light C² centerline smoothing on interior rings while preserving root & flush support contact.
    for _ in 0..4 {
        let prev = c_grav;
        for r in 2..13 {
            let avg = prev[r - 1].add(prev[r + 1]).scale(0.5);
            let mut sm = prev[r].add(avg.sub(prev[r]).scale(0.35));
            let ramp = if r == 2 { 0.86 } else { 1.0 };
            let rx_r = r_old[r] * (1.0 + ramp * (rad_x - 1.0));
            let rz_r = r_old[r] * (1.0 + ramp * (rad_z - 1.0));
            let z_floor = support_front_z(sm.y, rx_r) + rz_r + 0.0010 * k;
            sm.z = sm.z.max(z_floor);
            c_grav[r] = sm;
        }
    }

    let mut c_new = [Vec3::ZERO; 14];
    for r in 0..14 {
        c_new[r] = c_lin[r].add(c_grav[r].sub(c_lin[r]).scale(droop_w));
    }

    // 4. Twist-free sagittal frame transport from `(ex_old, ep_old, t_old)` -> `(ex_new, ep_new, t_new)`.
    let compute_tangents = |cs: &[Vec3; 14]| -> [Vec3; 14] {
        let mut t = [Vec3::ZERO; 14];
        for r in 0..14 {
            let d = if r == 0 {
                cs[1].sub(cs[0])
            } else if r == 13 {
                cs[13].sub(cs[12])
            } else {
                cs[r + 1].sub(cs[r - 1])
            };
            let l = d.length();
            t[r] = if l > 1e-12 {
                d.scale(1.0 / l)
            } else {
                Vec3::new(0.0, -1.0, 0.0)
            };
        }
        t
    };
    let t_old = compute_tangents(&c_old);
    let mut t_new = compute_tangents(&c_new);
    // Keep ring 0 orientation flush with the pubic seam; blend orientation smoothly across rings 1..3.
    t_new[0] = t_old[0];
    t_new[1] = unit_vec(t_old[1].scale(0.55).add(t_new[1].scale(0.45)));
    t_new[2] = unit_vec(t_old[2].scale(0.20).add(t_new[2].scale(0.80)));

    let ring_frame = |t: Vec3| -> (Vec3, Vec3) {
        let x_raw = Vec3::new(1.0, 0.0, 0.0).sub(t.scale(t.x));
        let ex = if x_raw.length() > 1e-9 {
            x_raw.normalize()
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let ep = t.cross(ex).normalize();
        (ex, ep)
    };

    let ct_scale_max = len_s.clamp(0.40, 1.45);
    for r in 0..14 {
        let (ex_o, ep_o) = ring_frame(t_old[r]);
        let (ex_n, ep_n) = ring_frame(t_new[r]);
        let ramp = match r {
            0 => 0.18,
            1 => 0.58,
            2 => 0.86,
            _ => 1.0,
        };
        let rx_s = 1.0 + ramp * (rad_x - 1.0);
        let rz_s = 1.0 + ramp * (rad_z - 1.0);
        let ct_s = 1.0 + ramp * (ct_scale_max - 1.0);
        let mv_w = smoothstep((r as f64) / 2.0);
        for &vid in &rings[r] {
            let rel = orig[vid].sub(c_old[r]);
            let cx = rel.dot(ex_o);
            let cp = rel.dot(ep_o);
            let ct = rel.dot(t_old[r]);
            verts[vid] = c_new[r]
                .add(ex_n.scale(cx * rx_s))
                .add(ep_n.scale(cp * rz_s))
                .add(t_new[r].scale(ct * ct_s))
                .add(mv.scale(mv_w));
        }
    }

    // Gentle root collar transition on the 4 base-junction vertices.
    {
        let (ex_o, ep_o) = ring_frame(t_old[0]);
        let rx_s = 1.0 + 0.15 * (rad_x - 1.0);
        let rz_s = 1.0 + 0.15 * (rad_z - 1.0);
        for &vid in &ROOT_EXTRA {
            let rel = orig[vid].sub(c_old[0]);
            let cx = rel.dot(ex_o);
            let cp = rel.dot(ep_o);
            let ct = rel.dot(t_old[0]);
            verts[vid] = c_new[0]
                .add(ex_o.scale(cx * rx_s))
                .add(ep_o.scale(cp * rz_s))
                .add(t_old[0].scale(ct));
        }
    }

    // Glans tip cap follows ring 13 cleanly along `t_new[13]`.
    {
        let (ex_o, ep_o) = ring_frame(t_old[13]);
        let (ex_n, ep_n) = ring_frame(t_new[13]);
        let tip_ct_s = len_s.clamp(0.40, 1.80);
        for &vid in &TIP_CAP {
            let rel = orig[vid].sub(c_old[13]);
            let cx = rel.dot(ex_o);
            let cp = rel.dot(ep_o);
            let ct = rel.dot(t_old[13]);
            verts[vid] = c_new[13]
                .add(ex_n.scale(cx * rad_x))
                .add(ep_n.scale(cp * rad_z))
                .add(t_new[13].scale(ct * tip_ct_s))
                .add(mv);
        }
    }
}

// ---------------------------------------------------------------------------
// Stage 2 procedural body rules:
// - Extended weight above 1.0 (heavy-set -> obese -> very obese) and below 0.0 (thin -> gaunt)
// - Strengthened old-body aging (shoulders, waist, buttocks, limbs, face/neck)
// ---------------------------------------------------------------------------

fn closest_on_seg(p: Vec3, a: Vec3, b: Vec3) -> (Vec3, f64) {
    let ab = b.sub(a);
    let l2 = ab.length_sq();
    let t = if l2 > 1e-18 {
        (p.sub(a).dot(ab) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (a.add(ab.scale(t)), t)
}

fn is_head_region(reg: &str) -> bool {
    matches!(reg, "head" | "mouth" | "nose" | "ear_l" | "ear_r")
}

/// Fat rule beyond MakeHuman's weight=1.0 (`weight` in `1.0..=2.0`: heavy-set -> obese -> very obese).
/// Follows ANSUR II / NHANES BMI 35-44 girth proportions: fat sits everywhere in proportion —
/// broad back, wide flanks, soft continuous belly-to-chest/hip curve (with midline-only crotch
/// guard so outer hips/belly/buttocks NEVER form a hard shelf), heavy thighs (nearly touching),
/// sturdy calves/ankles/feet, heavy upper arms/forearms/hands, thick neck, full round cheeks &
/// smooth double chin, and age-modulated firmness (firm & high at 25, heavy sag at 70-85).
/// Leaves `weight <= 1.0` completely untouched for 100% reference parity.
pub fn apply_overweight_rule(
    verts: &mut [Vec3],
    joints: &[Vec3],
    data: &PersonBodyData,
    is_male: bool,
    weight: f64,
    age_years: f64,
    stature: f64,
) {
    let raw_ex = (weight - 1.0).max(0.0);
    if raw_ex <= 1e-9 {
        return;
    }
    let excess = if raw_ex <= 1.0 {
        raw_ex
    } else {
        // Soft extrapolation past weight=2.0 (e.g. weight=3.0 -> excess=1.42) so body grows
        // visibly heavier without self-intersecting thighs or cheeks.
        1.0 + 0.55 * (raw_ex - 1.0).tanh()
    };
    let k = stature / REF_H;
    // Young (25) heavy/obese fat sits completely firm & high (hang_age = 0.0 at <= 28);
    // older (65-85) hangs clearly low and soft (hang_age -> 1.0 at 70+).
    let hang_age = smoothstep(((age_years - 28.0) / 42.0).clamp(0.0, 1.0));
    let young_f = smoothstep(((36.0 - age_years) / 11.0).clamp(0.0, 1.0));
    let elder_f = smoothstep(((age_years - 54.0) / 28.0).clamp(0.0, 1.0));
    let pel = joints[data.joint_index["pelvis"]];
    let s1 = joints[data.joint_index["spine-1"]];
    let s2 = joints[data.joint_index["spine-2"]];
    let neck = joints[data.joint_index["neck"]];
    let head = joints[data.joint_index["head"]];
    let l_sh = joints[data.joint_index["l-shoulder"]];
    let r_sh = joints[data.joint_index["r-shoulder"]];
    let l_el = joints[data.joint_index["l-elbow"]];
    let r_el = joints[data.joint_index["r-elbow"]];
    let l_wr = joints[data.joint_index["l-hand"]];
    let r_wr = joints[data.joint_index["r-hand"]];
    let l_hip = joints[data.joint_index["l-upper-leg"]];
    let r_hip = joints[data.joint_index["r-upper-leg"]];
    let l_kn = joints[data.joint_index["l-knee"]];
    let r_kn = joints[data.joint_index["r-knee"]];
    let l_an = joints[data.joint_index["l-ankle"]];
    let r_an = joints[data.joint_index["r-ankle"]];

    let hole_set: BTreeSet<usize> = data.hole_loop.iter().copied().chain(std::iter::once(850)).collect();
    let m_chest_l = &data.mass_maps["chest_l"];
    let m_chest_r = &data.mass_maps["chest_r"];
    let m_butt_l = &data.mass_maps["buttock_l"];
    let m_butt_r = &data.mass_maps["buttock_r"];

    let y_pel = pel.y;
    // High firm belly center on young (25), clearly lower hanging belly on older (65-85).
    let y_belly = y_pel + (0.64 - 0.24 * hang_age) * (s2.y - y_pel);
    let y_neck = neck.y;
    let y_jaw = y_neck + 0.25 * (head.y - y_neck);
    let span_torso = (y_neck - y_pel).max(0.20);

    let orig = verts.to_vec();
    let n = verts.len();
    let mut deltas = vec![Vec3::ZERO; n];

    // Smooth continuous head/neck displacement field (shared across head, mouth, nose, ears).
    // Young heavy gets firm round cheeks & smooth chin (zero droop); old heavy gets clear jowls & neck wattle.
    let head_fat_delta = |p: Vec3| -> Vec3 {
        let mut d = Vec3::ZERO;
        let y_eye = y_neck + 0.62 * (head.y - y_neck);
        let below_eyes = smoothstep(((y_eye - p.y) / (0.095 * k)).clamp(0.0, 1.0));
        if below_eyes <= 1e-6 {
            return d;
        }
        let r_vec = Vec3::new(p.x, 0.0, p.z - neck.z);
        let r_dir = unit_vec(r_vec);
        let jaw_w = smoothstep(((y_jaw + 0.055 * k - p.y) / (0.10 * k)).clamp(0.0, 1.0));
        let lateral = smoothstep((p.x.abs() / (0.042 * k)).clamp(0.0, 1.0));
        let cheek_mag = (0.016 * below_eyes * lateral + 0.020 * jaw_w) * k * excess;
        d = d.add(r_dir.scale(cheek_mag));
        let sub_y = smoothstep(((y_jaw - 0.002 * k - p.y) / (0.055 * k)).clamp(0.0, 1.0))
            * smoothstep(((p.y - (y_neck - 0.05 * k)) / (0.055 * k)).clamp(0.0, 1.0));
        let front_f = ((p.z - neck.z) / (0.06 * k)).clamp(0.0, 1.0);
        // Zero downward droop at age 25 (hang_age = 0), clear soft jowl/neck wattle at 65-85
        d.y -= (0.018 * hang_age) * k * excess * sub_y * front_f;
        d.z += (0.005 + 0.010 * hang_age) * k * excess * sub_y * front_f;
        d
    };

    for i in 0..n {
        if hole_set.contains(&i) {
            continue;
        }
        let p = orig[i];
        let reg = data.region_names[data.point_region[i] as usize].as_str();
        let mut d = Vec3::ZERO;

        if is_head_region(reg) {
            d = head_fat_delta(p);
        } else {
            match reg {
                "torso" => {
                    let fy = ((p.y - y_pel) / span_torso).clamp(0.0, 1.0);
                    let cz = pel.z + (neck.z - pel.z) * fy;
                    let r_vec = Vec3::new(p.x, 0.0, p.z - cz);
                    let r_dir = unit_vec(r_vec);
                    // Tight midline-only crotch hole guard so outer hips, lower belly, and buttocks
                    // flow seamlessly into upper thighs with ZERO horizontal shelf ring!
                    let hole_prox_x = 1.0 - smoothstep(((p.x.abs() - 0.018 * k) / (0.036 * k)).clamp(0.0, 1.0));
                    let hole_prox_y = 1.0 - smoothstep(((p.y - (y_pel - 0.11 * k)) / (0.06 * k)).clamp(0.0, 1.0));
                    let hole_prox_z = 1.0 - smoothstep(((p.z - (pel.z + 0.02 * k)).abs() / (0.07 * k)).clamp(0.0, 1.0));
                    let crotch_guard = 1.0 - hole_prox_x * hole_prox_y * (0.35 + 0.65 * hole_prox_z);

                    let neck_taper = smoothstep(((y_neck + 0.02 * k - p.y) / (0.10 * k)).clamp(0.0, 1.0));
                    let front_f = ((p.z - cz) / (0.09 * k)).clamp(0.0, 1.0);
                    let side_f = (p.x.abs() / (0.12 * k)).clamp(0.0, 1.0);
                    let back_f = ((cz - p.z) / (0.09 * k)).clamp(0.0, 1.0);

                    // 1. Taper torso expansion toward the lower pelvis to blend into the thighs.
                    let hip_match = 0.78 + 0.22 * smoothstep(((p.y - (y_pel - 0.14 * k)) / (0.18 * k)).clamp(0.0, 1.0));
                    let back_atten = 1.0 - 0.45 * elder_f * smoothstep(((p.y - s1.y) / (0.18 * k)).clamp(0.0, 1.0));
                    let sex_side_hip = if is_male {
                        // Broad-shouldered masculine apple torso: fuller upper chest/shoulders,
                        // narrower outer lower hips so obese 25yo men never read pear-shaped/female!
                        let up_t = smoothstep(((p.y - s1.y) / (0.24 * k)).clamp(0.0, 1.0));
                        0.72 + 0.42 * up_t
                    } else {
                        1.04
                    };
                    let base_torso = (0.044 * (0.72 + 0.28 * side_f) * hip_match * sex_side_hip
                        + 0.010 * back_f * back_atten * hip_match)
                        * neck_taper
                        * crotch_guard;
                    d = d.add(r_dir.scale(k * excess * base_torso));

                    // 2. Smooth continuous abdomen dome (wide vertical sigma = 0.36 m, blending
                    //    smoothly down into upper thighs with ZERO horizontal shelf rim!)
                    let dy_b = (p.y - y_belly) / (0.36 * k);
                    let w_by = (-dy_b * dy_b).exp();
                    let belly_under = smoothstep(((p.y - (y_pel - 0.18 * k)) / (0.22 * k)).clamp(0.0, 1.0));
                    let belly_out = (0.028 * front_f * belly_under
                        + 0.013 * side_f * hip_match * (if is_male { 0.85 } else { 1.05 })
                        + 0.008 * back_f * back_atten * hip_match)
                        * w_by
                        * crotch_guard;
                    d = d.add(r_dir.scale(k * excess * belly_out));

                    // Age-modulated lower belly shape:
                    // - Young (25): gentle firm upward lift (zero apron droop, smooth curve into pubis/thighs)
                    // - Old (65-85): clearly low, soft hanging belly (smoothly curved, NO sharp overhang shelf!)
                    let dy_apron = (p.y - (y_pel + 0.09 * k)) / (0.23 * k);
                    let apron_w = (-dy_apron * dy_apron).exp() * front_f * belly_under * crotch_guard;
                    d.y += (0.008 * young_f - 0.020 * hang_age) * k * excess * apron_w;
                    d.z += (0.004 + 0.012 * hang_age) * k * excess * apron_w;

                    // 3. Broad masculine upper torso/shoulders/chest on male (never pointed female-like
                    //    mounds!); female full rounded breast dome is applied smoothly after smoothing!
                    if is_male {
                        let up_chest = smoothstep(((p.y - (s1.y + 0.02 * k)) / (0.18 * k)).clamp(0.0, 1.0))
                            * neck_taper;
                        d.x += p.x.signum() * 0.024 * k * excess * side_f * up_chest;
                        d.z += 0.015 * k * excess * front_f * up_chest;
                        let mc = m_chest_l[i].max(m_chest_r[i]);
                        if mc > 0.0 {
                            // Gently flatten & broaden pectoral mass so obese young men don't get breasts
                            d = d.add(r_dir.scale(0.008 * k * excess * mc));
                            d.y -= 0.004 * hang_age * k * excess * mc;
                        }
                    }

                    // 4. Smoothly blended hips and buttocks.
                    let dy_hip = (p.y - (y_pel - 0.07 * k)) / (0.26 * k);
                    let w_hip = (-dy_hip * dy_hip).exp() * crotch_guard;
                    let mbt = m_butt_l[i].max(m_butt_r[i]);
                    let hip_s = if is_male { 0.62 } else { 1.08 };
                    d = d.add(r_dir.scale((0.018 * hip_s * w_hip * (0.45 + 0.55 * side_f) + 0.009 * mbt) * k * excess));
                    d.y += (0.006 * young_f - 0.005 * hang_age) * k * excess * mbt;

                    // 5. Upper back fullness (attenuated on elderly heavy so kyphosis never stacks into a huge hump!)
                    let dy_ub = (p.y - s2.y) / (0.15 * k);
                    let w_ub = (-dy_ub * dy_ub).exp() * back_f;
                    let ub_scale = 1.0 - 0.68 * elder_f;
                    d = d.add(r_dir.scale(0.020 * ub_scale * k * excess * w_ub));

                    // 6. Thick neck blending smoothly into head_fat_delta above neck.y
                    let dy_n = (p.y - y_neck) / (0.075 * k);
                    let w_nk = (-dy_n * dy_n).exp();
                    d = d.add(r_dir.scale(0.030 * k * excess * w_nk));
                    if p.y > s1.y {
                        let head_blend = smoothstep(((p.y - (y_neck - 0.03 * k)) / (0.06 * k)).clamp(0.0, 1.0));
                        if head_blend > 0.0 {
                            d = d.scale(1.0 - head_blend).add(head_fat_delta(p).scale(head_blend));
                        }
                    }
                }
                "upperarm_l" | "upperarm_r" => {
                    let (a, b) = if reg == "upperarm_l" { (l_sh, l_el) } else { (r_sh, r_el) };
                    let (c, t) = closest_on_seg(p, a, b);
                    let rad = unit_vec(p.sub(c));
                    let mag = (0.048 * (1.0 - 0.38 * t) + 0.010 * (PI * t).sin().max(0.0)) * k * excess;
                    d = d.add(rad.scale(mag));
                    if rad.y < 0.0 {
                        // Zero under-arm hang at age 25, clear hanging "bat wings" at 65-85
                        d.y -= 0.024 * hang_age * k * excess * (0.3 + 0.7 * (PI * t).sin().max(0.0)) * (-rad.y);
                    }
                }
                "forearm_l" | "forearm_r" => {
                    let (a, b) = if reg == "forearm_l" { (l_el, l_wr) } else { (r_el, r_wr) };
                    let (c, t) = closest_on_seg(p, a, b);
                    let rad = unit_vec(p.sub(c));
                    // Sturdy forearms on young heavy; slightly thinner distal forearms on elderly heavy
                    let distal_age = 1.0 - 0.26 * elder_f * t;
                    let mag = (0.030 * (1.0 - 0.35 * t) * distal_age) * k * excess;
                    d = d.add(rad.scale(mag));
                }
                "hand_l" | "hand_r" => {
                    let wr = if reg == "hand_l" { l_wr } else { r_wr };
                    let rel = p.sub(wr);
                    d = rel.scale(0.08 * excess);
                }
                "thigh_l" | "thigh_r" => {
                    let is_l = reg == "thigh_l";
                    let (a, b) = if is_l { (l_hip, l_kn) } else { (r_hip, r_kn) };
                    let (c, t) = closest_on_seg(p, a, b);
                    let rad = unit_vec(p.sub(c));
                    // Heavy upper & mid thighs carrying their full share of mass so lower belly and
                    // lower buttocks blend smoothly into the thighs with ZERO horizontal shelf!
                    let upper_t = smoothstep(((0.62 - t) / 0.62).clamp(0.0, 1.0));
                    let front_t = rad.z.max(0.0);
                    let back_t = (-rad.z).max(0.0);
                    let outer_t = (if is_l { rad.x } else { -rad.x }).max(0.0);
                    let outer_sex = if is_male { 0.62 } else { 1.15 };
                    let mag = (0.068 * (1.0 - 0.28 * t)
                        + (0.030 * front_t + 0.036 * back_t + 0.018 * outer_sex * outer_t) * upper_t)
                        * k
                        * excess;
                    let mut dt = rad.scale(mag);
                    let new_x = p.x + dt.x;
                    let min_gap = 0.004 * k;
                    if is_l && new_x < min_gap {
                        dt.x = (min_gap - p.x).min(0.0);
                    } else if !is_l && new_x > -min_gap {
                        dt.x = (-min_gap - p.x).max(0.0);
                    }
                    d = dt;
                }
                "shin_l" | "shin_r" => {
                    let (a, b) = if reg == "shin_l" { (l_kn, l_an) } else { (r_kn, r_an) };
                    let (c, t) = closest_on_seg(p, a, b);
                    let rad = unit_vec(p.sub(c));
                    // Sturdy heavy calves AND ankles matching obese thighs (minimal ankle pinch!)
                    let distal_age = 1.0 - 0.08 * elder_f * t;
                    let mag = ((0.048 * (1.0 - 0.16 * t) + 0.012 * (PI * t).sin().max(0.0)) * distal_age)
                        * k
                        * excess;
                    d = d.add(rad.scale(mag));
                }
                "foot_l" | "foot_r" => {
                    // Fuller, wider, sturdy weight-bearing feet under heavy trunks (keep sole flat!)
                    let an = if reg == "foot_l" { l_an } else { r_an };
                    let dx = p.x - an.x;
                    let dy = (p.y - (an.y - 0.075 * k)).max(0.0);
                    let dz = p.z - an.z;
                    d = Vec3::new(dx * 0.24 * excess, dy * 0.18 * excess, dz * 0.12 * excess);
                }
                r if r.starts_with("toe") => {
                    let an = if r.ends_with("_l") { l_an } else { r_an };
                    let dx = p.x - an.x;
                    let dz = p.z - an.z;
                    d = Vec3::new(dx * 0.22 * excess, 0.0, dz * 0.12 * excess);
                }
                _ => {}
            }
        }
        deltas[i] = d;
    }

    // 10 shrink-free Taubin smoothing passes over torso+thigh+arm+head deltas so every transition
    // (chest-belly, hip-thigh, thigh-knee-shin, neck-jaw) is soft, continuous rounded flesh with
    // zero horizontal shelf or region seam.
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for f in &data.faces {
        let m = f.len();
        for kk in 0..m {
            let a = f[kk];
            let b = f[(kk + 1) % m];
            if a < n && b < n {
                adj[a].insert(b);
                adj[b].insert(a);
            }
        }
    }
    for _ in 0..20 {
        for &fac in &[0.45_f64, -0.46_f64] {
            let prev = deltas.clone();
            for i in 0..n {
                if hole_set.contains(&i) || adj[i].is_empty() {
                    continue;
                }
                let reg = data.region_names[data.point_region[i] as usize].as_str();
                if reg.starts_with("finger") || reg.starts_with("toe") {
                    continue;
                }
                let mut mean = Vec3::ZERO;
                for &j in &adj[i] {
                    mean = mean.add(prev[j]);
                }
                mean = mean.scale(1.0 / (adj[i].len() as f64));
                deltas[i] = prev[i].add(mean.sub(prev[i]).scale(fac));
            }
        }
    }
    // Apply smooth C-infinity analytic female breast dome AFTER Taubin smoothing so obese
    // women get full, broad, rounded, closer-set breasts with ZERO sharp nipple cone peak!
    if !is_male {
        for i in 0..n {
            if hole_set.contains(&i) {
                continue;
            }
            let reg = data.region_names[data.point_region[i] as usize].as_str();
            if reg != "torso" {
                continue;
            }
            let p = orig[i];
            let fy = ((p.y - y_pel) / span_torso).clamp(0.0, 1.0);
            let cz = pel.z + (neck.z - pel.z) * fy;
            let front_f = smoothstep(((p.z - cz) / (0.08 * k)).clamp(0.0, 1.0));
            if front_f <= 1e-4 {
                continue;
            }
            let breast_cy = s2.y - (0.038 + 0.056 * hang_age) * k;
            let bx = (p.x.abs() - 0.080 * k) / (0.092 * k);
            let by = (p.y - breast_cy) / (0.088 * k);
            let r2 = bx * bx + by * by;
            let above_waist = smoothstep(((p.y - (y_pel + 0.11 * k)) / (0.08 * k)).clamp(0.0, 1.0));
            let below_clav = 1.0 - smoothstep(((p.y - (y_neck - 0.06 * k)) / (0.06 * k)).clamp(0.0, 1.0));
            let w_dome = (-r2).exp() * front_f * above_waist * below_clav;
            if w_dome > 1e-4 {
                // Full, broad, rounded hemisphere: flatten central MakeHuman nipple cone peak
                // (`r2 < 0.20`) while filling out the broad surrounding breast perimeter!
                let cone_flat = 0.62 + 0.38 * smoothstep((r2 / 0.35).clamp(0.0, 1.0));
                deltas[i].z += 0.088 * k * excess * w_dome * cone_flat;
                let medial_pull = smoothstep(((p.x.abs() - 0.018 * k) / (0.045 * k)).clamp(0.0, 1.0))
                    * (1.0 - smoothstep(((p.x.abs() - 0.155 * k) / (0.055 * k)).clamp(0.0, 1.0)));
                deltas[i].x -= p.x.signum() * 0.022 * k * excess * w_dome * medial_pull;
                deltas[i].y += (0.012 * young_f - 0.042 * hang_age) * k * excess * w_dome;
            }
        }
    }
    for i in 0..n {
        let mut d = deltas[i];
        let reg = data.region_names[data.point_region[i] as usize].as_str();
        // Keep medial inner-thigh expansion from folding groin/crotch quads flat near x=0:
        // smoothly damp inward X push as |x| approaches the midline, then softly floor at min_gap.
        if (reg == "thigh_l" && d.x < 0.0) || (reg == "thigh_r" && d.x > 0.0) {
            let x_guard = smoothstep(((orig[i].x.abs() - 0.018 * k) / (0.048 * k)).clamp(0.0, 1.0));
            d.x *= x_guard;
        }
        let mut np = orig[i].add(d);
        let min_gap = 0.008 * k;
        if reg == "thigh_l" && orig[i].x > min_gap && np.x < min_gap {
            np.x = min_gap;
        } else if reg == "thigh_r" && orig[i].x < -min_gap && np.x > -min_gap {
            np.x = -min_gap;
        }
        verts[i] = np;
    }
}

/// Lean/gaunt rule below MakeHuman's weight=0.0 (`weight` in `-0.5..0.0`: thin -> gaunt).
/// Produces a straight, narrow, bony figure (NO wasp-waist corset pinch): narrow hips & flat
/// buttocks matching skeletal width, flat chest with proud collarbones & lower rib cage,
/// thin limb shafts with bony knees & elbows wider than the limb above and below them, and
/// smooth hollow cheeks & temples with zero facial edge stretch.
/// Leaves `weight >= 0.0` completely untouched for 100% reference parity.
pub fn apply_lean_rule(
    verts: &mut [Vec3],
    joints: &mut [Vec3],
    data: &PersonBodyData,
    is_male: bool,
    weight: f64,
    stature: f64,
) {
    let raw_gaunt = (-weight).max(0.0) * 2.0; // normalized 0..1 at weight = -0.5
    if raw_gaunt <= 1e-9 {
        return;
    }
    let gaunt = if raw_gaunt <= 1.0 {
        raw_gaunt
    } else {
        1.0 + 0.35 * (raw_gaunt - 1.0).tanh()
    };
    let k = stature / REF_H;
    let pel = joints[data.joint_index["pelvis"]];
    let s1 = joints[data.joint_index["spine-1"]];
    let neck = joints[data.joint_index["neck"]];
    let head = joints[data.joint_index["head"]];
    let l_sh = joints[data.joint_index["l-shoulder"]];
    let r_sh = joints[data.joint_index["r-shoulder"]];
    let l_el = joints[data.joint_index["l-elbow"]];
    let r_el = joints[data.joint_index["r-elbow"]];
    let l_wr = joints[data.joint_index["l-hand"]];
    let r_wr = joints[data.joint_index["r-hand"]];
    let l_hip = joints[data.joint_index["l-upper-leg"]];
    let r_hip = joints[data.joint_index["r-upper-leg"]];
    let l_kn = joints[data.joint_index["l-knee"]];
    let r_kn = joints[data.joint_index["r-knee"]];
    let l_an = joints[data.joint_index["l-ankle"]];
    let r_an = joints[data.joint_index["r-ankle"]];

    let hole_set: BTreeSet<usize> = data.hole_loop.iter().copied().chain(std::iter::once(850)).collect();
    let m_belly = &data.mass_maps["belly"];
    let m_chest_l = &data.mass_maps["chest_l"];
    let m_chest_r = &data.mass_maps["chest_r"];
    let m_breast_l = &data.mass_maps["breast_l"];
    let m_breast_r = &data.mass_maps["breast_r"];
    let m_butt_l = &data.mass_maps["buttock_l"];
    let m_butt_r = &data.mass_maps["buttock_r"];

    let y_pel = pel.y;
    let y_neck = neck.y;
    let span_torso = (y_neck - y_pel).max(0.20);
    let y_clav = y_neck - 0.045 * k;
    let y_rib_lo = s1.y + 0.04 * k;

    let orig = verts.to_vec();
    let n = verts.len();
    let mut deltas = vec![Vec3::ZERO; n];

    for i in 0..n {
        if hole_set.contains(&i) {
            continue;
        }
        let p = orig[i];
        let reg = data.region_names[data.point_region[i] as usize].as_str();
        let mut d = Vec3::ZERO;

        if is_head_region(reg) {
            // Smooth continuous buccal cheek hollow + temple hollow (keeps cheekbones proud and
            // never shears nose/mouth/ear borders!)
            let y_cheek = y_neck + 0.44 * (head.y - y_neck);
            let dy_ch = (p.y - y_cheek) / (0.040 * k);
            let w_ch = (-dy_ch * dy_ch).exp()
                * smoothstep(((p.x.abs() - 0.030 * k) / (0.028 * k)).clamp(0.0, 1.0))
                * smoothstep(((p.z - neck.z) / (0.05 * k)).clamp(0.0, 1.0));
            d.x -= p.x.signum() * 0.008 * k * gaunt * w_ch;

            let y_temple = y_neck + 0.72 * (head.y - y_neck);
            let dy_tm = (p.y - y_temple) / (0.036 * k);
            let w_tm = (-dy_tm * dy_tm).exp()
                * smoothstep(((p.x.abs() - 0.046 * k) / (0.025 * k)).clamp(0.0, 1.0))
                * smoothstep(((p.z - (neck.z - 0.02 * k)) / (0.05 * k)).clamp(0.0, 1.0));
            d.x -= p.x.signum() * 0.006 * k * gaunt * w_tm;
        } else {
            match reg {
                "torso" => {
                    let fy = ((p.y - y_pel) / span_torso).clamp(0.0, 1.0);
                    let cz = pel.z + (neck.z - pel.z) * fy;
                    let r_vec = Vec3::new(p.x, 0.0, p.z - cz);
                    let r_len = r_vec.length();
                    let r_dir = unit_vec(r_vec);
                    let front_f = ((p.z - cz) / (0.08 * k)).clamp(0.0, 1.0);
                    let side_f = (p.x.abs() / (0.12 * k)).clamp(0.0, 1.0);
                    let crotch_guard = smoothstep(((p.y - (y_pel - 0.09 * k)) / (0.08 * k)).clamp(0.0, 1.0));

                    // 1. Narrow the HIPS & PELVIS strongly so trunk is straight & skeletal (NO wasp waist!)
                    let dy_hip = (p.y - (y_pel - 0.01 * k)) / (0.13 * k);
                    let w_hip = (-dy_hip * dy_hip).exp() * crotch_guard;
                    let hip_pull = 0.028 * k * gaunt * w_hip * (0.40 + 0.60 * side_f);

                    // 2. Flatten abdomen from front (NOT pinching sides of waist inward!)
                    let belly_flat = 0.016 * k * gaunt * m_belly[i] * front_f * crotch_guard;

                    // 3. Narrow upper trunk / ribcage slightly while leaving bony lower rib arch &
                    //    collarbone ridge proud
                    let dy_rib = (p.y - y_rib_lo) / (0.045 * k);
                    let rib_ridge = (-dy_rib * dy_rib).exp() * (0.5 + 0.5 * front_f);
                    let trunk_slim = 0.012 * k * gaunt * (1.0 - 0.65 * rib_ridge) * crotch_guard;

                    let total_pull = (hip_pull + belly_flat + trunk_slim).min((r_len - 0.062 * k).max(0.0));
                    d = d.sub(r_dir.scale(total_pull));

                    // Collarbone prominence across upper anterior chest
                    let dy_cl = (p.y - y_clav) / (0.022 * k);
                    let w_cl = (-dy_cl * dy_cl).exp()
                        * front_f
                        * smoothstep(((p.x.abs() - 0.025 * k) / (0.035 * k)).clamp(0.0, 1.0))
                        * (1.0 - smoothstep(((p.x.abs() - 0.13 * k) / (0.04 * k)).clamp(0.0, 1.0)));
                    d.z += 0.005 * k * gaunt * w_cl;

                    // Flat chest / reduced breast fat
                    let mc = if is_male {
                        m_chest_l[i].max(m_chest_r[i])
                    } else {
                        m_breast_l[i].max(m_breast_r[i])
                    };
                    if mc > 0.0 {
                        let c_pull = if is_male { 0.014 } else { 0.022 };
                        d = d.sub(r_dir.scale(c_pull * k * gaunt * mc));
                    }

                    // Flat, bony buttocks
                    let mbt = m_butt_l[i].max(m_butt_r[i]);
                    if mbt > 0.0 {
                        d = d.sub(r_dir.scale(0.024 * k * gaunt * mbt));
                    }

                    // Slender neck
                    let dy_nk = (p.y - y_neck) / (0.055 * k);
                    let w_nk = (-dy_nk * dy_nk).exp();
                    d = d.sub(r_dir.scale(0.008 * k * gaunt * w_nk));
                }
                "upperarm_l" | "upperarm_r" => {
                    // Thin shaft with bony shoulder & elbow staying wider (`sin(PI*t)^1.4`).
                    let is_l = reg == "upperarm_l";
                    let (a, b) = if is_l { (l_sh, l_el) } else { (r_sh, r_el) };
                    let (c, t) = closest_on_seg(p, a, b);
                    let rel = p.sub(c);
                    let rl = rel.length();
                    let shaft = (PI * t).sin().max(0.0).powf(1.4);
                    let shrink = (0.020 * k * gaunt * shaft)
                        .min((rl - 0.024 * k).max(0.0));
                    d = d.sub(unit_vec(rel).scale(shrink));
                }
                "forearm_l" | "forearm_r" => {
                    // Thin forearm belly leaving bony elbow & wrist wider.
                    let is_l = reg == "forearm_l";
                    let (a, b) = if is_l { (l_el, l_wr) } else { (r_el, r_wr) };
                    let (c, t) = closest_on_seg(p, a, b);
                    let rel = p.sub(c);
                    let rl = rel.length();
                    let shaft = (PI * t).sin().max(0.0).powf(1.3);
                    let shrink = (0.013 * k * gaunt * shaft)
                        .min((rl - 0.021 * k).max(0.0));
                    d = d.sub(unit_vec(rel).scale(shrink));
                }
                "thigh_l" | "thigh_r" => {
                    // Thin thigh shaft tapering to 0 right at the bony knee joint so knee reads
                    // clearly wider than the lower thigh and upper shin!
                    let (a, b) = if reg == "thigh_l" { (l_hip, l_kn) } else { (r_hip, r_kn) };
                    let (c, t) = closest_on_seg(p, a, b);
                    let rel = p.sub(c);
                    let rl = rel.length();
                    let knee_keep = smoothstep(((0.94 - t) / 0.24).clamp(0.0, 1.0));
                    let hip_in = 0.70 + 0.30 * (PI * t).sin().max(0.0);
                    let shrink = (0.030 * k * gaunt * knee_keep * hip_in)
                        .min((rl - 0.036 * k).max(0.0));
                    d = d.sub(unit_vec(rel).scale(shrink));
                }
                "shin_l" | "shin_r" => {
                    // Thin calf shaft leaving bony knee (t=0) and ankle (t=1) proud
                    let (a, b) = if reg == "shin_l" { (l_kn, l_an) } else { (r_kn, r_an) };
                    let (c, t) = closest_on_seg(p, a, b);
                    let rel = p.sub(c);
                    let rl = rel.length();
                    let shaft = (PI * t).sin().max(0.0).powf(1.3);
                    let shrink = (0.018 * k * gaunt * shaft)
                        .min((rl - 0.027 * k).max(0.0));
                    d = d.sub(unit_vec(rel).scale(shrink));
                }
                _ => {}
            }
        }
        deltas[i] = d;
    }

    // 2 gentle Taubin smoothing passes over gaunt deltas to keep every transition organic
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for f in &data.faces {
        let m = f.len();
        for kk in 0..m {
            let a = f[kk];
            let b = f[(kk + 1) % m];
            if a < n && b < n {
                adj[a].insert(b);
                adj[b].insert(a);
            }
        }
    }
    for _ in 0..2 {
        for &fac in &[0.38_f64, -0.39_f64] {
            let prev = deltas.clone();
            for i in 0..n {
                if hole_set.contains(&i) || adj[i].is_empty() {
                    continue;
                }
                let reg = data.region_names[data.point_region[i] as usize].as_str();
                if reg.starts_with("finger") || reg.starts_with("toe") || matches!(reg, "hand_l" | "hand_r" | "foot_l" | "foot_r") {
                    continue;
                }
                let mut mean = Vec3::ZERO;
                for &j in &adj[i] {
                    mean = mean.add(prev[j]);
                }
                mean = mean.scale(1.0 / (adj[i].len() as f64));
                deltas[i] = prev[i].add(mean.sub(prev[i]).scale(fac));
            }
        }
    }
    for i in 0..n {
        verts[i] = orig[i].add(deltas[i]);
    }
}

/// Strengthened aging rule when `hunch` is omitted (auto-age mode):
/// - Middle-age body settle (`age > 32`: fuller waist, softer taper, slight breast/glute settle)
/// - Elderly aging (`age > 48`: forward-rolled dropped shoulders, rounded upper back, slightly bent
///   knees & hips with lost stature above 62, hanging under-arm skin, wider waist, flat low
///   buttocks, hollow temples, jowls, sunken eyes, slightly longer nose & ears — all in one smooth
///   spatial head field so facial features never tear).
/// Skipped when `hunch` is explicitly passed (100% reference parity).
pub fn apply_old_body(
    verts: &mut [Vec3],
    joints: &mut [Vec3],
    data: &PersonBodyData,
    is_male: bool,
    age_years: f64,
    weight: f64,
    bust: f64,
    stature: f64,
) {
    let young_f = smoothstep(((34.0 - age_years) / 10.0).clamp(0.0, 1.0));
    let mid_a = smoothstep(((age_years - 26.0) / 22.0).clamp(0.0, 1.0));
    let old_a = smoothstep(((age_years - 42.0) / 38.0).clamp(0.0, 1.0));
    let elder_a = smoothstep(((age_years - 54.0) / 31.0).clamp(0.0, 1.0));
    // Keep rest-pose knee bend / hip drop onset at 60 so 70yo walk clips keep Godot retargeting
    // foot planted_share >= 0.30 and sink < 15 mm while 85yo still bends clearly!
    let elder_knee = smoothstep(((age_years - 60.0) / 25.0).clamp(0.0, 1.0));
    let k = stature / REF_H;
    // Young heavy/obese gets subtle upright posture so 25yo heavy reads clearly young, not 50!
    let young_upright = young_f * (weight - 0.85).clamp(0.0, 1.0);
    if mid_a <= 1e-9 && old_a <= 1e-9 && young_upright <= 1e-9 {
        return;
    }
    let leg_thin_scale = (1.35 - weight).clamp(0.20, 1.0);
    // Floor at 0.56 so thin 45-65yo women lose their 22yo tight wasp waist while staying clearly thin!
    let waist_w = 0.56 + 0.44 * weight.clamp(0.0, 1.0);
    // Heavy/obese elderly need extra forward head/neck visibility so thick shoulders don't hide stoop.
    let heavy_posture_boost = 1.0 + 0.45 * (weight - 0.8).clamp(0.0, 1.0);
    // Attenuate rear kyphotic hump on heavy/obese so elderly heavy men stoop without a blocky hump!
    let kb_atten = (1.15 - 0.60 * weight.clamp(0.0, 1.75)).clamp(0.20, 1.0);
    let pel = joints[data.joint_index["pelvis"]];
    let s2 = joints[data.joint_index["spine-2"]];
    let s1 = joints[data.joint_index["spine-1"]];
    let neck = joints[data.joint_index["neck"]];
    let head = joints[data.joint_index["head"]];
    let l_sh = joints[data.joint_index["l-shoulder"]];
    let r_sh = joints[data.joint_index["r-shoulder"]];
    let l_el = joints[data.joint_index["l-elbow"]];
    let r_el = joints[data.joint_index["r-elbow"]];
    let l_hip = joints[data.joint_index["l-upper-leg"]];
    let r_hip = joints[data.joint_index["r-upper-leg"]];
    let l_kn = joints[data.joint_index["l-knee"]];
    let r_kn = joints[data.joint_index["r-knee"]];
    let l_an = joints[data.joint_index["l-ankle"]];
    let r_an = joints[data.joint_index["r-ankle"]];

    let hole_set: BTreeSet<usize> = data.hole_loop.iter().copied().chain(std::iter::once(850)).collect();
    let m_butt_l = &data.mass_maps["buttock_l"];
    let m_butt_r = &data.mass_maps["buttock_r"];
    let m_belly = &data.mass_maps["belly"];
    let m_breast_l = &data.mass_maps["breast_l"];
    let m_breast_r = &data.mass_maps["breast_r"];

    let y_pel = pel.y;
    let y_waist = y_pel + 0.62 * (s2.y - y_pel);
    let y_neck = neck.y;
    let y_knee = 0.5 * (l_kn.y + r_kn.y);
    let y_ankle = 0.5 * (l_an.y + r_an.y);
    let span_torso = (y_neck - y_pel).max(0.20);
    let sh_drop = Vec3::new(
        0.0,
        (0.005 * young_upright - (0.005 * mid_a + 0.016 * old_a)) * k,
        (-0.009 * young_upright + (0.008 * mid_a + 0.024 * old_a)) * k,
    );
    let head_fwd = Vec3::new(
        0.0,
        (0.004 * young_upright - (0.002 * mid_a + 0.012 * elder_a)) * k,
        (-0.006 * young_upright + (0.008 * mid_a + 0.032 * elder_a * heavy_posture_boost)) * k,
    );

    // Elderly bent-knee & lowered-pelvis posture shift (keeps Godot retargeted foot sink < 15 mm!).
    let knee_fwd = 0.032 * k * elder_knee;
    let hip_drop = -0.020 * k * elder_knee;
    let hip_back = -0.011 * k * elder_knee;

    let posture_delta_y_z = |y: f64| -> (f64, f64) {
        if elder_knee <= 1e-9 {
            return (0.0, 0.0);
        }
        if y <= y_ankle {
            (0.0, 0.0)
        } else if y < y_knee {
            let t = smoothstep(((y - y_ankle) / (y_knee - y_ankle).max(0.1)).clamp(0.0, 1.0));
            (0.35 * hip_drop * t, knee_fwd * t)
        } else if y < y_pel {
            let t = smoothstep(((y - y_knee) / (y_pel - y_knee).max(0.1)).clamp(0.0, 1.0));
            let dy = (0.35 + 0.65 * t) * hip_drop;
            let dz = knee_fwd * (1.0 - t) + hip_back * t;
            (dy, dz)
        } else {
            (hip_drop, hip_back)
        }
    };

    let orig = verts.to_vec();
    let n = verts.len();
    let mut deltas = vec![Vec3::ZERO; n];
    for i in 0..n {
        let p = orig[i];
        let (p_dy, p_dz) = posture_delta_y_z(p.y);
        if hole_set.contains(&i) {
            deltas[i] = Vec3::new(0.0, p_dy, p_dz);
            continue;
        }
        let reg = data.region_names[data.point_region[i] as usize].as_str();
        let mut d = Vec3::new(0.0, p_dy, p_dz);

        if is_head_region(reg) {
            d = d.add(head_fwd);
            // Single smooth spatial aging field across head+mouth+nose+ears (0 face stretch!):
            // 1. Lateral jowl droop & jawline softening (subtle at 45, clear at 65-85)
            let y_jaw = y_neck + 0.28 * (head.y - y_neck);
            let dy_j = (p.y - y_jaw) / (0.068 * k);
            let side_f = smoothstep(((p.x.abs() - 0.018 * k) / (0.036 * k)).clamp(0.0, 1.0));
            let w_j = (-dy_j * dy_j).exp()
                * smoothstep(((p.z - neck.z) / (0.055 * k)).clamp(0.0, 1.0))
                * side_f;
            d.y -= (0.0035 * mid_a + 0.010 * old_a) * k * w_j;
            d.x += p.x.signum() * (0.002 * mid_a + 0.005 * old_a) * k * w_j;

            // 2. Anterior throat / neck wattle laxity (smooth wide blend so jaw/neck edges stay < 2.5x!)
            let y_throat = y_neck + 0.10 * (head.y - y_neck);
            let dy_t = (p.y - y_throat) / (0.065 * k);
            let not_tip = 1.0 - smoothstep(((p.z - (neck.z + 0.075 * k)) / (0.048 * k)).clamp(0.0, 1.0));
            let w_t = (-dy_t * dy_t).exp()
                * smoothstep(((p.z - neck.z) / (0.048 * k)).clamp(0.0, 1.0))
                * not_tip;
            d.z += (0.002 * mid_a + 0.0085 * old_a) * k * w_t;
            d.y -= (0.002 * mid_a + 0.0080 * old_a) * k * w_t;

            // 3. Hollow temples above outer eye socket (keeps eyelid corner edges < 3.2x!)
            let y_temple = y_neck + 0.80 * (head.y - y_neck);
            let dy_tm = (p.y - y_temple) / (0.045 * k);
            let w_tm = (-dy_tm * dy_tm).exp()
                * smoothstep(((p.x.abs() - 0.056 * k) / (0.028 * k)).clamp(0.0, 1.0))
                * smoothstep(((p.z - (neck.z - 0.02 * k)) / (0.05 * k)).clamp(0.0, 1.0));
            d.x -= p.x.signum() * (0.001 * mid_a + 0.0045 * old_a) * k * w_tm;

            // 4. Slightly longer nose tip (below inner eye corners so eyelid edges never stretch!)
            let y_nose = y_neck + 0.40 * (head.y - y_neck);
            let dy_n = (p.y - y_nose) / (0.032 * k);
            let w_nose = (-dy_n * dy_n).exp()
                * (1.0 - smoothstep(((p.x.abs() - 0.014 * k) / (0.022 * k)).clamp(0.0, 1.0)))
                * smoothstep(((p.z - (neck.z + 0.088 * k)) / (0.035 * k)).clamp(0.0, 1.0));
            d.y -= (0.001 * mid_a + 0.003 * old_a) * k * w_nose;
            d.z += (0.001 * mid_a + 0.0025 * old_a) * k * w_nose;

            // 5. Slightly longer earlobes
            let y_ear = y_neck + 0.44 * (head.y - y_neck);
            let dy_e = (p.y - y_ear) / (0.042 * k);
            let w_ear = (-dy_e * dy_e).exp()
                * smoothstep(((p.x.abs() - 0.068 * k) / (0.020 * k)).clamp(0.0, 1.0));
            d.y -= 0.006 * k * old_a * w_ear;
        } else {
            match reg {
                "torso" => {
                    let fy = ((p.y - y_pel) / span_torso).clamp(0.0, 1.0);
                    let cz = pel.z + (neck.z - pel.z) * fy;
                    let r_vec = Vec3::new(p.x, 0.0, p.z - cz);
                    let r_dir = unit_vec(r_vec);
                    let front_f = ((p.z - cz) / (0.09 * k)).clamp(0.0, 1.0);
                    let back_f = ((cz - p.z) / (0.09 * k)).clamp(0.0, 1.0);

                    // 1. Shoulders roll forward & drop smoothly with age (or lift subtly on young heavy!)
                    let w_sh = smoothstep(((p.y - (s1.y - 0.06 * k)) / (0.18 * k)).clamp(0.0, 1.0))
                        * smoothstep(((p.x.abs() - 0.04 * k) / (0.10 * k)).clamp(0.0, 1.0));
                    d = d.add(sh_drop.scale(w_sh));

                    // Smooth wide neck forward pitch matching head_fwd (prevents jaw/neck border stretch!)
                    let w_hd = smoothstep(((p.y - (y_neck - 0.14 * k)) / (0.15 * k)).clamp(0.0, 1.0));
                    d = d.add(head_fwd.scale(w_hd));

                    // 2. Rounded upper back (gentle at 45, clear at 65-85, attenuated on heavy so NO hump block!)
                    let dy_kb = (p.y - s2.y) / (0.15 * k);
                    let w_kb = (-dy_kb * dy_kb).exp() * back_f;
                    d.z -= (0.005 * mid_a + 0.022 * elder_a * kb_atten) * k * w_kb;

                    // 3. Middle-age -> elderly waist softening & subtle lower-belly settle
                    let dy_w = (p.y - y_waist) / (0.17 * k);
                    let w_waist = (-dy_w * dy_w).exp();
                    d = d.add(r_dir.scale((0.018 * mid_a + 0.016 * old_a) * waist_w * k * w_waist));
                    d.y -= (0.008 * mid_a + 0.014 * old_a) * waist_w * k * m_belly[i] * (0.4 + 0.6 * front_f);
                    d.z += (0.011 * mid_a + 0.008 * old_a) * waist_w * k * m_belly[i] * front_f;

                    // 4. Female breast aging EVEN ON THIN (weight=0.0) bodies: noticeably lower & soften
                    //    breasts from 25 -> 45 -> 65 -> 85 so thin 45 & 65 women don't read 22 & 35.
                    //    Zero pull when `bust=0` (no hard horizontal crease on flat elderly chests!),
                    //    and hand off smoothly above `bust=0.5` to `apply_full_bust_sculpt` (Stage 4d).
                    if !is_male {
                        let mb = m_breast_l[i].max(m_breast_r[i]);
                        if mb > 0.0 {
                            let bust_present = smoothstep((bust / 0.45).clamp(0.0, 1.0));
                            let b_sculpt = smoothstep(((bust - 0.50) / 0.16).clamp(0.0, 1.0))
                                .max(smoothstep(((weight - 0.60) / 0.30).clamp(0.0, 1.0)) * bust_present);
                            let b_atten = bust_present * (1.0 - b_sculpt);
                            d.y -= (0.022 * mid_a + 0.026 * old_a) * b_atten * k * mb;
                            let upper_b = smoothstep(((p.y - (s2.y + 0.04 * k)) / (0.06 * k)).clamp(0.0, 1.0));
                            d.z -= (0.008 * mid_a + 0.008 * old_a) * b_atten * k * mb * upper_b;
                        }
                    }

                    // 5. Flattened, lowered buttocks with age (attenuated vertically on obese so no rear shelf!)
                    let mbt = m_butt_l[i].max(m_butt_r[i]);
                    if mbt > 0.0 {
                        let butt_drop_scale = 1.0 - 0.55 * (weight - 1.0).clamp(0.0, 1.0);
                        d.z += (0.009 * mid_a + 0.022 * old_a) * k * mbt;
                        d.y -= (0.008 * mid_a + 0.018 * old_a) * butt_drop_scale * k * mbt;
                    }
                }
                "upperarm_l" | "upperarm_r" => {
                    d = d.add(sh_drop);
                    // Hanging slack skin under upper arm ("bat wings") + mild elderly muscle loss
                    let (a_j, b_j) = if reg == "upperarm_l" { (l_sh, l_el) } else { (r_sh, r_el) };
                    let (c, t) = closest_on_seg(p, a_j, b_j);
                    let rel = p.sub(c);
                    let rad = unit_vec(rel);
                    let bell = (PI * t).sin().max(0.0);
                    if rad.y < 0.0 {
                        d.y -= 0.015 * k * old_a * bell * (-rad.y);
                    } else if leg_thin_scale > 0.4 {
                        d = d.sub(rad.scale(0.006 * k * old_a * leg_thin_scale * bell));
                    }
                }
                r if is_arm_region(r) => {
                    d = d.add(sh_drop);
                }
                "thigh_l" | "thigh_r" => {
                    let (a_j, b_j) = if reg == "thigh_l" { (l_hip, l_kn) } else { (r_hip, r_kn) };
                    let (c, t) = closest_on_seg(p, a_j, b_j);
                    let rel = p.sub(c);
                    let rl = rel.length();
                    let shrink = (0.014 * k * old_a * leg_thin_scale * (0.4 + 0.6 * (PI * t).sin().max(0.0)))
                        .min((rl - 0.042 * k).max(0.0));
                    d = d.sub(unit_vec(rel).scale(shrink));
                }
                "shin_l" | "shin_r" => {
                    let (a_j, b_j) = if reg == "shin_l" { (l_kn, l_an) } else { (r_kn, r_an) };
                    let (c, t) = closest_on_seg(p, a_j, b_j);
                    let rel = p.sub(c);
                    let rl = rel.length();
                    let shrink = (0.009 * k * old_a * leg_thin_scale * (PI * t).sin().max(0.0))
                        .min((rl - 0.030 * k).max(0.0));
                    d = d.sub(unit_vec(rel).scale(shrink));
                }
                _ => {}
            }
        }
        deltas[i] = d;
    }

    // 3 shrink-free Taubin smoothing passes over torso+upperarm+thigh aging deltas so armpit/hip
    // seams never tear at age=85 while keeping head/hands/feet crisp!
    let mut adj: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for f in &data.faces {
        let m = f.len();
        for kk in 0..m {
            let a = f[kk];
            let b = f[(kk + 1) % m];
            if a < n && b < n {
                adj[a].insert(b);
                adj[b].insert(a);
            }
        }
    }
    for _ in 0..3 {
        for &fac in &[0.40_f64, -0.41_f64] {
            let prev = deltas.clone();
            for i in 0..n {
                if hole_set.contains(&i) || adj[i].is_empty() {
                    continue;
                }
                let reg = data.region_names[data.point_region[i] as usize].as_str();
                if matches!(reg, "torso" | "upperarm_l" | "upperarm_r" | "thigh_l" | "thigh_r") {
                    let mut mean = Vec3::ZERO;
                    for &j in &adj[i] {
                        mean = mean.add(prev[j]);
                    }
                    mean = mean.scale(1.0 / (adj[i].len() as f64));
                    deltas[i] = prev[i].add(mean.sub(prev[i]).scale(fac));
                }
            }
        }
    }
    for i in 0..n {
        verts[i] = orig[i].add(deltas[i]);
    }

    // Stage 4d Item 1: soften the inframammary crease on elderly women (age 60..90) so flat
    // chests (`bust=0`) never show a hard horizontal slit from MakeHuman's age table and
    // `bust=0.5` keeps soft organic folds without sharp lateral corners.
    if !is_male && old_a > 0.05 && bust <= 0.65 {
        let flat_fill = (1.0 - smoothstep((bust / 0.40).clamp(0.0, 1.0))) * old_a;
        if flat_fill > 1e-4 {
            for i in 0..n {
                if hole_set.contains(&i) {
                    continue;
                }
                let reg = data.region_names[data.point_region[i] as usize].as_str();
                if reg != "torso" {
                    continue;
                }
                let p = verts[i];
                let fy = ((p.y - y_pel) / span_torso).clamp(0.0, 1.0);
                let cz = pel.z + (neck.z - pel.z) * fy;
                if p.z > cz && p.x.abs() < 0.22 * k {
                    let dy_f = (p.y - (s2.y + 0.055 * k)) / (0.055 * k);
                    let w_fill = (-dy_f * dy_f).exp()
                        * smoothstep(((p.z - cz) / (0.07 * k)).clamp(0.0, 1.0));
                    verts[i].z += 0.010 * k * flat_fill * w_fill;
                }
            }
        }
        let fold_w = old_a * (1.0 - smoothstep(((bust - 0.50) / 0.15).clamp(0.0, 1.0)));
        for _ in 0..4 {
            for &fac in &[0.42_f64, -0.43_f64] {
                let prev = verts.to_vec();
                for i in 0..n {
                    if hole_set.contains(&i) || adj[i].is_empty() {
                        continue;
                    }
                    let reg = data.region_names[data.point_region[i] as usize].as_str();
                    if reg != "torso" {
                        continue;
                    }
                    let p = prev[i];
                    let fy = ((p.y - y_pel) / span_torso).clamp(0.0, 1.0);
                    let cz = pel.z + (neck.z - pel.z) * fy;
                    if p.z > cz - 0.02 * k
                        && p.x.abs() < 0.24 * k
                        && p.y > s2.y - 0.05 * k
                        && p.y < y_neck - 0.05 * k
                    {
                        let mut mean = Vec3::ZERO;
                        for &j in &adj[i] {
                            mean = mean.add(prev[j]);
                        }
                        mean = mean.scale(1.0 / (adj[i].len() as f64));
                        verts[i] = prev[i].add(mean.sub(prev[i]).scale(fac * fold_w));
                    }
                }
            }
        }
    }

    // Gentle eyelid/face strain relief on the engine auto-age path: MakeHuman's base age=85 lever
    // stretches tiny 1.7 mm eyelid-corner edges to ~3.7x (~4.0x after ANSUR II head scaling);
    // easing any head edge above 2.95x base length keeps elderly eye corners smooth & < 3.1x.
    if old_a > 0.05 {
        let base_v = if is_male { &data.male.base_verts } else { &data.female.base_verts };
        let mut head_edges: Vec<(usize, usize, f64)> = Vec::new();
        for f in &data.faces {
            let m = f.len();
            for kk in 0..m {
                let a = f[kk];
                let b = f[(kk + 1) % m];
                if a < b && a < n && b < n {
                    let ra = data.region_names[data.point_region[a] as usize].as_str();
                    let rb = data.region_names[data.point_region[b] as usize].as_str();
                    if is_head_region(ra) && is_head_region(rb) {
                        let l0 = base_v[a].sub(base_v[b]).length().max(1e-6);
                        head_edges.push((a, b, l0));
                    }
                }
            }
        }
        for _ in 0..4 {
            for &(a, b, l0) in &head_edges {
                let dv = verts[b].sub(verts[a]);
                let l1 = dv.length();
                let limit = 2.95 * l0;
                if l1 > limit && l1 > 1e-9 {
                    let pull = dv.scale(0.45 * (l1 - limit) / l1);
                    verts[a] = verts[a].add(pull);
                    verts[b] = verts[b].sub(pull);
                }
            }
        }
    }

    // Carry every joint along with the elderly posture shift + shoulder drop + head forward pitch!
    for (ji, jname) in data.joint_names.iter().enumerate() {
        let j = joints[ji];
        let (p_dy, p_dz) = posture_delta_y_z(j.y);
        let mut nj = Vec3::new(j.x, j.y + p_dy, j.z + p_dz);
        if jname.contains("shoulder")
            || jname.contains("elbow")
            || jname.contains("hand")
            || jname.contains("finger")
        {
            nj = nj.add(sh_drop);
        } else if jname == "head" || jname == "neck" {
            let hf = if jname == "head" { 1.0 } else { 0.5 };
            nj = nj.add(head_fwd.scale(hf));
        }
        joints[ji] = nj;
    }
}

/// Engine-path anatomical polish (`auto_age == true`, skipped when `hunch` is explicit so reference
/// parity stays 0.0000 mm):
/// 1. ANSUR II head scale (`1.10x` M / `1.075x` F + subtle heavy balance around neck pivot).
/// 2. ANSUR II foot size, diagonal toe contour (longest big toe -> stepped small toes), proper
///    toe-box thickness & grounded sole, heel counter, instep arch, and ankle malleoli fullness.
pub fn apply_engine_anatomy_polish(
    verts: &mut [Vec3],
    joints: &mut [Vec3],
    data: &PersonBodyData,
    is_male: bool,
    weight: f64,
    stature: f64,
) {
    let k = stature / REF_H;
    let w_pos = weight.clamp(0.0, 2.0);
    let neck = joints[data.joint_index["neck"]];
    let head = joints[data.joint_index["head"]];
    let pel = joints[data.joint_index["pelvis"]];
    let l_hip = joints[data.joint_index["l-upper-leg"]];
    let r_hip = joints[data.joint_index["r-upper-leg"]];
    let l_el = joints[data.joint_index["l-elbow"]];
    let r_el = joints[data.joint_index["r-elbow"]];
    let l_wr = joints[data.joint_index["l-hand"]];
    let r_wr = joints[data.joint_index["r-hand"]];
    let l_kn = joints[data.joint_index["l-knee"]];
    let r_kn = joints[data.joint_index["r-knee"]];
    let l_an = joints[data.joint_index["l-ankle"]];
    let r_an = joints[data.joint_index["r-ankle"]];

    let extra_w_head = 0.045 * (weight - 0.7).clamp(0.0, 1.1);
    let adult_head_base = if is_male { 1.11 } else { 1.085 };
    let head_scale = adult_head_base + extra_w_head;
    let head_pivot = Vec3::new(neck.x, neck.y - 0.01 * k, neck.z);
    let joint_def = (1.35 - weight).clamp(0.25, 1.0); // knees/elbows subtler on obese
    let foot_wid_s = 1.14 + 0.10 * w_pos.min(1.5);
    let foot_len_s = 1.13 + 0.06 * w_pos.min(1.5);
    let foot_h_s = 1.08 + 0.05 * w_pos.min(1.5);

    // 1. Head proportion + Foot size & shape + Knee/Elbow/Ankle/Buttock definition
    let foot_min_y = verts
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);

    let orig = verts.to_vec();
    for i in 0..verts.len() {
        let p = orig[i];
        let reg = data.region_names[data.point_region[i] as usize].as_str();
        let mut np = p;

        if is_head_region(reg) || (reg == "torso" && p.y > neck.y - 0.070 * k) {
            // Smooth ANSUR II head scale across neck->head border (1.0 at neck-7cm -> head_scale at neck+1cm)
            let t = smoothstep(((p.y - (neck.y - 0.070 * k)) / (0.080 * k)).clamp(0.0, 1.0));
            let s = 1.0 + (head_scale - 1.0) * t;
            let rel = p.sub(head_pivot);
            np = head_pivot.add(rel.scale(s));
        } else if reg == "torso" {
            // Soften MakeHuman's abrupt lower buttock shelf across all builds so glutes flow
            // smoothly down into the posterior thigh instead of ending in a horizontal ledge.
            let mbt = data.mass_maps["buttock_l"][i].max(data.mass_maps["buttock_r"][i]);
            if mbt > 0.03 && p.z < pel.z {
                let shelf_band = (-((p.y - (pel.y - 0.072 * k)) / (0.060 * k)).powi(2)).exp();
                np.z += 0.017 * k * shelf_band * mbt;
                np.y -= 0.010 * k * shelf_band * mbt;
            }
        } else if matches!(reg, "thigh_l" | "thigh_r" | "shin_l" | "shin_r") {
            let is_l = reg.ends_with("_l");
            let hip = if is_l { l_hip } else { r_hip };
            let kn = if is_l { l_kn } else { r_kn };
            let an = if is_l { l_an } else { r_an };
            // Smooth posterior upper-thigh transition meeting the lower gluteal fold cleanly
            if reg.starts_with("thigh") && p.z < hip.z {
                let (_, t_th) = closest_on_seg(p, hip, kn);
                let upper_back = smoothstep(((0.36 - t_th) / 0.36).clamp(0.0, 1.0))
                    * smoothstep(((hip.z - p.z) / (0.055 * k)).clamp(0.0, 1.0));
                np.z -= 0.011 * k * upper_back;
            }
            // Knee patella dome (front) + condyle breadth (sides) + subtle popliteal hollow (back)
            let dy_k = (p.y - kn.y) / (0.042 * k);
            let w_k = (-dy_k * dy_k).exp() * joint_def;
            if w_k > 1e-4 {
                let dx = p.x - kn.x;
                let dz = p.z - kn.z;
                let front = smoothstep((dz / (0.035 * k)).clamp(0.0, 1.0))
                    * (1.0 - smoothstep(((dx.abs() - 0.018 * k) / (0.025 * k)).clamp(0.0, 1.0)));
                let side = smoothstep(((dx.abs() - 0.022 * k) / (0.028 * k)).clamp(0.0, 1.0));
                let back = smoothstep(((-dz) / (0.035 * k)).clamp(0.0, 1.0))
                    * (1.0 - smoothstep(((dx.abs() - 0.020 * k) / (0.025 * k)).clamp(0.0, 1.0)));
                np.z += 0.007 * k * w_k * front;
                np.x += dx.signum() * 0.005 * k * w_k * side;
                np.z += 0.004 * k * w_k * back;
            }
            // Sturdy lower shins & ankle malleoli growing with weight so lower legs & ankles
            // never look pinched or stick-thin beneath heavy thighs!
            if reg.starts_with("shin") {
                let (c_s, t_s) = closest_on_seg(p, kn, an);
                let rad_s = unit_vec(p.sub(c_s));
                let lower_f = smoothstep(((t_s - 0.35) / 0.55).clamp(0.0, 1.0));
                let shin_boost = (0.003 + 0.007 * w_pos.min(1.75)) * k * lower_f;
                np = np.add(rad_s.scale(shin_boost));
                let dy_a = (p.y - (an.y + 0.018 * k)) / (0.055 * k);
                let w_a = (-dy_a * dy_a).exp();
                let dx = p.x - an.x;
                let dz = p.z - an.z;
                let an_scale = 0.20 + 0.16 * w_pos.min(1.75);
                np.x += dx * an_scale * w_a;
                np.z += dz * (0.14 + 0.12 * w_pos.min(1.75)) * w_a;
            }
        } else if matches!(reg, "upperarm_l" | "upperarm_r" | "forearm_l" | "forearm_r") {
            let is_l = reg.ends_with("_l");
            let el = if is_l { l_el } else { r_el };
            let wr = if is_l { l_wr } else { r_wr };
            // Subtle elbow olecranon & epicondyle definition
            let d_el = p.sub(el).length();
            let w_e = (-(d_el / (0.042 * k)).powi(2)).exp() * joint_def;
            if w_e > 1e-4 {
                let rel = p.sub(el);
                if rel.z < 0.0 {
                    np.z -= 0.005 * k * w_e * (-rel.z / (d_el + 1e-9));
                }
            }
            // Fuller proximal forearm belly & less spindly wrist
            if reg.starts_with("forearm") {
                let (c, t) = closest_on_seg(p, el, wr);
                let rad = unit_vec(p.sub(c));
                let mag = (0.005 * (PI * (0.2 + 0.6 * t)).sin().max(0.0) + 0.003 * t) * k;
                np = np.add(rad.scale(mag));
            }
        } else if reg == "foot_l" || reg == "foot_r" || reg.starts_with("toe") {
            let is_l = reg.ends_with("_l");
            let an = if is_l { l_an } else { r_an };
            let sgn = if is_l { 1.0 } else { -1.0 };
            let rel_x = p.x - an.x;
            let rel_y = (p.y - foot_min_y).max(0.0);
            let rel_z = p.z - an.z;
            let u = rel_x * sgn; // medial (big toe) < 0, lateral (pinky toe) > 0
            // Scale foot to full ANSUR II proportions (~0.152*H, growing smoothly with weight!)
            let below_ankle = 1.0 - smoothstep(((p.y - (an.y - 0.030 * k)) / (0.042 * k)).clamp(0.0, 1.0));
            let mut fx = an.x + rel_x * foot_wid_s;
            let mut fy = foot_min_y + rel_y * (1.0 + (foot_h_s - 1.0) * below_ankle);
            let mut fz = an.z + rel_z * (1.0 + (foot_len_s - 1.0) * (0.55 + 0.45 * below_ankle));
            // Sculpt clear heel counter behind ankle (-Z)
            if rel_z < 0.0 {
                let heel_w = smoothstep(((-rel_z) / (0.035 * k)).clamp(0.0, 1.0));
                fz -= 0.008 * k * heel_w;
                fx += rel_x * 0.07 * heel_w;
            }
            // Sculpt dorsal instep arch over mid-foot top
            let instep_z = (-((rel_z - 0.055 * k) / (0.050 * k)).powi(2)).exp();
            let top_f = smoothstep(((rel_y - 0.014 * k) / (0.035 * k)).clamp(0.0, 1.0));
            fy += 0.008 * k * instep_z * top_f;
            // Broad, natural forefoot with smooth gentle big-toe lead and full toe-box height
            // (eliminates pointed wedge tip and flat protruding big-toe lip!)
            let fore = smoothstep(((rel_z - 0.105 * k) / (0.070 * k)).clamp(0.0, 1.0));
            if fore > 1e-4 {
                let medial = smoothstep(((-u) / (0.034 * k)).clamp(0.0, 1.0));
                let lat_sweep = smoothstep(((u - 0.008 * k) / (0.058 * k)).clamp(0.0, 1.0));
                let lat_tuck = smoothstep(((u - 0.042 * k) / (0.028 * k)).clamp(0.0, 1.0));
                fz += (0.005 * medial - 0.012 * lat_sweep) * k * fore;
                fx -= sgn * 0.0015 * k * fore * lat_tuck;
                // Wide gradual dorsal toe-box fullness starting back at mid-forefoot (zero tip lip!)
                let cur_h = (fy - foot_min_y).max(0.0);
                let h_boost = 0.42 * fore * (1.0 - 0.25 * lat_sweep)
                    * (1.0 - smoothstep(((cur_h - 0.020 * k) / (0.022 * k)).clamp(0.0, 1.0)));
                fy = foot_min_y + cur_h * (1.0 + h_boost);
            }
            np = Vec3::new(fx, fy, fz);
        }
        verts[i] = np;
    }

    // Update ALL head/face joints (head, l-eye, r-eye, mouth, jaw, etc.) with the exact same
    // ANSUR II head_scale so `apply_old_face` aligns dead-on the scaled eye sockets & mouth!
    for j in joints.iter_mut() {
        if j.y > neck.y + 0.01 * k {
            *j = head_pivot.add(j.sub(head_pivot).scale(head_scale));
        }
    }
    let _ = head;
    for (jname, an) in [("l-foot-1", l_an), ("r-foot-1", r_an)] {
        if let Some(&ji) = data.joint_index.get(jname) {
            let j = joints[ji];
            joints[ji] = Vec3::new(
                an.x + (j.x - an.x) * foot_wid_s,
                foot_min_y + (j.y - foot_min_y).max(0.0) * foot_h_s,
                an.z + (j.z - an.z) * foot_len_s,
            );
        }
    }
}

/// Post-subdivision anatomical toe sculpting on the engine path (`auto_age == true`, `levels > 0`).
/// Because MakeHuman's 1,621-point cage models the forefoot as a 3-quad sock without separate toe
/// tubes, subdividing produces a smooth mitten; at medium/high detail (6-12 quads across the toe
/// box), sculpting 5 smooth anatomical toe ridges, a clear big-toe cleft, and stepped toe pads
/// yields recognizable human feet with zero topology changes and 100% reference parity preserved.
pub fn sculpt_surface_toes(
    verts: &mut [Vec3],
    joints: &[Vec3],
    data: &PersonBodyData,
    stature: f64,
    scale: f64,
) {
    let scale = scale.clamp(0.0, 1.0);
    if scale <= 1e-6 {
        return;
    }
    let k = stature / REF_H;
    let l_an = joints[data.joint_index["l-ankle"]];
    let r_an = joints[data.joint_index["r-ankle"]];
    let foot_min_y = verts
        .iter()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);

    // 5 anatomical toes in medial-to-lateral coordinate u = (x - ankle.x) * sgn (scaled by k):
    // Gentle smooth amplitudes keep surface face folds at 0 while defining a clear big toe + stepped toes.
    let toes: [(f64, f64, f64, f64); 5] = [
        (-0.028, 0.0135, 0.0045, 0.0032), // toe 1 (big toe): widest, longest, tallest
        (-0.003, 0.0085, 0.0028, 0.0020), // toe 2
        (0.013, 0.0082, 0.0020, 0.0016),  // toe 3
        (0.027, 0.0080, 0.0013, 0.0012),  // toe 4
        (0.041, 0.0080, 0.0008, 0.0009),  // toe 5 (pinky toe)
    ];
    // 4 smooth inter-toe grooves: (u_cleft, sigma_c, z_recess, y_groove)
    let clefts: [(f64, f64, f64, f64); 4] = [
        (-0.014, 0.0068, 0.0036, 0.0024), // distinct smooth big-toe / toe-2 cleft
        (0.0055, 0.0058, 0.0020, 0.0014), // toe 2-3 groove
        (0.020, 0.0058, 0.0016, 0.0012),  // toe 3-4 groove
        (0.034, 0.0058, 0.0013, 0.0010),  // toe 4-5 groove
    ];

    for p in verts.iter_mut() {
        let rel_y = p.y - foot_min_y;
        if rel_y > 0.055 * k {
            continue;
        }
        let (an, sgn) = if p.x >= 0.0 { (l_an, 1.0_f64) } else { (r_an, -1.0_f64) };
        let rel_z = p.z - an.z;
        if rel_z < 0.130 * k {
            continue;
        }
        let u = (p.x - an.x) * sgn;
        if u < -0.068 * k || u > 0.072 * k {
            continue;
        }
        let tip_f = smoothstep(((rel_z - 0.140 * k) / (0.048 * k)).clamp(0.0, 1.0));
        let top_f = smoothstep(((rel_y - 0.006 * k) / (0.012 * k)).clamp(0.0, 1.0))
            * (1.0 - smoothstep(((rel_y - 0.034 * k) / (0.018 * k)).clamp(0.0, 1.0)));

        let mut dz = 0.0_f64;
        let mut dy = 0.0_f64;
        for &(uc, su, zp, yd) in &toes {
            let d = (u - uc * k) / (su * k);
            let w = (-d * d).exp();
            dz += zp * k * w;
            dy += yd * k * w;
        }
        for &(uc, su, zr, yg) in &clefts {
            let d = (u - uc * k) / (su * k);
            let w = (-d * d).exp();
            dz -= zr * k * w;
            dy -= yg * k * w;
        }
        p.z += dz * tip_f * scale;
        p.y += dy * tip_f * top_f * scale;
    }
}

// ---------------------------------------------------------------------------
// Stage 3: Procedural region dials (`regions={...}`) with smooth border
// falloff, rigid kinematic chain carry, joint synchronization, & soft limits.
// ---------------------------------------------------------------------------

pub const FIELD_SIZE: u16 = 1 << 0;
pub const FIELD_WIDTH: u16 = 1 << 1;
pub const FIELD_LENGTH: u16 = 1 << 2;
pub const FIELD_DEPTH: u16 = 1 << 3;
pub const FIELD_GIRTH: u16 = 1 << 4;
pub const FIELD_MOVE: u16 = 1 << 5;
pub const FIELD_ANGLE: u16 = 1 << 6;
pub const FIELD_CURVE: u16 = 1 << 7;
pub const FIELD_SQUARE: u16 = 1 << 8;
pub const FIELD_FOLD: u16 = 1 << 9;
pub const FIELD_POINT: u16 = 1 << 10;
pub const FIELD_FLARE: u16 = 1 << 11;
pub const FIELD_FULLNESS: u16 = 1 << 12;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionDial {
    pub size: f64,
    pub width: f64,
    pub length: f64,
    pub depth: f64,
    pub girth: f64,
    pub move_xyz: Vec3,
    pub angle: f64,
    pub curve: f64,
    pub square: f64,
    pub fold: f64,
    pub point: f64,
    pub flare: f64,
    pub fullness: f64,
    /// Bitmask of fields explicitly set by the caller (0 when constructed directly in Rust).
    /// Used for per-field group/member merging (e.g. `lips.fullness` + `lip_upper.size`).
    pub specified_mask: u16,
}

impl Default for RegionDial {
    fn default() -> Self {
        Self {
            size: 1.0,
            width: 1.0,
            length: 1.0,
            depth: 1.0,
            girth: 1.0,
            move_xyz: Vec3::ZERO,
            angle: 0.0,
            curve: 0.0,
            square: 0.0,
            fold: 0.0,
            point: 0.0,
            flare: 0.0,
            fullness: 1.0,
            specified_mask: 0,
        }
    }
}

impl RegionDial {
    pub fn is_identity(&self) -> bool {
        (self.size - 1.0).abs() <= 1e-12
            && (self.width - 1.0).abs() <= 1e-12
            && (self.length - 1.0).abs() <= 1e-12
            && (self.depth - 1.0).abs() <= 1e-12
            && (self.girth - 1.0).abs() <= 1e-12
            && self.move_xyz.x.abs() <= 1e-12
            && self.move_xyz.y.abs() <= 1e-12
            && self.move_xyz.z.abs() <= 1e-12
            && self.angle.abs() <= 1e-12
            && self.curve.abs() <= 1e-12
            && self.square.abs() <= 1e-12
            && self.fold.abs() <= 1e-12
            && self.point.abs() <= 1e-12
            && self.flare.abs() <= 1e-12
            && (self.fullness - 1.0).abs() <= 1e-12
    }

    pub fn has_cage_fields(&self) -> bool {
        (self.size - 1.0).abs() > 1e-12
            || (self.width - 1.0).abs() > 1e-12
            || (self.length - 1.0).abs() > 1e-12
            || (self.depth - 1.0).abs() > 1e-12
            || (self.girth - 1.0).abs() > 1e-12
            || self.move_xyz.x.abs() > 1e-12
            || self.move_xyz.y.abs() > 1e-12
            || self.move_xyz.z.abs() > 1e-12
    }

    pub fn has_face_extra_fields(&self) -> bool {
        self.angle.abs() > 1e-12
            || self.curve.abs() > 1e-12
            || self.square.abs() > 1e-12
            || self.fold.abs() > 1e-12
            || self.point.abs() > 1e-12
            || self.flare.abs() > 1e-12
            || (self.fullness - 1.0).abs() > 1e-12
    }

    /// Merge an explicit member dial `over` on top of a group-inherited dial `base`.
    pub fn merge_override(base: RegionDial, over: RegionDial) -> RegionDial {
        if over.specified_mask != 0 {
            let m = over.specified_mask;
            let mut out = base;
            if (m & FIELD_SIZE) != 0 { out.size = over.size; }
            if (m & FIELD_WIDTH) != 0 { out.width = over.width; }
            if (m & FIELD_LENGTH) != 0 { out.length = over.length; }
            if (m & FIELD_DEPTH) != 0 { out.depth = over.depth; }
            if (m & FIELD_GIRTH) != 0 { out.girth = over.girth; }
            if (m & FIELD_MOVE) != 0 { out.move_xyz = over.move_xyz; }
            if (m & FIELD_ANGLE) != 0 { out.angle = over.angle; }
            if (m & FIELD_CURVE) != 0 { out.curve = over.curve; }
            if (m & FIELD_SQUARE) != 0 { out.square = over.square; }
            if (m & FIELD_FOLD) != 0 { out.fold = over.fold; }
            if (m & FIELD_POINT) != 0 { out.point = over.point; }
            if (m & FIELD_FLARE) != 0 { out.flare = over.flare; }
            if (m & FIELD_FULLNESS) != 0 { out.fullness = over.fullness; }
            out.specified_mask = base.specified_mask | m;
            out
        } else if over.is_identity() {
            over
        } else {
            let mut out = base;
            if (over.size - 1.0).abs() > 1e-12 { out.size = over.size; }
            if (over.width - 1.0).abs() > 1e-12 { out.width = over.width; }
            if (over.length - 1.0).abs() > 1e-12 { out.length = over.length; }
            if (over.depth - 1.0).abs() > 1e-12 { out.depth = over.depth; }
            if (over.girth - 1.0).abs() > 1e-12 { out.girth = over.girth; }
            if over.move_xyz.length_sq() > 1e-24 { out.move_xyz = over.move_xyz; }
            if over.angle.abs() > 1e-12 { out.angle = over.angle; }
            if over.curve.abs() > 1e-12 { out.curve = over.curve; }
            if over.square.abs() > 1e-12 { out.square = over.square; }
            if over.fold.abs() > 1e-12 { out.fold = over.fold; }
            if over.point.abs() > 1e-12 { out.point = over.point; }
            if over.flare.abs() > 1e-12 { out.flare = over.flare; }
            if (over.fullness - 1.0).abs() > 1e-12 { out.fullness = over.fullness; }
            out
        }
    }
}

/// Fine face sub-regions handled on the subdivided surface (Slice 69).
pub const FINE_FACE_REGION_NAMES: &[&str] = &[
    "forehead",
    "brow_l",
    "brow_r",
    "cheekbone_l",
    "cheekbone_r",
    "chin",
    "eye_l",
    "eye_r",
    "nose_bridge",
    "nose_tip",
    "nostril_l",
    "nostril_r",
    "lip_upper",
    "lip_lower",
    "mouth_corner_l",
    "mouth_corner_r",
    "ear_lobe_l",
    "ear_lobe_r",
    "ear_tip_l",
    "ear_tip_r",
];

pub fn is_fine_face_region(name: &str) -> bool {
    FINE_FACE_REGION_NAMES.contains(&name)
}

/// All individual region names (38 `point_region` + 7 `mass_maps` + 2 synthetic `jaw`/`neck`
/// + 20 fine face sub-regions).
pub const INDIVIDUAL_REGION_NAMES: &[&str] = &[
    "torso",
    "neck",
    "head",
    "jaw",
    "nose",
    "mouth",
    "ear_l",
    "ear_r",
    "forehead",
    "brow_l",
    "brow_r",
    "cheekbone_l",
    "cheekbone_r",
    "chin",
    "eye_l",
    "eye_r",
    "nose_bridge",
    "nose_tip",
    "nostril_l",
    "nostril_r",
    "lip_upper",
    "lip_lower",
    "mouth_corner_l",
    "mouth_corner_r",
    "ear_lobe_l",
    "ear_lobe_r",
    "ear_tip_l",
    "ear_tip_r",
    "upperarm_l",
    "upperarm_r",
    "forearm_l",
    "forearm_r",
    "hand_l",
    "hand_r",
    "finger1_l",
    "finger2_l",
    "finger3_l",
    "finger4_l",
    "finger5_l",
    "finger1_r",
    "finger2_r",
    "finger3_r",
    "finger4_r",
    "finger5_r",
    "thigh_l",
    "thigh_r",
    "shin_l",
    "shin_r",
    "foot_l",
    "foot_r",
    "toe1_l",
    "toe2_l",
    "toe3_l",
    "toe4_l",
    "toe5_l",
    "toe1_r",
    "toe2_r",
    "toe3_r",
    "toe4_r",
    "toe5_r",
    "breast_l",
    "breast_r",
    "chest_l",
    "chest_r",
    "belly",
    "buttock_l",
    "buttock_r",
    "penis",
];

/// Group aliases expanding to individual regions (an explicit side key always overrides its group).
pub fn group_members(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "ears" => Some(&["ear_l", "ear_r"]),
        "brows" => Some(&["brow_l", "brow_r"]),
        "cheekbones" => Some(&["cheekbone_l", "cheekbone_r"]),
        "eyes" => Some(&["eye_l", "eye_r"]),
        "nostrils" => Some(&["nostril_l", "nostril_r"]),
        "lips" => Some(&["lip_upper", "lip_lower"]),
        "mouth_corners" => Some(&["mouth_corner_l", "mouth_corner_r"]),
        "ear_lobes" => Some(&["ear_lobe_l", "ear_lobe_r"]),
        "ear_tips" => Some(&["ear_tip_l", "ear_tip_r"]),
        "hands" => Some(&["hand_l", "hand_r"]),
        "feet" => Some(&["foot_l", "foot_r"]),
        "arms" => Some(&["upperarm_l", "upperarm_r", "forearm_l", "forearm_r"]),
        "legs" => Some(&["thigh_l", "thigh_r", "shin_l", "shin_r"]),
        "fingers" => Some(&[
            "finger1_l",
            "finger2_l",
            "finger3_l",
            "finger4_l",
            "finger5_l",
            "finger1_r",
            "finger2_r",
            "finger3_r",
            "finger4_r",
            "finger5_r",
        ]),
        "toes" => Some(&[
            "toe1_l", "toe2_l", "toe3_l", "toe4_l", "toe5_l", "toe1_r", "toe2_r", "toe3_r",
            "toe4_r", "toe5_r",
        ]),
        "breasts" => Some(&["breast_l", "breast_r"]),
        "chest" => Some(&["chest_l", "chest_r"]),
        "buttocks" => Some(&["buttock_l", "buttock_r"]),
        "upperarms" => Some(&["upperarm_l", "upperarm_r"]),
        "forearms" => Some(&["forearm_l", "forearm_r"]),
        "thighs" => Some(&["thigh_l", "thigh_r"]),
        "shins" => Some(&["shin_l", "shin_r"]),
        _ => None,
    }
}

pub const GROUP_REGION_NAMES: &[&str] = &[
    "ears",
    "brows",
    "cheekbones",
    "eyes",
    "nostrils",
    "lips",
    "mouth_corners",
    "ear_lobes",
    "ear_tips",
    "hands",
    "feet",
    "arms",
    "legs",
    "fingers",
    "toes",
    "breasts",
    "chest",
    "buttocks",
    "upperarms",
    "forearms",
    "thighs",
    "shins",
];

fn is_mirrored_face_group(name: &str) -> bool {
    matches!(
        name,
        "ears" | "brows" | "cheekbones" | "eyes" | "nostrils" | "mouth_corners" | "ear_lobes" | "ear_tips"
    )
}

pub fn all_valid_region_names() -> Vec<&'static str> {
    let mut out = Vec::with_capacity(INDIVIDUAL_REGION_NAMES.len() + GROUP_REGION_NAMES.len());
    out.extend_from_slice(INDIVIDUAL_REGION_NAMES);
    out.extend_from_slice(GROUP_REGION_NAMES);
    out
}

/// Validate `regions` keys and factor/move values, expanding group aliases first and letting
/// explicit individual/side keys override their group. Returns an empty map when all dials are
/// identity (strict no-op).
pub fn expand_and_validate_regions(
    raw: &BTreeMap<String, RegionDial>,
) -> Result<BTreeMap<String, RegionDial>, String> {
    if raw.is_empty() {
        return Ok(BTreeMap::new());
    }
    let valid_set: BTreeSet<&str> = INDIVIDUAL_REGION_NAMES
        .iter()
        .chain(GROUP_REGION_NAMES.iter())
        .copied()
        .collect();

    for (name, d) in raw {
        if !valid_set.contains(name.as_str()) {
            let names = all_valid_region_names().join(", ");
            return Err(format!(
                "regions: unknown region {name:?}; valid regions and groups are: {names}"
            ));
        }
        for (fname, val) in [
            ("size", d.size),
            ("width", d.width),
            ("length", d.length),
            ("depth", d.depth),
            ("girth", d.girth),
            ("fullness", d.fullness),
        ] {
            if !val.is_finite() || val <= 0.0 {
                return Err(format!(
                    "regions[{name:?}].{fname}: must be a finite number > 0 (got {val})"
                ));
            }
        }
        for (fname, val) in [
            ("angle", d.angle),
            ("curve", d.curve),
            ("square", d.square),
            ("fold", d.fold),
            ("point", d.point),
            ("flare", d.flare),
        ] {
            if !val.is_finite() {
                return Err(format!(
                    "regions[{name:?}].{fname}: must be a finite number (got {val})"
                ));
            }
        }
        if !d.move_xyz.x.is_finite() || !d.move_xyz.y.is_finite() || !d.move_xyz.z.is_finite() {
            return Err(format!(
                "regions[{name:?}].move: coordinates must be finite"
            ));
        }
    }

    // 1. Expand groups first
    let mut expanded: BTreeMap<String, RegionDial> = BTreeMap::new();
    for (name, &d) in raw {
        if let Some(members) = group_members(name) {
            let mirror_x = is_mirrored_face_group(name);
            for &m in members {
                // For chained limb groups (`arms`, `legs`), apply `move` only to the proximal
                // segment (`upperarm_*` / `thigh_*`) because kinematic carry moves the distal
                // segment rigidly by the same offset (no double-move step at elbow/knee).
                let is_chain_distal = (name == "arms" && m.starts_with("forearm_"))
                    || (name == "legs" && m.starts_with("shin_"));
                let md = if is_chain_distal {
                    RegionDial {
                        move_xyz: Vec3::ZERO,
                        ..d
                    }
                } else if mirror_x && m.ends_with("_r") {
                    RegionDial {
                        move_xyz: Vec3::new(-d.move_xyz.x, d.move_xyz.y, d.move_xyz.z),
                        ..d
                    }
                } else {
                    d
                };
                expanded.insert(m.to_string(), md);
            }
        }
    }
    // 2. Explicit individual/side keys override their group per field (inheriting unset group fields)
    for (name, &d) in raw {
        if group_members(name).is_none() {
            if let Some(&base) = expanded.get(name) {
                expanded.insert(name.clone(), RegionDial::merge_override(base, d));
            } else {
                expanded.insert(name.clone(), d);
            }
        }
    }
    // Drop identity entries so identity dials are a strict 0.0000 mm no-op
    expanded.retain(|_, d| !d.is_identity());
    Ok(expanded)
}

struct CachedBodyGraph {
    adj: Vec<Vec<usize>>,
    main_comp: Vec<bool>,
    outer_tris: Vec<[usize; 3]>,
}

fn cached_body_graph(data: &PersonBodyData) -> &'static CachedBodyGraph {
    static GRAPH: std::sync::OnceLock<CachedBodyGraph> = std::sync::OnceLock::new();
    GRAPH.get_or_init(|| {
        let (adj, main_comp) = build_body_adj(data);
        let n = data.n_verts;
        let mut outer_tris: Vec<[usize; 3]> = Vec::with_capacity(data.faces.len() * 2);
        for f in &data.faces {
            if f.len() < 3 || !f.iter().all(|&v| v < n && main_comp[v]) {
                continue;
            }
            outer_tris.push([f[0], f[1], f[2]]);
            if f.len() == 4 {
                outer_tris.push([f[0], f[2], f[3]]);
            }
        }
        CachedBodyGraph {
            adj,
            main_comp,
            outer_tris,
        }
    })
}

fn build_body_adj(data: &PersonBodyData) -> (Vec<Vec<usize>>, Vec<bool>) {
    let n = data.n_verts;
    let mut adj_set: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
    for f in &data.faces[..data.n_body_faces] {
        let m = f.len();
        for k in 0..m {
            let a = f[k];
            let b = f[(k + 1) % m];
            if a < n && b < n && a != b {
                adj_set[a].insert(b);
                adj_set[b].insert(a);
            }
        }
    }
    let adj: Vec<Vec<usize>> = adj_set.into_iter().map(|s| s.into_iter().collect()).collect();
    // Identify main connected component (vertex 0); disconnected verts are the inner-mouth shell.
    let mut main_comp = vec![false; n];
    let mut stack = vec![0usize];
    main_comp[0] = true;
    while let Some(u) = stack.pop() {
        for &v in &adj[u] {
            if !main_comp[v] {
                main_comp[v] = true;
                stack.push(v);
            }
        }
    }
    (adj, main_comp)
}

fn diffuse_weights(
    w: &mut [f64],
    adj: &[Vec<usize>],
    allowed: &[bool],
    pin_core: Option<&[bool]>,
    passes: usize,
    alpha: f64,
) {
    let n = w.len();
    let mut next = vec![0.0_f64; n];
    for _ in 0..passes {
        for i in 0..n {
            if !allowed[i] {
                next[i] = 0.0;
                continue;
            }
            if pin_core.is_some_and(|p| p[i]) {
                next[i] = w[i];
                continue;
            }
            if adj[i].is_empty() {
                next[i] = w[i];
                continue;
            }
            let mut sum = 0.0;
            let mut cnt = 0.0;
            for &j in &adj[i] {
                if allowed[j] {
                    sum += w[j];
                    cnt += 1.0;
                }
            }
            let avg = if cnt > 0.0 { sum / cnt } else { w[i] };
            next[i] = w[i] + alpha * (avg - w[i]);
        }
        w.copy_from_slice(&next);
    }
}

fn transform_in_frame(
    p: Vec3,
    pivot: Vec3,
    ax_w: Vec3,
    ax_l: Vec3,
    ax_d: Vec3,
    sw: f64,
    sl: f64,
    sd: f64,
    mv: Vec3,
) -> Vec3 {
    let rel = p.sub(pivot);
    let cw = rel.dot(ax_w);
    let cl = rel.dot(ax_l);
    let cd = rel.dot(ax_d);
    pivot
        .add(ax_w.scale(cw * sw))
        .add(ax_l.scale(cl * sl))
        .add(ax_d.scale(cd * sd))
        .add(mv)
}

fn joint_is_in_set(jname: &str, reg: &str) -> bool {
    match reg {
        "torso" => matches!(
            jname,
            "pelvis" | "spine-1" | "spine-2" | "spine-3" | "spine-4" | "l-clavicle" | "r-clavicle" | "l-scapula" | "r-scapula"
        ),
        "neck" => jname == "neck",
        "head" => matches!(
            jname,
            "head" | "head-2" | "jaw" | "mouth" | "l-upperlid" | "l-lowerlid" | "r-upperlid" | "r-lowerlid"
                | "tongue-1" | "tongue-2" | "tongue-3" | "tongue-4"
        ) || jname.contains("eye") || jname.contains("lip") || jname.contains("brow") || jname.contains("cheek") || jname.contains("orb"),
        "jaw" => jname == "jaw",
        "mouth" => jname == "mouth" || jname.contains("lip") || jname.starts_with("tongue"),
        "upperarm_l" => jname == "l-shoulder",
        "upperarm_r" => jname == "r-shoulder",
        "forearm_l" => jname == "l-elbow",
        "forearm_r" => jname == "r-elbow",
        "hand_l" => jname.starts_with("l-hand") || jname.starts_with("l-finger-"),
        "hand_r" => jname.starts_with("r-hand") || jname.starts_with("r-finger-"),
        "thigh_l" => jname == "l-upper-leg",
        "thigh_r" => jname == "r-upper-leg",
        "shin_l" => jname == "l-knee",
        "shin_r" => jname == "r-knee",
        "foot_l" => jname == "l-ankle" || jname.starts_with("l-foot") || jname.starts_with("l-toe-"),
        "foot_r" => jname == "r-ankle" || jname.starts_with("r-foot") || jname.starts_with("r-toe-"),
        r if r.starts_with("finger") => {
            let side = if r.ends_with("_l") { "l" } else { "r" };
            let num = &r[6..7];
            jname.starts_with(&format!("{side}-finger-{num}-"))
        }
        r if r.starts_with("toe") => {
            let side = if r.ends_with("_l") { "l" } else { "r" };
            let num = &r[3..4];
            jname.starts_with(&format!("{side}-toe-{num}-"))
        }
        _ => false,
    }
}

fn is_downstream_region(cand: &str, parent: &str) -> bool {
    match parent {
        "neck" => matches!(cand, "head" | "ear_l" | "ear_r" | "nose" | "mouth"),
        "upperarm_l" => cand == "forearm_l" || cand == "hand_l" || (cand.starts_with("finger") && cand.ends_with("_l")),
        "upperarm_r" => cand == "forearm_r" || cand == "hand_r" || (cand.starts_with("finger") && cand.ends_with("_r")),
        "forearm_l" => cand == "hand_l" || (cand.starts_with("finger") && cand.ends_with("_l")),
        "forearm_r" => cand == "hand_r" || (cand.starts_with("finger") && cand.ends_with("_r")),
        "thigh_l" => cand == "shin_l" || cand == "foot_l" || (cand.starts_with("toe") && cand.ends_with("_l")),
        "thigh_r" => cand == "shin_r" || cand == "foot_r" || (cand.starts_with("toe") && cand.ends_with("_r")),
        "shin_l" => cand == "foot_l" || (cand.starts_with("toe") && cand.ends_with("_l")),
        "shin_r" => cand == "foot_r" || (cand.starts_with("toe") && cand.ends_with("_r")),
        _ => false,
    }
}

fn is_downstream_joint(jname: &str, parent: &str) -> bool {
    match parent {
        "neck" => joint_is_in_set(jname, "head"),
        "upperarm_l" => jname == "l-elbow" || joint_is_in_set(jname, "hand_l"),
        "upperarm_r" => jname == "r-elbow" || joint_is_in_set(jname, "hand_r"),
        "forearm_l" => joint_is_in_set(jname, "hand_l"),
        "forearm_r" => joint_is_in_set(jname, "hand_r"),
        "thigh_l" => jname == "l-knee" || joint_is_in_set(jname, "foot_l"),
        "thigh_r" => jname == "r-knee" || joint_is_in_set(jname, "foot_r"),
        "shin_l" => joint_is_in_set(jname, "foot_l"),
        "shin_r" => joint_is_in_set(jname, "foot_r"),
        _ => false,
    }
}

/// Apply validated region dials (`size`, `width`, `length`, `depth`, `move`) procedurally to
/// cage vertices and joints in proximal-to-distal order with smooth graph-diffused border falloff,
/// non-crossing anatomical clearance, and rigid kinematic chain carry. Leaves `regions.is_empty()`
/// a strict no-op.
pub fn apply_region_dials(
    verts: &mut [Vec3],
    joints: &mut [Vec3],
    data: &PersonBodyData,
    regions: &BTreeMap<String, RegionDial>,
) {
    if regions.is_empty() {
        return;
    }
    let n = verts.len();
    let graph = cached_body_graph(data);
    let adj = &graph.adj;
    let main_comp = &graph.main_comp;
    let stature = {
        let mut lo = f64::INFINITY;
        let mut hi = f64::NEG_INFINITY;
        for p in verts.iter() {
            lo = lo.min(p.y);
            hi = hi.max(p.y);
        }
        (hi - lo).max(0.5)
    };
    let k = stature / REF_H;
    let hole_set: BTreeSet<usize> = data
        .hole_loop
        .iter()
        .copied()
        .chain(std::iter::once(850))
        .collect();

    // Save pre-dial vertices so triangle-level anti-fold polish guarantees 0 turned faces.
    let pre_verts = verts.to_vec();
    let mut touched = vec![false; n];

    // Strict proximal -> distal kinematic order:
    for &reg_name in INDIVIDUAL_REGION_NAMES {
        let Some(&dial) = regions.get(reg_name) else {
            continue;
        };
        if !dial.has_cage_fields() || reg_name == "penis" || is_fine_face_region(reg_name) {
            continue;
        }
        let sw = if matches!(reg_name, "jaw" | "nose" | "mouth") {
            dial.size * dial.girth
        } else {
            dial.size * dial.width * dial.girth
        };
        let sl = if reg_name == "nose" {
            dial.size
        } else {
            dial.size * dial.length
        };
        let sd = dial.size * dial.depth * dial.girth;
        let mv = dial.move_xyz;
        if matches!(reg_name, "jaw" | "nose" | "mouth")
            && (sw - 1.0).abs() <= 1e-12
            && (sl - 1.0).abs() <= 1e-12
            && (sd - 1.0).abs() <= 1e-12
            && mv.length_sq() <= 1e-16
        {
            continue;
        }

        // Current snapshot of verts & joints before applying this single region dial.
        let cur_v = verts.to_vec();
        let cur_j = joints.to_vec();
        let jpos = |name: &str| -> Vec3 { cur_j[data.joint_index[name]] };

        // Special analytical C1 diffeomorphism for `neck` so the shoulders stay 100% level
        // (no volcano/cone pull), radial bulge feathers smoothly to 0 at both collar and jaw,
        // vertical stretch is strictly monotone for any `sl > 0`, and the entire head rides rigidly!
        if reg_name == "neck" {
            let neck = jpos("neck");
            let head = jpos("head");
            let jaw = jpos("jaw");
            let sh_half_w = (0.5 * (jpos("l-shoulder").x - jpos("r-shoulder").x).abs()).max(0.14 * k);
            let y_bot = neck.y - 0.022 * k;
            let y_top = (neck.y + 0.44 * (head.y - neck.y))
                .min(jaw.y + 0.008 * k)
                .max(neck.y + 0.045 * k);
            let span = (y_top - y_bot).max(0.03 * k);
            let carry_dy = span * (sl - 1.0);
            let head_shift = Vec3::new(mv.x, carry_dy + mv.y, mv.z);
            let cx = neck.x;

            // Measure the actual neck column radius & Z-center from cage vertices in the neck band
            let mut max_rx = 0.0_f64;
            let mut z_min = f64::INFINITY;
            let mut z_max = f64::NEG_INFINITY;
            let mut found_col = false;
            for i in 0..n {
                if !main_comp[i] {
                    continue;
                }
                let r = data.region_names[data.point_region[i] as usize].as_str();
                if !(r == "torso" || r == "head") {
                    continue;
                }
                let p = cur_v[i];
                if p.y >= y_bot && p.y <= y_top && p.z <= jaw.z - 0.032 * k && (p.x - cx).abs() <= 0.50 * sh_half_w {
                    max_rx = max_rx.max((p.x - cx).abs());
                    z_min = z_min.min(p.z);
                    z_max = z_max.max(p.z);
                    found_col = true;
                }
            }
            let neck_rx = if found_col {
                max_rx.clamp(0.062 * k, (0.48 * sh_half_w).min(0.125 * k))
            } else {
                0.062 * k
            };
            let (cz, neck_rz) = if found_col && z_max > z_min + 0.02 * k {
                (0.5 * (z_min + z_max), (0.5 * (z_max - z_min)).clamp(0.045 * k, 0.11 * k))
            } else {
                (neck.z, 0.065 * k)
            };

            for i in 0..n {
                let p = cur_v[i];
                if !main_comp[i] {
                    verts[i] = p.add(head_shift);
                    touched[i] = true;
                    continue;
                }
                let r = data.region_names[data.point_region[i] as usize].as_str();
                if is_downstream_region(r, "neck") && (r != "head" || p.y >= y_top) {
                    verts[i] = p.add(head_shift);
                    touched[i] = true;
                    continue;
                }
                if !(r == "torso" || r == "head") || p.y <= y_bot - 0.015 * k {
                    continue;
                }
                // Tight cylindrical lateral mask anchored to the body's actual neck radius so
                // Keep the shoulder and deltoid positions fixed.
                let rad_x = (p.x - cx).abs();
                let mx = if p.y >= y_top {
                    1.0
                } else {
                    1.0 - smoothstep(((rad_x - (neck_rx + 0.008 * k)) / (0.036 * k)).clamp(0.0, 1.0))
                };
                if mx <= 1e-6 {
                    continue;
                }
                // Keep chin/under-jaw vertices forward of the neck cylinder out of radial scaling
                // so `neck.depth` thickens the neck rather than jutting the chin!
                let mz = 1.0 - smoothstep(((p.z - (cz + neck_rz + 0.012 * k)) / (0.032 * k)).clamp(0.0, 1.0));
                let u = ((p.y - y_bot) / span).clamp(0.0, 1.0);
                // Monotone C1 blend: derivative in [0.75, 1.125], strictly positive even at sl=0.5!
                let fu = 0.75 * u + 0.25 * smoothstep(u);
                let bell = (std::f64::consts::PI * u).sin();
                let bell2 = bell * bell;
                let rx_sc = 1.0 + (sw - 1.0) * bell2 * mx * mz;
                let rz_sc = 1.0 + (sd - 1.0) * bell2 * mx * mz;
                let nx = cx + (p.x - cx) * rx_sc + mv.x * fu * mx;
                let ny = p.y + (carry_dy + mv.y) * fu * mx;
                let nz = cz + (p.z - cz) * rz_sc + mv.z * fu * mx;
                verts[i] = Vec3::new(nx, ny, nz);
                touched[i] = true;
            }
            for (ji, jname) in data.joint_names.iter().enumerate() {
                if is_downstream_joint(jname, "neck") {
                    joints[ji] = cur_j[ji].add(head_shift);
                }
            }
            continue;
        }

        let mut w_deform = vec![0.0_f64; n];
        let mut w_carry = vec![0.0_f64; n];
        let mut allowed = vec![true; n];
        let mut pin_core = vec![false; n];
        let mut diff_passes = 3usize;
        let mut diff_alpha = 0.50_f64;
        let mut spatial_sigma = 0.0_f64;
        let mut move_sigma = 0.0_f64;
        let mut carry_delta = Vec3::ZERO;
        let mut distal_joint_idx: Option<usize> = None;
        let mut carry_inner_mouth = false;
        let mut scale_inner_mouth = false;
        let mut midline_guard: f64 = 0.0; // +1.0 => keep x >= +gap; -1.0 => keep x <= -gap
        let mut eff_mv = mv;

        let (pivot, ax_w, ax_l, ax_d) = match reg_name {
            "torso" => {
                let pel = jpos("pelvis");
                let neck = jpos("neck");
                let piv = pel.add(neck).scale(0.5);
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    if (r == "torso" || hole_set.contains(&i)) && main_comp[i] {
                        w_deform[i] = 1.0;
                        if hole_set.contains(&i) {
                            pin_core[i] = true;
                        }
                    }
                    allowed[i] = main_comp[i]
                        && (hole_set.contains(&i)
                            || matches!(
                                r,
                                "torso" | "thigh_l" | "thigh_r" | "upperarm_l" | "upperarm_r" | "head"
                            ));
                }
                diff_passes = 4;
                (piv, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
            }
            "head" => {
                // Pin the entire head/face/ears/nose/mouth above the lower neck so the eyes,
                // nose, and lips transform by ONE uniform affine map (0 eye-socket pinch!).
                let neck = jpos("neck");
                let head = jpos("head");
                let y_lo = neck.y + 0.06 * (head.y - neck.y);
                let y_full = neck.y + 0.28 * (head.y - neck.y);
                let piv = Vec3::new(0.0, neck.y + 0.58 * (head.y - neck.y), head.z);
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    if !main_comp[i] {
                        continue;
                    }
                    if matches!(r, "head" | "ear_l" | "ear_r" | "nose" | "mouth") {
                        let t_y = smoothstep(((cur_v[i].y - y_lo) / (y_full - y_lo).max(0.02)).clamp(0.0, 1.0));
                        w_deform[i] = if r == "head" { t_y } else { 1.0 };
                        if w_deform[i] >= 0.99 || r != "head" {
                            pin_core[i] = true;
                        }
                    }
                    allowed[i] = matches!(r, "head" | "ear_l" | "ear_r" | "nose" | "mouth" | "torso");
                }
                scale_inner_mouth = true;
                diff_passes = 3;
                (piv, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
            }
            "jaw" => {
                // Synthetic jaw: lower mandible + chin below the cheekbones/mouth.
                // Width-only widens the mandibular arch & jaw angles cleanly without stretching
                // the mouth; vertical/depth/move carry the mouth coherently so lips never pinch.
                let jaw = jpos("jaw");
                let neck = jpos("neck");
                let head = jpos("head");
                let piv = Vec3::new(0.0, neck.y + 0.34 * (head.y - neck.y), jaw.z - 0.010 * k);
                let width_only = mv.length() < 1e-4 && (sl - 1.0).abs() < 1e-4 && (sd - 1.0).abs() < 1e-4;
                let mut mouth_cen = Vec3::ZERO;
                let mut m_cnt = 0.0;
                for i in 0..n {
                    if main_comp[i] && data.region_names[data.point_region[i] as usize] == "mouth" {
                        mouth_cen = mouth_cen.add(cur_v[i]);
                        m_cnt += 1.0;
                    }
                }
                if m_cnt > 0.0 {
                    mouth_cen = mouth_cen.scale(1.0 / m_cnt);
                } else {
                    mouth_cen = jpos("mouth");
                }
                let jaw_wt = |p: Vec3| -> f64 {
                    let y_top = if width_only && p.x.abs() < 0.048 * k {
                        mouth_cen.y - 0.028 * k
                    } else {
                        jaw.y + 0.005 * k
                    };
                    let y_fade = if width_only { 0.022 * k } else { 0.048 * k };
                    let below_cheek =
                        1.0 - smoothstep(((p.y - y_top) / y_fade).clamp(0.0, 1.0));
                    let above_neck =
                        smoothstep(((p.y - (neck.y + 0.015 * k)) / (0.040 * k)).clamp(0.0, 1.0));
                    let z_back = if width_only { jaw.z - 0.095 * k } else { jaw.z - 0.060 * k };
                    let fwd = smoothstep(((p.z - z_back) / (0.045 * k)).clamp(0.0, 1.0));
                    below_cheek * above_neck * fwd
                };
                let w_mouth = if width_only { 0.0 } else { jaw_wt(mouth_cen) };
                for i in 0..n {
                    if !main_comp[i] {
                        continue;
                    }
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    allowed[i] = if width_only {
                        matches!(r, "head" | "torso")
                            && (cur_v[i].y < mouth_cen.y - 0.022 * k || cur_v[i].x.abs() > 0.058 * k)
                    } else {
                        matches!(r, "head" | "mouth" | "torso")
                    };
                    if r == "mouth" {
                        w_deform[i] = w_mouth;
                    } else if r == "head" {
                        w_deform[i] = if allowed[i] { jaw_wt(cur_v[i]) } else { 0.0 };
                    }
                }
                move_sigma = 0.050 * k;
                scale_inner_mouth = !width_only && w_mouth > 0.25;
                carry_inner_mouth = !width_only && !scale_inner_mouth;
                diff_passes = if width_only { 1 } else { 5 };
                (piv, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
            }
            "nose" => {
                let eye_y = 0.5 * (jpos("l-eye").y + jpos("r-eye").y);
                let eye_x = 0.5 * (jpos("l-eye").x - jpos("r-eye").x).abs();
                let ns = k.min(1.0);
                let allow_eye_glide = mv.length() > 1e-4;
                let mut root = Vec3::ZERO;
                let mut w_root_sum = 0.0;
                let mut min_z = f64::INFINITY;
                let mut min_y = f64::INFINITY;
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    if r == "nose" && main_comp[i] {
                        let p = cur_v[i];
                        // Taper upper `"nose"` cage vertices gently to 0 well below `eye_y` so even
                        // large changes to `nose.size` leave the forehead unchanged.
                        let y_taper = if allow_eye_glide {
                            1.0
                        } else {
                            1.0 - smoothstep(((p.y - (eye_y - 0.032 * ns)) / (0.022 * ns)).clamp(0.0, 1.0))
                        };
                        if y_taper > 1e-4 {
                            w_deform[i] = y_taper;
                            if y_taper >= 0.95 {
                                pin_core[i] = true;
                            }
                            root = root.add(p.scale(y_taper));
                            w_root_sum += y_taper;
                            min_z = min_z.min(p.z);
                            min_y = min_y.min(p.y);
                        }
                    }
                }
                let cen = if w_root_sum > 1e-6 {
                    root.scale(1.0 / w_root_sum)
                } else {
                    jpos("head")
                };
                if !min_y.is_finite() {
                    min_y = cen.y - 0.015 * ns;
                }
                if !min_z.is_finite() {
                    min_z = cen.z - 0.015 * ns;
                }
                // Exclude eye sockets, brows/forehead, cheeks, and lips when scaling the nose.
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    let p = cur_v[i];
                    let in_eye = !allow_eye_glide
                        && r == "head"
                        && p.x.abs() > (0.34 * eye_x).max(0.010 * ns)
                        && p.y > eye_y - 0.024 * ns;
                    let in_brow = !allow_eye_glide && p.y > eye_y - 0.010 * ns;
                    let below_nose = !allow_eye_glide && r == "head" && p.y < min_y - 0.005 * ns;
                    let far_cheek = !allow_eye_glide
                        && r == "head"
                        && p.x.abs() > (1.10 * eye_x).max(0.030 * ns);
                    allowed[i] = main_comp[i]
                        && (if allow_eye_glide {
                            matches!(r, "nose" | "head" | "mouth")
                        } else {
                            matches!(r, "nose" | "head")
                        })
                        && !in_eye
                        && !in_brow
                        && !below_nose
                        && !far_cheek;
                }
                let piv = Vec3::new(cen.x, cen.y, min_z - 0.008 * ns);
                spatial_sigma = if allow_eye_glide {
                    0.016 * k
                } else {
                    0.014 * ns
                };
                move_sigma = 0.052 * k;
                diff_passes = if allow_eye_glide { 3 } else { 2 };
                (piv, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
            }
            "mouth" => {
                let ms = k.min(1.0);
                let mut sum = Vec3::ZERO;
                let mut cnt = 0.0;
                let mut mouth_max_y = f64::NEG_INFINITY;
                let big_move = mv.length() > 0.014 * ms
                    || (sw - 1.0).abs() > 0.35
                    || (sl - 1.0).abs() > 0.35
                    || (sd - 1.0).abs() > 0.35;
                let is_mouth_move = mv.length() > 1e-4;
                let mut adj_nose = vec![false; n];
                if !big_move {
                    for i in 0..n {
                        if data.region_names[data.point_region[i] as usize] == "nose" {
                            adj_nose[i] = true;
                            for &nb in &adj[i] {
                                adj_nose[nb] = true;
                            }
                        }
                    }
                }
                // First compute the centroid of `"mouth"` vertices so our upper/lower cutoffs are
                // anchored to the true lip midline rather than cheek/chin labels.
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    if r == "mouth" && main_comp[i] {
                        sum = sum.add(cur_v[i]);
                        mouth_max_y = mouth_max_y.max(cur_v[i].y);
                        cnt += 1.0;
                    }
                }
                let piv = if cnt > 0.0 { sum.scale(1.0 / cnt) } else { jpos("mouth") };
                if !mouth_max_y.is_finite() {
                    mouth_max_y = piv.y + 0.012 * ms;
                }
                let y_cap = mouth_max_y.min(piv.y + 0.010 * ms);
                let y_mv_cap = mouth_max_y.min(piv.y + 0.022 * k);
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    if r == "mouth" && main_comp[i] {
                        if big_move
                            || (is_mouth_move && cur_v[i].y <= y_mv_cap)
                            || (!adj_nose[i] && cur_v[i].y <= y_cap)
                        {
                            w_deform[i] = 1.0;
                            pin_core[i] = true;
                        }
                    }
                }
                // Keep ordinary mouth changes off the nose, eyes and chin.
                // Widen smoothly for extreme moves (> 14 mm * ms).
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    let below_mouth = !big_move && r == "head" && cur_v[i].y < piv.y - 0.028 * ms;
                    allowed[i] = if big_move {
                        main_comp[i] && matches!(r, "mouth" | "head" | "nose")
                    } else if is_mouth_move {
                        let y_lim_mv = if cur_v[i].x.abs() >= 0.036 * ms {
                            y_mv_cap + 0.004 * ms
                        } else {
                            y_mv_cap + 0.001 * ms
                        };
                        main_comp[i]
                            && !below_mouth
                            && ((r == "mouth" && cur_v[i].y <= y_mv_cap)
                                || (r == "head" && cur_v[i].y <= y_lim_mv && !adj_nose[i]))
                    } else {
                        let y_lim = if cur_v[i].x.abs() >= 0.036 * ms {
                            y_cap + 0.002 * ms
                        } else {
                            y_cap - 0.001 * ms
                        };
                        main_comp[i]
                            && !below_mouth
                            && ((r == "mouth" && !adj_nose[i] && cur_v[i].y <= y_cap)
                                || (r == "head" && cur_v[i].y <= y_lim && !adj_nose[i]))
                    };
                }
                spatial_sigma = if big_move {
                    0.026 * k
                } else if is_mouth_move {
                    0.011 * ms
                } else {
                    0.010 * ms
                };
                move_sigma = if big_move { 0.052 * k } else { 0.026 * ms };
                scale_inner_mouth = true;
                diff_passes = if big_move { 4 } else { 2 };
                (piv, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
            }
            "ear_l" | "ear_r" => {
                // Slice 71 (faces F1): free-standing ear insert handles `ear_l` / `ear_r`
                // cage dials (`size`, `width`, `length`, `depth`, `move`) directly inside
                // `person_head::apply_head_cage_surgery` without distorting the temporal skull loop.
                continue;
            }
            "upperarm_l" | "upperarm_r" | "forearm_l" | "forearm_r" | "thigh_l" | "thigh_r"
            | "shin_l" | "shin_r" => {
                let (j_prox_name, j_dist_name) = match reg_name {
                    "upperarm_l" => ("l-shoulder", "l-elbow"),
                    "upperarm_r" => ("r-shoulder", "r-elbow"),
                    "forearm_l" => ("l-elbow", "l-hand"),
                    "forearm_r" => ("r-elbow", "r-hand"),
                    "thigh_l" => ("l-upper-leg", "l-knee"),
                    "thigh_r" => ("r-upper-leg", "r-knee"),
                    "shin_l" => ("l-knee", "l-ankle"),
                    _ => ("r-knee", "r-ankle"),
                };
                let piv = jpos(j_prox_name);
                let dist_idx = data.joint_index[j_dist_name];
                let dist_pt = cur_j[dist_idx];
                distal_joint_idx = Some(dist_idx);
                let ax_l = unit_vec(dist_pt.sub(piv));
                let ref_z = Vec3::new(0.0, 0.0, 1.0);
                let ax_d = unit_vec(ref_z.sub(ax_l.scale(ref_z.dot(ax_l))));
                let ax_w = unit_vec(ax_l.cross(ax_d));
                let seg_len = dist_pt.sub(piv).length().max(0.05);

                if reg_name == "thigh_l" || reg_name == "shin_l" {
                    midline_guard = 1.0;
                } else if reg_name == "thigh_r" || reg_name == "shin_r" {
                    midline_guard = -1.0;
                }
                // For upperarms expanding in girth, shift medial edge slightly outward so thick
                // arms grow outward away from the ribs instead of crossing into the armpit!
                if matches!(reg_name, "upperarm_l" | "upperarm_r") && sw.max(sd) > 1.05 {
                    let sgn = if reg_name == "upperarm_l" { 1.0 } else { -1.0 };
                    eff_mv = eff_mv.add(Vec3::new(sgn * 0.018 * k * (sw.max(sd) - 1.0), 0.0, 0.0));
                }
                // For thighs expanding in width, shift slightly outward so inner thighs stay clear!
                if matches!(reg_name, "thigh_l" | "thigh_r") && sw > 1.05 {
                    let sgn = if reg_name == "thigh_l" { 1.0 } else { -1.0 };
                    eff_mv = eff_mv.add(Vec3::new(sgn * 0.028 * k * (sw - 1.0), 0.0, 0.0));
                }

                for i in 0..n {
                    if !main_comp[i] {
                        allowed[i] = false;
                        continue;
                    }
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    if is_downstream_region(r, reg_name) {
                        w_carry[i] = 1.0;
                        allowed[i] = false;
                    } else if r == reg_name {
                        let t = (cur_v[i].sub(piv).dot(ax_l) / seg_len).clamp(0.0, 1.0);
                        w_deform[i] = smoothstep((t / 0.30).clamp(0.0, 1.0));
                    } else {
                        let is_prox = match reg_name {
                            "upperarm_l" | "upperarm_r" | "thigh_l" | "thigh_r" => r == "torso",
                            "forearm_l" => r == "upperarm_l",
                            "forearm_r" => r == "upperarm_r",
                            "shin_l" => r == "thigh_l",
                            "shin_r" => r == "thigh_r",
                            _ => false,
                        };
                        allowed[i] = is_prox;
                    }
                }
                let dist_new = transform_in_frame(dist_pt, piv, ax_w, ax_l, ax_d, sw, sl, sd, eff_mv);
                carry_delta = dist_new.sub(dist_pt);
                diff_passes = 4;
                (piv, ax_w, ax_l, ax_d)
            }
            "hand_l" | "hand_r" => {
                let side = if reg_name == "hand_l" { "l" } else { "r" };
                let sfx = format!("_{side}");
                let piv = jpos(&format!("{side}-hand"));
                let mid_k = jpos(&format!("{side}-finger-3-1"));
                let ax_l = unit_vec(mid_k.sub(piv));
                let ref_z = Vec3::new(0.0, 0.0, 1.0);
                let ax_d = unit_vec(ref_z.sub(ax_l.scale(ref_z.dot(ax_l))));
                let ax_w = unit_vec(ax_l.cross(ax_d));
                let fore_reg = format!("forearm_{side}");
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    let in_hand = r == reg_name || (r.starts_with("finger") && r.ends_with(&sfx));
                    allowed[i] = main_comp[i] && (in_hand || r == fore_reg);
                    if in_hand && main_comp[i] {
                        let t = (cur_v[i].sub(piv).dot(ax_l) / (0.045 * k)).clamp(0.0, 1.0);
                        if r.starts_with("finger") || t > 0.45 {
                            w_deform[i] = 1.0;
                            pin_core[i] = true;
                        } else {
                            w_deform[i] = smoothstep(t);
                        }
                    }
                }
                diff_passes = 4;
                (piv, ax_w, ax_l, ax_d)
            }
            "foot_l" | "foot_r" => {
                let side = if reg_name == "foot_l" { "l" } else { "r" };
                let sfx = format!("_{side}");
                let piv = jpos(&format!("{side}-ankle"));
                let shin_reg = format!("shin_{side}");
                midline_guard = if side == "l" { 1.0 } else { -1.0 };
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    let in_foot = r == reg_name || (r.starts_with("toe") && r.ends_with(&sfx));
                    allowed[i] = main_comp[i] && (in_foot || r == shin_reg);
                    if in_foot && main_comp[i] {
                        w_deform[i] = 1.0;
                        if r.starts_with("toe") {
                            pin_core[i] = true;
                        }
                    }
                }
                diff_passes = 3;
                (piv, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0))
            }
            r if r.starts_with("finger") => {
                let side = if r.ends_with("_l") { "l" } else { "r" };
                let num = &r[6..7];
                let piv = jpos(&format!("{side}-finger-{num}-1"));
                let tip = jpos(&format!("{side}-finger-{num}-4"));
                let ax_l = unit_vec(tip.sub(piv));
                // Palm-across axis from little-knuckle -> index-knuckle so adjacent thick fingers
                // fan cleanly apart instead of colliding into each other!
                let k_idx = jpos(&format!("{side}-finger-2-1"));
                let k_lit = jpos(&format!("{side}-finger-5-1"));
                let palm_raw = k_idx.sub(k_lit);
                let ax_w = unit_vec(palm_raw.sub(ax_l.scale(palm_raw.dot(ax_l))));
                let ax_d = unit_vec(ax_l.cross(ax_w));
                let hand_reg = format!("hand_{side}");
                let sfx = format!("_{side}");

                // Automatic inter-finger fan when girth grows > 1.0 so thick fingers stay cleanly
                // separated with zero finger-to-finger crossing!
                let girth = sw.max(sd);
                if girth > 1.02 {
                    let slot: f64 = match num {
                        "1" => 2.2,
                        "2" => 1.1,
                        "3" => 0.0,
                        "4" => -1.1,
                        _ => -2.2,
                    };
                    eff_mv = eff_mv.add(ax_w.scale(slot * 0.0135 * k * (girth - 1.0)));
                }
                // For move != 0, allow smooth neighbor carry across palm/adjacent fingers so a
                // 3 cm sideways move glides the fingers cleanly instead of crossing into neighbors.
                let has_mv = mv.length() > 1e-4;
                for i in 0..n {
                    let rn = data.region_names[data.point_region[i] as usize].as_str();
                    let same_hand = rn == hand_reg || (rn.starts_with("finger") && rn.ends_with(&sfx));
                    allowed[i] = main_comp[i] && if has_mv { same_hand } else { rn == r || rn == hand_reg };
                    if rn == r && main_comp[i] {
                        w_deform[i] = 1.0;
                        pin_core[i] = true;
                    }
                }
                move_sigma = 0.048 * k;
                diff_passes = 3;
                (piv, ax_w, ax_l, ax_d)
            }
            r if r.starts_with("toe") => {
                let side = if r.ends_with("_l") { "l" } else { "r" };
                let sfx = format!("_{side}");
                let foot_reg = format!("foot_{side}");
                let mut sum = Vec3::ZERO;
                let mut cnt = 0.0;
                for i in 0..n {
                    let rn = data.region_names[data.point_region[i] as usize].as_str();
                    allowed[i] = main_comp[i]
                        && (rn == foot_reg || (rn.starts_with("toe") && rn.ends_with(&sfx)));
                    if rn == r && main_comp[i] {
                        w_deform[i] = 1.0;
                        sum = sum.add(cur_v[i]);
                        cnt += 1.0;
                    }
                }
                let piv = if cnt > 0.0 {
                    sum.scale(1.0 / cnt)
                } else {
                    jpos(&format!("{side}-foot-2"))
                };
                spatial_sigma = 0.042 * k;
                move_sigma = 0.052 * k;
                diff_passes = 4;
                (piv, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0))
            }
            mass_name => {
                // One of the 7 soft mass maps: breast_l/r, chest_l/r, belly, buttock_l/r.
                let map = &data.mass_maps[mass_name];
                if mass_name.ends_with("_l") {
                    midline_guard = 1.0;
                } else if mass_name.ends_with("_r") {
                    midline_guard = -1.0;
                }
                let mut w_sum = 0.0;
                let mut cen = Vec3::ZERO;
                let mut z_back = if mass_name.starts_with("buttock") {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                };
                for i in 0..n {
                    let r = data.region_names[data.point_region[i] as usize].as_str();
                    allowed[i] = main_comp[i]
                        && (r == "torso" || (mass_name.starts_with("buttock") && matches!(r, "thigh_l" | "thigh_r")));
                    let mw = map[i];
                    if mw > 1e-4 && allowed[i] {
                        w_deform[i] = mw;
                        cen = cen.add(cur_v[i].scale(mw));
                        w_sum += mw;
                        if mass_name.starts_with("buttock") {
                            z_back = z_back.max(cur_v[i].z);
                        } else {
                            z_back = z_back.min(cur_v[i].z);
                        }
                    }
                }
                let cen = if w_sum > 1e-9 { cen.scale(1.0 / w_sum) } else { jpos("spine-2") };
                // Bias lateral pivot slightly medial on bilateral soft masses so width/size > 1
                // expands outward cleanly without colliding across x = 0!
                let piv_x = if midline_guard != 0.0 {
                    cen.x * 0.65
                } else {
                    cen.x
                };
                let piv = Vec3::new(piv_x, cen.y, z_back);
                diff_passes = 4;
                (piv, Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
            }
        };

        // Spatial Gaussian support: tight for scaling, wide enough for diffeomorphic `move`!
        let eff_sigma = if mv.length() > 1e-4 && move_sigma > 0.0 {
            spatial_sigma.max(move_sigma).max(2.0 * mv.length())
        } else {
            spatial_sigma
        };
        if eff_sigma > 0.0 {
            let inv_2s2 = 1.0 / (2.0 * eff_sigma * eff_sigma);
            let mut seeds: Vec<Vec3> = Vec::new();
            for i in 0..n {
                if w_deform[i] > 0.5 {
                    seeds.push(cur_v[i]);
                }
            }
            if !seeds.is_empty() {
                for i in 0..n {
                    if !allowed[i] {
                        continue;
                    }
                    let mut best_d2 = f64::INFINITY;
                    for &sp in &seeds {
                        let d2 = cur_v[i].sub(sp).length_sq();
                        if d2 < best_d2 {
                            best_d2 = d2;
                        }
                    }
                    let gw = (-best_d2 * inv_2s2).exp();
                    if gw > w_deform[i] {
                        w_deform[i] = gw;
                    }
                }
            }
        }

        diffuse_weights(&mut w_deform, &adj, &allowed, Some(&pin_core), diff_passes, diff_alpha);

        // Apply vertex deformation + rigid downstream carry + midline non-crossing guard.
        for i in 0..n {
            if !main_comp[i] {
                if scale_inner_mouth {
                    verts[i] = transform_in_frame(cur_v[i], pivot, ax_w, ax_l, ax_d, sw, sl, sd, eff_mv);
                    touched[i] = true;
                } else if carry_inner_mouth {
                    let shift = if carry_delta.length_sq() > 0.0 {
                        carry_delta
                    } else {
                        eff_mv
                    };
                    verts[i] = cur_v[i].add(shift);
                    touched[i] = true;
                }
                continue;
            }
            if hole_set.contains(&i) {
                if reg_name == "torso" {
                    let target = transform_in_frame(cur_v[i], pivot, ax_w, ax_l, ax_d, sw, sl, sd, eff_mv);
                    verts[i] = cur_v[i].add(target.sub(cur_v[i]).scale(w_deform[i]));
                    touched[i] = true;
                }
                continue;
            }
            let wc = w_carry[i];
            let wd = w_deform[i];
            if wc > 1e-6 {
                let mut np = cur_v[i].add(carry_delta.scale(wc));
                if midline_guard != 0.0 && cur_v[i].x * midline_guard > 0.002 * k {
                    let min_x = (cur_v[i].x.abs()).min(0.004 * k);
                    if np.x * midline_guard < min_x {
                        np.x = midline_guard * min_x;
                    }
                }
                verts[i] = np;
                touched[i] = true;
            } else if wd > 1e-6 {
                let target = transform_in_frame(cur_v[i], pivot, ax_w, ax_l, ax_d, sw, sl, sd, eff_mv);
                let mut np = cur_v[i].add(target.sub(cur_v[i]).scale(wd));
                if midline_guard != 0.0 && cur_v[i].x * midline_guard > 0.002 * k && mv.x.abs() < 1e-4 {
                    let min_x = (cur_v[i].x.abs()).min(0.004 * k);
                    if np.x * midline_guard < min_x {
                        np.x = midline_guard * min_x;
                    }
                }
                verts[i] = np;
                touched[i] = true;
            }
        }

        // Synchronize joints so rig bones and bone-heat skin weights track the pulled shape!
        for (ji, jname) in data.joint_names.iter().enumerate() {
            if is_downstream_joint(jname, reg_name) {
                joints[ji] = cur_j[ji].add(carry_delta);
            } else if Some(ji) == distal_joint_idx {
                joints[ji] = cur_j[ji].add(carry_delta);
            } else if joint_is_in_set(jname, reg_name) {
                joints[ji] = transform_in_frame(cur_j[ji], pivot, ax_w, ax_l, ax_d, sw, sl, sd, eff_mv);
            } else if reg_name == "torso" && !matches!(jname.as_str(), "ground") {
                if matches!(
                    jname.as_str(),
                    "neck" | "l-shoulder" | "r-shoulder" | "l-upper-leg" | "r-upper-leg"
                ) {
                    let target =
                        transform_in_frame(cur_j[ji], pivot, ax_w, ax_l, ax_d, sw, sl, sd, eff_mv);
                    let dj = target.sub(cur_j[ji]);
                    joints[ji] = target;
                    let chain_tag = match jname.as_str() {
                        "neck" => Some("neck"),
                        "l-shoulder" => Some("upperarm_l"),
                        "r-shoulder" => Some("upperarm_r"),
                        "l-upper-leg" => Some("thigh_l"),
                        "r-upper-leg" => Some("thigh_r"),
                        _ => None,
                    };
                    if let Some(tag) = chain_tag {
                        for i in 0..n {
                            if hole_set.contains(&i) {
                                continue;
                            }
                            let r = data.region_names[data.point_region[i] as usize].as_str();
                            if is_downstream_region(r, tag) || r == tag || (!main_comp[i] && tag == "neck") {
                                let w_rem = (1.0 - w_deform[i]).max(0.0);
                                verts[i] = verts[i].add(dj.scale(w_rem));
                                touched[i] = true;
                            }
                        }
                        for (kj, kname) in data.joint_names.iter().enumerate() {
                            if is_downstream_joint(kname, tag) {
                                joints[kj] = joints[kj].add(dj);
                            }
                        }
                    }
                }
            }
        }
    }

    // Displacement-field anti-fold polish: check EVERY triangle of EVERY outer-skin quad
    // (including faces adjacent to touched regions so neighbor smoothing can never turn an
    // untouched face!). Smooths ONLY the displacement field `u = verts - pre_verts`, which
    // mathematically contracts onto non-inverted triangles (`dot -> +1.0`) without ever shrinking
    // or flattening curved anatomy like ears, noses, lips, or fingertips!
    let tris = &graph.outer_tris;
    let pre_tri_norms: Vec<Vec3> = tris
        .iter()
        .map(|&[a, b, c]| {
            let e1 = pre_verts[b].sub(pre_verts[a]);
            let e2 = pre_verts[c].sub(pre_verts[a]);
            unit_vec(e1.cross(e2))
        })
        .collect();
    let mut disp: Vec<Vec3> = (0..n).map(|i| verts[i].sub(pre_verts[i])).collect();
    let mut bad_v = vec![false; n];
    let mut tri_acc = vec![Vec3::ZERO; n];
    let mut tri_cnt = vec![0usize; n];
    let mut snap_u = vec![Vec3::ZERO; n];
    // Track only triangles incident to vertices that actually moved (`disp != 0`) so clean regions
    // skip untouched parts of the mesh, and on pass >= 1 check only triangles near bad vertices!
    let mut moved_v = vec![false; n];
    for i in 0..n {
        if disp[i].length_sq() > 1e-14 {
            moved_v[i] = true;
            for &nb in &adj[i] {
                moved_v[nb] = true;
            }
        }
    }
    let mut active_tris: Vec<usize> = (0..tris.len())
        .filter(|&ti| {
            let [a, b, c] = tris[ti];
            moved_v[a] || moved_v[b] || moved_v[c]
        })
        .collect();
    let mut cand_v = vec![false; n];
    for pass in 0..128 {
        bad_v.fill(false);
        tri_acc.fill(Vec3::ZERO);
        tri_cnt.fill(0);
        let mut any_bad = false;
        let thresh = if pass < 10 { 0.16 } else { 0.08 };
        let scan_all = pass == 0 || pass == 16 || pass == 127;
        if scan_all {
            for (ti, &[a, b, c]) in tris.iter().enumerate() {
                if !(moved_v[a] || moved_v[b] || moved_v[c]) {
                    continue;
                }
                let e1 = verts[b].sub(verts[a]);
                let e2 = verts[c].sub(verts[a]);
                let nn = unit_vec(e1.cross(e2));
                if nn.dot(pre_tri_norms[ti]) <= thresh {
                    any_bad = true;
                    let u_bar = disp[a].add(disp[b]).add(disp[c]).scale(1.0 / 3.0);
                    for v in [a, b, c] {
                        if main_comp[v] && !hole_set.contains(&v) {
                            bad_v[v] = true;
                            tri_acc[v] = tri_acc[v].add(u_bar);
                            tri_cnt[v] += 1;
                            if pass < 16 {
                                for &nb in &adj[v] {
                                    if main_comp[nb] && !hole_set.contains(&nb) {
                                        bad_v[nb] = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if any_bad {
                cand_v.fill(false);
                for i in 0..n {
                    if bad_v[i] {
                        cand_v[i] = true;
                        for &nb in &adj[i] {
                            cand_v[nb] = true;
                            moved_v[nb] = true;
                        }
                    }
                }
                active_tris.clear();
                for (ti, &[a, b, c]) in tris.iter().enumerate() {
                    if cand_v[a] || cand_v[b] || cand_v[c] {
                        active_tris.push(ti);
                    }
                }
            }
        } else {
            for &ti in &active_tris {
                let [a, b, c] = tris[ti];
                let e1 = verts[b].sub(verts[a]);
                let e2 = verts[c].sub(verts[a]);
                let nn = unit_vec(e1.cross(e2));
                if nn.dot(pre_tri_norms[ti]) <= thresh {
                    any_bad = true;
                    let u_bar = disp[a].add(disp[b]).add(disp[c]).scale(1.0 / 3.0);
                    for v in [a, b, c] {
                        if main_comp[v] && !hole_set.contains(&v) {
                            bad_v[v] = true;
                            tri_acc[v] = tri_acc[v].add(u_bar);
                            tri_cnt[v] += 1;
                            if pass < 16 {
                                for &nb in &adj[v] {
                                    if main_comp[nb] && !hole_set.contains(&nb) {
                                        bad_v[nb] = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if !any_bad {
            if scan_all {
                break;
            }
            // Confirm no newly introduced neighbor inversion before breaking early.
            let mut extra_bad = false;
            for (ti, &[a, b, c]) in tris.iter().enumerate() {
                if !(moved_v[a] || moved_v[b] || moved_v[c]) {
                    continue;
                }
                let e1 = verts[b].sub(verts[a]);
                let e2 = verts[c].sub(verts[a]);
                let nn = unit_vec(e1.cross(e2));
                if nn.dot(pre_tri_norms[ti]) <= thresh {
                    extra_bad = true;
                    active_tris.push(ti);
                }
            }
            if !extra_bad {
                break;
            }
            continue;
        }
        snap_u.copy_from_slice(&disp);
        for i in 0..n {
            if !bad_v[i] || adj[i].is_empty() {
                continue;
            }
            moved_v[i] = true;
            let target_u = if tri_cnt[i] > 0 {
                let u_t = tri_acc[i].scale(1.0 / (tri_cnt[i] as f64));
                if pass < 16 {
                    let mut u_nb = Vec3::ZERO;
                    for &j in &adj[i] {
                        u_nb = u_nb.add(snap_u[j]);
                    }
                    u_nb = u_nb.scale(1.0 / (adj[i].len() as f64));
                    u_t.scale(0.70).add(u_nb.scale(0.30))
                } else {
                    u_t.scale(0.84)
                }
            } else {
                let mut u_nb = Vec3::ZERO;
                for &j in &adj[i] {
                    u_nb = u_nb.add(snap_u[j]);
                }
                u_nb.scale(1.0 / (adj[i].len() as f64))
            };
            disp[i] = snap_u[i].add(target_u.sub(snap_u[i]).scale(0.70));
            verts[i] = pre_verts[i].add(disp[i]);
        }
    }
}
