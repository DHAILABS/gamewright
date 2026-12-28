//! Slice 24b: toon and flat tufts of fur and hair as soft clumps.
//!
//! Slice 24 drew every 14th fur card as a four-sided spike with a pointed tip and a smooth
//! root-to-tip ramp; on the fox they read as broken shards. A clump here is fewer and larger
//! (every 20th fur card, 2.8 times its width and 1.45 times its length), five-sided and rounder in section, swelling from the
//! root and closing in a rounded cap, so neighbours overlap like locks of fur. Its colour steps in
//! three flat bands (shadowed root, body, light tip), as a cel painter would paint a lock.
//! Feathers become their cards thickened into slabs (`feather_slab`): slice 24's leaf-shaped
//! feather tufts were narrower than their cards, so a tail resting on its perch by its cards
//! floated in toon and flat.

use crate::math::Vec3;
use crate::scene::{ChipRole, Triangle};

/// Fur cards per clump.
pub const FUR_CARDS_PER_CLUMP: usize = 20;
/// Hair cards per clump.
pub const HAIR_CARDS_PER_CLUMP: usize = 12;
/// Clump width over card width.
pub const FUR_WIDEN: f64 = 2.8;
pub const HAIR_WIDEN: f64 = 2.2;

/// Cards shorter than this share of the mean card length get no clump.
pub const SHORT_SKIP: f64 = 0.55;

/// Length of a card's centre line from its rows.
pub fn rows_length(rows: &[(Vec3, Vec3)]) -> f64 {
    rows.windows(2)
        .map(|w| w[1].0.add(w[1].1).scale(0.5).sub(w[0].0.add(w[0].1).scale(0.5)).length())
        .sum()
}

/// Mean card length of a card mesh's triangles (`per` a card).
pub fn mean_card_length(tris: &[Triangle], per: usize, rows_of: impl Fn(&[Triangle]) -> Option<Vec<(Vec3, Vec3)>>) -> f64 {
    let (mut sum, mut n) = (0.0, 0usize);
    for chunk in tris.chunks(per) {
        if chunk.len() == per {
            if let Some(r) = rows_of(chunk) {
                sum += rows_length(&r);
                n += 1;
            }
        }
    }
    if n > 0 { sum / n as f64 } else { 0.0 }
}

/// Fractions along the clump where its rings sit (the tip closes it at 1).
const RINGS: [f64; 5] = [0.0, 0.22, 0.48, 0.7, 0.87];
const SIDES: usize = 5;

fn smoothstep(e0: f64, e1: f64, x: f64) -> f64 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Width of the clump at fraction `f` of its length: swelling from the root, then a rounded cap.
fn profile(f: f64) -> f64 {
    if f <= 0.45 {
        0.6 + 0.4 * smoothstep(0.0, 0.45, f)
    } else {
        let u = (f - 0.45) / 0.55;
        (1.0 - u * u).max(0.0).sqrt()
    }
}

/// Point and half-width vector at fraction `f` of a polyline's length.
fn at_fraction(centre: &[Vec3], half_w: &[Vec3], f: f64) -> (Vec3, Vec3) {
    let lens: Vec<f64> = centre.windows(2).map(|w| w[1].sub(w[0]).length()).collect();
    let total: f64 = lens.iter().sum();
    if total <= 1e-12 {
        return (centre[0], half_w[0]);
    }
    let mut want = f.clamp(0.0, 1.0) * total;
    for (i, l) in lens.iter().enumerate() {
        if want <= *l || i + 1 == lens.len() {
            let t = if *l > 1e-12 { (want / l).clamp(0.0, 1.0) } else { 0.0 };
            let hw = half_w[i.min(half_w.len() - 1)];
            let hw2 = half_w[(i + 1).min(half_w.len() - 1)];
            return (centre[i].add(centre[i + 1].sub(centre[i]).scale(t)), hw.add(hw2.sub(hw).scale(t)));
        }
        want -= l;
    }
    (centre[centre.len() - 1], half_w[half_w.len() - 1])
}

/// The three bands' colours (linear RGB): shadowed root, body, light tip.
fn band_colour(f: f64, root_c: [f32; 3], tip_c: [f32; 3]) -> [f32; 3] {
    let (mix, k) = if f < 0.3 {
        (0.0, 0.84)
    } else if f < 0.68 {
        (0.35, 0.92)
    } else {
        (0.85, 1.06)
    };
    let mut c = [0.0f32; 3];
    for i in 0..3 {
        c[i] = ((root_c[i] + (tip_c[i] - root_c[i]) * mix) * k).clamp(0.0, 1.0);
    }
    c
}

