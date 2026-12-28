use std::collections::HashSet;
use std::f64::consts::PI;

use font8x8::{UnicodeFonts, BASIC_FONTS};

use crate::checks::{CheckOutput, ReportIssue};
use crate::material::BaseMaterial;
use crate::math::{round4, Aabb, Color, DetRng, RigidTransform, Vec3};
use crate::render::RenderedImage;
use crate::scene::{ChipRole, PartMesh, SceneMesh, Triangle};
use crate::settle::{
    min_mesh_distance_bounded, resolve_self_collision_particles, triangles_strictly_intersect,
    ClothPatternData, ColliderBvh, ColliderTri, PatternCell, PatternPin, PatternSeam, PatternTear,
    SoftKind, SoftMeshMeta, SOFT_CONTACT_TOL_M,
};

/// Edge identifier on a rectangular cloth pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClothEdge {
    Top,
    Bottom,
    Left,
    Right,
}

impl ClothEdge {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "top" => Ok(Self::Top),
            "bottom" => Ok(Self::Bottom),
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            _ => Err(format!(
                "edge: invalid value {raw:?}; expected 'top', 'bottom', 'left', or 'right'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// Corner identifier on a rectangular cloth pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClothCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl ClothCorner {
    pub fn parse(raw: &str) -> Option<Self> {
        let norm = raw.trim().to_ascii_lowercase().replace('-', "_").replace(' ', "_");
        match norm.as_str() {
            "top_left" | "left_top" => Some(Self::TopLeft),
            "top_right" | "right_top" => Some(Self::TopRight),
            "bottom_left" | "left_bottom" => Some(Self::BottomLeft),
            "bottom_right" | "right_bottom" => Some(Self::BottomRight),
            _ => None,
        }
    }
}

/// Pin specification on a cloth.
#[derive(Debug, Clone, PartialEq)]
pub enum ClothPinSpec {
    Edge {
        edge: ClothEdge,
        /// Optional world target to gather/pin this edge to.
        target: Option<Vec3>,
    },
    Corner {
        corner: ClothCorner,
        target: Option<Vec3>,
    },
    PointUv {
        /// Normalized `[0, 1]` across pattern width.
        u: f64,
        /// Normalized `[0, 1]` down pattern height.
        v: f64,
        target: Option<Vec3>,
        is_ring: bool,
    },
}

/// Attachment along a rod/bar via `cloth.pin_to(target, along=..., every=...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct PinToSpec {
    pub along: ClothEdge,
    pub every: Option<f64>,
    pub count: Option<usize>,
    pub target_start: Vec3,
    pub target_end: Vec3,
    pub target_center: Vec3,
    pub target_radius: f64,
    pub target_name: String,
    pub target_tris: Vec<ColliderTri>,
}

/// Tear specification on a cloth pattern.
#[derive(Debug, Clone, PartialEq)]
pub struct TearSpec {
    /// Normalized `(u, v)` in `[0, 1]^2`.
    pub at: [f64; 2],
    /// Approximate diameter/length in metres.
    pub size: f64,
    pub seed: i64,
}

/// Fray specification along an edge of a cloth.
#[derive(Debug, Clone, PartialEq)]
pub struct FraySpec {
    pub edge: ClothEdge,
    pub depth: f64,
    pub seed: i64,
}

/// Decorative cut shape along a cloth edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutEdgeShape {
    Tails,
    Point,
    Scallop,
    Battlement,
}

impl CutEdgeShape {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "tails" | "tail" | "swallowtail" | "notched" => Ok(Self::Tails),
            "point" | "pointed" | "v" => Ok(Self::Point),
            "scallop" | "scalloped" => Ok(Self::Scallop),
            "battlement" | "crenellated" | "tabs" => Ok(Self::Battlement),
            _ => Err(format!(
                "shape: invalid cut_edge shape {raw:?}; expected 'tails', 'point', 'scallop', or 'battlement'"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tails => "tails",
            Self::Point => "point",
            Self::Scallop => "scallop",
            Self::Battlement => "battlement",
        }
    }
}

/// Cut-edge specification on a cloth.
#[derive(Debug, Clone, PartialEq)]
pub struct CutEdgeSpec {
    pub edge: ClothEdge,
    pub shape: CutEdgeShape,
    pub count: usize,
    pub depth: Option<f64>,
}

/// Settled grid state cached inside `ClothSpec` once `.settle(...)` runs.
#[derive(Debug, Clone, PartialEq)]
pub struct SettledClothState {
    pub cols: usize,
    pub rows: usize,
    /// Settled 3D grid vertex positions (`(cols + 1) * (rows + 1)`).
    pub positions: Vec<Vec3>,
    /// Pattern UV coordinates in metres for every grid vertex (`(cols + 1) * (rows + 1)`).
    pub uv_m: Vec<[f64; 2]>,
    /// Active quad flags (`cols * rows`).
    pub active_quads: Vec<bool>,
    pub pins: Vec<PatternPin>,
    pub tears: Vec<PatternTear>,
    pub stiffness: f64,
    pub settled: bool,
    pub steps_run: usize,
    pub final_max_move_m: f64,
    pub max_stretch_ratio: f64,
    pub expects_rest: bool,
}

/// Complete immutable specification of a cloth part (`mw.cloth(...)`).
#[derive(Debug, Clone, PartialEq)]
pub struct ClothSpec {
    pub width: f64,
    pub height: f64,
    pub thickness: f64,
    pub density: f64,
    pub seed: i64,
    pub pins: Vec<ClothPinSpec>,
    pub pin_to_ops: Vec<PinToSpec>,
    pub colliders: Vec<ColliderTri>,
    pub collider_names: Vec<String>,
    pub tears: Vec<TearSpec>,
    pub frays: Vec<FraySpec>,
    pub cut_edges: Vec<CutEdgeSpec>,
    pub settled: Option<SettledClothState>,
}

impl ClothSpec {
    pub fn new(
        width: f64,
        height: f64,
        thickness: f64,
        density: f64,
        seed: i64,
    ) -> Result<Self, String> {
        if !width.is_finite() || width <= 0.01 {
            return Err(format!("width: invalid value {width}; must be > 0.01 m"));
        }
        if !height.is_finite() || height <= 0.01 {
            return Err(format!("height: invalid value {height}; must be > 0.01 m"));
        }
        if !thickness.is_finite() || thickness <= 0.0 {
            return Err(format!("thickness: invalid value {thickness}; must be > 0"));
        }
        if !density.is_finite() || density <= 0.005 {
            return Err(format!("density: invalid value {density}; must be > 0.005 m"));
        }
        Ok(Self {
            width,
            height,
            thickness,
            density,
            seed,
            pins: Vec::new(),
            pin_to_ops: Vec::new(),
            colliders: Vec::new(),
            collider_names: Vec::new(),
            tears: Vec::new(),
            frays: Vec::new(),
            cut_edges: Vec::new(),
            settled: None,
        })
    }

    pub fn grid_dims(&self) -> (usize, usize) {
        let cols = (self.width / self.density).round().clamp(4.0, 96.0) as usize;
        let rows = (self.height / self.density).round().clamp(4.0, 96.0) as usize;
        (cols, rows)
    }

    /// Resolve stiffness from a preset name (`silk`, `linen`, `cloth`, `wool`, `canvas`, `burlap`, `leather`)
    /// or return an error for unknown names.
    pub fn parse_stiffness_preset(name: &str) -> Result<f64, String> {
        let norm = name.trim().to_ascii_lowercase();
        if let Ok(base) = BaseMaterial::parse(&norm) {
            if let Some(stiff) = base.cloth_stiffness_preset() {
                return Ok(stiff);
            }
        }
        Err(format!(
            "stiffness: unknown material preset {name:?}; valid presets are 'silk', 'linen', 'cloth', 'wool', 'canvas', 'burlap', 'leather' (or a float in [0.0, 1.0])"
        ))
    }

    /// Re-apply tears, frays, and cut edges to an already-settled cloth state (so calling
    /// `.tear()`, `.fray()`, or `.cut_edge()` after `.settle()` works seamlessly!).
    pub fn refresh_post_settle_modifications(&mut self) {
        let Some(ref mut state) = self.settled else {
            return;
        };
        let cols = state.cols;
        let rows = state.rows;
        let mut active_quads = vec![true; cols * rows];
        let mut uv_m = build_initial_uv_grid(self.width, self.height, cols, rows);

        // Apply cut_edges to active mask and snap boundary vertices along existing settled columns/rows.
        let orig_pos = state.positions.clone();
        let orig_uv = state.uv_m.clone();
        apply_cut_edges_to_grid(
            self.width,
            self.height,
            cols,
            rows,
            &self.cut_edges,
            &mut active_quads,
            &mut uv_m,
            Some((&orig_pos, &orig_uv, &mut state.positions)),
        );
        apply_frays_to_grid(
            self.width,
            self.height,
            cols,
            rows,
            &self.frays,
            &mut active_quads,
            &mut uv_m,
            Some((&orig_pos, &orig_uv, &mut state.positions)),
        );
        let pattern_tears = apply_tears_to_grid(
            self.width,
            self.height,
            cols,
            rows,
            &self.tears,
            &mut active_quads,
        );
        state.active_quads = active_quads;
        state.uv_m = uv_m;
        state.tears = pattern_tears;
    }

