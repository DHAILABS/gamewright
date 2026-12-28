//! Oriented surface stamps. The target is the centre of a shallow projection box.
use super::*;
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]

pub enum Pattern {
    #[default]
    Scorch,
    Fracture,
    Frost,
    Tracks,
    Target,
    Runes,
    Splash,
    Arrow,
    Corrosion,
    Ripple,
    /// Four open arcs with a diamond in each gap: a mark told from the closed `Target` by form.
    Arcs,
    /// The four diamonds of `Arcs` alone.
    Studs,
    /// A thin double line at the rim and a faint field inside. Its lines are as wide on the
    /// ground at every radius.
    Hoop,
    Image(String),
}
/// Optional material response under a procedural mask or an image's alpha.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DecalMaterial {
    /// Ambient occlusion, roughness and metalness, each in 0..=1.
    pub orm: Option<Vec3>,
    /// Linear RGB radiance added after lighting.
    pub emission: Vec3,
    /// Signed apparent height in metres. Does not displace geometry.
    pub relief: f32,
    /// Linear tangent-space RGB with green pointing towards the top of the image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal_map: Option<String>,
    /// Linear RGB multiplied by the constant finish, or used directly if omitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orm_map: Option<String>,
    /// Straight sRGB multiplied by emission, including the image's own alpha.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emission_map: Option<String>,
}
impl DecalMaterial {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
    fn valid(&self) -> bool {
        self.orm
            .is_none_or(|v| v.is_finite() && v.min_element() >= 0. && v.max_element() <= 1.)
            && self.emission.is_finite()
            && self.emission.min_element() >= 0.
            && self.emission.max_element() <= 128.
            && self.relief.abs() <= 0.25
    }
}
#[derive(Debug, Clone, Serialize)]
pub struct Decal {
    pub pattern: Pattern,
    /// What the simple lighting draws in place of a pattern it can't draw, such as an image: one of
    /// `Target`, `Arcs`, `Studs` and `Hoop`. The full lighting never reads it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flat: Option<Pattern>,
    pub delay: f32,
    /// Zero holds until the handle is stopped.
    pub life: f32,
    pub fade: f32,
    pub radius: f32,
    pub depth: f32,
    pub rotation: f32,
    /// Radians per second around the projection normal.
    pub spin: f32,
    pub normal: Vec3,
    pub color: Vec4,
    #[serde(skip_serializing_if = "DecalMaterial::is_default")]
    pub material: DecalMaterial,
}
impl<'de> Deserialize<'de> for Decal {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            #[serde(default)]
            pattern: Pattern,
            flat: Option<Pattern>,
            delay: Option<f32>,
            life: Option<f32>,
            fade: Option<f32>,
            radius: Option<f32>,
            depth: Option<f32>,
            rotation: Option<f32>,
            spin: Option<f32>,
            normal: Option<Vec3>,
            color: Option<Vec4>,
            #[serde(default)]
            material: DecalMaterial,
        }
        let r = Raw::deserialize(d)?;
        let base = Self::default();
        let tint = if matches!(r.pattern, Pattern::Image(_)) {
            Vec4::ONE
        } else {
            base.color
        };
        Ok(Self {
            pattern: r.pattern,
            flat: r.flat,
            delay: r.delay.unwrap_or(base.delay),
            life: r.life.unwrap_or(base.life),
            fade: r.fade.unwrap_or(base.fade),
            radius: r.radius.unwrap_or(base.radius),
            depth: r.depth.unwrap_or(base.depth),
            rotation: r.rotation.unwrap_or(base.rotation),
            spin: r.spin.unwrap_or(0.),
            normal: r.normal.unwrap_or(base.normal),
            color: r.color.unwrap_or(tint),
            material: r.material,
        })
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageKind {
    Color,
    Data,
}
pub(crate) type Images = std::collections::HashMap<String, (ImageKind, u32)>;
fn layer(images: &Images, id: &str, expected: ImageKind) -> Option<f32> {
    let &(kind, index) = images.get(id)?;
    (kind == expected).then_some(index as f32)
}
impl DecalMaterial {
    fn layers(&self, images: &Images) -> Option<Vec4> {
        let index = |id: &Option<String>, kind| match id {
            Some(id) => layer(images, id, kind),
            None => Some(-1.),
        };
        Some(Vec4::new(
            index(&self.normal_map, ImageKind::Data)?,
            index(&self.orm_map, ImageKind::Data)?,
            index(&self.emission_map, ImageKind::Color)?,
            0.,
        ))
    }
}
impl Pattern {
    /// Whether the simple lighting can draw it, as flat bands on the floor.
    pub fn is_flat(&self) -> bool {
        matches!(self, Self::Target | Self::Arcs | Self::Studs | Self::Hoop)
    }
    fn code(&self, images: &Images) -> Option<f32> {
        Some(match self {
            Self::Scorch => 0.,
            Self::Fracture => 1.,
            Self::Frost => 2.,
            Self::Tracks => 3.,
            Self::Target => 4.,
            Self::Runes => 5.,
            Self::Splash => 6.,
            Self::Arrow => 7.,
            Self::Corrosion => 8.,
            Self::Ripple => 9.,
            Self::Arcs => 10.,
            Self::Studs => 11.,
            Self::Hoop => 12.,
            Self::Image(id) => 16. + layer(images, id, ImageKind::Color)?,
        })
    }
}
impl Default for Decal {
    fn default() -> Self {
        Self {
            pattern: Pattern::Scorch,
            flat: None,
            delay: 0.,
            life: 10.,
            fade: 1.,
            radius: 1.,
            depth: 0.23,
            rotation: 0.,
            spin: 0.,
            normal: Vec3::Y,
            color: Vec4::new(0.035, 0.02, 0.012, 0.94),
            material: DecalMaterial::default(),
        }
    }
}
impl Decal {
    /// The form the simple lighting shows: `flat`, or else the pattern itself. None for a mark that
    /// can't be seen there.
    pub fn flat_form(&self) -> Option<&Pattern> {
        Some(self.flat.as_ref().unwrap_or(&self.pattern)).filter(|p| p.is_flat())
    }
    pub(super) fn textures(&self) -> impl Iterator<Item = (&str, ImageKind)> {
        let color = match &self.pattern {
            Pattern::Image(id) => Some(id.as_str()),
            _ => None,
        };
        let m = &self.material;
        [
            (color, ImageKind::Color),
            (m.emission_map.as_deref(), ImageKind::Color),
            (m.normal_map.as_deref(), ImageKind::Data),
            (m.orm_map.as_deref(), ImageKind::Data),
        ]
        .into_iter()
        .filter_map(|(id, kind)| id.map(|id| (id, kind)))
    }
    pub(super) fn valid(&self) -> bool {
        (0.0..=120.).contains(&self.delay)
            && (0.0..=86400.).contains(&self.life)
            && (0.0..=86400.).contains(&self.fade)
            && (0.001..=256.).contains(&self.radius)
            && (0.001..=256.).contains(&self.depth)
            && self.spin.abs() <= 100.
            && self.rotation.is_finite()
            && self.normal.try_normalize().is_some()
            && self.color.is_finite()
            && self.color.min_element() >= 0.
            && self.color.max_element() <= 128.
            && self.color.w <= 1.
            && self.material.valid()
            && self.flat.as_ref().is_none_or(Pattern::is_flat)
    }
}
pub(crate) const STRIDE: usize = 7 * 4;
pub(crate) const FLOATS: usize = 4 + 16 * STRIDE;
impl Vfx {
    pub(crate) fn decals(&self, dst: &mut [f32], vp: glam::Mat4, images: &Images) {
        let mut count = 0;
        let planes =
            crate::scene::frustum(vp).map(|p| p / p.truncate().length().max(f32::MIN_POSITIVE));
        for c in self.casts.iter().rev() {
            if c.stopped {
                continue;
            }
            for d in c.effect.1.decals.iter().rev() {
                let age = c.tick as f32 * DT - d.delay;
                if age < 0. || (d.life > 0. && age >= d.life) {
                    continue;
                }
                let Some(code) = d.pattern.code(images) else {
                    continue;
                };
                let Some(layers) = d.material.layers(images) else {
                    continue;
                };
                let extent = if code >= 16. {
                    d.radius * std::f32::consts::SQRT_2
                } else {
                    d.radius
                };
                if planes
                    .iter()
                    .any(|p| p.dot(c.to.extend(1.)) < -extent.hypot(d.depth))
                {
                    continue;
                }
                let n = c.normal.unwrap_or(d.normal).normalize();
                let reference = if n.y.abs() > 0.98 { Vec3::Z } else { Vec3::Y };
                let axis = glam::Quat::from_axis_angle(n, d.rotation + age * d.spin)
                    * n.cross(reference).normalize();
                let mut color = d.color;
                if d.life > 0. && d.fade > 0. {
                    color.w *= ((d.life - age) / d.fade.min(d.life)).min(1.);
                }
                let start = 4 + count * STRIDE;
                let data = [
                    c.to.extend(d.radius),
                    axis.extend(d.depth),
                    axis.cross(n).extend(code),
                    color,
                    d.material.orm.map_or(Vec4::ZERO, |v| v.extend(1.)),
                    d.material.emission.extend(d.material.relief),
                    layers,
                ];
                dst[start..start + STRIDE]
                    .copy_from_slice(bytemuck::cast_slice(&data.map(|v| v.to_array())));
                count += 1;
                dst[0] = count as f32;
                if count == 16 {
                    return;
                }
            }
        }
    }
    /// Recolour a held projection without restarting its animation or changing its recipe.
    pub fn decal_color(&mut self, id: Handle, index: usize, color: Vec4) -> bool {
        if !color.is_finite() || color.min_element() < 0. || color.max_element() > 128. || color.w > 1. {
            return false;
        }
        let Some(c) = self.casts.iter_mut().find(|c| c.id == id && !c.stopped) else {
            return false;
        };
        let Some(d) = c.effect.1.decals.get(index) else {
            return false;
        };
        if d.color != color {
            Arc::make_mut(&mut c.effect.1).decals[index].color = color;
        }
        true
    }

    /// Set the projection normal from a surface hit. Defaults to each decal's authored normal.
    pub fn orient(&mut self, id: Handle, normal: Vec3) -> bool {
        let Some(n) = normal.try_normalize() else {
            return false;
        };
        let Some(c) = self.casts.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        c.normal = Some(n);
        true
    }
}
