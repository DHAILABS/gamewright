//! Slice 24b: deformers on card parts (fur, hair, feathers).
//!
//! A lattice (`part.deform(lattice)`, `group.deform(lattice)`) moves each card as a whole by the
//! lattice's displacement of its root, so cards keep their strips, UVs, strand atlas and alpha
//! (rebuilding them as a mesh made plain grey quads). Deformers that reshape a surface (push,
//! pull, inflate, pinch, wrap_onto) cannot do that and refuse card parts with a message naming
//! the part and what works instead.

use crate::cards::{mesh_sheet, sheet_of};
use crate::math::Vec3;
use crate::scene::{Part, Primitive, Triangle};

/// True when `part` is a card part (its material draws strands).
pub fn is_card_part(part: &Part) -> bool {
    part.material.as_ref().is_some_and(|m| sheet_of(m).is_some()) && matches!(part.primitive, Primitive::Baked { .. })
}

fn label(part: &Part) -> String {
    part.name.clone().unwrap_or_else(|| part.kind.prefix().to_string())
}

/// `Err` naming the part when `op` cannot reshape cards.
pub fn refuse(part: &Part, op: &str) -> Result<(), String> {
    if !is_card_part(part) {
        return Ok(());
    }
    Err(format!(
        "{op}: part {:?} is made of cards (fur, hair or feathers), which {op} cannot reshape; {op} the part they grow from before growing them, comb them with mw.groom(along=path) or flow=, or move them with part.deform(lattice)",
        label(part)
    ))
}

/// Root midpoint (local) of each card of a card part's triangles, `per` triangles a card.
fn card_root(chunk: &[Triangle]) -> Vec3 {
    // The root row is the one with the smallest v of the card's cell.
    let mut vmin = f64::INFINITY;
    for t in chunk {
        for uv in &t.uv {
            vmin = vmin.min(uv[1]);
        }
    }
    let (mut sum, mut n) = (Vec3::new(0.0, 0.0, 0.0), 0.0);
    for t in chunk {
        for k in 0..3 {
            if (t.uv[k][1] - vmin).abs() < 1e-9 {
                sum = sum.add(t.v[k]);
                n += 1.0;
            }
        }
    }
    if n > 0.0 {
        sum.scale(1.0 / n)
    } else {
        chunk[0].v[0]
    }
}

/// Deform a card part by `f` (world positions): each card moves rigidly by its root's
/// displacement. `None` when `part` is not a card part.
pub fn deform_cards(part: &Part, f: &dyn Fn(Vec3) -> Vec3) -> Option<Result<Part, String>> {
    if !is_card_part(part) {
        return None;
    }
    let Primitive::Baked { triangles, .. } = &part.primitive else {
        return None;
    };
    let mat = part.material.as_ref()?;
    let segs = sheet_of(mat)?.segments.max(1) as usize;
    let per = 2 * segs;
    if triangles.is_empty() || triangles.len() % per != 0 {
        return Some(Err(format!(
            "deform: part {:?} is made of cards, but its triangles no longer form whole cards; deform the part they grow from, then grow them",
            label(part)
        )));
    }
    let t = part.transform;
    let inv = t.inverse();
    let mut moved: Vec<Triangle> = Vec::with_capacity(triangles.len());
    for chunk in triangles.chunks(per) {
        let root_l = card_root(chunk);
        let root_w = t.transform_point(root_l);
        let delta_w = f(root_w).sub(root_w);
        let delta_l = inv.rot.mul_vec(delta_w);
        for tri in chunk {
            let mut nt = tri.clone();
            for v in nt.v.iter_mut() {
                *v = v.add(delta_l);
            }
            moved.push(nt);
        }
    }
    let mut out = part.clone();
    if let Primitive::Baked { triangles, .. } = &mut out.primitive {
        *triangles = moved;
    }
    let old = out.game.source_id;
    out.game.source_id = crate::instancing::next_part_source_id();
    crate::cards_regions::copy_entry(old, out.game.source_id);
    Some(Ok(out))
}

/// Whether a built mesh still draws strands (for tests).
pub fn mesh_keeps_strands(pm: &crate::scene::PartMesh) -> bool {
    mesh_sheet(pm).is_some()
}