/// A soft clump from one card's rows (left, right points per row), pushed onto `out`.
pub fn clump_from_rows(rows: &[(Vec3, Vec3)], widen: f64, root_c: [f32; 3], tip_c: [f32; 3], color_idx: usize, out: &mut Vec<Triangle>) {
    let segs = rows.len() - 1;
    if segs == 0 {
        return;
    }
    let mut centre: Vec<Vec3> = rows.iter().map(|(l, r)| l.add(*r).scale(0.5)).collect();
    let half_w: Vec<Vec3> = rows.iter().map(|(l, r)| r.sub(*l).scale(0.5 * widen)).collect();
    // A clump reads a little longer than its card.
    let last = centre[segs];
    centre[segs] = centre[segs - 1].add(last.sub(centre[segs - 1]).scale(1.45));
    let along = centre[segs].sub(centre[0]);
    let face_n = half_w[0].cross(along);
    let face_n = if face_n.length() > 1e-12 { face_n.normalize() } else { Vec3::new(0.0, 1.0, 0.0) };
    let up = |p: Vec3| Vec3::new(p.x, p.y.max(0.0008), p.z);
    let mut rings: Vec<Vec<Vec3>> = Vec::with_capacity(RINGS.len());
    for &f in &RINGS {
        let (c, hw) = at_fraction(&centre, &half_w, f);
        let w = hw.scale(profile(f));
        let th = face_n.scale(w.length() * 0.4);
        let ring = (0..SIDES)
            .map(|j| {
                let a = std::f64::consts::TAU * j as f64 / SIDES as f64;
                up(c.add(w.scale(a.cos())).add(th.scale(a.sin())))
            })
            .collect();
        rings.push(ring);
    }
    let (tip, _) = at_fraction(&centre, &half_w, 1.0);
    let tip = up(tip);
    // Ring order runs w -> th: counter-clockwise about `along` when (w x th) points along it.
    let ccw = half_w[0].cross(face_n).dot(along) > 0.0;
    let mut push = |a: Vec3, b: Vec3, c: Vec3, col: [f32; 3]| {
        let (b, c) = if ccw { (b, c) } else { (c, b) };
        let n = b.sub(a).cross(c.sub(a));
        if n.length() < 1e-16 {
            return;
        }
        let n = n.normalize();
        out.push(Triangle {
            v: [a, b, c],
            normal: n,
            v_normals: [n, n, n],
            color_idx,
            vertex_colors: Some([col, col, col]),
            uv: [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
            texture_idx: None,
            chip_role: ChipRole::None,
        });
    };
    for k in 0..rings.len() {
        let f_mid = if k + 1 < rings.len() { 0.5 * (RINGS[k] + RINGS[k + 1]) } else { 0.5 * (RINGS[k] + 1.0) };
        let col = band_colour(f_mid, root_c, tip_c);
        for j in 0..SIDES {
            let a0 = rings[k][j];
            let a1 = rings[k][(j + 1) % SIDES];
            if k + 1 < rings.len() {
                let b0 = rings[k + 1][j];
                let b1 = rings[k + 1][(j + 1) % SIDES];
                push(a0, a1, b1, col);
                push(a0, b1, b0, col);
            } else {
                push(a0, a1, tip, col);
            }
        }
    }
    // Root cap (a fan, facing back into the skin).
    let r0 = rings[0].clone();
    let col = band_colour(0.0, root_c, tip_c);
    for j in 1..SIDES - 1 {
        push(r0[0], r0[j + 1], r0[j], col);
    }
}

/// A toon/flat feather: its card thickened into a closed slab, rows at the card's own corners
/// (so it touches whatever the card touches), coloured root to tip.
pub fn feather_slab(rows: &[(Vec3, Vec3)], root_c: [f32; 3], tip_c: [f32; 3], color_idx: usize, out: &mut Vec<Triangle>) {
    let segs = rows.len() - 1;
    if segs == 0 {
        return;
    }
    let along = rows[segs].0.add(rows[segs].1).sub(rows[0].0.add(rows[0].1)).scale(0.5);
    let side = rows[0].1.sub(rows[0].0);
    let face_n = side.cross(along);
    let face_n = if face_n.length() > 1e-12 { face_n.normalize() } else { Vec3::new(0.0, 1.0, 0.0) };
    let up = |p: Vec3| Vec3::new(p.x, p.y.max(0.0008), p.z);
    // Each ring: right corner, top, left corner, bottom (thickness 12% of the half width).
    let rings: Vec<[Vec3; 4]> = rows
        .iter()
        .map(|(l, r)| {
            let c = l.add(*r).scale(0.5);
            let th = face_n.scale(r.sub(*l).length() * 0.5 * 0.12);
            [up(*r), up(c.add(th)), up(*l), up(c.sub(th))]
        })
        .collect();
    let ccw = side.scale(0.5).cross(face_n).dot(along) > 0.0;
    let col = |f: f64| -> [f32; 3] {
        let t = smoothstep(0.35, 1.0, f) as f32;
        let k = (0.8 + 0.2 * f.min(0.5) * 2.0) as f32;
        let mut c = [0.0f32; 3];
        for i in 0..3 {
            c[i] = ((root_c[i] + (tip_c[i] - root_c[i]) * t) * k).clamp(0.0, 1.0);
        }
        c
    };
    let mut push = |a: Vec3, b: Vec3, c: Vec3, fa: f64, fb: f64, fc: f64| {
        let (b, c, fb, fc) = if ccw { (b, c, fb, fc) } else { (c, b, fc, fb) };
        let n = b.sub(a).cross(c.sub(a));
        if n.length() < 1e-16 {
            return;
        }
        let n = n.normalize();
        out.push(Triangle {
            v: [a, b, c],
            normal: n,
            v_normals: [n, n, n],
            color_idx,
            vertex_colors: Some([col(fa), col(fb), col(fc)]),
            uv: [[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]],
            texture_idx: None,
            chip_role: ChipRole::None,
        });
    };
    for k in 0..segs {
        let (fa, fb) = (k as f64 / segs as f64, (k + 1) as f64 / segs as f64);
        for j in 0..4 {
            let a0 = rings[k][j];
            let a1 = rings[k][(j + 1) % 4];
            let b0 = rings[k + 1][j];
            let b1 = rings[k + 1][(j + 1) % 4];
            push(a0, a1, b1, fa, fa, fb);
            push(a0, b1, b0, fa, fb, fb);
        }
    }
    let r0 = rings[0];
    push(r0[0], r0[2], r0[1], 0.0, 0.0, 0.0);
    push(r0[0], r0[3], r0[2], 0.0, 0.0, 0.0);
    let rt = rings[segs];
    push(rt[0], rt[1], rt[2], 1.0, 1.0, 1.0);
    push(rt[0], rt[2], rt[3], 1.0, 1.0, 1.0);
}
