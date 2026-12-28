//! Slice 29 (printing): the sampling grid of a printable solid and the bit-level tools that work on
//! it: inside/outside bits packed 64 to a word along `z`, word-parallel erosion and dilation,
//! connected components found from runs of equal bits, and an exact distance transform (used for
//! hollowing).
//!
//! Everything here is in grid units (one cell = `h` print units), so no tolerance depends on the
//! size of the model: a 0.6 mm gear and a 60 mm ruin go through the same arithmetic.

/// Where the grid sits in print units and how fine it is.
#[derive(Debug, Clone, Copy)]
pub struct Grid {
    /// Print-unit position of grid point (0, 0, 0).
    pub origin: [f64; 3],
    /// Cell size in print units (mm).
    pub h: f64,
    /// Number of grid points along x, y and z.
    pub n: [usize; 3],
}

/// Fractions of a cell by which the grid is shifted so that faces at round coordinates (a box
/// from 0 to 10 mm) never lie exactly on grid planes. Fixed numbers, so builds stay identical.
const GRID_SHIFT: [f64; 3] = [0.371_093_75, 0.413_574_218_75, 0.291_259_765_625];

impl Grid {
    /// A grid covering `[lo, hi]` with `pad` cells of margin on every side.
    pub fn covering(lo: [f64; 3], hi: [f64; 3], h: f64, pad: usize) -> Self {
        let mut origin = [0.0; 3];
        let mut n = [0usize; 3];
        for a in 0..3 {
            origin[a] = lo[a] - (pad as f64 + GRID_SHIFT[a]) * h;
            let span = (hi[a] - origin[a]) / h;
            n[a] = (span.ceil() as usize) + pad + 1;
        }
        Self { origin, h, n }
    }

    #[inline]
    pub fn to_grid(&self, p: [f64; 3]) -> [f64; 3] {
        [
            (p[0] - self.origin[0]) / self.h,
            (p[1] - self.origin[1]) / self.h,
            (p[2] - self.origin[2]) / self.h,
        ]
    }

    #[inline]
    pub fn to_world(&self, g: [f64; 3]) -> [f64; 3] {
        [
            self.origin[0] + g[0] * self.h,
            self.origin[1] + g[1] * self.h,
            self.origin[2] + g[2] * self.h,
        ]
    }

    pub fn points(&self) -> usize {
        self.n[0] * self.n[1] * self.n[2]
    }
}

/// Inside/outside bits on the grid points: column `(i, j)` holds the bits along `z`.
#[derive(Clone)]
pub struct BitGrid {
    pub n: [usize; 3],
    /// Words per column.
    pub wpc: usize,
    pub words: Vec<u64>,
}

impl BitGrid {
    pub fn new(n: [usize; 3]) -> Self {
        let wpc = n[2].div_ceil(64).max(1);
        Self {
            n,
            wpc,
            words: vec![0u64; n[0] * n[1] * wpc],
        }
    }

    #[inline]
    fn col_index(&self, i: usize, j: usize) -> usize {
        (i * self.n[1] + j) * self.wpc
    }

    #[inline]
    pub fn get(&self, i: usize, j: usize, k: usize) -> bool {
        let w = self.words[self.col_index(i, j) + (k >> 6)];
        (w >> (k & 63)) & 1 != 0
    }

    /// Like `get`, but outside the grid counts as outside.
    #[inline]
    pub fn get_signed(&self, i: isize, j: isize, k: isize) -> bool {
        if i < 0 || j < 0 || k < 0 {
            return false;
        }
        let (i, j, k) = (i as usize, j as usize, k as usize);
        if i >= self.n[0] || j >= self.n[1] || k >= self.n[2] {
            return false;
        }
        self.get(i, j, k)
    }

    #[inline]
    pub fn set(&mut self, i: usize, j: usize, k: usize, on: bool) {
        let idx = self.col_index(i, j) + (k >> 6);
        let bit = 1u64 << (k & 63);
        if on {
            self.words[idx] |= bit;
        } else {
            self.words[idx] &= !bit;
        }
    }

