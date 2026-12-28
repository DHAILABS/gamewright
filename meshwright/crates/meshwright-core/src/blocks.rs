use crate::building::{compute_wall_frame, resolve_openings, Opening, ResolvedOpening};
use crate::chip::chip_part;
use crate::material::MaterialSpec;
use crate::math::{Color, DetRng, Mat3, RigidTransform, Vec3};
use crate::outline::OutlineOverride;
use crate::scene::{
    validate_finite, validate_name, validate_non_negative_finite, validate_positive_finite, Group,
    Part, PartKind, Primitive, SceneNode,
};
use crate::texture::{darken_color, TextureKind};
use crate::toon::DetailTag;

/// Texture option passed to `mw.blocks(..., texture=...)` or `mw.course(..., texture=...)`.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockTextureOption {
    pub kind: TextureKind,
    pub scale: f64,
    pub scale_explicit: bool,
    pub strength: f64,
    pub accent: Option<Color>,
    pub seed: Option<i64>,
}

impl BlockTextureOption {
    pub fn from_kind(kind: TextureKind) -> Self {
        Self {
            kind,
            scale: 1.0,
            scale_explicit: false,
            strength: 1.0,
            accent: None,
            seed: None,
        }
    }
}

/// Per-course configuration for `mw.blocks(..., courses=[mw.course(...), ...])`.
#[derive(Debug, Clone, PartialEq)]
pub struct CourseSpec {
    pub height: f64,
    pub stand_out: f64,
    pub color: Option<Color>,
    pub texture: Option<BlockTextureOption>,
    pub material: Option<MaterialSpec>,
    pub block_length: Option<(f64, f64)>,
}

impl CourseSpec {
    pub fn new(
        height: f64,
        stand_out: f64,
        color: Option<Color>,
        texture: Option<BlockTextureOption>,
        block_length: Option<(f64, f64)>,
    ) -> Result<Self, String> {
        Self::new_with_material(height, stand_out, color, texture, None, block_length)
    }

    pub fn new_with_material(
        height: f64,
        stand_out: f64,
        color: Option<Color>,
        texture: Option<BlockTextureOption>,
        material: Option<MaterialSpec>,
        block_length: Option<(f64, f64)>,
    ) -> Result<Self, String> {
        validate_positive_finite("height", height)?;
        validate_finite("stand_out", stand_out)?;
        if let Some((lo, hi)) = block_length {
            validate_positive_finite("block_length[0]", lo)?;
            validate_positive_finite("block_length[1]", hi)?;
            if hi < lo {
                return Err(format!(
                    "block_length: max ({hi}) must be >= min ({lo})"
                ));
            }
        }
        Ok(Self {
            height,
            stand_out,
            color,
            texture,
            material,
            block_length,
        })
    }
}

/// Masonry bond pattern for `mw.blocks`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BondKind {
    Running,
    Stack,
    Random,
}

impl BondKind {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "running" => Ok(Self::Running),
            "stack" => Ok(Self::Stack),
            "random" => Ok(Self::Random),
            _ => Err(format!(
                "bond: invalid bond pattern {raw:?}; expected 'running', 'stack', or 'random'"
            )),
        }
    }
}

