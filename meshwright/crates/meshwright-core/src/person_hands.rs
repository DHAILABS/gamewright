//! A hand in wrist coordinates. Keep the shared cage, point numbers and subdivision
//! stencils intact. Each row starts at the radial corner of the nail and runs
//! across the dorsum, around the ulnar edge and back across the pad.
use super::*;
use crate::checks::ReportIssue;
use crate::scene::SceneMesh;

const SIDES: [(&str, &str, usize); 2] = [("r", "Right", 0), ("l", "Left", 808)];
const NAMES: [&str; 5] = ["Thumb", "Index", "Middle", "Ring", "Little"];
const RINGS: [[[usize; 6]; 7]; 5] = [
    [
        [1396, 1398, 1399, 1479, 1492, 1397],
        [1200, 1201, 1204, 1490, 1491, 1212],
        [1198, 1199, 1206, 1223, 1218, 1213],
        [1196, 1197, 1207, 1224, 1219, 1214],
        [1190, 1193, 1208, 1225, 1220, 1215],
        [1191, 1192, 1209, 1226, 1221, 1216],
        [1194, 1195, 1210, 1227, 1222, 1217],
    ],
    [
        [1240, 1241, 1263, 1262, 1255, 1248],
        [1238, 1239, 1264, 1261, 1254, 1247],
        [1236, 1237, 1265, 1260, 1253, 1246],
        [1234, 1235, 1266, 1259, 1252, 1245],
        [1232, 1233, 1267, 1258, 1251, 1244],
        [1228, 1231, 1268, 1257, 1250, 1243],
        [1229, 1230, 1269, 1256, 1249, 1242],
    ],
    [
        [1273, 1272, 1297, 1311, 1304, 1290],
        [1270, 1271, 1296, 1310, 1303, 1289],
        [1274, 1275, 1295, 1309, 1302, 1288],
        [1276, 1277, 1294, 1308, 1301, 1287],
        [1278, 1279, 1293, 1307, 1300, 1286],
        [1280, 1281, 1292, 1305, 1298, 1284],
        [1282, 1283, 1291, 1306, 1299, 1285],
    ],
    [
        [1324, 1325, 1353, 1360, 1367, 1346],
        [1322, 1323, 1352, 1359, 1366, 1345],
        [1320, 1321, 1351, 1358, 1365, 1344],
        [1318, 1319, 1350, 1357, 1364, 1343],
        [1316, 1317, 1349, 1356, 1363, 1342],
        [1312, 1315, 1347, 1354, 1361, 1341],
        [1313, 1314, 1348, 1355, 1362, 1340],
    ],
    [
        [1338, 1339, 1374, 1388, 1395, 1381],
        [1336, 1337, 1373, 1387, 1394, 1380],
        [1334, 1335, 1372, 1386, 1393, 1379],
        [1332, 1333, 1371, 1385, 1392, 1378],
        [1330, 1331, 1370, 1384, 1391, 1377],
        [1326, 1329, 1368, 1382, 1389, 1376],
        [1327, 1328, 1369, 1383, 1390, 1375],
    ],
];

