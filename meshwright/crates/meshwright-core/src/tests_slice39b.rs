//! Slice 39b: unions of parts that touch or share coplanar faces close.

use crate::boolean::{boolean, soup_open_edges, BoolOp, BoolResult};
use crate::math::Vec3;
use crate::tests_slice29c::box_soup;

fn soup(r: &BoolResult) -> Vec<[Vec3; 3]> {
    r.tris
        .iter()
        .map(|t| [r.verts[t.v[0] as usize], r.verts[t.v[1] as usize], r.verts[t.v[2] as usize]])
        .collect()
}

fn volume(s: &[[Vec3; 3]]) -> f64 {
    s.iter().map(|t| t[0].dot(t[1].cross(t[2])) / 6.0).sum()
}

/// A box from its bottom centre and full size, as `mw.box(...).place("bottom", at=...)`.
fn bx(at: (f64, f64, f64), size: (f64, f64, f64)) -> Vec<[Vec3; 3]> {
    box_soup(Vec3::new(at.0, at.1 + size.1 * 0.5, at.2), Vec3::new(size.0 * 0.5, size.1 * 0.5, size.2 * 0.5))
}

fn closed_op(a: &[[Vec3; 3]], b: &[[Vec3; 3]], op: BoolOp) -> Vec<[Vec3; 3]> {
    let r = boolean(a, b, op).expect("boolean");
    let s = soup(&r);
    assert_eq!(soup_open_edges(&s), 0, "{op:?} not closed");
    s
}

fn closed_union(a: &[[Vec3; 3]], b: &[[Vec3; 3]]) -> Vec<[Vec3; 3]> {
    closed_op(a, b, BoolOp::Union)
}

/// Connected pieces of a soup, its vertices welded by position.
fn shells_of(s: &[[Vec3; 3]]) -> usize {
    use std::collections::HashMap;
    let key = |p: Vec3| ((p.x * 1e9).round() as i64, (p.y * 1e9).round() as i64, (p.z * 1e9).round() as i64);
    let mut id: HashMap<(i64, i64, i64), usize> = HashMap::new();
    let mut tris = Vec::new();
    for t in s {
        let mut v = [0usize; 3];
        for k in 0..3 {
            let n = id.len();
            v[k] = *id.entry(key(t[k])).or_insert(n);
        }
        tris.push(v);
    }
    let mut parent: Vec<usize> = (0..id.len()).collect();
    fn find(p: &mut [usize], mut x: usize) -> usize {
        while p[x] != x {
            p[x] = p[p[x]];
            x = p[x];
        }
        x
    }
    for t in &tris {
        for k in 1..3 {
            let (a, b) = (find(&mut parent, t[0]), find(&mut parent, t[k]));
            parent[a.max(b)] = a.min(b);
        }
    }
    let mut roots: Vec<usize> = (0..id.len()).map(|i| find(&mut parent, i)).collect();
    roots.sort_unstable();
    roots.dedup();
    roots.len()
}

fn mm3(s: &[[Vec3; 3]]) -> f64 {
    volume(s) / (MM * MM * MM)
}

fn near(v: f64, want: f64) -> bool {
    (v - want).abs() < 1e-3 * want.abs().max(1.0)
}

const MM: f64 = 0.001;

#[test]
fn enclosure_base_chained_unions_close() {
    let floor = bx((0.0, 0.0, 0.0), (80.0 * MM, 3.0 * MM, 50.0 * MM));
    let front = bx((0.0, 3.0 * MM, 23.75 * MM), (80.0 * MM, 17.0 * MM, 2.5 * MM));
    let back = bx((0.0, 3.0 * MM, -23.75 * MM), (80.0 * MM, 17.0 * MM, 2.5 * MM));
    let u1 = closed_union(&floor, &front);
    let u2 = closed_union(&u1, &back);
    let expect = 80.0 * 3.0 * 50.0 + 2.0 * 80.0 * 17.0 * 2.5;
    assert!(near(mm3(&u2), expect), "volume {}", mm3(&u2));
    assert_eq!(shells_of(&u2), 1);
    // Both walls at once, as before.
    let mut walls = front.clone();
    walls.extend(back.iter().cloned());
    let u = closed_union(&floor, &walls);
    assert!(near(mm3(&u), expect));
}