/// Build a wall of coursed blocks between `start` and `end`, with a dark mortar core
/// (`<name>_core`) and one merged part per course (`<name>_c1`, `<name>_c2`, ...).
#[allow(clippy::too_many_arguments)]
pub fn build_blocks_group(
    start: Vec3,
    end: Vec3,
    height: f64,
    courses: Vec<CourseSpec>,
    depth: f64,
    color: Color,
    shades: Option<Vec<Color>>,
    block_length: (f64, f64),
    joint: f64,
    bond: BondKind,
    stand_out: f64,
    chip_amount: f64,
    openings: &[Opening],
    texture: Option<BlockTextureOption>,
    seed: i64,
    build_seed: i64,
    name: String,
) -> Result<Group, String> {
    validate_name("name", &name)?;
    validate_positive_finite("height", height)?;
    validate_positive_finite("depth", depth)?;
    validate_non_negative_finite("joint", joint)?;
    validate_finite("stand_out", stand_out)?;
    validate_non_negative_finite("chip", chip_amount)?;
    validate_positive_finite("block_length[0]", block_length.0)?;
    validate_positive_finite("block_length[1]", block_length.1)?;
    if block_length.1 < block_length.0 {
        return Err(format!(
            "block_length: max ({}) must be >= min ({})",
            block_length.1, block_length.0
        ));
    }
    if courses.is_empty() {
        return Err("courses: must specify at least 1 course".to_string());
    }
    if let Some(ref sh) = shades {
        if sh.is_empty() {
            return Err("shades: must contain at least one colour or be None".to_string());
        }
    }

    let sum_h: f64 = courses.iter().map(|c| c.height).sum();
    if (sum_h - height).abs() > 1e-3 {
        return Err(format!(
            "courses: course heights sum to {sum_h:.4} m, which does not match height {height:.4} m"
        ));
    }

    let (u_dir, v_dir, f_dir, length) = compute_wall_frame("blocks", start, end)?;
    let wall_label = format!("blocks {name:?}");
    let resolved_openings = resolve_openings(&wall_label, length, height, openings)?;
    let rot = Mat3::from_columns(u_dir, v_dir, f_dir);

    let mut children: Vec<SceneNode> = Vec::with_capacity(courses.len() + 1);

    // 1. Dark mortar core box/wall behind the blocks filling every joint (and respecting openings).
    let mortar_recess = (joint * 1.15).min(depth * 0.22);
    let core_thickness = (depth - 2.0 * mortar_recess).max(depth * 0.5).max(1e-3);
    let core_dark = darken_color(&color, 0.38);
    let core_name = format!("{name}_core");
    let core_wall = Part::new_wall(
        start,
        end,
        height,
        core_thickness,
        core_dark.clone(),
        openings.to_vec(),
        Some(core_name.clone()),
    )?;
    // Bake core so its palette_colors record the caller's base `color` (avoiding off_palette
    // warnings from the automatically darkened mortar tone).
    let mut core_pm = core_wall.build_mesh(core_name.clone(), String::new());
    core_pm.palette_colors = vec![color.clone()];
    let core_part = Part {
        name: Some(core_name),
        kind: PartKind::Wall,
        primitive: Primitive::Baked {
            triangles: core_pm.triangles,
            colors: core_pm.colors,
            palette_colors: core_pm.palette_colors,
            textures: core_pm.textures,
            has_baked_smooth: core_pm.is_smooth,
            pinch_points: core_pm.pinch_points,
            curved_info: core_pm.curved_info,
        },
        color: core_dark,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: None,
        material: None,
        baked_materials: Vec::new(),
        baked_tri_materials: Vec::new(),
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: None,
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        soft_covers: Vec::new(),
        cover_shell: None,
        baked_meta: None,
        decals: Vec::new(),
        stains: Vec::new(),
        auto_far_budget: None,
        game: crate::scene::PartGameMeta::fresh(),
    };
    children.push(SceneNode::Part(core_part));

    let mut rng = DetRng::new(seed);
    let stack_lengths = partition_course_lengths(length, block_length.0, block_length.1, &mut rng);
    let half_j = joint * 0.5;
    let mut y_cursor = 0.0_f64;

    // 2. Build each course bottom-up and merge its blocks into `<name>_c<n>`.
    for (ci, course) in courses.iter().enumerate() {
        let course_h = course.height;
        let y_bot = y_cursor;
        let y_top = if ci + 1 == courses.len() {
            height
        } else {
            y_cursor + course_h
        };
        y_cursor = y_top;

        // Horizontal mortar insets: flush at floor (course 0) and top (last course), joint/2 between courses.
        let v0 = if ci == 0 { y_bot } else { y_bot + half_j };
        let v1 = if ci + 1 == courses.len() {
            y_top
        } else {
            y_top - half_j
        };
        if v1 <= v0 + 1e-5 {
            continue;
        }

        let eff_bl = course.block_length.unwrap_or(block_length);
        let eff_stand_out = if course.stand_out != 0.0 {
            course.stand_out
        } else {
            stand_out
        };
        let eff_tex = course.texture.as_ref().or(texture.as_ref());

        // Compute block spans `(u0, u1, inset_left, inset_right)` along `[0, length]`.
        let spans = match bond {
            BondKind::Stack => {
                let lens = if course.block_length.is_some() {
                    partition_course_lengths(length, eff_bl.0, eff_bl.1, &mut rng)
                } else {
                    stack_lengths.clone()
                };
                spans_from_lengths(&lens, 0.0)
            }
            BondKind::Running => {
                let lens = partition_course_lengths(length, eff_bl.0, eff_bl.1, &mut rng);
                let offset = if ci % 2 == 1 { lens[0] * 0.5 } else { 0.0 };
                spans_from_lengths(&lens, offset)
            }
            BondKind::Random => {
                let lens = partition_course_lengths(length, eff_bl.0, eff_bl.1, &mut rng);
                let offset = rng.next_f64() * lens[0];
                spans_from_lengths(&lens, offset)
            }
        };

        let block_depth = (depth + eff_stand_out).max(1e-3);
        // Back face stays at -depth/2; front face sits at +depth/2 + eff_stand_out.
        let block_f_center = eff_stand_out * 0.5;

        let mut course_blocks: Vec<SceneNode> = Vec::new();
        let mut prev_shade_idx: Option<usize> = None;

        for (bi, (raw_u0, raw_u1, inset_l, inset_r)) in spans.into_iter().enumerate() {
            let bu0 = if inset_l { raw_u0 + half_j } else { raw_u0 };
            let bu1 = if inset_r { raw_u1 - half_j } else { raw_u1 };
            if bu1 <= bu0 + 1e-4 {
                continue;
            }

            // Pick block colour (course explicit colour > shades without adjacent duplicates > base colour).
            let blk_color = if let Some(ref cc) = course.color {
                cc.clone()
            } else if let Some(ref sh) = shades {
                let idx = if sh.len() == 1 {
                    0
                } else {
                    let mut cand = rng.next_usize(sh.len());
                    if Some(cand) == prev_shade_idx {
                        cand = (cand + 1 + rng.next_usize(sh.len() - 1)) % sh.len();
                    }
                    cand
                };
                prev_shade_idx = Some(idx);
                sh[idx].clone()
            } else {
                color.clone()
            };

            // Cut this block cleanly around any openings.
            let sub_rects = subtract_openings([bu0, bu1, v0, v1], &resolved_openings);
            for (si, [ru0, ru1, rv0, rv1]) in sub_rects.into_iter().enumerate() {
                let bw = ru1 - ru0;
                let bh = rv1 - rv0;
                if bw <= 1e-4 || bh <= 1e-4 {
                    continue;
                }
                let u_mid = 0.5 * (ru0 + ru1);
                let v_mid = 0.5 * (rv0 + rv1);
                let center = start
                    .add(u_dir.scale(u_mid))
                    .add(v_dir.scale(v_mid))
                    .add(f_dir.scale(block_f_center));

                let mut blk = Part {
                    name: Some(format!("{name}_c{}_b{}_{}", ci + 1, bi + 1, si + 1)),
                    kind: PartKind::Box,
                    primitive: Primitive::Box {
                        width: bw,
                        height: bh,
                        depth: block_depth,
                        taper: (1.0, 1.0),
                        bevel: None,
                        round: false,
                        wall: None,
                        open: None,
                    },
                    color: blk_color.clone(),
                    transform: RigidTransform {
                        rot,
                        translation: center,
                    },
                    joint: None,
                    texture: None,
                    material: course.material.clone(),
                    baked_materials: Vec::new(),
                    baked_tri_materials: Vec::new(),
                    from_copy_op: false,
                    is_mirrored_copy: false,
                    deforms: Vec::new(),
                    smooth_crease: None,
                    skin_binding: None,
                    detail_tag: DetailTag::Main,
                    outline: OutlineOverride::Inherit,
                    glow: None,
                    needs_general_unwrap: false,
                    is_displaced: false,
                    split_volume_ratio: None,
                    bake_source: None,
                    soft_covers: Vec::new(),
                    cover_shell: None,
                    baked_meta: None,
                    decals: Vec::new(),
                    stains: Vec::new(),
                    auto_far_budget: None,
                    game: crate::scene::PartGameMeta::fresh(),
                };

                if let Some(tex_opt) = eff_tex {
                    blk = blk.texture_with_scale_mode(
                        tex_opt.kind,
                        tex_opt.scale,
                        tex_opt.scale_explicit,
                        tex_opt.strength,
                        tex_opt.accent.clone(),
                        tex_opt.seed,
                        build_seed,
                    )?;
                }

                if chip_amount > 0.0 {
                    let chip_seed = DetRng::derive_seed(
                        seed,
                        &format!("{name}_c{}_b{}_{}", ci + 1, bi + 1, si + 1),
                    );
                    blk = chip_part(&blk, chip_amount, 0.5, Some(chip_seed), build_seed)?;
                }

                course_blocks.push(SceneNode::Part(blk));
            }
        }

        if !course_blocks.is_empty() {
            let course_name = format!("{name}_c{}", ci + 1);
            let merged_course = Part::merge(course_name, course_blocks)?;
            children.push(SceneNode::Part(merged_course));
        }
    }

    Group::new(name, children)
}