    #[inline]
    pub fn col(&self, i: usize, j: usize) -> &[u64] {
        let s = self.col_index(i, j);
        &self.words[s..s + self.wpc]
    }

    #[inline]
    pub fn col_mut(&mut self, i: usize, j: usize) -> &mut [u64] {
        let s = self.col_index(i, j);
        let w = self.wpc;
        &mut self.words[s..s + w]
    }

    /// Mask of valid bits in the last word of a column.
    fn last_mask(&self) -> u64 {
        let r = self.n[2] % 64;
        if r == 0 {
            u64::MAX
        } else {
            (1u64 << r) - 1
        }
    }

    pub fn count(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub fn and(&self, other: &BitGrid) -> BitGrid {
        let mut out = self.clone();
        for (a, b) in out.words.iter_mut().zip(other.words.iter()) {
            *a &= *b;
        }
        out
    }

    pub fn and_not(&self, other: &BitGrid) -> BitGrid {
        let mut out = self.clone();
        for (a, b) in out.words.iter_mut().zip(other.words.iter()) {
            *a &= !*b;
        }
        out
    }

    pub fn or(&self, other: &BitGrid) -> BitGrid {
        let mut out = self.clone();
        for (a, b) in out.words.iter_mut().zip(other.words.iter()) {
            *a |= *b;
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    /// Shift a column's bits by +1 (`up`) or -1 along z, across words.
    fn shift_col(src: &[u64], up: bool, out: &mut [u64]) {
        let n = src.len();
        if up {
            // bit k of out = bit k-1 of src
            let mut carry = 0u64;
            for w in 0..n {
                out[w] = (src[w] << 1) | carry;
                carry = src[w] >> 63;
            }
        } else {
            // bit k of out = bit k+1 of src
            for w in 0..n {
                let next = if w + 1 < n { src[w + 1] << 63 } else { 0 };
                out[w] = (src[w] >> 1) | next;
            }
        }
    }

    /// One step of erosion (`erode = true`) or dilation by the 6-neighbourhood (`full = false`) or
    /// the 3x3x3 cube (`full = true`). Outside the grid counts as outside.
    pub fn step(&self, erode: bool, full: bool) -> BitGrid {
        let (nx, ny) = (self.n[0], self.n[1]);
        let wpc = self.wpc;
        let mask = self.last_mask();
        // First along z (within columns), then along y, then along x. For the full cube the three
        // 1D passes compose into the 3x3x3 cube; for the 6-neighbourhood each pass uses the
        // original grid and the results are combined.
        let mut zpass = BitGrid::new(self.n);
        let mut up = vec![0u64; wpc];
        let mut dn = vec![0u64; wpc];
        for i in 0..nx {
            for j in 0..ny {
                let src = self.col(i, j);
                Self::shift_col(src, true, &mut up);
                Self::shift_col(src, false, &mut dn);
                let dst = zpass.col_mut(i, j);
                for w in 0..wpc {
                    dst[w] = if erode {
                        src[w] & up[w] & dn[w]
                    } else {
                        src[w] | up[w] | dn[w]
                    };
                }
                dst[wpc - 1] &= mask;
                if erode {
                    // Bit 0's lower neighbour and the top bit's upper neighbour are outside.
                    dst[0] &= !1u64;
                    let top = self.n[2] - 1;
                    dst[top >> 6] &= !(1u64 << (top & 63));
                }
            }
        }
        let base_y = if full { &zpass } else { self };
        let mut ypass = BitGrid::new(self.n);
        for i in 0..nx {
            for j in 0..ny {
                for w in 0..wpc {
                    let c = base_y.col(i, j)[w];
                    let a = if j > 0 { base_y.col(i, j - 1)[w] } else { 0 };
                    let b = if j + 1 < ny { base_y.col(i, j + 1)[w] } else { 0 };
                    ypass.col_mut(i, j)[w] = if erode { c & a & b } else { c | a | b };
                }
            }
        }
        let base_x = if full { &ypass } else { self };
        let mut xpass = BitGrid::new(self.n);
        for i in 0..nx {
            for j in 0..ny {
                for w in 0..wpc {
                    let c = base_x.col(i, j)[w];
                    let a = if i > 0 { base_x.col(i - 1, j)[w] } else { 0 };
                    let b = if i + 1 < nx { base_x.col(i + 1, j)[w] } else { 0 };
                    xpass.col_mut(i, j)[w] = if erode { c & a & b } else { c | a | b };
                }
            }
        }
        if full {
            xpass
        } else {
            // 6-neighbourhood: combine the three separate passes.
            let mut out = zpass;
            for ((o, y), x) in out.words.iter_mut().zip(ypass.words.iter()).zip(xpass.words.iter()) {
                if erode {
                    *o &= *y & *x;
                } else {
                    *o |= *y | *x;
                }
            }
            out
        }
    }

    /// Erosion (or dilation) by a ball of `radius` cells, approximated by alternating 6- and
    /// 26-neighbourhood steps (an octagonal ball that is never larger than `radius` in any
    /// direction by more than one step).
    pub fn ball(&self, erode: bool, radius: f64) -> BitGrid {
        let steps = ball_steps(radius);
        let mut cur = self.clone();
        for (k, full) in steps.iter().enumerate() {
            let _ = k;
            cur = cur.step(erode, *full);
        }
        cur
    }

    /// Opening (erode then dilate) by a ball of `radius` cells.
    pub fn open(&self, radius: f64) -> BitGrid {
        self.ball(true, radius).ball(false, radius)
    }

    /// Closing (dilate then erode) by a ball of `radius` cells.
    pub fn close(&self, radius: f64) -> BitGrid {
        self.ball(false, radius).ball(true, radius)
    }
}

/// Steps (false = 6-neighbourhood, true = 26-neighbourhood) approximating a ball of `radius`
/// cells. The sequence alternates so the result's reach along an axis is `steps` and along a
/// diagonal about `radius`.
pub fn ball_steps(radius: f64) -> Vec<bool> {
    let n = radius.round().max(0.0) as usize;
    // A 26-step reaches sqrt(3) along the body diagonal; alternating 6 and 26 gives an octagon
    // close to a sphere. Start with the 6-step so a radius of 1 is the plain 6-neighbourhood.
    (0..n).map(|k| k % 2 == 1).collect()
}

/// A run of equal bits along z in column `(i, j)`: grid points `k0..=k1`.
#[derive(Debug, Clone, Copy)]
pub struct Run {
    pub col: u32,
    pub k0: u32,
    pub k1: u32,
}

/// Runs of set (`want = true`) or clear bits in every column, in column order, plus each column's
/// first run index (`starts[col]..starts[col + 1]`).
pub fn runs_of(bits: &BitGrid, want: bool) -> (Vec<Run>, Vec<u32>) {
    let (nx, ny, nz) = (bits.n[0], bits.n[1], bits.n[2]);
    let mut runs = Vec::new();
    let mut starts = Vec::with_capacity(nx * ny + 1);
    for i in 0..nx {
        for j in 0..ny {
            starts.push(runs.len() as u32);
            let col = bits.col(i, j);
            let mut k = 0usize;
            while k < nz {
                // Skip to the next bit equal to `want` using word scans.
                let w = col[k >> 6];
                let cur = if want { w } else { !w };
                let shifted = cur >> (k & 63);
                if shifted == 0 {
                    k = ((k >> 6) + 1) << 6;
                    continue;
                }
                k += shifted.trailing_zeros() as usize;
                if k >= nz {
                    break;
                }
                let k0 = k;
                // Find the end of the run.
                loop {
                    let w = col[k >> 6];
                    let cur = if want { !w } else { w };
                    let shifted = cur >> (k & 63);
                    if shifted == 0 {
                        k = ((k >> 6) + 1) << 6;
                        if k >= nz {
                            k = nz;
                            break;
                        }
                        continue;
                    }
                    k += shifted.trailing_zeros() as usize;
                    break;
                }
                let k1 = k.min(nz) - 1;
                runs.push(Run {
                    col: (i * ny + j) as u32,
                    k0: k0 as u32,
                    k1: k1 as u32,
                });
            }
        }
    }
    starts.push(runs.len() as u32);
    (runs, starts)
}

struct Dsu {
    parent: Vec<u32>,
}

impl Dsu {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n as u32).collect(),
        }
    }
    fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let p = self.parent[x as usize];
            self.parent[x as usize] = self.parent[p as usize];
            x = p;
        }
        x
    }
    fn union(&mut self, a: u32, b: u32) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            // Keep the smaller index as root so labels do not depend on visiting order.
            if ra < rb {
                self.parent[rb as usize] = ra;
            } else {
                self.parent[ra as usize] = rb;
            }
        }
    }
}

