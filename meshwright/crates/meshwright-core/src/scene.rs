use std::collections::{BTreeMap, HashMap, HashSet};
use std::f64::consts::PI;
use std::sync::Arc;

use crate::anim::Clip;
use crate::building::{
    compute_wall_frame, decompose_wall, resolve_openings, swap_mirror_name, Opening,
    ResolvedOpening, WallSideDir, WallSideQuad,
};
use crate::chip::{chip_group, chip_part};
use crate::collision::{ColliderSpec, CollisionMode, PartCollisionKind};
use crate::cloth::{
    ClothEdge, ClothPinSpec, ClothSpec, CutEdgeShape, CutEdgeSpec, FraySpec, PinToSpec, TearSpec,
};
use crate::cover::{
    resolve_single_part_covers, CoverOp,
    CoverShellMeta, CoverShellSpec, DeferredPartCoverMeta,
};
use crate::stain::StainOp;
use crate::curves::{
    apply_deforms, bounds_of_triangles, box_edge_path, build_beveled_box_local,
    build_beveled_extrude_local, build_hollow_box_local, build_hollow_extrude_local,
    build_sweep_local, build_tube_local, compute_along_fractions, hollow_lathe_profile,
    path_to_lathe_profile, push_tri, sample_smooth_profile, CurvePath, CurvedSurfaceInfo,
    DeformOp, DetailLevel, OpenFace, ShadingMode,
};
use crate::decal::{DecalLayer, DecalPlacement, DecalSpec};
use crate::glow::GlowSpec;
use crate::image::ImageSpec;
use crate::instancing::next_part_source_id;
use crate::lod::LodConfig;
use crate::look::LookConfig;
use crate::material::MaterialSpec;
use crate::morph::{
    poly_layouts_match, resolve_cage_verts_morph, resolve_poly_cage_morph, resolve_scale_morph,
    resolve_tri_verts_morph,
    resolve_target_mesh_morph, MorphSource, MorphSpec, ResolvedMorphTarget,
};
use crate::math::{
    validate_and_triangulate_polygon, value_noise_3d, Aabb, Anchor, Color, Direction, Mat3,
    Palette, RigidTransform, Vec3,
};
use crate::outline::OutlineOverride;
use crate::neutral::{validate_masks, MaskChannel};
use crate::painted::PaintedConfig;
use crate::rig::{
    build_loft_rings, build_loft_triangles, compute_part_skin_data, loft_triangle_count,
    PartSkinData, Section, Skeleton, SkinBinding,
};
use crate::reduce::{reduce_group, reduce_part, MIN_REDUCE_TRIANGLES};
use crate::rock::{
    displace_group_with_kind, displace_part_with_kind, facet_group, facet_part, split_group,
    split_part, subdivide_group, subdivide_part, DisplaceKind,
};
use crate::settle::{
    build_coil_centerline, build_rope_mesh_triangles, resolve_scene_ropes, settle_rope_polyline,
    ColliderBvh, ColliderTri, RopePrimitive, RopeSettleSpec, SoftKind, SoftMeshMeta,
};
use crate::smooth::compute_smooth_normals;
use crate::stuffed::{build_stuffed_mesh, StuffedParams};
use crate::style::StyleKind;
use crate::texture::{
    auto_tile_repeat, GrimeSpec, StreaksSpec, TextureKind, TextureSpec, BASE_REPEAT_M,
};
use crate::toon::{DetailTag, OmittedPartReport, ToonConfig, TOON_DEFAULT_CURVED_CREASE_DEG};
use crate::uv::{
    box_project_tri, dominant_axis, lathe_cap_uv, lathe_profile_arc_lengths, lathe_side_u_span,
    lathe_uv_circumference, longest_aabb_axis, wood_project_tri,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    Box,
    Lathe,
    Cylinder,
    Band,
    Rod,
    Extrude,
    Wall,
    Tube,
    Sweep,
    Loft,
    Merged,
    Cloth,
    Stuffed,
    Rope,
    Rock,
    Blob,
    Cage,
    /// Slice 26: a heightfield ground from `mw.terrain`; `tile` is `TileAxes::code()`.
    Terrain { tile: u8 },
}

impl PartKind {
    /// A stable number per kind (the declaration order, as `kind as u64` gave before slice 26).
    pub fn code(self) -> u64 {
        match self {
            Self::Box => 0,
            Self::Lathe => 1,
            Self::Cylinder => 2,
            Self::Band => 3,
            Self::Rod => 4,
            Self::Extrude => 5,
            Self::Wall => 6,
            Self::Tube => 7,
            Self::Sweep => 8,
            Self::Loft => 9,
            Self::Merged => 10,
            Self::Cloth => 11,
            Self::Stuffed => 12,
            Self::Rope => 13,
            Self::Rock => 14,
            Self::Blob => 15,
            Self::Cage => 16,
            Self::Terrain { tile } => 17 + ((tile as u64) << 8),
        }
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Lathe => "lathe",
            Self::Cylinder => "cylinder",
            Self::Band => "band",
            Self::Rod => "rod",
            Self::Extrude => "extrude",
            Self::Wall => "wall",
            Self::Tube => "tube",
            Self::Sweep => "sweep",
            Self::Loft => "loft",
            Self::Merged => "merged",
            Self::Cloth => "cloth",
            Self::Stuffed => "stuffed",
            Self::Rope => "rope",
            Self::Rock => "rock",
            Self::Blob => "blob",
            Self::Cage => "cage",
            Self::Terrain { .. } => "terrain",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JointKind {
    Hinge,
    Slider,
    Spin,
}

impl JointKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hinge => "hinge",
            Self::Slider => "slider",
            Self::Spin => "spin",
        }
    }

    pub fn unit_str(self) -> &'static str {
        match self {
            Self::Hinge | Self::Spin => "deg",
            Self::Slider => "m",
        }
    }
}

/// A joint attached to a Part or Group (at most one per shape).
#[derive(Debug, Clone, PartialEq)]
pub struct Joint {
    pub kind: JointKind,
    /// Pivot point in asset space (becomes the glTF node origin).
    pub pivot: Vec3,
    /// Unit axis vector in asset space (rotation axis for hinge, slide direction for slider).
    pub axis: Vec3,
    pub min: f64,
    pub max: f64,
}

impl Joint {
    pub fn new_hinge(pivot: Vec3, about: Direction, min: f64, max: f64) -> Result<Self, String> {
        validate_finite("min", min)?;
        validate_finite("max", max)?;
        if max <= min {
            return Err(format!(
                "max: invalid range [min={min}, max={max}]; max must be greater than min (to reverse direction, flip 'about' or pass min < max)"
            ));
        }
        Ok(Self {
            kind: JointKind::Hinge,
            pivot,
            axis: about.unit_vec(),
            min,
            max,
        })
    }

    pub fn new_slider(pivot: Vec3, toward: Direction, min: f64, max: f64) -> Result<Self, String> {
        validate_finite("min", min)?;
        validate_finite("max", max)?;
        if max <= min {
            return Err(format!(
                "max: invalid range [min={min}, max={max}]; max must be greater than min"
            ));
        }
        Ok(Self {
            kind: JointKind::Slider,
            pivot,
            axis: toward.unit_vec(),
            min,
            max,
        })
    }

    pub fn new_spin(pivot: Vec3, about: Direction) -> Result<Self, String> {
        Ok(Self {
            kind: JointKind::Spin,
            pivot,
            axis: about.unit_vec(),
            min: 0.0,
            max: 360.0,
        })
    }

    pub fn translate(&self, delta: Vec3) -> Self {
        Self {
            kind: self.kind,
            pivot: self.pivot.add(delta),
            axis: self.axis,
            min: self.min,
            max: self.max,
        }
    }

    pub fn rotate_around(&self, rot_axis: Vec3, degrees: f64, rot_pivot: Vec3) -> Self {
        let r = Mat3::from_axis_angle_deg(rot_axis, degrees);
        let new_pivot = r.mul_vec(self.pivot.sub(rot_pivot)).add(rot_pivot);
        let new_axis = r.mul_vec(self.axis).normalize();
        Self {
            kind: self.kind,
            pivot: new_pivot,
            axis: new_axis,
            min: self.min,
            max: self.max,
        }
    }

    /// Reflect this joint across the plane through `at` with normal `normal`.
    /// Hinges are axial vectors (pseudovectors), so their rotation axis flips sign (`-R * axis`)
    /// keeping mirrored doors opening outward with `min < max`.
    pub fn reflect(&self, normal: Vec3, at: Vec3) -> Self {
        let r = Mat3::reflection(normal);
        let new_pivot = r.mul_vec(self.pivot.sub(at)).add(at);
        let reflected = r.mul_vec(self.axis).normalize();
        let new_axis = match self.kind {
            JointKind::Hinge | JointKind::Spin => reflected.scale(-1.0),
            JointKind::Slider => reflected,
        };
        Self {
            kind: self.kind,
            pivot: new_pivot,
            axis: new_axis,
            min: self.min,
            max: self.max,
        }
    }

    /// Apply this joint at its moved pose (`max` for hinge/slider, 90 deg quarter-turn for spin).
    pub fn apply_max_onto(&self, acc: RigidTransform) -> RigidTransform {
        self.apply_with_spin_angle_onto(acc, 90.0)
    }

    /// Apply this joint at `max` (for hinge/slider) or `spin_deg` (for spin).
    pub fn apply_with_spin_angle_onto(&self, acc: RigidTransform, spin_deg: f64) -> RigidTransform {
        let pivot_w = acc.transform_point(self.pivot);
        let axis_w = acc.transform_normal(self.axis);
        match self.kind {
            JointKind::Hinge => acc.rotate_around(axis_w, self.max, pivot_w),
            JointKind::Slider => acc.translate(axis_w.scale(self.max)),
            JointKind::Spin => acc.rotate_around(axis_w, spin_deg, pivot_w),
        }
    }
}

/// An immutable named attachment point with a facing direction (zero size).
#[derive(Debug, Clone, PartialEq)]
pub struct Socket {
    pub name: String,
    pub position: Vec3,
    pub facing: Vec3,
    pub bone: Option<String>,
}

impl Socket {
    pub fn new(name: String, position: Vec3, facing: Direction) -> Result<Self, String> {
        validate_name("name", &name)?;
        Ok(Self {
            name,
            position,
            facing: facing.unit_vec(),
            bone: None,
        })
    }

    pub fn on_bone(&self, bone_name: String) -> Result<Self, String> {
        validate_name("bone", &bone_name)?;
        let mut next = self.clone();
        next.bone = Some(bone_name);
        Ok(next)
    }

    pub fn bounds(&self) -> Aabb {
        Aabb {
            min: self.position,
            max: self.position,
        }
    }

    pub fn size(&self) -> (f64, f64, f64) {
        (0.0, 0.0, 0.0)
    }

    pub fn at(&self, _anchor: Anchor) -> Vec3 {
        self.position
    }

    pub fn translate(&self, delta: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            position: self.position.add(delta),
            facing: self.facing,
            bone: self.bone.clone(),
        }
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        let r = Mat3::from_axis_angle_deg(axis, degrees);
        Self {
            name: self.name.clone(),
            position: r.mul_vec(self.position.sub(pivot)).add(pivot),
            facing: r.mul_vec(self.facing).normalize(),
            bone: self.bone.clone(),
        }
    }

    pub fn move_by(
        &self,
        up: f64,
        down: f64,
        left: f64,
        right: f64,
        front: f64,
        back: f64,
    ) -> Self {
        self.translate(Vec3::new(left - right, up - down, front - back))
    }

    pub fn place(&self, _anchor: Anchor, at: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            position: at,
            facing: self.facing,
            bone: self.bone.clone(),
        }
    }

    pub fn turn(&self, degrees: f64, about: Direction, around: Option<Vec3>) -> Self {
        let pivot = around.unwrap_or(self.position);
        self.rotate_around(about.unit_vec(), degrees, pivot)
    }

    pub fn named(&self, name: String) -> Result<Self, String> {
        validate_name("name", &name)?;
        Ok(Self {
            name,
            position: self.position,
            facing: self.facing,
            bone: self.bone.clone(),
        })
    }

    pub fn reflect(&self, normal: Vec3, at: Vec3, new_name: String) -> Self {
        let r = Mat3::reflection(normal);
        Self {
            name: new_name,
            position: r.mul_vec(self.position.sub(at)).add(at),
            facing: r.mul_vec(self.facing).normalize(),
            bone: self.bone.clone(),
        }
    }

    pub fn mirrored(
        &self,
        across: Direction,
        at: Vec3,
        name: Option<String>,
    ) -> Result<Self, String> {
        let new_name = match name {
            Some(n) => {
                validate_name("name", &n)?;
                n
            }
            None => swap_mirror_name(&self.name, across),
        };
        Ok(self.reflect(across.unit_vec(), at, new_name))
    }

    pub fn with_suffix(&self, idx: usize) -> Self {
        Self {
            name: format!("{}_{idx}", self.name),
            position: self.position,
            facing: self.facing,
            bone: self.bone.clone(),
        }
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            position: mat.mul_vec(self.position.sub(pivot)).add(pivot).add(translate),
            facing: mat.mul_vec(self.facing).normalize(),
            bone: self.bone.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Primitive {
    Box {
        width: f64,
        height: f64,
        depth: f64,
        taper: (f64, f64),
        bevel: Option<f64>,
        round: bool,
        wall: Option<f64>,
        open: Option<OpenFace>,
    },
    Lathe {
        /// Profile points `(radius, height)` normalized so `profile[0].1 == 0.0` (used for preview & band).
        profile: Vec<(f64, f64)>,
        /// Explicit sides, or `None` to use the legacy default (8) unless Asset.detail is set.
        sides: Option<usize>,
        /// True if `profile` should be interpolated with a smooth centripetal Catmull-Rom curve.
        smooth_profile: bool,
        /// Optional `CurvePath` used directly as the lathe profile.
        path_profile: Option<CurvePath>,
        /// Optional wall thickness for a hollow lathe open at the off-axis end.
        wall: Option<f64>,
        /// Per-side colours, cycling around sides 0..sides (side 0 faces front, going toward left).
        side_colors: Vec<Color>,
        /// Cap colour (defaults to `side_colors[0]`).
        cap_color: Color,
        /// Centring offset subtracted from raw canonical lathe points so the un-transformed
        /// bounding box is centred at (0, 0, 0).
        center_offset: Vec3,
    },
    Rod {
        length: f64,
        radius: f64,
        /// Explicit sides, or `None` to use the legacy default (8) unless Asset.detail is set.
        sides: Option<usize>,
    },
    Extrude {
        /// Centred 2D CCW simple polygon vertices in (left=+X, up=+Y).
        points: Vec<(f64, f64)>,
        /// Triangulated CCW face indices (exact `n - 2` triangles).
        face_tris: Vec<[usize; 3]>,
        /// Extrusion depth along front-back (Z).
        depth: f64,
        bevel: Option<f64>,
        round: bool,
        wall: Option<f64>,
        open: Option<OpenFace>,
    },
    Wall {
        length: f64,
        height: f64,
        thickness: f64,
        openings: Vec<ResolvedOpening>,
        /// Solid rectangles `[u0, u1, v0, v1]` on front/back wall faces.
        face_rects: Vec<[f64; 4]>,
        /// Boundary and opening reveal quads.
        side_quads: Vec<WallSideQuad>,
    },
    Tube {
        path: CurvePath,
        radii: Vec<f64>,
        sides: Option<usize>,
        caps: bool,
    },
    Sweep {
        points: Vec<(f64, f64)>,
        face_tris: Vec<[usize; 3]>,
        path: CurvePath,
        twist: f64,
        caps: bool,
    },
    Loft {
        rings: Vec<Vec<Vec3>>,
        sections: Vec<Section>,
        sides: Option<usize>,
        caps: bool,
    },
    /// Baked triangle mesh produced by `merge()`, `displace()`, `gradient()`, `cover()`, or `chip()`.
    /// Vertices and normals are stored in the shape's baked space; any later transforms live in `Part.transform`.
    Baked {
        triangles: Vec<Triangle>,
        colors: Vec<Color>,
        palette_colors: Vec<Color>,
        textures: Vec<TextureSpec>,
        has_baked_smooth: bool,
        pinch_points: Vec<Vec3>,
        curved_info: Vec<CurvedSurfaceInfo>,
    },
    /// Simulated or flat rectangular cloth sheet with closed hem thickness and pattern metadata.
    Cloth(Box<ClothSpec>),
    /// Inflated and gravity-settled closed cloth volume (`mw.stuffed`).
    Stuffed {
        triangles: Vec<Triangle>,
        meta: Box<SoftMeshMeta>,
    },
    /// Coiled, twisted, or gravity-settled rope/cord (`mw.rope`, `mw.tube(..., settle=True)`).
    Rope(Box<RopePrimitive>),
    /// Quad/polygon cage produced by `mw.cage(...)`, `subdivide_smooth(...)`, or `remesh(...)`.
    Cage(Box<crate::subdiv::PolyCage>),
}

/// Linear gradient ramp preserved on `Part` / `PartMesh` so `style="neutral"` can emit
/// exact per-vertex `[0, 1]` `"gradient"` mask values even after `cover(soft > 0)` face splits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradientSpec {
    pub origin: Vec3,
    pub dir: Vec3,
    pub inv_range: f64,
}

impl GradientSpec {
    pub fn from_direction(along: Direction, lo: f64, inv_range: f64) -> Self {
        let dir = along.unit_vec();
        Self {
            origin: dir.scale(lo),
            dir,
            inv_range,
        }
    }

    pub fn transformed(&self, xform: RigidTransform) -> Self {
        Self {
            origin: xform.transform_point(self.origin),
            dir: xform.transform_normal(self.dir),
            inv_range: self.inv_range,
        }
    }

    #[inline]
    pub fn eval(&self, v: Vec3) -> f32 {
        ((v.sub(self.origin).dot(self.dir)) * self.inv_range).clamp(0.0, 1.0) as f32
    }
}

/// Preserved lathe/cylinder profile & pre-bake transform so `part.band(...)` works cleanly
/// even after `displace()`, `gradient()`, `cover()`, `chip()`, or `subdivide()`.
#[derive(Debug, Clone, PartialEq)]
pub struct LatheBandSource {
    pub profile: Vec<(f64, f64)>,
    pub sides: Option<usize>,
    pub smooth_profile: bool,
    pub path_profile: Option<CurvePath>,
    pub center_offset: Vec3,
    pub pre_transform: RigidTransform,
}

/// Recipe allowing `Asset.detail` (`low` | `medium` | `high`) to rebuild a baked `Part`
/// from its underlying primitive(s) at the asset's detail level while keeping `detail=None`
/// 100% byte-for-byte identical.
#[derive(Debug, Clone, PartialEq)]
pub enum DetailReplay {
    Displace {
        source: Box<Part>,
        amount: f64,
        scale: f64,
        eff_seed: i64,
        along: Option<Direction>,
        kind: DisplaceKind,
        edge_detail: Option<f64>,
    },
    Subdivide {
        source: Box<Part>,
        max_edge_m: f64,
    },
    Gradient {
        source: Box<Part>,
        start_color: Color,
        end_color: Color,
        along: Direction,
        start: f64,
        end: f64,
        bounds: Aabb,
    },
    Cover {
        source: Box<Part>,
        color: Color,
        facing: Direction,
        within_deg: f64,
        amount: f64,
        eff_seed: i64,
        shape_bounds: Aabb,
    },
    Chip {
        source: Box<Part>,
        amount: f64,
        corners: f64,
        eff_seed: i64,
    },
    Merge {
        parts: Vec<Part>,
    },
    /// Slice 28: `part.scale(x, y, z, around=...)`.
    Scale {
        source: Box<Part>,
        factors: Vec3,
        pivot: Vec3,
    },
}

/// Optional metadata preserved across baking operations (`displace`, `gradient`, `cover`, `chip`, `merge`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BakedMeta {
    pub lathe_band_source: Option<LatheBandSource>,
    pub detail_replay: Option<DetailReplay>,
    pub gradient_spec: Option<GradientSpec>,
    /// Per-triangle covers and stains kept from the parts of a `merge(...)` (slice 12c).
    pub cover_sets: Option<Arc<CoverSets>>,
}

/// Covers and stains that apply only to some triangles of a merged part: each merged leaf keeps
/// its own `cover(...)` and `stain(...)` operations (slice 12c).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CoverSets {
    /// One entry per distinct (covers, stains) combination.
    pub sets: Vec<CoverSet>,
    /// Index into `sets` for every triangle, in triangle order.
    pub tri_set: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CoverSet {
    pub covers: Vec<CoverOp>,
    pub stains: Vec<StainOp>,
}

impl CoverSets {
    /// True when the sets were made for exactly `n` triangles.
    pub fn fits(&self, n: usize) -> bool {
        self.tri_set.len() == n
    }

    /// Carry the sets onto a part rebuilt from `pm` when its triangles kept their order.
    pub fn carried(pm: &PartMesh, new_tri_count: usize) -> Option<Arc<CoverSets>> {
        pm.merged_covers
            .as_ref()
            .filter(|cs| cs.fits(new_tri_count))
            .cloned()
    }
}

/// Slice 19 game-engine metadata attached to every `Part` (instancing provenance,
/// per-part collision override, and morph targets).
#[derive(Debug, Clone, Default)]
pub struct PartGameMeta {
    pub source_id: u64,
    pub library_tag: u64,
    pub collision: Option<PartCollisionKind>,
    /// Slice 21: shading chosen with `part.shade(...)` (or the realistic weighted default).
    pub shade: Option<crate::shade::ShadeMode>,
    pub morphs: Vec<MorphSpec>,
    /// Slice 27b: mesh-level shape-dial work (wobble warp, flat shading), set only on a shaped
    /// copy of an asset at build time (`shape_dials::shape_asset`).
    pub shape_post: Option<Arc<crate::shape_dials::ShapePost>>,
    /// Slice 35: `part.texels(weight=, share=)`.
    pub texels: crate::texels::TexelOpts,
    /// Slice 61: precomputed skin weights transferred from a person's body (`follow_skin=True`).
    pub follow_skin: Option<Arc<crate::person::CageSkinWeights>>,
    /// Slice 63: ordered inner garment layers passed to `over=` when binding this layer.
    pub apparel_over: Option<Arc<crate::apparel_fit::ApparelLayerMeta>>,
}

impl PartialEq for PartGameMeta {
    fn eq(&self, other: &Self) -> bool {
        self.library_tag == other.library_tag
            && self.collision == other.collision
            && self.shade == other.shade
            && self.morphs == other.morphs
            && self.shape_post == other.shape_post
            && self.texels == other.texels
            && self.follow_skin == other.follow_skin
            && self.apparel_over == other.apparel_over
    }
}

impl PartGameMeta {
    pub fn fresh() -> Self {
        Self {
            source_id: next_part_source_id(),
            library_tag: 0,
            collision: None,
            shade: None,
            morphs: Vec::new(),
            shape_post: None,
            texels: crate::texels::TexelOpts::default(),
            follow_skin: None,
            apparel_over: None,
        }
    }
}

/// An immutable primitive shape in asset space.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: Option<String>,
    pub kind: PartKind,
    pub primitive: Primitive,
    /// Primary colour (for Box/Rod/Extrude, the only colour; for Lathe, `side_colors[0]`).
    pub color: Color,
    pub transform: RigidTransform,
    pub joint: Option<Joint>,
    /// Optional procedural texture attached via `.texture(...)` (with optional `.grime()` / `.streaks()`).
    pub texture: Option<TextureSpec>,
    /// Optional layered physically based material attached via `.material(...)` or `material=`.
    pub material: Option<MaterialSpec>,
    /// Per-triangle materials preserved when `merge()` joins parts with differing materials.
    pub baked_materials: Vec<MaterialSpec>,
    /// Optional per-triangle index into `baked_materials` (empty unless mixed materials were merged).
    pub baked_tri_materials: Vec<Option<usize>>,
    /// True when this part was produced by `repeat`, `around`, or `mirrored` (enables shared atlas charts).
    pub from_copy_op: bool,
    /// True when this part has an odd number of mirror reflections applied.
    pub is_mirrored_copy: bool,
    /// Local-space Bend/Twist deformations applied before `transform`.
    pub deforms: Vec<DeformOp>,
    /// Explicit crease angle in degrees if `.smooth(crease=...)` was called on this part.
    pub smooth_crease: Option<f64>,
    pub skin_binding: Option<SkinBinding>,
    /// Detail size tag (`main`, `mid`, `fine`); `toon` style omits `fine` parts and `far="auto"` drops `fine`/`mid`.
    pub detail_tag: DetailTag,
    /// Per-part toon outline width override (`Inherit`, `Off`, or `Width(m)`).
    pub outline: OutlineOverride,
    /// Optional emissive glow colour & strength attached via `.glow(color, strength)`.
    pub glow: Option<GlowSpec>,
    /// True when analytic UVs were lost (`facet`, `split`, `reduce`) so the general unwrapper runs.
    pub needs_general_unwrap: bool,
    /// True when 3D noise displacement (`displace`) has modified the surface vertices.
    pub is_displaced: bool,
    /// Fragment volume fraction relative to original shape when produced by `split()`.
    pub split_volume_ratio: Option<f64>,
    /// Optional high-detail source shape for exploded normal & occlusion baking (`bake_from`).
    pub bake_source: Option<Box<Part>>,
    /// Deferred soft cover operations resolved at asset build time against the whole-asset shelter BVH.
    pub soft_covers: Vec<CoverOp>,
    /// Deferred cover shell specification for `<part>_cover` parts resolved at asset build time.
    pub cover_shell: Option<CoverShellSpec>,
    /// Optional Slice 18 metadata preserved across baking operations (`band()` after `displace()`,
    /// `Asset.detail` propagation through baked ops, and neutral `"gradient"` mask).
    pub baked_meta: Option<Arc<BakedMeta>>,
    /// Projected or wrapped surface decals attached via `.decal(...)`.
    pub decals: Vec<DecalSpec>,
    /// Ground-contact stains attached via `.stain(...)`.
    pub stains: Vec<StainOp>,
    /// Suggested automatic far-form triangle budget when produced by `mw.rock(...)`.
    pub auto_far_budget: Option<usize>,
    /// Slice 19 game-engine metadata (instancing provenance, collision override, morph targets).
    pub game: PartGameMeta,
}

impl Part {
    pub fn new_box(
        width: f64,
        height: f64,
        depth: f64,
        color: Color,
        taper: Option<(f64, f64)>,
        name: Option<String>,
    ) -> Result<Self, String> {
        Self::new_box_ex(width, height, depth, color, taper, None, false, None, None, name)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_box_ex(
        width: f64,
        height: f64,
        depth: f64,
        color: Color,
        taper: Option<(f64, f64)>,
        bevel: Option<f64>,
        round: bool,
        wall: Option<f64>,
        open: Option<OpenFace>,
        name: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("width", width)?;
        validate_positive_finite("height", height)?;
        validate_positive_finite("depth", depth)?;
        let taper = match taper {
            None => (1.0, 1.0),
            Some((sx, sz)) => {
                validate_positive_finite("taper[0]", sx)?;
                validate_positive_finite("taper[1]", sz)?;
                (sx, sz)
            }
        };
        let bevel_opt = match bevel {
            None => None,
            Some(b) => {
                validate_finite("bevel", b)?;
                if b < 0.0 {
                    return Err(format!("bevel: invalid value {b}; must be >= 0"));
                }
                if b == 0.0 {
                    None
                } else {
                    let min_dim = width.min(height).min(depth);
                    if b * 2.0 >= min_dim - 1e-6 {
                        return Err(format!(
                            "bevel: width {b} must be strictly less than half the smallest box dimension ({})",
                            min_dim * 0.5
                        ));
                    }
                    Some(b)
                }
            }
        };
        let (wall_opt, open_opt) = match (wall, open) {
            (None, None) => (None, None),
            (None, Some(_)) => {
                return Err("open: requires wall=<thickness> to create a hollow box".to_string());
            }
            (Some(w), op) => {
                validate_positive_finite("wall", w)?;
                let face = op.unwrap_or(OpenFace::Top);
                if bevel_opt.is_some() {
                    return Err("box: cannot combine bevel= and wall= on the same box".to_string());
                }
                // Validate wall fits cleanly
                let _ = build_hollow_box_local(width, height, depth, w, face)?;
                (Some(w), Some(face))
            }
        };
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        Ok(Self {
            name,
            kind: PartKind::Box,
            primitive: Primitive::Box {
                width,
                height,
                depth,
                taper,
                bevel: bevel_opt,
                round,
                wall: wall_opt,
                open: open_opt,
            },
            color,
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
            game: PartGameMeta::fresh(),
        })
    }

    pub fn new_lathe(
        raw_profile: Vec<(f64, f64)>,
        sides: usize,
        side_colors: Vec<Color>,
        cap_color: Option<Color>,
        name: Option<String>,
    ) -> Result<Self, String> {
        Self::new_lathe_ex(
            raw_profile,
            Some(sides),
            false,
            None,
            None,
            side_colors,
            cap_color,
            name,
            PartKind::Lathe,
        )
    }

    pub fn new_cylinder(
        radius: f64,
        height: f64,
        sides: usize,
        side_colors: Vec<Color>,
        cap_color: Option<Color>,
        name: Option<String>,
    ) -> Result<Self, String> {
        Self::new_cylinder_ex(radius, height, Some(sides), side_colors, cap_color, name)
    }

    pub fn new_cylinder_ex(
        radius: f64,
        height: f64,
        sides: Option<usize>,
        side_colors: Vec<Color>,
        cap_color: Option<Color>,
        name: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("radius", radius)?;
        validate_positive_finite("height", height)?;
        Self::new_lathe_ex(
            vec![(radius, 0.0), (radius, height)],
            sides,
            false,
            None,
            None,
            side_colors,
            cap_color,
            name,
            PartKind::Cylinder,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_lathe_ex(
        raw_profile: Vec<(f64, f64)>,
        sides: Option<usize>,
        smooth_profile: bool,
        path_profile: Option<CurvePath>,
        wall: Option<f64>,
        side_colors: Vec<Color>,
        cap_color: Option<Color>,
        name: Option<String>,
        kind: PartKind,
    ) -> Result<Self, String> {
        if let Some(s) = sides {
            if s < 3 {
                return Err(format!(
                    "sides: invalid value {s}; must be an integer >= 3"
                ));
            }
        }
        if side_colors.is_empty() {
            return Err("color: colour list must contain at least one colour".to_string());
        }
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }

        let profile: Vec<(f64, f64)> = if let Some(ref cp) = path_profile {
            path_to_lathe_profile(cp, DetailLevel::Medium)?
        } else {
            if raw_profile.len() < 2 {
                return Err(format!(
                    "profile: got {} point(s); must contain at least 2 (radius, height) pairs from bottom to top",
                    raw_profile.len()
                ));
            }
            let mut any_positive_r = false;
            for (idx, &(r, h)) in raw_profile.iter().enumerate() {
                if !r.is_finite() || r < 0.0 {
                    return Err(format!(
                        "profile[{idx}]: invalid radius {r}; must be a finite number >= 0"
                    ));
                }
                if !h.is_finite() {
                    return Err(format!(
                        "profile[{idx}]: invalid height {h}; must be a finite number"
                    ));
                }
                // Slice 23b: heights may go down again (a recessed lid, an inner floor) as long as
                // the profile does not cross itself (checked below).
                if r > 0.0 {
                    any_positive_r = true;
                }
            }
            if !any_positive_r {
                return Err(
                    "profile: at least one profile point must have radius > 0".to_string(),
                );
            }
            if crate::lathe_profile::heights_decrease(&raw_profile) {
                crate::lathe_profile::check_crossings(&raw_profile, "lathe")?;
            }
            let min_h = raw_profile.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
            let max_h = raw_profile
                .iter()
                .map(|p| p.1)
                .fold(f64::NEG_INFINITY, f64::max);
            if max_h - min_h <= 1e-12 {
                return Err(
                    "profile: total height (top height - bottom height) must be > 0".to_string(),
                );
            }
            raw_profile
                .into_iter()
                .map(|(r, h)| (r, (h - min_h).max(0.0)))
                .collect()
        };

        // The centre offset only takes its height from this preview (the sides are symmetric), so
        // it keeps 8 sides: a default from the part's size would move every lathe by rounding bits.
        let preview_sides = sides.unwrap_or(8);
        let preview_prof = if smooth_profile && path_profile.is_none() {
            sample_smooth_profile(&profile, DetailLevel::Medium)
        } else {
            profile.clone()
        };
        if let Some(w) = wall {
            if path_profile.is_none() && crate::lathe_profile::heights_decrease(&profile) {
                let _ = crate::lathe_profile::hollow_recessed(&preview_prof, w)?;
            } else {
                let _ = hollow_lathe_profile(&preview_prof, w)?;
            }
        }

        let raw_pts = lathe_raw_vertices(&preview_prof, preview_sides);
        let center_offset = Aabb::from_points(&raw_pts).center();
        let primary_color = side_colors[0].clone();
        let cap = cap_color.unwrap_or_else(|| primary_color.clone());

        Ok(Self {
            name,
            kind,
            primitive: Primitive::Lathe {
                profile,
                sides,
                smooth_profile,
                path_profile,
                wall,
                side_colors,
                cap_color: cap,
                center_offset,
            },
            color: primary_color,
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
            game: PartGameMeta::fresh(),
        })
    }

    pub fn new_rod(
        start: Vec3,
        end: Vec3,
        radius: f64,
        sides: usize,
        color: Color,
        name: Option<String>,
    ) -> Result<Self, String> {
        Self::new_rod_ex(start, end, radius, Some(sides), color, name)
    }

    pub fn new_rod_ex(
        start: Vec3,
        end: Vec3,
        radius: f64,
        sides: Option<usize>,
        color: Color,
        name: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("radius", radius)?;
        if let Some(s) = sides {
            if s < 3 {
                return Err(format!(
                    "sides: invalid value {s}; must be an integer >= 3"
                ));
            }
        }
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }

        let delta = end.sub(start);
        let length = delta.length();
        if !length.is_finite() || length <= 1e-9 {
            return Err(
                "end: start and end points must be distinct (rod length must be > 0)".to_string(),
            );
        }

        let local_y = delta.scale(1.0 / length);
        let local_z = if local_y.x.abs() < 1e-9 && local_y.z.abs() < 1e-9 {
            Vec3::new(0.0, 0.0, 1.0)
        } else {
            let world_up = Vec3::new(0.0, 1.0, 0.0);
            world_up.sub(local_y.scale(world_up.dot(local_y))).normalize()
        };
        let local_x = local_y.cross(local_z).normalize();
        let rot = Mat3::from_columns(local_x, local_y, local_z);
        let mid = start.add(end).scale(0.5);

        Ok(Self {
            name,
            kind: PartKind::Rod,
            primitive: Primitive::Rod {
                length,
                radius,
                sides,
            },
            color,
            transform: RigidTransform {
                rot,
                translation: mid,
            },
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
            game: PartGameMeta::fresh(),
        })
    }

    pub fn new_extrude(
        outline: &[(f64, f64)],
        depth: f64,
        color: Color,
        name: Option<String>,
    ) -> Result<Self, String> {
        Self::new_extrude_ex(outline, depth, color, None, false, None, None, name)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_extrude_ex(
        outline: &[(f64, f64)],
        depth: f64,
        color: Color,
        bevel: Option<f64>,
        round: bool,
        wall: Option<f64>,
        open: Option<OpenFace>,
        name: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("depth", depth)?;
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        let (points, face_tris) = validate_and_triangulate_polygon(outline)?;
        let bevel_opt = match bevel {
            None => None,
            Some(b) => {
                validate_finite("bevel", b)?;
                if b < 0.0 {
                    return Err(format!("bevel: invalid value {b}; must be >= 0"));
                }
                if b == 0.0 {
                    None
                } else {
                    let _ = build_beveled_extrude_local(&points, depth, b, false, DetailLevel::Low)?;
                    Some(b)
                }
            }
        };
        let (wall_opt, open_opt) = match (wall, open) {
            (None, None) => (None, None),
            (None, Some(_)) => {
                return Err(
                    "open: requires wall=<thickness> to create a hollow extrusion".to_string(),
                );
            }
            (Some(w), op) => {
                validate_positive_finite("wall", w)?;
                let face = op.unwrap_or(OpenFace::Front);
                if bevel_opt.is_some() {
                    return Err(
                        "extrude: cannot combine bevel= and wall= on the same extrusion"
                            .to_string(),
                    );
                }
                let _ = build_hollow_extrude_local(&points, &face_tris, depth, w, face)?;
                (Some(w), Some(face))
            }
        };
        Ok(Self {
            name,
            kind: PartKind::Extrude,
            primitive: Primitive::Extrude {
                points,
                face_tris,
                depth,
                bevel: bevel_opt,
                round,
                wall: wall_opt,
                open: open_opt,
            },
            color,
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
            game: PartGameMeta::fresh(),
        })
    }

    pub fn new_tube(
        path: CurvePath,
        radius: f64,
        end_radius: Option<f64>,
        radii: Option<Vec<f64>>,
        sides: Option<usize>,
        color: Color,
        caps: bool,
        name: Option<String>,
    ) -> Result<Self, String> {
        if let Some(s) = sides {
            if s < 3 {
                return Err(format!(
                    "sides: invalid value {s}; must be an integer >= 3"
                ));
            }
        }
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        if end_radius.is_some() && radii.is_some() {
            return Err("tube: pass either end_radius or radii, not both".to_string());
        }
        let resolved_radii = if let Some(rs) = radii {
            if rs.len() < 2 {
                return Err(format!(
                    "radii: got {} value(s); must contain at least 2 radii >= 0",
                    rs.len()
                ));
            }
            for (i, &r) in rs.iter().enumerate() {
                if !r.is_finite() || r < 0.0 {
                    return Err(format!(
                        "radii[{i}]: invalid value {r}; must be a finite number >= 0"
                    ));
                }
            }
            if !rs.iter().any(|&r| r > 0.0) {
                return Err("radii: at least one radius must be > 0".to_string());
            }
            rs
        } else if let Some(er) = end_radius {
            if !radius.is_finite() || radius < 0.0 {
                return Err(format!(
                    "radius: invalid value {radius}; must be a finite number >= 0"
                ));
            }
            if !er.is_finite() || er < 0.0 {
                return Err(format!(
                    "end_radius: invalid value {er}; must be a finite number >= 0"
                ));
            }
            if radius <= 0.0 && er <= 0.0 {
                return Err("tube: radius and end_radius cannot both be 0".to_string());
            }
            vec![radius, er]
        } else {
            validate_positive_finite("radius", radius)?;
            vec![radius]
        };

        Ok(Self {
            name,
            kind: PartKind::Tube,
            primitive: Primitive::Tube {
                path,
                radii: resolved_radii,
                sides,
                caps,
            },
            color,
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
            game: PartGameMeta::fresh(),
        })
    }

    pub fn new_sweep(
        outline: &[(f64, f64)],
        path: CurvePath,
        twist: f64,
        color: Color,
        caps: bool,
        name: Option<String>,
    ) -> Result<Self, String> {
        validate_finite("twist", twist)?;
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        let (points, face_tris) = validate_and_triangulate_polygon(outline)?;
        Ok(Self {
            name,
            kind: PartKind::Sweep,
            primitive: Primitive::Sweep {
                points,
                face_tris,
                path,
                twist,
                caps,
            },
            color,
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
            game: PartGameMeta::fresh(),
        })
    }

    /// Capture lathe profile & pre-bake transform so `band()` continues to work after
    /// `displace()`, `gradient()`, `cover()`, `chip()`, or `subdivide()`.
    pub(crate) fn capture_lathe_band_source(&self) -> Option<LatheBandSource> {
        match &self.primitive {
            Primitive::Lathe {
                profile,
                sides,
                smooth_profile,
                path_profile,
                center_offset,
                ..
            } => Some(LatheBandSource {
                profile: profile.clone(),
                sides: *sides,
                smooth_profile: *smooth_profile,
                path_profile: path_profile.clone(),
                center_offset: *center_offset,
                pre_transform: self.transform,
            }),
            _ => self
                .baked_meta
                .as_ref()
                .and_then(|m| m.lathe_band_source.as_ref())
                .map(|src| LatheBandSource {
                    profile: src.profile.clone(),
                    sides: src.sides,
                    smooth_profile: src.smooth_profile,
                    path_profile: src.path_profile.clone(),
                    center_offset: src.center_offset,
                    pre_transform: self.transform.compose(src.pre_transform),
                }),
        }
    }

    /// Capture any preserved `GradientSpec` transformed into this part's current world frame.
    pub(crate) fn capture_gradient_spec(&self) -> Option<GradientSpec> {
        self.baked_meta
            .as_ref()
            .and_then(|m| m.gradient_spec)
            .map(|gs| gs.transformed(self.transform))
    }

    pub fn band(
        &self,
        lower: f64,
        upper: f64,
        thickness: f64,
        color: Color,
        name: Option<String>,
    ) -> Result<Self, BandError> {
        let Some(src) = self.capture_lathe_band_source() else {
            if matches!(self.kind, PartKind::Lathe | PartKind::Cylinder | PartKind::Band) {
                return Err(BandError::WrongPartType(
                    "band() cannot wrap a fractured or simplified lathe; call band() before facet(), split(), or reduce()".to_string(),
                ));
            }
            return Err(BandError::WrongPartType(format!(
                "band() is only supported on parts created by lathe() or cylinder(), got a {} part",
                self.kind.prefix()
            )));
        };

        let resolved_profile = if let Some(ref cp) = src.path_profile {
            path_to_lathe_profile(cp, DetailLevel::Medium).map_err(BandError::InvalidValue)?
        } else if src.smooth_profile {
            sample_smooth_profile(&src.profile, DetailLevel::Medium)
        } else {
            src.profile.clone()
        };
        let resolved_sides = src.sides.unwrap_or_else(|| default_round_sides(lathe_round_radius(&src.profile, src.path_profile.as_ref())));

        validate_finite("lower", lower).map_err(BandError::InvalidValue)?;
        validate_finite("upper", upper).map_err(BandError::InvalidValue)?;
        validate_positive_finite("thickness", thickness).map_err(BandError::InvalidValue)?;
        if let Some(ref n) = name {
            validate_name("name", n).map_err(BandError::InvalidValue)?;
        }

        let total_h = resolved_profile.last().unwrap().1;
        if lower < -1e-9 || lower > total_h + 1e-9 {
            return Err(BandError::InvalidValue(format!(
                "lower: invalid value {lower}; must be within [0, {total_h}] (height from bottom of profile)"
            )));
        }
        if upper < -1e-9 || upper > total_h + 1e-9 {
            return Err(BandError::InvalidValue(format!(
                "upper: invalid value {upper}; must be within [0, {total_h}] (height from bottom of profile)"
            )));
        }
        let lower_c = lower.clamp(0.0, total_h);
        let upper_c = upper.clamp(0.0, total_h);
        if upper_c <= lower_c + 1e-12 {
            return Err(BandError::InvalidValue(format!(
                "upper: invalid range [{lower}, {upper}]; upper must be strictly greater than lower"
            )));
        }

        let clipped = clip_profile(&resolved_profile, lower_c, upper_c);

        // Radius is the apothem (axis to middle of each flat side), so `thickness` is a plain
        // offset of the profile radius all the way round.
        let band_profile: Vec<(f64, f64)> = clipped
            .into_iter()
            .map(|(r, h)| (r + thickness, (h - lower_c).max(0.0)))
            .collect();

        let band_raw = lathe_raw_vertices(&band_profile, resolved_sides);
        let band_center_offset = Aabb::from_points(&band_raw).center();

        let shift = band_center_offset
            .add(Vec3::new(0.0, lower_c, 0.0))
            .sub(src.center_offset);
        let eff_xform = src.pre_transform;
        let band_transform = RigidTransform {
            rot: eff_xform.rot,
            translation: eff_xform.translation.add(eff_xform.rot.mul_vec(shift)),
        };

        Ok(Self {
            name,
            kind: PartKind::Band,
            primitive: Primitive::Lathe {
                profile: band_profile,
                sides: src.sides,
                smooth_profile: false,
                path_profile: None,
                wall: None,
                side_colors: vec![color.clone()],
                cap_color: color.clone(),
                center_offset: band_center_offset,
            },
            color,
            transform: band_transform,
            joint: None,
            texture: None,
            material: self.material.clone(),
            baked_materials: Vec::new(),
            baked_tri_materials: Vec::new(),
            from_copy_op: false,
            is_mirrored_copy: self.is_mirrored_copy,
            deforms: self.deforms.clone(),
            smooth_crease: self.smooth_crease,
            skin_binding: None,
            detail_tag: self.detail_tag,
            outline: self.outline,
            glow: self.glow.clone(),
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
            game: PartGameMeta::fresh(),
        })
    }

    pub fn is_lathe(&self) -> bool {
        self.capture_lathe_band_source().is_some()
    }

    pub fn bounds(&self) -> Aabb {
        let pts = self.transformed_envelope_points();
        let b = Aabb::from_points(&pts);
        // Slice 27b: a part shaped by `wobble` lies where the warp moved it.
        match self.game.shape_post.as_ref().and_then(|p| p.warp) {
            Some(w) => w.warped_bounds(b),
            None => b,
        }
    }

    pub fn size(&self) -> (f64, f64, f64) {
        self.bounds().size()
    }

    pub fn at(&self, anchor: Anchor) -> Vec3 {
        self.bounds().at(anchor)
    }

    /// Return the exact world-space start (`at_end=false`) or end (`at_end=true`) centerline point
    /// of a `Rope` primitive (for attaching nozzles, couplings, or shackles cleanly to settled ends).
    pub fn rope_endpoint(&self, at_end: bool) -> Option<Vec3> {
        if let Primitive::Rope(ref r) = self.primitive {
            let p = if at_end {
                r.centerline.last().copied()
            } else {
                r.centerline.first().copied()
            };
            p.map(|pt| self.transform.transform_point(pt))
        } else {
            None
        }
    }

    pub fn translate(&self, delta: Vec3) -> Self {
        let mut next = self.clone();
        next.transform = next.transform.translate(delta);
        if let Some(ref j) = next.joint {
            next.joint = Some(j.translate(delta));
        }
        if let Some(ref hi) = next.bake_source {
            next.bake_source = Some(Box::new(hi.translate(delta)));
        }
        if let Some(ref sb) = next.skin_binding {
            next.skin_binding = Some(sb.translate(delta));
        }
        for d in &mut next.decals {
            *d = d.translate(delta);
        }
        for m in &mut next.game.morphs {
            *m = m.translate(delta);
        }
        next
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        let mut next = self.clone();
        next.transform = next.transform.rotate_around(axis, degrees, pivot);
        if let Some(ref j) = next.joint {
            next.joint = Some(j.rotate_around(axis, degrees, pivot));
        }
        if let Some(ref hi) = next.bake_source {
            next.bake_source = Some(Box::new(hi.rotate_around(axis, degrees, pivot)));
        }
        if let Some(ref sb) = next.skin_binding {
            next.skin_binding = Some(sb.rotate_around(axis, degrees, pivot));
        }
        for d in &mut next.decals {
            *d = d.rotate_around(axis, degrees, pivot);
        }
        for m in &mut next.game.morphs {
            *m = m.rotate_around(axis, degrees, pivot);
        }
        next
    }

    pub fn apply_world_transform(&self, world: RigidTransform) -> Self {
        let mut next = self.clone();
        next.transform = RigidTransform {
            rot: world.rot.mul_mat(self.transform.rot),
            translation: world.transform_point(self.transform.translation),
        };
        if let Some(ref hi) = next.bake_source {
            next.bake_source = Some(Box::new(hi.apply_world_transform(world)));
        }
        if let Some(ref sb) = next.skin_binding {
            next.skin_binding = Some(sb.apply_world_transform(world));
        }
        for d in &mut next.decals {
            *d = d.apply_rigid(world.rot, Vec3::ZERO, world.translation);
        }
        for m in &mut next.game.morphs {
            *m = m.apply_world_transform(world);
        }
        next
    }

    pub fn move_by(
        &self,
        up: f64,
        down: f64,
        left: f64,
        right: f64,
        front: f64,
        back: f64,
    ) -> Self {
        self.translate(Vec3::new(left - right, up - down, front - back))
    }

    pub fn place(&self, anchor: Anchor, at: Vec3) -> Self {
        let current = self.at(anchor);
        self.translate(at.sub(current))
    }

    pub fn turn(&self, degrees: f64, about: Direction, around: Option<Vec3>) -> Self {
        let pivot = around.unwrap_or_else(|| self.bounds().center());
        self.rotate_around(about.unit_vec(), degrees, pivot)
    }

    pub fn named(&self, name: String) -> Result<Self, String> {
        validate_name("name", &name)?;
        let mut next = self.clone();
        next.name = Some(name);
        Ok(next)
    }

    pub fn hinge(
        &self,
        at: Vec3,
        about: Direction,
        min: f64,
        max: f64,
    ) -> Result<Self, String> {
        if self.joint.is_some() {
            return Err(
                "hinge: shape already has a joint; a Part or Group can have at most one joint"
                    .to_string(),
            );
        }
        if self.skin_binding.is_some() {
            return Err(
                "hinge: cannot add a hinge to a part bound to a bone or skinned".to_string(),
            );
        }
        let joint = Joint::new_hinge(at, about, min, max)?;
        let mut next = self.clone();
        next.joint = Some(joint);
        Ok(next)
    }

    pub fn slider(&self, toward: Direction, min: f64, max: f64) -> Result<Self, String> {
        if self.joint.is_some() {
            return Err(
                "slider: shape already has a joint; a Part or Group can have at most one joint"
                    .to_string(),
            );
        }
        if self.skin_binding.is_some() {
            return Err(
                "slider: cannot add a slider to a part bound to a bone or skinned".to_string(),
            );
        }
        let pivot = self.bounds().center();
        let joint = Joint::new_slider(pivot, toward, min, max)?;
        let mut next = self.clone();
        next.joint = Some(joint);
        Ok(next)
    }

    pub fn spin(&self, at: Vec3, about: Direction) -> Result<Self, String> {
        if self.joint.is_some() {
            return Err(
                "spin: shape already has a joint; a Part or Group can have at most one joint"
                    .to_string(),
            );
        }
        if self.skin_binding.is_some() {
            return Err(
                "spin: cannot add a spin joint to a part bound to a bone or skinned".to_string(),
            );
        }
        let joint = Joint::new_spin(at, about)?;
        let mut next = self.clone();
        next.joint = Some(joint);
        Ok(next)
    }

    pub fn smooth(&self, crease: f64) -> Result<Self, String> {
        validate_finite("crease", crease)?;
        if !(0.0..=180.0).contains(&crease) {
            return Err(format!(
                "crease: invalid value {crease}; must be between 0 and 180 degrees"
            ));
        }
        let mut next = self.clone();
        next.smooth_crease = Some(crease);
        Ok(next)
    }

    pub fn with_detail_tag(&self, tag: DetailTag) -> Self {
        let mut next = self.clone();
        next.detail_tag = tag;
        next
    }

    pub fn with_outline(&self, outline: OutlineOverride) -> Self {
        let mut next = self.clone();
        next.outline = outline;
        next
    }

    pub fn with_glow(&self, glow: GlowSpec) -> Self {
        let mut next = self.clone();
        next.glow = Some(glow);
        next
    }

    /// Set a per-part collision shape override (`"box"`, `"capsule"`, `"convex"`, `"mesh"`, or `"none"`).
    pub fn collide(&self, kind: PartCollisionKind) -> Self {
        let mut next = self.clone();
        next.game.collision = Some(kind);
        next
    }

    /// Tag this part with a deterministic library-call provenance hash (for instancing library copies).
    pub fn with_library_tag(&self, tag: u64) -> Self {
        let mut next = self.clone();
        next.game.library_tag = tag;
        next
    }

    /// Attach a named morph target built from a transformed/deformed copy of this part.
    pub fn morph_with_part(&self, name: String, mut target: Part) -> Result<Self, String> {
        validate_name("name", &name)?;
        if self.game.morphs.iter().any(|m| m.name == name) {
            return Err(format!(
                "morph: duplicate morph target name {name:?} on part {:?}",
                self.name.as_deref().unwrap_or_else(|| self.kind.prefix())
            ));
        }
        // If both base and target are polygon cages with the same world-space layout, align the
        // stored target's triangles to the base's triangulation so downstream ops like `.scale(...)`
        // (even after `detail=` replay) also preserve the base's diagonal and kept-triangle choices.
        align_cage_morph_target(self, &mut target);
        let mut next = self.clone();
        next.game.morphs.push(MorphSpec {
            name: name.clone(),
            source: MorphSource::TargetPart(Box::new(target)),
        });
        next.game.source_id = next_part_source_id();
        // Validate topology match eagerly so Python immediately gets a crisp error on mismatch.
        next.validate_morphs_at_detail(None, ShadingMode::Flat)?;
        Ok(next)
    }

    /// Attach a named morph target built by non-uniformly scaling around `anchor`.
    pub fn morph_with_scale(
        &self,
        name: String,
        scale: [f64; 3],
        anchor: Anchor,
    ) -> Result<Self, String> {
        self.morph_with_scale_at(name, scale, anchor, None, None)
    }

    /// Attach a named morph target built by non-uniformly scaling around `anchor`,
    /// optionally localized with smooth spherical falloff around `at` within `radius`.
    pub fn morph_with_scale_at(
        &self,
        name: String,
        scale: [f64; 3],
        anchor: Anchor,
        at: Option<Vec3>,
        radius: Option<f64>,
    ) -> Result<Self, String> {
        validate_name("name", &name)?;
        for (i, &s) in scale.iter().enumerate() {
            if !s.is_finite() || s <= 0.0 {
                return Err(format!(
                    "morph {name:?}: scale[{i}] = {s} must be a finite number > 0"
                ));
            }
        }
        if let Some(p) = at {
            if !p.x.is_finite() || !p.y.is_finite() || !p.z.is_finite() {
                return Err("at: coordinates must be finite".to_string());
            }
        }
        if let Some(r) = radius {
            validate_positive_finite("radius", r)?;
        }
        if radius.is_some() && at.is_none() {
            return Err(
                "morph: radius= requires at=<point> to center the localized falloff".to_string(),
            );
        }
        if self.game.morphs.iter().any(|m| m.name == name) {
            return Err(format!(
                "morph: duplicate morph target name {name:?} on part {:?}",
                self.name.as_deref().unwrap_or_else(|| self.kind.prefix())
            ));
        }
        let mut next = self.clone();
        next.game.morphs.push(MorphSpec {
            name,
            source: MorphSource::Scale {
                scale,
                anchor,
                at,
                radius,
            },
        });
        next.game.source_id = next_part_source_id();
        Ok(next)
    }

    fn validate_morphs_at_detail(
        &self,
        detail: Option<DetailLevel>,
        default_shading: ShadingMode,
    ) -> Result<(), String> {
        let label = self.name.as_deref().unwrap_or_else(|| self.kind.prefix());
        let base_pm = self.build_base_mesh_for_morph_base(
            label.to_string(),
            label.to_string(),
            detail,
            default_shading,
        );
        for spec in &self.game.morphs {
            match &spec.source {
                MorphSource::TargetPart(ref tp) => {
                    let _ = self.resolve_target_part_morph(
                        &spec.name,
                        tp,
                        &base_pm,
                        label.to_string(),
                        label.to_string(),
                        detail,
                        default_shading,
                    )?;
                }
                MorphSource::CageVerts(ref tv) => {
                    if let Primitive::Cage(ref cage) = self.primitive {
                        if tv.len() != cage.poly.verts.len() {
                            return Err(format!(
                                "morph {:?} on part {:?}: target cage has {} vertices, expected {}",
                                spec.name,
                                label,
                                tv.len(),
                                cage.poly.verts.len()
                            ));
                        }
                    } else {
                        return Err(format!(
                            "morph {:?} on part {:?}: CageVerts morph requires a Cage base part",
                            spec.name, label
                        ));
                    }
                }
                MorphSource::TriVerts(ref ts) => {
                    if ts.len() != base_pm.triangles.len() {
                        return Err(format!(
                            "morph {:?} on part {:?}: target triangle count {} != expected {}",
                            spec.name,
                            label,
                            ts.len(),
                            base_pm.triangles.len()
                        ));
                    }
                }
                MorphSource::Scale { .. } => {}
            }
        }
        Ok(())
    }

    fn resolve_target_part_morph(
        &self,
        morph_name: &str,
        target: &Part,
        base_pm: &PartMesh,
        resolved_name: String,
        path: String,
        detail: Option<DetailLevel>,
        default_shading: ShadingMode,
    ) -> Result<ResolvedMorphTarget, String> {
        if let (Some((base_poly, base_tri_verts)), Some((target_poly, _))) = (
            extract_cage_poly_and_tri_verts(self),
            extract_cage_poly_and_tri_verts(target),
        ) {
            if base_tri_verts.len() == base_pm.triangles.len() {
                return resolve_poly_cage_morph(
                    morph_name,
                    base_pm,
                    &base_poly,
                    &base_tri_verts,
                    &target_poly,
                    self.game.shade,
                );
            }
        }
        let tgt_pm = target.build_base_mesh_without_morphs(
            resolved_name,
            path,
            detail,
            default_shading,
        );
        resolve_target_mesh_morph(morph_name, base_pm, &tgt_pm)
    }

    /// True if this part is curved and should receive default smooth shading (40 deg crease)
    /// when rendered or exported in `style="toon"`.
    pub fn is_curved_for_toon(&self) -> bool {
        if self.needs_general_unwrap {
            return false;
        }
        if !self.deforms.is_empty() {
            return true;
        }
        match self.kind {
            PartKind::Lathe
            | PartKind::Cylinder
            | PartKind::Band
            | PartKind::Rod
            | PartKind::Tube
            | PartKind::Sweep
            | PartKind::Loft
            | PartKind::Cloth
            | PartKind::Stuffed
            | PartKind::Rope => true,
            PartKind::Box => matches!(self.primitive, Primitive::Box { round: true, .. }),
            PartKind::Extrude => matches!(self.primitive, Primitive::Extrude { round: true, .. }),
            PartKind::Wall | PartKind::Merged | PartKind::Rock | PartKind::Cage | PartKind::Terrain { .. } => false,
            PartKind::Blob => true,
        }
    }

    pub fn bend(
        &self,
        degrees: f64,
        along: Direction,
        toward: Direction,
        at_coord: Option<f64>,
    ) -> Result<Self, String> {
        validate_finite("degrees", degrees)?;
        let u_w = along.unit_vec();
        let v_w = toward.unit_vec();
        if u_w.dot(v_w).abs() > 1e-6 {
            return Err(format!(
                "bend: 'along' ({along:?}) and 'toward' ({toward:?}) must be perpendicular directions"
            ));
        }
        let world_bounds = self.bounds();
        self.push_bend_with_bounds(degrees, u_w, v_w, at_coord, world_bounds)
    }

    pub(crate) fn push_bend_with_bounds(
        &self,
        degrees: f64,
        u_w: Vec3,
        v_w: Vec3,
        at_coord: Option<f64>,
        world_bounds: Aabb,
    ) -> Result<Self, String> {
        let (s_min_w, s_max_w) = aabb_axis_range(world_bounds, u_w);
        let s_anchor_w = match at_coord {
            Some(c) => {
                validate_finite("at", c)?;
                c
            }
            None => s_min_w,
        };
        let v_ref_w = world_bounds.center().dot(v_w);

        let inv = self.transform.inverse();
        let u_l = inv.rot.mul_vec(u_w).normalize();
        let v_l = inv.rot.mul_vec(v_w).normalize();
        let t_dot_u = self.transform.translation.dot(u_w);
        let t_dot_v = self.transform.translation.dot(v_w);
        let op = DeformOp::Bend {
            degrees,
            along: u_l,
            toward: v_l,
            s_anchor: s_anchor_w - t_dot_u,
            s_min: s_min_w - t_dot_u,
            s_max: s_max_w - t_dot_u,
            v_ref: v_ref_w - t_dot_v,
        };
        let mut next = self.clone();
        next.deforms.push(op);
        Ok(next)
    }

    pub fn twist(&self, degrees: f64, along: Direction) -> Result<Self, String> {
        validate_finite("degrees", degrees)?;
        let u_w = along.unit_vec();
        let world_bounds = self.bounds();
        self.push_twist_with_bounds(degrees, u_w, world_bounds)
    }

    pub(crate) fn push_twist_with_bounds(
        &self,
        degrees: f64,
        u_w: Vec3,
        world_bounds: Aabb,
    ) -> Result<Self, String> {
        let (s_min_w, s_max_w) = aabb_axis_range(world_bounds, u_w);
        let center_w = world_bounds.center();
        let inv = self.transform.inverse();
        let u_l = inv.rot.mul_vec(u_w).normalize();
        let center_l = inv.transform_point(center_w);
        let t_dot_u = self.transform.translation.dot(u_w);
        let local_deg = if self.transform.is_reflected() {
            -degrees
        } else {
            degrees
        };
        let op = DeformOp::Twist {
            degrees: local_deg,
            along: u_l,
            center: center_l,
            s_min: s_min_w - t_dot_u,
            s_max: s_max_w - t_dot_u,
        };
        let mut next = self.clone();
        next.deforms.push(op);
        Ok(next)
    }

    pub fn is_box(&self) -> bool {
        matches!(self.primitive, Primitive::Box { .. })
    }

    pub fn edge(&self, which: &str) -> Result<CurvePath, String> {
        let Primitive::Box {
            width,
            height,
            depth,
            taper,
            ..
        } = &self.primitive
        else {
            return Err(format!(
                "edge() is only supported on parts created by box(), got a {} part",
                self.kind.prefix()
            ));
        };
        box_edge_path(*width, *height, *depth, *taper, self.transform, which)
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        let mut next = self.clone();
        next.transform = RigidTransform {
            rot: mat.mul_mat(self.transform.rot),
            translation: mat
                .mul_vec(self.transform.translation.sub(pivot))
                .add(pivot)
                .add(translate),
        };
        if let Some(ref j) = next.joint {
            next.joint = Some(Joint {
                kind: j.kind,
                pivot: mat
                    .mul_vec(j.pivot.sub(pivot))
                    .add(pivot)
                    .add(translate),
                axis: mat.mul_vec(j.axis).normalize(),
                min: j.min,
                max: j.max,
            });
        }
        if let Some(ref hi) = next.bake_source {
            next.bake_source = Some(Box::new(hi.apply_rigid(mat, pivot, translate)));
        }
        if let Some(ref sb) = next.skin_binding {
            next.skin_binding = Some(sb.apply_rigid(mat, pivot, translate));
        }
        for d in &mut next.decals {
            *d = d.apply_rigid(mat, pivot, translate);
        }
        for m in &mut next.game.morphs {
            *m = m.apply_rigid(mat, pivot, translate);
        }
        next
    }

    #[allow(clippy::too_many_arguments)]
    pub fn along(
        &self,
        path: &CurvePath,
        count: Option<usize>,
        spacing: Option<f64>,
        align: bool,
        start: f64,
        end: f64,
        name: Option<String>,
    ) -> Result<Group, String> {
        let fracs = compute_along_fractions(path, count, spacing, start, end)?;
        let base = self
            .name
            .as_deref()
            .unwrap_or_else(|| self.kind.prefix());
        let group_name = match name {
            Some(n) => {
                validate_name("name", &n)?;
                n
            }
            None => format!("{base}_along"),
        };
        let center = self.bounds().center();
        let mut children = Vec::with_capacity(fracs.len());
        for (i, f) in fracs.into_iter().enumerate() {
            let pos = path.at(f)?;
            let delta = pos.sub(center);
            let placed = if align {
                let (u, v, t) = path.frame_at(f, DetailLevel::Medium)?;
                let rot = Mat3::from_columns(u, v, t);
                self.apply_rigid(rot, center, delta)
            } else {
                self.translate(delta)
            };
            children.push(SceneNode::Part(placed.with_suffix(i + 1)));
        }
        Group::new(group_name, children)
    }

    pub fn new_loft(
        sections: &[Section],
        sides: usize,
        color: Color,
        caps: bool,
        name: Option<String>,
    ) -> Result<Self, String> {
        Self::new_loft_ex(sections, Some(sides), color, caps, name)
    }

    pub fn new_loft_ex(
        sections: &[Section],
        sides: Option<usize>,
        color: Color,
        caps: bool,
        name: Option<String>,
    ) -> Result<Self, String> {
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        let preview_sides = sides.unwrap_or(8);
        let rings = build_loft_rings(sections, preview_sides)?;
        Ok(Self {
            name,
            kind: PartKind::Loft,
            primitive: Primitive::Loft {
                rings,
                sections: sections.to_vec(),
                sides,
                caps,
            },
            color,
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
            game: PartGameMeta::fresh(),
        })
    }

    pub fn subdivide_smooth(
        &self,
        levels: usize,
        rules: &[crate::subdiv::CreaseRule],
        crease_deg: f64,
    ) -> Result<Self, String> {
        crate::subdiv::subdivide_smooth_part(self, levels, rules, crease_deg)
    }

    pub fn remesh(&self, target: usize, quads: bool, feature_deg: f64) -> Result<Self, String> {
        crate::remesh::remesh_part(self, target, quads, feature_deg)
    }

    /// Number of polygon faces (quads + tris + n-gons) for cage/subdivided/remeshed parts,
    /// or triangle count for triangle-only parts.
    pub fn face_count(&self) -> usize {
        match &self.primitive {
            Primitive::Cage(cage) => cage.poly.face_count(),
            Primitive::Box { bevel: None, wall: None, .. } => 6,
            _ => self.triangle_count(),
        }
    }

    /// Number of quad faces on a cage, subdivided, remeshed, or plain box part.
    pub fn quad_count(&self) -> usize {
        match &self.primitive {
            Primitive::Cage(cage) => cage.poly.quad_count(),
            Primitive::Box { bevel: None, wall: None, .. } => 6,
            _ => 0,
        }
    }

    /// Fraction of faces that are quads in `[0.0, 1.0]`.
    pub fn quad_ratio(&self) -> f64 {
        let fc = self.face_count();
        if fc == 0 {
            0.0
        } else {
            (self.quad_count() as f64) / (fc as f64)
        }
    }

    pub fn is_loft(&self) -> bool {
        self.kind == PartKind::Loft
    }

    pub fn on_bone(&self, bone_name: String) -> Result<Self, String> {
        validate_name("bone", &bone_name)?;
        if self.joint.is_some() {
            return Err(
                "on: cannot attach a jointed part to a bone".to_string(),
            );
        }
        let mut next = self.clone();
        next.skin_binding = Some(SkinBinding::OnBone(bone_name));
        Ok(next)
    }

    pub fn skin(&self, bone_names: Vec<String>, blend: f64) -> Result<Self, String> {
        if !matches!(self.kind, PartKind::Loft | PartKind::Blob | PartKind::Cage) {
            return Err(format!(
                "skin: only valid on loft(), blob(), cage(), subdivided, or remeshed parts, got a {} part",
                self.kind.prefix()
            ));
        }
        if self.joint.is_some() {
            return Err("skin: cannot skin a jointed part".to_string());
        }
        if bone_names.is_empty() {
            return Err("skin: must pass at least one Bone".to_string());
        }
        validate_finite("blend", blend)?;
        if blend < 0.0 {
            return Err(format!("blend: invalid value {blend}; must be >= 0"));
        }
        let mut seen = HashSet::new();
        for b in &bone_names {
            validate_name("bone", b)?;
            if !seen.insert(b.as_str()) {
                return Err(format!("skin: duplicate bone {b:?} in chain"));
            }
        }
        let mut next = self.clone();
        next.skin_binding = Some(SkinBinding::Chain {
            bones: bone_names,
            blend,
        });
        Ok(next)
    }

    pub fn new_wall(
        start: Vec3,
        end: Vec3,
        height: f64,
        thickness: f64,
        color: Color,
        openings: Vec<Opening>,
        name: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("height", height)?;
        validate_positive_finite("thickness", thickness)?;
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        let (u, v, f, length) = compute_wall_frame("wall", start, end)?;
        let wall_label = match &name {
            Some(n) => format!("wall {n:?}"),
            None => "wall".to_string(),
        };
        let resolved_openings = resolve_openings(&wall_label, length, height, &openings)?;
        let (face_rects, side_quads) =
            decompose_wall(&wall_label, length, height, &resolved_openings)?;

        let rot = Mat3::from_columns(u, v, f);
        let translation = start
            .add(end)
            .scale(0.5)
            .add(Vec3::new(0.0, height * 0.5, 0.0));

        Ok(Self {
            name,
            kind: PartKind::Wall,
            primitive: Primitive::Wall {
                length,
                height,
                thickness,
                openings: resolved_openings,
                face_rects,
                side_quads,
            },
            color,
            transform: RigidTransform { rot, translation },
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
            game: PartGameMeta::fresh(),
        })
    }

    pub fn is_wall(&self) -> bool {
        matches!(self.primitive, Primitive::Wall { .. })
    }

    /// Return a Point on an opening's bounding box in asset space (valid only on `wall()` parts).
    pub fn opening_point(&self, opening_name: &str, anchor: Anchor) -> Result<Vec3, String> {
        let Primitive::Wall {
            length,
            height,
            thickness,
            openings,
            ..
        } = &self.primitive
        else {
            return Err(
                "opening_point: only valid on parts created by wall()".to_string(),
            );
        };

        let Some(op) = openings.iter().find(|o| o.name == opening_name) else {
            let avail: Vec<&str> = openings.iter().map(|o| o.name.as_str()).collect();
            let wall_label = self.name.as_deref().unwrap_or("wall");
            return Err(format!(
                "opening_point: unknown opening {opening_name:?} on wall {wall_label:?}; available openings: [{}]",
                avail.join(", ")
            ));
        };

        let hl = *length * 0.5;
        let hh = *height * 0.5;
        let ht = *thickness * 0.5;
        let u0 = op.u_min - hl;
        let u1 = op.u_max - hl;
        let v0 = op.v_min - hh;
        let v1 = op.v_max - hh;
        let corners = [
            self.transform.transform_point(Vec3::new(u0, v0, -ht)),
            self.transform.transform_point(Vec3::new(u1, v0, -ht)),
            self.transform.transform_point(Vec3::new(u0, v1, -ht)),
            self.transform.transform_point(Vec3::new(u1, v1, -ht)),
            self.transform.transform_point(Vec3::new(u0, v0, ht)),
            self.transform.transform_point(Vec3::new(u1, v0, ht)),
            self.transform.transform_point(Vec3::new(u0, v1, ht)),
            self.transform.transform_point(Vec3::new(u1, v1, ht)),
        ];
        Ok(Aabb::from_points(&corners).at(anchor))
    }

    pub fn reflect(&self, across: Direction, at: Vec3, override_name: Option<String>) -> Self {
        let normal = across.unit_vec();
        let mut next = self.clone();
        next.transform = next.transform.reflect(normal, at);
        if let Some(ref j) = next.joint {
            next.joint = Some(j.reflect(normal, at));
        }
        if let Some(ref hi) = next.bake_source {
            next.bake_source = Some(Box::new(hi.reflect(across, at, None)));
        }
        if let Some(ref sb) = next.skin_binding {
            next.skin_binding = Some(sb.reflect(across, at));
        }
        for d in &mut next.decals {
            *d = d.reflect(normal, at);
        }
        for m in &mut next.game.morphs {
            *m = m.reflect(across, at);
        }
        next.from_copy_op = true;
        next.is_mirrored_copy = !next.is_mirrored_copy;
        next.name = match override_name {
            Some(n) => Some(n),
            None => next.name.as_ref().map(|n| swap_mirror_name(n, across)),
        };
        next
    }

    pub fn mirrored(
        &self,
        across: Direction,
        at: Vec3,
        name: Option<String>,
    ) -> Result<Self, String> {
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        Ok(self.reflect(across, at, name))
    }

    pub fn with_suffix(&self, idx: usize) -> Self {
        let mut next = self.clone();
        let base = next
            .name
            .as_deref()
            .unwrap_or_else(|| next.kind.prefix());
        next.name = Some(format!("{base}_{idx}"));
        next.from_copy_op = true;
        next
    }

    pub fn repeat(
        &self,
        count: usize,
        toward: Direction,
        spacing: f64,
        name: Option<String>,
    ) -> Result<Group, String> {
        if count == 0 {
            return Err("count: invalid value 0; must be an integer >= 1".to_string());
        }
        validate_finite("spacing", spacing)?;
        let base = self
            .name
            .as_deref()
            .unwrap_or_else(|| self.kind.prefix());
        let group_name = match name {
            Some(n) => {
                validate_name("name", &n)?;
                n
            }
            None => format!("{base}_row"),
        };
        let step = toward.unit_vec().scale(spacing);
        let mut children = Vec::with_capacity(count);
        for i in 0..count {
            let copy = self.translate(step.scale(i as f64)).with_suffix(i + 1);
            children.push(SceneNode::Part(copy));
        }
        Group::new(group_name, children)
    }

    pub fn around(
        &self,
        count: usize,
        about: Direction,
        at: Vec3,
        start: f64,
        name: Option<String>,
    ) -> Result<Group, String> {
        if count == 0 {
            return Err("count: invalid value 0; must be an integer >= 1".to_string());
        }
        validate_finite("start", start)?;
        let base = self
            .name
            .as_deref()
            .unwrap_or_else(|| self.kind.prefix());
        let group_name = match name {
            Some(n) => {
                validate_name("name", &n)?;
                n
            }
            None => format!("{base}_ring"),
        };
        let axis = about.unit_vec();
        let step_deg = 360.0 / (count as f64);
        let mut children = Vec::with_capacity(count);
        for i in 0..count {
            let angle = start + (i as f64) * step_deg;
            let copy = self.rotate_around(axis, angle, at).with_suffix(i + 1);
            children.push(SceneNode::Part(copy));
        }
        Group::new(group_name, children)
    }

    /// Merge any number of Parts and Groups into one single Part.
    /// Rejects any Socket, Joint, or Skeleton inside the input shapes.
    /// Parts attached to bones via `.on(bone)` may be merged only when every merged part is on the
    /// same bone; mixed bones, mixed bound/unbound parts, or `.skin()` chains are refused.
    pub fn merge(name: String, shapes: Vec<SceneNode>) -> Result<Self, String> {
        validate_name("name", &name)?;
        if shapes.is_empty() {
            return Err(format!(
                "shapes: merge({name:?}, ...) requires at least one Part or Group"
            ));
        }
        let mut leaves: Vec<&Part> = Vec::new();
        collect_merge_parts(&shapes, &mut leaves)?;
        if leaves.is_empty() {
            return Err(format!(
                "shapes: merge({name:?}, ...) must contain at least one geometry Part"
            ));
        }

        // Validate bone bindings across all merged leaves.
        let mut bound_parts: Vec<(String, String)> = Vec::new();
        let mut unbound_parts: Vec<String> = Vec::new();
        for part in &leaves {
            let pname = part
                .name
                .clone()
                .unwrap_or_else(|| part.kind.prefix().to_string());
            match &part.skin_binding {
                None => unbound_parts.push(pname),
                Some(SkinBinding::OnBone(bname)) => bound_parts.push((pname, bname.clone())),
                Some(SkinBinding::Chain { bones, .. }) => {
                    return Err(format!(
                        "merge({name:?}): cannot merge skinned part {pname:?} (skinned to [{}]); keep skinned lofts separate from merge()",
                        bones.join(", ")
                    ));
                }
                Some(SkinBinding::BlobField(field)) => {
                    return Err(format!(
                        "merge({name:?}): cannot merge skinned blob {pname:?} (skinned to [{}]); keep skinned blobs separate from merge()",
                        field.bones.join(", ")
                    ));
                }
                Some(SkinBinding::Auto { .. }) => {
                    return Err(format!(
                        "merge({name:?}): cannot merge part {pname:?} bound to a rig; merge first, then bind the merged part"
                    ));
                }
            }
        }

        let merged_skin_binding = if bound_parts.is_empty() {
            None
        } else {
            if !unbound_parts.is_empty() {
                let mut groups = bone_groups_for_message(&bound_parts);
                groups.push(format!("unbound: {}", short_name_list(&unbound_parts)));
                return Err(format!(
                    "merge({name:?}): cannot mix parts on bones with unbound parts ({}); all merged parts must be on the same bone or all unbound (mw.merge_by_bone(parts) merges per bone)",
                    groups.join("; ")
                ));
            }
            let first_bone = &bound_parts[0].1;
            if bound_parts.iter().any(|(_, b)| b != first_bone) {
                return Err(format!(
                    "merge({name:?}): cannot merge parts on different bones ({}); all merged parts must be on the same bone (mw.merge_by_bone(parts) merges per bone)",
                    bone_groups_for_message(&bound_parts).join("; ")
                ));
            }
            Some(SkinBinding::OnBone(first_bone.clone()))
        };

        merge_glow::check(&name, &leaves)?;
        let mut out = merge_leaf_parts(name, &leaves, None);
        out.skin_binding = merged_skin_binding;
        let replay_parts: Vec<Part> = leaves.iter().map(|p| (*p).clone()).collect();
        let cover_sets = out.baked_meta.as_ref().and_then(|m| m.cover_sets.clone());
        out.baked_meta = Some(Arc::new(BakedMeta {
            lathe_band_source: None,
            detail_replay: Some(DetailReplay::Merge {
                parts: replay_parts,
            }),
            gradient_spec: None,
            cover_sets,
        }));
        Ok(out)
    }

    pub fn displace(
        &self,
        amount: f64,
        scale: f64,
        seed: Option<i64>,
        build_seed: i64,
        along: Option<Direction>,
    ) -> Result<Self, String> {
        validate_non_negative_finite("amount", amount)?;
        validate_positive_finite("scale", scale)?;
        if amount == 0.0 {
            return Ok(self.clone());
        }
        let label = self.name.as_deref().unwrap_or_else(|| self.kind.prefix());
        let eff_seed = seed.unwrap_or_else(|| derive_seed(build_seed, label, 0xD15A_1ACE_u64));
        let pm = self.build_mesh(label.to_string(), String::new());
        let mut weld_normals: HashMap<(i64, i64, i64), Vec3> = HashMap::new();
        if along.is_none() {
            accumulate_weld_normals(&pm.triangles, &mut weld_normals);
        }
        Ok(self.apply_displace_with_map(pm, amount, scale, eff_seed, along, &weld_normals))
    }

    fn apply_displace_with_map(
        &self,
        mut pm: PartMesh,
        amount: f64,
        scale: f64,
        eff_seed: i64,
        along: Option<Direction>,
        weld_normals: &HashMap<(i64, i64, i64), Vec3>,
    ) -> Self {
        let pm_cover_sets = pm.merged_covers.clone();
        let fixed_dir = along.map(Direction::unit_vec);
        let mut offset_cache: HashMap<(i64, i64, i64), Vec3> = HashMap::new();
        for tri in &mut pm.triangles {
            for v in &mut tri.v {
                let key = quantize_pos(*v);
                let offset = *offset_cache.entry(key).or_insert_with(|| {
                    let dir = match fixed_dir {
                        Some(d) => d,
                        None => {
                            let acc = weld_normals.get(&key).copied().unwrap_or(tri.normal);
                            let len = acc.length();
                            if len > 1e-12 {
                                acc.scale(1.0 / len)
                            } else {
                                tri.normal
                            }
                        }
                    };
                    let n = value_noise_3d(*v, scale, eff_seed);
                    dir.scale(n * amount)
                });
                *v = v.add(offset);
            }
            let e1 = tri.v[1].sub(tri.v[0]);
            let e2 = tri.v[2].sub(tri.v[0]);
            let cross = e1.cross(e2);
            let clen = cross.length();
            if clen > 1e-12 {
                tri.normal = cross.scale(1.0 / clen);
            }
            tri.v_normals = [tri.normal, tri.normal, tri.normal];
        }
        Self {
            name: self.name.clone(),
            kind: self.kind,
            primitive: Primitive::Baked {
                triangles: pm.triangles,
                colors: pm.colors,
                palette_colors: pm.palette_colors,
                textures: pm.textures,
                has_baked_smooth: false,
                pinch_points: pm.pinch_points,
                curved_info: pm.curved_info,
            },
            color: self.color.clone(),
            transform: RigidTransform::IDENTITY,
            joint: self.joint.clone(),
            texture: self.texture.clone(),
            material: self.material.clone(),
            baked_materials: self.baked_materials.clone(),
            baked_tri_materials: self.baked_tri_materials.clone(),
            from_copy_op: self.from_copy_op,
            is_mirrored_copy: self.is_mirrored_copy,
            deforms: Vec::new(),
            smooth_crease: self.smooth_crease,
            skin_binding: self.skin_binding.clone(),
            detail_tag: self.detail_tag,
            outline: self.outline,
            glow: self.glow.clone(),
            needs_general_unwrap: self.needs_general_unwrap,
            is_displaced: true,
            split_volume_ratio: self.split_volume_ratio,
            bake_source: self.bake_source.clone(),
            soft_covers: Vec::new(),
            cover_shell: None,
            baked_meta: Some(Arc::new(BakedMeta {
                lathe_band_source: self.capture_lathe_band_source(),
                detail_replay: Some(DetailReplay::Displace {
                    source: Box::new(self.clone()),
                    amount,
                    scale,
                    eff_seed,
                    along,
                    kind: DisplaceKind::Smooth,
                    edge_detail: None,
                }),
                gradient_spec: self.capture_gradient_spec(),
                cover_sets: pm_cover_sets,
            })),
            decals: Vec::new(),
            stains: Vec::new(),
            auto_far_budget: None,
            game: PartGameMeta::fresh(),
        }
    }

    pub fn gradient(
        &self,
        start_color: Color,
        end_color: Color,
        along: Direction,
        start: f64,
        end: f64,
    ) -> Result<Self, String> {
        validate_finite("start", start)?;
        validate_finite("end", end)?;
        if end <= start {
            return Err(format!(
                "end: invalid gradient range [start={start}, end={end}]; end must be greater than start"
            ));
        }
        let bounds = self.bounds();
        Ok(self.apply_gradient_in_bounds(&start_color, &end_color, along, start, end, bounds))
    }

    fn apply_gradient_in_bounds(
        &self,
        start_color: &Color,
        end_color: &Color,
        along: Direction,
        start: f64,
        end: f64,
        bounds: Aabb,
    ) -> Self {
        let label = self.name.as_deref().unwrap_or_else(|| self.kind.prefix());
        let pm = self.build_mesh(label.to_string(), String::new());
        self.apply_gradient_on_mesh(pm, start_color, end_color, along, start, end, bounds)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_gradient_on_mesh(
        &self,
        mut pm: PartMesh,
        start_color: &Color,
        end_color: &Color,
        along: Direction,
        start: f64,
        end: f64,
        bounds: Aabb,
    ) -> Self {
        let pm_cover_sets = pm.merged_covers.clone();
        let dir = along.unit_vec();
        let (p_min, p_max) = project_aabb_along(bounds, dir);
        let span = (p_max - p_min).max(1e-12);
        let lo = p_min + start * span;
        let hi = p_min + end * span;
        let inv_range = 1.0 / (hi - lo).max(1e-12);

        let c0 = start_color.to_linear_rgb();
        let c1 = end_color.to_linear_rgb();
        // When gradient() is applied on top of a texture, switch the texture's base colour to neutral
        // white so `baseColorFactor * baseColorTexture * COLOR_0` modulates the gradient colours cleanly
        // without double-multiplying the base colour.
        let white_carrier = Color {
            r: 255,
            g: 255,
            b: 255,
            hex: "#ffffff".to_string(),
            name: Some("white".to_string()),
        };
        if !pm.textures.is_empty() {
            for tex in &mut pm.textures {
                tex.color = white_carrier.clone();
            }
        }
        for tri in &mut pm.triangles {
            let mut vc = [[0.0_f32; 3]; 3];
            for (k, v) in tri.v.iter().enumerate() {
                let t = ((v.dot(dir) - lo) * inv_range).clamp(0.0, 1.0) as f32;
                vc[k] = [
                    c0[0] + (c1[0] - c0[0]) * t,
                    c0[1] + (c1[1] - c0[1]) * t,
                    c0[2] + (c1[2] - c0[2]) * t,
                ];
            }
            tri.vertex_colors = Some(vc);
            tri.color_idx = 0;
        }

        let mut colors = Vec::new();
        intern_color_vec(&mut colors, start_color);
        intern_color_vec(&mut colors, end_color);
        let mut palette_colors = colors.clone();
        for tex in &pm.textures {
            if let Some(ref acc) = tex.accent {
                intern_color_vec(&mut palette_colors, acc);
            }
            if let Some(ref g) = tex.grime {
                intern_color_vec(&mut palette_colors, &g.color);
            }
            if let Some(ref st) = tex.streaks {
                intern_color_vec(&mut palette_colors, &st.color);
            }
        }

        Self {
            name: self.name.clone(),
            kind: self.kind,
            primitive: Primitive::Baked {
                triangles: pm.triangles,
                colors,
                palette_colors,
                textures: pm.textures,
                has_baked_smooth: pm.is_smooth,
                pinch_points: pm.pinch_points,
                curved_info: pm.curved_info,
            },
            color: start_color.clone(),
            transform: RigidTransform::IDENTITY,
            joint: self.joint.clone(),
            texture: self.texture.clone(),
            material: self.material.clone(),
            baked_materials: self.baked_materials.clone(),
            baked_tri_materials: self.baked_tri_materials.clone(),
            from_copy_op: self.from_copy_op,
            is_mirrored_copy: self.is_mirrored_copy,
            deforms: Vec::new(),
            smooth_crease: self.smooth_crease,
            skin_binding: self.skin_binding.clone(),
            detail_tag: self.detail_tag,
            outline: self.outline,
            glow: self.glow.clone(),
            needs_general_unwrap: self.needs_general_unwrap,
            is_displaced: self.is_displaced,
            split_volume_ratio: self.split_volume_ratio,
            bake_source: self.bake_source.clone(),
            soft_covers: Vec::new(),
            cover_shell: None,
            baked_meta: Some(Arc::new(BakedMeta {
                lathe_band_source: self.capture_lathe_band_source(),
                detail_replay: Some(DetailReplay::Gradient {
                    source: Box::new(self.clone()),
                    start_color: start_color.clone(),
                    end_color: end_color.clone(),
                    along,
                    start,
                    end,
                    bounds,
                }),
                gradient_spec: Some(GradientSpec::from_direction(along, lo, inv_range)),
                cover_sets: pm_cover_sets,
            })),
            decals: Vec::new(),
            stains: Vec::new(),
            auto_far_budget: None,
            game: PartGameMeta::fresh(),
        }
    }

    pub fn cover(
        &self,
        color: Color,
        facing: Direction,
        within_deg: f64,
        amount: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        validate_finite("within", within_deg)?;
        if !(0.0..=180.0).contains(&within_deg) {
            return Err(format!(
                "within: invalid value {within_deg}; must be between 0 and 180 degrees"
            ));
        }
        validate_finite("amount", amount)?;
        if !(0.0..=1.0).contains(&amount) {
            return Err(format!(
                "amount: invalid value {amount}; must be between 0.0 and 1.0"
            ));
        }
        let label = self.name.as_deref().unwrap_or_else(|| self.kind.prefix());
        let eff_seed = seed.unwrap_or_else(|| derive_seed(build_seed, label, 0xC0AE_4ED1_u64));
        let bounds = self.bounds();
        Ok(self.apply_cover_with_seed(&color, facing, within_deg, amount, eff_seed, bounds))
    }

    fn apply_cover_with_seed(
        &self,
        color: &Color,
        facing: Direction,
        within_deg: f64,
        amount: f64,
        eff_seed: i64,
        shape_bounds: Aabb,
    ) -> Self {
        let label = self.name.as_deref().unwrap_or_else(|| self.kind.prefix());
        let pm = self.build_mesh(label.to_string(), String::new());
        self.apply_cover_on_mesh(pm, color, facing, within_deg, amount, eff_seed, shape_bounds)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_cover_on_mesh(
        &self,
        mut pm: PartMesh,
        color: &Color,
        facing: Direction,
        within_deg: f64,
        amount: f64,
        eff_seed: i64,
        shape_bounds: Aabb,
    ) -> Self {
        let pm_cover_sets = pm.merged_covers.clone();
        let facing_dir = facing.unit_vec();
        let cos_thresh = within_deg.to_radians().cos();

        let qualifying: Vec<usize> = pm
            .triangles
            .iter()
            .enumerate()
            .filter_map(|(i, tri)| {
                if tri.normal.dot(facing_dir) >= cos_thresh - 1e-9 {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();

        let selected: Vec<usize> = if amount <= 1e-12 || qualifying.is_empty() {
            Vec::new()
        } else if amount >= 1.0 - 1e-12 {
            qualifying
        } else {
            let (sx, sy, sz) = shape_bounds.size();
            let diag = (sx * sx + sy * sy + sz * sz).sqrt();
            let patch_scale = (diag * 0.25).max(0.12);
            let target_count = ((qualifying.len() as f64) * amount)
                .round()
                .clamp(1.0, qualifying.len() as f64) as usize;
            let mut scored: Vec<(f64, u64, usize)> = qualifying
                .into_iter()
                .map(|ti| {
                    let tri = &pm.triangles[ti];
                    let centroid = tri.v[0].add(tri.v[1]).add(tri.v[2]).scale(1.0 / 3.0);
                    let score = value_noise_3d(centroid, patch_scale, eff_seed);
                    let tie = mix64((eff_seed as u64) ^ ((ti as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)));
                    (score, tie, ti)
                })
                .collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            scored
                .into_iter()
                .take(target_count)
                .map(|(_, _, ti)| ti)
                .collect()
        };

        if !selected.is_empty() {
            let cover_idx = intern_color_vec(&mut pm.colors, color);
            for ti in selected {
                pm.triangles[ti].color_idx = cover_idx;
                pm.triangles[ti].vertex_colors = None;
                // If this shape is already textured, retint covered faces' texture spec to `color`
                // so cover().texture() and texture().cover() behave consistently.
                if let Some(old_ti) = pm.triangles[ti].texture_idx {
                    let mut new_spec = pm.textures[old_ti].clone();
                    new_spec.color = color.clone();
                    let new_ti = intern_texture_vec(&mut pm.textures, &new_spec);
                    pm.triangles[ti].texture_idx = Some(new_ti);
                }
            }
            // Rebuild palette_colors cleanly: keep original gradient end colours if any vertex-coloured
            // triangles remain, plus every flat colour actually used by remaining triangles and texture accents.
            let any_vc = pm.triangles.iter().any(|t| t.vertex_colors.is_some());
            let mut new_palette: Vec<Color> = if any_vc {
                pm.palette_colors.clone()
            } else {
                Vec::new()
            };
            for tri in &pm.triangles {
                if tri.vertex_colors.is_none() {
                    intern_color_vec(&mut new_palette, &pm.colors[tri.color_idx]);
                }
            }
            for tex in &pm.textures {
                if let Some(ref acc) = tex.accent {
                    intern_color_vec(&mut new_palette, acc);
                }
                if let Some(ref g) = tex.grime {
                    intern_color_vec(&mut new_palette, &g.color);
                }
                if let Some(ref st) = tex.streaks {
                    intern_color_vec(&mut new_palette, &st.color);
                }
            }
            if new_palette.is_empty() {
                new_palette.push(color.clone());
            }
            pm.palette_colors = new_palette;
        }

        let primary = pm.colors[0].clone();
        Self {
            name: self.name.clone(),
            kind: self.kind,
            primitive: Primitive::Baked {
                triangles: pm.triangles,
                colors: pm.colors,
                palette_colors: pm.palette_colors,
                textures: pm.textures,
                has_baked_smooth: pm.is_smooth,
                pinch_points: pm.pinch_points,
                curved_info: pm.curved_info,
            },
            color: primary,
            transform: RigidTransform::IDENTITY,
            joint: self.joint.clone(),
            texture: self.texture.clone(),
            material: self.material.clone(),
            baked_materials: self.baked_materials.clone(),
            baked_tri_materials: self.baked_tri_materials.clone(),
            from_copy_op: self.from_copy_op,
            is_mirrored_copy: self.is_mirrored_copy,
            deforms: Vec::new(),
            smooth_crease: self.smooth_crease,
            skin_binding: self.skin_binding.clone(),
            detail_tag: self.detail_tag,
            outline: self.outline,
            glow: self.glow.clone(),
            needs_general_unwrap: self.needs_general_unwrap,
            is_displaced: self.is_displaced,
            split_volume_ratio: self.split_volume_ratio,
            bake_source: self.bake_source.clone(),
            soft_covers: Vec::new(),
            cover_shell: None,
            baked_meta: Some(Arc::new(BakedMeta {
                lathe_band_source: self.capture_lathe_band_source(),
                detail_replay: Some(DetailReplay::Cover {
                    source: Box::new(self.clone()),
                    color: color.clone(),
                    facing,
                    within_deg,
                    amount,
                    eff_seed,
                    shape_bounds,
                }),
                gradient_spec: self.capture_gradient_spec(),
                cover_sets: pm_cover_sets,
            })),
            decals: Vec::new(),
            stains: Vec::new(),
            auto_far_budget: None,
            game: PartGameMeta::fresh(),
        }
    }

    pub fn texture(
        &self,
        kind: TextureKind,
        scale: f64,
        strength: f64,
        accent: Option<Color>,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        self.texture_with_scale_mode(kind, scale, true, strength, accent, seed, build_seed)
    }

    pub fn texture_with_scale_mode(
        &self,
        kind: TextureKind,
        scale: f64,
        scale_explicit: bool,
        strength: f64,
        accent: Option<Color>,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        validate_positive_finite("scale", scale)?;
        validate_non_negative_finite("strength", strength)?;
        let eff_seed = seed.unwrap_or(build_seed);

        let primary_spec = TextureSpec {
            kind,
            color: self.color.clone(),
            scale,
            scale_explicit,
            base_repeat_m: BASE_REPEAT_M,
            strength,
            accent: accent.clone(),
            seed: eff_seed,
            grime: None,
            streaks: None,
        };

        if let Primitive::Baked {
            ref triangles,
            ref colors,
            ref palette_colors,
            has_baked_smooth,
            ref pinch_points,
            ref curved_info,
            ..
        } = self.primitive
        {
            let mut new_textures = Vec::new();
            let mut new_palette = palette_colors.clone();
            if let Some(ref acc) = accent {
                intern_color_vec(&mut new_palette, acc);
            }
            let is_round_kind = matches!(
                self.kind,
                PartKind::Lathe
                    | PartKind::Cylinder
                    | PartKind::Band
                    | PartKind::Rod
                    | PartKind::Loft
                    | PartKind::Tube
                    | PartKind::Sweep
            );
            let wood_axis = if kind == TextureKind::Wood && !is_round_kind {
                Some(longest_aabb_axis(self.bounds()))
            } else {
                None
            };
            let white_carrier = Color {
                r: 255,
                g: 255,
                b: 255,
                hex: "#ffffff".to_string(),
                name: Some("white".to_string()),
            };
            let mut new_tris = triangles.clone();
            for tri in &mut new_tris {
                if tri.chip_role == ChipRole::Bevel {
                    // Keep chipped bevel facets untextured so their pale worn COLOR_0 tone stays intact
                    // regardless of whether chip() or texture() was called first.
                    tri.texture_idx = None;
                    continue;
                }
                if tri.chip_role == ChipRole::EdgeTint {
                    // Clear untextured-chip edge tint so main faces carry the full base texture
                    // identically to calling texture() before chip().
                    tri.vertex_colors = None;
                    tri.chip_role = ChipRole::None;
                }
                // If triangle carries gradient COLOR_0 vertex colours, bake the texture at neutral
                // white so `baseColorFactor * baseColorTexture * COLOR_0` preserves the gradient colours.
                let col = if tri.vertex_colors.is_some() {
                    &white_carrier
                } else {
                    &colors[tri.color_idx]
                };
                let mut spec = TextureSpec {
                    kind,
                    color: col.clone(),
                    scale,
                    scale_explicit,
                    base_repeat_m: BASE_REPEAT_M,
                    strength,
                    accent: accent.clone(),
                    seed: eff_seed,
                    grime: None,
                    streaks: None,
                };
                if let Some(axis) = wood_axis {
                    let (uv, is_end) = wood_project_tri(tri.v, tri.normal, axis);
                    tri.uv = uv;
                    if is_end {
                        spec.kind = TextureKind::WoodEnd;
                    }
                }
                let ti = intern_texture_vec(&mut new_textures, &spec);
                tri.texture_idx = Some(ti);
            }
            return Ok(Self {
                name: self.name.clone(),
                kind: self.kind,
                primitive: Primitive::Baked {
                    triangles: new_tris,
                    colors: colors.clone(),
                    palette_colors: new_palette,
                    textures: new_textures,
                    has_baked_smooth,
                    pinch_points: pinch_points.clone(),
                    curved_info: curved_info.clone(),
                },
                color: self.color.clone(),
                transform: self.transform,
                joint: self.joint.clone(),
                texture: Some(primary_spec),
                material: self.material.clone(),
                baked_materials: self.baked_materials.clone(),
                baked_tri_materials: self.baked_tri_materials.clone(),
                from_copy_op: self.from_copy_op,
                is_mirrored_copy: self.is_mirrored_copy,
                deforms: self.deforms.clone(),
                smooth_crease: self.smooth_crease,
                skin_binding: self.skin_binding.clone(),
                detail_tag: self.detail_tag,
                outline: self.outline,
                glow: self.glow.clone(),
                needs_general_unwrap: self.needs_general_unwrap,
                is_displaced: self.is_displaced,
                split_volume_ratio: self.split_volume_ratio,
                bake_source: self.bake_source.clone(),
                soft_covers: self.soft_covers.clone(),
                cover_shell: self.cover_shell.clone(),
                baked_meta: self.baked_meta.clone(),
                decals: self.decals.clone(),
                stains: self.stains.clone(),
                auto_far_budget: self.auto_far_budget,
                game: self.game.clone(),
            });
        }

        let mut next = self.clone();
        next.texture = Some(primary_spec);
        Ok(next)
    }

    /// Project or wrap an image decal onto this part (`part.decal(...)`).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_decal(
        &self,
        image: ImageSpec,
        placement: DecalPlacement,
        at: [f64; 2],
        size: [f64; 2],
        rotate_deg: f64,
        layer: DecalLayer,
        key: Option<Color>,
    ) -> Result<Self, String> {
        let bounds = self.bounds();
        let ax = self.transform.transform_normal(Vec3::new(1.0, 0.0, 0.0));
        let ay = self.transform.transform_normal(Vec3::new(0.0, 1.0, 0.0));
        let az = self.transform.transform_normal(Vec3::new(0.0, 0.0, 1.0));
        let spec = DecalSpec::new(
            image, placement, at, size, rotate_deg, layer, key, bounds, ax, ay, az,
        )?;
        let mut next = self.clone();
        next.decals.push(spec);
        Ok(next)
    }

    /// Attach a layered physically based material to this part.
    pub fn apply_material(&self, mat: MaterialSpec) -> Self {
        let mut next = self.clone();
        let pal_cols = mat.palette_colors();
        next.material = Some(mat);
        next.baked_materials.clear();
        next.baked_tri_materials.clear();
        if let Primitive::Baked {
            ref mut palette_colors,
            ..
        } = next.primitive
        {
            *palette_colors = pal_cols;
        }
        next
    }

    /// Deterministic signature of this part's canonical local geometry and material
    /// (invariant under rigid transforms, mirror reflections, and renaming), used to share
    /// atlas UV charts across `repeat`, `around`, and `mirrored` copies.
    pub fn copy_signature(&self) -> u64 {
        fn mix(h: &mut u64, v: u64) {
            *h = (*h ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            *h ^= *h >> 30;
        }
        fn mix_f64(h: &mut u64, v: f64) {
            mix(h, (v * 10000.0).round() as i64 as u64);
        }
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        mix(&mut h, self.kind.code() + 1);
        match &self.primitive {
            Primitive::Box {
                width,
                height,
                depth,
                taper,
                bevel,
                round,
                wall,
                open,
            } => {
                mix(&mut h, 1);
                mix_f64(&mut h, *width);
                mix_f64(&mut h, *height);
                mix_f64(&mut h, *depth);
                mix_f64(&mut h, taper.0);
                mix_f64(&mut h, taper.1);
                mix_f64(&mut h, bevel.unwrap_or(-1.0));
                mix(&mut h, *round as u64);
                mix_f64(&mut h, wall.unwrap_or(-1.0));
                mix(&mut h, open.map_or(0, |o| o as u64 + 1));
            }
            Primitive::Lathe {
                profile,
                sides,
                smooth_profile,
                wall,
                ..
            } => {
                mix(&mut h, 2);
                mix(&mut h, profile.len() as u64);
                for &(r, y) in profile {
                    mix_f64(&mut h, r);
                    mix_f64(&mut h, y);
                }
                mix(&mut h, sides.unwrap_or(0) as u64);
                mix(&mut h, *smooth_profile as u64);
                mix_f64(&mut h, wall.unwrap_or(-1.0));
            }
            Primitive::Rod {
                length,
                radius,
                sides,
            } => {
                mix(&mut h, 3);
                mix_f64(&mut h, *length);
                mix_f64(&mut h, *radius);
                mix(&mut h, sides.unwrap_or(0) as u64);
            }
            Primitive::Extrude {
                points,
                depth,
                bevel,
                round,
                wall,
                open,
                ..
            } => {
                mix(&mut h, 4);
                mix(&mut h, points.len() as u64);
                for &(x, y) in points {
                    mix_f64(&mut h, x);
                    mix_f64(&mut h, y);
                }
                mix_f64(&mut h, *depth);
                mix_f64(&mut h, bevel.unwrap_or(-1.0));
                mix(&mut h, *round as u64);
                mix_f64(&mut h, wall.unwrap_or(-1.0));
                mix(&mut h, open.map_or(0, |o| o as u64 + 1));
            }
            Primitive::Wall {
                length,
                height,
                thickness,
                openings,
                ..
            } => {
                mix(&mut h, 5);
                mix_f64(&mut h, *length);
                mix_f64(&mut h, *height);
                mix_f64(&mut h, *thickness);
                mix(&mut h, openings.len() as u64);
            }
            Primitive::Tube {
                radii,
                sides,
                caps,
                path,
            } => {
                mix(&mut h, 6);
                mix_f64(&mut h, path.length());
                mix(&mut h, radii.len() as u64);
                for &r in radii {
                    mix_f64(&mut h, r);
                }
                mix(&mut h, sides.unwrap_or(0) as u64);
                mix(&mut h, *caps as u64);
            }
            Primitive::Sweep {
                points,
                path,
                twist,
                caps,
                ..
            } => {
                mix(&mut h, 7);
                mix(&mut h, points.len() as u64);
                mix_f64(&mut h, path.length());
                mix_f64(&mut h, *twist);
                mix(&mut h, *caps as u64);
            }
            Primitive::Loft { rings, caps, .. } => {
                mix(&mut h, 8);
                mix(&mut h, rings.len() as u64);
                for r in rings {
                    mix(&mut h, r.len() as u64);
                }
                mix(&mut h, *caps as u64);
            }
            Primitive::Baked { triangles, .. } => {
                mix(&mut h, 9);
                mix(&mut h, triangles.len() as u64);
                for t in triangles.iter().take(16) {
                    for v in &t.v {
                        mix_f64(&mut h, v.x);
                        mix_f64(&mut h, v.y);
                        mix_f64(&mut h, v.z);
                    }
                }
            }
            Primitive::Cloth(spec) => {
                mix(&mut h, 10);
                mix_f64(&mut h, spec.width);
                mix_f64(&mut h, spec.height);
                mix_f64(&mut h, spec.thickness);
                mix(&mut h, spec.seed as u64);
                mix(&mut h, spec.pins.len() as u64);
                mix(&mut h, spec.tears.len() as u64);
                mix(&mut h, spec.settled.is_some() as u64);
            }
            Primitive::Stuffed { triangles, meta } => {
                mix(&mut h, 11);
                mix(&mut h, triangles.len() as u64);
                mix(&mut h, meta.seed as u64);
            }
            Primitive::Rope(rope) => {
                mix(&mut h, 12);
                mix(&mut h, rope.centerline.len() as u64);
                mix_f64(&mut h, rope.radius);
                mix_f64(&mut h, rope.twist);
                mix(&mut h, rope.seed as u64);
            }
            Primitive::Cage(cage) => {
                mix(&mut h, 13);
                mix(&mut h, cage.poly.verts.len() as u64);
                mix(&mut h, cage.poly.faces.len() as u64);
                mix(&mut h, cage.triangles.len() as u64);
                for tri in cage.triangles.iter().take(16) {
                    for &v in &tri.v {
                        mix_f64(&mut h, v.x);
                        mix_f64(&mut h, v.y);
                        mix_f64(&mut h, v.z);
                    }
                }
            }
        }
        mix(&mut h, self.deforms.len() as u64);
        mix_f64(&mut h, self.smooth_crease.unwrap_or(-1.0));
        // Slice 35: parts at different texture weights never share (unchanged at weight 1).
        if self.game.texels.weight != 1.0 {
            mix_f64(&mut h, 7.0e4 + self.game.texels.weight);
        }
        if let Some(shade) = self.game.shade {
            mix(&mut h, shade.hash_code());
        }
        if let Some(ref mat) = self.material {
            mix(&mut h, 0x101);
            mat.hash_into(&mut h);
        } else if !self.baked_materials.is_empty() {
            mix(&mut h, 0x102);
            mix(&mut h, self.baked_materials.len() as u64);
            for m in &self.baked_materials {
                m.hash_into(&mut h);
            }
        } else if let Some(ref tex) = self.texture {
            mix(&mut h, 0x103);
            mix(&mut h, tex.kind as u64);
            for b in tex.color.hex.as_bytes() {
                mix(&mut h, *b as u64);
            }
        } else {
            mix(&mut h, 0x104);
            for b in self.color.hex.as_bytes() {
                mix(&mut h, *b as u64);
            }
        }
        h
    }

    pub fn has_texture(&self) -> bool {
        if self.texture.is_some() {
            return true;
        }
        if let Primitive::Baked { ref textures, .. } = self.primitive {
            return !textures.is_empty();
        }
        false
    }

    pub fn grime(
        &self,
        color: Color,
        below: f64,
        fade: f64,
        amount: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        validate_non_negative_finite("below", below)?;
        validate_positive_finite("fade", fade)?;
        validate_finite("amount", amount)?;
        if !(0.0..=1.0).contains(&amount) {
            return Err(format!(
                "amount: invalid value {amount}; must be between 0.0 and 1.0"
            ));
        }
        let max_y = self.bounds().max.y;
        self.apply_grime_with_max_y(color, below, fade, amount, seed.unwrap_or(build_seed), max_y)
    }

    pub(crate) fn apply_grime_with_max_y(
        &self,
        color: Color,
        below: f64,
        fade: f64,
        amount: f64,
        eff_seed: i64,
        max_y: f64,
    ) -> Result<Self, String> {
        let label = self.name.as_deref().unwrap_or_else(|| self.kind.prefix());
        if !self.has_texture() {
            return Err(format!(
                "grime: shape {label:?} has no texture; call .texture(...) before .grime(...)"
            ));
        }

        let mut next = self.clone();
        if let Some(ref mut tex) = next.texture {
            let v_repeat_m = TextureSpec::choose_v_repeat(tex.repeat_m(), max_y);
            tex.grime = Some(GrimeSpec {
                color: color.clone(),
                below,
                fade,
                amount,
                seed: eff_seed,
                v_repeat_m,
                max_y,
            });
        }
        if let Primitive::Baked {
            ref mut textures,
            ref mut palette_colors,
            ..
        } = next.primitive
        {
            intern_color_vec(palette_colors, &color);
            for tex in textures.iter_mut() {
                let v_repeat_m = TextureSpec::choose_v_repeat(tex.repeat_m(), max_y);
                tex.grime = Some(GrimeSpec {
                    color: color.clone(),
                    below,
                    fade,
                    amount,
                    seed: eff_seed,
                    v_repeat_m,
                    max_y,
                });
            }
        }
        Ok(next)
    }

    pub fn streaks(
        &self,
        color: Color,
        amount: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        validate_finite("amount", amount)?;
        if !(0.0..=1.0).contains(&amount) {
            return Err(format!(
                "amount: invalid value {amount}; must be between 0.0 and 1.0"
            ));
        }
        let mut ledges = Vec::new();
        self.collect_horizontal_ledge_ys(&mut ledges);
        dedup_sorted_ys(&mut ledges);
        let max_y = self.bounds().max.y;
        self.apply_streaks_with_ledges(color, amount, seed.unwrap_or(build_seed), max_y, &ledges)
    }

    pub(crate) fn collect_horizontal_ledge_ys(&self, out: &mut Vec<f64>) {
        let b = self.bounds();
        if b.max.y > 0.02 {
            out.push(b.max.y);
        }
        if b.min.y > 0.02 {
            out.push(b.min.y);
        }
        if let Primitive::Wall {
            height,
            ref openings,
            ..
        } = self.primitive
        {
            let base_y = b.min.y;
            for op in openings {
                if op.v_min > 0.02 && op.v_min < height - 0.02 {
                    out.push(base_y + op.v_min);
                }
                if op.v_max > 0.02 && op.v_max < height - 0.02 {
                    out.push(base_y + op.v_max);
                }
            }
        }
    }

    pub(crate) fn apply_streaks_with_ledges(
        &self,
        color: Color,
        amount: f64,
        eff_seed: i64,
        max_y: f64,
        ledges: &[f64],
    ) -> Result<Self, String> {
        let label = self.name.as_deref().unwrap_or_else(|| self.kind.prefix());
        if !self.has_texture() {
            return Err(format!(
                "streaks: shape {label:?} has no texture; call .texture(...) before .streaks(...)"
            ));
        }
        let mut next = self.clone();
        if let Some(ref mut tex) = next.texture {
            let v_repeat_m = TextureSpec::choose_v_repeat(tex.repeat_m(), max_y);
            tex.streaks = Some(StreaksSpec {
                color: color.clone(),
                amount,
                seed: eff_seed,
                v_repeat_m,
                max_y,
                ledge_ys: ledges.to_vec(),
            });
        }
        if let Primitive::Baked {
            ref mut textures,
            ref mut palette_colors,
            ..
        } = next.primitive
        {
            intern_color_vec(palette_colors, &color);
            for tex in textures.iter_mut() {
                let v_repeat_m = TextureSpec::choose_v_repeat(tex.repeat_m(), max_y);
                tex.streaks = Some(StreaksSpec {
                    color: color.clone(),
                    amount,
                    seed: eff_seed,
                    v_repeat_m,
                    max_y,
                    ledge_ys: ledges.to_vec(),
                });
            }
        }
        Ok(next)
    }

    pub fn chip(
        &self,
        amount: f64,
        corners: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        chip_part(self, amount, corners, seed, build_seed)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn displace_with_kind(
        &self,
        amount: f64,
        scale: f64,
        seed: Option<i64>,
        build_seed: i64,
        along: Option<Direction>,
        kind: DisplaceKind,
        detail: Option<f64>,
    ) -> Result<Self, String> {
        displace_part_with_kind(self, amount, scale, seed, build_seed, along, kind, detail)
    }

    pub fn subdivide(&self, edge: f64) -> Result<Self, String> {
        subdivide_part(self, edge)
    }

    pub fn facet(
        &self,
        count: usize,
        depth: f64,
        seed: Option<i64>,
        build_seed: i64,
        block_idx: Option<isize>,
    ) -> Result<Self, String> {
        facet_part(self, count, depth, seed, build_seed, block_idx)
    }

    pub fn split(
        &self,
        pieces: usize,
        seed: Option<i64>,
        gap: f64,
        name: Option<String>,
        build_seed: i64,
        block_idx: Option<isize>,
    ) -> Result<Group, String> {
        split_part(self, pieces, seed, gap, name, build_seed, block_idx)
    }

    pub fn reduce(&self, target_triangles: usize) -> Result<Self, String> {
        reduce_part(self, target_triangles)
    }

    pub fn bake_from(&self, high: Part) -> Self {
        let mut next = self.clone();
        next.bake_source = Some(Box::new(high));
        next
    }

    pub fn triangle_count(&self) -> usize {
        self.triangle_count_at(None)
    }

    pub fn triangle_count_at(&self, detail: Option<DetailLevel>) -> usize {
        let curve_detail = detail.unwrap_or(DetailLevel::Medium);
        let legacy_sides = detail.map(DetailLevel::circle_sides).unwrap_or(8);
        if !self.deforms.is_empty() {
            return self
                .build_mesh_with_options(String::new(), String::new(), detail, ShadingMode::Flat)
                .triangles
                .len();
        }
        match &self.primitive {
            Primitive::Box {
                bevel: None,
                wall: None,
                ..
            } => 12,
            Primitive::Box { wall: Some(_), .. } => 28,
            Primitive::Box {
                bevel: Some(_),
                round,
                ..
            } => {
                let k = if *round {
                    curve_detail.segments_for_angle(90.0)
                } else {
                    1
                };
                12 + 24 * k + 8 * k * k
            }
            Primitive::Lathe {
                profile,
                sides,
                smooth_profile: false,
                path_profile: None,
                wall: None,
                ..
            } => {
                let s = sides.unwrap_or_else(|| detail.map(DetailLevel::circle_sides).unwrap_or_else(|| default_round_sides(lathe_round_radius(profile, None))));
                lathe_triangle_count(profile, s, true)
            }
            Primitive::Lathe { .. } => self
                .build_mesh_with_options(String::new(), String::new(), detail, ShadingMode::Flat)
                .triangles
                .len(),
            Primitive::Rod { sides, radius, .. } => {
                let s = sides.unwrap_or_else(|| detail.map(DetailLevel::circle_sides).unwrap_or_else(|| default_round_sides(*radius)));
                2 * s + 2 * (s - 2)
            }
            Primitive::Extrude {
                points,
                bevel: None,
                wall: None,
                ..
            } => {
                let n = points.len();
                2 * (n - 2) + 2 * n
            }
            Primitive::Extrude { .. } => self
                .build_mesh_with_options(String::new(), String::new(), detail, ShadingMode::Flat)
                .triangles
                .len(),
            Primitive::Wall {
                openings,
                face_rects,
                side_quads,
                ..
            } => {
                if !openings.iter().any(ResolvedOpening::is_arched) {
                    face_rects.len() * 4 + side_quads.len() * 2
                } else {
                    self.build_mesh_with_options(
                        String::new(),
                        String::new(),
                        detail,
                        ShadingMode::Flat,
                    )
                    .triangles
                    .len()
                }
            }
            Primitive::Tube { .. } | Primitive::Sweep { .. } => self
                .build_mesh_with_options(String::new(), String::new(), detail, ShadingMode::Flat)
                .triangles
                .len(),
            Primitive::Loft { rings, sides, caps, .. } => {
                let s = sides.unwrap_or(legacy_sides);
                loft_triangle_count(rings.len(), s, *caps)
            }
            Primitive::Baked { triangles, .. } => {
                if detail.is_some()
                    && self
                        .baked_meta
                        .as_ref()
                        .is_some_and(|m| m.detail_replay.is_some())
                {
                    self.build_base_mesh_with_options(
                        String::new(),
                        String::new(),
                        detail,
                        ShadingMode::Flat,
                    )
                    .triangles
                    .len()
                } else {
                    triangles.len()
                }
            }
            Primitive::Cloth(_) | Primitive::Rope(_) => self
                .build_mesh_with_options(String::new(), String::new(), detail, ShadingMode::Flat)
                .triangles
                .len(),
            Primitive::Stuffed { triangles, .. } => triangles.len(),
            Primitive::Cage(cage) => cage.triangles.len(),
        }
    }

    fn transformed_envelope_points(&self) -> Vec<Vec3> {
        if !self.deforms.is_empty() {
            let m = self.build_mesh_with_options(
                String::new(),
                String::new(),
                None,
                ShadingMode::Flat,
            );
            let mut pts = Vec::with_capacity(m.triangles.len() * 3);
            for t in &m.triangles {
                pts.push(t.v[0]);
                pts.push(t.v[1]);
                pts.push(t.v[2]);
            }
            if !pts.is_empty() {
                return pts;
            }
        }
        match &self.primitive {
            Primitive::Box {
                width,
                height,
                depth,
                taper: (sx, sz),
                ..
            } => {
                let hx = width * 0.5;
                let hy = height * 0.5;
                let hz = depth * 0.5;
                let thx = hx * sx;
                let thz = hz * sz;
                let local = [
                    Vec3::new(-hx, -hy, -hz),
                    Vec3::new(hx, -hy, -hz),
                    Vec3::new(-thx, hy, -thz),
                    Vec3::new(thx, hy, -thz),
                    Vec3::new(-hx, -hy, hz),
                    Vec3::new(hx, -hy, hz),
                    Vec3::new(-thx, hy, thz),
                    Vec3::new(thx, hy, thz),
                ];
                local
                    .into_iter()
                    .map(|p| self.transform.transform_point(p))
                    .collect()
            }
            Primitive::Lathe {
                profile,
                sides,
                smooth_profile,
                path_profile,
                center_offset,
                ..
            } => {
                // Slice 39c, round 2: bounds keep the 8-gon of before (every default side count is a
                // multiple of 4, so its flat sides lie on the same axes): placement stays byte for byte.
                let s = sides.unwrap_or(8);
                let prof = if let Some(ref cp) = path_profile {
                    path_to_lathe_profile(cp, DetailLevel::Medium)
                        .unwrap_or_else(|_| profile.clone())
                } else if *smooth_profile {
                    sample_smooth_profile(profile, DetailLevel::Medium)
                } else {
                    profile.clone()
                };
                lathe_raw_vertices(&prof, s)
                    .into_iter()
                    .map(|p| self.transform.transform_point(p.sub(*center_offset)))
                    .collect()
            }
            Primitive::Rod {
                length,
                radius,
                sides,
            } => {
                let hy = length * 0.5;
                let profile = [(*radius, -hy), (*radius, hy)];
                lathe_raw_vertices(&profile, sides.unwrap_or(8)) // slice 39c, round 2: as the lathe's bounds above
                    .into_iter()
                    .map(|p| self.transform.transform_point(p))
                    .collect()
            }
            Primitive::Extrude { points, depth, .. } => {
                let hz = depth * 0.5;
                let mut out = Vec::with_capacity(points.len() * 2);
                for &(x, y) in points {
                    out.push(self.transform.transform_point(Vec3::new(x, y, hz)));
                    out.push(self.transform.transform_point(Vec3::new(x, y, -hz)));
                }
                out
            }
            Primitive::Wall {
                length,
                height,
                thickness,
                face_rects,
                openings,
                ..
            } => {
                let hl = *length * 0.5;
                let hh = *height * 0.5;
                let ht = *thickness * 0.5;
                let mut out = Vec::with_capacity(face_rects.len() * 8 + openings.len() * 8);
                for &[u0, u1, v0, v1] in face_rects {
                    let lu0 = u0 - hl;
                    let lu1 = u1 - hl;
                    let lv0 = v0 - hh;
                    let lv1 = v1 - hh;
                    for &lz in &[-ht, ht] {
                        out.push(self.transform.transform_point(Vec3::new(lu0, lv0, lz)));
                        out.push(self.transform.transform_point(Vec3::new(lu1, lv0, lz)));
                        out.push(self.transform.transform_point(Vec3::new(lu1, lv1, lz)));
                        out.push(self.transform.transform_point(Vec3::new(lu0, lv1, lz)));
                    }
                }
                for op in openings {
                    if op.is_arched() {
                        let lu0 = op.u_min - hl;
                        let lu1 = op.u_max - hl;
                        let lv0 = op.v_spring() - hh;
                        let lv1 = op.v_max - hh;
                        for &lz in &[-ht, ht] {
                            out.push(self.transform.transform_point(Vec3::new(lu0, lv0, lz)));
                            out.push(self.transform.transform_point(Vec3::new(lu1, lv0, lz)));
                            out.push(self.transform.transform_point(Vec3::new(lu1, lv1, lz)));
                            out.push(self.transform.transform_point(Vec3::new(lu0, lv1, lz)));
                        }
                    }
                }
                out
            }
            Primitive::Tube { .. } | Primitive::Sweep { .. } => {
                let m = self.build_mesh_with_options(
                    String::new(),
                    String::new(),
                    None,
                    ShadingMode::Flat,
                );
                let mut pts = Vec::with_capacity(m.triangles.len() * 3);
                for t in &m.triangles {
                    pts.push(t.v[0]);
                    pts.push(t.v[1]);
                    pts.push(t.v[2]);
                }
                pts
            }
            Primitive::Loft { rings, .. } => {
                let mut out = Vec::with_capacity(rings.len() * rings[0].len());
                for ring in rings {
                    for p in ring {
                        out.push(self.transform.transform_point(*p));
                    }
                }
                out
            }
            Primitive::Baked { triangles, .. } => {
                let mut out = Vec::with_capacity(triangles.len() * 3);
                for tri in triangles {
                    for &v in &tri.v {
                        out.push(self.transform.transform_point(v));
                    }
                }
                out
            }
            Primitive::Cloth(spec) => {
                if let Some(ref st) = spec.settled {
                    let ht = spec.thickness * 0.5;
                    let mut out = Vec::with_capacity(st.positions.len() * 2);
                    for &p in &st.positions {
                        let tp = self.transform.transform_point(p);
                        out.push(tp.add(Vec3::new(0.0, ht, 0.0)));
                        out.push(tp.sub(Vec3::new(0.0, ht, 0.0)));
                    }
                    out
                } else {
                    let hx = spec.width * 0.5;
                    let hy = spec.height * 0.5;
                    let hz = spec.thickness * 0.5;
                    let local = [
                        Vec3::new(-hx, -hy, -hz),
                        Vec3::new(hx, -hy, -hz),
                        Vec3::new(-hx, hy, -hz),
                        Vec3::new(hx, hy, -hz),
                        Vec3::new(-hx, -hy, hz),
                        Vec3::new(hx, -hy, hz),
                        Vec3::new(-hx, hy, hz),
                        Vec3::new(hx, hy, hz),
                    ];
                    local
                        .into_iter()
                        .map(|p| self.transform.transform_point(p))
                        .collect()
                }
            }
            Primitive::Stuffed { triangles, .. } => {
                let mut out = Vec::with_capacity(triangles.len() * 3);
                for tri in triangles {
                    for &v in &tri.v {
                        out.push(self.transform.transform_point(v));
                    }
                }
                out
            }
            Primitive::Rope(rope) => {
                let r = rope.radius;
                let mut out = Vec::with_capacity(rope.centerline.len() * 6);
                for &p in &rope.centerline {
                    let tp = self.transform.transform_point(p);
                    out.push(tp.add(Vec3::new(r, 0.0, 0.0)));
                    out.push(tp.add(Vec3::new(-r, 0.0, 0.0)));
                    out.push(tp.add(Vec3::new(0.0, r, 0.0)));
                    out.push(tp.add(Vec3::new(0.0, -r, 0.0)));
                    out.push(tp.add(Vec3::new(0.0, 0.0, r)));
                    out.push(tp.add(Vec3::new(0.0, 0.0, -r)));
                }
                out
            }
            Primitive::Cage(cage) => {
                cage.poly
                    .verts
                    .iter()
                    .map(|&v| self.transform.transform_point(v))
                    .collect()
            }
        }
    }

    /// Generate triangles in asset space using legacy defaults (8 sides for lathe/cyl/rod, Medium for curves) and flat shading.
    pub fn build_mesh(&self, resolved_name: String, path: String) -> PartMesh {
        self.build_mesh_with_options(resolved_name, path, None, ShadingMode::Flat)
    }

    /// Generate triangles in asset space with optional detail level and asset shading default.
    /// When `detail` is `None`, `lathe`/`cylinder`/`rod` without explicit `sides` keep the
    /// legacy 8-side default while curves, tubes, sweeps, bevels, arches, and bends use `Medium`.
    pub fn build_mesh_with_options(
        &self,
        resolved_name: String,
        path: String,
        detail: Option<DetailLevel>,
        default_shading: ShadingMode,
    ) -> PartMesh {
        let mut pm = self.build_base_mesh_with_options(resolved_name, path, detail, default_shading);
        if !self.soft_covers.is_empty() || self.cover_shell.is_some() {
            resolve_single_part_covers(&mut pm, &self.soft_covers, self.cover_shell.as_ref());
        }
        pm
    }

    pub(crate) fn build_base_mesh_with_options(
        &self,
        resolved_name: String,
        path: String,
        detail: Option<DetailLevel>,
        default_shading: ShadingMode,
    ) -> PartMesh {
        if let Some(post) = self.game.shape_post.clone() {
            // Slice 27b: build as the script made it, then apply the shape dials' mesh work.
            let mut plain = self.clone();
            plain.game.shape_post = None;
            let mut pm =
                plain.build_base_mesh_with_options(resolved_name, path, detail, default_shading);
            crate::shape_dials::apply_post(&post, &mut pm);
            // Slice 27c: a part the wobble warps is no copy of its siblings any more (a mirrored
            // copy is warped differently), so it shares no atlas charts and is no glTF instance.
            if post.warp.is_some_and(|w| w.amount > 0.0) {
                pm.copy_signature = 0;
            }
            return pm;
        }
        if self.game.morphs.is_empty() {
            return self.build_base_mesh_without_morphs(
                resolved_name,
                path,
                detail,
                default_shading,
            );
        }
        let mut base = self.build_base_mesh_for_morph_base(
            resolved_name.clone(),
            path.clone(),
            detail,
            default_shading,
        );
        let mut resolved_morphs: Vec<ResolvedMorphTarget> =
            Vec::with_capacity(self.game.morphs.len());
        for spec in &self.game.morphs {
            match &spec.source {
                MorphSource::Scale {
                    scale,
                    anchor,
                    at,
                    radius,
                } => {
                    resolved_morphs.push(resolve_scale_morph(
                        &spec.name, &base, *scale, *anchor, *at, *radius,
                    ));
                }
                MorphSource::TargetPart(tp) => {
                    if let Ok(rm) = self.resolve_target_part_morph(
                        &spec.name,
                        tp,
                        &base,
                        resolved_name.clone(),
                        path.clone(),
                        detail,
                        default_shading,
                    ) {
                        resolved_morphs.push(rm);
                    }
                }
                MorphSource::CageVerts(tv) => {
                    if let Primitive::Cage(ref cage) = self.primitive {
                        let flipped = self.transform.is_reflected();
                        let tri_verts_eff: Vec<[usize; 3]> = if flipped {
                            cage.tri_verts.iter().map(|&[a, b, c]| [a, c, b]).collect()
                        } else {
                            cage.tri_verts.clone()
                        };
                        let transformed: Option<Vec<Vec3>> =
                            if self.transform == RigidTransform::IDENTITY {
                                None
                            } else {
                                Some(
                                    tv.iter()
                                        .map(|p| self.transform.transform_point(*p))
                                        .collect(),
                                )
                            };
                        let tv_slice: &[Vec3] = transformed.as_deref().unwrap_or(tv.as_slice());
                        if let Ok(rm) = resolve_cage_verts_morph(
                            &spec.name,
                            &base,
                            &tri_verts_eff,
                            tv_slice,
                            self.game.shade,
                        ) {
                            resolved_morphs.push(rm);
                        }
                    }
                }
                MorphSource::TriVerts(ts) => {
                    if let Ok(rm) = resolve_tri_verts_morph(&spec.name, &base, ts, self.game.shade)
                    {
                        resolved_morphs.push(rm);
                    }
                }
            }
        }
        base.morph_targets = resolved_morphs;
        base
    }

    pub(crate) fn build_base_mesh_for_morph_base(
        &self,
        resolved_name: String,
        path: String,
        detail: Option<DetailLevel>,
        default_shading: ShadingMode,
    ) -> PartMesh {
        // If any TargetPart morph added Bend/Twist deforms beyond `self.deforms`, inject matching
        // `SliceOnly` planes into a clone of `self` so base & bent target share identical topology.
        let mut extra_slices: Vec<DeformOp> = Vec::new();
        for spec in &self.game.morphs {
            if let MorphSource::TargetPart(ref tp) = spec.source {
                if tp.deforms.len() > self.deforms.len() {
                    for op in &tp.deforms[self.deforms.len()..] {
                        match *op {
                            DeformOp::Bend {
                                degrees,
                                along,
                                s_min,
                                s_max,
                                ..
                            } => {
                                extra_slices.push(DeformOp::SliceOnly {
                                    along,
                                    s_min,
                                    s_max,
                                    degrees_for_segs: degrees,
                                });
                            }
                            DeformOp::Twist {
                                degrees,
                                along,
                                s_min,
                                s_max,
                                ..
                            } => {
                                extra_slices.push(DeformOp::SliceOnly {
                                    along,
                                    s_min,
                                    s_max,
                                    degrees_for_segs: degrees,
                                });
                            }
                            DeformOp::SliceOnly { .. } => {}
                        }
                    }
                }
            }
        }
        if extra_slices.is_empty() {
            return self.build_base_mesh_without_morphs(
                resolved_name,
                path,
                detail,
                default_shading,
            );
        }
        let mut sliced = self.clone();
        sliced.deforms.extend(extra_slices);
        sliced.build_base_mesh_without_morphs(resolved_name, path, detail, default_shading)
    }

    pub(crate) fn build_base_mesh_without_morphs(
        &self,
        resolved_name: String,
        path: String,
        detail: Option<DetailLevel>,
        default_shading: ShadingMode,
    ) -> PartMesh {
        let curve_detail = detail.unwrap_or(DetailLevel::Medium);
        let mut pinch_points: Vec<Vec3> = Vec::new();
        let mut curved_info: Vec<CurvedSurfaceInfo> = Vec::new();
        let mut colors: Vec<Color> = vec![self.color.clone()];
        let mut palette_colors: Option<Vec<Color>> = None;
        let mut baked_textures: Vec<TextureSpec> = Vec::new();
        let mut has_baked_smooth = false;
        let mut already_world = false;
        let mut soft_meta_out: Option<SoftMeshMeta> = None;
        let mut tri_point_ids: Vec<[u32; 3]> = Vec::new();
        let mut tri_body_point_ids: Vec<[u32; 3]> = Vec::new();
        let mut head_tri_mask: Vec<bool> = Vec::new();
        let mut person_nipple_spec: Option<Arc<crate::person::NippleMeshSpec>> = None;
        let mut person_face_spec: Option<Arc<crate::person_head::PersonFaceMeshSpec>> = None;
        let mut joint_offsets: BTreeMap<String, BTreeMap<String, [f64; 3]>> = BTreeMap::new();

        // Fast exact path for un-deformed classic primitives (guarantees byte-identical output!)
        let mut local_triangles: Vec<Triangle> = match &self.primitive {
            Primitive::Box {
                width,
                height,
                depth,
                taper: (sx, sz),
                bevel: None,
                wall: None,
                ..
            } => {
                let hx = width * 0.5;
                let hy = height * 0.5;
                let hz = depth * 0.5;
                let thx = hx * sx;
                let thz = hz * sz;

                let quads: [[Vec3; 4]; 6] = [
                    [
                        Vec3::new(-hx, -hy, hz),
                        Vec3::new(hx, -hy, hz),
                        Vec3::new(thx, hy, thz),
                        Vec3::new(-thx, hy, thz),
                    ],
                    [
                        Vec3::new(hx, -hy, -hz),
                        Vec3::new(-hx, -hy, -hz),
                        Vec3::new(-thx, hy, -thz),
                        Vec3::new(thx, hy, -thz),
                    ],
                    [
                        Vec3::new(hx, -hy, hz),
                        Vec3::new(hx, -hy, -hz),
                        Vec3::new(thx, hy, -thz),
                        Vec3::new(thx, hy, thz),
                    ],
                    [
                        Vec3::new(-hx, -hy, -hz),
                        Vec3::new(-hx, -hy, hz),
                        Vec3::new(-thx, hy, thz),
                        Vec3::new(-thx, hy, -thz),
                    ],
                    [
                        Vec3::new(-thx, hy, thz),
                        Vec3::new(thx, hy, thz),
                        Vec3::new(thx, hy, -thz),
                        Vec3::new(-thx, hy, -thz),
                    ],
                    [
                        Vec3::new(-hx, -hy, -hz),
                        Vec3::new(hx, -hy, -hz),
                        Vec3::new(hx, -hy, hz),
                        Vec3::new(-hx, -hy, hz),
                    ],
                ];

                let mut triangles = Vec::with_capacity(12);
                if self.deforms.is_empty() {
                    for quad in quads {
                        let v = quad.map(|p| self.transform.transform_point(p));
                        let n = v[1].sub(v[0]).cross(v[2].sub(v[0])).normalize();
                        let uv0 = box_project_tri([v[0], v[1], v[2]], n);
                        let uv1 = box_project_tri([v[0], v[2], v[3]], n);
                        triangles.push(Triangle {
                            v: [v[0], v[1], v[2]],
                            normal: n,
                            v_normals: [n, n, n],
                            color_idx: 0,
                            vertex_colors: None,
                            uv: uv0,
                            texture_idx: None,
                            chip_role: ChipRole::None,
                        });
                        triangles.push(Triangle {
                            v: [v[0], v[2], v[3]],
                            normal: n,
                            v_normals: [n, n, n],
                            color_idx: 0,
                            vertex_colors: None,
                            uv: uv1,
                            texture_idx: None,
                            chip_role: ChipRole::None,
                        });
                    }
                    already_world = true;
                } else {
                    for quad in quads {
                        let n = quad[1].sub(quad[0]).cross(quad[2].sub(quad[0])).normalize();
                        let uv0 = box_project_tri([quad[0], quad[1], quad[2]], n);
                        let uv1 = box_project_tri([quad[0], quad[2], quad[3]], n);
                        triangles.push(Triangle {
                            v: [quad[0], quad[1], quad[2]],
                            normal: n,
                            v_normals: [n, n, n],
                            color_idx: 0,
                            vertex_colors: None,
                            uv: uv0,
                            texture_idx: None,
                            chip_role: ChipRole::None,
                        });
                        triangles.push(Triangle {
                            v: [quad[0], quad[2], quad[3]],
                            normal: n,
                            v_normals: [n, n, n],
                            color_idx: 0,
                            vertex_colors: None,
                            uv: uv1,
                            texture_idx: None,
                            chip_role: ChipRole::None,
                        });
                    }
                }
                triangles
            }
            Primitive::Box {
                width,
                height,
                depth,
                wall: Some(w),
                open,
                ..
            } => build_hollow_box_local(*width, *height, *depth, *w, open.unwrap_or(OpenFace::Top))
                .expect("validated hollow box"),
            Primitive::Box {
                width,
                height,
                depth,
                taper,
                bevel: Some(b),
                round,
                ..
            } => {
                let (tris, ci) =
                    build_beveled_box_local(*width, *height, *depth, *taper, *b, *round, curve_detail);
                curved_info.extend(ci);
                tris
            }
            Primitive::Lathe {
                profile,
                sides,
                smooth_profile,
                path_profile,
                wall,
                side_colors,
                cap_color,
                center_offset,
            } => {
                let s = sides.unwrap_or_else(|| {
                    detail.map(DetailLevel::circle_sides).unwrap_or_else(|| default_round_sides(lathe_round_radius(profile, path_profile.as_ref())))
                });
                let outer_prof = if let Some(ref cp) = path_profile {
                    path_to_lathe_profile(cp, curve_detail).unwrap_or_else(|_| profile.clone())
                } else if *smooth_profile {
                    sample_smooth_profile(profile, curve_detail)
                } else {
                    profile.clone()
                };
                let max_r = outer_prof.iter().map(|p| p.0).fold(0.0_f64, f64::max);
                curved_info.push(CurvedSurfaceInfo {
                    turn_deg: 360.0 / (s as f64),
                    radius: max_r,
                });
                let (final_prof, emit_caps) = match wall {
                    // Slice 23b: a profile that turns back down is hollowed by offsetting its
                    // whole line; profiles that only rise keep the earlier code.
                    Some(w) if path_profile.is_none() && crate::lathe_profile::heights_decrease(profile) => (
                        crate::lathe_profile::hollow_recessed(&outer_prof, *w)
                            .or_else(|_| hollow_lathe_profile(&outer_prof, *w))
                            .expect("validated hollow lathe"),
                        false,
                    ),
                    Some(w) => (
                        hollow_lathe_profile(&outer_prof, *w).expect("validated hollow lathe"),
                        false,
                    ),
                    None => (outer_prof, true),
                };

                let xform = if self.deforms.is_empty() {
                    already_world = true;
                    self.transform
                } else {
                    RigidTransform::IDENTITY
                };
                let mesh = build_lathe_mesh(
                    resolved_name.clone(),
                    path.clone(),
                    &final_prof,
                    s,
                    side_colors,
                    cap_color,
                    *center_offset,
                    xform,
                    emit_caps,
                );
                colors = mesh.colors;
                mesh.triangles
            }
            Primitive::Rod {
                length,
                radius,
                sides,
            } => {
                let s = sides.unwrap_or_else(|| detail.map(DetailLevel::circle_sides).unwrap_or_else(|| default_round_sides(*radius)));
                curved_info.push(CurvedSurfaceInfo {
                    turn_deg: 360.0 / (s as f64),
                    radius: *radius,
                });
                let hy = length * 0.5;
                let profile = [(*radius, -hy), (*radius, hy)];
                let cols = [self.color.clone()];
                let xform = if self.deforms.is_empty() {
                    already_world = true;
                    self.transform
                } else {
                    RigidTransform::IDENTITY
                };
                let mesh = build_lathe_mesh(
                    resolved_name.clone(),
                    path.clone(),
                    &profile,
                    s,
                    &cols,
                    &self.color,
                    Vec3::ZERO,
                    xform,
                    true,
                );
                colors = mesh.colors;
                mesh.triangles
            }
            Primitive::Extrude {
                points,
                face_tris,
                depth,
                bevel: None,
                wall: None,
                ..
            } => {
                let hz = depth * 0.5;
                let n = points.len();
                let xform = if self.deforms.is_empty() {
                    self.transform
                } else {
                    RigidTransform::IDENTITY
                };
                let front_pts: Vec<Vec3> = points
                    .iter()
                    .map(|&(x, y)| xform.transform_point(Vec3::new(x, y, hz)))
                    .collect();
                let back_pts: Vec<Vec3> = points
                    .iter()
                    .map(|&(x, y)| xform.transform_point(Vec3::new(x, y, -hz)))
                    .collect();
                let front_n = xform.transform_normal(Vec3::new(0.0, 0.0, 1.0));
                let back_n = xform.transform_normal(Vec3::new(0.0, 0.0, -1.0));
                let mut triangles = Vec::with_capacity(2 * (n - 2) + 2 * n);
                for &[i0, i1, i2] in face_tris {
                    let tv = [front_pts[i0], front_pts[i1], front_pts[i2]];
                    triangles.push(Triangle {
                        v: tv,
                        normal: front_n,
                        v_normals: [front_n, front_n, front_n],
                        color_idx: 0,
                        vertex_colors: None,
                        uv: box_project_tri(tv, front_n),
                        texture_idx: None,
                        chip_role: ChipRole::None,
                    });
                }
                for &[i0, i1, i2] in face_tris {
                    let tv = [back_pts[i0], back_pts[i2], back_pts[i1]];
                    triangles.push(Triangle {
                        v: tv,
                        normal: back_n,
                        v_normals: [back_n, back_n, back_n],
                        color_idx: 0,
                        vertex_colors: None,
                        uv: box_project_tri(tv, back_n),
                        texture_idx: None,
                        chip_role: ChipRole::None,
                    });
                }
                for i in 0..n {
                    let j = (i + 1) % n;
                    let f0 = front_pts[i];
                    let f1 = front_pts[j];
                    let b1 = back_pts[j];
                    let b0 = back_pts[i];
                    let side_n = b0.sub(f0).cross(b1.sub(f0)).normalize();
                    let tv0 = [f0, b0, b1];
                    let tv1 = [f0, b1, f1];
                    triangles.push(Triangle {
                        v: tv0,
                        normal: side_n,
                        v_normals: [side_n, side_n, side_n],
                        color_idx: 0,
                        vertex_colors: None,
                        uv: box_project_tri(tv0, side_n),
                        texture_idx: None,
                        chip_role: ChipRole::None,
                    });
                    triangles.push(Triangle {
                        v: tv1,
                        normal: side_n,
                        v_normals: [side_n, side_n, side_n],
                        color_idx: 0,
                        vertex_colors: None,
                        uv: box_project_tri(tv1, side_n),
                        texture_idx: None,
                        chip_role: ChipRole::None,
                    });
                }
                if self.deforms.is_empty() {
                    already_world = true;
                }
                triangles
            }
            Primitive::Extrude {
                points,
                face_tris,
                depth,
                wall: Some(w),
                open,
                ..
            } => build_hollow_extrude_local(
                points,
                face_tris,
                *depth,
                *w,
                open.unwrap_or(OpenFace::Front),
            )
            .expect("validated hollow extrude"),
            Primitive::Extrude {
                points,
                depth,
                bevel: Some(b),
                round,
                ..
            } => {
                let (tris, ci) = build_beveled_extrude_local(points, *depth, *b, *round, curve_detail)
                    .expect("validated beveled extrude");
                curved_info.extend(ci);
                tris
            }
            Primitive::Wall {
                length,
                height,
                thickness,
                openings,
                face_rects,
                side_quads,
            } => {
                let hl = *length * 0.5;
                let hh = *height * 0.5;
                let ht = *thickness * 0.5;
                let xform = if self.deforms.is_empty() {
                    self.transform
                } else {
                    RigidTransform::IDENTITY
                };
                let mut triangles =
                    Vec::with_capacity(face_rects.len() * 4 + side_quads.len() * 2);

                let push_quad = |tris: &mut Vec<Triangle>, q: [Vec3; 4]| {
                    let v = q.map(|p| xform.transform_point(p));
                    let n = v[1].sub(v[0]).cross(v[2].sub(v[0])).normalize();
                    let tv0 = [v[0], v[1], v[2]];
                    let tv1 = [v[0], v[2], v[3]];
                    tris.push(Triangle {
                        v: tv0,
                        normal: n,
                        v_normals: [n, n, n],
                        color_idx: 0,
                        vertex_colors: None,
                        uv: box_project_tri(tv0, n),
                        texture_idx: None,
                        chip_role: ChipRole::None,
                    });
                    tris.push(Triangle {
                        v: tv1,
                        normal: n,
                        v_normals: [n, n, n],
                        color_idx: 0,
                        vertex_colors: None,
                        uv: box_project_tri(tv1, n),
                        texture_idx: None,
                        chip_role: ChipRole::None,
                    });
                };

                for &[u0, u1, v0, v1] in face_rects {
                    let lu0 = u0 - hl;
                    let lu1 = u1 - hl;
                    let lv0 = v0 - hh;
                    let lv1 = v1 - hh;
                    push_quad(
                        &mut triangles,
                        [
                            Vec3::new(lu0, lv0, ht),
                            Vec3::new(lu1, lv0, ht),
                            Vec3::new(lu1, lv1, ht),
                            Vec3::new(lu0, lv1, ht),
                        ],
                    );
                    push_quad(
                        &mut triangles,
                        [
                            Vec3::new(lu1, lv0, -ht),
                            Vec3::new(lu0, lv0, -ht),
                            Vec3::new(lu0, lv1, -ht),
                            Vec3::new(lu1, lv1, -ht),
                        ],
                    );
                }

                for sq in side_quads {
                    let quad = match sq.dir {
                        WallSideDir::PosU => {
                            let lu = sq.fixed - hl;
                            let lv0 = sq.span0 - hh;
                            let lv1 = sq.span1 - hh;
                            [
                                Vec3::new(lu, lv0, ht),
                                Vec3::new(lu, lv0, -ht),
                                Vec3::new(lu, lv1, -ht),
                                Vec3::new(lu, lv1, ht),
                            ]
                        }
                        WallSideDir::NegU => {
                            let lu = sq.fixed - hl;
                            let lv0 = sq.span0 - hh;
                            let lv1 = sq.span1 - hh;
                            [
                                Vec3::new(lu, lv0, -ht),
                                Vec3::new(lu, lv0, ht),
                                Vec3::new(lu, lv1, ht),
                                Vec3::new(lu, lv1, -ht),
                            ]
                        }
                        WallSideDir::PosV => {
                            let lv = sq.fixed - hh;
                            let lu0 = sq.span0 - hl;
                            let lu1 = sq.span1 - hl;
                            [
                                Vec3::new(lu0, lv, ht),
                                Vec3::new(lu1, lv, ht),
                                Vec3::new(lu1, lv, -ht),
                                Vec3::new(lu0, lv, -ht),
                            ]
                        }
                        WallSideDir::NegV => {
                            let lv = sq.fixed - hh;
                            let lu0 = sq.span0 - hl;
                            let lu1 = sq.span1 - hl;
                            [
                                Vec3::new(lu0, lv, -ht),
                                Vec3::new(lu1, lv, -ht),
                                Vec3::new(lu1, lv, ht),
                                Vec3::new(lu0, lv, ht),
                            ]
                        }
                    };
                    push_quad(&mut triangles, quad);
                }

                // Emit spandrels and curved arch reveals for any arched openings.
                // Collect global wall grid lines (us, vs) so spandrel outer edges match every
                // neighbouring solid wall grid cell vertex-for-vertex (zero T-junctions).
                if openings.iter().any(ResolvedOpening::is_arched) {
                    let mut grid_us = vec![0.0_f64, *length];
                    let mut grid_vs = vec![0.0_f64, *height];
                    for o in openings {
                        grid_us.push(o.u_min);
                        grid_us.push(o.u_max);
                        grid_vs.push(o.v_min);
                        grid_vs.push(o.v_max);
                        if o.is_arched() {
                            grid_us.push(o.u_mid());
                            grid_vs.push(o.v_spring());
                        }
                    }
                    grid_us.sort_by(|a, b| a.total_cmp(b));
                    grid_us.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
                    grid_vs.sort_by(|a, b| a.total_cmp(b));
                    grid_vs.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);

                    for op in openings {
                        if !op.is_arched() {
                            continue;
                        }
                        let (left_half, right_half) = op.sample_arch_halves(curve_detail);
                        let cl_f =
                            xform.transform_point(Vec3::new(op.u_min - hl, op.v_max - hh, ht));
                        let cl_b =
                            xform.transform_point(Vec3::new(op.u_min - hl, op.v_max - hh, -ht));
                        let cr_f =
                            xform.transform_point(Vec3::new(op.u_max - hl, op.v_max - hh, ht));
                        let cr_b =
                            xform.transform_point(Vec3::new(op.u_max - hl, op.v_max - hh, -ht));

                        // Grid ticks along outer vertical & top edges of this opening's spandrel
                        let vs_edge: Vec<f64> = grid_vs
                            .iter()
                            .copied()
                            .filter(|&v| v >= op.v_spring() - 1e-9 && v <= op.v_max + 1e-9)
                            .collect();
                        let us_left: Vec<f64> = grid_us
                            .iter()
                            .copied()
                            .filter(|&u| u >= op.u_min - 1e-9 && u <= op.u_mid() + 1e-9)
                            .collect();
                        let us_right: Vec<f64> = grid_us
                            .iter()
                            .copied()
                            .filter(|&u| u >= op.u_mid() - 1e-9 && u <= op.u_max + 1e-9)
                            .collect();

                        let n_l = left_half.len() - 1;
                        for (idx, w) in left_half.windows(2).enumerate() {
                            let (ua, va) = w[0];
                            let (ub, vb) = w[1];
                            let af = xform.transform_point(Vec3::new(ua - hl, va - hh, ht));
                            let bf = xform.transform_point(Vec3::new(ub - hl, vb - hh, ht));
                            let ab = xform.transform_point(Vec3::new(ua - hl, va - hh, -ht));
                            let bb = xform.transform_point(Vec3::new(ub - hl, vb - hh, -ht));

                            if idx == 0 && vs_edge.len() > 2 {
                                for vw in vs_edge.windows(2) {
                                    let p0f = xform.transform_point(Vec3::new(op.u_min - hl, vw[0] - hh, ht));
                                    let p1f = xform.transform_point(Vec3::new(op.u_min - hl, vw[1] - hh, ht));
                                    let p0b = xform.transform_point(Vec3::new(op.u_min - hl, vw[0] - hh, -ht));
                                    let p1b = xform.transform_point(Vec3::new(op.u_min - hl, vw[1] - hh, -ht));
                                    push_tri(&mut triangles, p1f, p0f, bf, 0);
                                    push_tri(&mut triangles, p1b, bb, p0b, 0);
                                }
                            } else if idx + 1 == n_l && us_left.len() > 2 {
                                for uw in us_left.windows(2) {
                                    let p0f = xform.transform_point(Vec3::new(uw[0] - hl, op.v_max - hh, ht));
                                    let p1f = xform.transform_point(Vec3::new(uw[1] - hl, op.v_max - hh, ht));
                                    let p0b = xform.transform_point(Vec3::new(uw[0] - hl, op.v_max - hh, -ht));
                                    let p1b = xform.transform_point(Vec3::new(uw[1] - hl, op.v_max - hh, -ht));
                                    push_tri(&mut triangles, p0f, af, p1f, 0);
                                    push_tri(&mut triangles, p0b, p1b, ab, 0);
                                }
                            } else {
                                push_tri(&mut triangles, cl_f, af, bf, 0);
                                push_tri(&mut triangles, cl_b, bb, ab, 0);
                            }

                            push_tri(&mut triangles, af, ab, bb, 0);
                            push_tri(&mut triangles, af, bb, bf, 0);
                        }

                        let n_r = right_half.len() - 1;
                        for (idx, w) in right_half.windows(2).enumerate() {
                            let (ua, va) = w[0];
                            let (ub, vb) = w[1];
                            let af = xform.transform_point(Vec3::new(ua - hl, va - hh, ht));
                            let bf = xform.transform_point(Vec3::new(ub - hl, vb - hh, ht));
                            let ab = xform.transform_point(Vec3::new(ua - hl, va - hh, -ht));
                            let bb = xform.transform_point(Vec3::new(ub - hl, vb - hh, -ht));

                            if idx == 0 && us_right.len() > 2 {
                                for uw in us_right.windows(2) {
                                    let p0f = xform.transform_point(Vec3::new(uw[0] - hl, op.v_max - hh, ht));
                                    let p1f = xform.transform_point(Vec3::new(uw[1] - hl, op.v_max - hh, ht));
                                    let p0b = xform.transform_point(Vec3::new(uw[0] - hl, op.v_max - hh, -ht));
                                    let p1b = xform.transform_point(Vec3::new(uw[1] - hl, op.v_max - hh, -ht));
                                    push_tri(&mut triangles, p1f, p0f, bf, 0);
                                    push_tri(&mut triangles, p1b, bb, p0b, 0);
                                }
                            } else if idx + 1 == n_r && vs_edge.len() > 2 {
                                for vw in vs_edge.windows(2) {
                                    let p0f = xform.transform_point(Vec3::new(op.u_max - hl, vw[0] - hh, ht));
                                    let p1f = xform.transform_point(Vec3::new(op.u_max - hl, vw[1] - hh, ht));
                                    let p0b = xform.transform_point(Vec3::new(op.u_max - hl, vw[0] - hh, -ht));
                                    let p1b = xform.transform_point(Vec3::new(op.u_max - hl, vw[1] - hh, -ht));
                                    push_tri(&mut triangles, p1f, af, p0f, 0);
                                    push_tri(&mut triangles, p1b, p0b, ab, 0);
                                }
                            } else {
                                push_tri(&mut triangles, cr_f, af, bf, 0);
                                push_tri(&mut triangles, cr_b, bb, ab, 0);
                            }

                            push_tri(&mut triangles, af, ab, bb, 0);
                            push_tri(&mut triangles, af, bb, bf, 0);
                        }
                    }
                }

                if self.deforms.is_empty() {
                    already_world = true;
                }
                triangles
            }
            Primitive::Loft {
                rings,
                sections,
                sides,
                caps,
            } => {
                let xform = if self.deforms.is_empty() {
                    already_world = true;
                    self.transform
                } else {
                    RigidTransform::IDENTITY
                };
                if let (Some(d), None) = (detail, sides) {
                    if !sections.is_empty() {
                        let s = d.circle_sides();
                        if let Ok(rebuilt_rings) = build_loft_rings(sections, s) {
                            build_loft_triangles(&rebuilt_rings, *caps, xform)
                        } else {
                            build_loft_triangles(rings, *caps, xform)
                        }
                    } else {
                        build_loft_triangles(rings, *caps, xform)
                    }
                } else {
                    build_loft_triangles(rings, *caps, xform)
                }
            }
            Primitive::Baked {
                triangles,
                colors: baked_colors,
                palette_colors: baked_pal,
                textures: baked_tex,
                has_baked_smooth: baked_smooth,
                pinch_points: baked_pinches,
                curved_info: baked_ci,
            } => {
                if let (Some(d), Some(replay)) = (
                    detail,
                    self.baked_meta
                        .as_ref()
                        .and_then(|m| m.detail_replay.as_ref()),
                ) {
                    let replayed = replay_detail_part(
                        self,
                        replay,
                        d,
                        resolved_name.clone(),
                        path.clone(),
                        default_shading,
                    );
                    return replayed;
                }
                colors = baked_colors.clone();
                palette_colors = Some(baked_pal.clone());
                baked_textures = baked_tex.clone();
                has_baked_smooth = *baked_smooth;
                pinch_points.extend(baked_pinches.iter().copied());
                curved_info.extend(baked_ci.iter().copied());
                if self.deforms.is_empty() {
                    already_world = true;
                    if self.transform == RigidTransform::IDENTITY {
                        triangles.clone()
                    } else {
                        triangles
                            .iter()
                            .map(|t| Triangle {
                                v: t.v.map(|p| self.transform.transform_point(p)),
                                normal: self.transform.transform_normal(t.normal),
                                v_normals: t.v_normals.map(|vn| self.transform.transform_normal(vn)),
                                color_idx: t.color_idx,
                                vertex_colors: t.vertex_colors,
                                uv: t.uv,
                                texture_idx: t.texture_idx,
                                chip_role: t.chip_role,
                            })
                            .collect()
                    }
                } else {
                    triangles.clone()
                }
            }
            Primitive::Tube {
                path: cp,
                radii,
                sides,
                caps,
            } => {
                let (tris, pinches, ci) = build_tube_local(cp, radii, *sides, *caps, curve_detail);
                pinch_points.extend(pinches);
                curved_info.extend(ci);
                tris
            }
            Primitive::Sweep {
                points,
                face_tris,
                path: cp,
                twist,
                caps,
            } => {
                let (tris, pinches, ci) =
                    build_sweep_local(points, face_tris, cp, *twist, *caps, curve_detail);
                pinch_points.extend(pinches);
                curved_info.extend(ci);
                tris
            }
            Primitive::Cloth(spec) => {
                let display_col = self
                    .material
                    .as_ref()
                    .map(MaterialSpec::preview_color)
                    .unwrap_or_else(|| self.color.clone());
                let (tris, meta) = spec.build_shell_triangles(&display_col, 0);
                soft_meta_out = Some(meta);
                tris
            }
            Primitive::Stuffed { triangles, meta } => {
                soft_meta_out = Some((**meta).clone());
                triangles.clone()
            }
            Primitive::Rope(rope) => {
                let sides = rope
                    .sides
                    .unwrap_or_else(|| curve_detail.circle_sides().min(16));
                let (tris, pinches, ci) = build_rope_mesh_triangles(
                    &rope.centerline,
                    rope.radius,
                    sides,
                    rope.twist,
                    false,
                    rope.caps,
                    curve_detail,
                    0,
                )
                .unwrap_or_else(|_| (Vec::new(), Vec::new(), Vec::new()));
                pinch_points.extend(pinches);
                curved_info.extend(ci);
                let world_centerline: Vec<Vec3> = rope
                    .centerline
                    .iter()
                    .map(|p| self.transform.transform_point(*p))
                    .collect();
                soft_meta_out = Some(SoftMeshMeta {
                    kind: SoftKind::Rope,
                    stiffness: 0.7,
                    thickness: rope.radius * 2.0,
                    seed: rope.seed,
                    wrinkle_strength: 0.0,
                    rope_twist: rope.twist,
                    rope_radius: rope.radius,
                    rope_centerline: world_centerline,
                    rope_caps: rope.caps,
                    rope_is_coil: rope.is_coil,
                    coil_turns: rope.coil_turns,
                    settled: rope.settled,
                    steps_run: rope.steps_run,
                    final_max_move_m: rope.final_max_move_m,
                    max_stretch_ratio: 1.0,
                    expects_rest: false,
                    pin_count: 0,
                    collider_names: Vec::new(),
                    pattern: None,
                    cloth_front_tri_count: 0,
                    cloth_tri_grid_uv: Vec::new(),
                });
                tris
            }
            Primitive::Cage(cage) => {
                colors = cage.colors.clone();
                palette_colors = Some(cage.palette_colors.clone());
                baked_textures = cage.textures.clone();
                has_baked_smooth = cage.has_baked_smooth;
                if cage.person_meta.is_some()
                    && self.deforms.is_empty()
                    && cage.tri_verts.len() == cage.triangles.len()
                {
                    person_nipple_spec = cage
                        .person_meta
                        .as_ref()
                        .and_then(|m| m.nipple_spec.clone());
                    person_face_spec = cage
                        .person_meta
                        .as_ref()
                        .and_then(|m| m.face_spec.clone());
                    if let Some(ref pm) = cage.person_meta {
                        joint_offsets = pm.key_joint_offsets.clone();
                    }
                    tri_point_ids = cage
                        .tri_verts
                        .iter()
                        .map(|tv| [tv[0] as u32, tv[1] as u32, tv[2] as u32])
                        .collect();
                    if cage.body_point_ids.len() == cage.poly.verts.len() {
                        tri_body_point_ids = cage
                            .tri_verts
                            .iter()
                            .map(|tv| [
                                cage.body_point_ids[tv[0]],
                                cage.body_point_ids[tv[1]],
                                cage.body_point_ids[tv[2]],
                            ])
                            .collect();
                    }
                    if cage.head_tri_mask.len() == cage.triangles.len() {
                        head_tri_mask = cage.head_tri_mask.clone();
                    }
                }
                if self.deforms.is_empty() {
                    already_world = true;
                    if self.transform == RigidTransform::IDENTITY {
                        cage.triangles.clone()
                    } else {
                        cage.triangles
                            .iter()
                            .map(|t| Triangle {
                                v: t.v.map(|p| self.transform.transform_point(p)),
                                normal: self.transform.transform_normal(t.normal),
                                v_normals: t.v_normals.map(|vn| self.transform.transform_normal(vn)),
                                color_idx: t.color_idx,
                                vertex_colors: t.vertex_colors,
                                uv: t.uv,
                                texture_idx: t.texture_idx,
                                chip_role: t.chip_role,
                            })
                            .collect()
                    }
                } else {
                    cage.triangles.clone()
                }
            }
        };

        let is_round = matches!(
            self.primitive,
            Primitive::Lathe { .. }
                | Primitive::Rod { .. }
                | Primitive::Loft { .. }
                | Primitive::Tube { .. }
                | Primitive::Sweep { .. }
                | Primitive::Cloth(_)
                | Primitive::Stuffed { .. }
                | Primitive::Rope(_)
        );
        let has_deforms = !self.deforms.is_empty();

        if !already_world {
            if has_deforms {
                // If wood texture is attached to a deformed box/extrude/wall, project wood UVs
                // on the rest-pose geometry BEFORE bending/twisting so grain follows the curve.
                if !is_round && !matches!(self.primitive, Primitive::Baked { .. }) {
                    if let Some(ref tex_spec) = self.texture {
                        if tex_spec.kind == TextureKind::Wood {
                            let rest_axis = longest_aabb_axis(bounds_of_triangles(&local_triangles));
                            for tri in &mut local_triangles {
                                let (uv, _) = wood_project_tri(tri.v, tri.normal, rest_axis);
                                tri.uv = uv;
                            }
                        }
                    }
                }
                local_triangles = apply_deforms(local_triangles, &self.deforms, curve_detail);
                has_baked_smooth = false;
            }

            // Transform local triangles and pinch points into asset space
            let reproject_box_uv = !has_deforms
                && matches!(
                    self.primitive,
                    Primitive::Box { .. } | Primitive::Extrude { .. }
                );
            for tri in &mut local_triangles {
                tri.v = [
                    self.transform.transform_point(tri.v[0]),
                    self.transform.transform_point(tri.v[1]),
                    self.transform.transform_point(tri.v[2]),
                ];
                let n = tri.v[1]
                    .sub(tri.v[0])
                    .cross(tri.v[2].sub(tri.v[0]))
                    .normalize();
                tri.normal = n;
                tri.v_normals = [n, n, n];
                if reproject_box_uv {
                    tri.uv = box_project_tri(tri.v, n);
                }
            }
            for p in &mut pinch_points {
                *p = self.transform.transform_point(*p);
            }
        }

        let mut mesh = finalize_part_mesh(
            resolved_name,
            path,
            colors,
            palette_colors,
            baked_textures,
            local_triangles,
            self.transform.is_reflected(),
            self.smooth_crease,
            default_shading,
            has_baked_smooth,
            pinch_points,
            curved_info,
        );

        // Attach Part-level procedural texture (for un-baked primitives; Baked/Cage already store their textures).
        if !matches!(self.primitive, Primitive::Baked { .. } | Primitive::Cage(_)) {
            if let Some(ref tex_spec) = self.texture {
                let longest_axis = longest_aabb_axis(mesh.bounds);
                apply_part_texture_to_mesh(&mut mesh, tex_spec, is_round, longest_axis, has_deforms);
            }
        } else if !mesh.textures.is_empty() {
            // For baked parts with grime/streaks, keep high top/bottom faces above grime height clean.
            apply_height_layer_top_face_filter(&mut mesh);
        }

        // Attach Slice 8 layered PBR material(s) and copy-group metadata.
        if let Some(ref mat) = self.material {
            mesh.materials = vec![mat.clone()];
            mesh.tri_material.clear();
            mesh.palette_colors = mat.palette_colors();
        } else if !self.baked_materials.is_empty() {
            mesh.materials = self.baked_materials.clone();
            mesh.tri_material = self.baked_tri_materials.clone();
        }
        crate::grain::settle_grain_along(&mut mesh);
        mesh.copy_signature = self.copy_signature();
        mesh.from_copy_op = self.from_copy_op;
        mesh.is_mirrored_copy = self.is_mirrored_copy;
        mesh.texels = self.game.texels;
        mesh.detail_tag = self.detail_tag;
        mesh.outline = self.outline;
        mesh.glow = self.glow.clone();
        mesh.soft_meta = soft_meta_out.or_else(|| crate::part_scale::scaled_stuffed_meta(self));
        mesh.gradient_spec = self.capture_gradient_spec();
        if let Some(ref g) = self.glow {
            intern_color_vec(&mut mesh.palette_colors, &g.color);
        }
        mesh.needs_general_unwrap = self.needs_general_unwrap;
        mesh.is_displaced = self.is_displaced;
        mesh.split_volume_ratio = self.split_volume_ratio;
        mesh.bake_source = self.bake_source.as_ref().map(|hi| {
            let hi_name = hi
                .name
                .clone()
                .unwrap_or_else(|| format!("{}_high", mesh.name));
            Arc::new(hi.build_mesh_with_options(hi_name, String::new(), detail, default_shading))
        });
        mesh.decals = self.decals.clone();
        mesh.stains = self.stains.clone();
        for st in &self.stains {
            intern_color_vec(&mut mesh.palette_colors, &st.color);
        }
        if let Some(cs) = self
            .baked_meta
            .as_ref()
            .and_then(|m| m.cover_sets.as_ref())
            .filter(|cs| cs.fits(mesh.triangles.len()))
        {
            for set in &cs.sets {
                for op in &set.covers {
                    intern_color_vec(&mut mesh.palette_colors, &op.color);
                }
                for st in &set.stains {
                    intern_color_vec(&mut mesh.palette_colors, &st.color);
                }
            }
            mesh.merged_covers = Some(cs.clone());
        }
        mesh.part_kind = self.kind;
        mesh.tri_point_ids = tri_point_ids;
        mesh.tri_body_point_ids = tri_body_point_ids;
        mesh.head_tri_mask = head_tri_mask;
        mesh.person_nipple_spec = person_nipple_spec;
        mesh.person_face_spec = person_face_spec;
        mesh.joint_offsets = joint_offsets;
        mesh.part_transform = self.transform;
        mesh.source_id = self.game.source_id;
        mesh.library_tag = self.game.library_tag;
        mesh.collision_override = self.game.collision;
        crate::shade::apply_part_shade(self.game.shade, &mut mesh);
        mesh
    }

    // -----------------------------------------------------------------------
    // Slice 15: Soft Goods (`cloth`, `stuffed`, `rope`) constructors & ops
    // -----------------------------------------------------------------------

    /// Extract world-space collider triangles from this `Part` (for `drape_over`, `pin_to`, `settle_on`).
    pub fn extract_collider_tris(&self, fallback_name: &str) -> Vec<ColliderTri> {
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| fallback_name.to_string());
        let pm = self.build_base_mesh_with_options(
            name.clone(),
            name.clone(),
            None,
            ShadingMode::Flat,
        );
        pm.triangles
            .iter()
            .filter_map(|t| ColliderTri::from_verts(t.v, name.clone()))
            .collect()
    }

    pub fn new_cloth(
        width: f64,
        height: f64,
        thickness: f64,
        density: f64,
        color: Color,
        seed: i64,
        name: Option<String>,
    ) -> Result<Self, String> {
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        let spec = ClothSpec::new(width, height, thickness, density, seed)?;
        Ok(Self {
            name,
            kind: PartKind::Cloth,
            primitive: Primitive::Cloth(Box::new(spec)),
            color,
            transform: RigidTransform::IDENTITY,
            joint: None,
            texture: None,
            material: None,
            baked_materials: Vec::new(),
            baked_tri_materials: Vec::new(),
            from_copy_op: false,
            is_mirrored_copy: false,
            deforms: Vec::new(),
            smooth_crease: Some(55.0),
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
            game: PartGameMeta::fresh(),
        })
    }

    fn require_cloth_spec(&self, op: &str) -> Result<&ClothSpec, String> {
        match &self.primitive {
            Primitive::Cloth(spec) => Ok(spec),
            _ => Err(format!(
                "{op}() is only supported on cloth parts created by mw.cloth(), got a {} part",
                self.kind.prefix()
            )),
        }
    }

    pub fn cloth_add_pins(&self, pins: Vec<ClothPinSpec>) -> Result<Self, String> {
        let spec = self.require_cloth_spec("pin")?;
        let mut next_spec = spec.clone();
        next_spec.pins.extend(pins);
        let mut next = self.clone();
        next.primitive = Primitive::Cloth(Box::new(next_spec));
        Ok(next)
    }

    pub fn cloth_pin_to(
        &self,
        along: ClothEdge,
        every: Option<f64>,
        count: Option<usize>,
        target_bounds: Aabb,
        target_name: String,
        target_tris: Vec<ColliderTri>,
    ) -> Result<Self, String> {
        let spec = self.require_cloth_spec("pin_to")?;
        if let Some(ev) = every {
            validate_positive_finite("every", ev)?;
        }
        let (sx, sy, sz) = target_bounds.size();
        let c = target_bounds.center();
        // Identify the rod's primary horizontal axis (usually X, or Z if rod runs front-back)
        let (start, end, radius) = if sx >= sz && sx >= sy {
            (
                Vec3::new(target_bounds.min.x, c.y, c.z),
                Vec3::new(target_bounds.max.x, c.y, c.z),
                0.5 * sy.max(sz),
            )
        } else if sz >= sy {
            (
                Vec3::new(c.x, c.y, target_bounds.min.z),
                Vec3::new(c.x, c.y, target_bounds.max.z),
                0.5 * sx.max(sy),
            )
        } else {
            (
                Vec3::new(c.x, target_bounds.min.y, c.z),
                Vec3::new(c.x, target_bounds.max.y, c.z),
                0.5 * sx.max(sz),
            )
        };
        let mut next_spec = spec.clone();
        next_spec.pin_to_ops.push(PinToSpec {
            along,
            every,
            count,
            target_start: start,
            target_end: end,
            target_center: c,
            target_radius: radius,
            target_name: target_name.clone(),
            target_tris,
        });
        if !next_spec.collider_names.contains(&target_name) {
            next_spec.collider_names.push(target_name);
        }
        let mut next = self.clone();
        next.primitive = Primitive::Cloth(Box::new(next_spec));
        Ok(next)
    }

    pub fn cloth_drape_over(
        &self,
        tris: Vec<ColliderTri>,
        names: Vec<String>,
    ) -> Result<Self, String> {
        let spec = self.require_cloth_spec("drape_over")?;
        let mut next_spec = spec.clone();
        next_spec.colliders.extend(tris);
        for n in names {
            if !next_spec.collider_names.contains(&n) {
                next_spec.collider_names.push(n);
            }
        }
        let mut next = self.clone();
        next.primitive = Primitive::Cloth(Box::new(next_spec));
        Ok(next)
    }

    pub fn cloth_tear(&self, at: [f64; 2], size: f64, seed: i64) -> Result<Self, String> {
        let spec = self.require_cloth_spec("tear")?;
        validate_positive_finite("size", size)?;
        if !at[0].is_finite() || !at[1].is_finite() || !(0.0..=1.0).contains(&at[0]) || !(0.0..=1.0).contains(&at[1]) {
            return Err(format!(
                "at: invalid cloth UV {:?}; expected (u, v) in [0.0, 1.0]",
                at
            ));
        }
        let mut next_spec = spec.clone();
        next_spec.tears.push(TearSpec { at, size, seed });
        next_spec.refresh_post_settle_modifications();
        let mut next = self.clone();
        next.primitive = Primitive::Cloth(Box::new(next_spec));
        Ok(next)
    }

    pub fn cloth_fray(&self, edge: ClothEdge, depth: f64, seed: i64) -> Result<Self, String> {
        let spec = self.require_cloth_spec("fray")?;
        validate_positive_finite("depth", depth)?;
        let mut next_spec = spec.clone();
        next_spec.frays.push(FraySpec { edge, depth, seed });
        next_spec.refresh_post_settle_modifications();
        let mut next = self.clone();
        next.primitive = Primitive::Cloth(Box::new(next_spec));
        Ok(next)
    }

    pub fn cloth_cut_edge(
        &self,
        edge: ClothEdge,
        shape: CutEdgeShape,
        count: usize,
        depth: Option<f64>,
    ) -> Result<Self, String> {
        let spec = self.require_cloth_spec("cut_edge")?;
        if count == 0 {
            return Err("count: must be >= 1".to_string());
        }
        if let Some(d) = depth {
            validate_positive_finite("depth", d)?;
        }
        let mut next_spec = spec.clone();
        next_spec.cut_edges.push(CutEdgeSpec {
            edge,
            shape,
            count,
            depth,
        });
        next_spec.refresh_post_settle_modifications();
        let mut next = self.clone();
        next.primitive = Primitive::Cloth(Box::new(next_spec));
        Ok(next)
    }

    pub fn cloth_settle(
        &self,
        gravity: f64,
        stiffness: f64,
        wind: Vec3,
        steps: Option<usize>,
        floor_y: Option<f64>,
    ) -> Result<Self, String> {
        let spec = self.require_cloth_spec("settle")?;
        let settled_spec = spec.simulate(self.transform, gravity, stiffness, wind, steps, floor_y)?;
        let mut next = self.clone();
        next.primitive = Primitive::Cloth(Box::new(settled_spec));
        next.transform = RigidTransform::IDENTITY;
        Ok(next)
    }

    pub fn new_stuffed(
        params: &StuffedParams,
        color: Color,
        name: Option<String>,
    ) -> Result<Self, String> {
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        let (triangles, meta) = build_stuffed_mesh(params, 0)?;
        Ok(Self {
            name,
            kind: PartKind::Stuffed,
            primitive: Primitive::Stuffed {
                triangles,
                meta: Box::new(meta),
            },
            color,
            transform: RigidTransform::IDENTITY,
            joint: None,
            texture: None,
            material: None,
            baked_materials: Vec::new(),
            baked_tri_materials: Vec::new(),
            from_copy_op: false,
            is_mirrored_copy: false,
            deforms: Vec::new(),
            smooth_crease: Some(60.0),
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
            game: PartGameMeta::fresh(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_rope(
        path: &CurvePath,
        radius: f64,
        twist: f64,
        settle: bool,
        slack: f64,
        gravity: f64,
        steps: Option<usize>,
        pin_start: bool,
        pin_end: bool,
        floor_y: Option<f64>,
        explicit_colliders: Vec<ColliderTri>,
        collider_names: Vec<String>,
        auto_scene_collide: bool,
        sides: Option<usize>,
        caps: bool,
        color: Color,
        seed: i64,
        name: Option<String>,
    ) -> Result<Self, String> {
        validate_positive_finite("radius", radius)?;
        validate_non_negative_finite("twist", twist)?;
        validate_non_negative_finite("slack", slack)?;
        validate_finite("gravity", gravity)?;
        if let Some(s) = sides {
            if s < 3 {
                return Err(format!("sides: invalid value {s}; must be >= 3"));
            }
        }
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }

        let (raw_pts, is_coil, coil_turns) = if let Some(cspec) = path.coil_spec() {
            (build_coil_centerline(cspec, radius, 24), true, cspec.turns)
        } else {
            (path.sample(DetailLevel::Medium), false, 0.0)
        };

        let (centerline, settled_flag, steps_run, final_max_move_m, settle_spec) = if settle {
            let bvh = ColliderBvh::build(explicit_colliders.clone());
            let res = settle_rope_polyline(
                &raw_pts,
                radius,
                slack,
                gravity,
                steps,
                pin_start,
                pin_end,
                floor_y,
                &bvh,
                seed,
            );
            let spec = RopeSettleSpec {
                raw_points: raw_pts,
                radius,
                slack,
                gravity,
                steps,
                pin_start,
                pin_end,
                floor_y,
                explicit_colliders,
                collider_names,
                auto_scene_collide,
                twist,
                sides,
                caps,
                seed,
            };
            (
                res.points,
                res.settled,
                res.steps_run,
                res.final_max_move_m,
                Some(spec),
            )
        } else {
            (raw_pts, true, 0, 0.0, None)
        };

        Ok(Self {
            name,
            kind: PartKind::Rope,
            primitive: Primitive::Rope(Box::new(RopePrimitive {
                centerline,
                radius,
                twist,
                sides,
                caps,
                settled: settled_flag,
                steps_run,
                final_max_move_m,
                is_coil,
                coil_turns,
                seed,
                settle_spec,
            })),
            color,
            transform: RigidTransform::IDENTITY,
            joint: None,
            texture: None,
            material: None,
            baked_materials: Vec::new(),
            baked_tri_materials: Vec::new(),
            from_copy_op: false,
            is_mirrored_copy: false,
            deforms: Vec::new(),
            smooth_crease: Some(55.0),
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
            game: PartGameMeta::fresh(),
        })
    }
}

fn aabb_axis_range(aabb: Aabb, axis: Vec3) -> (f64, f64) {
    let corners = [
        Vec3::new(aabb.min.x, aabb.min.y, aabb.min.z),
        Vec3::new(aabb.max.x, aabb.min.y, aabb.min.z),
        Vec3::new(aabb.min.x, aabb.max.y, aabb.min.z),
        Vec3::new(aabb.max.x, aabb.max.y, aabb.min.z),
        Vec3::new(aabb.min.x, aabb.min.y, aabb.max.z),
        Vec3::new(aabb.max.x, aabb.min.y, aabb.max.z),
        Vec3::new(aabb.min.x, aabb.max.y, aabb.max.z),
        Vec3::new(aabb.max.x, aabb.max.y, aabb.max.z),
    ];
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for c in corners {
        let d = c.dot(axis);
        if d < lo {
            lo = d;
        }
        if d > hi {
            hi = d;
        }
    }
    (lo, hi)
}

#[allow(clippy::too_many_arguments)]
fn finalize_part_mesh(
    name: String,
    path: String,
    colors: Vec<Color>,
    palette_colors: Option<Vec<Color>>,
    textures: Vec<TextureSpec>,
    mut triangles: Vec<Triangle>,
    is_reflected: bool,
    explicit_crease: Option<f64>,
    default_shading: ShadingMode,
    has_baked_smooth: bool,
    pinch_points: Vec<Vec3>,
    curved_info: Vec<CurvedSurfaceInfo>,
) -> PartMesh {
    if is_reflected {
        for tri in &mut triangles {
            tri.v.swap(1, 2);
            tri.uv.swap(1, 2);
            if let Some(ref mut vc) = tri.vertex_colors {
                vc.swap(1, 2);
            }
            if has_baked_smooth {
                tri.v_normals.swap(1, 2);
            }
            let n = tri.v[1]
                .sub(tri.v[0])
                .cross(tri.v[2].sub(tri.v[0]))
                .normalize();
            tri.normal = n;
            if !has_baked_smooth {
                tri.v_normals = [n, n, n];
            }
        }
    }
    let effective_crease = match explicit_crease {
        Some(c) => Some(c),
        None => match default_shading {
            ShadingMode::Smooth => Some(40.0),
            ShadingMode::Flat => None,
        },
    };
    let (is_smooth, crease_deg) = match effective_crease {
        Some(c) if c > 1e-6 => {
            compute_smooth_normals(&mut triangles, c);
            (true, c)
        }
        _ if has_baked_smooth => (true, 40.0),
        _ => (false, 0.0),
    };
    let bounds = bounds_of_triangles(&triangles);
    let pal_cols = palette_colors.unwrap_or_else(|| colors.clone());
    PartMesh {
        name,
        path,
        palette_colors: pal_cols,
        colors,
        textures,
        materials: Vec::new(),
        tri_material: Vec::new(),
        copy_signature: 0,
        texels: crate::texels::TexelOpts::default(),
        from_copy_op: false,
        is_mirrored_copy: false,
        bounds,
        triangles,
        is_smooth,
        crease_deg,
        pinch_points,
        curved_info,
        skin_data: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        tri_cover_blend: Vec::new(),
        cover_shell_meta: None,
        decals: Vec::new(),
        soft_covers: Vec::new(),
        stains: Vec::new(),
        soft_meta: None,
        gradient_spec: None,
        part_kind: PartKind::Box,
        part_transform: RigidTransform::IDENTITY,
        source_id: 0,
        library_tag: 0,
        collision_override: None,
        morph_targets: Vec::new(),
        merged_covers: None,
        tri_point_ids: Vec::new(),
        tri_body_point_ids: Vec::new(),
        head_tri_mask: Vec::new(),
        person_nipple_spec: None,
        person_face_spec: None,
        joint_offsets: BTreeMap::new(),
    }
}

/// Extract a polygon cage's world-space `PolyMesh` and world-space triangle vertex indices
/// `[v0, v1, v2]` (1-to-1 with the triangles produced by `build_base_mesh_without_morphs`).
/// Follows `DetailReplay::Scale` and `DetailReplay::Gradient` wrappers as well as transforms and
/// mirrors, returning `None` if the part is not cage-backed or has non-empty `deforms`.
fn extract_cage_poly_and_tri_verts(
    part: &Part,
) -> Option<(crate::subdiv::PolyMesh, Vec<[usize; 3]>)> {
    if !part.deforms.is_empty() {
        return None;
    }
    match &part.primitive {
        Primitive::Cage(cage) => {
            let world_poly = cage.poly.transformed(part.transform);
            let tri_verts = if part.transform.is_reflected() {
                cage.tri_verts.iter().map(|&[a, b, c]| [a, c, b]).collect()
            } else {
                cage.tri_verts.clone()
            };
            Some((world_poly, tri_verts))
        }
        Primitive::Baked { .. } => {
            let replay = part.baked_meta.as_ref()?.detail_replay.as_ref()?;
            let (mut poly, mut tri_verts) = match replay {
                DetailReplay::Scale {
                    source,
                    factors,
                    pivot,
                } => {
                    let (mut p, tv) = extract_cage_poly_and_tri_verts(source)?;
                    for v in &mut p.verts {
                        *v = crate::part_scale::scale_point(*v, *factors, *pivot);
                    }
                    (p, tv)
                }
                DetailReplay::Gradient { source, .. } => extract_cage_poly_and_tri_verts(source)?,
                _ => return None,
            };
            if part.transform != RigidTransform::IDENTITY {
                poly = poly.transformed(part.transform);
                if part.transform.is_reflected() {
                    for tv in &mut tri_verts {
                        tv.swap(1, 2);
                    }
                }
            }
            Some((poly, tri_verts))
        }
        _ => None,
    }
}

/// When `base` and `target` are both un-deformed `Primitive::Cage` parts with the same world-space
/// polygon layout, rebuild `target`'s cached triangles using `base`'s exact diagonal choices and
/// kept-triangle set.
fn align_cage_morph_target(base: &Part, target: &mut Part) {
    if !base.deforms.is_empty() || !target.deforms.is_empty() {
        return;
    }
    let (Primitive::Cage(base_cage), Primitive::Cage(target_cage)) =
        (&base.primitive, &mut target.primitive)
    else {
        return;
    };
    if base_cage.tri_verts.len() != base_cage.triangles.len() {
        return;
    }
    let base_world = base_cage.poly.transformed(base.transform);
    let target_world = target_cage.poly.transformed(target.transform);
    if !poly_layouts_match(&base_world, &target_world) {
        return;
    }
    let flip = base.transform.is_reflected() != target.transform.is_reflected();
    let target_local_tri_verts: Vec<[usize; 3]> = if flip {
        base_cage.tri_verts.iter().map(|&[a, b, c]| [a, c, b]).collect()
    } else {
        base_cage.tri_verts.clone()
    };
    let mut new_tris = Vec::with_capacity(target_local_tri_verts.len());
    for (ti, &[v0, v1, v2]) in target_local_tri_verts.iter().enumerate() {
        let bt = &base_cage.triangles[ti];
        let p0 = target_cage.poly.verts[v0];
        let p1 = target_cage.poly.verts[v1];
        let p2 = target_cage.poly.verts[v2];
        let cross = p1.sub(p0).cross(p2.sub(p0));
        let len = cross.length();
        let n = if len > 1e-15 {
            cross.scale(1.0 / len)
        } else {
            bt.normal
        };
        new_tris.push(Triangle {
            v: [p0, p1, p2],
            normal: n,
            v_normals: [n, n, n],
            color_idx: bt.color_idx,
            vertex_colors: bt.vertex_colors,
            uv: bt.uv,
            texture_idx: bt.texture_idx,
            chip_role: bt.chip_role,
        });
    }
    target_cage.triangles = new_tris;
    target_cage.tri_verts = target_local_tri_verts;
    target_cage.has_baked_smooth = false;
}

#[derive(Debug, Clone)]
pub enum BandError {
    WrongPartType(String),
    InvalidValue(String),
}

/// Ring vertex offsets per unit apothem `r` (distance from axis to the middle of each flat side).
/// Multiplying by `r` places the midpoint of every flat side at distance `r` from the axis,
/// and ring corners at `r / cos(pi / sides)`.
fn ring_unit_offsets(sides: usize) -> Vec<(f64, f64)> {
    let step = (2.0 * PI) / (sides as f64);
    let inv_cos = 1.0 / (PI / (sides as f64)).cos();
    (0..sides)
        .map(|i| {
            let theta = (i as f64 - 0.5) * step;
            (theta.sin() * inv_cos, theta.cos() * inv_cos)
        })
        .collect()
}

/// Slice 39c (round 2): the sides of a round part (cylinder, lathe, rod) with no `sides=` and no
/// asset `detail=`: the fewest, in steps of 4 from 8 to 48, that keep each facet's middle within
/// 3 mm of the true circle. It was always 8, so a 30 cm stump or a turned mug came out octagonal.
/// Parts under about 3.2 cm across the radius keep 8.
pub fn default_round_sides(radius: f64) -> usize {
    const SAG_M: f64 = 0.003;
    if !radius.is_finite() || radius <= 0.0 {
        return 8;
    }
    // sagitta = r (1 - cos(pi / n)) ~ r pi^2 / (2 n^2)
    let n = std::f64::consts::PI * (radius / (2.0 * SAG_M)).sqrt();
    let n4 = ((n / 4.0).ceil() as usize) * 4;
    n4.clamp(8, 48)
}

/// The largest radius of a lathe profile (or of its curve), for `default_round_sides`.
pub(crate) fn lathe_round_radius(profile: &[(f64, f64)], path_profile: Option<&CurvePath>) -> f64 {
    let from = |pr: &[(f64, f64)]| pr.iter().map(|p| p.0.abs()).fold(0.0_f64, f64::max);
    match path_profile {
        Some(cp) if profile.is_empty() => path_to_lathe_profile(cp, DetailLevel::Medium).map(|pr| from(&pr)).unwrap_or(0.0),
        _ => from(profile),
    }
}

fn lathe_raw_vertices(profile: &[(f64, f64)], sides: usize) -> Vec<Vec3> {
    let offsets = ring_unit_offsets(sides);
    let mut pts = Vec::with_capacity(profile.len() * sides);
    for &(r, h) in profile {
        if r == 0.0 {
            pts.push(Vec3::new(0.0, h, 0.0));
        } else {
            for &(ox, oz) in &offsets {
                pts.push(Vec3::new(r * ox, h, r * oz));
            }
        }
    }
    pts
}

fn lathe_triangle_count(profile: &[(f64, f64)], sides: usize, emit_caps: bool) -> usize {
    let mut count = 0;
    for win in profile.windows(2) {
        let (r0, h0) = win[0];
        let (r1, h1) = win[1];
        if (r0 - r1).abs() <= 1e-12 && (h0 - h1).abs() <= 1e-12 {
            continue;
        }
        if r0 > 0.0 && r1 > 0.0 {
            count += 2 * sides;
        } else if r0 > 0.0 || r1 > 0.0 {
            count += sides;
        }
    }
    if emit_caps {
        if profile.first().is_some_and(|(r, _)| *r > 0.0) {
            count += sides - 2;
        }
        if profile.last().is_some_and(|(r, _)| *r > 0.0) {
            count += sides - 2;
        }
    }
    count
}

#[allow(clippy::too_many_arguments)]
fn build_lathe_mesh(
    resolved_name: String,
    path: String,
    profile: &[(f64, f64)],
    sides: usize,
    side_colors: &[Color],
    cap_color: &Color,
    center_offset: Vec3,
    transform: RigidTransform,
    emit_caps: bool,
) -> PartMesh {
    let offsets = ring_unit_offsets(sides);

    let mut colors: Vec<Color> = Vec::new();
    let mut intern_color = |c: &Color| -> usize {
        if let Some(pos) = colors.iter().position(|existing| existing == c) {
            pos
        } else {
            let idx = colors.len();
            colors.push(c.clone());
            idx
        }
    };

    let side_color_indices: Vec<usize> = (0..sides)
        .map(|s| intern_color(&side_colors[s % side_colors.len()]))
        .collect();
    let cap_color_idx = intern_color(cap_color);

    let ring_point = |r: f64, h: f64, i: usize| -> Vec3 {
        let (ox, oz) = offsets[i % sides];
        let local = Vec3::new(r * ox, h, r * oz).sub(center_offset);
        transform.transform_point(local)
    };
    let ring_local = |r: f64, h: f64, i: usize| -> Vec3 {
        let (ox, oz) = offsets[i % sides];
        Vec3::new(r * ox, h, r * oz).sub(center_offset)
    };
    let axis_point = |h: f64| -> Vec3 {
        let local = Vec3::new(0.0, h, 0.0).sub(center_offset);
        transform.transform_point(local)
    };

    let arc_lengths = lathe_profile_arc_lengths(profile);
    let circumference = lathe_uv_circumference(profile);
    let mut triangles = Vec::with_capacity(lathe_triangle_count(profile, sides, emit_caps));

    for (seg_idx, win) in profile.windows(2).enumerate() {
        let (r0, h0) = win[0];
        let (r1, h1) = win[1];
        if (r0 - r1).abs() <= 1e-12 && (h0 - h1).abs() <= 1e-12 {
            continue;
        }
        let v0 = -arc_lengths[seg_idx];
        let v1 = -arc_lengths[seg_idx + 1];

        if r0 > 0.0 && r1 > 0.0 {
            for s in 0..sides {
                let b0 = ring_point(r0, h0, s);
                let b1 = ring_point(r0, h0, s + 1);
                let t1 = ring_point(r1, h1, s + 1);
                let t0 = ring_point(r1, h1, s);
                let n = b1.sub(b0).cross(t1.sub(b0)).normalize();
                let ci = side_color_indices[s];
                let (u0, u1) = lathe_side_u_span(s, sides, circumference);
                triangles.push(Triangle {
                    v: [b0, b1, t1],
                    normal: n,
                    v_normals: [n, n, n],
                    color_idx: ci,
                    vertex_colors: None,
                    uv: [[u0, v0], [u1, v0], [u1, v1]],
                    texture_idx: None,
                    chip_role: ChipRole::None,
                });
                triangles.push(Triangle {
                    v: [b0, t1, t0],
                    normal: n,
                    v_normals: [n, n, n],
                    color_idx: ci,
                    vertex_colors: None,
                    uv: [[u0, v0], [u1, v1], [u0, v1]],
                    texture_idx: None,
                    chip_role: ChipRole::None,
                });
            }
        } else if r0 > 0.0 && r1 == 0.0 {
            let apex = axis_point(h1);
            for s in 0..sides {
                let b0 = ring_point(r0, h0, s);
                let b1 = ring_point(r0, h0, s + 1);
                let n = b1.sub(b0).cross(apex.sub(b0)).normalize();
                let (u0, u1) = lathe_side_u_span(s, sides, circumference);
                let um = 0.5 * (u0 + u1);
                triangles.push(Triangle {
                    v: [b0, b1, apex],
                    normal: n,
                    v_normals: [n, n, n],
                    color_idx: side_color_indices[s],
                    vertex_colors: None,
                    uv: [[u0, v0], [u1, v0], [um, v1]],
                    texture_idx: None,
                    chip_role: ChipRole::None,
                });
            }
        } else if r0 == 0.0 && r1 > 0.0 {
            let apex = axis_point(h0);
            for s in 0..sides {
                let t1 = ring_point(r1, h1, s + 1);
                let t0 = ring_point(r1, h1, s);
                let n = t1.sub(apex).cross(t0.sub(apex)).normalize();
                let (u0, u1) = lathe_side_u_span(s, sides, circumference);
                let um = 0.5 * (u0 + u1);
                triangles.push(Triangle {
                    v: [apex, t1, t0],
                    normal: n,
                    v_normals: [n, n, n],
                    color_idx: side_color_indices[s],
                    vertex_colors: None,
                    uv: [[um, v0], [u1, v1], [u0, v1]],
                    texture_idx: None,
                    chip_role: ChipRole::None,
                });
            }
        }
    }

    if emit_caps {
        if let Some(&(r0, h0)) = profile.first() {
            if r0 > 0.0 {
                let v0 = ring_point(r0, h0, 0);
                let l0 = ring_local(r0, h0, 0);
                let uv0 = lathe_cap_uv(l0.x, l0.z, false);
                let n = transform.transform_normal(Vec3::new(0.0, -1.0, 0.0));
                for i in 1..(sides - 1) {
                    let vi = ring_point(r0, h0, i);
                    let vi1 = ring_point(r0, h0, i + 1);
                    let li = ring_local(r0, h0, i);
                    let li1 = ring_local(r0, h0, i + 1);
                    triangles.push(Triangle {
                        v: [v0, vi1, vi],
                        normal: n,
                        v_normals: [n, n, n],
                        color_idx: cap_color_idx,
                        vertex_colors: None,
                        uv: [
                            uv0,
                            lathe_cap_uv(li1.x, li1.z, false),
                            lathe_cap_uv(li.x, li.z, false),
                        ],
                        texture_idx: None,
                        chip_role: ChipRole::None,
                    });
                }
            }
        }

        if let Some(&(rn, hn)) = profile.last() {
            if rn > 0.0 {
                let v0 = ring_point(rn, hn, 0);
                let l0 = ring_local(rn, hn, 0);
                let uv0 = lathe_cap_uv(l0.x, l0.z, true);
                let n = transform.transform_normal(Vec3::new(0.0, 1.0, 0.0));
                for i in 1..(sides - 1) {
                    let vi = ring_point(rn, hn, i);
                    let vi1 = ring_point(rn, hn, i + 1);
                    let li = ring_local(rn, hn, i);
                    let li1 = ring_local(rn, hn, i + 1);
                    triangles.push(Triangle {
                        v: [v0, vi, vi1],
                        normal: n,
                        v_normals: [n, n, n],
                        color_idx: cap_color_idx,
                        vertex_colors: None,
                        uv: [
                            uv0,
                            lathe_cap_uv(li.x, li.z, true),
                            lathe_cap_uv(li1.x, li1.z, true),
                        ],
                        texture_idx: None,
                        chip_role: ChipRole::None,
                    });
                }
            }
        }
    }

    let bounds = bounds_of_triangles(&triangles);
    PartMesh {
        name: resolved_name,
        path,
        palette_colors: colors.clone(),
        colors,
        textures: Vec::new(),
        materials: Vec::new(),
        tri_material: Vec::new(),
        copy_signature: 0,
        texels: crate::texels::TexelOpts::default(),
        from_copy_op: false,
        is_mirrored_copy: false,
        bounds,
        triangles,
        is_smooth: false,
        crease_deg: 0.0,
        pinch_points: Vec::new(),
        curved_info: Vec::new(),
        skin_data: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: None,
        needs_general_unwrap: false,
        is_displaced: false,
        split_volume_ratio: None,
        bake_source: None,
        tri_cover_blend: Vec::new(),
        cover_shell_meta: None,
        decals: Vec::new(),
        soft_covers: Vec::new(),
        stains: Vec::new(),
        soft_meta: None,
        gradient_spec: None,
        part_kind: PartKind::Box,
        part_transform: RigidTransform::IDENTITY,
        source_id: 0,
        library_tag: 0,
        collision_override: None,
        morph_targets: Vec::new(),
        merged_covers: None,
        tri_point_ids: Vec::new(),
        tri_body_point_ids: Vec::new(),
        head_tri_mask: Vec::new(),
        person_nipple_spec: None,
        person_face_spec: None,
        joint_offsets: BTreeMap::new(),
    }
}

fn clip_profile(profile: &[(f64, f64)], lower: f64, upper: f64) -> Vec<(f64, f64)> {
    const EPS: f64 = 1e-12;
    let r_low = sample_radius_exiting(profile, lower);
    let r_high = sample_radius_entering(profile, upper);

    let mut out = Vec::new();
    out.push((r_low, lower));
    for &(r, h) in profile {
        if h > lower + EPS && h < upper - EPS {
            out.push((r, h));
        }
    }
    out.push((r_high, upper));
    out
}

fn sample_radius_exiting(profile: &[(f64, f64)], target: f64) -> f64 {
    const EPS: f64 = 1e-12;
    for win in profile.windows(2) {
        let (r0, h0) = win[0];
        let (r1, h1) = win[1];
        if h1 > target + EPS && h0 <= target + EPS {
            if (h1 - h0).abs() <= EPS {
                return r1;
            }
            let t = ((target - h0) / (h1 - h0)).clamp(0.0, 1.0);
            return r0 + (r1 - r0) * t;
        }
    }
    profile.last().unwrap().0
}

fn sample_radius_entering(profile: &[(f64, f64)], target: f64) -> f64 {
    const EPS: f64 = 1e-12;
    for win in profile.windows(2).rev() {
        let (r0, h0) = win[0];
        let (r1, h1) = win[1];
        if h0 < target - EPS && h1 >= target - EPS {
            if (h1 - h0).abs() <= EPS {
                return r0;
            }
            let t = ((target - h0) / (h1 - h0)).clamp(0.0, 1.0);
            return r0 + (r1 - r0) * t;
        }
    }
    profile.first().unwrap().0
}

#[derive(Debug, Clone, PartialEq)]
pub enum SceneNode {
    Part(Part),
    Group(Group),
    Socket(Socket),
    Skeleton(Skeleton),
    Collider(ColliderSpec),
}

impl SceneNode {
    pub fn geometry_bounds(&self) -> Option<Aabb> {
        match self {
            Self::Part(p) => Some(p.bounds()),
            Self::Group(g) => g.geometry_bounds(),
            Self::Socket(_) | Self::Skeleton(_) | Self::Collider(_) => None,
        }
    }

    pub fn bounds(&self) -> Aabb {
        match self {
            Self::Part(p) => p.bounds(),
            Self::Group(g) => g.bounds(),
            Self::Socket(s) => s.bounds(),
            Self::Collider(c) => c.bounds(),
            Self::Skeleton(sk) => {
                let mut pts = Vec::with_capacity(sk.bones.len() * 2);
                for b in &sk.bones {
                    pts.push(b.head);
                    pts.push(b.tail);
                }
                Aabb::from_points(&pts)
            }
        }
    }

    pub fn translate(&self, delta: Vec3) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.translate(delta)),
            Self::Group(g) => Self::Group(g.translate(delta)),
            Self::Socket(s) => Self::Socket(s.translate(delta)),
            // Slice 28: a skeleton carried in a group moves with it.
            Self::Skeleton(sk) => Self::Skeleton(crate::part_scale::map_skeleton(sk, |p| p.add(delta))),
            Self::Collider(c) => Self::Collider(c.translate(delta)),
        }
    }

    pub fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.rotate_around(axis, degrees, pivot)),
            Self::Group(g) => Self::Group(g.rotate_around(axis, degrees, pivot)),
            Self::Socket(s) => Self::Socket(s.rotate_around(axis, degrees, pivot)),
            Self::Skeleton(sk) => {
                let m = Mat3::from_axis_angle_deg(axis, degrees);
                Self::Skeleton(crate::part_scale::map_skeleton(sk, |p| {
                    m.mul_vec(p.sub(pivot)).add(pivot)
                }))
            }
            Self::Collider(c) => Self::Collider(c.rotate_around(axis, degrees, pivot)),
        }
    }

    pub fn reflect(&self, across: Direction, at: Vec3) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.reflect(across, at, None)),
            Self::Group(g) => Self::Group(g.reflect(across, at, None)),
            Self::Socket(s) => {
                let new_name = swap_mirror_name(&s.name, across);
                Self::Socket(s.reflect(across.unit_vec(), at, new_name))
            }
            Self::Skeleton(sk) => Self::Skeleton(sk.clone()),
            Self::Collider(c) => {
                let new_name = c.name.as_ref().map(|n| swap_mirror_name(n, across));
                Self::Collider(c.reflect(across, at, new_name))
            }
        }
    }

    pub fn with_suffix(&self, idx: usize) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.with_suffix(idx)),
            Self::Group(g) => Self::Group(g.with_suffix(idx)),
            Self::Socket(s) => Self::Socket(s.with_suffix(idx)),
            Self::Skeleton(sk) => Self::Skeleton(sk.clone()),
            Self::Collider(c) => Self::Collider(c.with_suffix(idx)),
        }
    }

    pub fn on_bone(&self, bone_name: &str) -> Result<Self, String> {
        match self {
            Self::Part(p) => Ok(Self::Part(p.on_bone(bone_name.to_string())?)),
            Self::Group(g) => Ok(Self::Group(g.on_bone(bone_name.to_string())?)),
            Self::Socket(s) => Ok(Self::Socket(s.on_bone(bone_name.to_string())?)),
            Self::Skeleton(_) => Err("on: cannot attach a Skeleton to a bone".to_string()),
            Self::Collider(c) => Ok(Self::Collider(c.clone())),
        }
    }

    pub fn triangle_count(&self) -> usize {
        self.triangle_count_at(None)
    }

    pub fn triangle_count_at(&self, detail: Option<DetailLevel>) -> usize {
        match self {
            Self::Part(p) => p.triangle_count_at(detail),
            Self::Group(g) => g.children.iter().map(|c| c.triangle_count_at(detail)).sum(),
            Self::Socket(_) | Self::Skeleton(_) | Self::Collider(_) => 0,
        }
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.apply_rigid(mat, pivot, translate)),
            Self::Group(g) => Self::Group(g.apply_rigid(mat, pivot, translate)),
            Self::Socket(s) => Self::Socket(s.apply_rigid(mat, pivot, translate)),
            Self::Skeleton(sk) => Self::Skeleton(crate::part_scale::map_skeleton(sk, |p| {
                mat.mul_vec(p.sub(pivot)).add(pivot).add(translate)
            })),
            Self::Collider(c) => Self::Collider(c.apply_rigid(mat, pivot, translate)),
        }
    }

    pub fn apply_smooth(&self, crease: f64) -> Result<Self, String> {
        match self {
            Self::Part(p) => Ok(Self::Part(p.smooth(crease)?)),
            Self::Group(g) => Ok(Self::Group(g.smooth(crease)?)),
            Self::Socket(s) => Ok(Self::Socket(s.clone())),
            Self::Skeleton(sk) => Ok(Self::Skeleton(sk.clone())),
            Self::Collider(c) => Ok(Self::Collider(c.clone())),
        }
    }

    pub fn apply_detail_tag(&self, tag: DetailTag) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.with_detail_tag(tag)),
            Self::Group(g) => Self::Group(g.with_detail_tag(tag)),
            Self::Socket(s) => Self::Socket(s.clone()),
            Self::Skeleton(sk) => Self::Skeleton(sk.clone()),
            Self::Collider(c) => Self::Collider(c.clone()),
        }
    }

    pub fn apply_outline(&self, outline: OutlineOverride) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.with_outline(outline)),
            Self::Group(g) => Self::Group(g.with_outline(outline)),
            Self::Socket(s) => Self::Socket(s.clone()),
            Self::Skeleton(sk) => Self::Skeleton(sk.clone()),
            Self::Collider(c) => Self::Collider(c.clone()),
        }
    }

    pub fn apply_glow(&self, glow: &GlowSpec) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.with_glow(glow.clone())),
            Self::Group(g) => Self::Group(g.with_glow(glow.clone())),
            Self::Socket(s) => Self::Socket(s.clone()),
            Self::Skeleton(sk) => Self::Skeleton(sk.clone()),
            Self::Collider(c) => Self::Collider(c.clone()),
        }
    }

    pub fn apply_collide(&self, kind: PartCollisionKind) -> Self {
        match self {
            Self::Part(p) => Self::Part(p.collide(kind)),
            Self::Group(g) => Self::Group(g.collide(kind)),
            Self::Socket(s) => Self::Socket(s.clone()),
            Self::Skeleton(sk) => Self::Skeleton(sk.clone()),
            Self::Collider(c) => Self::Collider(c.clone()),
        }
    }

    pub fn apply_library_tag(&self, base_tag: u64, counter: &mut u64) -> Self {
        match self {
            Self::Part(p) => {
                let idx = *counter;
                *counter += 1;
                let tag = base_tag.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(idx + 1);
                Self::Part(p.with_library_tag(tag))
            }
            Self::Group(g) => Self::Group(Group {
                name: g.name.clone(),
                children: g
                    .children
                    .iter()
                    .map(|c| c.apply_library_tag(base_tag, counter))
                    .collect(),
                joint: g.joint.clone(),
                ridge_line: g.ridge_line,
            }),
            Self::Socket(s) => Self::Socket(s.clone()),
            Self::Skeleton(sk) => Self::Skeleton(sk.clone()),
            Self::Collider(c) => Self::Collider(c.clone()),
        }
    }

    pub(crate) fn push_bend_with_bounds(
        &self,
        degrees: f64,
        u_w: Vec3,
        v_w: Vec3,
        at_coord: Option<f64>,
        world_bounds: Aabb,
    ) -> Result<Self, String> {
        match self {
            Self::Part(p) => Ok(Self::Part(p.push_bend_with_bounds(
                degrees,
                u_w,
                v_w,
                at_coord,
                world_bounds,
            )?)),
            Self::Group(g) => Ok(Self::Group(g.push_bend_with_bounds(
                degrees,
                u_w,
                v_w,
                at_coord,
                world_bounds,
            )?)),
            Self::Socket(s) => Ok(Self::Socket(s.clone())),
            Self::Skeleton(sk) => Ok(Self::Skeleton(sk.clone())),
            Self::Collider(c) => Ok(Self::Collider(c.clone())),
        }
    }

    pub(crate) fn push_twist_with_bounds(
        &self,
        degrees: f64,
        u_w: Vec3,
        world_bounds: Aabb,
    ) -> Result<Self, String> {
        match self {
            Self::Part(p) => Ok(Self::Part(p.push_twist_with_bounds(
                degrees,
                u_w,
                world_bounds,
            )?)),
            Self::Group(g) => Ok(Self::Group(g.push_twist_with_bounds(
                degrees,
                u_w,
                world_bounds,
            )?)),
            Self::Socket(s) => Ok(Self::Socket(s.clone())),
            Self::Skeleton(sk) => Ok(Self::Skeleton(sk.clone())),
            Self::Collider(c) => Ok(Self::Collider(c.clone())),
        }
    }
}

/// An immutable named group of Parts, Groups, and/or Sockets.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub children: Vec<SceneNode>,
    pub joint: Option<Joint>,
    /// Optional top ridge line endpoints `(p0, p1)` for Groups created by `mw.roof()`.
    pub ridge_line: Option<(Vec3, Vec3)>,
}

impl Group {
    pub fn new(name: String, children: Vec<SceneNode>) -> Result<Self, String> {
        validate_name("name", &name)?;
        if children.is_empty() {
            return Err(format!(
                "parts: group {name:?} must contain at least one Part, Group, or Socket"
            ));
        }
        Ok(Self {
            name,
            children,
            joint: None,
            ridge_line: None,
        })
    }

    pub fn is_roof(&self) -> bool {
        self.ridge_line.is_some()
    }

    /// Extract world-space collider triangles from every Part inside this Group.
    pub fn extract_collider_tris(&self) -> Vec<ColliderTri> {
        let mut out = Vec::new();
        fn collect(node: &SceneNode, fallback: &str, out: &mut Vec<ColliderTri>) {
            match node {
                SceneNode::Part(p) => out.extend(p.extract_collider_tris(fallback)),
                SceneNode::Group(g) => {
                    for c in &g.children {
                        collect(c, &g.name, out);
                    }
                }
                SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
            }
        }
        for c in &self.children {
            collect(c, &self.name, &mut out);
        }
        out
    }

    /// Return a Point on the top ridge line of a roof Group (`center`, `left`, `right`, `front`, `back`).
    pub fn ridge_point(&self, where_str: &str) -> Result<Vec3, String> {
        let Some((p0, p1)) = self.ridge_line else {
            return Err("ridge_point: only valid on Groups created by roof()".to_string());
        };
        let norm = where_str.trim().to_ascii_lowercase();
        if norm == "center" || norm == "centre" {
            return Ok(p0.add(p1).scale(0.5));
        }
        let dir = match norm.as_str() {
            "left" => Direction::Left,
            "right" => Direction::Right,
            "front" => Direction::Front,
            "back" => Direction::Back,
            _ => {
                return Err(format!(
                    "where: invalid ridge point {where_str:?}; expected 'center', 'left', 'right', 'front', or 'back'"
                ));
            }
        };
        let axis = p1.sub(p0).normalize();
        let dvec = dir.unit_vec();
        if axis.dot(dvec).abs() < 0.5 {
            let valid = if axis.x.abs() >= axis.z.abs() {
                "'center', 'left', 'right'"
            } else {
                "'center', 'front', 'back'"
            };
            return Err(format!(
                "where: ridge does not run toward {where_str:?}; valid values for this roof are {valid}"
            ));
        }
        if p1.dot(dvec) >= p0.dot(dvec) {
            Ok(p1)
        } else {
            Ok(p0)
        }
    }

    pub fn geometry_bounds(&self) -> Option<Aabb> {
        let mut acc: Option<Aabb> = None;
        for c in &self.children {
            if let Some(b) = c.geometry_bounds() {
                acc = Some(match acc {
                    Some(prev) => prev.union(b),
                    None => b,
                });
            }
        }
        acc
    }

    pub fn bounds(&self) -> Aabb {
        if let Some(gb) = self.geometry_bounds() {
            return gb;
        }
        let mut iter = self.children.iter().map(SceneNode::bounds);
        // Slice 23: a scatter that placed nothing is an empty group; it has no extent.
        let Some(first) = iter.next() else {
            return Aabb { min: Vec3::ZERO, max: Vec3::ZERO };
        };
        iter.fold(first, Aabb::union)
    }

    pub fn size(&self) -> (f64, f64, f64) {
        self.bounds().size()
    }

    pub fn at(&self, anchor: Anchor) -> Vec3 {
        self.bounds().at(anchor)
    }

    pub(crate) fn translate(&self, delta: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            children: self.children.iter().map(|c| c.translate(delta)).collect(),
            joint: self.joint.as_ref().map(|j| j.translate(delta)),
            ridge_line: self
                .ridge_line
                .map(|(p0, p1)| (p0.add(delta), p1.add(delta))),
        }
    }

    fn rotate_around(&self, axis: Vec3, degrees: f64, pivot: Vec3) -> Self {
        let r = Mat3::from_axis_angle_deg(axis, degrees);
        Self {
            name: self.name.clone(),
            children: self
                .children
                .iter()
                .map(|c| c.rotate_around(axis, degrees, pivot))
                .collect(),
            joint: self
                .joint
                .as_ref()
                .map(|j| j.rotate_around(axis, degrees, pivot)),
            ridge_line: self.ridge_line.map(|(p0, p1)| {
                (
                    r.mul_vec(p0.sub(pivot)).add(pivot),
                    r.mul_vec(p1.sub(pivot)).add(pivot),
                )
            }),
        }
    }

    pub fn reflect(&self, across: Direction, at: Vec3, override_name: Option<String>) -> Self {
        let normal = across.unit_vec();
        let r = Mat3::reflection(normal);
        let new_name = match override_name {
            Some(n) => n,
            None => swap_mirror_name(&self.name, across),
        };
        Self {
            name: new_name,
            children: self.children.iter().map(|c| c.reflect(across, at)).collect(),
            joint: self.joint.as_ref().map(|j| j.reflect(normal, at)),
            ridge_line: self.ridge_line.map(|(p0, p1)| {
                (
                    r.mul_vec(p0.sub(at)).add(at),
                    r.mul_vec(p1.sub(at)).add(at),
                )
            }),
        }
    }

    pub fn mirrored(
        &self,
        across: Direction,
        at: Vec3,
        name: Option<String>,
    ) -> Result<Self, String> {
        if let Some(ref n) = name {
            validate_name("name", n)?;
        }
        Ok(self.reflect(across, at, name))
    }

    pub fn with_suffix(&self, idx: usize) -> Self {
        Self {
            name: format!("{}_{idx}", self.name),
            children: self.children.iter().map(|c| c.with_suffix(idx)).collect(),
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn repeat(
        &self,
        count: usize,
        toward: Direction,
        spacing: f64,
        name: Option<String>,
    ) -> Result<Group, String> {
        if count == 0 {
            return Err("count: invalid value 0; must be an integer >= 1".to_string());
        }
        validate_finite("spacing", spacing)?;
        let group_name = match name {
            Some(n) => {
                validate_name("name", &n)?;
                n
            }
            None => format!("{}_row", self.name),
        };
        let step = toward.unit_vec().scale(spacing);
        let mut children = Vec::with_capacity(count);
        for i in 0..count {
            let copy = self.translate(step.scale(i as f64)).with_suffix(i + 1);
            children.push(SceneNode::Group(copy));
        }
        Group::new(group_name, children)
    }

    pub fn around(
        &self,
        count: usize,
        about: Direction,
        at: Vec3,
        start: f64,
        name: Option<String>,
    ) -> Result<Group, String> {
        if count == 0 {
            return Err("count: invalid value 0; must be an integer >= 1".to_string());
        }
        validate_finite("start", start)?;
        let group_name = match name {
            Some(n) => {
                validate_name("name", &n)?;
                n
            }
            None => format!("{}_ring", self.name),
        };
        let axis = about.unit_vec();
        let step_deg = 360.0 / (count as f64);
        let mut children = Vec::with_capacity(count);
        for i in 0..count {
            let angle = start + (i as f64) * step_deg;
            let copy = self.rotate_around(axis, angle, at).with_suffix(i + 1);
            children.push(SceneNode::Group(copy));
        }
        Group::new(group_name, children)
    }

    pub fn displace(
        &self,
        amount: f64,
        scale: f64,
        seed: Option<i64>,
        build_seed: i64,
        along: Option<Direction>,
    ) -> Result<Self, String> {
        validate_non_negative_finite("amount", amount)?;
        validate_positive_finite("scale", scale)?;
        if amount == 0.0 {
            return Ok(self.clone());
        }
        let eff_seed = seed.unwrap_or_else(|| derive_seed(build_seed, &self.name, 0xD15A_1ACE_u64));
        let mut weld_normals: HashMap<(i64, i64, i64), Vec3> = HashMap::new();
        if along.is_none() {
            collect_group_weld_normals(&self.children, &mut weld_normals);
        }
        Ok(self.apply_displace_with_map(amount, scale, eff_seed, along, &weld_normals))
    }

    fn apply_displace_with_map(
        &self,
        amount: f64,
        scale: f64,
        eff_seed: i64,
        along: Option<Direction>,
        weld_normals: &HashMap<(i64, i64, i64), Vec3>,
    ) -> Self {
        let children = self
            .children
            .iter()
            .map(|c| match c {
                SceneNode::Part(p) => {
                    let label = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                    let pm = p.build_mesh(label.to_string(), String::new());
                    SceneNode::Part(
                        p.apply_displace_with_map(pm, amount, scale, eff_seed, along, weld_normals),
                    )
                }
                SceneNode::Group(g) => SceneNode::Group(
                    g.apply_displace_with_map(amount, scale, eff_seed, along, weld_normals),
                ),
                SceneNode::Socket(s) => SceneNode::Socket(s.clone()),
                SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
                SceneNode::Collider(c) => SceneNode::Collider(c.clone()),
            })
            .collect();
        Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn gradient(
        &self,
        start_color: Color,
        end_color: Color,
        along: Direction,
        start: f64,
        end: f64,
    ) -> Result<Self, String> {
        validate_finite("start", start)?;
        validate_finite("end", end)?;
        if end <= start {
            return Err(format!(
                "end: invalid gradient range [start={start}, end={end}]; end must be greater than start"
            ));
        }
        let bounds = self.bounds();
        Ok(self.apply_gradient_in_bounds(&start_color, &end_color, along, start, end, bounds))
    }

    fn apply_gradient_in_bounds(
        &self,
        start_color: &Color,
        end_color: &Color,
        along: Direction,
        start: f64,
        end: f64,
        bounds: Aabb,
    ) -> Self {
        let children = self
            .children
            .iter()
            .map(|c| match c {
                SceneNode::Part(p) => SceneNode::Part(
                    p.apply_gradient_in_bounds(start_color, end_color, along, start, end, bounds),
                ),
                SceneNode::Group(g) => SceneNode::Group(
                    g.apply_gradient_in_bounds(start_color, end_color, along, start, end, bounds),
                ),
                SceneNode::Socket(s) => SceneNode::Socket(s.clone()),
                SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
                SceneNode::Collider(c) => SceneNode::Collider(c.clone()),
            })
            .collect();
        Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn cover(
        &self,
        color: Color,
        facing: Direction,
        within_deg: f64,
        amount: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        validate_finite("within", within_deg)?;
        if !(0.0..=180.0).contains(&within_deg) {
            return Err(format!(
                "within: invalid value {within_deg}; must be between 0 and 180 degrees"
            ));
        }
        validate_finite("amount", amount)?;
        if !(0.0..=1.0).contains(&amount) {
            return Err(format!(
                "amount: invalid value {amount}; must be between 0.0 and 1.0"
            ));
        }
        let eff_seed = seed.unwrap_or_else(|| derive_seed(build_seed, &self.name, 0xC0AE_4ED1_u64));
        let bounds = self.bounds();
        Ok(self.apply_cover_with_seed(&color, facing, within_deg, amount, eff_seed, bounds))
    }

    fn apply_cover_with_seed(
        &self,
        color: &Color,
        facing: Direction,
        within_deg: f64,
        amount: f64,
        eff_seed: i64,
        bounds: Aabb,
    ) -> Self {
        let children = self
            .children
            .iter()
            .map(|c| match c {
                SceneNode::Part(p) => SceneNode::Part(
                    p.apply_cover_with_seed(color, facing, within_deg, amount, eff_seed, bounds),
                ),
                SceneNode::Group(g) => SceneNode::Group(
                    g.apply_cover_with_seed(color, facing, within_deg, amount, eff_seed, bounds),
                ),
                SceneNode::Socket(s) => SceneNode::Socket(s.clone()),
                SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
                SceneNode::Collider(c) => SceneNode::Collider(c.clone()),
            })
            .collect();
        Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn texture(
        &self,
        kind: TextureKind,
        scale: f64,
        strength: f64,
        accent: Option<Color>,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        self.texture_with_scale_mode(kind, scale, true, strength, accent, seed, build_seed)
    }

    pub fn texture_with_scale_mode(
        &self,
        kind: TextureKind,
        scale: f64,
        scale_explicit: bool,
        strength: f64,
        accent: Option<Color>,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        validate_positive_finite("scale", scale)?;
        validate_non_negative_finite("strength", strength)?;
        let eff_seed = seed.unwrap_or(build_seed);
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            match c {
                SceneNode::Part(p) => {
                    children.push(SceneNode::Part(p.texture_with_scale_mode(
                        kind,
                        scale,
                        scale_explicit,
                        strength,
                        accent.clone(),
                        Some(eff_seed),
                        build_seed,
                    )?));
                }
                SceneNode::Group(g) => {
                    children.push(SceneNode::Group(g.texture_with_scale_mode(
                        kind,
                        scale,
                        scale_explicit,
                        strength,
                        accent.clone(),
                        Some(eff_seed),
                        build_seed,
                    )?));
                }
                SceneNode::Socket(s) => children.push(SceneNode::Socket(s.clone())),
                SceneNode::Skeleton(sk) => children.push(SceneNode::Skeleton(sk.clone())),
                SceneNode::Collider(c) => children.push(SceneNode::Collider(c.clone())),
            }
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }

    pub fn grime(
        &self,
        color: Color,
        below: f64,
        fade: f64,
        amount: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        validate_non_negative_finite("below", below)?;
        validate_positive_finite("fade", fade)?;
        validate_finite("amount", amount)?;
        if !(0.0..=1.0).contains(&amount) {
            return Err(format!(
                "amount: invalid value {amount}; must be between 0.0 and 1.0"
            ));
        }
        let eff_seed = seed.unwrap_or(build_seed);
        let max_y = self.bounds().max.y;
        let has_any_textured = self.has_any_textured_part();
        if !has_any_textured {
            return Err(format!(
                "grime: group {:?} has no textured shapes; call .texture(...) before .grime(...)",
                self.name
            ));
        }
        self.apply_grime_with_max_y(color, below, fade, amount, eff_seed, max_y)
    }

    fn has_any_textured_part(&self) -> bool {
        self.children.iter().any(|c| match c {
            SceneNode::Part(p) => p.has_texture(),
            SceneNode::Group(g) => g.has_any_textured_part(),
            SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => false,
        })
    }

    fn apply_grime_with_max_y(
        &self,
        color: Color,
        below: f64,
        fade: f64,
        amount: f64,
        eff_seed: i64,
        max_y: f64,
    ) -> Result<Self, String> {
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            match c {
                SceneNode::Part(p) => {
                    let is_blocks_core = !p.has_texture()
                        && p.name.as_deref().is_some_and(|n| n.ends_with("_core"));
                    if is_blocks_core {
                        children.push(SceneNode::Part(p.clone()));
                    } else {
                        children.push(SceneNode::Part(p.apply_grime_with_max_y(
                            color.clone(),
                            below,
                            fade,
                            amount,
                            eff_seed,
                            max_y,
                        )?));
                    }
                }
                SceneNode::Group(g) => {
                    children.push(SceneNode::Group(g.apply_grime_with_max_y(
                        color.clone(),
                        below,
                        fade,
                        amount,
                        eff_seed,
                        max_y,
                    )?));
                }
                SceneNode::Socket(s) => children.push(SceneNode::Socket(s.clone())),
                SceneNode::Skeleton(sk) => children.push(SceneNode::Skeleton(sk.clone())),
                SceneNode::Collider(c) => children.push(SceneNode::Collider(c.clone())),
            }
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }

    pub fn streaks(
        &self,
        color: Color,
        amount: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        validate_finite("amount", amount)?;
        if !(0.0..=1.0).contains(&amount) {
            return Err(format!(
                "amount: invalid value {amount}; must be between 0.0 and 1.0"
            ));
        }
        if !self.has_any_textured_part() {
            return Err(format!(
                "streaks: group {:?} has no textured shapes; call .texture(...) before .streaks(...)",
                self.name
            ));
        }
        let eff_seed = seed.unwrap_or(build_seed);
        let max_y = self.bounds().max.y;
        let mut ledges = Vec::new();
        self.collect_horizontal_ledge_ys(&mut ledges);
        dedup_sorted_ys(&mut ledges);
        self.apply_streaks_with_ledges(color, amount, eff_seed, max_y, &ledges)
    }

    fn collect_horizontal_ledge_ys(&self, out: &mut Vec<f64>) {
        for c in &self.children {
            match c {
                SceneNode::Part(p) => p.collect_horizontal_ledge_ys(out),
                SceneNode::Group(g) => g.collect_horizontal_ledge_ys(out),
                SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
            }
        }
    }

    fn apply_streaks_with_ledges(
        &self,
        color: Color,
        amount: f64,
        eff_seed: i64,
        max_y: f64,
        ledges: &[f64],
    ) -> Result<Self, String> {
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            match c {
                SceneNode::Part(p) => {
                    let is_blocks_core = !p.has_texture()
                        && p.name.as_deref().is_some_and(|n| n.ends_with("_core"));
                    if is_blocks_core {
                        children.push(SceneNode::Part(p.clone()));
                    } else {
                        children.push(SceneNode::Part(p.apply_streaks_with_ledges(
                            color.clone(),
                            amount,
                            eff_seed,
                            max_y,
                            ledges,
                        )?));
                    }
                }
                SceneNode::Group(g) => {
                    children.push(SceneNode::Group(g.apply_streaks_with_ledges(
                        color.clone(),
                        amount,
                        eff_seed,
                        max_y,
                        ledges,
                    )?));
                }
                SceneNode::Socket(s) => children.push(SceneNode::Socket(s.clone())),
                SceneNode::Skeleton(sk) => children.push(SceneNode::Skeleton(sk.clone())),
                SceneNode::Collider(c) => children.push(SceneNode::Collider(c.clone())),
            }
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }

    pub fn chip(
        &self,
        amount: f64,
        corners: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        chip_group(self, amount, corners, seed, build_seed)
    }

    pub fn move_by(
        &self,
        up: f64,
        down: f64,
        left: f64,
        right: f64,
        front: f64,
        back: f64,
    ) -> Self {
        self.translate(Vec3::new(left - right, up - down, front - back))
    }

    pub fn place(&self, anchor: Anchor, at: Vec3) -> Self {
        let current = self.at(anchor);
        self.translate(at.sub(current))
    }

    pub fn turn(&self, degrees: f64, about: Direction, around: Option<Vec3>) -> Self {
        let pivot = around.unwrap_or_else(|| self.bounds().center());
        self.rotate_around(about.unit_vec(), degrees, pivot)
    }

    pub fn named(&self, name: String) -> Result<Self, String> {
        validate_name("name", &name)?;
        Ok(Self {
            name,
            children: self.children.clone(),
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }

    pub fn hinge(
        &self,
        at: Vec3,
        about: Direction,
        min: f64,
        max: f64,
    ) -> Result<Self, String> {
        if self.joint.is_some() {
            return Err(
                "hinge: group already has a joint; a Part or Group can have at most one joint"
                    .to_string(),
            );
        }
        let joint = Joint::new_hinge(at, about, min, max)?;
        let mut next = self.clone();
        next.joint = Some(joint);
        Ok(next)
    }

    pub fn slider(&self, toward: Direction, min: f64, max: f64) -> Result<Self, String> {
        if self.joint.is_some() {
            return Err(
                "slider: group already has a joint; a Part or Group can have at most one joint"
                    .to_string(),
            );
        }
        let pivot = self.bounds().center();
        let joint = Joint::new_slider(pivot, toward, min, max)?;
        let mut next = self.clone();
        next.joint = Some(joint);
        Ok(next)
    }

    pub fn spin(&self, at: Vec3, about: Direction) -> Result<Self, String> {
        if self.joint.is_some() {
            return Err(
                "spin: group already has a joint; a Part or Group can have at most one joint"
                    .to_string(),
            );
        }
        let joint = Joint::new_spin(at, about)?;
        let mut next = self.clone();
        next.joint = Some(joint);
        Ok(next)
    }

    pub fn smooth(&self, crease: f64) -> Result<Self, String> {
        validate_finite("crease", crease)?;
        if !(0.0..=180.0).contains(&crease) {
            return Err(format!(
                "crease: invalid value {crease}; must be between 0 and 180 degrees"
            ));
        }
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            children.push(c.apply_smooth(crease)?);
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }

    pub fn with_detail_tag(&self, tag: DetailTag) -> Self {
        Self {
            name: self.name.clone(),
            children: self.children.iter().map(|c| c.apply_detail_tag(tag)).collect(),
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn with_outline(&self, outline: OutlineOverride) -> Self {
        Self {
            name: self.name.clone(),
            children: self.children.iter().map(|c| c.apply_outline(outline)).collect(),
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn with_glow(&self, glow: GlowSpec) -> Self {
        Self {
            name: self.name.clone(),
            children: self.children.iter().map(|c| c.apply_glow(&glow)).collect(),
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn collide(&self, kind: PartCollisionKind) -> Self {
        Self {
            name: self.name.clone(),
            children: self.children.iter().map(|c| c.apply_collide(kind)).collect(),
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn with_library_tag(&self, base_tag: u64) -> Self {
        let mut counter = 0_u64;
        Self {
            name: self.name.clone(),
            children: self
                .children
                .iter()
                .map(|c| c.apply_library_tag(base_tag, &mut counter))
                .collect(),
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    pub fn bend(
        &self,
        degrees: f64,
        along: Direction,
        toward: Direction,
        at_coord: Option<f64>,
    ) -> Result<Self, String> {
        validate_finite("degrees", degrees)?;
        let u_w = along.unit_vec();
        let v_w = toward.unit_vec();
        if u_w.dot(v_w).abs() > 1e-6 {
            return Err(format!(
                "bend: 'along' ({along:?}) and 'toward' ({toward:?}) must be perpendicular directions"
            ));
        }
        let world_bounds = self.bounds();
        self.push_bend_with_bounds(degrees, u_w, v_w, at_coord, world_bounds)
    }

    pub(crate) fn push_bend_with_bounds(
        &self,
        degrees: f64,
        u_w: Vec3,
        v_w: Vec3,
        at_coord: Option<f64>,
        world_bounds: Aabb,
    ) -> Result<Self, String> {
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            children.push(c.push_bend_with_bounds(degrees, u_w, v_w, at_coord, world_bounds)?);
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }

    pub fn twist(&self, degrees: f64, along: Direction) -> Result<Self, String> {
        validate_finite("degrees", degrees)?;
        let u_w = along.unit_vec();
        let world_bounds = self.bounds();
        self.push_twist_with_bounds(degrees, u_w, world_bounds)
    }

    pub(crate) fn push_twist_with_bounds(
        &self,
        degrees: f64,
        u_w: Vec3,
        world_bounds: Aabb,
    ) -> Result<Self, String> {
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            children.push(c.push_twist_with_bounds(degrees, u_w, world_bounds)?);
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }

    pub fn apply_rigid(&self, mat: Mat3, pivot: Vec3, translate: Vec3) -> Self {
        Self {
            name: self.name.clone(),
            children: self
                .children
                .iter()
                .map(|c| c.apply_rigid(mat, pivot, translate))
                .collect(),
            joint: self.joint.as_ref().map(|j| Joint {
                kind: j.kind,
                pivot: mat
                    .mul_vec(j.pivot.sub(pivot))
                    .add(pivot)
                    .add(translate),
                axis: mat.mul_vec(j.axis).normalize(),
                min: j.min,
                max: j.max,
            }),
            ridge_line: self.ridge_line.map(|(p0, p1)| {
                (
                    mat.mul_vec(p0.sub(pivot)).add(pivot).add(translate),
                    mat.mul_vec(p1.sub(pivot)).add(pivot).add(translate),
                )
            }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn along(
        &self,
        path: &CurvePath,
        count: Option<usize>,
        spacing: Option<f64>,
        align: bool,
        start: f64,
        end: f64,
        name: Option<String>,
    ) -> Result<Group, String> {
        let fracs = compute_along_fractions(path, count, spacing, start, end)?;
        let group_name = match name {
            Some(n) => {
                validate_name("name", &n)?;
                n
            }
            None => format!("{}_along", self.name),
        };
        let center = self.bounds().center();
        let mut children = Vec::with_capacity(fracs.len());
        for (i, f) in fracs.into_iter().enumerate() {
            let pos = path.at(f)?;
            let delta = pos.sub(center);
            let placed = if align {
                let (u, v, t) = path.frame_at(f, DetailLevel::Medium)?;
                let rot = Mat3::from_columns(u, v, t);
                self.apply_rigid(rot, center, delta)
            } else {
                self.translate(delta)
            };
            children.push(SceneNode::Group(placed.with_suffix(i + 1)));
        }
        Group::new(group_name, children)
    }

    pub fn on_bone(&self, bone_name: String) -> Result<Self, String> {
        validate_name("bone", &bone_name)?;
        if self.joint.is_some() {
            return Err(
                "on: cannot attach a jointed group to a bone".to_string(),
            );
        }
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            children.push(c.on_bone(&bone_name)?);
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: None,
            ridge_line: self.ridge_line,
        })
    }
    pub fn apply_material(&self, mat: MaterialSpec) -> Self {
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            children.push(match c {
                SceneNode::Part(p) => SceneNode::Part(p.apply_material(mat.clone())),
                SceneNode::Group(g) => SceneNode::Group(g.apply_material(mat.clone())),
                SceneNode::Socket(s) => SceneNode::Socket(s.clone()),
                SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
                SceneNode::Collider(c) => SceneNode::Collider(c.clone()),
            });
        }
        Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply_decal(
        &self,
        image: ImageSpec,
        placement: DecalPlacement,
        at: [f64; 2],
        size: [f64; 2],
        rotate_deg: f64,
        layer: DecalLayer,
        key: Option<Color>,
    ) -> Result<Self, String> {
        let bounds = self.bounds();
        let spec = DecalSpec::new(
            image,
            placement,
            at,
            size,
            rotate_deg,
            layer,
            key,
            bounds,
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
        )?;
        Ok(self.attach_decal_spec(&spec))
    }

    fn attach_decal_spec(&self, spec: &DecalSpec) -> Self {
        let mut children = Vec::with_capacity(self.children.len());
        for c in &self.children {
            children.push(match c {
                SceneNode::Part(p) => {
                    let mut next = p.clone();
                    next.decals.push(spec.clone());
                    SceneNode::Part(next)
                }
                SceneNode::Group(g) => SceneNode::Group(g.attach_decal_spec(spec)),
                SceneNode::Socket(s) => SceneNode::Socket(s.clone()),
                SceneNode::Skeleton(sk) => SceneNode::Skeleton(sk.clone()),
                SceneNode::Collider(c) => SceneNode::Collider(c.clone()),
            });
        }
        Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn displace_with_kind(
        &self,
        amount: f64,
        scale: f64,
        seed: Option<i64>,
        build_seed: i64,
        along: Option<Direction>,
        kind: DisplaceKind,
        detail: Option<f64>,
    ) -> Result<Self, String> {
        displace_group_with_kind(self, amount, scale, seed, build_seed, along, kind, detail)
    }

    pub fn subdivide(&self, edge: f64) -> Result<Self, String> {
        subdivide_group(self, edge)
    }

    pub fn facet(
        &self,
        count: usize,
        depth: f64,
        seed: Option<i64>,
        build_seed: i64,
    ) -> Result<Self, String> {
        facet_group(self, count, depth, seed, build_seed)
    }

    pub fn split(
        &self,
        pieces: usize,
        seed: Option<i64>,
        gap: f64,
        name: Option<String>,
        build_seed: i64,
    ) -> Result<Self, String> {
        split_group(self, pieces, seed, gap, name, build_seed)
    }

    pub fn reduce(&self, target_triangles: usize) -> Result<Self, String> {
        reduce_group(self, target_triangles)
    }

    /// Return all leaf `Part`s inside this group in declaration order.
    pub fn parts(&self) -> Vec<Part> {
        let mut out = Vec::new();
        fn collect(nodes: &[SceneNode], out: &mut Vec<Part>) {
            for n in nodes {
                match n {
                    SceneNode::Part(p) => out.push(p.clone()),
                    SceneNode::Group(g) => collect(&g.children, out),
                    SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
                }
            }
        }
        collect(&self.children, &mut out);
        out
    }

    /// Look up a direct or nested named `Part` inside this group.
    pub fn part(&self, target_name: &str) -> Result<Part, String> {
        for p in self.parts() {
            if p.name.as_deref() == Some(target_name) {
                return Ok(p);
            }
        }
        let avail: Vec<String> = self
            .parts()
            .into_iter()
            .filter_map(|p| p.name)
            .collect();
        Err(format!(
            "part: group {:?} has no part named {target_name:?} (available: [{}])",
            self.name,
            avail.join(", ")
        ))
    }

    /// Return a new `Group` with the named child `Part`/`Group` replaced by `replacement`.
    pub fn replace(&self, target_name: &str, replacement: SceneNode) -> Result<Self, String> {
        let mut found = false;
        fn walk(
            nodes: &[SceneNode],
            target: &str,
            repl: &SceneNode,
            found: &mut bool,
        ) -> Vec<SceneNode> {
            let mut out = Vec::with_capacity(nodes.len());
            for n in nodes {
                match n {
                    SceneNode::Part(p) if !*found && p.name.as_deref() == Some(target) => {
                        *found = true;
                        out.push(repl.clone());
                    }
                    SceneNode::Group(g) if !*found && g.name == target => {
                        *found = true;
                        out.push(repl.clone());
                    }
                    SceneNode::Group(g) => {
                        out.push(SceneNode::Group(Group {
                            name: g.name.clone(),
                            children: walk(&g.children, target, repl, found),
                            joint: g.joint.clone(),
                            ridge_line: g.ridge_line,
                        }));
                    }
                    other => out.push(other.clone()),
                }
            }
            out
        }
        let children = walk(&self.children, target_name, &replacement, &mut found);
        if !found {
            return Err(format!(
                "replace: group {:?} has no child named {target_name:?}",
                self.name
            ));
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }

    /// Return a new `Group` omitting any direct/nested children whose names appear in `drop_names`.
    pub fn without(&self, drop_names: &[String]) -> Result<Self, String> {
        let drop_set: HashSet<&str> = drop_names.iter().map(String::as_str).collect();
        fn filter_nodes(nodes: &[SceneNode], drop: &HashSet<&str>) -> Vec<SceneNode> {
            let mut out = Vec::new();
            for n in nodes {
                match n {
                    SceneNode::Part(p) => {
                        if p.name.as_deref().is_some_and(|nm| drop.contains(nm)) {
                            continue;
                        }
                        out.push(SceneNode::Part(p.clone()));
                    }
                    SceneNode::Group(g) => {
                        if drop.contains(g.name.as_str()) {
                            continue;
                        }
                        let sub = filter_nodes(&g.children, drop);
                        if !sub.is_empty() {
                            out.push(SceneNode::Group(Group {
                                name: g.name.clone(),
                                children: sub,
                                joint: g.joint.clone(),
                                ridge_line: g.ridge_line,
                            }));
                        }
                    }
                    SceneNode::Socket(s) => {
                        if drop.contains(s.name.as_str()) {
                            continue;
                        }
                        out.push(SceneNode::Socket(s.clone()));
                    }
                    SceneNode::Skeleton(sk) => out.push(SceneNode::Skeleton(sk.clone())),
                    SceneNode::Collider(c) => out.push(SceneNode::Collider(c.clone())),
                }
            }
            out
        }
        let children = filter_nodes(&self.children, &drop_set);
        if children.is_empty() {
            return Err(format!(
                "without: removing {:?} leaves group {:?} empty",
                drop_names, self.name
            ));
        }
        Ok(Self {
            name: self.name.clone(),
            children,
            joint: self.joint.clone(),
            ridge_line: self.ridge_line,
        })
    }
}

/// A validated, resolved asset ready for checks, rendering, and glTF export.
#[derive(Debug, Clone)]
pub struct Asset {
    pub name: String,
    pub budget: Option<usize>,
    pub outline_budget: Option<usize>,
    pub palette: Option<Palette>,
    pub cutaway: Option<f64>,
    pub tile: Option<f64>,
    pub overhang: Vec<String>,
    pub detail: Option<DetailLevel>,
    pub shading: ShadingMode,
    pub style: StyleKind,
    pub painted: PaintedConfig,
    pub toon: Option<ToonConfig>,
    pub look: Option<LookConfig>,
    pub unique_uv: bool,
    pub texture_budget: Option<u32>,
    /// Slice 35: `mw.asset(texel_density=, texture_size=, interior=)`.
    pub large: crate::texels::LargeSet,
    /// Slice 73: `mw.asset(materials="atlas"|"tiled")`.
    pub materials: crate::tiled::MaterialMode,
    pub masks: Vec<MaskChannel>,
    pub far_auto: bool,
    pub far_budget: Option<usize>,
    pub collision_mode: CollisionMode,
    pub manual_colliders: Vec<ColliderSpec>,
    pub lod: Option<LodConfig>,
    pub lightmap_uv: bool,
    pub instancing: bool,
    /// Slice 68 item 3: write dense glTF morph targets instead of sparse accessors.
    pub dense_morphs: bool,
    pub expectations: Vec<crate::expect::ExpectationSpec>,
    pub allowances: Vec<crate::expect::AllowanceSpec>,
    pub children: Vec<SceneNode>,
    pub parts: Vec<Part>,
    pub skeletons: Vec<Skeleton>,
    pub clips: Vec<Clip>,
    pub triangles: usize,
    /// Slice 28: `mw.asset(..., bake_onto_static=True)` lets moving parts darken static ones.
    pub bake_onto_static: bool,
    /// Slice 32b: `mw.asset(..., apart=...)`: items that stand apart on the ground (apart.rs).
    pub apart: crate::apart::ApartSpec,
    /// Slice 29c: notes the script's cuts left (warnings, drilled holes), taken by `mw.asset(...)`.
    pub cut_notes: Vec<crate::cuts::CutNote>,
    /// Slice 63 round 3 (item 12): optional pre-computed apparel fit reports passed via `mw.asset(..., fit=...)`.
    pub cached_apparel_fits: Vec<crate::apparel_fit::GarmentFitReport>,
}

impl Asset {
    /// Slice 63 round 3 (item 12): attach pre-computed `p.fit(...)` reports so export can reuse
    /// unchanged parts and clips after verifying cheap fingerprints.
    pub fn with_cached_apparel_fits(
        mut self,
        fits: Vec<crate::apparel_fit::GarmentFitReport>,
    ) -> Self {
        self.cached_apparel_fits = fits;
        self
    }

    /// Slice 29c: the notes the script's cuts left (see cuts.rs).
    pub fn with_cut_notes(mut self, notes: Vec<crate::cuts::CutNote>) -> Self {
        self.cut_notes = notes;
        self
    }

    /// Slice 32b: which items stand apart on the ground (checked against the asset's groups).
    pub fn with_apart(mut self, apart: crate::apart::ApartSpec) -> Result<Self, String> {
        crate::apart::validate(&apart, &self.children)?;
        self.apart = apart;
        Ok(self)
    }

    /// Slice 28: whether skinned, on-bone or morphing parts bake occlusion onto static parts.
    pub fn with_bake_onto_static(mut self, on: bool) -> Self {
        self.bake_onto_static = on;
        self
    }

    pub fn new(
        name: String,
        children: Vec<SceneNode>,
        budget: Option<usize>,
        palette: Option<Palette>,
    ) -> Result<Self, String> {
        validate_asset_name("name", &name)?;
        if children.is_empty() {
            return Err(format!(
                "parts: asset {name:?} must contain at least one Part or Group"
            ));
        }
        if let Some(b) = budget {
            if b == 0 {
                return Err(
                    "budget: invalid budget 0; must be a positive integer (> 0) or None".to_string(),
                );
            }
        }

        let mut explicit_names = HashSet::new();
        collect_explicit_names(&children, &name, &mut explicit_names)?;

        let mut used_names = explicit_names;
        let mut kind_counters: HashMap<&'static str, usize> = HashMap::new();
        let mut resolved_parts = Vec::new();
        let mut skeletons = Vec::new();
        let mut manual_colliders = Vec::new();
        let resolved_children = resolve_nodes(
            &children,
            &mut used_names,
            &mut kind_counters,
            &mut resolved_parts,
            &mut skeletons,
            &mut manual_colliders,
        );

        if resolved_parts.is_empty() {
            return Err(format!(
                "parts: asset {name:?} must contain at least one geometry Part (not only sockets)"
            ));
        }

        // Validate every skin/on-bone binding references bones present in a single Skeleton.
        for p in &resolved_parts {
            if let Some(ref binding) = p.skin_binding {
                let pname = p.name.as_deref().unwrap_or("part");
                validate_skin_binding(pname, binding, &skeletons)?;
            }
        }
        validate_socket_bones(&resolved_children, &skeletons)?;

        let detail = None;
        let triangles = resolved_parts
            .iter()
            .map(|p| p.triangle_count_at(detail))
            .sum();

        // Slice 12c: rocks ask for a far form only when the asset is made of rocks (and their
        // cover shells); a rock inside a larger asset never adds one the script did not ask for.
        let all_rocks = resolved_parts
            .iter()
            .all(|p| p.auto_far_budget.is_some() || p.cover_shell.is_some());
        let auto_far_sum: usize = if all_rocks {
            resolved_parts.iter().filter_map(|p| p.auto_far_budget).sum()
        } else {
            0
        };
        let (default_far_auto, default_far_budget) = if auto_far_sum > 0 {
            let cap = budget.map(|b| (b / 2).max(64)).unwrap_or(300).min(300);
            (true, Some(auto_far_sum.clamp(64, cap)))
        } else {
            (false, None)
        };

        Ok(Self {
            name,
            budget,
            outline_budget: None,
            palette,
            cutaway: None,
            tile: None,
            overhang: Vec::new(),
            detail,
            shading: ShadingMode::Flat,
            style: StyleKind::Flat,
            painted: PaintedConfig::default(),
            toon: None,
            look: None,
            unique_uv: false,
            texture_budget: None,
            large: crate::texels::LargeSet::default(),
            materials: crate::tiled::MaterialMode::Atlas,
            masks: Vec::new(),
            far_auto: default_far_auto,
            far_budget: default_far_budget,
            collision_mode: CollisionMode::None,
            manual_colliders,
            lod: None,
            lightmap_uv: false,
            instancing: true,
            dense_morphs: false,
            expectations: Vec::new(),
            allowances: Vec::new(),
            children: resolved_children,
            parts: resolved_parts,
            skeletons,
            clips: Vec::new(),
            triangles,
            bake_onto_static: false,
            apart: Default::default(),
            cut_notes: Vec::new(),
            cached_apparel_fits: Vec::new(),
        })
    }

    pub fn with_cutaway(mut self, cutaway: Option<f64>) -> Result<Self, String> {
        if let Some(c) = cutaway {
            validate_finite("cutaway", c)?;
        }
        self.cutaway = cutaway;
        Ok(self)
    }

    pub fn with_expectations(mut self, expectations: Vec<crate::expect::ExpectationSpec>) -> Self {
        self.expectations = expectations;
        self
    }

    pub fn with_allowances(mut self, mut allowances: Vec<crate::expect::AllowanceSpec>) -> Self {
        // Slice 39c: a group named by its name (a string) stands for its parts, as a Group object
        // does (an alpha tester's `mw.allow("floating_parts", ["islet_1", ...])` stayed unused).
        fn group_parts<'a>(nodes: &'a [SceneNode], name: &str) -> Option<&'a Group> {
            for n in nodes {
                if let SceneNode::Group(g) = n {
                    if g.name == name {
                        return Some(g);
                    }
                    if let Some(found) = group_parts(&g.children, name) {
                        return Some(found);
                    }
                }
            }
            None
        }
        fn collect(g: &Group, out: &mut Vec<String>) {
            for ch in &g.children {
                match ch {
                    SceneNode::Part(p) => {
                        if let Some(ref n) = p.name {
                            out.push(n.clone());
                        }
                    }
                    SceneNode::Group(sg) => collect(sg, out),
                    _ => {}
                }
            }
        }
        for a in allowances.iter_mut() {
            let mut extra = Vec::new();
            for n in &a.parts {
                if let Some(g) = group_parts(&self.children, n) {
                    collect(g, &mut extra);
                }
            }
            for e in extra {
                if !a.parts.contains(&e) {
                    a.parts.push(e);
                }
            }
        }
        self.allowances = allowances;
        self
    }

    pub fn with_tile(mut self, tile: Option<f64>, overhang: Vec<String>) -> Result<Self, String> {
        if let Some(t) = tile {
            validate_positive_finite("tile", t)?;
        }
        self.tile = tile;
        self.overhang = overhang;
        Ok(self)
    }

    pub fn with_detail(self, detail: DetailLevel) -> Self {
        self.with_optional_detail(Some(detail))
    }

    pub fn with_optional_detail(mut self, detail: Option<DetailLevel>) -> Self {
        self.detail = detail;
        self.triangles = self
            .parts
            .iter()
            .map(|p| p.triangle_count_at(detail))
            .sum();
        self
    }

    pub fn with_shading(mut self, shading: ShadingMode) -> Self {
        self.shading = shading;
        self
    }

    pub fn with_style(mut self, style: StyleKind) -> Self {
        self.style = style;
        self
    }

    pub fn with_outline_budget(mut self, outline_budget: Option<usize>) -> Result<Self, String> {
        if let Some(b) = outline_budget {
            if b == 0 {
                return Err(
                    "outline_budget: invalid budget 0; must be a positive integer (> 0) or None"
                        .to_string(),
                );
            }
        }
        self.outline_budget = outline_budget;
        Ok(self)
    }

    pub fn with_look(mut self, look: Option<LookConfig>) -> Result<Self, String> {
        if let Some(ref lk) = look {
            if self.style == StyleKind::Neutral {
                return Err(
                    "look: cannot combine look= with style='neutral'; 'neutral' is an export mode, not a look"
                        .to_string(),
                );
            }
            lk.validate()?;
        }
        self.look = look;
        Ok(self)
    }

    pub fn with_toon(mut self, toon: Option<ToonConfig>) -> Self {
        self.toon = toon;
        self
    }

    /// Slice 35: `mw.asset(texel_density=, texture_size=, interior=)`.
    pub fn with_large_set(mut self, large: crate::texels::LargeSet) -> Self {
        self.large = large;
        self
    }

    /// Slice 73: `mw.asset(materials="atlas"|"tiled")`.
    pub fn with_materials(mut self, materials: crate::tiled::MaterialMode) -> Self {
        self.materials = materials;
        self
    }

    pub fn with_unique_uv(mut self, unique_uv: bool) -> Self {
        self.unique_uv = unique_uv;
        self
    }

    pub fn with_painted(mut self, painted: PaintedConfig) -> Self {
        self.painted = painted;
        self
    }

    pub fn with_texture_budget(mut self, textures: Option<u32>) -> Result<Self, String> {
        if let Some(t) = textures {
            if t < 64 || t > 8192 {
                return Err(format!(
                    "textures: invalid budget {t}; expected an integer between 64 and 8192 (e.g. 512, 1024, 2048)"
                ));
            }
        }
        self.texture_budget = textures;
        Ok(self)
    }

    pub fn with_masks(mut self, masks: Vec<MaskChannel>) -> Result<Self, String> {
        validate_masks(&masks)?;
        self.masks = masks;
        Ok(self)
    }

    pub fn with_far_auto(
        mut self,
        far_auto: bool,
        far_budget: Option<usize>,
    ) -> Result<Self, String> {
        if let Some(fb) = far_budget {
            if fb < MIN_REDUCE_TRIANGLES {
                return Err(format!(
                    "far_budget: invalid budget {fb}; must be at least {MIN_REDUCE_TRIANGLES}"
                ));
            }
        }
        self.far_auto = far_auto;
        self.far_budget = far_budget;
        Ok(self)
    }

    pub fn with_collision(mut self, mode: CollisionMode) -> Self {
        self.collision_mode = mode;
        self
    }

    pub fn with_lod(mut self, lod: Option<LodConfig>) -> Self {
        self.lod = lod;
        self
    }

    pub fn with_lightmap_uv(mut self, lightmap_uv: bool) -> Self {
        self.lightmap_uv = lightmap_uv;
        self
    }

    pub fn with_instancing(mut self, instancing: bool) -> Self {
        self.instancing = instancing;
        self
    }

    pub fn with_dense_morphs(mut self, dense_morphs: bool) -> Self {
        self.dense_morphs = dense_morphs;
        self
    }

    pub fn with_clips(mut self, clips: Vec<Clip>) -> Result<Self, String> {
        let mut seen = HashSet::new();
        for c in &clips {
            if !seen.insert(c.name.clone()) {
                return Err(format!(
                    "clips: duplicate clip name {:?} in asset {:?}",
                    c.name, self.name
                ));
            }
            c.validate_against_skeletons(&self.skeletons)?;
        }
        self.clips = clips;
        Ok(self)
    }

    pub fn bounds(&self) -> Aabb {
        let mut iter = self.parts.iter().map(Part::bounds);
        let first = iter.next().expect("Asset has at least one part");
        iter.fold(first, Aabb::union)
    }

    /// The style in force for this asset when no build-time override is given (`look=` wins over `style=`).
    pub fn effective_style(&self) -> StyleKind {
        match self.look {
            Some(ref lk) => lk.effective_style(),
            None => self.style,
        }
    }

    pub fn build_scene_mesh(&self) -> SceneMesh {
        self.build_scene_mesh_posed_for_style(false, 90.0, self.style)
    }

    pub fn build_moved_scene_mesh(&self) -> SceneMesh {
        self.build_scene_mesh_posed_for_style(true, 90.0, self.style)
    }

    pub fn build_moved_scene_mesh_at_spin(&self, spin_deg: f64) -> SceneMesh {
        self.build_scene_mesh_posed_for_style(true, spin_deg, self.style)
    }

    /// Build rest-pose `SceneMesh` for `effective_style`, omitting `DetailTag::Fine` parts in
    /// `StyleKind::Toon` (and enabling default smooth shading on curved parts in toon mode).
    pub fn build_scene_mesh_for_style(
        &self,
        effective_style: StyleKind,
    ) -> Result<(SceneMesh, Vec<OmittedPartReport>), String> {
        if effective_style != StyleKind::Toon {
            return Ok((
                self.build_scene_mesh_posed_for_style(false, 90.0, effective_style),
                Vec::new(),
            ));
        }
        self.build_scene_mesh_toon_posed(false, 90.0)
    }

    /// Build moved-pose `SceneMesh` for `effective_style`.
    pub fn build_moved_scene_mesh_for_style(
        &self,
        effective_style: StyleKind,
    ) -> Result<SceneMesh, String> {
        if effective_style != StyleKind::Toon {
            return Ok(self.build_scene_mesh_posed_for_style(true, 90.0, effective_style));
        }
        Ok(self.build_scene_mesh_toon_posed(true, 90.0)?.0)
    }

    /// Build rest-pose `SceneMesh` for a `LookConfig`, dropping `detail("fine")` parts when
    /// `simplify >= 0.5` and simplifying curved geometry when `simplify > 0`.
    pub fn build_scene_mesh_for_look(
        &self,
        look: &LookConfig,
    ) -> Result<(SceneMesh, Vec<OmittedPartReport>), String> {
        // Slice 27b: shape dials change the asset itself, then the look builds it as usual.
        if let Some((shaped, _)) = crate::shape_dials::shape_asset(self, &look.shape)? {
            let inner = look.without_shape();
            return shaped.build_scene_mesh_for_look(&inner);
        }
        let eff_style = look.effective_style();
        let build = |a: &Asset| -> Result<(SceneMesh, Vec<OmittedPartReport>), String> {
            let (mut sm, omitted) = if look.drops_fine_detail() {
                a.build_scene_mesh_toon_posed_for_style(false, 90.0, eff_style)?
            } else {
                (
                    a.build_scene_mesh_posed_inner(false, 90.0, eff_style, false),
                    Vec::new(),
                )
            };
            if look.simplify > 1e-4 {
                crate::look_bake::simplify_scene_curves(&mut sm, look.simplify);
            }
            Ok((sm, omitted))
        };
        let (mut sm, omitted) = self.build_with_weighted_blend(look, build)?;
        sm.look = Some(look.clone());
        Ok((sm, omitted))
    }

    /// Slice 27 with slice 21: in the dial pipeline, bevelled parts (that chose no shading) take
    /// the realistic style's weighted normals by degrees as `detail` goes from 0.5 to 1
    /// ([`LookConfig::weighted_normals_mix`]): none at or below 0.5 (flat, toon, painted), all
    /// at 1 (realistic), each vertex normal blended in between, so the dial never jumps.
    fn build_with_weighted_blend<T>(
        &self,
        look: &LookConfig,
        build: impl Fn(&Asset) -> Result<(SceneMesh, T), String>,
    ) -> Result<(SceneMesh, T), String> {
        let t = look.weighted_normals_mix();
        if t <= 0.0 {
            return build(self);
        }
        let Some(marked) = crate::shade::realistic_defaults(self, StyleKind::Realistic) else {
            return build(self);
        };
        if t >= 1.0 {
            return build(&marked);
        }
        let (mut plain, extra) = build(self)?;
        let (weighted, _) = build(&marked)?;
        blend_weighted_normals(&mut plain, &weighted, t);
        Ok((plain, extra))
    }

    /// Build moved-pose `SceneMesh` for a `LookConfig`.
    pub fn build_moved_scene_mesh_for_look(&self, look: &LookConfig) -> Result<SceneMesh, String> {
        if let Some((shaped, _)) = crate::shape_dials::shape_asset(self, &look.shape)? {
            return shaped.build_moved_scene_mesh_for_look(&look.without_shape());
        }
        let eff_style = look.effective_style();
        let build = |a: &Asset| -> Result<(SceneMesh, ()), String> {
            let mut sm = if look.drops_fine_detail() {
                a.build_scene_mesh_toon_posed_for_style(true, 90.0, eff_style)?.0
            } else {
                a.build_scene_mesh_posed_inner(true, 90.0, eff_style, false)
            };
            if look.simplify > 1e-4 {
                crate::look_bake::simplify_scene_curves(&mut sm, look.simplify);
            }
            Ok((sm, ()))
        };
        let (mut sm, ()) = self.build_with_weighted_blend(look, build)?;
        sm.look = Some(look.clone());
        Ok(sm)
    }

    fn build_scene_mesh_toon_posed(
        &self,
        apply_joints: bool,
        spin_deg: f64,
    ) -> Result<(SceneMesh, Vec<OmittedPartReport>), String> {
        self.build_scene_mesh_toon_posed_for_style(apply_joints, spin_deg, StyleKind::Toon)
    }

    fn build_scene_mesh_toon_posed_for_style(
        &self,
        apply_joints: bool,
        spin_deg: f64,
        effective_style: StyleKind,
    ) -> Result<(SceneMesh, Vec<OmittedPartReport>), String> {
        let mut meshes = Vec::with_capacity(self.parts.len());
        let mut deferred_meta = Vec::with_capacity(self.parts.len());
        let mut deferred_ropes: Vec<Option<(RopeSettleSpec, RigidTransform)>> =
            Vec::with_capacity(self.parts.len());
        let mut wearable_meshes: BTreeMap<usize, String> = BTreeMap::new();
        let mut sockets = Vec::new();
        let mut joints = Vec::new();
        let mut omitted = Vec::new();
        let mut root_nodes = Vec::with_capacity(self.children.len());
        // Slice 11b: without `detail=`, round parts get sides for their size in the asset.
        let toon_asset_r = if self.detail.is_none() {
            let b = self.bounds();
            Some(0.5 * b.max.sub(b.min).length())
        } else {
            None
        };

        for child in &self.children {
            if let Some(mn) = build_toon_scene_tree(
                child,
                &self.name,
                RigidTransform::IDENTITY,
                apply_joints,
                spin_deg,
                self.detail,
                toon_asset_r,
                self.shading,
                &self.skeletons,
                &mut meshes,
                &mut deferred_meta,
                &mut deferred_ropes,
                &mut wearable_meshes,
                &mut sockets,
                &mut joints,
                &mut omitted,
            ) {
                root_nodes.push(mn);
            }
        }

        if meshes.is_empty() {
            return Err(format!(
                "style: asset '{}' has no remaining geometry after toon style omitted fine detail parts",
                self.name
            ));
        }

        resolve_scene_ropes(&mut meshes, &deferred_ropes, self.detail.unwrap_or(DetailLevel::Medium));
        let is_baked = matches!(
            effective_style,
            StyleKind::Realistic | StyleKind::Painted | StyleKind::Neutral
        );
        // Slice 24: in toon and flat (no baked strand atlas), fur, hair and feather cards become
        // a few large outlined tufts. Baked looks (e.g. atlas-backed toon/painted looks with
        // simplify >= 0.5) keep alpha-tested cards and per-texel covers.
        crate::auto_skin::cards_take_body_weights(&mut meshes);
        crate::cards::pin_card_weights(&mut meshes);
        if !is_baked {
            crate::cards::tufts_in_meshes(&mut meshes);
        }

        crate::cover::resolve_scene_covers_budgeted(
            &mut meshes,
            &mut root_nodes,
            &deferred_meta,
            &self.skeletons,
            self.tile,
            is_baked,
            self.budget,
        );
        crate::person::append_person_nipple_meshes(&mut meshes, &mut root_nodes, effective_style);
        crate::person_head::append_person_face_meshes(
            &mut meshes,
            &mut root_nodes,
            &self.skeletons,
            effective_style,
        );

        let mut iter = meshes.iter().map(|m| m.bounds);
        let first = iter.next().expect("non-empty meshes");
        let bounds = iter.fold(first, Aabb::union);

        let mut scene_out = SceneMesh {
            asset_name: self.name.clone(),
            bounds,
            cutaway: self.cutaway,
            tile: self.tile,
            overhang: self.overhang.clone(),
            style: effective_style,
            painted: self.painted.clone(),
            toon: Some(self.toon.clone().unwrap_or_default()),
            look: self.look.clone(),
            unique_uv: self.unique_uv,
            texture_budget: self.texture_budget,
            large: self.large.clone(),
            materials: self.materials,
            masks: self.masks.clone(),
            collision_mode: self.collision_mode,
            manual_colliders: self.manual_colliders.clone(),
            lod: self.lod.clone(),
            lightmap_uv: self.lightmap_uv,
            instancing: self.instancing,
            dense_morphs: self.dense_morphs,
            clips: crate::rig_ground::fit_clips(&self.clips, &meshes, &self.skeletons),
            meshes,
            sockets,
            joints,
            skeletons: self.skeletons.clone(),
            root_children: root_nodes,
            bake_onto_static: self.bake_onto_static,
            wearable_meshes,
            hide_masks: BTreeMap::new(),
        };
        crate::hide_mask::compute_scene_hide_masks(self, &mut scene_out);
        Ok((scene_out, omitted))
    }

    fn build_scene_mesh_posed_for_style(
        &self,
        apply_joints: bool,
        spin_deg: f64,
        effective_style: StyleKind,
    ) -> SceneMesh {
        self.build_scene_mesh_posed_inner(apply_joints, spin_deg, effective_style, true)
    }

    fn build_scene_mesh_posed_inner(
        &self,
        apply_joints: bool,
        spin_deg: f64,
        effective_style: StyleKind,
        apply_realistic_defaults: bool,
    ) -> SceneMesh {
        // Slice 21: bevelled parts take weighted normals in `realistic` unless the script chose.
        if apply_realistic_defaults {
            if let Some(marked) = crate::shade::realistic_defaults(self, effective_style) {
                return marked.build_scene_mesh_posed_inner(apply_joints, spin_deg, effective_style, true);
            }
        }
        let mut meshes = Vec::with_capacity(self.parts.len());
        let mut deferred_meta = Vec::with_capacity(self.parts.len());
        let mut deferred_ropes: Vec<Option<(RopeSettleSpec, RigidTransform)>> =
            Vec::with_capacity(self.parts.len());
        let mut wearable_meshes: BTreeMap<usize, String> = BTreeMap::new();
        let mut sockets = Vec::new();
        let mut joints = Vec::new();
        let mut root_nodes = Vec::with_capacity(self.children.len());

        for child in &self.children {
            root_nodes.push(build_scene_tree(
                child,
                &self.name,
                RigidTransform::IDENTITY,
                apply_joints,
                spin_deg,
                self.detail,
                self.shading,
                &self.skeletons,
                &mut meshes,
                &mut deferred_meta,
                &mut deferred_ropes,
                &mut wearable_meshes,
                &mut sockets,
                &mut joints,
            ));
        }

        resolve_scene_ropes(&mut meshes, &deferred_ropes, self.detail.unwrap_or(DetailLevel::Medium));
        // Slice 24: flat and toon draw no strand atlas, so fur, hair and feather cards become tufts.
        crate::auto_skin::cards_take_body_weights(&mut meshes);
        crate::cards::pin_card_weights(&mut meshes);
        if matches!(effective_style, StyleKind::Flat | StyleKind::Toon) {
            crate::cards::tufts_in_meshes(&mut meshes);
        }

        let is_baked = matches!(
            effective_style,
            StyleKind::Realistic | StyleKind::Painted | StyleKind::Neutral
        );
        crate::cover::resolve_scene_covers_budgeted(
            &mut meshes,
            &mut root_nodes,
            &deferred_meta,
            &self.skeletons,
            self.tile,
            is_baked,
            self.budget,
        );
        crate::person::append_person_nipple_meshes(&mut meshes, &mut root_nodes, effective_style);
        crate::person_head::append_person_face_meshes(
            &mut meshes,
            &mut root_nodes,
            &self.skeletons,
            effective_style,
        );

        // When an asset declares `tile=`, auto-fit every unforced texture's repeat so it divides
        // `tile` cleanly while keeping 256 px/m texel density.
        if let Some(tile_len) = self.tile {
            let auto_rep = auto_tile_repeat(tile_len);
            for mesh in &mut meshes {
                for spec in &mut mesh.textures {
                    if !spec.scale_explicit {
                        spec.base_repeat_m = auto_rep;
                        let rep = spec.repeat_m();
                        if let Some(ref mut g) = spec.grime {
                            g.v_repeat_m = TextureSpec::choose_v_repeat(rep, g.max_y);
                        }
                        if let Some(ref mut s) = spec.streaks {
                            s.v_repeat_m = TextureSpec::choose_v_repeat(rep, s.max_y);
                        }
                    }
                }
            }
        }

        let mut iter = meshes.iter().map(|m| m.bounds);
        let first = iter.next().expect("Asset has at least one part");
        let bounds = iter.fold(first, Aabb::union);

        let mut scene_out = SceneMesh {
            asset_name: self.name.clone(),
            bounds,
            cutaway: self.cutaway,
            tile: self.tile,
            overhang: self.overhang.clone(),
            style: effective_style,
            painted: self.painted.clone(),
            toon: self.toon.clone(),
            look: self.look.clone(),
            unique_uv: self.unique_uv,
            texture_budget: self.texture_budget,
            large: self.large.clone(),
            materials: self.materials,
            masks: self.masks.clone(),
            collision_mode: self.collision_mode,
            manual_colliders: self.manual_colliders.clone(),
            lod: self.lod.clone(),
            lightmap_uv: self.lightmap_uv,
            instancing: self.instancing,
            dense_morphs: self.dense_morphs,
            clips: crate::rig_ground::fit_clips(&self.clips, &meshes, &self.skeletons),
            meshes,
            sockets,
            joints,
            skeletons: self.skeletons.clone(),
            root_children: root_nodes,
            bake_onto_static: self.bake_onto_static,
            wearable_meshes,
            hide_masks: BTreeMap::new(),
        };
        crate::hide_mask::compute_scene_hide_masks(self, &mut scene_out);
        scene_out
    }
}

/// Rebuild a baked `Part` at an explicit `Asset.detail` level by replaying its baking recipe
/// (`displace`, `subdivide`, `gradient`, `cover`, `chip`, or `merge`) against its source primitive(s).
fn replay_detail_part(
    part: &Part,
    replay: &DetailReplay,
    detail: DetailLevel,
    resolved_name: String,
    path: String,
    default_shading: ShadingMode,
) -> PartMesh {
    let label = part.name.as_deref().unwrap_or_else(|| part.kind.prefix());
    let rebuilt: Part = match replay {
        DetailReplay::Displace {
            source,
            amount,
            scale,
            eff_seed,
            along,
            kind,
            edge_detail,
        } => {
            let mut src_pm = source.build_base_mesh_with_options(
                label.to_string(),
                String::new(),
                Some(detail),
                ShadingMode::Flat,
            );
            if let Some(edge) = edge_detail {
                let (_, orig_mats) = crate::rock::extract_baked_materials_pub(&src_pm, source);
                if let Ok((sub_tris, sub_mats)) =
                    crate::rock::subdivide_triangles_pub(&src_pm.triangles, &orig_mats, *edge)
                {
                    src_pm.triangles = sub_tris;
                    if !sub_mats.is_empty() {
                        src_pm.tri_material = sub_mats;
                    }
                }
            }
            let mut weld_normals: HashMap<(i64, i64, i64), Vec3> = HashMap::new();
            if *kind == DisplaceKind::Layered || along.is_none() {
                accumulate_weld_normals(&src_pm.triangles, &mut weld_normals);
            }
            if *kind == DisplaceKind::Smooth {
                source.apply_displace_with_map(
                    src_pm,
                    *amount,
                    *scale,
                    *eff_seed,
                    *along,
                    &weld_normals,
                )
            } else {
                crate::rock::apply_displace_kind_pub(
                    source,
                    src_pm,
                    *amount,
                    *scale,
                    *eff_seed,
                    *along,
                    *kind,
                    &weld_normals,
                )
            }
        }
        DetailReplay::Subdivide { source, max_edge_m } => {
            let src_pm = source.build_base_mesh_with_options(
                label.to_string(),
                String::new(),
                Some(detail),
                ShadingMode::Flat,
            );
            crate::rock::subdivide_part_from_mesh(source, src_pm, *max_edge_m)
                .unwrap_or_else(|_| part.clone())
        }
        DetailReplay::Gradient {
            source,
            start_color,
            end_color,
            along,
            start,
            end,
            bounds,
        } => {
            let src_pm = source.build_base_mesh_with_options(
                label.to_string(),
                String::new(),
                Some(detail),
                ShadingMode::Flat,
            );
            source.apply_gradient_on_mesh(src_pm, start_color, end_color, *along, *start, *end, *bounds)
        }
        DetailReplay::Cover {
            source,
            color,
            facing,
            within_deg,
            amount,
            eff_seed,
            shape_bounds,
        } => {
            let src_pm = source.build_base_mesh_with_options(
                label.to_string(),
                String::new(),
                Some(detail),
                ShadingMode::Flat,
            );
            source.apply_cover_on_mesh(
                src_pm,
                color,
                *facing,
                *within_deg,
                *amount,
                *eff_seed,
                *shape_bounds,
            )
        }
        DetailReplay::Chip {
            source,
            amount,
            corners,
            eff_seed,
        } => {
            let src_pm = source.build_base_mesh_with_options(
                label.to_string(),
                String::new(),
                Some(detail),
                ShadingMode::Flat,
            );
            crate::chip::chip_part_from_mesh(source, src_pm, *amount, *corners, *eff_seed)
        }
        DetailReplay::Merge { parts } => {
            merge_parts_at_detail(label.to_string(), parts, Some(detail))
                .unwrap_or_else(|_| part.clone())
        }
        DetailReplay::Scale {
            source,
            factors,
            pivot,
        } => crate::part_scale::replay_scale(source, *factors, *pivot, detail, label),
    };

    // Carry over post-bake transforms, deformations, shading, materials, textures, and metadata
    // from `part` onto `rebuilt`, clearing `detail_replay` so the final build terminates cleanly.
    let mut final_part = rebuilt;
    final_part.name = part.name.clone();
    final_part.transform = part.transform;
    final_part.joint = part.joint.clone();
    final_part.deforms = part.deforms.clone();
    final_part.smooth_crease = part.smooth_crease;
    final_part.skin_binding = part.skin_binding.clone();
    final_part.detail_tag = part.detail_tag;
    final_part.outline = part.outline;
    final_part.glow = part.glow.clone();
    final_part.from_copy_op = part.from_copy_op;
    final_part.is_mirrored_copy = part.is_mirrored_copy;
    final_part.needs_general_unwrap = part.needs_general_unwrap;
    final_part.is_displaced = part.is_displaced;
    final_part.split_volume_ratio = part.split_volume_ratio;
    final_part.bake_source = part.bake_source.clone();
    final_part.soft_covers = part.soft_covers.clone();
    final_part.cover_shell = part.cover_shell.clone();
    if part.material.is_some() {
        final_part.material = part.material.clone();
    }
    final_part.stains = part.stains.clone();
    // Slice 23c: keep the part's identity (source id, collision, shading, morphs), so a scattered
    // copy is still found by the scatter's checks and report under `detail=`.
    final_part.game = part.game.clone();
    // Preserve gradient_spec / lathe_band_source, clear detail_replay to stop recursion. Merged
    // cover sets come from the rebuilt triangles (they were made at this detail).
    let rebuilt_sets = final_part
        .baked_meta
        .as_ref()
        .and_then(|m| m.cover_sets.clone());
    final_part.baked_meta = part.baked_meta.as_ref().map(|m| {
        Arc::new(BakedMeta {
            lathe_band_source: m.lathe_band_source.clone(),
            detail_replay: None,
            gradient_spec: m.gradient_spec,
            cover_sets: rebuilt_sets.clone(),
        })
    });
    // If `.texture(...)` was applied AFTER the baking op, re-apply it onto `final_part`.
    if let Some(ref tex_spec) = part.texture {
        let already_has = matches!(
            &final_part.primitive,
            Primitive::Baked { textures, .. } if !textures.is_empty()
        );
        if !already_has {
            if let Ok(textured) = final_part.texture_with_scale_mode(
                tex_spec.kind,
                tex_spec.scale,
                tex_spec.scale_explicit,
                tex_spec.strength,
                tex_spec.accent.clone(),
                Some(tex_spec.seed),
                tex_spec.seed,
            ) {
                final_part = textured;
                if let Some(ref gr) = tex_spec.grime {
                    if let Ok(g_part) = final_part.grime(
                        gr.color.clone(),
                        gr.below,
                        gr.fade,
                        gr.amount,
                        Some(gr.seed),
                        gr.seed,
                    ) {
                        final_part = g_part;
                    }
                }
                if let Some(ref st) = tex_spec.streaks {
                    if let Ok(s_part) = final_part.streaks(
                        st.color.clone(),
                        st.amount,
                        Some(st.seed),
                        st.seed,
                    ) {
                        final_part = s_part;
                    }
                }
            }
        }
    }

    final_part.build_base_mesh_with_options(resolved_name, path, None, default_shading)
}

fn merge_parts_at_detail(
    name: String,
    leaves: &[Part],
    detail: Option<DetailLevel>,
) -> Result<Part, String> {
    let refs: Vec<&Part> = leaves.iter().collect();
    Ok(merge_leaf_parts(name, &refs, detail))
}

#[path = "merge_glow.rs"]
mod merge_glow;

/// Merge leaf parts into one `Merged` part (shared by `Part::merge` and its detail replay).
///
/// Slice 12c: every leaf keeps its surface. A leaf's deferred `cover(...)` and `stain(...)`
/// stay with its own triangles (per-triangle cover sets, resolved at asset build time like any
/// part's covers), the general unwrap is kept when any leaf needs it (rocks, facets, reduced
/// parts), and a high-detail bake source is kept when any leaf has one.
fn merge_leaf_parts(name: String, leaves: &[&Part], detail: Option<DetailLevel>) -> Part {
    let mut merged_colors: Vec<Color> = Vec::new();
    let mut merged_palette: Vec<Color> = Vec::new();
    let mut merged_textures: Vec<TextureSpec> = Vec::new();
    let mut merged_materials: Vec<MaterialSpec> = Vec::new();
    let mut merged_tri_materials: Vec<Option<usize>> = Vec::new();
    let mut merged_tris: Vec<Triangle> = Vec::new();
    let mut any_smooth = false;
    let mut merged_pinches: Vec<Vec3> = Vec::new();
    let mut merged_curved: Vec<CurvedSurfaceInfo> = Vec::new();
    let mut needs_general_unwrap = false;
    let mut is_displaced = false;
    let mut sets: Vec<CoverSet> = Vec::new();
    let mut tri_set: Vec<u32> = Vec::new();

    for part in leaves.iter().copied() {
        let label = part
            .name
            .clone()
            .unwrap_or_else(|| part.kind.prefix().to_string());
        // Cover shells are their own geometry; every other leaf keeps its covers deferred.
        let deferred = part.cover_shell.is_none();
        let pm = if deferred {
            part.build_base_mesh_with_options(label, String::new(), detail, ShadingMode::Flat)
        } else {
            part.build_mesh_with_options(label, String::new(), detail, ShadingMode::Flat)
        };
        needs_general_unwrap |= pm.needs_general_unwrap;
        is_displaced |= pm.is_displaced;
        let mut leaf_set_of = |nested: Option<&CoverSet>| -> u32 {
            let mut covers = if deferred {
                part.soft_covers.clone()
            } else {
                Vec::new()
            };
            let mut stains = pm.stains.clone();
            if let Some(ns) = nested {
                covers.extend(ns.covers.iter().cloned());
                stains.extend(ns.stains.iter().cloned());
            }
            let set = CoverSet { covers, stains };
            match sets.iter().position(|s| *s == set) {
                Some(k) => k as u32,
                None => {
                    sets.push(set);
                    (sets.len() - 1) as u32
                }
            }
        };
        match pm.merged_covers.as_ref() {
            Some(cs) => {
                let remap: Vec<u32> = cs.sets.iter().map(|s| leaf_set_of(Some(s))).collect();
                for ti in 0..pm.triangles.len() {
                    let k = cs.tri_set.get(ti).copied().unwrap_or(0) as usize;
                    tri_set.push(remap.get(k).copied().unwrap_or(0));
                }
            }
            None => {
                let k = leaf_set_of(None);
                tri_set.extend(std::iter::repeat(k).take(pm.triangles.len()));
            }
        }
        if pm.is_smooth {
            any_smooth = true;
        }
        merged_pinches.extend(pm.pinch_points);
        merged_curved.extend(pm.curved_info);
        let mut color_remap = Vec::with_capacity(pm.colors.len());
        for c in &pm.colors {
            color_remap.push(intern_color_vec(&mut merged_colors, c));
        }
        for pc in &pm.palette_colors {
            intern_color_vec(&mut merged_palette, pc);
        }
        let mut tex_remap = Vec::with_capacity(pm.textures.len());
        for tex in &pm.textures {
            tex_remap.push(intern_texture_vec(&mut merged_textures, tex));
        }
        let mut mat_remap = Vec::with_capacity(pm.materials.len());
        for mat in &pm.materials {
            let pos = match merged_materials.iter().position(|m| m == mat) {
                Some(i) => i,
                None => {
                    let i = merged_materials.len();
                    merged_materials.push(mat.clone());
                    i
                }
            };
            mat_remap.push(pos);
        }
        for (ti_local, mut tri) in pm.triangles.into_iter().enumerate() {
            tri.color_idx = color_remap[tri.color_idx];
            tri.texture_idx = tri.texture_idx.map(|ti| tex_remap[ti]);
            let tri_mat = if !pm.tri_material.is_empty() {
                pm.tri_material
                    .get(ti_local)
                    .copied()
                    .flatten()
                    .map(|mi| mat_remap[mi])
            } else if !mat_remap.is_empty() {
                Some(mat_remap[0])
            } else {
                None
            };
            merged_tri_materials.push(tri_mat);
            merged_tris.push(tri);
        }
    }

    let primary = merged_colors[0].clone();
    let primary_tex = merged_textures.first().cloned();
    let primary_mat = if merged_materials.len() == 1
        && merged_tri_materials.iter().all(|m| *m == Some(0))
    {
        Some(merged_materials[0].clone())
    } else {
        None
    };
    let (baked_materials, baked_tri_materials) = if merged_materials.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        (merged_materials, merged_tri_materials)
    };

    // One shared set: plain part-wide covers and stains. Several: per-triangle cover sets.
    let (soft_covers, stains, cover_sets) = match sets.len() {
        0 => (Vec::new(), Vec::new(), None),
        1 => {
            let s = sets.pop().unwrap_or_default();
            (s.covers, s.stains, None)
        }
        _ => (
            Vec::new(),
            Vec::new(),
            Some(Arc::new(CoverSets { sets, tri_set })),
        ),
    };
    let baked_meta = cover_sets.map(|cs| {
        Arc::new(BakedMeta {
            cover_sets: Some(cs),
            ..BakedMeta::default()
        })
    });

    // Keep the high-detail normal source of rocks and other baked leaves.
    let bake_source = if leaves.iter().any(|p| p.bake_source.is_some()) {
        let highs: Vec<Part> = leaves
            .iter()
            .map(|p| match p.bake_source.as_ref() {
                Some(hi) => (**hi).clone(),
                None => {
                    let mut plain = (*p).clone();
                    plain.soft_covers.clear();
                    plain.stains.clear();
                    plain.cover_shell = None;
                    plain
                }
            })
            .collect();
        let high_refs: Vec<&Part> = highs.iter().collect();
        let mut high = merge_leaf_parts(format!("{name}_high"), &high_refs, detail);
        high.baked_meta = None;
        high.soft_covers.clear();
        high.stains.clear();
        Some(Box::new(high))
    } else {
        None
    };

    Part {
        name: Some(name),
        kind: PartKind::Merged,
        primitive: Primitive::Baked {
            triangles: merged_tris,
            colors: merged_colors,
            palette_colors: merged_palette,
            textures: merged_textures,
            has_baked_smooth: any_smooth,
            pinch_points: merged_pinches,
            curved_info: merged_curved,
        },
        color: primary,
        transform: RigidTransform::IDENTITY,
        joint: None,
        texture: primary_tex,
        material: primary_mat,
        baked_materials,
        baked_tri_materials,
        from_copy_op: false,
        is_mirrored_copy: false,
        deforms: Vec::new(),
        smooth_crease: None,
        skin_binding: None,
        detail_tag: DetailTag::Main,
        outline: OutlineOverride::Inherit,
        glow: merge_glow::shared(leaves),
        needs_general_unwrap,
        is_displaced,
        split_volume_ratio: None,
        bake_source,
        soft_covers,
        cover_shell: None,
        baked_meta,
        decals: Vec::new(),
        stains,
        // A merge of rocks alone is still a rock for the default far form.
        auto_far_budget: if leaves.iter().all(|p| p.auto_far_budget.is_some()) {
            Some(leaves.iter().filter_map(|p| p.auto_far_budget).sum())
        } else {
            None
        },
        game: PartGameMeta::fresh(),
    }
}

fn find_bone_skeleton(bone_name: &str, skeletons: &[Skeleton]) -> Option<(usize, usize)> {
    for (si, sk) in skeletons.iter().enumerate() {
        if let Some(bi) = sk.bone_index(bone_name) {
            return Some((si, bi));
        }
    }
    None
}

fn validate_skin_binding(
    part_name: &str,
    binding: &SkinBinding,
    skeletons: &[Skeleton],
) -> Result<(), String> {
    match binding {
        SkinBinding::OnBone(bname) => {
            if find_bone_skeleton(bname, skeletons).is_none() {
                return Err(format!(
                    "part {part_name:?}: bound to bone {bname:?} via .on(), which is not in any Skeleton of this asset"
                ));
            }
        }
        SkinBinding::Chain { bones, .. } => {
            let mut skel_idx: Option<usize> = None;
            for bname in bones {
                let Some((si, _)) = find_bone_skeleton(bname, skeletons) else {
                    return Err(format!(
                        "part {part_name:?}: skinned to bone {bname:?}, which is not in any Skeleton of this asset"
                    ));
                };
                if let Some(prev) = skel_idx {
                    if prev != si {
                        return Err(format!(
                            "part {part_name:?}: .skin() bones must all belong to the same Skeleton"
                        ));
                    }
                } else {
                    skel_idx = Some(si);
                }
            }
        }
        SkinBinding::BlobField(field) => {
            let mut skel_idx: Option<usize> = None;
            for bname in &field.bones {
                let Some((si, _)) = find_bone_skeleton(bname, skeletons) else {
                    return Err(format!(
                        "part {part_name:?}: blob shape bound to bone {bname:?}, which is not in any Skeleton of this asset"
                    ));
                };
                if let Some(prev) = skel_idx {
                    if prev != si {
                        return Err(format!(
                            "part {part_name:?}: blob bone tags must all belong to the same Skeleton"
                        ));
                    }
                } else {
                    skel_idx = Some(si);
                }
            }
        }
        SkinBinding::Auto { bones, .. } => {
            crate::rig_bind::validate_auto(part_name, bones, skeletons)?;
        }
    }
    Ok(())
}

fn validate_socket_bones(nodes: &[SceneNode], skeletons: &[Skeleton]) -> Result<(), String> {
    for node in nodes {
        match node {
            SceneNode::Socket(s) => {
                if let Some(ref bname) = s.bone {
                    if find_bone_skeleton(bname, skeletons).is_none() {
                        return Err(format!(
                            "socket {:?}: bound to bone {bname:?} via .on(), which is not in any Skeleton of this asset",
                            s.name
                        ));
                    }
                }
            }
            SceneNode::Group(g) => validate_socket_bones(&g.children, skeletons)?,
            SceneNode::Part(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
        }
    }
    Ok(())
}

#[path = "dup_names.rs"]
mod dup_names;

fn collect_explicit_names(
    nodes: &[SceneNode],
    asset_name: &str,
    seen: &mut HashSet<String>,
) -> Result<(), String> {
    for node in nodes {
        match node {
            SceneNode::Part(p) => {
                if let Some(ref n) = p.name {
                    if !seen.insert(n.clone()) {
                        return Err(format!(
                            "parts: duplicate name {n:?} in asset {asset_name:?}; all explicit part, group, socket, skeleton, and bone names in an asset must be unique{}",
                            dup_names::hint(n)
                        ));
                    }
                }
            }
            SceneNode::Group(g) => {
                if !seen.insert(g.name.clone()) {
                    return Err(format!(
                        "parts: duplicate name {:?} in asset {asset_name:?}; all explicit part, group, socket, skeleton, and bone names in an asset must be unique{}",
                        g.name,
                        dup_names::hint(&g.name)
                    ));
                }
                collect_explicit_names(&g.children, asset_name, seen)?;
            }
            SceneNode::Socket(s) => {
                if !seen.insert(s.name.clone()) {
                    return Err(format!(
                        "parts: duplicate name {:?} in asset {asset_name:?}; all explicit part, group, socket, skeleton, and bone names in an asset must be unique",
                        s.name
                    ));
                }
            }
            SceneNode::Skeleton(sk) => {
                if !seen.insert(sk.name.clone()) {
                    return Err(format!(
                        "parts: duplicate name {:?} in asset {asset_name:?}; all explicit part, group, socket, skeleton, and bone names in an asset must be unique",
                        sk.name
                    ));
                }
                for b in &sk.bones {
                    if !seen.insert(b.name.clone()) {
                        return Err(format!(
                            "parts: duplicate bone name {:?} in asset {asset_name:?}; bone names share the asset's name space",
                            b.name
                        ));
                    }
                }
            }
            SceneNode::Collider(c) => {
                if let Some(ref cname) = c.name {
                    if !seen.insert(cname.clone()) {
                        return Err(format!(
                            "parts: duplicate collider name {:?} in asset {asset_name:?}; all names in an asset must be unique",
                            cname
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn resolve_nodes(
    nodes: &[SceneNode],
    used_names: &mut HashSet<String>,
    kind_counters: &mut HashMap<&'static str, usize>,
    resolved_parts: &mut Vec<Part>,
    skeletons: &mut Vec<Skeleton>,
    manual_colliders: &mut Vec<ColliderSpec>,
) -> Vec<SceneNode> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        match node {
            SceneNode::Part(p) => {
                let mut part = p.clone();
                if part.name.is_none() {
                    let prefix = part.kind.prefix();
                    let counter = kind_counters.entry(prefix).or_insert(0);
                    let auto_name = loop {
                        *counter += 1;
                        let candidate = format!("{prefix}_{}", *counter);
                        if used_names.insert(candidate.clone()) {
                            break candidate;
                        }
                    };
                    part.name = Some(auto_name);
                }
                resolved_parts.push(part.clone());
                out.push(SceneNode::Part(part));
            }
            SceneNode::Group(g) => {
                let children = resolve_nodes(
                    &g.children,
                    used_names,
                    kind_counters,
                    resolved_parts,
                    skeletons,
                    manual_colliders,
                );
                out.push(SceneNode::Group(Group {
                    name: g.name.clone(),
                    children,
                    joint: g.joint.clone(),
                    ridge_line: g.ridge_line,
                }));
            }
            SceneNode::Socket(s) => {
                out.push(SceneNode::Socket(s.clone()));
            }
            SceneNode::Skeleton(sk) => {
                skeletons.push(sk.clone());
            }
            SceneNode::Collider(c) => {
                let mut col = c.clone();
                if col.name.is_none() {
                    let counter = kind_counters.entry("collider").or_insert(0);
                    let auto_name = loop {
                        *counter += 1;
                        let candidate = format!("collider_{}", *counter);
                        if used_names.insert(candidate.clone()) {
                            break candidate;
                        }
                    };
                    col.name = Some(auto_name);
                }
                manual_colliders.push(col);
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn build_scene_tree(
    node: &SceneNode,
    parent_path: &str,
    acc: RigidTransform,
    apply_joints: bool,
    spin_deg: f64,
    detail: Option<DetailLevel>,
    shading: ShadingMode,
    skeletons: &[Skeleton],
    meshes: &mut Vec<PartMesh>,
    deferred_meta: &mut Vec<DeferredPartCoverMeta>,
    deferred_ropes: &mut Vec<Option<(RopeSettleSpec, RigidTransform)>>,
    wearable_meshes: &mut BTreeMap<usize, String>,
    sockets: &mut Vec<ResolvedSocket>,
    joints: &mut Vec<ResolvedJoint>,
) -> MeshNode {
    match node {
        SceneNode::Part(p) => {
            let name = p
                .name
                .clone()
                .expect("All parts in Asset have resolved names");
            let path = format!("{parent_path}/{name}");
            let rest_bounds = p.bounds();

            let next_acc = if apply_joints {
                if let Some(ref j) = p.joint {
                    j.apply_with_spin_angle_onto(acc, spin_deg)
                } else {
                    acc
                }
            } else {
                acc
            };

            if let Some(ref j) = p.joint {
                joints.push(ResolvedJoint {
                    node: name.clone(),
                    joint: j.clone(),
                    shape_bounds: rest_bounds,
                });
            }

            // Build rest-pose base mesh first so box-projected UVs stay anchored to the rest
            // position and never swim when a joint (hinge, slider, or spin) moves the shape,
            // while deferring soft cover and cover shells to whole-asset resolution.
            let mut part_mesh =
                p.build_base_mesh_with_options(name.clone(), path, detail, shading);
            if apply_joints && next_acc != RigidTransform::IDENTITY {
                let mut pts = Vec::with_capacity(part_mesh.triangles.len() * 3);
                for tri in &mut part_mesh.triangles {
                    for v in &mut tri.v {
                        *v = next_acc.transform_point(*v);
                        pts.push(*v);
                    }
                    tri.normal = next_acc.transform_normal(tri.normal);
                    tri.v_normals = tri.v_normals.map(|vn| next_acc.transform_normal(vn));
                }
                for pp in &mut part_mesh.pinch_points {
                    *pp = next_acc.transform_point(*pp);
                }
                if !pts.is_empty() {
                    part_mesh.bounds = Aabb::from_points(&pts);
                }
            }
            if let Some(ref binding) = p.skin_binding {
                let first_bone = binding.first_bone();
                if let Some((si, _)) = find_bone_skeleton(first_bone, skeletons) {
                    let pre_cs = p.game.follow_skin.as_ref().or_else(|| match &p.primitive {
                        Primitive::Cage(cage) => cage.cage_skin.as_ref(),
                        _ => None,
                    });
                    let pre = pre_cs.and_then(|cs| {
                        if cs.tri_joints.len() == part_mesh.triangles.len() {
                            crate::person::resolve_cage_skin(&skeletons[si], si, binding, cs)
                        } else {
                            None
                        }
                    });
                    if let Some(sd) = pre {
                        part_mesh.skin_data = Some(sd);
                    } else if let Ok(sd) =
                        compute_part_skin_data(&skeletons[si], si, binding, &part_mesh.triangles)
                    {
                        part_mesh.skin_data = Some(sd);
                    }
                }
            }

            let mesh_index = meshes.len();
            if let Some(wname) = p.game.apparel_over.as_ref().and_then(|m| m.wearable_mesh.as_ref()) {
                wearable_meshes.insert(mesh_index, wname.clone());
            }
            meshes.push(part_mesh);
            deferred_meta.push(DeferredPartCoverMeta {
                soft_covers: p.soft_covers.clone(),
                cover_shell: p.cover_shell.clone(),
                skin_binding: p.skin_binding.clone(),
            });
            let rope_defer = match &p.primitive {
                Primitive::Rope(r) => r
                    .settle_spec
                    .as_ref()
                    .filter(|s| s.auto_scene_collide)
                    .map(|s| (s.clone(), p.transform)),
                _ => None,
            };
            deferred_ropes.push(rope_defer);
            MeshNode::Part {
                name,
                mesh_index,
                joint: p.joint.clone(),
            }
        }
        SceneNode::Group(g) => {
            let path = format!("{parent_path}/{}", g.name);
            let rest_bounds = g.bounds();

            let next_acc = if apply_joints {
                if let Some(ref j) = g.joint {
                    j.apply_with_spin_angle_onto(acc, spin_deg)
                } else {
                    acc
                }
            } else {
                acc
            };

            if let Some(ref j) = g.joint {
                joints.push(ResolvedJoint {
                    node: g.name.clone(),
                    joint: j.clone(),
                    shape_bounds: rest_bounds,
                });
            }

            let children = g
                .children
                .iter()
                .map(|c| {
                    build_scene_tree(
                        c,
                        &path,
                        next_acc,
                        apply_joints,
                        spin_deg,
                        detail,
                        shading,
                        skeletons,
                        meshes,
                        deferred_meta,
                        deferred_ropes,
                        wearable_meshes,
                        sockets,
                        joints,
                    )
                })
                .collect();
            MeshNode::Group {
                name: g.name.clone(),
                children,
                joint: g.joint.clone(),
            }
        }
        SceneNode::Socket(s) => {
            let path = format!("{parent_path}/{}", s.name);
            let pos = if apply_joints {
                acc.transform_point(s.position)
            } else {
                s.position
            };
            let facing = if apply_joints {
                acc.transform_normal(s.facing)
            } else {
                s.facing
            };
            let bone_binding = s
                .bone
                .as_deref()
                .and_then(|b| find_bone_skeleton(b, skeletons));
            sockets.push(ResolvedSocket {
                name: s.name.clone(),
                path: path.clone(),
                position: pos,
                facing,
                bone_binding,
            });
            MeshNode::Socket {
                name: s.name.clone(),
                position: pos,
                facing,
                bone_binding,
            }
        }
        SceneNode::Skeleton(_) | SceneNode::Collider(_) => {
            unreachable!("Skeletons and colliders are extracted during Asset::new")
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_toon_scene_tree(
    node: &SceneNode,
    parent_path: &str,
    acc: RigidTransform,
    apply_joints: bool,
    spin_deg: f64,
    detail: Option<DetailLevel>,
    toon_asset_r: Option<f64>,
    shading: ShadingMode,
    skeletons: &[Skeleton],
    meshes: &mut Vec<PartMesh>,
    deferred_meta: &mut Vec<DeferredPartCoverMeta>,
    deferred_ropes: &mut Vec<Option<(RopeSettleSpec, RigidTransform)>>,
    wearable_meshes: &mut BTreeMap<usize, String>,
    sockets: &mut Vec<ResolvedSocket>,
    joints: &mut Vec<ResolvedJoint>,
    omitted: &mut Vec<OmittedPartReport>,
) -> Option<MeshNode> {
    match node {
        SceneNode::Part(p) => {
            let name = p.name.clone().expect("Part name resolved in Asset::new");
            let path = format!("{parent_path}/{name}");
            if p.detail_tag == DetailTag::Fine {
                omitted.push(OmittedPartReport {
                    name,
                    path,
                    detail: p.detail_tag.as_str().to_string(),
                    style: StyleKind::Toon.as_str().to_string(),
                });
                return None;
            }
            // Slice 11b: round parts made without `sides=` get sides for smooth toon outlines.
            let toon_sided = toon_asset_r.and_then(|r| crate::toon_detail::toon_auto_sides(p, r));
            let p: &Part = toon_sided.as_ref().unwrap_or(p);
            let rest_bounds = p.bounds();
            let next_acc = if apply_joints {
                if let Some(ref j) = p.joint {
                    j.apply_with_spin_angle_onto(acc, spin_deg)
                } else {
                    acc
                }
            } else {
                acc
            };
            if let Some(ref j) = p.joint {
                joints.push(ResolvedJoint {
                    node: name.clone(),
                    joint: j.clone(),
                    shape_bounds: rest_bounds,
                });
            }
            // In toon style, smooth curved parts by default with Slice 5b's 40 deg crease angle.
            let mut effective_part = p.clone();
            if effective_part.smooth_crease.is_none()
                && shading == ShadingMode::Flat
                && effective_part.is_curved_for_toon()
            {
                effective_part.smooth_crease = Some(TOON_DEFAULT_CURVED_CREASE_DEG);
            }
            let mut part_mesh =
                effective_part.build_base_mesh_with_options(name.clone(), path, detail, shading);
            if apply_joints && next_acc != RigidTransform::IDENTITY {
                let mut pts = Vec::with_capacity(part_mesh.triangles.len() * 3);
                for tri in &mut part_mesh.triangles {
                    for v in &mut tri.v {
                        *v = next_acc.transform_point(*v);
                        pts.push(*v);
                    }
                    tri.normal = next_acc.transform_normal(tri.normal);
                    tri.v_normals = tri.v_normals.map(|vn| next_acc.transform_normal(vn));
                }
                for pp in &mut part_mesh.pinch_points {
                    *pp = next_acc.transform_point(*pp);
                }
                if !pts.is_empty() {
                    part_mesh.bounds = Aabb::from_points(&pts);
                }
            }
            if let Some(ref binding) = p.skin_binding {
                let first_bone = binding.first_bone();
                if let Some((si, _)) = find_bone_skeleton(first_bone, skeletons) {
                    let pre_cs = p.game.follow_skin.as_ref().or_else(|| match &p.primitive {
                        Primitive::Cage(cage) => cage.cage_skin.as_ref(),
                        _ => None,
                    });
                    let pre = pre_cs.and_then(|cs| {
                        if cs.tri_joints.len() == part_mesh.triangles.len() {
                            crate::person::resolve_cage_skin(&skeletons[si], si, binding, cs)
                        } else {
                            None
                        }
                    });
                    if let Some(sd) = pre {
                        part_mesh.skin_data = Some(sd);
                    } else if let Ok(sd) =
                        compute_part_skin_data(&skeletons[si], si, binding, &part_mesh.triangles)
                    {
                        part_mesh.skin_data = Some(sd);
                    }
                }
            }
            let mesh_index = meshes.len();
            if let Some(wname) = p.game.apparel_over.as_ref().and_then(|m| m.wearable_mesh.as_ref()) {
                wearable_meshes.insert(mesh_index, wname.clone());
            }
            meshes.push(part_mesh);
            deferred_meta.push(DeferredPartCoverMeta {
                soft_covers: p.soft_covers.clone(),
                cover_shell: p.cover_shell.clone(),
                skin_binding: p.skin_binding.clone(),
            });
            let rope_defer = match &p.primitive {
                Primitive::Rope(r) => r
                    .settle_spec
                    .as_ref()
                    .filter(|s| s.auto_scene_collide)
                    .map(|s| (s.clone(), p.transform)),
                _ => None,
            };
            deferred_ropes.push(rope_defer);
            Some(MeshNode::Part {
                name,
                mesh_index,
                joint: p.joint.clone(),
            })
        }
        SceneNode::Group(g) => {
            let path = format!("{parent_path}/{}", g.name);
            let rest_bounds = g.bounds();
            let next_acc = if apply_joints {
                if let Some(ref j) = g.joint {
                    j.apply_with_spin_angle_onto(acc, spin_deg)
                } else {
                    acc
                }
            } else {
                acc
            };
            let joint_idx_before = joints.len();
            if let Some(ref j) = g.joint {
                joints.push(ResolvedJoint {
                    node: g.name.clone(),
                    joint: j.clone(),
                    shape_bounds: rest_bounds,
                });
            }
            let mut children = Vec::with_capacity(g.children.len());
            for c in &g.children {
                if let Some(child_node) = build_toon_scene_tree(
                    c,
                    &path,
                    next_acc,
                    apply_joints,
                    spin_deg,
                    detail,
                    toon_asset_r,
                    shading,
                    skeletons,
                    meshes,
                    deferred_meta,
                    deferred_ropes,
                    wearable_meshes,
                    sockets,
                    joints,
                    omitted,
                ) {
                    children.push(child_node);
                }
            }
            if children.is_empty() {
                joints.truncate(joint_idx_before);
                return None;
            }
            Some(MeshNode::Group {
                name: g.name.clone(),
                children,
                joint: g.joint.clone(),
            })
        }
        SceneNode::Socket(s) => {
            let path = format!("{parent_path}/{}", s.name);
            let pos = if apply_joints {
                acc.transform_point(s.position)
            } else {
                s.position
            };
            let facing = if apply_joints {
                acc.transform_normal(s.facing)
            } else {
                s.facing
            };
            let bone_binding = s
                .bone
                .as_deref()
                .and_then(|b| find_bone_skeleton(b, skeletons));
            sockets.push(ResolvedSocket {
                name: s.name.clone(),
                path: path.clone(),
                position: pos,
                facing,
                bone_binding,
            });
            Some(MeshNode::Socket {
                name: s.name.clone(),
                position: pos,
                facing,
                bone_binding,
            })
        }
        SceneNode::Skeleton(_) | SceneNode::Collider(_) => {
            unreachable!("Skeletons and colliders are extracted during Asset::new")
        }
    }
}

/// Tracks triangles generated by `chip()` so `chip()` and `texture()` are order-independent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChipRole {
    /// Normal triangle (keeps any `gradient()` vertex colours when textured).
    None,
    /// Main face adjacent to a chip carrying untextured edge-wear tint (cleared if later textured).
    EdgeTint,
    /// Chipped corner bevel facet (always keeps its pale worn `COLOR_0` tone untextured).
    Bevel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Triangle {
    pub v: [Vec3; 3],
    pub normal: Vec3,
    pub v_normals: [Vec3; 3],
    pub color_idx: usize,
    /// Optional per-vertex linear RGB colours (set by `gradient()` or `chip()`).
    pub vertex_colors: Option<[[f32; 3]; 3]>,
    /// Automatic world-scale UV coordinates in metres (`TEXCOORD_0`).
    pub uv: [[f64; 2]; 3],
    /// Optional index into `PartMesh::textures`.
    pub texture_idx: Option<usize>,
    /// Role assigned by `chip()` for order-independent `chip()` / `texture()` composition.
    pub chip_role: ChipRole,
}

/// Blend `weighted`'s vertex normals into `plain`'s by `t` (slice 27, see
/// `Asset::build_with_weighted_blend`). Both scenes come from the same asset, the second with
/// bevelled parts marked for weighted normals, so their meshes match one for one; a mesh whose
/// triangles differ (or that did not change) is left as `plain` built it.
fn blend_weighted_normals(plain: &mut SceneMesh, weighted: &SceneMesh, t: f64) {
    if plain.meshes.len() != weighted.meshes.len() {
        return;
    }
    for (a, b) in plain.meshes.iter_mut().zip(&weighted.meshes) {
        if a.triangles.len() != b.triangles.len() || (a.is_smooth == b.is_smooth && a.crease_deg == b.crease_deg) {
            continue;
        }
        for (ta, tb) in a.triangles.iter_mut().zip(&b.triangles) {
            for k in 0..3 {
                let na = if a.is_smooth { ta.v_normals[k] } else { ta.normal };
                let nb = if b.is_smooth { tb.v_normals[k] } else { tb.normal };
                let n = na.scale(1.0 - t).add(nb.scale(t));
                ta.v_normals[k] = if n.length() > 1e-12 { n.normalize() } else { nb };
            }
        }
        a.is_smooth = b.is_smooth;
        a.crease_deg = b.crease_deg;
    }
}

#[derive(Debug, Clone)]
pub struct PartMesh {
    pub name: String,
    pub path: String,
    /// Distinct colours used by this part's triangles (index 0 is primary colour).
    pub colors: Vec<Color>,
    /// Colours checked by `off_palette` (includes gradient end colours, cover colour, accent, grime, streaks).
    pub palette_colors: Vec<Color>,
    /// Distinct procedural textures used by this part's triangles.
    pub textures: Vec<TextureSpec>,
    /// Distinct layered PBR materials used by this part's triangles.
    pub materials: Vec<MaterialSpec>,
    /// Optional per-triangle index into `materials` (empty when all triangles share `materials.first()`).
    pub tri_material: Vec<Option<usize>>,
    /// Deterministic local geometry + material signature for copy-group chart sharing.
    pub copy_signature: u64,
    /// True if produced by `repeat`, `around`, or `mirrored`.
    pub from_copy_op: bool,
    /// True if this part has an odd number of mirror reflections.
    pub is_mirrored_copy: bool,
    /// Slice 35: `part.texels(weight=, share=)` (weight scales chart density; share=False never shares).
    pub texels: crate::texels::TexelOpts,
    pub bounds: Aabb,
    pub triangles: Vec<Triangle>,
    pub is_smooth: bool,
    pub crease_deg: f64,
    pub pinch_points: Vec<Vec3>,
    pub curved_info: Vec<CurvedSurfaceInfo>,
    pub skin_data: Option<PartSkinData>,
    pub detail_tag: DetailTag,
    pub outline: OutlineOverride,
    pub glow: Option<GlowSpec>,
    pub needs_general_unwrap: bool,
    pub is_displaced: bool,
    pub split_volume_ratio: Option<f64>,
    pub bake_source: Option<Arc<PartMesh>>,
    /// Optional per-triangle soft cover overlay `(weights [w0,w1,w2], cover_rgb [c0,c1,c2])`
    /// populated by `cover(soft=...)` so realistic PBR baking composes cover colour & rough
    /// dielectric response cleanly over layered materials without double-multiplying `COLOR_0`.
    pub tri_cover_blend: Vec<([f32; 3], [[f32; 3]; 3])>,
    pub cover_shell_meta: Option<CoverShellMeta>,
    pub decals: Vec<DecalSpec>,
    /// Per-texel soft cover operations evaluated during PBR / painted baking (never along triangle edges).
    pub soft_covers: Vec<CoverOp>,
    /// Per-texel / vertex ground-contact stains attached via `.stain(...)`.
    pub stains: Vec<StainOp>,
    /// Optional Slice 15 soft-goods metadata (cloth pattern, wrinkles, twisted rope, settle status).
    pub soft_meta: Option<SoftMeshMeta>,
    /// Optional preserved linear gradient ramp for `style="neutral"` `"gradient"` mask channel.
    pub gradient_spec: Option<GradientSpec>,
    /// Primitive kind for auto-collision classification.
    pub part_kind: PartKind,
    /// Rigid transform of this part in asset space (for canonical local-space instancing & OBB colliders).
    pub part_transform: RigidTransform,
    /// Part provenance ID (shared across rigid copies / `repeat` / `around` / `along`).
    pub source_id: u64,
    /// Deterministic library-part provenance tag (non-zero for copies built by `lib.part(...)`).
    pub library_tag: u64,
    /// Optional per-part collision override (`part.collide(...)`).
    pub collision_override: Option<PartCollisionKind>,
    /// Resolved morph targets (`part.morph(...)`) in world space.
    pub morph_targets: Vec<ResolvedMorphTarget>,
    /// Per-triangle covers and stains of a merged part (slice 12c). When set, `soft_covers` and
    /// `stains` hold the union of all sets and `covers_at(ti)` gives the ones for one triangle.
    pub merged_covers: Option<Arc<CoverSets>>,
    /// Slice 61: optional per-triangle surface point indices (in reference `subdiv.py` order: old,
    /// edge, face) exported as glTF custom vertex attribute `_POINT`.
    pub tri_point_ids: Vec<[u32; 3]>,
    /// Slice 61: shared body point indices identical across `anatomy=False` and `anatomy=True`
    /// for all non-crotch body points, exported as glTF custom vertex attribute `_BODY_POINT`.
    pub tri_body_point_ids: Vec<[u32; 3]>,
    /// Slice 71 (F1): per-triangle mask for the single seamless canonical head UV island (~25% atlas).
    pub head_tri_mask: Vec<bool>,
    /// Stage 4d Item 2: optional conformal nipple/areola spec attached to person body meshes.
    pub person_nipple_spec: Option<Arc<crate::person::NippleMeshSpec>>,
    /// Slice 71 (F1): optional procedural eyeballs, teeth arches, and tongue spec.
    pub person_face_spec: Option<Arc<crate::person_head::PersonFaceMeshSpec>>,
    /// Slice 68 item 4: per-key parent-space bone head offsets (metres) for `extras.joint_offsets`.
    pub joint_offsets: BTreeMap<String, BTreeMap<String, [f64; 3]>>,
}

impl PartMesh {
    /// Covers and stains that apply to triangle `ti` (its merged leaf's, or the whole part's).
    pub fn covers_at(&self, ti: usize) -> (&[CoverOp], &[StainOp]) {
        if let Some(cs) = self.merged_covers.as_ref() {
            if let Some(set) = cs.tri_set.get(ti).and_then(|&k| cs.sets.get(k as usize)) {
                return (&set.covers, &set.stains);
            }
        }
        (&self.soft_covers, &self.stains)
    }

    /// Return the layered PBR material for triangle `tri_idx`, if any.
    pub fn triangle_material(&self, tri_idx: usize) -> Option<&MaterialSpec> {
        if !self.tri_material.is_empty() {
            self.tri_material
                .get(tri_idx)
                .copied()
                .flatten()
                .and_then(|mi| self.materials.get(mi))
        } else {
            self.materials.first()
        }
    }

    /// Return the effective emissive glow for triangle `tri_idx`, if any.
    pub fn effective_glow(&self, tri_idx: usize) -> Option<&GlowSpec> {
        if self.glow.is_some() {
            return self.glow.as_ref();
        }
        self.triangle_material(tri_idx).and_then(|m| m.glow.as_ref())
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedSocket {
    pub name: String,
    pub path: String,
    pub position: Vec3,
    pub facing: Vec3,
    pub bone_binding: Option<(usize, usize)>,
}

#[derive(Debug, Clone)]
pub struct ResolvedJoint {
    pub node: String,
    pub joint: Joint,
    pub shape_bounds: Aabb,
}

#[derive(Debug, Clone)]
pub enum MeshNode {
    Part {
        name: String,
        mesh_index: usize,
        joint: Option<Joint>,
    },
    Group {
        name: String,
        children: Vec<MeshNode>,
        joint: Option<Joint>,
    },
    Socket {
        name: String,
        position: Vec3,
        facing: Vec3,
        bone_binding: Option<(usize, usize)>,
    },
}

#[derive(Debug, Clone)]
pub struct SceneMesh {
    pub asset_name: String,
    pub bounds: Aabb,
    pub cutaway: Option<f64>,
    pub tile: Option<f64>,
    pub overhang: Vec<String>,
    pub style: StyleKind,
    pub painted: PaintedConfig,
    pub toon: Option<ToonConfig>,
    pub look: Option<LookConfig>,
    pub unique_uv: bool,
    pub texture_budget: Option<u32>,
    /// Slice 35: `mw.asset(texel_density=, texture_size=, interior=)`.
    pub large: crate::texels::LargeSet,
    /// Slice 73: `mw.asset(materials="atlas"|"tiled")`.
    pub materials: crate::tiled::MaterialMode,
    pub masks: Vec<MaskChannel>,
    pub collision_mode: CollisionMode,
    pub manual_colliders: Vec<ColliderSpec>,
    pub lod: Option<LodConfig>,
    pub lightmap_uv: bool,
    pub instancing: bool,
    /// Slice 68 item 3: write dense glTF morph targets instead of sparse accessors.
    pub dense_morphs: bool,
    pub meshes: Vec<PartMesh>,
    pub sockets: Vec<ResolvedSocket>,
    pub joints: Vec<ResolvedJoint>,
    pub skeletons: Vec<Skeleton>,
    pub clips: Vec<Clip>,
    pub root_children: Vec<MeshNode>,
    /// Slice 28: whether skinned, on-bone or morphing parts bake occlusion onto static parts.
    pub bake_onto_static: bool,
    /// Slice 63 round 2: map from `meshes[i]` index to named wearable GLB mesh (e.g. `"shift"`, `"trousers"`).
    pub wearable_meshes: BTreeMap<usize, String>,
    /// Slice 68 round 2: per covering `meshes[i]` index -> list of `(covered_mesh_idx, sorted_part_tri_indices)`.
    pub hide_masks: BTreeMap<usize, Vec<(usize, Vec<usize>)>>,
}

impl SceneMesh {
    pub fn total_triangles(&self) -> usize {
        self.meshes.iter().map(|m| m.triangles.len()).sum()
    }

    pub fn has_joints(&self) -> bool {
        !self.joints.is_empty()
    }

    pub fn has_glow(&self) -> bool {
        self.meshes
            .iter()
            .any(|m| m.glow.is_some() || m.materials.iter().any(|mat| mat.glow.is_some()))
    }
}

pub fn validate_positive_finite(arg_name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() || value <= 0.0 {
        return Err(format!(
            "{arg_name}: invalid value {value}; must be a finite number > 0"
        ));
    }
    Ok(())
}

pub fn validate_non_negative_finite(arg_name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() || value < 0.0 {
        return Err(format!(
            "{arg_name}: invalid value {value}; must be a finite number >= 0"
        ));
    }
    Ok(())
}

pub(crate) fn intern_color_vec(colors: &mut Vec<Color>, c: &Color) -> usize {
    if let Some(pos) = colors.iter().position(|existing| existing == c) {
        pos
    } else {
        let idx = colors.len();
        colors.push(c.clone());
        idx
    }
}

pub(crate) fn intern_texture_vec(textures: &mut Vec<TextureSpec>, spec: &TextureSpec) -> usize {
    if let Some(pos) = textures.iter().position(|existing| existing == spec) {
        pos
    } else {
        let idx = textures.len();
        textures.push(spec.clone());
        idx
    }
}

fn push_texture_palette_colors(palette_colors: &mut Vec<Color>, spec: &TextureSpec) {
    if let Some(ref acc) = spec.accent {
        intern_color_vec(palette_colors, acc);
    }
    if let Some(ref g) = spec.grime {
        intern_color_vec(palette_colors, &g.color);
    }
    if let Some(ref st) = spec.streaks {
        intern_color_vec(palette_colors, &st.color);
    }
}

fn dedup_sorted_ys(ys: &mut Vec<f64>) {
    ys.sort_by(|a, b| a.total_cmp(b));
    let mut out: Vec<f64> = Vec::with_capacity(ys.len());
    for &y in ys.iter() {
        if out.last().is_none_or(|&prev| (y - prev).abs() > 0.015) {
            out.push(y);
        }
    }
    *ys = out;
}

/// Attach a Part-level `TextureSpec` to all triangles of an un-baked `PartMesh`, handling
/// per-side colours (e.g. lathe staves), `wood` longest-axis grain + end-grain rings,
/// palette checks, and clean top faces above ground grime.
fn apply_part_texture_to_mesh(
    mesh: &mut PartMesh,
    part_tex: &TextureSpec,
    is_round: bool,
    longest_axis: usize,
    preserve_existing_uv: bool,
) {
    push_texture_palette_colors(&mut mesh.palette_colors, part_tex);

    for tri in &mut mesh.triangles {
        let tri_color = mesh.colors[tri.color_idx].clone();
        let mut spec = part_tex.clone();
        spec.color = tri_color;

        if part_tex.kind == TextureKind::Wood {
            if is_round {
                // On round shapes (lathe/cylinder/rod/loft/tube/sweep), cap faces have normal
                // aligned with local axis and local cap UVs; side faces have axis along `v` so
                // swap (u, v) to run grain along axis.
                let is_cap = tri.normal.y.abs() > 0.92;
                if is_cap {
                    spec.kind = TextureKind::WoodEnd;
                } else {
                    tri.uv = [
                        [tri.uv[0][1], tri.uv[0][0]],
                        [tri.uv[1][1], tri.uv[1][0]],
                        [tri.uv[2][1], tri.uv[2][0]],
                    ];
                }
            } else if !preserve_existing_uv {
                let (uv, is_end) = wood_project_tri(tri.v, tri.normal, longest_axis);
                tri.uv = uv;
                if is_end {
                    spec.kind = TextureKind::WoodEnd;
                }
            }
        }

        // For horizontal top/bottom faces above grime height, strip grime/streaks so v=z never wraps into ground grime.
        if spec.has_height_layers() && dominant_axis(tri.normal) == 1 {
            let tri_min_y = tri.v[0].y.min(tri.v[1].y).min(tri.v[2].y);
            let grime_top = spec
                .grime
                .as_ref()
                .map(|g| g.below + g.fade)
                .unwrap_or(-1.0);
            if tri_min_y > grime_top {
                spec.grime = None;
                spec.streaks = None;
            }
        }

        let ti = intern_texture_vec(&mut mesh.textures, &spec);
        tri.texture_idx = Some(ti);
    }
}

/// For baked parts carrying grime/streaks, strip height-mapped layers from high horizontal top/bottom faces.
fn apply_height_layer_top_face_filter(mesh: &mut PartMesh) {
    let any_height = mesh.textures.iter().any(TextureSpec::has_height_layers);
    if !any_height {
        return;
    }
    let mut new_textures = mesh.textures.clone();
    for tri in &mut mesh.triangles {
        let Some(ti) = tri.texture_idx else {
            continue;
        };
        if dominant_axis(tri.normal) != 1 {
            continue;
        }
        let spec = &mesh.textures[ti];
        if !spec.has_height_layers() {
            continue;
        }
        let tri_min_y = tri.v[0].y.min(tri.v[1].y).min(tri.v[2].y);
        let grime_top = spec
            .grime
            .as_ref()
            .map(|g| g.below + g.fade)
            .unwrap_or(-1.0);
        if tri_min_y > grime_top {
            let mut clean = spec.clone();
            clean.grime = None;
            clean.streaks = None;
            let clean_idx = intern_texture_vec(&mut new_textures, &clean);
            tri.texture_idx = Some(clean_idx);
        }
    }
    mesh.textures = new_textures;
}

/// Names for an error message: each name once, in first-seen order, at most eight shown
/// ("a", "b", ... and 12 more).
pub(crate) fn short_name_list(names: &[String]) -> String {
    const SHOWN: usize = 8;
    let mut unique: Vec<&String> = Vec::new();
    for n in names {
        if !unique.contains(&n) {
            unique.push(n);
        }
    }
    let shown: Vec<String> = unique.iter().take(SHOWN).map(|n| format!("{n:?}")).collect();
    if unique.len() > SHOWN {
        format!("{} and {} more", shown.join(", "), unique.len() - SHOWN)
    } else {
        shown.join(", ")
    }
}

/// `bone "a": "p1", "p2"` per bone, in first-seen order, each part name once.
fn bone_groups_for_message(bound: &[(String, String)]) -> Vec<String> {
    let mut bones: Vec<(&String, Vec<String>)> = Vec::new();
    for (p, b) in bound {
        match bones.iter_mut().find(|(bb, _)| *bb == b) {
            Some((_, ps)) => ps.push(p.clone()),
            None => bones.push((b, vec![p.clone()])),
        }
    }
    bones
        .into_iter()
        .map(|(b, ps)| format!("bone {b:?}: {}", short_name_list(&ps)))
        .collect()
}

/// Collect the geometry parts of `nodes` (through groups) for `merge_by_bone`, split by the bone
/// each is on (`None` for unbound parts), in first-seen order.
pub fn split_parts_by_bone(nodes: &[SceneNode]) -> Result<Vec<(Option<String>, Vec<SceneNode>)>, String> {
    let mut leaves: Vec<&Part> = Vec::new();
    collect_merge_parts(nodes, &mut leaves)?;
    let mut out: Vec<(Option<String>, Vec<SceneNode>)> = Vec::new();
    for p in leaves {
        let bone = match &p.skin_binding {
            None => None,
            Some(SkinBinding::OnBone(b)) => Some(b.clone()),
            Some(SkinBinding::Chain { bones, .. }) => {
                let pname = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                return Err(format!(
                    "merge_by_bone: cannot merge skinned part {pname:?} (skinned to [{}]); keep skinned lofts separate",
                    bones.join(", ")
                ));
            }
            Some(SkinBinding::BlobField(field)) => {
                let pname = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                return Err(format!(
                    "merge_by_bone: cannot merge skinned blob {pname:?} (skinned to [{}]); keep skinned blobs separate",
                    field.bones.join(", ")
                ));
            }
            Some(SkinBinding::Auto { .. }) => {
                let pname = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                return Err(format!(
                    "merge_by_bone: cannot merge part {pname:?} bound to a rig; keep it separate"
                ));
            }
        };
        match out.iter_mut().find(|(b, _)| *b == bone) {
            Some((_, v)) => v.push(SceneNode::Part(p.clone())),
            None => out.push((bone, vec![SceneNode::Part(p.clone())])),
        }
    }
    Ok(out)
}

fn collect_merge_parts<'a>(
    nodes: &'a [SceneNode],
    out: &mut Vec<&'a Part>,
) -> Result<(), String> {
    for node in nodes {
        match node {
            SceneNode::Part(p) => {
                if let Some(ref j) = p.joint {
                    let pname = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                    return Err(format!(
                        "merge: cannot merge part {pname:?} because it has a {} joint; joints need their own node",
                        j.kind.as_str()
                    ));
                }
                out.push(p);
            }
            SceneNode::Group(g) => {
                if let Some(ref j) = g.joint {
                    return Err(format!(
                        "merge: cannot merge group {:?} because it has a {} joint; joints need their own node",
                        g.name,
                        j.kind.as_str()
                    ));
                }
                collect_merge_parts(&g.children, out)?;
            }
            SceneNode::Socket(s) => {
                return Err(format!(
                    "merge: cannot merge socket {:?}; sockets need their own node (keep sockets outside merge())",
                    s.name
                ));
            }
            SceneNode::Skeleton(sk) => {
                return Err(format!(
                    "merge: cannot merge skeleton {:?}; skeletons go directly into asset()",
                    sk.name
                ));
            }
            SceneNode::Collider(c) => {
                return Err(format!(
                    "merge: cannot merge collider {:?}; colliders stay outside merge()",
                    c.name.as_deref().unwrap_or("collider")
                ));
            }
        }
    }
    Ok(())
}

#[inline]
pub(crate) fn quantize_pos(p: Vec3) -> (i64, i64, i64) {
    (
        (p.x * 1e6).round() as i64,
        (p.y * 1e6).round() as i64,
        (p.z * 1e6).round() as i64,
    )
}

fn accumulate_weld_normals(tris: &[Triangle], map: &mut HashMap<(i64, i64, i64), Vec3>) {
    for tri in tris {
        for k in 0..3 {
            let a = tri.v[k];
            let b = tri.v[(k + 1) % 3];
            let c = tri.v[(k + 2) % 3];
            let e1 = b.sub(a);
            let e2 = c.sub(a);
            let l1 = e1.length();
            let l2 = e2.length();
            let weight = if l1 > 1e-12 && l2 > 1e-12 {
                (e1.dot(e2) / (l1 * l2)).clamp(-1.0, 1.0).acos()
            } else {
                1.0
            };
            let entry = map.entry(quantize_pos(a)).or_insert(Vec3::ZERO);
            *entry = entry.add(tri.normal.scale(weight));
        }
    }
}

fn collect_group_weld_normals(nodes: &[SceneNode], map: &mut HashMap<(i64, i64, i64), Vec3>) {
    for node in nodes {
        match node {
            SceneNode::Part(p) => {
                let label = p.name.as_deref().unwrap_or_else(|| p.kind.prefix());
                let pm = p.build_mesh(label.to_string(), String::new());
                accumulate_weld_normals(&pm.triangles, map);
            }
            SceneNode::Group(g) => collect_group_weld_normals(&g.children, map),
            SceneNode::Socket(_) | SceneNode::Skeleton(_) | SceneNode::Collider(_) => {}
        }
    }
}

fn project_aabb_along(b: Aabb, dir: Vec3) -> (f64, f64) {
    let xs = [b.min.x, b.max.x];
    let ys = [b.min.y, b.max.y];
    let zs = [b.min.z, b.max.z];
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &x in &xs {
        for &y in &ys {
            for &z in &zs {
                let d = Vec3::new(x, y, z).dot(dir);
                if d < lo {
                    lo = d;
                }
                if d > hi {
                    hi = d;
                }
            }
        }
    }
    (lo, hi)
}

#[inline]
pub(crate) fn mix64(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub(crate) fn derive_seed(build_seed: i64, name: &str, salt: u64) -> i64 {
    let mut h = mix64((build_seed as u64) ^ salt);
    for &b in name.as_bytes() {
        h = mix64(h ^ (b as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    }
    h as i64
}

pub fn validate_finite(arg_name: &str, value: f64) -> Result<(), String> {
    if !value.is_finite() {
        return Err(format!(
            "{arg_name}: invalid value {value}; must be a finite number"
        ));
    }
    Ok(())
}

pub fn validate_name(arg_name: &str, value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err(format!(
            "{arg_name}: invalid name {value:?}; must be a non-empty string"
        ));
    }
    if value.contains('/') || value.contains('\\') {
        return Err(format!(
            "{arg_name}: invalid name {value:?}; must not contain '/' or '\\'"
        ));
    }
    Ok(())
}

pub fn validate_asset_name(arg_name: &str, value: &str) -> Result<(), String> {
    validate_name(arg_name, value)?;
    if value == "." || value == ".." || value.contains("..") {
        return Err(format!(
            "{arg_name}: invalid asset name {value:?}; must not contain '..'"
        ));
    }
    Ok(())
}