    /// Run deterministic PBD cloth simulation in world space (consuming `part_transform`) and
    /// return the new settled `ClothSpec` (caller resets `Part.transform` to `IDENTITY`).
    pub fn simulate(
        &self,
        part_transform: RigidTransform,
        gravity: f64,
        stiffness: f64,
        wind: Vec3,
        steps_opt: Option<usize>,
        floor_y: Option<f64>,
    ) -> Result<Self, String> {
        if !gravity.is_finite() {
            return Err(format!("gravity: invalid value {gravity}; must be finite"));
        }
        if !stiffness.is_finite() || !(0.0..=1.0).contains(&stiffness) {
            return Err(format!(
                "stiffness: invalid value {stiffness}; must be in [0.0, 1.0]"
            ));
        }

        let (cols, rows) = self.grid_dims();
        let stride = cols + 1;
        let n_verts = stride * (rows + 1);

        let mut uv_m = build_initial_uv_grid(self.width, self.height, cols, rows);
        let mut pos = Vec::with_capacity(n_verts);
        for r in 0..=rows {
            for c in 0..=cols {
                let u_n = (c as f64) / (cols as f64);
                let v_n = (r as f64) / (rows as f64);
                let local = Vec3::new(
                    (u_n - 0.5) * self.width,
                    (0.5 - v_n) * self.height,
                    0.0,
                );
                pos.push(part_transform.transform_point(local));
            }
        }

        // Apply cut_edges, frays, and tears before settling so the cloth physically drapes with them!
        let mut active_quads = vec![true; cols * rows];
        apply_cut_edges_to_grid(
            self.width,
            self.height,
            cols,
            rows,
            &self.cut_edges,
            &mut active_quads,
            &mut uv_m,
            None,
        );
        apply_frays_to_grid(
            self.width,
            self.height,
            cols,
            rows,
            &self.frays,
            &mut active_quads,
            &mut uv_m,
            None,
        );
        let pattern_tears = apply_tears_to_grid(
            self.width,
            self.height,
            cols,
            rows,
            &self.tears,
            &mut active_quads,
        );

        // Recompute initial 3D positions from modified `uv_m` so cut/frayed vertices start in place.
        for i in 0..n_verts {
            let u_n = uv_m[i][0] / self.width;
            let v_n = uv_m[i][1] / self.height;
            let local = Vec3::new(
                (u_n - 0.5) * self.width,
                (0.5 - v_n) * self.height,
                0.0,
            );
            pos[i] = part_transform.transform_point(local);
        }

        // Mark active vertices (belonging to at least one active quad).
        let mut active_vert = vec![false; n_verts];
        for r in 0..rows {
            for c in 0..cols {
                if active_quads[r * cols + c] {
                    active_vert[r * stride + c] = true;
                    active_vert[r * stride + c + 1] = true;
                    active_vert[(r + 1) * stride + c] = true;
                    active_vert[(r + 1) * stride + c + 1] = true;
                }
            }
        }

        // Build pinned vertex mask & target positions.
        let mut pinned = vec![false; n_verts];
        let mut pin_targets = pos.clone();
        let mut pattern_pins: Vec<PatternPin> = Vec::new();
        let mut pin_seen: HashSet<usize> = HashSet::new();

        // First process `pin_to_ops` (may translate initial cloth cleanly to hang from the rod).
        let mut all_colliders = self.colliders.clone();
        for op in &self.pin_to_ops {
            all_colliders.extend(op.target_tris.iter().cloned());
            let edge_indices = edge_vertex_indices(op.along, cols, rows);
            if edge_indices.is_empty() {
                continue;
            }
            let edge_len_m = match op.along {
                ClothEdge::Top | ClothEdge::Bottom => self.width,
                ClothEdge::Left | ClothEdge::Right => self.height,
            };
            // Determine which vertices along the edge get rings/loops.
            let chosen_positions: Vec<usize> = if let Some(cnt) = op.count {
                let k = cnt.max(2).min(edge_indices.len());
                (0..k)
                    .map(|i| ((i * (edge_indices.len() - 1)) as f64 / ((k - 1) as f64)).round() as usize)
                    .collect()
            } else if let Some(ev) = op.every {
                let k = ((edge_len_m / ev.max(0.01)).round() as usize + 1)
                    .max(2)
                    .min(edge_indices.len());
                (0..k)
                    .map(|i| ((i * (edge_indices.len() - 1)) as f64 / ((k - 1) as f64)).round() as usize)
                    .collect()
            } else {
                (0..edge_indices.len()).collect()
            };

            // Map cloth edge onto target rod segment, centered on rod, preserving cloth edge width
            // (clamped to rod span so cloth gathers naturally if rod is shorter than cloth).
            let rod_vec = op.target_end.sub(op.target_start);
            let rod_len = rod_vec.length();
            let rod_dir = if rod_len > 1e-6 {
                rod_vec.scale(1.0 / rod_len)
            } else {
                Vec3::new(1.0, 0.0, 0.0)
            };
            let span = edge_len_m.min(rod_len.max(0.02));
            let line_start = op.target_center.sub(rod_dir.scale(0.5 * span));
            let line_end = op.target_center.add(rod_dir.scale(0.5 * span));
            // Attach just below rod for top-hanging cloth, or centered on bar for side spreader bars
            let attach_offset = match op.along {
                ClothEdge::Top => Vec3::new(0.0, -(op.target_radius + self.thickness * 0.55), 0.0),
                ClothEdge::Bottom => Vec3::new(0.0, op.target_radius + self.thickness * 0.55, 0.0),
                ClothEdge::Left | ClothEdge::Right => Vec3::ZERO,
            };

            // Rigidly align initial cloth position to the rod midpoint only for single top-rod hangs
            if self.pin_to_ops.len() == 1 && matches!(op.along, ClothEdge::Top | ClothEdge::Bottom) {
                let mid_vi = edge_indices[edge_indices.len() / 2];
                let target_mid = op.target_center.add(attach_offset);
                let shift = target_mid.sub(pos[mid_vi]);
                if shift.length() > 0.005 {
                    for p in &mut pos {
                        *p = p.add(shift);
                    }
                    for p in &mut pin_targets {
                        *p = p.add(shift);
                    }
                }
            }

            // Align rod direction sign with current cloth edge direction so we never twist 180 deg!
            let cur_edge_dir = pos[*edge_indices.last().unwrap()].sub(pos[edge_indices[0]]);
            let (ls, le) = if cur_edge_dir.dot(rod_dir) >= 0.0 {
                (line_start, line_end)
            } else {
                (line_end, line_start)
            };

            let denom = (edge_indices.len() - 1).max(1) as f64;
            for ei in chosen_positions {
                let vi = edge_indices[ei];
                let frac = (ei as f64) / denom;
                let tpos = ls.add(le.sub(ls).scale(frac)).add(attach_offset);
                pinned[vi] = true;
                pin_targets[vi] = tpos;
                pos[vi] = tpos;
                if pin_seen.insert(vi) {
                    pattern_pins.push(PatternPin {
                        u_m: uv_m[vi][0],
                        v_m: uv_m[vi][1],
                        is_ring: true,
                    });
                }
            }
        }

        // Process explicit `pin(...)` operations.
        for pin_op in &self.pins {
            match pin_op {
                ClothPinSpec::Edge { edge, target } => {
                    let indices = edge_vertex_indices(*edge, cols, rows);
                    let m = indices.len();
                    for (k, &vi) in indices.iter().enumerate() {
                        if !active_vert[vi] {
                            continue;
                        }
                        pinned[vi] = true;
                        if let Some(tp) = *target {
                            // Gather edge neatly around `tp` (tiny spread avoids degenerate zero-area triangles)
                            let f = if m > 1 {
                                (k as f64) / ((m - 1) as f64) - 0.5
                            } else {
                                0.0
                            };
                            let spread_dir = match edge {
                                ClothEdge::Top | ClothEdge::Bottom => Vec3::new(1.0, 0.0, 0.0),
                                ClothEdge::Left | ClothEdge::Right => Vec3::new(0.0, 0.0, 1.0),
                            };
                            let gather_pt = tp.add(spread_dir.scale(f * 0.03));
                            pin_targets[vi] = gather_pt;
                            pos[vi] = gather_pt;
                        } else {
                            pin_targets[vi] = pos[vi];
                        }
                        if pin_seen.insert(vi) {
                            pattern_pins.push(PatternPin {
                                u_m: uv_m[vi][0],
                                v_m: uv_m[vi][1],
                                is_ring: false,
                            });
                        }
                    }
                }
                ClothPinSpec::Corner { corner, target } => {
                    let vi = corner_vertex_index(*corner, cols, rows);
                    pinned[vi] = true;
                    if let Some(tp) = *target {
                        pin_targets[vi] = tp;
                        pos[vi] = tp;
                    } else {
                        pin_targets[vi] = pos[vi];
                    }
                    if pin_seen.insert(vi) {
                        pattern_pins.push(PatternPin {
                            u_m: uv_m[vi][0],
                            v_m: uv_m[vi][1],
                            is_ring: false,
                        });
                    }
                }
                ClothPinSpec::PointUv { u, v, target, is_ring } => {
                    let c = (u.clamp(0.0, 1.0) * (cols as f64)).round() as usize;
                    let r = (v.clamp(0.0, 1.0) * (rows as f64)).round() as usize;
                    let vi = r * stride + c;
                    pinned[vi] = true;
                    if let Some(tp) = *target {
                        pin_targets[vi] = tp;
                        pos[vi] = tp;
                    } else {
                        pin_targets[vi] = pos[vi];
                    }
                    if pin_seen.insert(vi) {
                        pattern_pins.push(PatternPin {
                            u_m: uv_m[vi][0],
                            v_m: uv_m[vi][1],
                            is_ring: *is_ring,
                        });
                    }
                }
            }
        }

        // Tiny deterministic symmetry-breaking perturbation so perfectly vertical/horizontal cloth
        // naturally develops organic drape folds instead of balancing on an unstable razor plane.
        let mut rng = DetRng::new(self.seed ^ 0x1107_45E7_i64);
        let sheet_normal = part_transform.transform_normal(Vec3::new(0.0, 0.0, 1.0));
        let perturb_amp = (self.density * 0.045).clamp(0.0006, 0.0028);
        for r in 0..=rows {
            for c in 0..=cols {
                let vi = r * stride + c;
                if !active_vert[vi] || pinned[vi] {
                    continue;
                }
                let u_n = (c as f64) / (cols as f64);
                let v_n = (r as f64) / (rows as f64);
                // Smooth low-frequency fold seed + micro-jitter
                let wave = ((u_n * 3.0 * PI + rng.uniform(-0.15, 0.15)).sin() * 0.55
                    + (u_n * 5.0 * PI + 0.7).cos() * 0.30
                    + rng.uniform(-0.25, 0.25))
                    * (0.3 + 0.7 * v_n);
                pos[vi] = pos[vi].add(sheet_normal.scale(wave * perturb_amp));
            }
        }

        // Build deterministic PBD constraints (structural, shear, 2-hop bending).
        let mut structural: Vec<ClothDistConstraint> = Vec::with_capacity(n_verts * 2);
        let mut shear: Vec<ClothDistConstraint> = Vec::with_capacity(n_verts * 2);
        let mut bend: Vec<ClothDistConstraint> = Vec::with_capacity(n_verts * 2);

        let uv_dist = |a: usize, b: usize| -> f64 {
            (uv_m[b][0] - uv_m[a][0]).hypot(uv_m[b][1] - uv_m[a][1])
        };

        // Structural edges from active quads (deduplicated deterministically via row/col loops)
        let mut h_edge = vec![false; (rows + 1) * cols];
        let mut v_edge = vec![false; rows * (cols + 1)];
        for r in 0..rows {
            for c in 0..cols {
                if !active_quads[r * cols + c] {
                    continue;
                }
                h_edge[r * cols + c] = true;
                h_edge[(r + 1) * cols + c] = true;
                v_edge[r * stride + c] = true;
                v_edge[r * stride + c + 1] = true;

                // Diagonal bias-shear constraints (woven cloth resists warp/weft stretch, shears gently on the bias so pleats form without UV distortion!)
                let i00 = r * stride + c;
                let i10 = r * stride + c + 1;
                let i01 = (r + 1) * stride + c;
                let i11 = (r + 1) * stride + c + 1;
                let shear_k = 0.36 + 0.28 * stiffness;
                shear.push(ClothDistConstraint {
                    a: i00,
                    b: i11,
                    rest: uv_dist(i00, i11),
                    k: shear_k,
                });
                shear.push(ClothDistConstraint {
                    a: i10,
                    b: i01,
                    rest: uv_dist(i10, i01),
                    k: shear_k,
                });
            }
        }

        for r in 0..=rows {
            for c in 0..cols {
                if h_edge[r * cols + c] {
                    let a = r * stride + c;
                    let b = a + 1;
                    structural.push(ClothDistConstraint {
                        a,
                        b,
                        rest: uv_dist(a, b),
                        k: 0.99,
                    });
                }
            }
        }
        for r in 0..rows {
            for c in 0..=cols {
                if v_edge[r * stride + c] {
                    let a = r * stride + c;
                    let b = (r + 1) * stride + c;
                    structural.push(ClothDistConstraint {
                        a,
                        b,
                        rest: uv_dist(a, b),
                        k: 0.99,
                    });
                }
            }
        }

        // 2-hop bending constraints: gentle resistance for silk/linen/cloth so overhangs hang vertically in soft folds;
        // stiffer presets (canvas/burlap/leather) hold broader, crisper creases.
        let bend_k = 0.008 + 0.18 * stiffness.powf(1.8);
        for r in 0..=rows {
            for c in 0..cols.saturating_sub(1) {
                if h_edge[r * cols + c] && h_edge[r * cols + c + 1] {
                    let a = r * stride + c;
                    let b = a + 2;
                    bend.push(ClothDistConstraint {
                        a,
                        b,
                        rest: uv_dist(a, b),
                        k: bend_k,
                    });
                }
            }
        }
        for r in 0..rows.saturating_sub(1) {
            for c in 0..=cols {
                if v_edge[r * stride + c] && v_edge[(r + 1) * stride + c] {
                    let a = r * stride + c;
                    let b = (r + 2) * stride + c;
                    bend.push(ClothDistConstraint {
                        a,
                        b,
                        rest: uv_dist(a, b),
                        k: bend_k,
                    });
                }
            }
        }

        let inv_mass: Vec<f64> = (0..n_verts)
            .map(|i| if !active_vert[i] || pinned[i] { 0.0 } else { 1.0 })
            .collect();
        let grid_coords: Vec<(i32, i32)> = (0..n_verts)
            .map(|i| ((i % stride) as i32, (i / stride) as i32))
            .collect();

        let bvh = ColliderBvh::build(all_colliders);
        let mut prev = pos.clone();

        // Slice 34: a given `steps` follows the auto schedule (crate::soft_schedule).
        let auto_len = crate::soft_schedule::auto_len(SoftKind::Cloth);
        let max_steps = crate::soft_schedule::max_steps(steps_opt, auto_len);
        let dt = 1.0 / 60.0_f64;
        let dt2 = dt * dt;
        let g_acc = Vec3::new(0.0, -9.81 * gravity, 0.0);
        let margin = (self.thickness * 0.80 + 0.008).max(0.0105);
        let self_min_sep = (self.thickness * 1.6).max(0.0065).min(self.density * 0.85);
        let rest_thresh = 0.00055_f64; // 0.55 mm/step

        // 14 structural PBD iterations keep woven cloth nearly inextensible (< 8% stretch) even over rims/spans.
        let sub_iters: usize = 14;
        let bvh_center = bvh.root_aabb().map(|a| a.center()).unwrap_or(Vec3::ZERO);
        let mut top_contact = vec![false; n_verts];
        let mut side_contact = vec![false; n_verts];
        let mut steps_run = 0_usize;
        let mut final_max_move = 0.0_f64;
        let mut came_to_rest = false;

        let wind_mag = wind.length();

        for step in 0..max_steps {
            steps_run = step + 1;
            let step_start = pos.clone();
            let phase = crate::soft_schedule::phase(step, steps_opt, auto_len);
            // Keep light air damping during the active fall/swing phase (steps 0..105) so overhanging
            // corners swing all the way down into vertical folds before progressive damping brings them to rest.
            let damping = if phase > 155 {
                0.55
            } else if phase > 105 {
                0.78
            } else {
                0.93
            };
            for c in &mut top_contact {
                *c = false;
            }
            for c in &mut side_contact {
                *c = false;
            }

            // 1. Verlet integration (gravity + optional aerodynamic wind flutter)
            let wind_pulse = if wind_mag > 1e-6 {
                0.85 + 0.25 * ((step as f64) * 0.11).sin()
            } else {
                0.0
            };
            for i in 0..n_verts {
                if inv_mass[i] == 0.0 {
                    if pinned[i] {
                        pos[i] = pin_targets[i];
                        prev[i] = pin_targets[i];
                    }
                    continue;
                }
                let vel = pos[i].sub(prev[i]).scale(damping);
                prev[i] = pos[i];
                let mut acc = g_acc;
                if wind_mag > 1e-6 {
                    // Spatial phase across cloth so wind creates flowing ripples instead of uniform shift
                    let ph = uv_m[i][0] * 3.5 + uv_m[i][1] * 2.2;
                    let w_scale = wind_pulse * (0.75 + 0.35 * ph.sin());
                    acc = acc.add(wind.scale(w_scale));
                }
                // Cap step velocity so cloth never explodes or tunnels through thin tabletops
                let mut next = pos[i].add(vel).add(acc.scale(dt2));
                let step_d = next.sub(pos[i]);
                let step_len = step_d.length();
                let max_step_d = (self.density * 0.40).clamp(0.014, 0.022);
                if step_len > max_step_d {
                    next = pos[i].add(step_d.scale(max_step_d / step_len));
                }
                pos[i] = next;
            }

            // 2. PBD Constraint Projection (symmetric forward/backward sweep per step; never mutate `prev` inside loop)
            for iter in 0..sub_iters {
                let reverse = (iter & 1) == 1;
                project_dist_constraints(&mut pos, &inv_mass, &structural, reverse);
                // Run bend ONCE per step and bias-shear TWICE per step so soft fabrics hang straight down
                // in vertical pleats without stiff-card flaring or excessive diagonal UV shear.
                if iter == 0 {
                    project_dist_constraints(&mut pos, &inv_mass, &bend, false);
                } else if iter == 1 || iter == 7 {
                    project_dist_constraints(&mut pos, &inv_mass, &shear, iter == 1);
                }

                // Mid-loop edge/diagonal midpoint pushout so remaining structural passes restore rest lengths cleanly
                if iter == 5 && !bvh.is_empty() {
                    for c in structural.iter().chain(shear.iter()) {
                        let w_sum = inv_mass[c.a] + inv_mass[c.b];
                        if w_sum <= 0.0 {
                            continue;
                        }
                        let mid = pos[c.a].add(pos[c.b]).scale(0.5);
                        let prev_mid = prev[c.a].add(prev[c.b]).scale(0.5);
                        let back = prev_mid.sub(mid);
                        let prefer_n = if back.length() > 1e-6 {
                            let bn = back.normalize();
                            if bn.y < -0.25 {
                                Vec3::new(mid.x - bvh_center.x, 0.45, mid.z - bvh_center.z).normalize()
                            } else {
                                bn
                            }
                        } else {
                            Vec3::new(mid.x - bvh_center.x, 0.45, mid.z - bvh_center.z).normalize()
                        };
                        if let Some(raw_push) = bvh.point_pushout_aligned(mid, margin, prefer_n) {
                            let plen = raw_push.length();
                            let push_cap = if phase > 145 {
                                0.0015
                            } else if phase > 115 {
                                0.005
                            } else {
                                0.010
                            };
                            let push = if plen > push_cap {
                                raw_push.scale(push_cap / plen)
                            } else {
                                raw_push
                            };
                            if inv_mass[c.a] > 0.0 {
                                pos[c.a] = pos[c.a].add(push.scale(inv_mass[c.a] / w_sum));
                                side_contact[c.a] = true;
                            }
                            if inv_mass[c.b] > 0.0 {
                                pos[c.b] = pos[c.b].add(push.scale(inv_mass[c.b] / w_sum));
                                side_contact[c.b] = true;
                            }
                        }
                    }
                }

                // Floor & BVH collider projection on every 4th inner iteration + final iteration (updates `pos` only)
                if iter % 4 == 3 || iter + 1 == sub_iters {
                    for i in 0..n_verts {
                        if inv_mass[i] == 0.0 {
                            if pinned[i] {
                                pos[i] = pin_targets[i];
                            }
                            continue;
                        }
                        if let Some(fy) = floor_y {
                            let min_y = fy + self.thickness * 0.55;
                            if pos[i].y < min_y {
                                pos[i].y = min_y;
                                top_contact[i] = true;
                            }
                        }
                        if !bvh.is_empty() {
                            if let Some((resolved, nrm)) = bvh.resolve_point(prev[i], pos[i], margin) {
                                pos[i] = resolved;
                                if nrm.y > 0.65 {
                                    top_contact[i] = true;
                                } else {
                                    side_contact[i] = true;
                                }
                            }
                        }
                    }
                }
            }

            // 3. Apply cloth-on-surface contact friction ONCE per step after constraints converge:
            // high friction on flat upward-facing supports (keeps tablecloth centered), low sliding
            // friction on side rims during active fall so overhangs glide straight down, ramping up
            // late so settled folds come cleanly to rest!
            let side_fric = if phase > 135 { 0.72 } else { 0.10 };
            for i in 0..n_verts {
                if inv_mass[i] <= 0.0 {
                    continue;
                }
                if top_contact[i] {
                    prev[i] = prev[i].add(pos[i].sub(prev[i]).scale(0.70));
                } else if side_contact[i] {
                    prev[i] = prev[i].add(pos[i].sub(prev[i]).scale(side_fric));
                }
            }

            // 4. Deterministic spatial-hash self-collision (tapered gently in late settling so deep folds rest cleanly)
            let self_relax = if phase > 150 {
                0.08
            } else if phase > 115 {
                0.20
            } else {
                0.35
            };
            resolve_self_collision_particles(
                &mut pos,
                &inv_mass,
                &active_vert,
                Some(&grid_coords),
                self_min_sep,
                self_relax,
            );
            if floor_y.is_some() || !bvh.is_empty() {
                for i in 0..n_verts {
                    if inv_mass[i] == 0.0 {
                        if pinned[i] {
                            pos[i] = pin_targets[i];
                        }
                        continue;
                    }
                    if let Some(fy) = floor_y {
                        let min_y = fy + self.thickness * 0.55;
                        if pos[i].y < min_y {
                            pos[i].y = min_y;
                        }
                    }
                    if !bvh.is_empty() {
                        if let Some((resolved, _)) = bvh.resolve_point(prev[i], pos[i], margin) {
                            pos[i] = resolved;
                        }
                    }
                }
            }

            // Measure max movement on active vertices
            let mut max_mv = 0.0_f64;
            for i in 0..n_verts {
                if !active_vert[i] {
                    continue;
                }
                let mv = pos[i].sub(step_start[i]).length();
                if mv > max_mv {
                    max_mv = mv;
                }
            }
            final_max_move = max_mv;

            if phase >= 85 && max_mv < rest_thresh {
                came_to_rest = true;
                break;
            }
        }

        if steps_opt.is_some() && !came_to_rest {
            came_to_rest = final_max_move < rest_thresh * 3.0;
        }

        // Final crisp collider clearance pass for vertices, edges, and triangle centroids
        // (averaged per vertex so rim vertices shared by multiple triangles never overshoot).
        if !bvh.is_empty() {
            let bvh_center = bvh.root_aabb().map(|a| a.center()).unwrap_or(Vec3::ZERO);
            let mut push_acc = vec![Vec3::ZERO; n_verts];
            let mut push_cnt = vec![0_u32; n_verts];
            for _ in 0..6 {
                for v in &mut push_acc {
                    *v = Vec3::ZERO;
                }
                for c in &mut push_cnt {
                    *c = 0;
                }
                for r in 0..rows {
                    for c in 0..cols {
                        if !active_quads[r * cols + c] {
                            continue;
                        }
                        let i00 = r * stride + c;
                        let i10 = r * stride + c + 1;
                        let i01 = (r + 1) * stride + c;
                        let i11 = (r + 1) * stride + c + 1;
                        let pair = if ((r + c) & 1) == 0 {
                            [[i00, i01, i11], [i00, i11, i10]]
                        } else {
                            [[i00, i01, i10], [i10, i01, i11]]
                        };
                        for tri in pair {
                            let cent = pos[tri[0]]
                                .add(pos[tri[1]])
                                .add(pos[tri[2]])
                                .scale(1.0 / 3.0);
                            // Compute outward cloth face normal (aligned toward +Y or away from collider center)
                            let mut fnrm = pos[tri[1]]
                                .sub(pos[tri[0]])
                                .cross(pos[tri[2]].sub(pos[tri[0]]));
                            let flen = fnrm.length();
                            fnrm = if flen > 1e-12 {
                                fnrm.scale(1.0 / flen)
                            } else {
                                Vec3::new(0.0, 1.0, 0.0)
                            };
                            // Ensure prefer_n points to the side the cloth came from (never downward through a tabletop)
                            let prefer_n = if fnrm.y < -0.25 { fnrm.scale(-1.0) } else { fnrm };
                            if let Some(push) = bvh.point_pushout_aligned(cent, margin, prefer_n) {
                                // Keep tabletop vertices flat while pushing hanging rim vertices cleanly out around the corner.
                                let n_low = tri.iter().filter(|&&vi| inv_mass[vi] > 0.0 && pos[vi].y <= cent.y + 0.008).count();
                                let boost = if n_low > 0 { (3.0 / (n_low as f64)).min(2.2) } else { 1.0 };
                                for vi in tri {
                                    if inv_mass[vi] > 0.0 {
                                        let pv = if pos[vi].y > cent.y + 0.008 && push.y > 0.0 {
                                            Vec3::new(push.x, 0.0, push.z)
                                        } else {
                                            // Gently push hanging vertex radially clear of rim without flaring it outward
                                            let rad = Vec3::new(pos[vi].x - cent.x, 0.0, pos[vi].z - cent.z);
                                            let rlen = rad.length();
                                            let out_rad = if rlen > 1e-6 {
                                                rad.scale((push.length() * 0.22) / rlen)
                                            } else {
                                                Vec3::ZERO
                                            };
                                            push.scale(boost).add(out_rad)
                                        };
                                        push_acc[vi] = push_acc[vi].add(pv);
                                        push_cnt[vi] += 1;
                                    }
                                }
                            }
                        }
                    }
                }
                let rim_margin = margin + 0.0045;
                for c in structural.iter().chain(shear.iter()) {
                    for frac in [0.25_f64, 0.50, 0.75] {
                        let sample = pos[c.a].add(pos[c.b].sub(pos[c.a]).scale(frac));
                        let prefer_n = Vec3::new(sample.x - bvh_center.x, 0.35, sample.z - bvh_center.z).normalize();
                        if let Some(push) = bvh.point_pushout_aligned(sample, rim_margin, prefer_n) {
                            for vi in [c.a, c.b] {
                                if inv_mass[vi] > 0.0 {
                                    let mut pv = push;
                                    if pos[vi].y > sample.y + 0.008 && pv.y > 0.0 {
                                        pv.y = 0.0;
                                    }
                                    push_acc[vi] = push_acc[vi].add(pv);
                                    push_cnt[vi] += 1;
                                }
                            }
                        }
                    }
                }
                for i in 0..n_verts {
                    if push_cnt[i] > 0 {
                        let avg = push_acc[i].scale(1.0 / (push_cnt[i] as f64));
                        let len = avg.length();
                        let clamped = if len > 0.025 {
                            avg.scale(0.025 / len)
                        } else {
                            avg
                        };
                        pos[i] = pos[i].add(clamped);
                    }
                    if inv_mass[i] > 0.0 {
                        let prefer_n = Vec3::new(pos[i].x - bvh_center.x, 0.35, pos[i].z - bvh_center.z).normalize();
                        if let Some(push) = bvh.point_pushout_aligned(pos[i], margin, prefer_n) {
                            pos[i] = pos[i].add(push);
                        }
                    }
                }
                // Keep woven structural lengths intact after rim clearance
                for k in 0..4 {
                    project_dist_constraints(&mut pos, &inv_mass, &structural, (k & 1) == 1);
                }
                for i in 0..n_verts {
                    if inv_mass[i] > 0.0 {
                        let prefer_n = Vec3::new(pos[i].x - bvh_center.x, 0.35, pos[i].z - bvh_center.z).normalize();
                        if let Some(push) = bvh.point_pushout_aligned(pos[i], margin, prefer_n) {
                            pos[i] = pos[i].add(push);
                        }
                    }
                }
            }
        }

        // Compute maximum structural stretch ratio across active edges (for `cloth_stretched`).
        let mut max_stretch = 1.0_f64;
        for c in &structural {
            if c.rest > 1e-6 {
                let ratio = pos[c.b].sub(pos[c.a]).length() / c.rest;
                if ratio > max_stretch {
                    max_stretch = ratio;
                }
            }
        }

        let expects_rest = pattern_pins.is_empty() || !self.colliders.is_empty();

        let mut next = self.clone();
        next.settled = Some(SettledClothState {
            cols,
            rows,
            positions: pos,
            uv_m,
            active_quads,
            pins: pattern_pins,
            tears: pattern_tears,
            stiffness,
            settled: came_to_rest,
            steps_run,
            final_max_move_m: final_max_move,
            max_stretch_ratio: max_stretch,
            expects_rest,
        });
        Ok(next)
    }