/// How grid points connect into components.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connectivity {
    /// Faces only (outside space, as the surface sees it).
    Six,
    /// Faces and edges (solid, as the surface joins it).
    Eighteen,
    /// Faces, edges and corners.
    TwentySix,
}

/// Connected components of the set (or clear) bits.
pub struct Components {
    pub runs: Vec<Run>,
    pub starts: Vec<u32>,
    /// Component label of each run (0..count), ordered by first run.
    pub label: Vec<u32>,
    pub count: usize,
    /// Number of grid points in each component.
    pub size: Vec<u64>,
    /// Whether the component touches the grid's border.
    pub touches_border: Vec<bool>,
}

impl Components {
    /// The component label at grid point `(i, j, k)`, if it is in the set.
    pub fn label_at(&self, ny: usize, i: usize, j: usize, k: usize) -> Option<u32> {
        let col = i * ny + j;
        let (s, e) = (self.starts[col] as usize, self.starts[col + 1] as usize);
        let slice = &self.runs[s..e];
        // Binary search on k1.
        let pos = slice.partition_point(|r| (r.k1 as usize) < k);
        if pos < slice.len() && (slice[pos].k0 as usize) <= k {
            Some(self.label[s + pos])
        } else {
            None
        }
    }
}

pub fn components(bits: &BitGrid, want: bool, conn: Connectivity) -> Components {
    let (nx, ny, nz) = (bits.n[0], bits.n[1], bits.n[2]);
    let (runs, starts) = runs_of(bits, want);
    let mut dsu = Dsu::new(runs.len());
    let link = |dsu: &mut Dsu, ca: usize, cb: usize, slack: u32| {
        let (sa, ea) = (starts[ca] as usize, starts[ca + 1] as usize);
        let (sb, eb) = (starts[cb] as usize, starts[cb + 1] as usize);
        let (mut a, mut b) = (sa, sb);
        while a < ea && b < eb {
            let ra = runs[a];
            let rb = runs[b];
            // Overlap with `slack` cells of reach along z.
            let lo_a = ra.k0.saturating_sub(slack);
            let hi_a = ra.k1 + slack;
            if rb.k1 >= lo_a && rb.k0 <= hi_a {
                dsu.union(a as u32, b as u32);
            }
            if hi_a < rb.k1 {
                a += 1;
            } else {
                b += 1;
            }
        }
    };
    let face_slack = match conn {
        Connectivity::Six => 0,
        _ => 1,
    };
    for i in 0..nx {
        for j in 0..ny {
            let c = i * ny + j;
            if i + 1 < nx {
                link(&mut dsu, c, (i + 1) * ny + j, face_slack);
            }
            if j + 1 < ny {
                link(&mut dsu, c, i * ny + j + 1, face_slack);
            }
            if conn != Connectivity::Six && i + 1 < nx {
                let diag_slack = if conn == Connectivity::TwentySix { 1 } else { 0 };
                if j + 1 < ny {
                    link(&mut dsu, c, (i + 1) * ny + j + 1, diag_slack);
                }
                if j > 0 {
                    link(&mut dsu, c, (i + 1) * ny + j - 1, diag_slack);
                }
            }
        }
    }
    let mut label = vec![u32::MAX; runs.len()];
    let mut root_label: Vec<u32> = vec![u32::MAX; runs.len()];
    let mut count = 0usize;
    let mut size: Vec<u64> = Vec::new();
    let mut touches: Vec<bool> = Vec::new();
    for r in 0..runs.len() {
        let root = dsu.find(r as u32) as usize;
        if root_label[root] == u32::MAX {
            root_label[root] = count as u32;
            count += 1;
            size.push(0);
            touches.push(false);
        }
        let l = root_label[root];
        label[r] = l;
        let run = runs[r];
        size[l as usize] += (run.k1 - run.k0 + 1) as u64;
        let i = run.col as usize / ny;
        let j = run.col as usize % ny;
        if i == 0 || j == 0 || i + 1 == nx || j + 1 == ny || run.k0 == 0 || run.k1 as usize + 1 == nz {
            touches[l as usize] = true;
        }
    }
    Components {
        runs,
        starts,
        label,
        count,
        size,
        touches_border: touches,
    }
}