/// Partition `length` into block lengths within `[min_l, max_l]` summing to exact `length`.
/// Because every course's blocks sum exactly to the piece length, running bond continues
/// cleanly across a tile seam when two pieces sit end to end.
pub fn partition_course_lengths(
    length: f64,
    min_l: f64,
    max_l: f64,
    rng: &mut DetRng,
) -> Vec<f64> {
    let avg_l = 0.5 * (min_l + max_l);
    let n_min = (length / max_l).ceil().max(1.0) as usize;
    let n_max = (length / min_l).floor().max(1.0) as usize;

    let n = if n_min <= n_max {
        // Choose an integer count in [n_min, n_max], slightly favouring counts near length/avg_l.
        n_min + rng.next_usize(n_max - n_min + 1)
    } else {
        // Wall length is shorter than min_l or falls in an infeasible gap: use closest count.
        (length / avg_l).round().max(1.0) as usize
    };

    if n == 1 {
        return vec![length];
    }

    let eff_min = if n_min <= n_max { min_l } else { (length / n as f64) * 0.75 };
    let eff_max = if n_min <= n_max { max_l } else { (length / n as f64) * 1.25 };

    // Start with seeded lengths in [eff_min, eff_max], then project onto exact sum == length.
    let mut lens: Vec<f64> = (0..n)
        .map(|_| eff_min + rng.next_f64() * (eff_max - eff_min))
        .collect();

    for _ in 0..8 {
        let sum: f64 = lens.iter().sum();
        let diff = length - sum;
        if diff.abs() <= 1e-12 {
            break;
        }
        // Distribute `diff` across elements with headroom in the needed direction.
        let mut headroom = vec![0.0_f64; n];
        let mut total_head = 0.0_f64;
        for i in 0..n {
            let h = if diff > 0.0 {
                (eff_max - lens[i]).max(0.0)
            } else {
                (lens[i] - eff_min).max(0.0)
            };
            headroom[i] = h;
            total_head += h;
        }
        if total_head <= 1e-12 {
            let uniform = length / (n as f64);
            for l in &mut lens {
                *l = uniform;
            }
            break;
        }
        let frac = (diff.abs() / total_head).min(1.0);
        let sign = diff.signum();
        for i in 0..n {
            lens[i] += sign * headroom[i] * frac;
        }
    }

    // Absorb any residual floating-point rounding in the last block.
    let prefix_sum: f64 = lens[..n - 1].iter().sum();
    lens[n - 1] = (length - prefix_sum).max(1e-4);
    lens
}