    /// Build the closed watertight two-sided thickness shell + `SoftMeshMeta` (including `ClothPatternData`).
    pub fn build_shell_triangles(
        &self,
        part_color: &Color,
        color_idx: usize,
    ) -> (Vec<Triangle>, SoftMeshMeta) {
        let (cols, rows, pos, uv_m, active_quads, pins, tears, stiffness, settled_flag, steps_run, final_move, max_stretch, expects_rest) =
            if let Some(ref st) = self.settled {
                (
                    st.cols,
                    st.rows,
                    st.positions.clone(),
                    st.uv_m.clone(),
                    st.active_quads.clone(),
                    st.pins.clone(),
                    st.tears.clone(),
                    st.stiffness,
                    st.settled,
                    st.steps_run,
                    st.final_max_move_m,
                    st.max_stretch_ratio,
                    st.expects_rest,
                )
            } else {
                // Unsettled flat cloth preview
                let (cols, rows) = self.grid_dims();
                let mut uv_m = build_initial_uv_grid(self.width, self.height, cols, rows);
                let mut active_quads = vec![true; cols * rows];
                apply_cut_edges_to_grid(
                    self.width,
                    self.height,
                    cols,
                    rows,
                    &self.cut_edges,
                    &mut active_quads,
                    &mut uv_m,
                    None,
                );
                apply_frays_to_grid(
                    self.width,
                    self.height,
                    cols,
                    rows,
                    &self.frays,
                    &mut active_quads,
                    &mut uv_m,
                    None,
                );
                let tears = apply_tears_to_grid(
                    self.width,
                    self.height,
                    cols,
                    rows,
                    &self.tears,
                    &mut active_quads,
                );
                let stride = cols + 1;
                let mut pos = Vec::with_capacity(stride * (rows + 1));
                for i in 0..(stride * (rows + 1)) {
                    let u_n = uv_m[i][0] / self.width;
                    let v_n = uv_m[i][1] / self.height;
                    pos.push(Vec3::new(
                        (u_n - 0.5) * self.width,
                        (0.5 - v_n) * self.height,
                        0.0,
                    ));
                }
                let mut pins = Vec::new();
                for p in &self.pins {
                    match p {
                        ClothPinSpec::Edge { edge, .. } => {
                            for vi in edge_vertex_indices(*edge, cols, rows) {
                                pins.push(PatternPin {
                                    u_m: uv_m[vi][0],
                                    v_m: uv_m[vi][1],
                                    is_ring: false,
                                });
                            }
                        }
                        ClothPinSpec::Corner { corner, .. } => {
                            let vi = corner_vertex_index(*corner, cols, rows);
                            pins.push(PatternPin {
                                u_m: uv_m[vi][0],
                                v_m: uv_m[vi][1],
                                is_ring: false,
                            });
                        }
                        ClothPinSpec::PointUv { u, v, is_ring, .. } => {
                            pins.push(PatternPin {
                                u_m: u.clamp(0.0, 1.0) * self.width,
                                v_m: v.clamp(0.0, 1.0) * self.height,
                                is_ring: *is_ring,
                            });
                        }
                    }
                }
                (
                    cols,
                    rows,
                    pos,
                    uv_m,
                    active_quads,
                    pins,
                    tears,
                    0.5,
                    true,
                    0,
                    0.0,
                    1.0,
                    false,
                )
            };

        let stride = cols + 1;
        let n_verts = pos.len();

        // Collect active front triangles `(a, b, c)` (CCW when viewed from front +Z).
        let mut front_idx: Vec<[usize; 3]> = Vec::with_capacity(cols * rows * 2);
        let mut pattern_cells: Vec<PatternCell> = Vec::with_capacity(cols * rows);
        let mut front_grid_uv: Vec<[[i32; 2]; 3]> = Vec::with_capacity(cols * rows * 2);

        for r in 0..rows {
            for c in 0..cols {
                if !active_quads[r * cols + c] {
                    continue;
                }
                let i00 = r * stride + c;       // top-right (-X, +Y, u0, v0)
                let i10 = r * stride + c + 1;   // top-left  (+X, +Y, u1, v0)
                let i01 = (r + 1) * stride + c; // bot-right (-X, -Y, u0, v1)
                let i11 = (r + 1) * stride + c + 1; // bot-left (+X, -Y, u1, v1)

                // Check cell edge stretch for the pattern: strain tile
                let mut cell_stretch = 0.0_f64;
                for (a, b) in [(i00, i10), (i01, i11), (i00, i01), (i10, i11)] {
                    let rest = (uv_m[b][0] - uv_m[a][0]).hypot(uv_m[b][1] - uv_m[a][1]);
                    if rest > 1e-6 {
                        let s = pos[b].sub(pos[a]).length() / rest;
                        if s > cell_stretch {
                            cell_stretch = s;
                        }
                    }
                }
                pattern_cells.push(PatternCell {
                    quad_uv: [uv_m[i00], uv_m[i10], uv_m[i11], uv_m[i01]],
                    max_stretch: cell_stretch,
                });

                let g00 = [c as i32, r as i32];
                let g10 = [(c + 1) as i32, r as i32];
                let g01 = [c as i32, (r + 1) as i32];
                let g11 = [(c + 1) as i32, (r + 1) as i32];

                // Alternate diagonal across checkerboard so folds stay isotropic!
                if ((r + c) & 1) == 0 {
                    // Front faces +Z: (i00 -> i01 -> i11) and (i00 -> i11 -> i10)
                    front_idx.push([i00, i01, i11]);
                    front_idx.push([i00, i11, i10]);
                    front_grid_uv.push([g00, g01, g11]);
                    front_grid_uv.push([g00, g11, g10]);
                } else {
                    front_idx.push([i00, i01, i10]);
                    front_idx.push([i10, i01, i11]);
                    front_grid_uv.push([g00, g01, g10]);
                    front_grid_uv.push([g10, g01, g11]);
                }
            }
        }

        // Compute smooth area-weighted per-vertex normals for clean thickness offset.
        let mut v_nrm = vec![Vec3::ZERO; n_verts];
        for &[a, b, c] in &front_idx {
            let fnrm = pos[b].sub(pos[a]).cross(pos[c].sub(pos[a]));
            v_nrm[a] = v_nrm[a].add(fnrm);
            v_nrm[b] = v_nrm[b].add(fnrm);
            v_nrm[c] = v_nrm[c].add(fnrm);
        }
        for n in &mut v_nrm {
            let l = n.length();
            *n = if l > 1e-12 {
                n.scale(1.0 / l)
            } else {
                Vec3::new(0.0, 0.0, 1.0)
            };
        }

        let half_t = self.thickness * 0.5;
        let front_pos: Vec<Vec3> = (0..n_verts)
            .map(|i| pos[i].add(v_nrm[i].scale(half_t)))
            .collect();
        let back_pos: Vec<Vec3> = (0..n_verts)
            .map(|i| pos[i].sub(v_nrm[i].scale(half_t)))
            .collect();

        // Find all directed boundary half-edges `(a, b)` (where `(b, a)` does not exist in front_idx).
        let mut half_edges: HashSet<(usize, usize)> = HashSet::with_capacity(front_idx.len() * 3);
        for &[a, b, c] in &front_idx {
            half_edges.insert((a, b));
            half_edges.insert((b, c));
            half_edges.insert((c, a));
        }
        let mut boundary_half_edges: Vec<(usize, usize)> = Vec::new();
        for &[a, b, c] in &front_idx {
            for (u, v) in [(a, b), (b, c), (c, a)] {
                if !half_edges.contains(&(v, u)) {
                    boundary_half_edges.push((u, v));
                }
            }
        }

        let mut tris = Vec::with_capacity(front_idx.len() * 2 + boundary_half_edges.len() * 2);

        // 1. Front surface triangles
        for &[a, b, c] in &front_idx {
            push_cloth_tri(
                &mut tris,
                [front_pos[a], front_pos[b], front_pos[c]],
                [uv_m[a], uv_m[b], uv_m[c]],
                color_idx,
            );
        }
        let cloth_front_tri_count = tris.len();

        // 2. Back surface triangles (reversed winding so outward normals face away from front)
        for &[a, b, c] in &front_idx {
            push_cloth_tri(
                &mut tris,
                [back_pos[a], back_pos[c], back_pos[b]],
                [uv_m[a], uv_m[c], uv_m[b]],
                color_idx,
            );
        }

        // 3. Closed hem rim quads along every boundary edge (outer perimeter, tear holes, frays, tails!)
        let mut pattern_boundary: Vec<([f64; 2], [f64; 2])> = Vec::with_capacity(boundary_half_edges.len());
        for (a, b) in boundary_half_edges {
            pattern_boundary.push((uv_m[a], uv_m[b]));
            let fa = front_pos[a];
            let fb = front_pos[b];
            let ba = back_pos[a];
            let bb = back_pos[b];
            let ua = uv_m[a];
            let ub = uv_m[b];
            // Outward hem winding: front edge is (a -> b) CCW around interior, so (fa -> ba -> bb) & (fa -> bb -> fb) face outward!
            push_cloth_tri(&mut tris, [fa, ba, bb], [ua, ua, ub], color_idx);
            push_cloth_tri(&mut tris, [fa, bb, fb], [ua, ub, ub], color_idx);
        }

        // Record hem seam lines along outer perimeter edges for the pattern tile.
        let mut seams = Vec::new();
        let hem_inset = (self.width.min(self.height) * 0.025).clamp(0.008, 0.025);
        if self.width > hem_inset * 3.0 && self.height > hem_inset * 3.0 {
            let u0 = hem_inset;
            let u1 = self.width - hem_inset;
            let v0 = hem_inset;
            let v1 = self.height - hem_inset;
            seams.push(PatternSeam { start: [u0, v0], end: [u1, v0], label: "top hem".into() });
            seams.push(PatternSeam { start: [u0, v0], end: [u0, v1], label: "right hem".into() });
            seams.push(PatternSeam { start: [u1, v0], end: [u1, v1], label: "left hem".into() });
            if self.cut_edges.is_empty() && self.frays.is_empty() {
                seams.push(PatternSeam { start: [u0, v1], end: [u1, v1], label: "bottom hem".into() });
            }
        }

        let pattern = ClothPatternData {
            width_m: self.width,
            height_m: self.height,
            base_color_rgb: [part_color.r, part_color.g, part_color.b],
            cells: pattern_cells,
            boundary_edges: pattern_boundary,
            pins: pins.clone(),
            tears,
            seams,
            fray_edges: self.frays.iter().map(|f| f.edge.as_str().to_string()).collect(),
            cut_edges: self
                .cut_edges
                .iter()
                .map(|c| format!("{} ({})", c.edge.as_str(), c.shape.as_str()))
                .collect(),
        };

        let mut draped_names = self.collider_names.clone();
        for ct in &self.colliders {
            if !draped_names.contains(&ct.source_name) {
                draped_names.push(ct.source_name.clone());
            }
        }

        let meta = SoftMeshMeta {
            kind: SoftKind::Cloth,
            stiffness,
            thickness: self.thickness,
            seed: self.seed,
            wrinkle_strength: 0.72,
            rope_twist: 0.0,
            rope_radius: 0.0,
            rope_centerline: Vec::new(),
            rope_caps: false,
            rope_is_coil: false,
            coil_turns: 0.0,
            settled: settled_flag,
            steps_run,
            final_max_move_m: final_move,
            max_stretch_ratio: max_stretch,
            expects_rest,
            pin_count: pins.len(),
            collider_names: draped_names,
            pattern: Some(pattern),
            cloth_front_tri_count,
            cloth_tri_grid_uv: front_grid_uv,
        };

        (tris, meta)
    }
}

