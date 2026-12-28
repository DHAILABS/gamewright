//! The forefoot end cap occupies 19 quads on the shared cage. At high
//! detail, redistribute its 289 interior points over five closed toe tips.
//! Boundary points, point counts and numbering outside the cap stay intact.
use super::*;

const SIDES: [(&str, usize, f64); 2] = [("r", 0, -1.), ("l", 808, 1.)];
const EDGE: [usize; 8] = [1428, 1426, 1425, 1441, 1442, 1458, 1457, 1446];
const ANKLE: &[(usize, i16, i16, i16)] = &[
    // lateral, height, forward in a 260 mm foot
    (1143, 0, 91, 40),
    (1144, 30, 83, 23),
    (1152, 48, 68, -6),
    (1160, 29, 79, -28),
    (1168, 0, 84, -43),
    (1184, -24, 86, -27),
    (1421, -43, 82, 0),
    (1176, -24, 88, 24),
    (1429, 0, 37, -64),
    (1430, 33, 38, -56),
    (1431, -33, 37, -56),
    (1432, 0, 0, -60),
    (1433, 30, 5, -44),
    (1434, -29, 5, -43),
    (1435, 39, 34, -22),
    (1436, 34, 2, -20),
    (1437, 40, 38, 18),
    (1438, 34, 1, 19),
    (1443, -32, 38, 0),
    (1444, -25, 10, 4),
    (1455, -10, 0, -24),
    (1554, 15, 0, -25),
    (1427, -39, 49, 84),
    (1424, -16, 79, 83),
    (1423, 28, 66, 78),
    (1439, 46, 32, 78),
    (1440, 44, 1, 75),
    (1459, 24, 0, 76),
    (1456, -5, 10, 80),
    (1445, -28, 22, 82),
    // Eight vertices on the ball of the foot, from medial to lateral.
    (1428, -53, 27, 138),
    (1426, -17, 40, 137),
    (1425, 22, 36, 131),
    (1441, 54, 21, 117),
    (1442, 51, 0, 115),
    (1458, 21, 0, 130),
    (1457, -19, 0, 135),
    (1446, -54, 0, 136),
    (1462, -53, 23, 162),
    (1460, -18, 31, 162),
    (1461, 21, 27, 153),
    (1463, 50, 19, 141),
    (1464, 48, 1, 141),
    (1467, 20, 0, 153),
    (1466, -19, 0, 162),
    (1465, -53, 1, 162),
    (1451, -48, 19, 190),
    (1449, -15, 24, 191),
    (1448, 18, 20, 181),
    (1454, 43, 16, 163),
    (1453, 41, 5, 163),
    (1447, 18, 5, 181),
    (1450, -15, 4, 191),
    (1452, -46, 4, 190),
];

