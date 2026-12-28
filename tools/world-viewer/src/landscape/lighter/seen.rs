//! What a model shows from outside, looked at by a small camera of its own on the
//! processor: from far away, from all sides, without surfaces or light.
use super::Vec3;

/// Triangles with a section each.
pub(super) struct Solid<'a> {
    pub places: &'a [Vec3],
    pub indices: &'a [u32],
    pub sections: &'a [u32],
}
/// The ball the pictures are taken around.
#[derive(Clone, Copy)]
pub(super) struct Ball {
    centre: Vec3,
    radius: f32,
}
impl Ball {
    pub fn around(solid: &Solid) -> Self {
        let used = || solid.indices.iter().map(|&i| solid.places[i as usize]);
        let (lo, hi) = used().fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)));
        let centre = (lo + hi) * 0.5;
        Self { centre, radius: used().map(|p| p.distance(centre)).fold(0., f32::max) }
    }
    /// Pixels across the ball in a picture where the model's longest side has `long`.
    pub fn side(self, long: f32, size: f32) -> usize {
        (long * 2. * self.radius / size.max(f32::MIN_POSITIVE)).clamp(24., 160.) as usize
    }
}

const NOTHING: u32 = u32::MAX;
/// The nearest triangle in every pixel.
struct Picture {
    side: usize,
    faces: Vec<u32>,
    depth: Vec<f32>,
    corners: Vec<Vec3>,
}
impl Picture {
    fn new(side: usize) -> Self {
        Self { side, faces: vec![], depth: vec![], corners: vec![] }
    }
    fn take(&mut self, solid: &Solid, ball: Ball, towards: Vec3) {
        let n = self.side;
        self.faces.clear();
        self.faces.resize(n * n, NOTHING);
        self.depth.clear();
        self.depth.resize(n * n, f32::NEG_INFINITY);
        let right = towards.any_orthonormal_vector();
        let up = towards.cross(right);
        let middle = n as f32 * 0.5;
        let scale = middle / ball.radius;
        self.corners.clear();
        self.corners.extend(solid.places.iter().map(|&p| {
            let p = (p - ball.centre) * scale;
            Vec3::new(p.dot(right) + middle, p.dot(up) + middle, p.dot(towards))
        }));
        let last = n as f32 - 1.;
        for (k, t) in solid.indices.chunks_exact(3).enumerate() {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| self.corners[i as usize]);
            let (ab, ac) = (b - a, c - a);
            let twice = ab.x * ac.y - ac.x * ab.y;
            // Pixels are asked at their middle.
            let lo = (a.min(b).min(c) - 0.5).ceil().max(Vec3::ZERO);
            let hi = (a.max(b).max(c) - 0.5).floor().min(Vec3::splat(last));
            if twice.abs() < 1e-4 || !(lo.x <= hi.x && lo.y <= hi.y) {
                continue;
            }
            let (right, up) = (ac.y / twice, -ab.y / twice);
            for y in lo.y as usize..=hi.y as usize {
                let py = y as f32 + 0.5 - a.y;
                let (u0, v0) = (-ac.x * py / twice, ab.x * py / twice);
                // A thin bar across the picture fills little of the box around it:
                // go only where the three borders let this line be inside.
                let (mut from, mut to) = (lo.x, hi.x);
                for (at_a, slope) in [(u0, right), (v0, up), (1. - u0 - v0, -right - up)] {
                    let border = a.x - 0.5 - at_a / slope;
                    if slope > 0. {
                        from = from.max(border.floor());
                    } else if slope < 0. {
                        to = to.min(border.ceil());
                    }
                }
                if from > to {
                    continue;
                }
                for x in from as usize..=to as usize {
                    let px = x as f32 + 0.5 - a.x;
                    let (u, v) = (u0 + px * right, v0 + px * up);
                    if u < 0. || v < 0. || u + v > 1. {
                        continue;
                    }
                    let (at, z) = (y * n + x, a.z + u * ab.z + v * ac.z);
                    if z > self.depth[at] {
                        self.depth[at] = z;
                        self.faces[at] = k as u32;
                    }
                }
            }
        }
    }
}
/// Directions spread evenly over the ball.
fn around(count: usize) -> impl Iterator<Item = Vec3> {
    (0..count).map(move |i| {
        let y = 1. - (2 * i + 1) as f32 / count as f32;
        let (sin, cos) = (i as f32 * 2.399_963).sin_cos();
        let ring = (1. - y * y).sqrt();
        Vec3::new(ring * cos, y, ring * sin).normalize()
    })
}

/// Which triangles can be seen from outside at all. One that is too small for the
/// camera to have met it counts as seen.
pub(super) fn from_outside(solid: &Solid, ball: Ball) -> Vec<bool> {
    const VIEWS: usize = 40;
    const SIDE: usize = 160;
    let scale = SIDE as f32 * 0.5 / ball.radius.max(f32::MIN_POSITIVE);
    let mut seen: Vec<bool> = solid.indices.chunks_exact(3).map(|t| {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| solid.places[i as usize]);
        // It shows a quarter of its two sides on average.
        let pixels = (b - a).cross(c - a).length() * 0.25 * scale * scale;
        pixels * (VIEWS as f32) < 8.
    }).collect();
    let mut left = seen.iter().filter(|s| !**s).count();
    if ball.radius > 0. {
        let mut picture = Picture::new(SIDE);
        for towards in around(VIEWS) {
            if left == 0 {
                break;
            }
            picture.take(solid, ball, towards);
            for &k in picture.faces.iter().filter(|&&k| k != NOTHING) {
                left -= usize::from(!std::mem::replace(&mut seen[k as usize], true));
            }
        }
    }
    seen
}