fn push_cloth_tri(tris: &mut Vec<Triangle>, v: [Vec3; 3], uv: [[f64; 2]; 3], color_idx: usize) {
    let n = v[1].sub(v[0]).cross(v[2].sub(v[0]));
    let len = n.length();
    if len <= 1e-14 {
        return;
    }
    let normal = n.scale(1.0 / len);
    tris.push(Triangle {
        v,
        normal,
        v_normals: [normal, normal, normal],
        uv,
        color_idx,
        vertex_colors: None,
        texture_idx: None,
        chip_role: ChipRole::None,
    });
}

fn project_dist_constraints(
    pos: &mut [Vec3],
    inv_mass: &[f64],
    constraints: &[impl ConstraintLike],
    reverse: bool,
) {
    let n = constraints.len();
    for idx in 0..n {
        let i = if reverse { n - 1 - idx } else { idx };
        let (a, b, rest, k) = constraints[i].unpack();
        let w_sum = inv_mass[a] + inv_mass[b];
        if w_sum <= 0.0 || rest <= 1e-12 {
            continue;
        }
        let diff = pos[b].sub(pos[a]);
        let len = diff.length();
        if len <= 1e-12 {
            continue;
        }
        let corr = ((len - rest) / len) * k;
        let delta = diff.scale(corr / w_sum);
        if inv_mass[a] > 0.0 {
            pos[a] = pos[a].add(delta.scale(inv_mass[a]));
        }
        if inv_mass[b] > 0.0 {
            pos[b] = pos[b].sub(delta.scale(inv_mass[b]));
        }
    }
}