pub(super) fn sculpt(
    v: &mut [Vec3],
    j: &mut [Vec3],
    data: &PersonBodyData,
    lv: &LeverValues,
    male: bool,
) {
    let floor = v.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
    let size = stature_of(v) / 1.73;
    let width = size
        * (1.
            + (lv.weight - 0.5).clamp(-0.7, 1.5) * 0.16
            + if male { 0. } else { -0.045 });
    for (side, off, sign) in SIDES {
        let ankle = j[data.joint_index[&format!("{side}-ankle")]];
        let h = (ankle.y - floor) / 0.078;
        let fwd = Vec3::new(sign * 0.035, 0., 1.).normalize();
        let out = Vec3::new(sign * fwd.z, 0., -sign * fwd.x);
        let point = |x: f64, y: f64, z: f64| {
            Vec3::new(ankle.x, floor, ankle.z)
                .add(out.scale(x * 0.001 * width))
                .add(fwd.scale(z * 0.001 * size))
                .add(Vec3::new(0., y * 0.001 * h, 0.))
        };
        for &(i, x, y, z) in ANKLE {
            v[i - off] = point(x as f64, y as f64, z as f64);
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Patch {
    boundary: Vec<usize>,
    interior: Vec<usize>,
    faces: Vec<usize>,
}
pub(super) fn patches(steps: &[CcLevelStep], faces: &[Vec<usize>]) -> [Patch; 2] {
    SIDES.map(|(_, off, _)| {
        let mut boundary: Vec<_> = EDGE.iter().map(|i| i - off).collect();
        let mut inside: BTreeSet<_> = (1447..1455).chain(1460..1468).map(|i| i - off).collect();
        for step in steps {
            let mut next = Vec::new();
            for (k, &i) in boundary.iter().enumerate() {
                let pair = canon_edge(i, boundary[(k + 1) % boundary.len()]);
                let e = step.edges.iter().position(|&p| p == pair).unwrap();
                next.extend([i, step.nv_in + e]);
            }
            for (i, (a, b)) in step.edges.iter().enumerate() {
                if inside.contains(a) || inside.contains(b) {
                    inside.insert(step.nv_in + i);
                }
            }
            for (i, f) in step.faces_in.iter().enumerate() {
                if f.iter().any(|id| inside.contains(id)) {
                    inside.insert(step.nv_in + step.edges.len() + i);
                }
            }
            boundary = next;
        }
        let faces = faces
            .iter()
            .enumerate()
            .filter(|(_, f)| f.iter().any(|id| inside.contains(id)))
            .map(|(i, _)| i)
            .collect();
        Patch {
            boundary,
            interior: inside.into_iter().collect(),
            faces,
        }
    })
}

// Walk the rectangular section clockwise, starting on its dorsal medial corner.
fn ring(w: usize, h: usize) -> impl Iterator<Item = (usize, usize)> {
    (0..w)
        .map(|i| (i, 0))
        .chain((0..h).map(move |i| (w, i)))
        .chain((1..=w).rev().map(move |i| (i, h)))
        .chain((1..=h).rev().map(|i| (0, i)))
}
fn connect(faces: &mut Vec<Vec<usize>>, a: &[usize], b: &[usize]) {
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        let m = (i + 1) * b.len();
        let n = (j + 1) * a.len();
        let mut face = vec![a[i % a.len()]];
        if m <= n {
            i += 1;
            face.push(a[i % a.len()]);
        }
        if m >= n {
            face.push(b[(j + 1) % b.len()]);
        }
        face.push(b[j % b.len()]);
        if m >= n {
            j += 1;
        }
        faces.push(face);
    }
}
fn cap(faces: &mut Vec<Vec<usize>>, grid: &[Vec<usize>]) {
    for rows in grid.windows(2) {
        for x in 0..rows[0].len() - 1 {
            faces.push(vec![rows[0][x], rows[0][x + 1], rows[1][x + 1], rows[1][x]]);
        }
    }
}

/// Use the deformed cage as a local frame so stature, girth, and
/// asymmetric region edits carry through to the toe pads.
pub(super) fn surface(
    v: &mut [Vec3],
    cage: &[Vec3],
    patches: &[Patch; 2],
    levels: usize,
    mut sf: Option<&mut Vec<Vec<usize>>>,
) {
    if levels == 0 {
        return;
    }
    for (idx, (_, off, sign)) in SIDES.into_iter().enumerate() {
        let patch = &patches[idx];
        let mut ids = patch.interior.iter().copied();
        let mut faces = Vec::new();
        let p = |i: usize| cage[i - off];
        let base = p(1432);
        let forward = p(1449).add(p(1448)).scale(0.5).sub(base);
        let fwd = Vec3::new(forward.x, 0., forward.z).scale(1. / 246.);
        let across = Vec3::new(sign * fwd.z, 0., -sign * fwd.x)
            .normalize()
            .scale(p(1446).sub(p(1442)).length() / 107.);
        let up = Vec3::new(0., (p(1143).y - base.y) / 91., 0.);
        // A low ridge over the instep, tapering into the front of the
        // ankle. Work in the turned foot's frame, in reference mm.
        if up.y > 0. && fwd.length_sq() > 0. && across.length_sq() > 0. {
            for q in v.iter_mut() {
                let d = q.sub(base);
                let y = d.y / up.y;
                if y >= 134. {
                    continue;
                }
                let z = d.dot(fwd) / fwd.length_sq() - 60.;
                let x = d.dot(across) / across.length_sq();
                // Round off the corner where the heel pad turns into
                // the back of the foot, preserving the load-bearing sole.
                if z < -22. && y < 46. {
                    let pad = ease((-z - 22.) / 37.)
                        * ease((46. - y) / 41.)
                        * ease((44. - x.abs()) / 27.);
                    *q = q.add(fwd.scale(5. * pad)).add(up.scale(6. * pad));
                }
                if !(18.0..118.0).contains(&z) || x.abs() > 40. || y < 36. {
                    continue;
                }
                let fade = ease((134. - y) / 36.)
                    * ease((z - 18.) / 20.)
                    * ease((118. - z) / 17.)
                    * ease((40. - x.abs()) / 16.);
                let ridge = (-((x - 7.) / 13.).powi(2) - ((z - 54.) / 29.).powi(2)).exp()
                    * ease((y - 36.) / 34.);
                let arch = (-((z - 82.) / 19.).powi(2)).exp() * ease((y - 36.) / 27.);
                let hollow = (-((z - 47.) / 17.).powi(2)).exp() * ease((y - 76.) / 25.);
                *q = q
                    .add(fwd.scale(fade * (8. * ridge - 5. * hollow)))
                    .add(up.scale(fade * (6. * ridge + 4. * arch)));
            }
        }
        let at = |x: f64, y: f64, z: f64| {
            base.add(across.scale(x))
                .add(up.scale(y))
                .add(fwd.scale(z + 60.))
        };
        let mut put = |q: Vec3| {
            let id = ids.next().unwrap();
            v[id] = q;
            id
        };
        let edge = [-52., -21., -1., 17., 34., 50.];
        let tip = [191., 189., 183., 175., 163.];
        let height = [26., 22., 20., 18., 16.];
        if levels == 2 {
            // Five rectangular openings sharing four web seams. Each
            // section becomes more elliptical toward the distal pad.
            let mut sockets = vec![vec![0; 13]; 5];
            for ((x, y), &id) in ring(12, 4).zip(&patch.boundary) {
                sockets[y][x] = id;
            }
            for (d, x) in [4, 6, 8, 10].into_iter().enumerate() {
                for y in 1..4 {
                    sockets[y][x] = put(at(
                        edge[d + 1],
                        (4 - y) as f64 * 6.,
                        [152., 149., 144., 137.][d],
                    ));
                }
            }
            for d in 0..5 {
                let w = if d == 0 { 4 } else { 2 };
                let start = if d == 0 { 0 } else { 2 + d * 2 };
                let mut prev: Vec<_> = ring(w, 4).map(|(x, y)| sockets[y][start + x]).collect();
                let mut grid = vec![vec![0; w + 1]; 5];
                let x0 = (edge[d] + edge[d + 1]) * 0.5;
                let width = (edge[d + 1] - edge[d]) * 0.5 - if d < 2 { 1.6 } else { 0.85 };
                let h = height[d] * 0.5;
                for k in 0..4 {
                    let r = [1.04, 0.94, 0.97, 0.72][k];
                    let z0 = [153., 152., 148., 143., 137.][d];
                    let z = z0 + (tip[d] - z0) * [0.15, 0.44, 0.72, 0.93][k];
                    let next: Vec<_> = ring(w, 4)
                        .map(|(x, y)| {
                            let a = 2. * x as f64 / w as f64 - 1.;
                            let b = 1. - y as f64 * 0.5;
                            let xx = x0 + width * r * a * (1. - 0.46 * b * b).sqrt();
                            let yy = (h + 1. + h * r * b * (1. - 0.5 * a * a).sqrt()).max(0.);
                            let id = put(at(xx, yy, z));
                            grid[y][x] = id;
                            id
                        })
                        .collect();
                    connect(&mut faces, &prev, &next);
                    prev = next;
                }
                for y in 1..4 {
                    for x in 1..w {
                        let a = 2. * x as f64 / w as f64 - 1.;
                        let b = 1. - y as f64 * 0.5;
                        grid[y][x] = put(at(
                            x0 + 0.7 * width * a,
                            h + 1. + 0.7 * h * b,
                            tip[d] - 2. * (a * a + b * b),
                        ));
                    }
                }
                cap(&mut faces, &grid);
            }
        } else {
            // A single medium toe box. The cap has one high point above
            // the great toe, then curves back to the lateral edge. Share
            // this outline between the upper, middle and lower cap rows.
            let profile = |x: usize| {
                let lateral = x as f64 / 5. - 1.;
                let half_height = 11. - 2.5 * lateral - 2.5 * lateral * lateral;
                let front = [
                    177., 189., 192., 191., 189., 186., 182., 177., 171., 164., 154.,
                ][x];
                (lateral, half_height, front)
            };
            let mut prev = patch.boundary.clone();
            let mut grid = vec![vec![0; 11]; 3];
            for k in 0..3 {
                let w = if k == 0 { 4 } else { 10 };
                let next: Vec<_> = ring(w, 2)
                    .map(|(x, y)| {
                        let b = 1. - y as f64;
                        let (xx, yy, zz) = if k == 0 {
                            let a = x as f64 / 2. - 1.;
                            (
                                a * 51.,
                                15. + b * (15. - a * a * 6.),
                                148. - 7. * a - 6. * a * a,
                            )
                        } else {
                            let (a, h, front) = profile(x);
                            let end = k == 2;
                            let round = 1. - a.powi(4) * 0.45;
                            (
                                a * if end { 46. } else { 52. },
                                1. + h + b * h * round * if end { 0.62 } else { 1. },
                                if end {
                                    front - 3. * b * b
                                } else {
                                    0.52 * front + 0.48 * (148. - 7. * a - 6. * a * a)
                                },
                            )
                        };
                        let id = put(at(xx, yy, zz));
                        if k == 2 {
                            grid[y][x] = id;
                        }
                        id
                    })
                    .collect();
                connect(&mut faces, &prev, &next);
                prev = next;
            }
            for x in 1..10 {
                let (a, h, front) = profile(x);
                grid[1][x] = put(at(a * 46., 1. + h, front));
            }
            cap(&mut faces, &grid);
        }
        debug_assert_eq!(ids.next(), None);
        if let Some(dst) = sf.as_deref_mut() {
            for (i, mut f) in faces.into_iter().enumerate() {
                if off > 0 {
                    f.reverse();
                }
                if i < patch.faces.len() {
                    dst[patch.faces[i]] = f;
                } else {
                    dst.push(f);
                }
            }
        }
    }
}

fn ease(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Let the rear pad roll into the Achilles as the foot points down.
// Blend before subdivision so the weight follows the same rounded
// contour as the heel, fading to zero well before the ball.
pub(super) fn heel_weights(ws: &mut [Vec<(usize, f64)>], skel: &Skeleton) {
    for ((_, off, _), side) in SIDES.into_iter().zip(["Right", "Left"]) {
        if let (Some(foot), Some(shin)) = (
            skel.bone_index(&format!("{side}Foot")),
            skel.bone_index(&format!("{side}LowerLeg")),
        ) {
            for &(i, _, y, z) in ANKLE {
                let blend = 0.34 * ease((76. - z as f64) / 136.) * ease((112. - y as f64) / 93.);
                let row = &mut ws[i - off];
                if let Some((_, weight)) = row.iter_mut().find(|(b, _)| *b == foot) {
                    let delta = *weight * blend;
                    *weight -= delta;
                    add_scaled_weights(row, &[(shin, 1.)], delta);
                }
            }
        }
    }
}

// Give every toe section the same articulation. Reusing subdivision
// weights from the old cap would pull neighbouring tips in opposite ways.
pub(super) fn skin(ws: &mut [Vec<(usize, f64)>], topo: &CachedSubdivTopo, skel: &Skeleton) {
    for (side, patch) in ["Right", "Left"].into_iter().zip(&topo.feet) {
        if let (Some(foot), Some(toe)) = (
            skel.bone_index(&format!("{side}Foot")),
            skel.bone_index(&format!("{side}Toes")),
        ) {
            for &i in &patch.boundary {
                ws[i] = vec![(foot, 0.25), (toe, 0.75)];
            }
            for &i in &patch.interior {
                ws[i] = vec![(toe, 1.)];
            }
        }
    }
}
