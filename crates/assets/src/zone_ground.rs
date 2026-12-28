//! GWGROUND, versions 1 and 2. The zone manifest (including its digest) belongs to the game.
use std::{fs::File, io::Read, path::Path};

const HEADER: usize = 64;
pub const MAX_CELLS: usize = 1_000_000;
const TOPS: u32 = 2;
/// A run of version 2: first cell, cells, top in mm.
const RUN: usize = 12;
/// The floors over the ground that one column can hold.
pub const UPPER_FLOORS: usize = 2;
/// The most cells of all upper floors together.
pub const UPPER_CELLS: usize = 65_536;
/// An upper cell: surface and underside in mm, and whether one stands on it.
const SLAB: usize = 9;
/// The longest file the reader takes, the server's own limit: the header, three planes of nine
/// bytes a cell, at most a run of tops for each cell, two counts, and the most upper cells, each
/// with a run of its own.
pub const MAX_BYTES: usize = HEADER + MAX_CELLS * (9 + RUN) + 8 + UPPER_FLOORS * 4 + UPPER_CELLS * (8 + SLAB);

/// The host resolves the plan's travel Ref in the game's vocabulary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TravelParameters {
    pub step_mm: u32,
    pub wade_mm: u32,
    pub wade_permille: u32,
}

impl TravelParameters {
    pub const NON_ZONE: Self = Self {
        step_mm: 1500,
        wade_mm: 600,
        wade_permille: 450,
    };
}

/// Whether `why`, the reader's refusal of `data`, is for a file newer than this build and not for a
/// broken one: any later version, or floors over the ground that it can't read.
pub fn newer(data: &[u8], why: &str) -> bool {
    let later = || data.get(8..12).is_some_and(|v| u32::from_le_bytes(v.try_into().unwrap()) > 1);
    why.starts_with("expected version") && later()
        || why.starts_with("upper floors are not read yet")
        || why.contains("floors over the ground, and this build knows")
}

/// Standalone tools accept one binding. Explicit CLI input wins over the environment.
#[derive(Clone, Debug)]
pub struct TravelBinding {
    pub id: String,
    pub parameters: TravelParameters,
}

impl TravelBinding {
    pub fn take(args: &mut Vec<String>) -> Result<Option<Self>, String> {
        const USAGE: &str = "expected --travel REF=STEP_MM,WADE_MM,WADE_PERMILLE";
        let value = if let Some(i) = args.iter().position(|a| a == "--travel") {
            if i + 1 >= args.len() {
                return Err(USAGE.into());
            }
            args.remove(i);
            args.remove(i)
        } else if let Some(s) = std::env::var_os("GW_TRAVEL") {
            s.into_string().map_err(|_| USAGE)?
        } else {
            return Ok(None);
        };
        let (id, values) = value
            .split_once('=')
            .filter(|(id, _)| !id.trim().is_empty())
            .ok_or(USAGE)?;
        let invalid = || format!("travel '{id}': {USAGE} (wade_permille in 1..=1000)");
        let mut fields = values.split(',');
        let mut number = || {
            fields
                .next()
                .and_then(|v| v.parse::<u32>().ok())
                .ok_or_else(invalid)
        };
        let step_mm = number()?;
        let wade_mm = number()?;
        let wade_permille = number()?;
        if fields.next().is_some() || !(1..=1000).contains(&wade_permille) {
            return Err(invalid());
        }
        Ok(Some(Self {
            id: id.into(),
            parameters: TravelParameters {
                step_mm,
                wade_mm,
                wade_permille,
            },
        }))
    }
    pub fn pair(&self) -> (&str, TravelParameters) {
        (&self.id, self.parameters)
    }
}