trait ConstraintLike {
    fn unpack(&self) -> (usize, usize, f64, f64);
}

// Implement locally via small concrete helper inside `simulate`? Actually let's define top-level struct!
// Wait — `DistConstraint` was local inside `simulate`. Let's define `ClothDistConstraint` at module scope.
#[derive(Clone, Copy)]
struct ClothDistConstraint {
    a: usize,
    b: usize,
    rest: f64,
    k: f64,
}

impl ConstraintLike for ClothDistConstraint {
    #[inline]
    fn unpack(&self) -> (usize, usize, f64, f64) {
        (self.a, self.b, self.rest, self.k)
    }
}

fn build_initial_uv_grid(width: f64, height: f64, cols: usize, rows: usize) -> Vec<[f64; 2]> {
    let stride = cols + 1;
    let mut uv = Vec::with_capacity(stride * (rows + 1));
    for r in 0..=rows {
        let v = ((r as f64) / (rows as f64)) * height;
        for c in 0..=cols {
            let u = ((c as f64) / (cols as f64)) * width;
            uv.push([u, v]);
        }
    }
    uv
}

fn edge_vertex_indices(edge: ClothEdge, cols: usize, rows: usize) -> Vec<usize> {
    let stride = cols + 1;
    match edge {
        ClothEdge::Top => (0..=cols).map(|c| c).collect(),
        ClothEdge::Bottom => (0..=cols).map(|c| rows * stride + c).collect(),
        ClothEdge::Left => (0..=rows).map(|r| r * stride + cols).collect(),
        ClothEdge::Right => (0..=rows).map(|r| r * stride).collect(),
    }
}

fn corner_vertex_index(corner: ClothCorner, cols: usize, rows: usize) -> usize {
    let stride = cols + 1;
    match corner {
        ClothCorner::TopRight => 0,
        ClothCorner::TopLeft => cols,
        ClothCorner::BottomRight => rows * stride,
        ClothCorner::BottomLeft => rows * stride + cols,
    }
}

/// Evaluate cut depth (in metres inward from edge) at normalized parameter `t in [0, 1]` along the edge.
fn eval_cut_depth(shape: CutEdgeShape, count: usize, max_depth: f64, t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    match shape {
        CutEdgeShape::Tails => {
            let n = count.max(2);
            let segs = (n - 1) as f64;
            let phase = (t * segs) - (t * segs).floor();
            let notch = 1.0 - (2.0 * phase - 1.0).abs();
            max_depth * notch
        }
        CutEdgeShape::Point => {
            max_depth * (2.0 * t - 1.0).abs()
        }
        CutEdgeShape::Scallop => {
            let n = count.max(1) as f64;
            let arch = (t * n * PI).sin().abs();
            max_depth * (1.0 - arch)
        }
        CutEdgeShape::Battlement => {
            let n = count.max(1);
            let idx = ((t * (2 * n - 1) as f64).floor() as usize).min(2 * n - 2);
            if (idx & 1) == 1 {
                max_depth
            } else {
                0.0
            }
        }
    }
}

/// Interpolate a settled 3D position from the original settled grid given `(u_m, v_m)`.
fn sample_settled_grid(
    orig_pos: &[Vec3],
    width: f64,
    height: f64,
    cols: usize,
    rows: usize,
    u_m: f64,
    v_m: f64,
) -> Vec3 {
    let stride = cols + 1;
    let fx = ((u_m / width).clamp(0.0, 1.0)) * (cols as f64);
    let fy = ((v_m / height).clamp(0.0, 1.0)) * (rows as f64);
    let c0 = (fx.floor() as usize).min(cols.saturating_sub(1));
    let r0 = (fy.floor() as usize).min(rows.saturating_sub(1));
    let c1 = (c0 + 1).min(cols);
    let r1 = (r0 + 1).min(rows);
    let tx = (fx - c0 as f64).clamp(0.0, 1.0);
    let ty = (fy - r0 as f64).clamp(0.0, 1.0);
    let p00 = orig_pos[r0 * stride + c0];
    let p10 = orig_pos[r0 * stride + c1];
    let p01 = orig_pos[r1 * stride + c0];
    let p11 = orig_pos[r1 * stride + c1];
    let top = p00.add(p10.sub(p00).scale(tx));
    let bot = p01.add(p11.sub(p01).scale(tx));
    top.add(bot.sub(top).scale(ty))
}