// Radial, distal, palmar offsets in millimetres. The wrist has two rows,
// the palm a convex back, a shallow hollow between two pads and an arched
// knuckle line. The web vertices are shared by neighbouring fingers.
const PALM: &[(usize, i16, i16, i16)] = &[
    (1114, 14, 0, -18),
    (1116, 0, 0, -19),
    (1117, -22, 0, -15),
    (1124, -32, 0, 0),
    (1494, -22, 0, 15),
    (1121, 0, 0, 18),
    (1119, 21, 0, 14),
    (1115, 32, 0, 0),
    (1185, -34, 24, -8),
    (1186, -19, 24, -17),
    (1187, 0, 24, -18),
    (1188, 23, 25, -15),
    (1189, 36, 24, -4),
    (1486, -34, 23, 9),
    (1495, -13, 23, 20),
    (1493, 12, 22, 22),
    (1480, 41, 58, -9),
    (1482, 20, 57, -16),
    (1483, 0, 56, -18),
    (1484, -20, 54, -14),
    (1485, -36, 51, -8),
    (1488, -42, 48, 5),
    (1513, -28, 43, 22),
    (1512, -36, 58, 19),
    (1516, -16, 53, 17),
    (1517, 0, 59, 16),
    (1515, 5, 39, 20),
    (1514, 18, 57, 19),
    // Distal palmar arch. The fingertips nest in the hollow between
    // the raised thenar and hypothenar edges when the hand closes.
    (1506, 18, 73, 17),
    (1507, -1, 74, 11),
    (1509, -19, 70, 19),
    (1511, -37, 77, 23),
    (1496, 43, 79, -9),
    (1497, 45, 79, 3),
    (1498, 20, 81, -16),
    (1499, -1, 80, -17),
    (1500, -22, 75, -13),
    (1501, -39, 69, -6),
    (1502, -44, 69, 7),
    (1503, 39, 86, 20),
    (1504, 20, 89, 15),
    (1505, -1, 88, 10),
    (1508, -22, 83, 17),
    (1478, 41, 97, -8),
    (1477, 44, 97, 2),
    (1489, 39, 97, 19),
    (1472, 20, 99, -11),
    (1473, 20, 102, 1),
    (1474, 20, 99, 15),
    (1470, -1, 99, -12),
    (1471, -1, 102, 0),
    (1475, -1, 99, 9),
    (1468, -22, 94, -9),
    (1469, -22, 97, 2),
    (1476, -22, 94, 13),
    (1481, -40, 87, -4),
    (1487, -43, 87, 6),
    (1510, -38, 87, 20),
    // Thenar pad and commissure. The thumb nail faces away from the index.
    (1396, 48, 36, 16),
    (1398, 45, 41, 5),
    (1399, 48, 53, 6),
    (1479, 44, 62, 5),
    (1492, 26, 40, 25),
    (1397, 35, 30, 23),
    (1202, 55, 44, 25),
    (1203, 54, 50, 16),
    (1205, 49, 59, 13),
    (1211, 43, 42, 30),
    (1200, 60, 55, 33),
    (1201, 60, 60, 23),
    (1204, 53, 66, 19),
    (1490, 37, 68, 19),
    (1491, 32, 55, 26),
    (1212, 49, 52, 38),
];

fn center(sv: &[Vec3], row: &[usize; 6], off: usize) -> Vec3 {
    row.iter()
        .fold(Vec3::ZERO, |p, &i| p.add(sv[i - off]))
        .scale(1.0 / 6.0)
}

pub(super) fn landmarks(sv: &[Vec3], joints: &mut [Vec3], data: &PersonBodyData) {
    for (side, _, off) in SIDES {
        for (f, rows) in RINGS.iter().enumerate() {
            for (k, row) in rows.iter().step_by(2).enumerate() {
                joints[data.joint_index[&format!("{side}-finger-{}-{}", f + 1, k + 1)]] =
                    center(sv, row, off);
            }
        }
    }
}