#[test]
fn flush_on_one_side_and_on_two_sides() {
    let floor = bx((0.0, 0.0, 0.0), (40.0 * MM, 4.0 * MM, 30.0 * MM));
    // Level with the floor's front only.
    let one = bx((0.0, 4.0 * MM, 13.0 * MM), (20.0 * MM, 10.0 * MM, 4.0 * MM));
    let u = closed_union(&floor, &one);
    assert!(near(mm3(&u), 40.0 * 4.0 * 30.0 + 20.0 * 10.0 * 4.0));
    assert_eq!(shells_of(&u), 1);
    // Level with the front and the right end.
    let two = bx((15.0 * MM, 4.0 * MM, 13.0 * MM), (10.0 * MM, 10.0 * MM, 4.0 * MM));
    let u = closed_union(&floor, &two);
    assert!(near(mm3(&u), 40.0 * 4.0 * 30.0 + 10.0 * 10.0 * 4.0));
    assert_eq!(shells_of(&u), 1);
}

#[test]
fn cubes_stacked_exactly_join() {
    let a = bx((0.0, 0.0, 0.0), (10.0 * MM, 10.0 * MM, 10.0 * MM));
    // The same cube on top: all four sides level.
    let b = bx((0.0, 10.0 * MM, 0.0), (10.0 * MM, 10.0 * MM, 10.0 * MM));
    let u = closed_union(&a, &b);
    assert!(near(mm3(&u), 2000.0), "{}", mm3(&u));
    assert_eq!(shells_of(&u), 1);
    // A smaller cube in the middle of the top: shares no edge, still one solid.
    let c = bx((0.0, 10.0 * MM, 0.0), (4.0 * MM, 4.0 * MM, 4.0 * MM));
    let u = closed_union(&a, &c);
    assert!(near(mm3(&u), 1000.0 + 64.0), "{}", mm3(&u));
    assert_eq!(shells_of(&u), 1, "touching cubes join into one solid");
    // And chained: the union of the stack takes a third cube.
    let d = bx((0.0, 20.0 * MM, 0.0), (10.0 * MM, 10.0 * MM, 10.0 * MM));
    let u = closed_union(&closed_union(&a, &b), &d);
    assert!(near(mm3(&u), 3000.0));
}

#[test]
fn cut_with_a_cutter_level_with_a_face() {
    let block = bx((0.0, 0.0, 0.0), (20.0 * MM, 10.0 * MM, 20.0 * MM));
    // A pocket whose top is level with the block's top: open at the top, no skin left.
    let pocket = bx((0.0, 4.0 * MM, 0.0), (8.0 * MM, 6.0 * MM, 8.0 * MM));
    let c = closed_op(&block, &pocket, BoolOp::Cut);
    assert!(near(mm3(&c), 4000.0 - 8.0 * 6.0 * 8.0), "{}", mm3(&c));
    assert_eq!(shells_of(&c), 1);
    // A notch level with the top and the front.
    let notch = bx((0.0, 6.0 * MM, 7.0 * MM), (6.0 * MM, 4.0 * MM, 6.0 * MM));
    let c = closed_op(&block, &notch, BoolOp::Cut);
    assert!(near(mm3(&c), 4000.0 - 6.0 * 4.0 * 6.0), "{}", mm3(&c));
    // Then a union onto the cut result (the result of an earlier boolean).
    let cap = bx((0.0, 10.0 * MM, 0.0), (20.0 * MM, 2.0 * MM, 20.0 * MM));
    let u = closed_union(&c, &cap);
    assert!(near(mm3(&u), 4000.0 - 144.0 + 800.0), "{}", mm3(&u));
}