/// One cell of a floor over the ground: it fills its square metre from its underside to its
/// surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slab {
    pub surface_mm: i32,
    pub underside_mm: i32,
    /// Whether one stands on it. Else it is closed: a roof, a lintel.
    pub stands: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    pub origin: [i32; 2],
    pub width: usize,
    pub depth: usize,
    pub height_mm: Vec<i32>,
    pub water_mm: Vec<u32>,
    /// 0 closed, 1 standing ground, 2 steep: nobody stands there, one goes over it downwards,
    /// 3 open deep water: one swims on it, and to all else it is closed.
    pub standable: Vec<u8>,
    /// Version 2: how high what stands on a cell reaches, `i32::MIN` where nothing is named.
    pub tops: Option<Vec<i32>>,
    /// The floors over the ground: each cell by its place in the planes, ascending, and of one
    /// place the lower floor first. The first over the ground is floor 1.
    pub upper: Vec<(u32, Slab)>,
}

impl Ground {
    pub fn read(path: &Path) -> Result<Self, String> {
        let mut data = Vec::new();
        File::open(path)
            .and_then(|f| {
                f.take(MAX_BYTES as u64 + 1)
                    .read_to_end(&mut data)
            })
            .map_err(|e| format!("terrain {}: {e}", path.display()))?;
        Self::parse(&data).map_err(|e| format!("terrain {}: {e}", path.display()))
    }

    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() < HEADER {
            return Err("truncated ground header (need 64 bytes)".into());
        }
        // EDDAGRND is the mark of files written before Gamewright 0.3.
        if !matches!(&data[..8], b"GWGROUND" | b"EDDAGRND") {
            return Err("expected GWGROUND magic".into());
        }
        let word = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().unwrap());
        let version = word(8);
        if version != 1 && version != TOPS {
            return Err(format!("expected version 1 or 2, got {version}"));
        }
        for (offset, field, expected) in [
            (12, "header_len", 64),
            (32, "cell_mm", 1000),
            (36, "flags", 0),
        ] {
            if word(offset) != expected {
                return Err(format!("expected {field} {expected}, got {}", word(offset)));
            }
        }
        // Writers zero bytes 40..64. They are not a v1 refusal condition.
        let (width, depth) = (word(24) as usize, word(28) as usize);
        let n = width
            .checked_mul(depth)
            .filter(|&n| n <= MAX_CELLS)
            .ok_or_else(|| format!("{width} x {depth} exceeds {MAX_CELLS} cells"))?;
        let planes = HEADER + 9 * n;
        let wrong = |len: usize| {
            format!(
                "ground length {} bytes, expected {len} for {width} x {depth}",
                data.len()
            )
        };
        let mut upper: Vec<(u32, Slab)> = Vec::new();
        let tops = if version == TOPS {
            if data.len() < planes + 4 {
                return Err(wrong(planes + 8));
            }
            let runs = word(planes) as usize;
            if runs > n {
                return Err(format!("{runs} runs of tops for {n} cells"));
            }
            let floors = planes + 4 + runs * RUN;
            if data.len() < floors + 4 {
                return Err(wrong(floors + 4));
            }
            upper = upper_floors(&data[floors..], n)?;
            let mut tops = vec![i32::MIN; n];
            let mut after = 0;
            for at in (planes + 4..floors).step_by(RUN) {
                let (first, cells) = (word(at) as usize, word(at + 4) as usize);
                if first < after || cells == 0 || first > n || cells > n - first {
                    return Err("runs of tops must be in order, apart and inside the grid".into());
                }
                after = first + cells;
                tops[first..after].fill(word(at + 8) as i32);
            }
            Some(tops)
        } else if data.len() != planes {
            return Err(wrong(planes));
        } else {
            None
        };
        let standable = &data[HEADER + 8 * n..planes];
        if let Some(i) = standable.iter().position(|&b| b > 3) {
            return Err(format!(
                "standable at cell {i} must be 0, 1, 2 or 3, got {}",
                standable[i]
            ));
        }
        Ok(Self {
            origin: [word(16) as i32, word(20) as i32],
            width,
            depth,
            height_mm: (0..n).map(|i| word(HEADER + i * 4) as i32).collect(),
            water_mm: (0..n).map(|i| word(HEADER + (n + i) * 4)).collect(),
            standable: standable.to_vec(),
            tops,
            upper,
        })
    }

    /// What lies over the ground in cell `i`, the lowest first.
    pub fn slabs(&self, i: usize) -> impl Iterator<Item = Slab> + '_ {
        let from = self.upper.partition_point(|(cell, _)| (*cell as usize) < i);
        self.upper[from..].iter().take_while(move |(cell, _)| *cell as usize == i).map(|(_, slab)| *slab)
    }

    /// The floor `floor`, above 0, in cell `i`.
    pub fn slab(&self, i: usize, floor: u8) -> Option<Slab> {
        self.slabs(i).nth(usize::from(floor).checked_sub(1)?)
    }

    /// Whether one stands in cell `i` on the floor `floor`.
    pub fn stands_on(&self, i: usize, floor: u8) -> bool {
        if floor == 0 { self.walkable(i) } else { self.slab(i, floor).is_some_and(|slab| slab.stands) }
    }

    /// Half-open cells in plan metres, independent of the block-out unit.
    pub fn index(&self, x: f32, z: f32) -> Option<usize> {
        let col = (x as f64).floor() - self.origin[0] as f64;
        let row = (z as f64).floor() - self.origin[1] as f64;
        ((0.0..self.width as f64).contains(&col) && (0.0..self.depth as f64).contains(&row))
            .then(|| row as usize * self.width + col as usize)
    }

    pub fn pace_permille(&self, i: usize, travel: TravelParameters) -> u32 {
        if self.water_mm[i] > 0 {
            travel.wade_permille
        } else {
            1000
        }
    }

    /// Water is a package invariant, checked once before movement.
    pub fn check_travel(&self, travel: TravelParameters) -> Result<(), String> {
        if !(1..=1000).contains(&travel.wade_permille) {
            return Err("wade_permille must be in 1..=1000".into());
        }
        if let Some(i) = (0..self.standable.len())
            .find(|&i| self.standable[i] == 3 && self.water_mm[i] <= travel.wade_mm)
        {
            return Err(format!(
                "cell ({}, {}) is one to swim on with {} mm water, not above wade_mm {}",
                i % self.width,
                i / self.width,
                self.water_mm[i],
                travel.wade_mm
            ));
        }
        if let Some(i) = (0..self.standable.len())
            .find(|&i| matches!(self.standable[i], 1 | 2) && self.water_mm[i] > travel.wade_mm)
        {
            return Err(format!(
                "standable or steep cell ({}, {}) has {} mm water, above wade_mm {}",
                i % self.width,
                i / self.width,
                self.water_mm[i],
                travel.wade_mm
            ));
        }
        Ok(())
    }

    pub fn walkable(&self, i: usize) -> bool {
        self.standable.get(i) == Some(&1)
    }

    /// Open deep water, which one swims on.
    pub fn deep(&self, i: usize) -> bool {
        self.standable.get(i) == Some(&3)
    }

    /// Too steep to stand on, yet nothing is in the way: a body falls over it.
    pub fn steep(&self, i: usize) -> bool {
        self.standable.get(i) == Some(&2)
    }

    /// Sample the ground on the side of a boundary that supports the feet.
    /// Keep the cell's own sample where nobody can stand, e.g. on a slope or in deep water.
    pub fn surface_cell(&self, x: f32, z: f32) -> Option<usize> {
        self.standing_cell(x, z).or_else(|| self.index(x, z))
    }

    /// The same for a point known to be on a particular floor.
    pub fn surface_cell_on(&self, x: f32, z: f32, floor: u8) -> Option<usize> {
        self.standing_cell_on(x, z, floor).or_else(|| self.index(x, z))
    }

    /// Closed standing spans. In plan coordinates try SE, SW, NE, NW.
    pub fn standing_cell(&self, x: f32, z: f32) -> Option<usize> {
        self.standing_cell_on(x, z, 0)
    }

    /// The same on the floor `floor`.
    pub fn standing_cell_on(&self, x: f32, z: f32, floor: u8) -> Option<usize> {
        let x = x as f64 - self.origin[0] as f64;
        let z = z as f64 - self.origin[1] as f64;
        if !(0.0..=self.width as f64).contains(&x) || !(0.0..=self.depth as f64).contains(&z) {
            return None;
        }
        let span =
            |p: f64| ((p as usize).saturating_sub(usize::from(p.fract() == 0.))..=p as usize).rev();
        for r in span(z) {
            if r >= self.depth {
                continue;
            }
            for c in span(x) {
                if c < self.width && self.stands_on(r * self.width + c, floor) {
                    return Some(r * self.width + c);
                }
            }
        }
        None
    }

    /// Adjacent traversal on a validated grid, including the game’s corner exception.
    pub fn can_step(&self, a: usize, b: usize, travel: TravelParameters) -> bool {
        if !self.walkable(a) || !self.walkable(b) {
            return false;
        }
        let step =
            |i: usize, j: usize| self.height_mm[i].abs_diff(self.height_mm[j]) <= travel.step_mm;
        let (x, z) = (a % self.width, a / self.width);
        let (u, v) = (b % self.width, b / self.width);
        match (x.abs_diff(u), z.abs_diff(v)) {
            (0, 0) | (1, 0) | (0, 1) => step(a, b),
            (1, 1) => {
                let sides = [z * self.width + u, v * self.width + x];
                if sides.iter().all(|&i| !self.walkable(i)) {
                    return step(a, b);
                }
                sides
                    .into_iter()
                    .any(|i| self.walkable(i) && step(a, i) && step(i, b))
            }
            _ => false,
        }
    }
}