pub(super) fn sculpt(
    v: &mut [Vec3],
    j: &mut [Vec3],
    data: &PersonBodyData,
    lv: &LeverValues,
    male: bool,
    mitten: bool,
) {
    for (side, _, off) in SIDES {
        let get = |name: &str| j[data.joint_index[&format!("{side}-{name}")]];
        let w = get("hand");
        let fore = w.sub(get("elbow"));
        let length = fore.length() * if male { 0.735 } else { 0.786 };
        let breadth = 1.
            + (lv.weight - 0.5).clamp(-0.8, 1.3) * 0.14
            + if male { 0. } else { -0.035 };
        let sign = if off == 0 { 1. } else { -1. };
        // Both normalizations contribute to the rounding of the hand frame.
        let axis = fore.normalize().normalize();
        let radial = Vec3::new(sign * 0.16, 0.20, 1.);
        let normal = radial.cross(axis).normalize().scale(sign);
        let across = axis.cross(normal).scale(sign);
        // Slight ulnar deviation, with the palm turned in toward the thigh.
        let dir = axis.sub(across.scale(0.115)).normalize();
        let u = dir.cross(normal).scale(sign);
        // Roll the thumb toward the front to expose the finger fan in the
        // walk.
        let roll = 0.42_f64;
        let (u, normal) = (
            u.scale(roll.cos()).add(normal.scale(roll.sin())),
            normal.scale(roll.cos()).sub(u.scale(roll.sin())),
        );
        let point = |p: Vec3| {
            w.add(
                u.scale(p.x * breadth)
                    .add(dir.scale(p.y))
                    .add(normal.scale(p.z * breadth))
                    .scale(length / 190.),
            )
        };
        for &(i, x, y, z) in PALM {
            // Seat the rigid paddle on a shallower arch. Shape it here,
            // before region dials can stretch the fingers independently.
            let z = match (mitten, i) {
                (true, 1507 | 1505 | 1510) => 15,
                (true, 1511) => 18,
                (true, 1503) => 14,
                (true, 1489 | 1474) => 12,
                (true, 1475) => 11,
                _ => z,
            };
            v[i - off] = point(Vec3::new(x as f64, y as f64, z as f64));
        }
        // A small fan in the palm plane. Each PIP bends more than its DIP.
        for (f, rows) in RINGS.iter().enumerate() {
            let (x, y, z, len, r, fan, bend) = [
                (49., 70., 32., 54., 12.5, 0., 0.),
                (31., 109., 2., 74., 10.4, 0.069, 0.075),
                (9.5, 111., 0., 81., 10.6, 0.012, 0.105),
                (-11.5, 106., 2., 76., 9.8, -0.034, 0.139),
                (-31.5, 98., 6., 60., 8.7, -0.095, 0.18),
            ][f];
            let mut p = Vec3::new(x, y, z);
            for (k, row) in rows.iter().enumerate() {
                if f == 0 && k < 2 {
                    continue;
                }
                let (ax, az) = if f == 0 {
                    p = [
                        Vec3::new(50., 70., 33.),
                        Vec3::new(54., 81., 37.),
                        Vec3::new(56., 94., 41.),
                        Vec3::new(56., 108., 44.),
                        Vec3::new(55., 119., 45.),
                    ][k - 2];
                    let d = Vec3::new(
                        0.34 - 0.098 * (k - 2) as f64,
                        1.,
                        0.38 - 0.06 * (k - 2) as f64,
                    )
                    .normalize();
                    let az = Vec3::new(-1., 0., -0.25)
                        .sub(d.scale(d.dot(Vec3::new(-1., 0., -0.25))))
                        .normalize();
                    (d.cross(az), az)
                } else {
                    let a: f64 = bend * [1., 1., 1.72, 2.6, 3., 3.5, 3.5][k];
                    let d = Vec3::new(fan, a.cos(), a.sin()).normalize();
                    if k > 0 {
                        let a: f64 = bend * [0., 1., 1., 2.6, 2.6, 3.5, 3.5][k];
                        p = p.add(
                            Vec3::new(fan, a.cos(), a.sin())
                                .normalize()
                                .scale(len * [0., 0.23, 0.21, 0.15, 0.13, 0.17, 0.11][k]),
                        );
                    }
                    let az = Vec3::new(0., -a.sin(), a.cos());
                    (d.cross(az), az)
                };
                // A broad, flatter pad under a rounded extensor surface.
                // Leave room across the webs, add depth over the hinges
                // and neck in between the two interphalangeal joints.
                // Carry the taper along the shaft, before the rounded
                // cap. Set width independently of flexor pad thickness.
                let depth = r * [1., 0.93, 1.01, 0.79, 0.90, 0.73, 0.48][k];
                let width = if f == 0 || mitten {
                    depth
                } else {
                    r * [1.018, 0.845, 1.035, 0.70, 0.81, 0.80, 0.445][k]
                };
                let back = [1.05, 0.90, 1.09, 0.93, 1.05, 0.94, 0.9][k];
                for (i, &id) in row.iter().enumerate() {
                    // The thumb meets its web obliquely. Keep the base
                    // round and clear of the thenar pad during opposition.
                    let (dx, dz) = if f == 0 && k == 2 {
                        (
                            [0.68, -0.68, -0.98, -0.68, 0.68, 0.98][i],
                            [-0.86, -0.86, 0., 0.91, 0.91, 0.][i],
                        )
                    } else if f != 0 && k > 0 && !mitten {
                        let pad = if k < 3 { 0.85 } else { 0.79 };
                        let dorsal = [1., 0.86, 1.17, 0.88, 1.06, 0.86, 0.83][k];
                        (
                            [0.57, -0.57, -1., -0.86, 0.86, 1.][i],
                            [-dorsal, -dorsal, 0., pad, pad, 0.][i],
                        )
                    } else {
                        (
                            [0.61, -0.61, -1., -0.79, 0.79, 1.][i],
                            [-back, -back, 0., 0.84, 0.84, 0.][i],
                        )
                    };
                    v[id - off] = point(p.add(ax.scale(dx * width)).add(az.scale(dz * depth)));
                }
            }
        }
    }
    landmarks(v, j, data);
}