/// Exact squared Euclidean distance (in cells²) from every set grid point to the nearest clear
/// grid point (Felzenszwalb and Huttenlocher's separable transform). Clear points get 0.
pub fn distance_transform_sq(bits: &BitGrid) -> Vec<f32> {
    let (nx, ny, nz) = (bits.n[0], bits.n[1], bits.n[2]);
    let inf = 1.0e20_f64;
    let idx = |i: usize, j: usize, k: usize| (i * ny + j) * nz + k;
    let mut d: Vec<f64> = vec![0.0; nx * ny * nz];
    for i in 0..nx {
        for j in 0..ny {
            for k in 0..nz {
                d[idx(i, j, k)] = if bits.get(i, j, k) { inf } else { 0.0 };
            }
        }
    }
    let maxn = nx.max(ny).max(nz);
    let mut f = vec![0.0f64; maxn];
    let mut out = vec![0.0f64; maxn];
    let mut v = vec![0usize; maxn];
    let mut z = vec![0.0f64; maxn + 1];
    let mut pass = |d: &mut Vec<f64>, len: usize, get: &dyn Fn(usize) -> usize| {
        for q in 0..len {
            f[q] = d[get(q)];
        }
        edt_1d(&f[..len], &mut out[..len], &mut v, &mut z);
        for q in 0..len {
            d[get(q)] = out[q];
        }
    };
    for i in 0..nx {
        for j in 0..ny {
            pass(&mut d, nz, &|k| idx(i, j, k));
        }
    }
    for i in 0..nx {
        for k in 0..nz {
            pass(&mut d, ny, &|j| idx(i, j, k));
        }
    }
    for j in 0..ny {
        for k in 0..nz {
            pass(&mut d, nx, &|i| idx(i, j, k));
        }
    }
    d.into_iter().map(|x| x.min(1.0e18) as f32).collect()
}

fn edt_1d(f: &[f64], out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let inf = f64::INFINITY;
    let mut k = 0usize;
    v[0] = 0;
    z[0] = -inf;
    z[1] = inf;
    for q in 1..n {
        loop {
            let p = v[k];
            let s = ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2.0 * q as f64 - 2.0 * p as f64);
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                // k == 0: replace
                v[0] = q;
                z[0] = -inf;
                z[1] = inf;
                break;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = inf;
            break;
        }
    }
    k = 0;
    for q in 0..n {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let p = v[k];
        let dq = q as f64 - p as f64;
        out[q] = dq * dq + f[p];
    }
}
