//! Slice 29c: a small bounding-volume tree over boxes, for the boolean's triangle pairs and the
//! rays that find a surface for drilling and lettering.

#[derive(Debug, Clone)]
struct Node {
    lo: [f64; 3],
    hi: [f64; 3],
    /// Children for inner nodes (`count == 0`), or the range of `idx` for leaves.
    a: u32,
    b: u32,
    count: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Bvh {
    nodes: Vec<Node>,
    idx: Vec<u32>,
}

type Bx = ([f64; 3], [f64; 3]);

fn union(a: Bx, b: Bx) -> Bx {
    (
        [a.0[0].min(b.0[0]), a.0[1].min(b.0[1]), a.0[2].min(b.0[2])],
        [a.1[0].max(b.1[0]), a.1[1].max(b.1[1]), a.1[2].max(b.1[2])],
    )
}

impl Bvh {
    pub fn build(boxes: &[Bx]) -> Self {
        let mut t = Bvh { nodes: Vec::new(), idx: (0..boxes.len() as u32).collect() };
        if !boxes.is_empty() {
            let n = boxes.len();
            t.split(boxes, 0, n);
        }
        t
    }

    fn split(&mut self, boxes: &[Bx], start: usize, end: usize) -> u32 {
        let mut bb = boxes[self.idx[start] as usize];
        for k in start + 1..end {
            bb = union(bb, boxes[self.idx[k] as usize]);
        }
        let me = self.nodes.len() as u32;
        self.nodes.push(Node { lo: bb.0, hi: bb.1, a: start as u32, b: 0, count: (end - start) as u32 });
        if end - start <= 4 {
            return me;
        }
        let ext = [bb.1[0] - bb.0[0], bb.1[1] - bb.0[1], bb.1[2] - bb.0[2]];
        let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] {
            0
        } else if ext[1] >= ext[2] {
            1
        } else {
            2
        };
        let c = |i: u32| boxes[i as usize].0[axis] + boxes[i as usize].1[axis];
        self.idx[start..end].sort_by(|&x, &y| c(x).partial_cmp(&c(y)).unwrap_or(std::cmp::Ordering::Equal).then(x.cmp(&y)));
        let mid = (start + end) / 2;
        let l = self.split(boxes, start, mid);
        let r = self.split(boxes, mid, end);
        let node = &mut self.nodes[me as usize];
        node.a = l;
        node.b = r;
        node.count = 0;
        me
    }

    /// Indices of every box that overlaps `[lo, hi]`, in tree order.
    pub fn query(&self, lo: [f64; 3], hi: [f64; 3], out: &mut Vec<u32>) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0u32];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni as usize];
            if n.lo[0] > hi[0] || n.hi[0] < lo[0] || n.lo[1] > hi[1] || n.hi[1] < lo[1] || n.lo[2] > hi[2] || n.hi[2] < lo[2] {
                continue;
            }
            if n.count > 0 {
                out.extend_from_slice(&self.idx[n.a as usize..(n.a + n.count) as usize]);
            } else {
                stack.push(n.b);
                stack.push(n.a);
            }
        }
    }

    /// Indices of every box the ray `o + t·d` (t in `[0, tmax]`) passes through.
    pub fn ray(&self, o: [f64; 3], d: [f64; 3], tmax: f64, out: &mut Vec<u32>) {
        if self.nodes.is_empty() {
            return;
        }
        let inv = [1.0 / d[0], 1.0 / d[1], 1.0 / d[2]];
        let mut stack = vec![0u32];
        while let Some(ni) = stack.pop() {
            let n = &self.nodes[ni as usize];
            let mut t0 = 0.0f64;
            let mut t1 = tmax;
            let mut hit = true;
            for k in 0..3 {
                if d[k] == 0.0 {
                    if o[k] < n.lo[k] || o[k] > n.hi[k] {
                        hit = false;
                        break;
                    }
                    continue;
                }
                let mut a = (n.lo[k] - o[k]) * inv[k];
                let mut b = (n.hi[k] - o[k]) * inv[k];
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
                t0 = t0.max(a);
                t1 = t1.min(b);
                if t0 > t1 {
                    hit = false;
                    break;
                }
            }
            if !hit {
                continue;
            }
            if n.count > 0 {
                out.extend_from_slice(&self.idx[n.a as usize..(n.a + n.count) as usize]);
            } else {
                stack.push(n.b);
                stack.push(n.a);
            }
        }
    }
}