// Linear ring coordinates (no smoothing across the webs) for creases,
// nail beds and hand-only triangle checks, cached per topology.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Sample {
    pub side: u8,
    pub digit: u8,
    row: f64,
    across: f64,
    depth: f64,
}
pub(super) fn samples(n: usize, steps: &[CcLevelStep]) -> Vec<Sample> {
    let mut out = vec![Sample::default(); n];
    for (s, (_, _, off)) in SIDES.into_iter().enumerate() {
        for &(i, ..) in PALM {
            out[i - off].side = s as u8 + 1;
        }
        for (f, rows) in RINGS.iter().enumerate() {
            for (k, row) in rows.iter().enumerate() {
                if f == 0 && k == 0 {
                    continue;
                }
                for (i, id) in row.iter().enumerate() {
                    out[id - off] = Sample {
                        side: s as u8 + 1,
                        digit: f as u8 + 1,
                        row: k as f64,
                        across: [0.68, -0.68, -1., -0.68, 0.68, 1.][i],
                        depth: [-1., -1., 0., 1., 1., 0.][i],
                    };
                }
            }
        }
    }
    for step in steps {
        let interp = |ids: &[usize]| {
            let mut a = out[ids[0]];
            if a.side == 0 || ids.iter().any(|&i| out[i].side != a.side) {
                return Sample::default();
            }
            if a.digit == 0 || ids.iter().any(|&i| out[i].digit != a.digit) {
                return Sample {
                    side: a.side,
                    ..Default::default()
                };
            }
            for &i in &ids[1..] {
                a.row += out[i].row;
                a.across += out[i].across;
                a.depth += out[i].depth;
            }
            a.row /= ids.len() as f64;
            a.across /= ids.len() as f64;
            a.depth /= ids.len() as f64;
            a
        };
        let more: Vec<_> = step
            .edges
            .iter()
            .map(|&(a, b)| interp(&[a, b]))
            .chain(step.faces_in.iter().map(|f| interp(f)))
            .collect();
        out.extend(more);
    }
    out
}

impl Sample {
    fn nail(self) -> f64 {
        if self.depth > -0.74 {
            return 0.;
        }
        let x = self.across / 0.76;
        let y = (self.row - 5.15) / 0.76;
        (2. - 1.6 * (x.powi(4) + y.powi(4))).clamp(0., 1.)
    }
}

// The cage is shared with the higher levels. Keep its address space for
// point edits, but only emit twelve perimeter samples per row at level 0.
const RIM: [usize; 12] = [
    1478, 1472, 1470, 1468, 1481, 1487, 1510, 1476, 1475, 1474, 1489, 1477,
];
const CAP: [usize; 3] = [1473, 1471, 1469];

fn paddle(k: usize) -> [usize; 12] {
    let [_, i, m, r, l] = RINGS.map(|rows| rows[k]);
    [
        i[0], i[1], m[1], r[1], l[1], l[2], l[3], r[3], m[3], i[3], i[4], i[5],
    ]
}

pub(super) fn mitten_faces(faces: &mut Vec<Vec<usize>>, tags: &mut [Sample]) {
    faces.retain(|f| f.iter().all(|&i| tags[i].digit < 2));
    for (_, _, off) in SIDES {
        let mut quad = |ids: [usize; 4]| {
            let mut face = ids.map(|i| i - off);
            if off != 0 {
                face.reverse();
            }
            faces.push(face.to_vec());
        };
        let mut prev = RIM;
        for k in 0..7 {
            let next = paddle(k);
            for i in 0..12 {
                let j = (i + 1) % 12;
                quad([prev[i], prev[j], next[j], next[i]]);
                tags[next[i] - off].digit = 3;
            }
            prev = next;
        }
        let mid = [prev[5], CAP[2], CAP[1], CAP[0], prev[11]];
        for id in CAP {
            tags[id - off].digit = 3;
        }
        for i in 0..4 {
            quad([prev[i], prev[i + 1], mid[3 - i], mid[4 - i]]);
            quad([mid[i + 1], mid[i], prev[6 + i], prev[7 + i]]);
        }
    }
}

fn mitten(v: &mut [Vec3]) {
    for (_, _, off) in SIDES {
        let roots = RINGS.map(|rows| center(v, &rows[0], off));
        let u = roots[1].sub(roots[4]).normalize();
        let half = roots[1].sub(roots[4]).length() * 0.66;
        // The middle phalanx chain is the single hinge line. Round the
        // ulnar corner and give the tip one continuous arc across the hand.
        for k in 0..7 {
            let row = RINGS[2][k];
            let p = center(v, &row, off).sub(u.scale(0.235 * half));
            let z = v[row[3] - off]
                .add(v[row[4] - off])
                .sub(v[row[0] - off].add(v[row[1] - off]))
                .normalize();
            let d = z.cross(u).scale(if off == 0 { 1. } else { -1. });
            let width = half * [1., 1., 0.99, 0.98, 0.95, 0.9, 0.83][k];
            let depth = half * [0.275, 0.253, 0.25, 0.225, 0.222, 0.181, 0.116][k];
            let point = |x: f64, h: f64| {
                let arc = (0.115 * x - 0.20 * x * x) * half * k as f64 / 6.;
                p.add(u.scale(width * x))
                    .add(d.scale(arc))
                    .add(z.scale(h * depth * (1. - 0.24 * x * x)))
            };
            for (i, id) in paddle(k).into_iter().enumerate() {
                let x = [
                    0.90, 0.49, 0., -0.49, -0.90, -1., -0.90, -0.49, 0., 0.49, 0.90, 1.,
                ][i];
                v[id - off] = point(
                    x,
                    match i {
                        0..=4 => -1.,
                        6..=10 => 1.,
                        _ => 0.,
                    },
                );
            }
            if k == 6 {
                for (id, x) in CAP.into_iter().zip([0.49, 0., -0.49]) {
                    v[id - off] = point(x, 0.).add(d.scale(0.075 * half));
                }
            }
        }
    }
}

