use super::*;

/// Consume one equal-colour rectangle at a time, in plane, row, column order.
fn rectangles(
    mut mask: BTreeMap<Point, u16>,
    mut emit: impl FnMut(i32, [i32; 2], [i32; 2], u16) -> Result<(), String>,
) -> Result<(), String> {
    while let Some((&[d, v, u], &id)) = mask.first_key_value() {
        let mut x = u + 1;
        while mask.get(&[d, v, x]) == Some(&id) {
            x += 1;
        }
        let mut y = v + 1;
        while (u..x).all(|i| mask.get(&[d, y, i]) == Some(&id)) {
            y += 1;
        }
        for j in v..y {
            for i in u..x {
                mask.remove(&[d, j, i]);
            }
        }
        emit(d, [u, v], [x, y], id)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compile(
    cells: Cells,
    cell_count: usize,
    pieces: &super::outline::Pieces,
    lines: &super::outline::Lines,
    skins: &super::sections::Skins,
    grounds: &super::ground::Grounds,
    unit: f32,
    colors: &[[f32; 3]],
    markers: Vec<Marker>,
    marker_sources: Vec<MarkerSource>,
) -> Result<(Level, usize), String> {
    let surviving = grounds.filter(&cells);
    let has_pieces = pieces.values().any(|m| !m.is_empty());
    let mut out = if !has_pieces && skins.is_empty() {
        faces(&cells, &surviving, unit, colors)?
    } else {
        super::outline::faces(&cells, pieces, lines, skins, &surviving, unit, colors)?
    };
    out.markers = markers;
    out.marker_sources = marker_sources;
    out.cells = cell_count;
    // Paint seams don't split collision. Cells an outline crosses get finer
    // boxes of their own.
    let (solids, full) = compile_solids(cells, pieces, &surviving, unit);
    out.solids = solids;
    Ok((out, full))
}

/// Build collision boxes only, skipping face/mesh compilation.
pub(super) fn compile_solids(
    cells: Cells,
    pieces: &super::outline::Pieces,
    surviving: &super::ground::Surviving<'_>,
    unit: f32,
) -> (Vec<Collider>, usize) {
    let mut layers: BTreeMap<i32, Vec<(i32, i32)>> = BTreeMap::new();
    for (y, layer) in cells {
        let lp = pieces.get(&y);
        let pts: Vec<(i32, i32)> = layer
            .into_keys()
            .filter(|xz| lp.is_none_or(|m| !m.contains_key(xz)))
            .map(|[x, z]| (z, x))
            .collect();
        if !pts.is_empty() {
            layers.insert(y, pts);
        }
    }
    let mut solids = boxes(layers, unit, unit);
    let full = solids.len();
    solids.extend(super::outline::solids(pieces, unit));
    solids.extend(surviving.solids(unit));
    (solids, full)
}

/// Each cell face open to the air, joined into rectangles of one paint.
fn faces(
    cells: &Cells,
    grounds: &super::ground::Surviving<'_>,
    unit: f32,
    colors: &[[f32; 3]],
) -> Result<Level, String> {
    let mut out = Level {
        terrain: None,
        markers: vec![],
        marker_sources: vec![],
        cells: 0,
        mesh: vec![],
        uv: vec![],
        solids: vec![],
        paint: vec![],
        normals: vec![],
    };
    let with_normals = !grounds.is_empty();
    let has = |[x, y, z]: Point| cells.get(&y).is_some_and(|l| l.contains_key(&[x, z]));
    let metres = |k: i32| k as f32 * unit;
    for n in 0..3 {
        for sign in [-1, 1] {
            let mut mask = BTreeMap::new();
            // The ordering of the two tangent axes determines the winding.
            let u = (n + if sign > 0 { 1 } else { 2 }) % 3;
            let v = 3 - n - u;
            let mut normal = [0.; 3];
            normal[n] = sign as f32;
            for (&y, layer) in cells {
                let ground_layer = if n == 1 && sign == 1 {
                    grounds.layer(y + 1)
                } else {
                    None
                };
                for (&[x, z], &color) in layer {
                    if ground_layer.is_some_and(|g| g.contains_key(&[x, z])) {
                        continue;
                    }
                    let p = [x, y, z];
                    let mut other = p;
                    other[n] += sign;
                    if !has(other) {
                        mask.insert([p[n] + i32::from(sign > 0), p[v], p[u]], color);
                    }
                }
            }
            rectangles(mask, |d, [x, y], [right, top], color| {
                if out.mesh.len() >= 3 * MAX_TRIANGLES {
                    return Err("level face budget exceeded".into());
                }
                let [r, g, b] = colors[color as usize];
                out.paint.extend([color; 2]);
                for (a, beta) in [
                    (x, y),
                    (right, y),
                    (right, top),
                    (x, y),
                    (right, top),
                    (x, top),
                ] {
                    let mut p = [0.; 3];
                    p[n] = metres(d);
                    p[u] = metres(a);
                    p[v] = metres(beta);
                    out.mesh.push([p[0], p[1], p[2], r, g, b]);
                    if with_normals {
                        out.normals.push(normal);
                    }
                    // Keep the same projection across adjacent quads.
                    let uv = match n {
                        0 => [-p[2] * sign as f32, -p[1]],
                        1 => [p[0], p[2] * sign as f32],
                        _ => [p[0] * sign as f32, -p[1]],
                    };
                    out.uv.push(uv);
                }
                Ok(())
            })?;
        }
    }
    if with_normals {
        grounds.emit_mesh(cells, &Default::default(), unit, colors, &mut out)?;
    }
    Ok(out)
}

/// Boxes covering occupied `(z, x)` positions per Y layer, with sides `across`
/// metres and layers `up` metres: greedy rectangles per layer, congruent ones
/// on consecutive layers stacked.
pub(super) fn boxes(layers: BTreeMap<i32, Vec<(i32, i32)>>, across: f32, up: f32) -> Vec<Collider> {
    let mut solids: Vec<Collider> = vec![];
    let mut last: FastMap<(i32, i32, i32, i32), (i32, usize)> = FastMap::default();
    for (y, mut pts) in layers {
        pts.sort_unstable();
        let mut set: FastSet<(i32, i32)> =
            FastSet::with_capacity_and_hasher(pts.len(), Default::default());
        set.extend(pts.iter().copied());
        for &(z, x) in &pts {
            if !set.contains(&(z, x)) {
                continue;
            }
            let mut x1 = x + 1;
            while set.contains(&(z, x1)) {
                x1 += 1;
            }
            let mut z1 = z + 1;
            while (x..x1).all(|i| set.contains(&(z1, i))) {
                z1 += 1;
            }
            for j in z..z1 {
                for i in x..x1 {
                    set.remove(&(j, i));
                }
            }
            let key = (x, z, x1, z1);
            let idx = match last.get(&key) {
                Some(&(end, index)) if end == y => {
                    solids[index].max[1] = (y + 1) as f32 * up;
                    index
                }
                _ => {
                    solids.push(Collider {
                        min: [x as f32 * across, y as f32 * up, z as f32 * across],
                        max: [x1 as f32 * across, (y + 1) as f32 * up, z1 as f32 * across],
                    });
                    solids.len() - 1
                }
            };
            last.insert(key, (y + 1, idx));
        }
    }
    solids
}