fn apply_cut_edges_to_grid(
    width: f64,
    height: f64,
    cols: usize,
    rows: usize,
    cut_edges: &[CutEdgeSpec],
    active_quads: &mut [bool],
    uv_m: &mut [[f64; 2]],
    mut settled_interp: Option<(&[Vec3], &[[f64; 2]], &mut [Vec3])>,
) {
    let stride = cols + 1;
    for cut in cut_edges {
        let span_along = match cut.edge {
            ClothEdge::Top | ClothEdge::Bottom => width,
            ClothEdge::Left | ClothEdge::Right => height,
        };
        let span_perp = match cut.edge {
            ClothEdge::Top | ClothEdge::Bottom => height,
            ClothEdge::Left | ClothEdge::Right => width,
        };
        let max_depth = cut
            .depth
            .unwrap_or_else(|| (span_perp * 0.24).min(span_along * 0.55))
            .clamp(0.01, span_perp * 0.65);

        // Deactivate quads outside the cut boundary
        for r in 0..rows {
            for c in 0..cols {
                if !active_quads[r * cols + c] {
                    continue;
                }
                let u_c = ((c as f64 + 0.5) / (cols as f64)) * width;
                let v_c = ((r as f64 + 0.5) / (rows as f64)) * height;
                let outside = match cut.edge {
                    ClothEdge::Bottom => {
                        let d = eval_cut_depth(cut.shape, cut.count, max_depth, u_c / width);
                        v_c > height - d
                    }
                    ClothEdge::Top => {
                        let d = eval_cut_depth(cut.shape, cut.count, max_depth, u_c / width);
                        v_c < d
                    }
                    ClothEdge::Left => {
                        let d = eval_cut_depth(cut.shape, cut.count, max_depth, v_c / height);
                        u_c > width - d
                    }
                    ClothEdge::Right => {
                        let d = eval_cut_depth(cut.shape, cut.count, max_depth, v_c / height);
                        u_c < d
                    }
                };
                if outside {
                    active_quads[r * cols + c] = false;
                }
            }
        }

        // Snap the new boundary vertices cleanly onto the exact analytical cut curve for crisp edges!
        match cut.edge {
            ClothEdge::Bottom | ClothEdge::Top => {
                for c in 0..=cols {
                    let u_n = (c as f64) / (cols as f64);
                    let d = eval_cut_depth(cut.shape, cut.count, max_depth, u_n);
                    let target_v = if cut.edge == ClothEdge::Bottom {
                        (height - d).clamp(height * 0.1, height)
                    } else {
                        d.clamp(0.0, height * 0.9)
                    };
                    // Find extreme active vertex row in column c
                    let boundary_r = if cut.edge == ClothEdge::Bottom {
                        (0..rows)
                            .rev()
                            .find(|&r| {
                                (c > 0 && active_quads[r * cols + (c - 1)])
                                    || (c < cols && active_quads[r * cols + c])
                            })
                            .map(|r| r + 1)
                    } else {
                        (0..rows).find(|&r| {
                            (c > 0 && active_quads[r * cols + (c - 1)])
                                || (c < cols && active_quads[r * cols + c])
                        })
                    };
                    if let Some(br) = boundary_r {
                        let vi = br * stride + c;
                        uv_m[vi][1] = target_v;
                        if let Some((orig_pos, _, ref mut cur_pos)) = settled_interp {
                            cur_pos[vi] = sample_settled_grid(
                                orig_pos,
                                width,
                                height,
                                cols,
                                rows,
                                uv_m[vi][0],
                                uv_m[vi][1],
                            );
                        }
                    }
                }
            }
            ClothEdge::Left | ClothEdge::Right => {
                for r in 0..=rows {
                    let v_n = (r as f64) / (rows as f64);
                    let d = eval_cut_depth(cut.shape, cut.count, max_depth, v_n);
                    let target_u = if cut.edge == ClothEdge::Left {
                        (width - d).clamp(width * 0.1, width)
                    } else {
                        d.clamp(0.0, width * 0.9)
                    };
                    let boundary_c = if cut.edge == ClothEdge::Left {
                        (0..cols)
                            .rev()
                            .find(|&c| {
                                (r > 0 && active_quads[(r - 1) * cols + c])
                                    || (r < rows && active_quads[r * cols + c])
                            })
                            .map(|c| c + 1)
                    } else {
                        (0..cols).find(|&c| {
                            (r > 0 && active_quads[(r - 1) * cols + c])
                                || (r < rows && active_quads[r * cols + c])
                        })
                    };
                    if let Some(bc) = boundary_c {
                        let vi = r * stride + bc;
                        uv_m[vi][0] = target_u;
                        if let Some((orig_pos, _, ref mut cur_pos)) = settled_interp {
                            cur_pos[vi] = sample_settled_grid(
                                orig_pos,
                                width,
                                height,
                                cols,
                                rows,
                                uv_m[vi][0],
                                uv_m[vi][1],
                            );
                        }
                    }
                }
            }
        }
    }
}

fn apply_frays_to_grid(
    width: f64,
    height: f64,
    cols: usize,
    rows: usize,
    frays: &[FraySpec],
    active_quads: &mut [bool],
    uv_m: &mut [[f64; 2]],
    mut settled_interp: Option<(&[Vec3], &[[f64; 2]], &mut [Vec3])>,
) {
    let stride = cols + 1;
    let cell_h = height / (rows as f64);
    let cell_w = width / (cols as f64);

    for fray in frays {
        let mut rng = DetRng::new(fray.seed ^ 0x18A7_3D6E_i64);
        match fray.edge {
            ClothEdge::Bottom | ClothEdge::Top => {
                // Carve occasional ragged notches if depth exceeds cell height
                if fray.depth > cell_h * 0.9 {
                    let max_notch_rows = ((fray.depth / cell_h).floor() as usize).min(rows / 3);
                    for c in 1..cols.saturating_sub(1) {
                        if rng.uniform(0.0, 1.0) < 0.28 {
                            let n_drop = rng.next_usize(max_notch_rows.max(1)) + 1;
                            if fray.edge == ClothEdge::Bottom {
                                if let Some(bot_r) = (0..rows).rev().find(|&r| active_quads[r * cols + c]) {
                                    for k in 0..n_drop {
                                        if bot_r >= k + 2 {
                                            active_quads[(bot_r - k) * cols + c] = false;
                                        }
                                    }
                                }
                            } else if let Some(top_r) = (0..rows).find(|&r| active_quads[r * cols + c]) {
                                for k in 0..n_drop {
                                    if top_r + k + 2 < rows {
                                        active_quads[(top_r + k) * cols + c] = false;
                                    }
                                }
                            }
                        }
                    }
                }
                // Jitter boundary vertices inward along fray edge
                for c in 0..=cols {
                    let jitter = rng.uniform(0.0, fray.depth.min(cell_h * 0.82));
                    let boundary_r = if fray.edge == ClothEdge::Bottom {
                        (0..rows)
                            .rev()
                            .find(|&r| {
                                (c > 0 && active_quads[r * cols + (c - 1)])
                                    || (c < cols && active_quads[r * cols + c])
                            })
                            .map(|r| r + 1)
                    } else {
                        (0..rows).find(|&r| {
                            (c > 0 && active_quads[r * cols + (c - 1)])
                                || (c < cols && active_quads[r * cols + c])
                        })
                    };
                    if let Some(br) = boundary_r {
                        let vi = br * stride + c;
                        if fray.edge == ClothEdge::Bottom {
                            uv_m[vi][1] = (uv_m[vi][1] - jitter).max(0.05 * height);
                        } else {
                            uv_m[vi][1] = (uv_m[vi][1] + jitter).min(0.95 * height);
                        }
                        if let Some((orig_pos, _, ref mut cur_pos)) = settled_interp {
                            cur_pos[vi] = sample_settled_grid(
                                orig_pos,
                                width,
                                height,
                                cols,
                                rows,
                                uv_m[vi][0],
                                uv_m[vi][1],
                            );
                        }
                    }
                }
            }
            ClothEdge::Left | ClothEdge::Right => {
                for r in 0..=rows {
                    let jitter = rng.uniform(0.0, fray.depth.min(cell_w * 0.82));
                    let boundary_c = if fray.edge == ClothEdge::Left {
                        (0..cols)
                            .rev()
                            .find(|&c| {
                                (r > 0 && active_quads[(r - 1) * cols + c])
                                    || (r < rows && active_quads[r * cols + c])
                            })
                            .map(|c| c + 1)
                    } else {
                        (0..cols).find(|&c| {
                            (r > 0 && active_quads[(r - 1) * cols + c])
                                || (r < rows && active_quads[r * cols + c])
                        })
                    };
                    if let Some(bc) = boundary_c {
                        let vi = r * stride + bc;
                        if fray.edge == ClothEdge::Left {
                            uv_m[vi][0] = (uv_m[vi][0] - jitter).max(0.05 * width);
                        } else {
                            uv_m[vi][0] = (uv_m[vi][0] + jitter).min(0.95 * width);
                        }
                        if let Some((orig_pos, _, ref mut cur_pos)) = settled_interp {
                            cur_pos[vi] = sample_settled_grid(
                                orig_pos,
                                width,
                                height,
                                cols,
                                rows,
                                uv_m[vi][0],
                                uv_m[vi][1],
                            );
                        }
                    }
                }
            }
        }
    }
}

fn apply_tears_to_grid(
    width: f64,
    height: f64,
    cols: usize,
    rows: usize,
    tears: &[TearSpec],
    active_quads: &mut [bool],
) -> Vec<PatternTear> {
    let mut out = Vec::with_capacity(tears.len());
    for tear in tears {
        let cu = tear.at[0].clamp(0.0, 1.0) * width;
        let cv = tear.at[1].clamp(0.0, 1.0) * height;
        let rad = (tear.size * 0.5).max(0.005);
        let mut rng = DetRng::new(tear.seed ^ 0x7EA4_1010_i64);
        let rot = rng.uniform(0.0, PI);
        let (sin_r, cos_r) = rot.sin_cos();

        // Build deterministic 12-vertex jagged organic tear polygon
        let n_poly = 12_usize;
        let mut contour = Vec::with_capacity(n_poly);
        for k in 0..n_poly {
            let ang = 2.0 * PI * (k as f64) / (n_poly as f64);
            let jagged = rng.uniform(0.68, 1.24);
            // Slightly elliptical (tears rip along weave direction)
            let lx = rad * 1.15 * jagged * ang.cos();
            let ly = rad * 0.78 * jagged * ang.sin();
            let u = (cu + lx * cos_r - ly * sin_r).clamp(0.0, width);
            let v = (cv + lx * sin_r + ly * cos_r).clamp(0.0, height);
            contour.push([u, v]);
        }

        let mut removed = 0_usize;
        let mut closest_cell: Option<(usize, f64)> = None;
        for r in 0..rows {
            for c in 0..cols {
                let qi = r * cols + c;
                if !active_quads[qi] {
                    continue;
                }
                let u_c = ((c as f64 + 0.5) / (cols as f64)) * width;
                let v_c = ((r as f64 + 0.5) / (rows as f64)) * height;
                let d = (u_c - cu).hypot(v_c - cv);
                if closest_cell.is_none_or(|(_, bd)| d < bd) {
                    closest_cell = Some((qi, d));
                }
                if point_in_poly_2d([u_c, v_c], &contour) {
                    active_quads[qi] = false;
                    removed += 1;
                }
            }
        }
        // Guarantee even a small tear on a coarse grid punches at least 1 cell
        if removed == 0 {
            if let Some((qi, _)) = closest_cell {
                active_quads[qi] = false;
            }
        }

        out.push(PatternTear {
            center_u_m: cu,
            center_v_m: cv,
            size_m: tear.size,
            contour,
        });
    }
    out
}