pub(super) fn paddle_joints(v: &[Vec3], j: &mut [Vec3], data: &PersonBodyData) {
    for (side, _, off) in SIDES {
        for k in 0..4 {
            let row = paddle(k * 2);
            let mid = |i: usize| v[row[i] - off].add(v[row[10 - i] - off]).scale(0.5);
            for f in 0..4 {
                j[data.joint_index[&format!("{side}-finger-{}-{}", f + 2, k + 1)]] =
                    mid(f).add(mid(f + 1)).scale(0.5);
            }
        }
    }
}

pub(super) fn detail(v: &mut [Vec3], topo: &CachedSubdivTopo, auto_age: bool) {
    if topo.steps.is_empty() {
        mitten(v);
        return;
    }
    if !auto_age {
        return;
    }
    let mut normals = [[Vec3::ZERO; 5]; 2];
    for (s, (_, _, off)) in SIDES.into_iter().enumerate() {
        for (f, rows) in RINGS.iter().enumerate() {
            normals[s][f] = v[rows[4][0] - off]
                .sub(v[rows[4][4] - off])
                .normalize()
                .scale(v[rows[4][2] - off].sub(v[rows[4][5] - off]).length());
        }
    }
    // Raise the metacarpal heads behind the roots. Use the same local
    // directions on either side of the wrist even on asymmetric bodies.
    for (s, (_, _, off)) in SIDES.into_iter().enumerate() {
        for (f, rows) in RINGS.iter().enumerate().skip(1) {
            let n = normals[s][f];
            let root = center(v, &rows[0], off);
            let c = root
                .add(root.sub(center(v, &rows[1], off)).scale(0.77))
                .add(n.scale(0.65));
            let radius = n.length() * 0.91;
            for (p, a) in v.iter_mut().zip(&topo.hands) {
                if a.side != s as u8 + 1 {
                    continue;
                }
                let rel = p.sub(c);
                let t = (1. - rel.length_sq() / (radius * radius)).max(0.);
                *p = p.add(n.scale(0.245 * t * t));
            }
        }
    }
    if topo.steps.len() < 2 {
        return;
    }
    for (p, a) in v.iter_mut().zip(&topo.hands) {
        if a.digit == 0 {
            continue;
        }
        let n = normals[a.side as usize - 1][a.digit as usize - 1];
        let crease = (1. - 4. * (a.row - 2.).abs().min((a.row - 4.).abs())).max(0.);
        let fold = if a.depth > 0.4 {
            0.065
        } else if a.depth < -0.4 {
            0.035
        } else {
            0.
        };
        *p = p.add(n.scale(0.062 * a.nail() + crease * fold));
    }
}

pub(super) fn paint(poly: &mut PolyMesh, topo: &CachedSubdivTopo, skin: &Color) {
    if topo.steps.is_empty() {
        return;
    }
    let base = skin.to_linear_rgb();
    for f in &mut poly.faces {
        let value = |&i: &usize| topo.hands.get(i).map_or(0., |s| s.nail() as f32);
        if f.verts.iter().any(|i| value(i) > 0.) {
            f.vertex_colors = Some(
                f.verts
                    .iter()
                    .map(|i| {
                        let a = value(i);
                        [
                            base[0] + (1. - base[0]) * 0.53 * a,
                            base[1] + (1. - base[1]) * 0.33 * a,
                            base[2] + (1. - base[2]) * 0.30 * a,
                        ]
                    })
                    .collect(),
            );
        }
    }
}