/// Pictures of a model from all sides, to hold its coarser versions against.
pub(super) struct Original {
    ball: Ball,
    side: usize,
    /// The section in every pixel, one picture after another.
    sections: Vec<u32>,
    covered: usize,
}
impl Original {
    const VIEWS: usize = 12;
    pub fn new(solid: &Solid, ball: Ball, side: usize) -> Self {
        let mut sections = Vec::with_capacity(Self::VIEWS * side * side);
        if ball.radius > 0. {
            let mut picture = Picture::new(side);
            for towards in around(Self::VIEWS) {
                picture.take(solid, ball, towards);
                sections.extend(picture.faces.iter().map(|&f| if f == NOTHING { NOTHING } else { solid.sections[f as usize] }));
            }
        }
        let covered = sections.iter().filter(|s| **s != NOTHING).count();
        Self { ball, side, sections, covered }
    }
    /// The share of what the model covers in the pictures that `far` leaves empty or
    /// covers with another section. Stops looking once it is above `most`.
    pub fn lost(&self, far: &Solid, most: f32) -> f32 {
        if self.covered == 0 {
            return 1.;
        }
        let side = self.side;
        let share = |gone: usize| gone as f32 / self.covered as f32;
        let mut picture = Picture::new(side);
        let mut gone = 0_usize;
        for (near, towards) in self.sections.chunks_exact(side * side).zip(around(Self::VIEWS)) {
            picture.take(far, self.ball, towards);
            for (at, &section) in near.iter().enumerate().filter(|(_, s)| **s != NOTHING) {
                let same = |at: usize| picture.faces[at] != NOTHING && far.sections[picture.faces[at] as usize] == section;
                // The border between two sections may move by a pixel.
                let (x, y) = (at % side, at / side);
                let beside = || (y.saturating_sub(1)..=(y + 1).min(side - 1))
                    .any(|y| (x.saturating_sub(1)..=(x + 1).min(side - 1)).any(|x| same(y * side + x)));
                gone += usize::from(picture.faces[at] == NOTHING || !(same(at) || beside()));
            }
            if share(gone) > most {
                break;
            }
        }
        share(gone)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cube(half: f32, places: &mut Vec<Vec3>, indices: &mut Vec<u32>) {
        let first = places.len() as u32;
        places.extend((0..8).map(|i| Vec3::new((i & 1) as f32, (i >> 1 & 1) as f32, (i >> 2) as f32) * 2. * half - half));
        for q in [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]] {
            indices.extend([q[0], q[1], q[2], q[0], q[2], q[3]].map(|i| first + i));
        }
    }

    #[test]
    fn a_thin_bar_is_drawn_whole() {
        // Slanted, a pixel and a half wide, both ways round.
        let (along, across) = (Vec3::new(30., 47., 0.), Vec3::new(47., -30., 0.).normalize() * 0.75);
        let places = [-along - across, -along + across, along + across, along - across];
        let ball = Ball { centre: Vec3::ZERO, radius: 80. };
        let towards = Vec3::Z;
        let axes = (towards.any_orthonormal_vector(), towards.cross(towards.any_orthonormal_vector()));
        for indices in [[0, 1, 2, 0, 2, 3], [0, 2, 1, 0, 3, 2]] {
            let mut picture = Picture::new(160);
            picture.take(&Solid { places: &places, indices: &indices, sections: &[0, 0] }, ball, towards);
            for y in 0..160 {
                for x in 0..160 {
                    let p = axes.0 * (x as f32 + 0.5 - 80.) + axes.1 * (y as f32 + 0.5 - 80.);
                    let (l, w) = (p.dot(along.normalize()).abs() - along.length(), p.dot(across.normalize()).abs() - 0.75);
                    if l.abs() < 0.01 || w.abs() < 0.01 {
                        continue;
                    }
                    assert_eq!(picture.faces[y * 160 + x] != NOTHING, l < 0. && w < 0., "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn what_is_inside_is_not_seen_and_not_missed() {
        let (mut places, mut indices) = (vec![], vec![]);
        cube(1., &mut places, &mut indices);
        cube(0.6, &mut places, &mut indices);
        let sections = vec![0; 24];
        let both = Solid { places: &places, indices: &indices, sections: &sections };
        let ball = Ball::around(&both);
        let seen = from_outside(&both, ball);
        assert!(seen[..12].iter().all(|s| *s) && seen[12..].iter().all(|s| !*s), "{seen:?}");
        let side = ball.side(100., 2.);
        assert_eq!(side, 160);
        let outer = Solid { places: &places, indices: &indices[..36], sections: &sections[..12] };
        let original = Original::new(&both, ball, side);
        assert_eq!(original.lost(&outer, 1.), 0.);
        let inner = Solid { places: &places, indices: &indices[36..], sections: &sections[12..] };
        let share = original.lost(&inner, 1.);
        assert!((share - 0.64).abs() < 0.03, "{share}");
        assert!((0.12..=share).contains(&original.lost(&inner, 0.12)), "it may stop early, but not under the limit");
        // One side in another material is missed when it takes the colour of the rest.
        let painted: Vec<u32> = (0..12).map(|k| u32::from(k < 2)).collect();
        let near = Solid { places: &places, indices: &indices[..36], sections: &painted };
        let share = Original::new(&near, ball, side).lost(&outer, 1.);
        assert!((0.1..0.25).contains(&share), "{share}");
    }
}