fn point_in_poly_2d(pt: [f64; 2], poly: &[[f64; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut j = n - 1;
    for i in 0..n {
        let yi = poly[i][1];
        let yj = poly[j][1];
        let xi = poly[i][0];
        let xj = poly[j][0];
        let intersect = ((yi > pt[1]) != (yj > pt[1]))
            && (pt[0] < (xj - xi) * (pt[1] - yi) / ((yj - yi) + 1e-18) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

// ---------------------------------------------------------------------------
// Cloth Checks (`cloth_through`, `cloth_floating`, `cloth_stretched`)
// ---------------------------------------------------------------------------

/// Run `cloth_stretched`, `cloth_floating`, and `cloth_through` on all cloth and stuffed parts.
pub fn apply_cloth_checks(check: &mut CheckOutput, scene: &SceneMesh) {
    for (mi, pm) in scene.meshes.iter().enumerate() {
        let Some(ref meta) = pm.soft_meta else {
            continue;
        };
        if !matches!(meta.kind, SoftKind::Cloth | SoftKind::Stuffed) {
            continue;
        }

        // 1. `cloth_stretched` (> 10% stretch on structural edges)
        if meta.kind == SoftKind::Cloth && meta.max_stretch_ratio > 1.10 {
            let pct = (meta.max_stretch_ratio - 1.0) * 100.0;
            let mut issue = ReportIssue::new(
                "cloth_stretched",
                format!(
                    "Cloth '{}' is stretched by {:.1}% (ratio {:.3}, limit 10%); pins are too far apart or pulling too hard.",
                    pm.name, pct, meta.max_stretch_ratio
                ),
            );
            issue.part = Some(pm.name.clone());
            issue.stretch = Some(round4(meta.max_stretch_ratio));
            check.warnings.push(issue);
        }

        // 2. `cloth_floating` (cloth or stuffed shape meant to rest that touches nothing)
        if meta.expects_rest {
            let grounded = pm.bounds.min.y <= SOFT_CONTACT_TOL_M;
            let mut min_other = f64::INFINITY;
            if !grounded {
                for (oi, other) in scene.meshes.iter().enumerate() {
                    if oi == mi || other.triangles.is_empty() {
                        continue;
                    }
                    let d = min_mesh_distance_bounded(pm, other, SOFT_CONTACT_TOL_M * 4.0);
                    if d < min_other {
                        min_other = d;
                    }
                    if min_other <= SOFT_CONTACT_TOL_M {
                        break;
                    }
                }
            }
            if !grounded && min_other > SOFT_CONTACT_TOL_M {
                let mut issue = ReportIssue::new(
                    "cloth_floating",
                    format!(
                        "Soft shape '{}' is meant to rest but touches neither the ground nor any supporting part (lowest point {:.4} m).",
                        pm.name,
                        pm.bounds.min.y.max(0.0)
                    ),
                );
                issue.part = Some(pm.name.clone());
                issue.distance_m = Some(round4(pm.bounds.min.y.max(0.0)));
                check.warnings.push(issue);
            }
        }

        // 3. `cloth_through` (passing through another solid part OR self-intersecting folds)
        let pen_thresh = (meta.thickness * 1.8).max(0.010);
        let mut penetrated_part: Option<(String, Vec3, f64)> = None;

        for (oi, other) in scene.meshes.iter().enumerate() {
            if oi == mi || other.triangles.is_empty() {
                continue;
            }
            // Skip tiny/thin non-solid parts or overlapping AABB miss
            if pm.bounds.max.x < other.bounds.min.x
                || pm.bounds.min.x > other.bounds.max.x
                || pm.bounds.max.y < other.bounds.min.y
                || pm.bounds.min.y > other.bounds.max.y
                || pm.bounds.max.z < other.bounds.min.z
                || pm.bounds.min.z > other.bounds.max.z
            {
                continue;
            }
            // Only test closed solid parts (at least 4 triangles)
            if other.triangles.len() < 4 {
                continue;
            }
            let other_bvh = ColliderBvh::from_part_mesh(other);
            let test_tris = if meta.kind == SoftKind::Cloth && meta.cloth_front_tri_count > 0 {
                &pm.triangles[..meta.cloth_front_tri_count.min(pm.triangles.len())]
            } else {
                &pm.triangles[..]
            };
            // Deduplicate vertex positions coarsely so we don't test shared vertices 6 times
            let mut tested: HashSet<(i64, i64, i64)> = HashSet::with_capacity(test_tris.len());
            for tri in test_tris {
                let c = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
                let q = (
                    (c.x * 1000.0).round() as i64,
                    (c.y * 1000.0).round() as i64,
                    (c.z * 1000.0).round() as i64,
                );
                if !tested.insert(q) {
                    continue;
                }
                if other_bvh.is_point_inside(c) {
                    if let Some(hit) = other_bvh.closest_point(c, 1.0) {
                        if hit.dist > pen_thresh {
                            if penetrated_part.as_ref().is_none_or(|(_, _, bd)| hit.dist > *bd) {
                                penetrated_part = Some((other.name.clone(), c, hit.dist));
                            }
                        }
                    }
                }
            }
        }

        if let Some((other_name, pt, depth)) = penetrated_part {
            let mut issue = ReportIssue::new(
                "cloth_through",
                format!(
                    "Soft part '{}' passes through '{}' by {:.4} m near {:?}; add '{}' to drape_over/settle_on or start clear of it.",
                    pm.name,
                    other_name,
                    depth,
                    pt.rounded4(),
                    other_name
                ),
            );
            issue.part = Some(pm.name.clone());
            issue.point_m = Some(pt.rounded4());
            issue.distance_m = Some(round4(depth));
            check.warnings.push(issue);
            continue;
        }

        // Self-intersection check on cloth front surface triangles
        if meta.kind == SoftKind::Cloth
            && meta.cloth_front_tri_count > 4
            && meta.cloth_tri_grid_uv.len() == meta.cloth_front_tri_count
        {
            let front = &pm.triangles[..meta.cloth_front_tri_count];
            let guv = &meta.cloth_tri_grid_uv;
            let tri_aabbs: Vec<Aabb> = front.iter().map(|t| Aabb::from_points(&t.v)).collect();
            let mut self_hit: Option<Vec3> = None;

            'outer: for i in 0..front.len() {
                let ai = tri_aabbs[i];
                for j in (i + 1)..front.len() {
                    let aj = tri_aabbs[j];
                    if ai.max.x < aj.min.x
                        || ai.min.x > aj.max.x
                        || ai.max.y < aj.min.y
                        || ai.min.y > aj.max.y
                        || ai.max.z < aj.min.z
                        || ai.min.z > aj.max.z
                    {
                        continue;
                    }
                    // Skip adjacent triangles within 2 grid hops in flat pattern space
                    let mut near_in_grid = false;
                    for a in 0..3 {
                        for b in 0..3 {
                            if (guv[i][a][0] - guv[j][b][0]).abs() <= 2
                                && (guv[i][a][1] - guv[j][b][1]).abs() <= 2
                            {
                                near_in_grid = true;
                                break;
                            }
                        }
                        if near_in_grid {
                            break;
                        }
                    }
                    if near_in_grid {
                        continue;
                    }
                    if let Some(hit_pt) = triangles_strictly_intersect(front[i].v, front[j].v) {
                        self_hit = Some(hit_pt);
                        break 'outer;
                    }
                }
            }

            if let Some(pt) = self_hit {
                let mut issue = ReportIssue::new(
                    "cloth_through",
                    format!(
                        "Cloth '{}' folds intersect themselves near {:?}; increase stiffness or check pin positions.",
                        pm.name,
                        pt.rounded4()
                    ),
                );
                issue.part = Some(pm.name.clone());
                issue.point_m = Some(pt.rounded4());
                check.warnings.push(issue);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Pattern Tile Renderer (`pattern` and `pattern: strain` tiles)
// ---------------------------------------------------------------------------

/// True if any part in `scene` carries flat cloth pattern data.
pub fn scene_has_cloth_pattern(scene: &SceneMesh) -> bool {
    scene
        .meshes
        .iter()
        .any(|m| m.soft_meta.as_ref().is_some_and(|sm| sm.pattern.is_some()))
}

/// Render the two stacked 512x512 tiles of the `pattern` sheet column:
/// - Top: flat pattern with pins, tears, seams, and cut/fray outlines.
/// - Bottom: flat pattern stretch/fold strain heatmap with summary metrics.
pub fn render_pattern_column_tiles(scene: &SceneMesh, tile_size: u32) -> (RenderedImage, RenderedImage) {
    let top = render_pattern_tile(scene, tile_size, tile_size, false);
    let bot = render_pattern_tile(scene, tile_size, tile_size, true);
    (top, bot)
}

/// Render a standalone `pattern` tile (e.g. 1024x1024 for `--render pattern`).
pub fn render_pattern_single_tile(scene: &SceneMesh, w: u32, h: u32) -> RenderedImage {
    render_pattern_tile(scene, w, h, false)
}

fn render_pattern_tile(scene: &SceneMesh, w: u32, h: u32, strain_mode: bool) -> RenderedImage {
    let wu = w as usize;
    let hu = h as usize;
    let mut rgb = vec![0_u8; wu * hu * 3];
    // Warm drafting-paper backdrop
    let bg = [242_u8, 240, 234];
    for px in rgb.chunks_exact_mut(3) {
        px.copy_from_slice(&bg);
    }

    let cloth_parts: Vec<(&PartMesh, &SoftMeshMeta, &ClothPatternData)> = scene
        .meshes
        .iter()
        .filter_map(|pm| {
            let sm = pm.soft_meta.as_ref()?;
            let pat = sm.pattern.as_ref()?;
            Some((pm, sm, pat))
        })
        .collect();

    let scale = if w >= 900 { 2 } else { 1 };
    let label = if strain_mode { "pattern: strain" } else { "pattern" };

    if cloth_parts.is_empty() {
        draw_text_box(&mut rgb, wu, hu, 8 * scale, 8 * scale, label, scale);
        draw_text_plain(
            &mut rgb,
            wu,
            hu,
            wu / 2 - 90 * scale,
            hu / 2 - 4 * scale,
            "no cloth pattern",
            [110, 112, 118],
            scale,
        );
        return RenderedImage { width: w, height: h, rgb };
    }

    // Layout multiple cloths cleanly side by side (1 row for <=2, 2x2 grid for 3-4, etc.)
    let n = cloth_parts.len();
    let grid_cols = if n <= 1 { 1 } else if n <= 2 { 2 } else { ((n as f64).sqrt().ceil()) as usize };
    let grid_rows = (n + grid_cols - 1) / grid_cols;

    let top_pad = 32 * scale;
    let bot_pad = 34 * scale;
    let side_pad = 16 * scale;
    let avail_w = wu.saturating_sub(side_pad * 2).max(16);
    let avail_h = hu.saturating_sub(top_pad + bot_pad).max(16);
    let cell_w = avail_w / grid_cols;
    let cell_h = avail_h / grid_rows;

    // Shared metric scale across all cloth patterns in the asset
    let mut px_per_m = f64::INFINITY;
    for (_, _, pat) in &cloth_parts {
        let inner_w = (cell_w.saturating_sub(24 * scale)).max(16) as f64;
        let inner_h = (cell_h.saturating_sub(36 * scale)).max(16) as f64;
        let sx = inner_w / pat.width_m.max(0.05);
        let sy = inner_h / pat.height_m.max(0.05);
        px_per_m = px_per_m.min(sx.min(sy));
    }
    if !px_per_m.is_finite() || px_per_m <= 0.0 {
        px_per_m = 200.0;
    }

    let mut total_pins = 0_usize;
    let mut total_tears = 0_usize;
    let mut global_max_stretch = 1.0_f64;
    let mut all_settled = true;

    for (idx, (pm, sm, pat)) in cloth_parts.iter().enumerate() {
        total_pins += pat.pins.len();
        total_tears += pat.tears.len();
        global_max_stretch = global_max_stretch.max(sm.max_stretch_ratio);
        all_settled &= sm.settled;

        let gc = idx % grid_cols;
        let gr = idx / grid_cols;
        let box_x = side_pad + gc * cell_w;
        let box_y = top_pad + gr * cell_h;

        let draw_w = pat.width_m * px_per_m;
        let draw_h = pat.height_m * px_per_m;
        let ox = box_x as f64 + ((cell_w as f64) - draw_w) * 0.5;
        let oy = box_y as f64 + ((cell_h as f64 - 16.0 * scale as f64) - draw_h) * 0.5 + 12.0 * scale as f64;

        let to_px = |u_m: f64, v_m: f64| -> (f64, f64) { (ox + u_m * px_per_m, oy + v_m * px_per_m) };

        // 1. Metric 0.1 m grid behind this pattern
        let grid_step_m = if pat.width_m.max(pat.height_m) > 2.0 { 0.25 } else { 0.10 };
        let n_gx = (pat.width_m / grid_step_m).ceil() as usize;
        let n_gy = (pat.height_m / grid_step_m).ceil() as usize;
        for gx in 0..=n_gx {
            let u = (gx as f64) * grid_step_m;
            if u > pat.width_m + 1e-6 {
                continue;
            }
            let (x0, y0) = to_px(u, 0.0);
            let (_, y1) = to_px(u, pat.height_m);
            let col = if gx % 5 == 0 { [200, 198, 190] } else { [222, 220, 212] };
            draw_line(&mut rgb, wu, hu, x0, y0, x0, y1, col, 1);
        }
        for gy in 0..=n_gy {
            let v = (gy as f64) * grid_step_m;
            if v > pat.height_m + 1e-6 {
                continue;
            }
            let (x0, y0) = to_px(0.0, v);
            let (x1, _) = to_px(pat.width_m, v);
            let col = if gy % 5 == 0 { [200, 198, 190] } else { [222, 220, 212] };
            draw_line(&mut rgb, wu, hu, x0, y0, x1, y0, col, 1);
        }

        // 2. Active cloth cells
        for cell in &pat.cells {
            let fill = if strain_mode {
                stretch_to_rgb(cell.max_stretch)
            } else {
                // Blend cloth base colour lightly toward cream so pins/tears/seams stand out crisply
                [
                    ((pat.base_color_rgb[0] as u16 * 3 + 245) / 4) as u8,
                    ((pat.base_color_rgb[1] as u16 * 3 + 243) / 4) as u8,
                    ((pat.base_color_rgb[2] as u16 * 3 + 238) / 4) as u8,
                ]
            };
            let pts: [(f64, f64); 4] = [
                to_px(cell.quad_uv[0][0], cell.quad_uv[0][1]),
                to_px(cell.quad_uv[1][0], cell.quad_uv[1][1]),
                to_px(cell.quad_uv[2][0], cell.quad_uv[2][1]),
                to_px(cell.quad_uv[3][0], cell.quad_uv[3][1]),
            ];
            fill_tri_2d(&mut rgb, wu, hu, pts[0], pts[1], pts[2], fill);
            fill_tri_2d(&mut rgb, wu, hu, pts[0], pts[2], pts[3], fill);
        }

        // 3. Seams (dashed slate lines)
        if !strain_mode {
            for seam in &pat.seams {
                let (x0, y0) = to_px(seam.start[0], seam.start[1]);
                let (x1, y1) = to_px(seam.end[0], seam.end[1]);
                draw_dashed_line(&mut rgb, wu, hu, x0, y0, x1, y1, [92, 100, 114], 4 * scale);
            }
        }

        // 4. Tears (crimson outline + X marker)
        for tear in &pat.tears {
            let m = tear.contour.len();
            if m >= 3 {
                for k in 0..m {
                    let a = tear.contour[k];
                    let b = tear.contour[(k + 1) % m];
                    let (x0, y0) = to_px(a[0], a[1]);
                    let (x1, y1) = to_px(b[0], b[1]);
                    draw_line(&mut rgb, wu, hu, x0, y0, x1, y1, [198, 42, 42], (2 * scale).min(3));
                }
            }
            let (cx, cy) = to_px(tear.center_u_m, tear.center_v_m);
            let r = (3 * scale) as f64;
            draw_line(&mut rgb, wu, hu, cx - r, cy - r, cx + r, cy + r, [198, 42, 42], 1);
            draw_line(&mut rgb, wu, hu, cx - r, cy + r, cx + r, cy - r, [198, 42, 42], 1);
        }

        // 5. Boundary hem edges (crisp charcoal outline showing outer shape, cut tails, fray, and tear rims)
        for &(a, b) in &pat.boundary_edges {
            let (x0, y0) = to_px(a[0], a[1]);
            let (x1, y1) = to_px(b[0], b[1]);
            draw_line(&mut rgb, wu, hu, x0, y0, x1, y1, [38, 42, 50], (2 * scale).min(3));
        }

        // 6. Pins (bold cobalt circles; rings for `pin_to`, dots for `pin`)
        let pin_r = (3.5 * scale as f64).round() as i32;
        for pin in &pat.pins {
            let (px, py) = to_px(pin.u_m, pin.v_m);
            if pin.is_ring {
                draw_circle(&mut rgb, wu, hu, px, py, pin_r + 1, [28, 86, 178], true);
                draw_circle(&mut rgb, wu, hu, px, py, (pin_r - 1).max(1), [245, 210, 82], true);
            } else {
                draw_circle(&mut rgb, wu, hu, px, py, pin_r, [24, 96, 198], true);
                draw_circle(&mut rgb, wu, hu, px, py, (pin_r - 2).max(1), [245, 248, 255], true);
            }
        }

        // Part title + dimension caption above pattern
        let title = format!("{} ({:.2}x{:.2}m)", pm.name, pat.width_m, pat.height_m);
        let tx = (ox as usize).min(wu.saturating_sub(8));
        let ty = (oy as usize).saturating_sub(11 * scale);
        draw_text_plain(&mut rgb, wu, hu, tx, ty, &title, [42, 46, 54], scale);
    }

    // Top-left tile badge
    draw_text_box(&mut rgb, wu, hu, 8 * scale, 8 * scale, label, scale);

    // Bottom legend / metrics strip
    let bar_y = hu.saturating_sub(24 * scale);
    for y in bar_y..hu {
        for x in 0..wu {
            let p = (y * wu + x) * 3;
            rgb[p..p + 3].copy_from_slice(&[230, 228, 222]);
        }
    }
    let footer = if strain_mode {
        let pct = ((global_max_stretch - 1.0).max(0.0)) * 100.0;
        let st = if all_settled { "settled" } else { "unsettled" };
        format!("max stretch: {:.1}%  |  {}  |  blue=fold  red=>10%", pct, st)
    } else {
        format!(
            "pins: {} (blue/gold)  |  tears: {} (red)  |  dashed=hem",
            total_pins, total_tears
        )
    };
    draw_text_plain(
        &mut rgb,
        wu,
        hu,
        10 * scale,
        bar_y + 8 * scale,
        &footer,
        [45, 48, 56],
        scale,
    );

    RenderedImage { width: w, height: h, rgb }
}

fn stretch_to_rgb(ratio: f64) -> [u8; 3] {
    if ratio > 1.10 {
        [218, 52, 48] // crimson: over-stretched (>10%)
    } else if ratio > 1.03 {
        let t = ((ratio - 1.03) / 0.07).clamp(0.0, 1.0);
        [
            (182.0 + 52.0 * t) as u8,
            (208.0 - 44.0 * t) as u8,
            (142.0 - 80.0 * t) as u8,
        ]
    } else if ratio >= 0.94 {
        [164, 206, 152] // calm sage green: natural drape
    } else {
        let t = ((0.94 - ratio) / 0.25).clamp(0.0, 1.0);
        [
            (152.0 - 68.0 * t) as u8,
            (194.0 - 54.0 * t) as u8,
            (226.0 + 18.0 * t) as u8,
        ]
    }
}

fn set_px(rgb: &mut [u8], w: usize, h: usize, x: i32, y: i32, col: [u8; 3]) {
    if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
        let p = ((y as usize) * w + (x as usize)) * 3;
        rgb[p..p + 3].copy_from_slice(&col);
    }
}

fn draw_line(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    col: [u8; 3],
    thickness: usize,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as usize;
    let half = (thickness as i32) / 2;
    for i in 0..=steps {
        let t = (i as f64) / (steps as f64);
        let cx = (x0 + dx * t).round() as i32;
        let cy = (y0 + dy * t).round() as i32;
        for oy in -half..=half {
            for ox in -half..=half {
                set_px(rgb, w, h, cx + ox, cy + oy, col);
            }
        }
    }
}

fn draw_dashed_line(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    col: [u8; 3],
    dash_px: usize,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as usize;
    let period = (dash_px * 2).max(2);
    for i in 0..=steps {
        if (i % period) >= dash_px {
            continue;
        }
        let t = (i as f64) / (steps as f64);
        let cx = (x0 + dx * t).round() as i32;
        let cy = (y0 + dy * t).round() as i32;
        set_px(rgb, w, h, cx, cy, col);
    }
}

fn draw_circle(rgb: &mut [u8], w: usize, h: usize, cx: f64, cy: f64, r: i32, col: [u8; 3], filled: bool) {
    let icx = cx.round() as i32;
    let icy = cy.round() as i32;
    let r2 = r * r;
    let inner2 = (r - 1).max(0) * (r - 1).max(0);
    for dy in -r..=r {
        for dx in -r..=r {
            let d2 = dx * dx + dy * dy;
            if d2 <= r2 && (filled || d2 >= inner2) {
                set_px(rgb, w, h, icx + dx, icy + dy, col);
            }
        }
    }
}

fn fill_tri_2d(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    col: [u8; 3],
) {
    let min_x = p0.0.min(p1.0).min(p2.0).floor().max(0.0) as usize;
    let max_x = p0.0.max(p1.0).max(p2.0).ceil().min((w.saturating_sub(1)) as f64) as usize;
    let min_y = p0.1.min(p1.1).min(p2.1).floor().max(0.0) as usize;
    let max_y = p0.1.max(p1.1).max(p2.1).ceil().min((h.saturating_sub(1)) as f64) as usize;
    let area = (p1.0 - p0.0) * (p2.1 - p0.1) - (p1.1 - p0.1) * (p2.0 - p0.0);
    if area.abs() < 1e-6 {
        return;
    }
    let inv = 1.0 / area;
    for y in min_y..=max_y {
        let py = y as f64 + 0.5;
        for x in min_x..=max_x {
            let px = x as f64 + 0.5;
            let w0 = ((p1.0 - px) * (p2.1 - py) - (p1.1 - py) * (p2.0 - px)) * inv;
            let w1 = ((p2.0 - px) * (p0.1 - py) - (p2.1 - py) * (p0.0 - px)) * inv;
            let w2 = 1.0 - w0 - w1;
            if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
                let p = (y * w + x) * 3;
                rgb[p..p + 3].copy_from_slice(&col);
            }
        }
    }
}

fn draw_text_plain(
    rgb: &mut [u8],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    text: &str,
    col: [u8; 3],
    scale: usize,
) {
    for (ci, ch) in text.chars().enumerate() {
        let Some(glyph) = BASIC_FONTS.get(ch) else {
            continue;
        };
        let gx = x0 + ci * 8 * scale;
        for (row, bits) in glyph.iter().enumerate() {
            for col_i in 0..8 {
                if (bits >> col_i) & 1 != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            set_px(
                                rgb,
                                w,
                                h,
                                (gx + col_i * scale + sx) as i32,
                                (y0 + row * scale + sy) as i32,
                                col,
                            );
                        }
                    }
                }
            }
        }
    }
}

fn draw_text_box(rgb: &mut [u8], w: usize, h: usize, x0: usize, y0: usize, text: &str, scale: usize) {
    let pad = 4 * scale;
    let bw = text.chars().count() * 8 * scale + pad * 2;
    let bh = 8 * scale + pad * 2;
    for y in y0..(y0 + bh).min(h) {
        for x in x0..(x0 + bw).min(w) {
            let p = (y * w + x) * 3;
            rgb[p..p + 3].copy_from_slice(&[42, 46, 54]);
        }
    }
    draw_text_plain(rgb, w, h, x0 + pad, y0 + pad, text, [245, 245, 248], scale);
}