pub(super) fn skin(ws: &mut [Vec<(usize, f64)>], bones: &HashMap<&str, usize>, low: bool) {
    for (_, side, off) in SIDES {
        let Some(&hand) = bones.get(format!("{side}Hand").as_str()) else {
            continue;
        };
        for &(i, _, y, _) in PALM {
            if y > 0 {
                ws[i - off] = vec![(hand, 1.)];
            }
        }
        for (f, rows) in RINGS.iter().enumerate() {
            let names = if f == 0 {
                ["Metacarpal", "Proximal", "Distal"]
            } else {
                ["Proximal", "Intermediate", "Distal"]
            };
            let digit = if low && f > 0 { "Middle" } else { NAMES[f] };
            let [a, b, c] = names.map(|suffix| {
                bones
                    .get(format!("{side}{digit}{suffix}").as_str())
                    .copied()
                    .unwrap_or(hand)
            });
            if low && f == 2 {
                for i in CAP {
                    ws[i - off] = vec![(c, 1.)];
                }
            }
            if f == 0 {
                for i in [1202, 1203, 1205, 1211, 1396, 1397, 1398, 1399, 1492] {
                    ws[i - off] = vec![(hand, 0.52), (a, 0.48)];
                }
            }
            for (k, row) in rows.iter().enumerate() {
                if f == 0 && k == 0 {
                    continue;
                }
                for &i in row {
                    ws[i - off] = match k {
                        0 => vec![(hand, 0.48), (a, 0.52)],
                        1 => vec![(a, 1.)],
                        2 => vec![(a, 0.5), (b, 0.5)],
                        3 => vec![(b, 1.)],
                        4 => vec![(b, 0.5), (c, 0.5)],
                        _ => vec![(c, 1.)],
                    };
                }
            }
        }
    }
}

