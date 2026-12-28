//! Slice 23c: a path that crosses a stream.
//!
//! A path carve used to fill a stream's bed where it crossed it (with dirt), so a bridge needed
//! two paths that stopped at the banks. Now the stream wins: where a stream runs, a path never
//! raises the ground and is not painted, so a bridge can span the gap. `mw.carve(..., kind="ford")`
//! is a path that crosses through the bed: the bed keeps the stream's height and is painted as
//! path where the ford runs.

use crate::terrain::{smoothstep, CarveKind, CarveSpec, Heightfield, Line2};

/// How much each vertex lies in a stream's bed or its banks (0..1), from every stream carve.
pub fn stream_cover(hf: &Heightfield, carves: &[CarveSpec]) -> Result<Vec<f64>, String> {
    let mut out = vec![0.0; hf.h.len()];
    let streams: Vec<&CarveSpec> = carves.iter().filter(|c| c.kind == CarveKind::Stream).collect();
    if streams.is_empty() || !carves.iter().any(|c| c.kind != CarveKind::Stream) {
        return Ok(out);
    }
    for c in streams {
        let line = Line2::new(&c.line.points, 0.1, true)?;
        let half = c.width * 0.5;
        let shoulder = (0.45 * c.width).max(0.3);
        for j in 0..=hf.nz {
            for i in 0..=hf.nx {
                let (x, z) = hf.pos(i, j);
                let hit = line.project(x, z);
                if hit.dist > half + shoulder {
                    continue;
                }
                let w = (1.0 - smoothstep(half, half + shoulder, hit.dist)) * (1.0 - smoothstep(0.0, shoulder, hit.beyond));
                let k = hf.idx(i, j);
                out[k] = f64::max(out[k], w);
            }
        }
    }
    Ok(out)
}

/// Paths are not painted in a stream's bed; fords are, over the stream.
pub fn paint_crossings(wp: &mut [f64], ws: &mut [f64], wf: &[f64]) {
    let any_ford = wf.iter().any(|&f| f > 0.0);
    for k in 0..wp.len() {
        if ws[k] > 0.0 && wp[k] > 0.0 {
            wp[k] *= 1.0 - ws[k];
        }
        if any_ford && wf[k] > 0.0 {
            wp[k] = wp[k].max(wf[k]);
            ws[k] *= 1.0 - wf[k];
        }
    }
}