/// The upper floors at the end of a file of `n` cells, by cells and of one cell the lower first.
fn upper_floors(data: &[u8], n: usize) -> Result<Vec<(u32, Slab)>, String> {
    let mut at = 0;
    let mut take = |bytes: usize| {
        let part = data.get(at..at + bytes).ok_or("the upper floors end before their last cell")?;
        at += bytes;
        Ok::<_, String>(part)
    };
    let word = |b: &[u8]| u32::from_le_bytes(b[..4].try_into().unwrap());
    let floors = word(take(4)?) as usize;
    if floors > UPPER_FLOORS {
        return Err(format!("{floors} floors over the ground, and this build knows {UPPER_FLOORS}"));
    }
    let mut upper: Vec<(u32, Slab)> = Vec::new();
    // Where the floor before this one begins and ends.
    let mut beneath = 0..0;
    for floor in 0..floors {
        let mut after = 0;
        let here = upper.len();
        for _ in 0..word(take(4)?) {
            let run = take(8)?;
            let (first, cells) = (word(run) as usize, word(&run[4..]) as usize);
            if first < after || cells == 0 || first > n || cells > n - first {
                return Err("runs of upper floors must be in order, apart and inside the grid".into());
            }
            if cells > UPPER_CELLS - upper.len() {
                return Err(format!("more than {UPPER_CELLS} cells of upper floors"));
            }
            after = first + cells;
            for (i, cell) in (first..after).zip(take(cells * SLAB)?.chunks_exact(SLAB)) {
                let slab = Slab { surface_mm: word(cell) as i32, underside_mm: word(&cell[4..]) as i32, stands: cell[8] == 1 };
                if cell[8] > 1 || slab.surface_mm <= slab.underside_mm {
                    return Err(format!("the upper floor at cell {i} is wrong: {cell:?}"));
                }
                if floor > 0 && upper[beneath.clone()].binary_search_by_key(&(i as u32), |(cell, _)| *cell).is_err() {
                    return Err(format!("the second upper floor at cell {i} has none of the first beneath it"));
                }
                upper.push((i as u32, slab));
            }
        }
        beneath = here..upper.len();
    }
    if at != data.len() {
        return Err(format!("{} bytes follow the upper floors", data.len() - at));
    }
    upper.sort_by_key(|(cell, _)| *cell);
    Ok(upper)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_ground_is_no_broken_one() {
        /// One cell in version `version`, with `floors` floors over the ground.
        fn cell(version: u32, floors: u32) -> Vec<u8> {
            let mut data = b"GWGROUND".to_vec();
            for v in [version, 64, 0, 0, 1, 1, 1000, 0] {
                data.extend(v.to_le_bytes());
            }
            data.resize(64 + 8, 0);
            data.push(1);
            if version > 1 {
                // No tops, then the floors, each without a cell.
                for v in [0, floors].into_iter().chain((0..floors).map(|_| 0)) {
                    data.extend(v.to_le_bytes());
                }
            }
            data
        }
        let is_newer = |data: &[u8]| Ground::parse(data).err().map(|why| newer(data, &why));
        assert_eq!(is_newer(&cell(1, 0)), None);
        for version in [3, 4, 99, u32::MAX] {
            assert_eq!(is_newer(&cell(version, 0)), Some(true), "version {version}");
        }
        // Tops and a floor over the ground: a build reads them, or they are newer than it.
        for floors in [0, 1] {
            assert_ne!(is_newer(&cell(2, floors)), Some(false), "{floors} floors");
        }
        assert_eq!(is_newer(&cell(2, 1000)), Some(true));

        let good = cell(1, 0);
        for (at, byte) in [(0, 0), (8, 0), (12, 0), (32, 0), (36, 1), (72, 9)] {
            let mut bad = good.clone();
            bad[at] = byte;
            assert_eq!(is_newer(&bad), Some(false), "byte {at}");
        }
        for len in [0, 9, 63, 64, good.len() - 1, good.len() + 1] {
            let mut bad = good.clone();
            bad.resize(len, 0);
            assert_eq!(is_newer(&bad), Some(false), "{len} bytes");
        }
    }

    #[test]
    fn binding_requires_named_pace_in_range() {
        let parse = |s: &str| {
            TravelBinding::take(&mut vec!["--travel".into(), format!("moor=1500,600{s}")])
        };
        for s in ["", ",0", ",1001", ",450,0"] {
            assert!(parse(s).unwrap_err().contains("moor"));
        }
        for pace in [1, 450, 1000] {
            assert_eq!(
                parse(&format!(",{pace}"))
                    .unwrap()
                    .unwrap()
                    .parameters
                    .wade_permille,
                pace
            );
        }
    }

    #[test]
    fn shared_ground_v1() {
        let g = Ground::parse(include_bytes!("../tests/data/ground-sample-v1.ground")).unwrap();
        assert_eq!((g.origin, g.width, g.depth), ([-3, -2], 6, 5));
        assert_eq!(
            g.height_mm,
            [
                1012, 1200, 1450, 352000, 42000, 42500, 500, 800, 1250, 347500, 41500, 41991, 100,
                350, 728, 340000, 41000, 41001, -600, -601, -15, 333000, 40900, 41000, -5000,
                -1200, -589, 331000, 40800, 40400
            ]
        );
        assert_eq!(
            g.water_mm,
            [
                0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 600, 601, 15, 0, 0, 0, 5000,
                1200, 589, 0, 0, 0
            ]
        );
        assert_eq!(
            g.standable,
            [
                1, 1, 1, 0, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 0, 1, 1, 1, 0, 1, 0, 1, 1, 0, 0, 1, 0,
                1, 1
            ]
        );
        for i in 0..30 {
            assert_eq!(g.index((i % 6) as f32 - 3., (i / 6) as f32 - 2.), Some(i));
        }
    }

    fn sample() -> Vec<u8> {
        let mut data = b"GWGROUND".to_vec();
        for v in [1_i32, 64, -2, 5, 3, 2, 1000, 0] {
            data.extend(v.to_le_bytes());
        }
        data.resize(64, 0);
        for v in [-5_000_i32, -3500, -1999, 450000, i32::MAX, i32::MIN] {
            data.extend(v.to_le_bytes());
        }
        for v in [5000_u32, 3500, 1999, 0, 0, u32::MAX] {
            data.extend(v.to_le_bytes());
        }
        data.extend([1, 1, 1, 0, 1, 1]);
        data
    }

    #[test]
    fn round_trip() {
        let g = Ground::parse(&sample()).unwrap();
        assert_eq!(g.origin, [-2, 5]);
        assert_eq!((g.width, g.depth), (3, 2));
        assert_eq!(
            g.height_mm,
            [-5000, -3500, -1999, 450000, i32::MAX, i32::MIN]
        );
        assert_eq!(g.water_mm, [5000, 3500, 1999, 0, 0, u32::MAX]);
        assert_eq!(g.standable, [1, 1, 1, 0, 1, 1]);
        assert_eq!(g.index(-2., 5.), Some(0));
        assert_eq!(g.index(-1.001, 6.5), Some(3));
        assert_eq!(g.index(0.999, 6.999), Some(5));
        for (x, z) in [(-2.01, 5.), (1., 6.), (0., 7.), (0., 4.99)] {
            assert_eq!(g.index(x, z), None);
        }
        assert!(g.check_travel(TravelParameters::NON_ZONE).is_err());
        assert!(!g.can_step(4, 5, TravelParameters::NON_ZONE));
    }

    fn with_tops(runs: &[(u32, u32, i32)]) -> Vec<u8> {
        let mut data = sample();
        data[8] = 2;
        data.extend((runs.len() as u32).to_le_bytes());
        for &(first, cells, top) in runs {
            data.extend(first.to_le_bytes());
            data.extend(cells.to_le_bytes());
            data.extend(top.to_le_bytes());
        }
        data.extend(0_u32.to_le_bytes());
        data
    }

    /// The bytes of one upper floor, as they stand after the tops.
    fn floor(runs: &[(u32, &[(i32, i32, u8)])]) -> Vec<u8> {
        let mut data = 1_u32.to_le_bytes().to_vec();
        data.extend((runs.len() as u32).to_le_bytes());
        for (first, cells) in runs {
            data.extend(first.to_le_bytes());
            data.extend((cells.len() as u32).to_le_bytes());
            for (surface, underside, kind) in *cells {
                data.extend(surface.to_le_bytes());
                data.extend(underside.to_le_bytes());
                data.push(*kind);
            }
        }
        data
    }

    #[test]
    fn a_floor_over_the_ground_is_read_and_a_wrong_one_refused() {
        let with = |end: &[u8]| {
            let mut data = with_tops(&[]);
            data.truncate(data.len() - 4);
            data.extend(end);
            Ground::parse(&data)
        };
        let (deck, roof) = ((5000, 4000, 1), (9000, 8500, 0));
        let good = floor(&[(0, &[deck]), (4, &[deck, roof])]);
        let g = with(&good).unwrap();
        let slab = |(surface_mm, underside_mm, kind): (i32, i32, u8)| Slab { surface_mm, underside_mm, stands: kind == 1 };
        assert_eq!(g.upper, [(0, slab(deck)), (4, slab(deck)), (5, slab(roof))]);
        assert_eq!([g.slab(4, 1), g.slab(5, 1), g.slab(3, 1), g.slab(4, 0), g.slab(4, 2)],
            [Some(slab(deck)), Some(slab(roof)), None, None, None]);
        assert_eq!([g.stands_on(3, 0), g.stands_on(4, 0), g.stands_on(4, 1), g.stands_on(5, 1)], [false, true, true, false]);
        // Cell 4 lies one east and one south of the corner (-2, 5).
        assert_eq!((g.standing_cell_on(-0.5, 6.5, 1), g.standing_cell_on(0.5, 6.5, 1)), (Some(4), None));
        for wrong in [
            floor(&[(4, &[deck]), (4, &[deck])]), floor(&[(6, &[deck])]), floor(&[(5, &[deck, deck])]), floor(&[(1, &[])]),
            floor(&[(1, &[(4000, 4000, 1)])]), floor(&[(1, &[(5000, 4000, 2)])]),
            good[..good.len() - 1].to_vec(), [&good[..], &[0]].concat(), [&[2][..], &good[1..]].concat(),
        ] {
            assert!(with(&wrong).is_err(), "{wrong:?}");
        }
        // A second floor lies over the first and nowhere else.
        let over = |cell: u32| [&[2][..], &good[1..], &floor(&[(cell, &[(9000, 8000, 1)])])[4..]].concat();
        let g = with(&over(4)).unwrap();
        assert_eq!([1, 2, 3].map(|n| g.slab(4, n).map(|s| s.surface_mm)), [Some(5000), Some(9000), None]);
        assert_eq!((g.slab(5, 1), g.slab(5, 2)), (Some(slab(roof)), None));
        assert!(with(&over(3)).unwrap_err().contains("none of the first"));
    }

    #[test]
    fn version_2_reads_its_tops_and_refuses_what_is_wrong() {
        let g = Ground::parse(&with_tops(&[(1, 2, 900), (4, 1, -7)])).unwrap();
        let none = i32::MIN;
        assert_eq!(g.tops, Some(vec![none, 900, 900, none, -7, none]));
        assert_eq!(g.standable, [1, 1, 1, 0, 1, 1]);
        assert_eq!(Ground::parse(&sample()).unwrap().tops, None);
        for runs in [&[(1, 2, 0), (2, 1, 0)][..], &[(0, 0, 0)], &[(5, 2, 0)], &[(7, 1, 0)], &[(0, 1, 0); 7]] {
            assert!(Ground::parse(&with_tops(runs)).unwrap_err().contains("runs"), "{runs:?}");
        }
        let good = with_tops(&[(1, 2, 900)]);
        for len in [sample().len(), sample().len() + 3, good.len() - 1, good.len() + 1] {
            let mut bad = good.clone();
            bad.resize(len, 0);
            assert!(Ground::parse(&bad).is_err());
        }
        let mut floor = good;
        let at = floor.len() - 4;
        floor[at] = 1;
        assert!(Ground::parse(&floor).unwrap_err().contains("floors"), "one floor is said and none follows");
    }

    /// The largest file there is: the most cells, a run of tops for every one, and the most upper
    /// cells, each in a run of its own.
    #[test]
    fn the_largest_ground_with_tops_is_read() {
        let n = MAX_CELLS;
        let mut data = b"GWGROUND".to_vec();
        for v in [2_u32, 64, 0, 0, 1000, 1000, 1000, 0] {
            data.extend(v.to_le_bytes());
        }
        data.resize(HEADER + 8 * n, 0);
        data.resize(HEADER + 9 * n, 1);
        data.extend((n as u32).to_le_bytes());
        for i in 0..n as u32 {
            for v in [i, 1, i % 7] {
                data.extend(v.to_le_bytes());
            }
        }
        let runs: Vec<_> = (1..UPPER_CELLS as u32).map(|i| (i * 2, &[(5000, 4000, 1)][..])).collect();
        let lower = floor(&runs);
        data.extend([&[2][..], &lower[1..], &floor(&[(2, &[(9000, 8000, 1)])])[4..]].concat());
        assert_eq!((data.len(), MAX_BYTES), (22_114_192, 22_114_192));
        let file = std::env::temp_dir().join(format!("largest-ground-{}", std::process::id()));
        std::fs::write(&file, &data).unwrap();
        let read = Ground::read(&file);
        std::fs::remove_file(&file).unwrap();
        let read = read.unwrap();
        assert_eq!(read.upper.len(), UPPER_CELLS);
        assert_eq!((read.slab(2, 1).map(|s| s.surface_mm), read.slab(3, 1)), (Some(5000), None));
        let tops = read.tops.unwrap();
        assert_eq!((tops.len(), tops[n - 1]), (n, ((n - 1) % 7) as i32));
    }

    #[test]
    fn refusals() {
        let good = sample();
        for (index, field) in [
            (0, "magic"),
            (8, "version"),
            (12, "header_len"),
            (32, "cell_mm"),
            (36, "flags"),
            (good.len() - 1, "standable"),
        ] {
            let mut bad = good.clone();
            bad[index] ^= 7;
            assert!(Ground::parse(&bad).unwrap_err().contains(field));
        }
        for len in [0, 63, 64, good.len() - 1, good.len() + 1] {
            let mut bad = good.clone();
            bad.resize(len, 0);
            assert!(Ground::parse(&bad).is_err());
        }
        let mut bad = good;
        bad[24..32].fill(255);
        assert!(Ground::parse(&bad).unwrap_err().contains("1000000"));
    }
}
