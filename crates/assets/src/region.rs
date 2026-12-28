//! Grid demand in world metres. Camera-relative origins keep distant rendering
//! precise while persistent keys and procedural generation stay in global space.
use glam::{DVec2, Vec2};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Cell {
    pub x: i64,
    pub z: i64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct Chunk {
    pub cell: Cell,
    pub detail: u8,
}
#[derive(Debug, Clone)]
pub struct Region {
    metres: f64,
    radii: Vec<u32>,
    anchor: Option<Cell>,
    margin: f64,
}
impl Region {
    /// Square rings in cell units, nearest detail first. A margin up to a
    /// quarter cell prevents oscillation at page boundaries.
    pub fn new(metres: f64, radii: Vec<u32>, margin: f64) -> Result<Self, &'static str> {
        if !metres.is_finite()
            || !(0.01..=1e7).contains(&metres)
            || !(0.0..=0.25).contains(&margin)
            || radii.is_empty()
            || radii.len() > 16
            || radii.last().unwrap() > &64
            || !radii.windows(2).all(|r| r[0] < r[1])
        {
            return Err("invalid cell size, rings or margin");
        }
        Ok(Self {
            metres,
            radii,
            margin,
            anchor: None,
        })
    }
    pub fn cell(&self, point: DVec2) -> Result<Cell, &'static str> {
        let v = point / self.metres;
        if !v.is_finite() || v.abs().max_element() > 1e12 {
            return Err("invalid world location");
        }
        Ok(Cell {
            x: v.x.floor() as i64,
            z: v.y.floor() as i64,
        })
    }
    pub fn origin(&self, cell: Cell) -> DVec2 {
        DVec2::new(cell.x as f64, cell.z as f64) * self.metres
    }
    pub fn relative(&self, cell: Cell, camera: DVec2) -> Vec2 {
        (self.origin(cell) - camera).as_vec2()
    }
    pub fn wanted(&mut self, eye: DVec2) -> Result<BTreeSet<Chunk>, &'static str> {
        let current = self.cell(eye)?;
        let anchor = self
            .anchor
            .filter(|&a| {
                let local = (eye - self.origin(a)) / self.metres;
                local.min_element() >= -self.margin && local.max_element() < 1. + self.margin
            })
            .unwrap_or(current);
        self.anchor = Some(anchor);
        let radius = i64::from(*self.radii.last().unwrap());
        let mut wanted = BTreeSet::new();
        for z in -radius..=radius {
            for x in -radius..=radius {
                let d = x.abs().max(z.abs()) as u32;
                let detail = self.radii.partition_point(|&edge| edge < d) as u8;
                wanted.insert(Chunk {
                    cell: Cell {
                        x: anchor.x + x,
                        z: anchor.z + z,
                    },
                    detail,
                });
            }
        }
        Ok(wanted)
    }
}

#[test]
fn no_churn_at_negative_edges_and_no_float_drift_after_teleport() {
    let mut region = Region::new(64., vec![0, 2, 4], 0.1).unwrap();
    let start = region.wanted(DVec2::new(-0.1, 3.)).unwrap();
    assert_eq!(start.len(), 81);
    assert_eq!(start.iter().filter(|c| c.detail == 1).count(), 24);
    assert_eq!(start, region.wanted(DVec2::new(0.05, 3.)).unwrap());
    assert_ne!(start, region.wanted(DVec2::new(7., 3.)).unwrap());
    let eye = DVec2::new(1e10 + 0.25, -1e10 + 0.625);
    let cell = region
        .wanted(eye)
        .unwrap()
        .into_iter()
        .find(|c| c.detail == 0)
        .unwrap()
        .cell;
    assert_eq!(region.relative(cell, eye), Vec2::new(-0.25, -0.625));
    assert!(region.wanted(DVec2::NAN).is_err());
}