/// Convert exact-sum block lengths and an optional cyclic `offset` in `[0, lens[0])` into
/// `(u0, u1, inset_left, inset_right)` spans along `[0, length]`.
/// When `offset > 0`, the first block is split across the tile seam (`u = 0` and `u = length`)
/// with flush edges (`inset_left = false` at 0, `inset_right = false` at `length`), so two
/// tiled pieces form a seamless full-length block across the seam!
fn spans_from_lengths(lens: &[f64], offset: f64) -> Vec<(f64, f64, bool, bool)> {
    let total: f64 = lens.iter().sum();
    let mut out = Vec::with_capacity(lens.len() + 1);

    if offset <= 1e-6 || offset >= lens[0] - 1e-6 {
        let mut cursor = 0.0_f64;
        for &l in lens {
            let next = (cursor + l).min(total);
            out.push((cursor, next, true, true));
            cursor = next;
        }
        return out;
    }

    // First partial block `[0, offset]` flush at u = 0
    out.push((0.0, offset, false, true));
    let mut cursor = offset;
    for &l in &lens[1..] {
        let next = (cursor + l).min(total);
        out.push((cursor, next, true, true));
        cursor = next;
    }
    // Closing partial block `[cursor, total]` flush at u = total; together with `[0, offset]` it equals `lens[0]`.
    if total - cursor > 1e-6 {
        out.push((cursor, total, true, false));
    }
    out
}

/// Subtract axis-aligned openings from a single `[u0, u1, v0, v1]` block rectangle.
fn subtract_openings(rect: [f64; 4], openings: &[ResolvedOpening]) -> Vec<[f64; 4]> {
    let mut pieces = vec![rect];
    for op in openings {
        let mut next = Vec::with_capacity(pieces.len());
        for [u0, u1, v0, v1] in pieces {
            // No overlap?
            if op.u_max <= u0 + 1e-9
                || op.u_min >= u1 - 1e-9
                || op.v_max <= v0 + 1e-9
                || op.v_min >= v1 - 1e-9
            {
                next.push([u0, u1, v0, v1]);
                continue;
            }
            // Left remainder
            if op.u_min > u0 + 1e-5 {
                next.push([u0, op.u_min.min(u1), v0, v1]);
            }
            // Right remainder
            if op.u_max < u1 - 1e-5 {
                next.push([op.u_max.max(u0), u1, v0, v1]);
            }
            let mu0 = u0.max(op.u_min);
            let mu1 = u1.min(op.u_max);
            if mu1 > mu0 + 1e-5 {
                // Bottom remainder below sill
                if op.v_min > v0 + 1e-5 {
                    next.push([mu0, mu1, v0, op.v_min.min(v1)]);
                }
                // Top remainder above lintel
                if op.v_max < v1 - 1e-5 {
                    next.push([mu0, mu1, op.v_max.max(v0), v1]);
                }
            }
        }
        pieces = next;
    }
    pieces
}