pub(super) fn counts(data: &PersonBodyData) -> BTreeMap<String, usize> {
    let mut tags = samples(data.n_verts, &[]);
    let count = |faces: &[Vec<usize>], tags: &[Sample]| {
        faces
            .iter()
            .filter(|f| f.iter().all(|&i| tags[i].side != 0))
            .map(|f| f.len() - 2)
            .sum::<usize>()
    };
    let n = count(&data.faces, &tags);
    let mut low = data.faces.clone();
    mitten_faces(&mut low, &mut tags);
    [
        ("low".into(), count(&low, &tags)),
        ("medium".into(), 4 * n),
        ("high".into(), 16 * n),
    ]
    .into()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandCheck {
    pub clip: String,
    pub frames: usize,
    pub clear: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grip_diameter_mm: Option<f64>,
}

/// Minimum radius over the entire triangle, including an axis through its interior.
fn clearance(points: [Vec3; 3], origin: Vec3, axis: Vec3) -> f64 {
    let p = points.map(|v| {
        let r = v.sub(origin);
        r.sub(axis.scale(r.dot(axis)))
    });
    let mut radius = f64::INFINITY;
    let mut pos = true;
    let mut neg = true;
    for i in 0..3 {
        let a = p[i];
        let b = p[(i + 1) % 3];
        let d = b.sub(a);
        let t = (-a.dot(d) / d.length_sq().max(1e-24)).clamp(0., 1.);
        radius = radius.min(a.add(d.scale(t)).length());
        let det = a.cross(b).dot(axis);
        pos &= det > 0.;
        neg &= det < 0.;
    }
    if pos || neg {
        0.
    } else {
        radius
    }
}

/// Measure the posed hand against a cylinder (axis through a wrist-relative
/// offset) or a plane (furthest point from the wrist along the normal).
pub fn hand_distance(
    body: &Part,
    sk: &Skeleton,
    pose: &crate::anim::Pose,
    side: &str,
    offset: Option<Vec3>,
    axis: Vec3,
) -> Option<f64> {
    let s = SIDES.iter().position(|item| item.1 == side)? as u8 + 1;
    let wrist = sk.bones[sk.bone_index(&format!("{side}Hand"))?].head;
    let axis = axis.normalize();
    let mut r = f64::INFINITY;
    visit_hands(body, sk, pose, Some(s), |_, _, _, tri| {
        if let Some(delta) = offset {
            r = r.min(clearance(tri, wrist.add(delta), axis));
        } else {
            for p in tri {
                r = r.min(wrist.sub(p).dot(axis));
            }
        }
    })?;
    r.is_finite()
        .then_some(if offset.is_some() { r } else { -r })
}

// Run the exporter's intersection test on a candidate pose, before
// making a clip. A single-hand fit can skip the opposite hand.
pub fn hands_intersect(
    body: &Part,
    sk: &Skeleton,
    pose: &crate::anim::Pose,
    side: Option<&str>,
) -> Option<bool> {
    let filter = match side {
        Some(name) => Some(SIDES.iter().position(|s| s.1 == name)? as u8 + 1),
        None => None,
    };
    let mut faces = Vec::new();
    visit_hands(body, sk, pose, filter, |s, digit, ids, pos| {
        faces.push(Face::new(s, digit, ids, pos));
    })?;
    Some(collision(&mut faces).is_some())
}

fn visit_hands(
    body: &Part,
    sk: &Skeleton,
    pose: &crate::anim::Pose,
    side: Option<u8>,
    mut visit: impl FnMut(usize, u8, [u32; 3], [Vec3; 3]),
) -> Option<()> {
    use crate::anim::{compute_skeleton_world_poses_moved, skin_point_xyz};
    let Primitive::Cage(ref cage) = body.primitive else {
        return None;
    };
    let sd = cage.cage_skin.as_ref()?;
    let meta = cage.person_meta.as_ref()?;
    let sex = if meta.sex == "male" {
        PersonSex::Male
    } else {
        PersonSex::Female
    };
    let topo = cached_subdiv_topo(
        sex,
        meta.anatomy,
        PersonDetail::parse(&meta.detail).ok()?.levels(),
    );
    let rots: Vec<_> = (0..sk.bones.len())
        .map(|i| pose.rotation_for_bone(sk, i))
        .collect();
    let (_, _, mats) = compute_skeleton_world_poses_moved(sk, &rots, &pose.moves_for(sk));
    for (ti, ids) in cage.tri_verts.iter().enumerate() {
        let Some(tag) = topo.hands.get(ids[0]) else {
            continue;
        };
        let s = tag.side;
        if s == 0
            || side.is_some_and(|only| only != s)
            || !ids
                .iter()
                .all(|&i| topo.hands.get(i).is_some_and(|tag| tag.side == s))
        {
            continue;
        }
        let tri = std::array::from_fn(|k| {
            skin_point_xyz(
                cage.triangles[ti].v[k],
                &sd.tri_joints[ti][k],
                &sd.tri_weights[ti][k],
                &mats,
            )
        });
        let digit = ids.iter().map(|&i| topo.hands[i].digit).max()?;
        visit(s as usize - 1, digit, (*ids).map(|i| i as u32), tri);
    }
    Some(())
}

struct Face {
    side: usize,
    ids: [u32; 3],
    digit: u8,
    pos: [Vec3; 3],
    lo: Vec3,
    hi: Vec3,
}
impl Face {
    fn new(side: usize, digit: u8, ids: [u32; 3], pos: [Vec3; 3]) -> Self {
        let [a, b, c] = pos;
        let lo = Vec3::new(
            a.x.min(b.x).min(c.x),
            a.y.min(b.y).min(c.y),
            a.z.min(b.z).min(c.z),
        );
        let hi = Vec3::new(
            a.x.max(b.x).max(c.x),
            a.y.max(b.y).max(c.y),
            a.z.max(b.z).max(c.z),
        );
        Self {
            side,
            digit,
            ids,
            pos,
            lo,
            hi,
        }
    }
}

fn collision(faces: &mut [Face]) -> Option<String> {
    faces.sort_unstable_by(|a, b| a.lo.x.total_cmp(&b.lo.x));
    for (i, a) in faces.iter().enumerate() {
        for b in &faces[i + 1..] {
            if b.lo.x > a.hi.x {
                break;
            }
            if (a.side == b.side && a.digit == b.digit)
                || a.hi.y < b.lo.y
                || b.hi.y < a.lo.y
                || a.hi.z < b.lo.z
                || b.hi.z < a.lo.z
                || a.ids.iter().any(|id| b.ids.contains(id))
            {
                continue;
            }
            if crate::settle::triangles_strictly_intersect(a.pos, b.pos).is_some() {
                let name = |d: u8| {
                    if d == 0 {
                        "palm"
                    } else {
                        NAMES[d as usize - 1]
                    }
                };
                return Some(format!(
                    "{} {} / {} {}",
                    SIDES[a.side].1,
                    name(a.digit),
                    SIDES[b.side].1,
                    name(b.digit)
                ));
            }
        }
    }
    None
}

pub(crate) fn check(scene: &SceneMesh, meta: &mut PersonReport, warnings: &mut Vec<ReportIssue>) {
    use crate::anim::{compute_skeleton_world_poses_moved, skin_point_xyz};
    let sex = if meta.sex == "male" {
        PersonSex::Male
    } else {
        PersonSex::Female
    };
    let topo = cached_subdiv_topo(
        sex,
        meta.anatomy,
        PersonDetail::parse(&meta.detail).unwrap().levels(),
    );
    let Some(pm) = scene
        .meshes
        .iter()
        .find(|m| !m.tri_point_ids.is_empty() && m.skin_data.is_some())
    else {
        return;
    };
    let sd = pm.skin_data.as_ref().unwrap();
    let sk = &scene.skeletons[sd.skeleton_index];
    let mut tris = [Vec::new(), Vec::new()];
    for (ti, ids) in pm.tri_point_ids.iter().enumerate() {
        let tags = ids.map(|i| topo.hands.get(i as usize).copied().unwrap_or_default());
        let side = tags[0].side;
        if side == 0 || tags.iter().any(|t| t.side != side) {
            continue;
        }
        tris[side as usize - 1].push((ti, tags.iter().map(|a| a.digit).max().unwrap()));
    }
    let test = |mats: Option<&[crate::rig::SkinMatrix]>,
                clip: Option<&crate::anim::Clip>,
                radius: &mut f64| {
        let mut faces = Vec::with_capacity(tris[0].len() + tris[1].len());
        for (s, ts) in tris.iter().enumerate() {
            let first = faces.len();
            for &(ti, digit) in ts {
                let mut pos = pm.triangles[ti].v;
                if let Some(ms) = mats {
                    for (k, p) in pos.iter_mut().enumerate() {
                        *p = skin_point_xyz(*p, &sd.tri_joints[ti][k], &sd.tri_weights[ti][k], ms);
                    }
                }
                faces.push(Face::new(s, digit, pm.tri_point_ids[ti], pos));
            }
            if let Some(&(offset, axis)) = clip
                .and_then(|c| c.hand_layer.as_ref())
                .and_then(|a| a.get(SIDES[s].1))
            {
                if let Some(i) = sk.bone_index(&format!("{}Hand", SIDES[s].1)) {
                    let origin = sk.bones[i].head.add(offset);
                    for f in &faces[first..] {
                        *radius = radius.min(clearance(f.pos, origin, axis));
                    }
                }
            }
        }
        collision(&mut faces)
    };
    let rest = test(None, None, &mut 0.);
    for clip in std::iter::once(None).chain(scene.clips.iter().map(Some)) {
        let name = clip.map_or("rest", |c| &c.name);
        let mut radius = f64::INFINITY;
        let mut hit = rest.clone();
        let mut frame = 0;
        let mut time = 0.;
        if let Some(c) = clip {
            for (k, (t, p)) in c.keys.iter().enumerate() {
                // Holds repeat the same pose at the end. A rigid wrist
                // motion alone preserves the contacts within a hand.
                if k > 0 && *p == c.keys[k - 1].1 {
                    continue;
                }
                let animated = p
                    .rotations
                    .iter()
                    .filter_map(|(n, q)| (*q != crate::anim::Quat::IDENTITY).then_some(n))
                    .chain(p.moves.keys())
                    .any(|n| NAMES.iter().any(|d| n.contains(d)));
                hit = if animated || c.hand_layer.as_ref().is_some_and(|a| !a.is_empty()) {
                    let rots: Vec<_> = (0..sk.bones.len())
                        .map(|i| p.rotation_for_bone(sk, i))
                        .collect();
                    let (_, _, mats) =
                        compute_skeleton_world_poses_moved(sk, &rots, &p.moves_for(sk));
                    test(Some(&mats), Some(c), &mut radius)
                } else {
                    rest.clone()
                };
                if hit.is_some() {
                    frame = k;
                    time = *t;
                    break;
                }
            }
        }
        if let Some(ref pair) = hit {
            let mut issue = ReportIssue::new(
                "finger_intersection",
                format!("{name} frame {frame}: {pair} intersect"),
            );
            issue.clip = Some(name.into());
            issue.time_s = Some(time);
            warnings.push(issue);
        }
        meta.hand_checks.push(HandCheck {
            clip: name.into(),
            frames: clip.map_or(1, |c| c.keys.len()),
            clear: hit.is_none(),
            collision: hit,
            grip_diameter_mm: radius.is_finite().then_some(radius * 2000.),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grip_measures_faces_and_edges_as_well_as_vertices() {
        let axis = Vec3::new(0., 0., 1.);
        let points = [
            Vec3::new(-1., 1., 0.),
            Vec3::new(1., 1., 0.),
            Vec3::new(0., 3., 2.),
        ];
        assert_eq!(clearance(points, Vec3::ZERO, axis), 1.);
        assert_eq!(clearance(points, Vec3::new(0., 2., 0.), axis), 0.);
    }

    #[test]
    fn hand_cage_faces_follow_the_shared_point_map() {
        let counts = counts(body_data());
        for level in [PersonDetail::Low, PersonDetail::Medium, PersonDetail::High] {
            let t = cached_subdiv_topo(PersonSex::Female, true, level.levels());
            for side in [1, 2] {
                let tris: usize = t
                    .final_faces
                    .iter()
                    .filter(|f| f.iter().all(|&i| t.hands[i].side == side))
                    .map(|f| f.len() - 2)
                    .sum();
                assert_eq!(tris * 2, counts[level.as_str()]);
                let nails = t
                    .hands
                    .iter()
                    .filter(|a| a.side == side && a.nail() > 0.5)
                    .count();
                assert!(nails >= 5);
            }
        }
    }
}
