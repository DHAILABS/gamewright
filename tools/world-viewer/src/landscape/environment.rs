//! Plan-driven outdoor air. A scene owns one panorama shared by the sky and
//! ground pipelines. All outdoor passes share the same daylight texture.
use super::{Landscape, Mat4, Renderer, Vec3, w, DeviceExt};
use crate::{palette::Palette, post::{Occlusion, Settings}};
use anyhow::{Context, Result, ensure};
use gw_assets::blockout::{Environment, TerrainData, environment::*};

const LAYERS: usize = 8;
const BANKS: usize = LAYERS + 8 * MAX_HEIGHT_FOG;
const STOPS: usize = BANKS + 16 * MAX_BANKS;
const AIR: usize = STOPS + 8 * MAX_HAZE;
const MOVING: usize = AIR + 16;
pub(super) const FLOATS: usize = MOVING + 16;
/// outdoor.options.w, set after packing the optional zone environment.
pub(super) const TERRAIN_CASTER: usize = AIR + 11;

/// The ground filters the live shadow map itself (`outdoor.options.x`).
pub(super) fn soft_sun(outdoor: &[f32]) -> bool { outdoor[AIR+8]>0. }
#[cfg(test)]
pub(super) fn set_soft_sun(outdoor: &mut [f32]) { outdoor[AIR+8] = 1.; }

#[derive(Default)]
pub(crate) struct Disabled {
    air: bool,
    soft: bool,
    pub bounce: bool,
    curve: bool,
    shader: bool,
    banks: bool,
    pub(super) mist: bool,
}

impl Disabled {
    fn parse(list: &str) -> Self {
        let mut off = Self::default();
        for key in list.split(',').map(str::trim) {
            match key {
                "air" => off.air = true,
                "soft" => off.soft = true,
                "bounce" => off.bounce = true,
                "curve" => off.curve = true,
                "banks" => off.banks = true,
                "mist" => off.mist = true,
                "shader" => {
                    off.shader = true;
                    off.air = true;
                    off.soft = true;
                    off.bounce = true;
                    off.curve = true;
                }
                "" => (),
                _ => eprintln!("Unknown GW_AIR_OFF feature {key:?}"),
            }
        }
        off
    }

    // The four setup switches retain runtime uniform tests so a plan can
    // change in the editor. For a clean baseline, specialize those tests
    // away in both the landscape and post pipelines before compilation.
    pub(crate) fn specialize<'a>(&self, source: std::borrow::Cow<'a,str>) -> std::borrow::Cow<'a,str> {
        if self.shader {
            source.replace("const round2_lighting = true;", "const round2_lighting = false;").into()
        } else {
            source
        }
    }
}

pub(crate) static OFF: std::sync::LazyLock<Disabled> = std::sync::LazyLock::new(||
    Disabled::parse(&std::env::var("GW_AIR_OFF").unwrap_or_default()));

// Resolve the diagnostic switches and all view-independent lighting
// coefficients once on load or plan replacement.
pub(crate) struct Prepared {
    pub env: Environment,
    pub curve: Option<[[f32;4];4]>,
    lighting: [f32;16],
    /// Factors on the colours of the mist and of the shafts laid down at loading.
    pub(super) sheets: [[f32;3];2],
}

/// The whole of a zone's environment beside the one shown, for a zone with hours,
/// with areas of their own air, or with motes.
pub(super) struct Hours {
    whole: Environment,
    weights: Weights,
    /// How much of each area shows, in the plan's order.
    areas: Vec<f32>,
    /// Where the hero was when the areas were last weighed.
    at: Option<Vec3>,
    motes: Vec<(Motes,f32)>,
    seconds: f64,
}

/// A step longer than this in one frame is a journey and no walk: its air is there at once.
const JOURNEY: f32 = 30.;
/// Seconds in which the air covers most of the way to that of a new place.
const BREATH: f32 = 1.1;

impl Hours {
    /// Weigh the areas at `at`. Whether what shows has changed.
    fn walk(&mut self, at: Vec3, dt: f32) -> bool {
        let there = self.at.is_none_or(|old| old.distance(at) > JOURNEY);
        self.at = Some(at);
        let step = if there { 1. } else { 1. - (-dt.max(0.) / BREATH).exp() };
        let mut changed = false;
        for (shown, area) in self.areas.iter_mut().zip(&self.whole.areas) {
            let wanted = area.weight(at.to_array());
            if *shown == wanted { continue; }
            *shown += (wanted - *shown) * step;
            if (wanted - *shown).abs() < 1. / 512. { *shown = wanted; }
            changed |= step > 0.;
        }
        changed
    }
}

// Motes float in cells that stand in the world, each one block of 128. A cell is as
// large as the asked number makes it, and one far from the eye is not there yet.
fn mote_rows(motes: &[(Motes,f32)], eye: Vec3, seconds: f64, rows: &mut Vec<[[f32;4];4]>) {
    const CYCLE: f64 = 24.;
    const MOST: usize = 64;
    for &(m, share) in motes {
        // Its own numbers tell a kind's cells apart, whatever else floats there.
        let kind = [m.number, m.size, m.colour[0]].iter().fold(0u32, |n, v| n.rotate_left(5) ^ v.to_bits()) as i32;
        let room = 128_000. / m.number;
        let side = room.cbrt();
        let (low, layers, tall) = match m.height {
            Some([a, b]) => { let n = ((b - a) / side).ceil().max(1.); (a, Some(n as i32), (b - a) / n) }
            None => (0., None, side.clamp(6., 40.)),
        };
        let side = (room / tall).sqrt().clamp(6., 40.);
        // A cell that would have to be larger holds too many: they are fainter for it.
        let full = (side * side * tall / room).min(1.);
        let reach = side * 1.5;
        let cell = ((eye - Vec3::Y * low) / Vec3::new(side, tall, side)).floor();
        let up = (reach / tall).ceil() as i32;
        let began = rows.len();
        for y in -up..=up { for z in -2..=2 { for x in -2..=2 {
            let c = cell + Vec3::new(x as f32, y as f32, z as f32);
            if layers.is_some_and(|n| !(0..n).contains(&(c.y as i32))) { continue; }
            let middle = (c + 0.5) * Vec3::new(side, tall, side) + Vec3::Y * low;
            let d = middle.distance(eye);
            if d >= reach || rows.len() - began == MOST { continue; }
            let near = ((reach - d) / (side * 0.6)).min(1.);
            let seed = (c.x as i32).wrapping_mul(73) ^ (c.y as i32).wrapping_mul(179) ^ (c.z as i32).wrapping_mul(283) ^ kind;
            rows.push([
                middle.extend((seconds % CYCLE) as f32).to_array(),
                [m.drift[0], m.drift[1], m.drift[2], (seed & 0x3fffff) as f32],
                // A negative width asks vs_field for a box, with its height in place of the curl.
                [-side, CYCLE as f32, tall, m.size],
                [m.colour[0], m.colour[1], m.colour[2], share * near * full],
            ]);
        }}}
    }
}

/// What moves in the air, or is left out, from frame to frame.
#[derive(Clone, Copy, Default)]
pub(super) struct Moving {
    pub clouds: bool,
    /// Leave out what costs most: finer clouds, grass by distance, the edge light.
    pub lean: bool,
    pub seconds: f64,
}

// Shafts were laid down with their own colours; an hour gives them the share of
// its sun over the day's.
fn shaft_factor(day: &Environment, shown: &Environment) -> [f32;3] {
    let (Some(a), Some(b)) = (day.sun, shown.sun) else { return [1.;3] };
    std::array::from_fn(|i| {
        let full = a.colour[i] * a.strength;
        if full > 0. { b.colour[i] * b.strength / full } else { 0. }
    })
}

impl Prepared {
    pub(super) fn fixed_ground_sun(&self)->bool { self.lighting[8]>0. }

    fn new(mut env: Environment, off: &Disabled) -> Self {
        let mut lighting = [0.;16];
        lighting[8] = (env.air.is_some() && !off.soft) as u8 as f32;
        if off.air { env.air = None; }
        if off.banks { env.banks.clear(); }
        if off.bounce { env.bounce = None; }
        if let Some(lens) = env.sky.as_ref().and_then(|sky| sky.lens) {
            lighting[12] = lens.strength;
            lighting[13] = lens.height.to_radians();
        }
        if let Some(air) = env.air {
            let g = air.forward;
            lighting[..3].copy_from_slice(&air.shade);
            lighting[3] = 2.*g / (1.+g*g);
            lighting[4..7].copy_from_slice(&air.lit);
            // No distance haze before this stop. A nonzero first amount
            // or a rising first interval requires the full curve.
            let stops = env.haze.as_deref().unwrap_or_default();
            lighting[9] = stops.iter().take_while(|s| s.amount==0.).last().map_or(0., |s| s.at);
        }
        if let Some(b) = env.bounce { lighting[7] = b.strength; }
        let curve = env.grade.and_then(|g| g.curve).filter(|_| !off.curve)
            .map(crate::post::curve::coefficients);
        let fog = env.fog.unwrap_or([1.;3]);
        let tinted = env.height_fog.iter_mut().map(|f| &mut f.colour)
            .chain(env.banks.iter_mut().map(|b| &mut b.colour));
        for colour in tinted {
            for (c, f) in colour.iter_mut().zip(fog) { *c *= f; }
        }
        Self { env, curve, lighting, sheets: [fog, [1.;3]] }
    }
}

pub(super) struct Panorama {
    pub sky: w::BindGroup,
    pub zone: Option<w::BindGroup>,
    view: w::TextureView,
    sampler: w::Sampler,
}

impl Panorama {
    // All passes use the same texture and sampler slots as a painted model.
    // Their auto layouts are pipeline-local, even though the entries match.
    pub fn new(r: &Renderer, sky: &w::RenderPipeline,
               zone: Option<&w::RenderPipeline>, image: Option<&image::RgbaImage>) -> Self {
        let device = r.device();
        let (width, height) = image.map_or((1, 1), |i| i.dimensions());
        let texture = device.create_texture_with_data(r.queue(), &w::TextureDescriptor {
            label: Some("zone sky"),
            size: w::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format: w::TextureFormat::Rgba8UnormSrgb,
            usage: w::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        }, w::util::TextureDataOrder::LayerMajor, image.map_or(&[0; 4][..], |i| i.as_raw()));
        let view = texture.create_view(&Default::default());
        let sampler = device.create_sampler(&w::SamplerDescriptor {
            address_mode_u: w::AddressMode::Repeat,
            mag_filter: w::FilterMode::Linear,
            min_filter: w::FilterMode::Linear,
            ..Default::default()
        });
        let bind = |p| Self::group(device, p, &view, &sampler);
        Self { sky: bind(sky), zone: zone.map(bind), view, sampler }
    }
    fn group(device: &w::Device, p: &w::RenderPipeline, view: &w::TextureView, sampler: &w::Sampler) -> w::BindGroup {
        device.create_bind_group(&w::BindGroupDescriptor {
            label: Some("zone sky"),
            layout: &p.get_bind_group_layout(1),
            entries: &[
                w::BindGroupEntry { binding: 0, resource: w::BindingResource::TextureView(view) },
                w::BindGroupEntry { binding: 1, resource: w::BindingResource::Sampler(sampler) },
            ],
        })
    }
    /// For a ground pipeline created after the image was loaded.
    pub fn bind(&self, device: &w::Device, p: &w::RenderPipeline) -> w::BindGroup {
        Self::group(device, p, &self.view, &self.sampler)
    }
}

fn palette(mut p: Palette, env: &Environment) -> Palette {
    if let Some(s) = env.sun {
        p = p.with_sun(Vec3::from(s.colour) * s.strength);
    }
    if let Some(a) = env.ambient {
        p = p.with_fill(Vec3::from(a.upper) * a.strength, Vec3::from(a.lower) * a.strength);
    }
    if let Some(s) = &env.sky {
        let (zenith, horizon) = match s.kind {
            SkyKind::Open => (p.zenith, p.horizon),
            SkyKind::Overcast => (Vec3::new(0.23, 0.26, 0.29), Vec3::new(0.52, 0.56, 0.59)),
            SkyKind::Vault => (Vec3::new(0.028, 0.061, 0.098), Vec3::new(0.23, 0.345, 0.381)),
        };
        p.zenith = s.zenith.map_or(zenith, Vec3::from);
        p.horizon = s.horizon.map_or(horizon, Vec3::from);
        p.water_sky = p.zenith;
        p.air = p.horizon;
    }
    p
}

impl Landscape {
    // Compact pipelines have no sky image.
    fn set_panorama(&mut self, r: &Renderer, image: Option<&image::RgbaImage>) {
        if let Some(full) = self.full.as_deref_mut() {
            let zone = full.zone_pipeline.as_ref().map(|(pipeline, _)| pipeline);
            full.panorama = Panorama::new(r, &full.sky, zone, image);
            if let Some((pipeline,_,sky)) = &mut full.zone_land {
                *sky = full.panorama.bind(r.device(), pipeline);
            }
            full.ground.take();
            full.ground_cut.take();
            full.zone_cut.take();
        }
    }

    pub(crate) fn set_environment(&mut self, r: &Renderer, terrain: Option<&TerrainData>) -> Result<()> {
        let env = terrain.and_then(|t| t.environment.as_ref());
        let had_panorama = |e: &Environment| e.sky.as_ref().is_some_and(|s| s.panorama.is_some());
        let mut env = env.cloned();
        if let Some(sky) = env.as_mut().and_then(|e| e.sky.as_mut())
            && let Some(file) = &sky.panorama
        {
            let load = || -> Result<image::RgbaImage> {
                let mut reader = image::ImageReader::open(file)
                    .with_context(|| format!("environment.sky.panorama {}", file.display()))?;
                reader.set_format(image::ImageFormat::Png);
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(r.device().limits().max_texture_dimension_2d);
                limits.max_image_height = limits.max_image_width;
                reader.limits(limits);
                let image = reader.decode()
                    .with_context(|| format!("environment.sky.panorama {}", file.display()))?.into_rgba8();
                ensure!(image.width() == image.height()*2, "expected 2:1 sky panorama");
                Ok(image)
            };
            match load() {
                Ok(image) => self.set_panorama(r, Some(&image)),
                Err(e) => {
                    eprintln!("Sky {}: {e:#}. Using the sky colours", file.display());
                    sky.panorama = None;
                }
            }
        }
        if !env.as_ref().is_some_and(had_panorama)
            && self.environment.as_ref().is_some_and(|p| had_panorama(&p.env))
        {
            self.set_panorama(r, None);
        }
        // Expand shorthand once. Keep the old smooth curve for unmodified plans.
        if let (Some(t), Some(e)) = (terrain, env.as_mut())
            && e.haze.is_none()
        {
            let colour = t.haze_colour.unwrap_or_else(|| palette(Palette::default(), e).horizon.to_array());
            e.haze = Some(vec![
                HazeStop { at: t.distances[0], colour, amount: 0. },
                HazeStop { at: t.distances[1], colour, amount: 1. },
            ]);
        }
        self.hours = env.as_ref().filter(|e| e.times.is_some() || !e.areas.is_empty() || e.motes.is_some())
            .map(|e| Hours {
                areas: vec![0.; e.areas.len()], motes: e.motes_at(&[]), whole: e.clone(),
                weights: Weights::DAY, at: None, seconds: 0.,
            });
        self.environment = env.map(|e| Prepared::new(e, &OFF));
        self.vfx.motes.clear();
        Ok(())
    }

    /// The zone's light at an hour: `dark` from 0, full day, to 1, night, and
    /// `evening` from 0, the morning's side, to 1. A zone without hours keeps its
    /// one light. The sun never turns, so nothing baked or kept is made again.
    pub fn set_hour(&mut self, dark: f32, evening: f32) {
        let Some(hours) = self.hours.as_mut() else { return };
        let weights = Weights::of(dark, evening);
        let shown = hours.weights.as_array();
        if weights.as_array().iter().zip(shown).all(|(a, b)| (a - b).abs() < 1. / 512.) { return; }
        hours.weights = weights;
        self.show_place();
    }

    /// The light and air of where the hero's feet stand, going over softly from the last
    /// place, and the motes round the eye. Once a frame.
    pub fn set_place(&mut self, at: Vec3, eye: Vec3, dt: f32) {
        self.vfx.motes.clear();
        let Some(hours) = self.hours.as_mut() else { return };
        hours.seconds += f64::from(dt.max(0.));
        if hours.walk(at, dt) {
            hours.motes = hours.whole.motes_at(&hours.areas);
            self.show_place();
        }
        if let Some(hours) = self.hours.as_ref().filter(|_| self.outdoor()) {
            mote_rows(&hours.motes, eye, hours.seconds, &mut self.vfx.motes);
        }
    }

    fn show_place(&mut self) {
        let Some(hours) = self.hours.as_ref() else { return };
        let env = hours.whole.at_place(hours.weights, &hours.areas);
        let shafts = shaft_factor(&hours.whole, &env);
        let mut prepared = Prepared::new(env, &OFF);
        prepared.sheets[1] = shafts;
        self.environment = Some(prepared);
    }

    /// What the zone's own lamps are multiplied by at the hour shown.
    pub(crate) fn lamps_by_hour(&self) -> f32 {
        self.environment.as_ref().and_then(|p| p.env.lamps).unwrap_or(1.)
    }

    pub(crate) fn outdoor(&self) -> bool {
        self.environment.is_some() && !self.inside_terrain && self.interior.is_none()
    }
}

pub(super) fn lighting(p: Palette, direction: Vec3, env: Option<&Environment>) -> (Palette, Vec3) {
    match env {
        Some(e) => (palette(p, e), e.sun.map_or(direction, |s| s.direction().into())),
        None => (p, direction),
    }
}

// The post chain also serves other stages. Scope the overrides to this draw,
// including editor replacements, so a previous plan cannot leak into the next.
pub(crate) fn post(e: &Environment, mut settings: Settings, mut ao: Option<Occlusion>)
    -> (Settings, Option<Occlusion>)
{
    if let Some(g) = e.grade {
        settings.exposure = g.exposure.exp2();
        settings.contrast = g.contrast;
        settings.saturation = g.saturation;
        settings.vignette = g.vignette;
    }
    if let Some(o) = e.occlusion {
        ao = (o.radius > 0. && o.reach > 0.).then_some(Occlusion {
            radius: o.radius, reach: o.reach, ..Default::default()
        });
    }
    (settings, ao)
}

pub(super) fn pack(prepared: &Prepared, eye: Vec3, vp: Mat4, far: f32, moving: Moving, out: &mut [f32]) {
    let e = &prepared.env;
    let scale = e.haze_open.map_or(1., |h| h.at(eye.y));
    let sky = e.sky.as_ref();
    out[0] = match sky.map(|s| s.kind).unwrap_or(SkyKind::Open) {
        SkyKind::Open => 1., SkyKind::Overcast => 2., SkyKind::Vault => 3.,
    };
    out[1] = far;
    out[2] = sky.is_some_and(|s| s.panorama.is_some()) as u8 as f32;
    out[3] = scale.recip();
    out[7] = e.air.is_some() as u8 as f32;
    out[AIR..MOVING].copy_from_slice(&prepared.lighting);
    pack_moving(e, moving, &mut out[MOVING..FLOATS]);
    let mut layers = 0;
    for (f, dst) in e.height_fog.iter().filter(|f| f.density > 0.).zip(out[LAYERS..BANKS].chunks_exact_mut(8)) {
        dst[..4].copy_from_slice(&[eye.y - f.floor, f.falloff.recip(), f.density / scale, 0.]);
        dst[4..7].copy_from_slice(&f.colour);
        layers += 1;
    }
    out[4] = layers as f32;
    let planes = crate::scene::frustum(vp);
    let mut count = 0;
    let mut nearest = f32::MAX;
    // Areas may bring more banks than one view has room for: the nearest are drawn.
    let mut banks: Vec<&Bank> = e.banks.iter().collect();
    if banks.len() > MAX_BANKS {
        let gap = |b: &Bank| ((eye - Vec3::from(b.centre)).abs() - Vec3::from(b.radii)).max(Vec3::ZERO).length_squared();
        banks.retain(|b| b.density > 0.);
        banks.sort_by(|a, b| gap(a).total_cmp(&gap(b)));
        banks.truncate(MAX_BANKS);
    }
    for b in banks {
        if b.density <= 0. { continue; }
        let centre = Vec3::from(b.centre);
        let [rx, ry, rz] = b.radii;
        let (s, c) = b.yaw.to_radians().sin_cos();
        // Project the ellipsoid onto each plane normal. A bank may straddle
        // the near plane, or contain the eye, even when its centre is behind us.
        if planes.iter().any(|p| {
            let support = Vec3::new(rx*(c*p.x+s*p.z), ry*p.y, rz*(c*p.z-s*p.x));
            p.dot(centre.extend(1.)) < -support.length()
        }) { continue; }
        let a = eye - centre;
        let slot = BANKS + count*16;
        let dst = &mut out[slot..slot+16];
        dst[..4].copy_from_slice(&[(c*a.x+s*a.z)/rx, a.y/ry, (c*a.z-s*a.x)/rz, b.density / scale]);
        dst[4..8].copy_from_slice(&[c/rx, s/rx, -s/rz, c/rz]);
        // A lower bound on distance lets nearby pixels skip distant banks.
        // The enclosing sphere of a long thin bank may contain the eye
        // while the bank itself is tens of metres away. Use its local box.
        let local = Vec3::new(c*a.x+s*a.z,a.y,c*a.z-s*a.x);
        let near = (local.abs()-Vec3::from(b.radii)).max(Vec3::ZERO).length();
        nearest = nearest.min(near);
        // A nearby bank subtending a large vertical angle can bend
        // roots along its tangents. Distant, low banks stay diffuse.
        let angular = (ry / near.max(0.01) - 0.16) / 0.18;
        let u = angular.clamp(0.,1.);
        dst[8..12].copy_from_slice(&[1./ry, b.edge*(2.-b.edge), near, u*u*(3.-2.*u)]);
        dst[12..15].copy_from_slice(&b.colour);
        count += 1;
    }
    out[5] = count as f32;
    if e.air.is_some() { out[AIR+10] = nearest; }
    let stops = e.haze.as_deref().unwrap_or_default();
    out[6] = stops.len() as f32;
    for (s, dst) in stops.iter().zip(out[STOPS..AIR].chunks_exact_mut(8)) {
        dst[..3].copy_from_slice(&s.colour);
        dst[3] = s.amount;
        dst[4] = s.at;
    }
}

// Clouds, grass, people and the painted sky: all zero, and one for the paint,
// where a plan says nothing of them.
/// Clouds over the open land, which has no `Environment`: how much of the sun one takes, how wide they
/// are and how fast they go over the hills (metres, east and south a second). PLACEHOLDER numbers.
const OPEN_CLOUDS: (f32, f32, [f64; 2]) = (0.34, 260., [4.6, 1.8]);
/// `frame` is where the middle of the ground's frame lies on the land.
pub(super) fn pack_open_clouds(frame: [f32; 2], seconds: f64, out: &mut [f32]) {
    let (take, size, drift) = OPEN_CLOUDS;
    let at: [f32; 2] = std::array::from_fn(|i| (drift[i] * seconds - f64::from(frame[i])) as f32);
    out[MOVING..MOVING + 4].copy_from_slice(&[take, size.recip(), at[0], at[1]]);
    // With a finer edge.
    out[MOVING + 11] = 1.;
}
fn pack_moving(e: &Environment, moving: Moving, out: &mut [f32]) {
    out.fill(0.);
    if let Some(c) = e.clouds.filter(|_| moving.clouds) {
        let drift = c.drift.map(|d| (f64::from(d) * moving.seconds) as f32);
        out[..4].copy_from_slice(&[c.take, c.size.recip(), drift[0], drift[1]]);
    }
    if let Some(g) = e.grass {
        let [far, shade] = if moving.lean { [0.;2] } else { [g.far, g.shade] };
        out[4..8].copy_from_slice(&[far, shade, g.from, g.to]);
    }
    if let Some(p) = e.people {
        let edge = if moving.lean { 0. } else { p.edge };
        out[8..11].copy_from_slice(&[p.sky, edge, p.in_sun]);
    }
    out[11] = (!moving.lean) as u8 as f32;
    let paint = e.sky.as_ref().and_then(|s| s.paint).unwrap_or([1.;3]);
    out[12..15].copy_from_slice(&paint);
}

#[cfg(all(test,target_os="linux"))]
mod pipelines;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn eye_height_scales_extinction_and_banks_rotate_and_cull() {
        let e: Environment = serde_json::from_value(json!({
            "sky":{"kind":"vault","panorama":"sky.png","lens":{"strength":0.6,"height":26}},
            "haze_open":{"from":0,"to":20,"scale":3},
            "height_fog":[{"floor":4,"density":0.04,"falloff":5,"colour":[0.3,0.4,0.5]}],
            "haze":[{"at":0,"colour":[0,0,0],"amount":0},{"at":100,"colour":[1,1,1],"amount":1}],
            "banks":[
                {"id":"behind","centre":[0,10,6],"radii":[2,1,3],"density":1,"edge":1,"colour":[1,0,0]},
                {"id":"inside","centre":[1,10,-1],"radii":[2,1,4],"yaw":90,"density":0.08,"edge":0.5,"colour":[0,1,0]}
            ]
        })).unwrap();
        let mut data = [0.; FLOATS];
        let eye = Vec3::Y*10.;
        let vp = Mat4::perspective_rh(1., 1., 0.1, 100.) * Mat4::look_to_rh(eye, -Vec3::Z, Vec3::Y);
        pack(&Prepared::new(e,&Disabled::default()), eye, vp, 100., Moving::default(), &mut data);
        assert_eq!(&data[..8], &[3., 100., 1., 0.5, 1., 1., 2., 0.]);
        assert_eq!(&data[LAYERS..LAYERS+4], &[6., 0.2, 0.02, 0.]);
        let local = Vec3::from_slice(&data[BANKS..]);
        assert!(local.abs_diff_eq(Vec3::new(0.5, 0., 0.25), 1e-6));
        assert_eq!(data[AIR+12],0.6);
        assert_eq!(data[AIR+13],26f32.to_radians());
        assert_eq!(data[BANKS+3], 0.04);
        assert_eq!(data[BANKS+9], 0.75);
        assert_eq!(data[STOPS+8+4], 100.);
    }

    // Does the Moor's plan of today, or a plan with no environment at all, look
    // the same at noon and at midnight as it did before the clock came?
    #[test]
    fn a_zone_without_hours_keeps_its_light() {
        let moor: Environment = serde_json::from_value(json!({
            "sun":{"bearing":236,"elevation":17,"colour":[1,0.83,0.6],"strength":2.55},
            "ambient":{"upper":[0.22,0.28,0.42],"lower":[0.16,0.15,0.18],"strength":1.2},
            "sky":{"kind":"vault","zenith":[0.02,0.03,0.06],"horizon":[0.22,0.23,0.27]},
            "haze":[{"at":0,"colour":[0.2,0.2,0.2],"amount":0},{"at":900,"colour":[0.3,0.3,0.3],"amount":1}],
            "height_fog":[{"floor":4,"density":0.04,"falloff":5,"colour":[0.3,0.4,0.5]}],
            "grade":{"exposure":-0.12,"contrast":1.26,"saturation":0.9,"vignette":0.4}
        })).unwrap();
        for env in [moor, Environment::default()] {
            assert!(env.times.is_none());
            let pack_of = |e: Environment| {
                let mut data = [0.;FLOATS];
                let prepared = Prepared::new(e, &Disabled::default());
                let moving = Moving { clouds: true, lean: false, seconds: 90. };
                pack(&prepared, Vec3::Y, Mat4::IDENTITY, 100., moving, &mut data);
                (data, prepared.env, prepared.sheets)
            };
            let before = pack_of(env.clone());
            for (dark, evening) in [(0., 0.), (1., 1.), (1., 0.), (0.5, 0.5)] {
                assert_eq!(pack_of(env.at(Weights::of(dark, evening))), before);
            }
            let p = Palette::default();
            assert_eq!(lighting(p, Vec3::Z, Some(&before.1)), lighting(p, Vec3::Z, Some(&env)));
            assert_eq!(before.0[MOVING], 0.);
            assert_eq!(before.2, [[1.;3];2]);
        }
    }

    #[test]
    fn daylight_switches_are_independent() {
        let e: Environment = serde_json::from_value(json!({
            "air":{"lit":[2,1,0],"shade":[0.1,0.2,0.3],"forward":0.6},
            "bounce":{"strength":1.5,"sky":1},
            "grade":{"curve":[0.04,0.16,0.42,0.74,0.93]}
        })).unwrap();
        for disabled in ["", "air", "soft", "bounce", "curve", "air,soft,bounce,curve"] {
            let p = Prepared::new(e.clone(),&Disabled::parse(disabled));
            assert_eq!(p.env.air.is_none(),disabled.contains("air"));
            assert_eq!(p.lighting[8]==0.,disabled.contains("soft"));
            assert_eq!(p.env.bounce.is_none(),disabled.contains("bounce"));
            assert_eq!(p.curve.is_none(),disabled.contains("curve"));
        }
    }

    #[test]
    fn daylight_shader_baseline() {
        let off = Disabled::parse("shader");
        assert!(off.air && off.soft && off.bounce && off.curve && off.shader);
        assert!(!off.mist && !off.banks);
        let w::ShaderSource::Wgsl(src) = super::super::shader().source else { unreachable!() };
        for source in [src, include_str!("../post.wgsl").into()] {
            let shader = off.specialize(source);
            assert!(shader.contains("const round2_lighting = false;"));
            let m = naga::front::wgsl::parse_str(&shader).unwrap_or_else(|e| panic!("{}",e.emit_to_string(&shader)));
            use naga::valid::{Validator, ValidationFlags, Capabilities};
            Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&m).unwrap();
        }
    }

    #[test]
    fn daylight_clear_foreground_excludes_long_thin_banks() {
        let env: Environment = serde_json::from_value(json!({
            "air":{"lit":[1,1,1],"shade":[0.1,0.2,0.3],"forward":0.4},
            "haze":[{"at":0,"colour":[0,0,0],"amount":0},
                    {"at":120,"colour":[0,0,0],"amount":0},
                    {"at":300,"colour":[1,1,1],"amount":1}],
            "banks":[{"id":"thin","centre":[0,0,-45],"radii":[55,12,13],
                      "density":0.04,"edge":0.5,"colour":[1,1,1]}]
        })).unwrap();
        let vp = Mat4::perspective_rh(1.,1.,0.1,300.);
        let mut data = [0.;FLOATS];
        pack(&Prepared::new(env,&Disabled::default()),Vec3::ZERO,vp,300.,Moving::default(),&mut data);
        assert_eq!(data[AIR+9],120.);
        assert_eq!(data[AIR+10],32.);
    }

    #[test]
    fn daylight_phase_and_optional_layers() {
        let e: Environment = serde_json::from_value(json!({
            "air":{"lit":[2,1,0],"shade":[0.1,0.2,0.3],"forward":0.6},
            "bounce":{"strength":1.5,"sky":1}
        })).unwrap();
        let mut data = [0.;FLOATS];
        pack(&Prepared::new(e,&Disabled::default()),Vec3::ZERO,Mat4::IDENTITY,100.,Moving::default(),&mut data);
        assert_eq!(data[7],1.);
        assert_eq!(&data[AIR..AIR+3],&[0.1,0.2,0.3]);
        assert_eq!(&data[AIR+4..AIR+8],&[2.,1.,0.,1.5]);
        let phase = |cosine: f32| (1.-data[AIR+3]*cosine).powf(-1.5);
        assert_eq!(phase(0.),1.);
        assert!(phase(-1.)<1. && phase(1.)>1.);
        assert!((phase(1.)/phase(-1.)-64.).abs()<0.001);
        pack(&Prepared::new(Environment::default(),&Disabled::default()),Vec3::ZERO,Mat4::IDENTITY,100.,Moving::default(),&mut data);
        assert_eq!(data[7],0.);
        assert_eq!(&data[AIR..MOVING],&[0.;16]);
        // No clouds, grass or people; one finer noise unused and the sky's own paint.
        assert_eq!(&data[MOVING..],&[0.,0.,0.,0., 0.,0.,0.,0., 0.,0.,0.,1., 1.,1.,1.,0.]);
    }

    #[test]
    fn daylight_forward_gain_is_bounded_and_continuous() {
        // air_phase in environment.wgsl, normalized across the sun.
        for step in 0..=95 {
            let g=step as f32/100.;
            let k=2.*g/(1.+g*g);
            let mut last=0.;
            for angle in -100..=100 {
                let cosine=angle as f32/100.;
                let phase=(1.-k*cosine).powf(-1.5);
                let excess=(phase-1.).max(0.);
                let gain=phase.min(1.)+excess/(1.+1.6*excess);
                assert!(gain>=last && gain<=1.625);
                if angle==0 || step==0 {assert_eq!(gain,1.);}
                last=gain;
            }
        }
    }

    #[test]
    fn sun_fill_and_grade_affect_only_the_authored_view() {
        let mut e: Environment = serde_json::from_value(json!({
            "sun":{"bearing":180,"elevation":90,"colour":[1,0.5,0],"strength":2},
            "ambient":{"upper":[1,1,1],"lower":[0.5,0,0],"strength":0.5},
            "sky":{"kind":"vault"},
            "grade":{"exposure":-1,"saturation":0,"contrast":2,"vignette":0.5},
            "occlusion":{"radius":0.6,"reach":80}
        })).unwrap();
        let p = Palette::default();
        assert_eq!(lighting(p, Vec3::Z, None), (p, Vec3::Z));
        let (p, key) = lighting(p, Vec3::Z, Some(&e));
        assert_eq!(key, Vec3::Y);
        assert!(super::super::cascade_matrix(Vec3::ZERO, key, 24.).0.is_finite());
        assert_eq!(p.ground_fill, p.model_fill);
        assert_eq!(p.model_fill.below, Vec3::X*0.25);
        assert_eq!(p.ground_sun, Vec3::new(2.,1.,0.));
        assert_eq!(p.ground_sun, p.model_sun);
        assert_eq!(p.zenith, p.water_sky);
        let (s, ao) = post(&e, Settings::default(), None);
        assert_eq!([s.exposure,s.saturation,s.contrast,s.vignette], [0.5,0.,2.,0.5]);
        assert_eq!(ao, Some(Occlusion::default()));
        e.occlusion.as_mut().unwrap().reach = 0.;
        assert!(post(&e, s, ao).1.is_none());
    }

    #[test]
    fn plan_relative_panorama_and_outdoor_lamps() -> Result<()> {
        use gw_assets::blockout::Plan;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sky.png");
        let p: Plan = serde_json::from_value(json!({
            "version":1, "unit":1, "palette":{"peat":[0.2,0.1,0.1]},
            "terrain":{"materials":["peat"],"file":"unused.ground"},
            "environment":{"sky":{"kind":"vault","panorama":"sky.png"}},
            "models":{"post":{"path":"post.glb","solid":false,"lights":[
                {"at":[0,2,0],"colour":[1,0.5,0.25],"strength":4,"reach":6}]}},
            "lights":{"fire":{"colour":[1,0,0],"strength":3,"reach":4}},
            "steps":[{"op":"mark","kind":"model:post","at":[-2,0,-1]},
                     {"op":"mark","kind":"light:fire","at":[-1,1,-1]}]
        }))?;
        let ground = include_bytes!("../../../../crates/assets/tests/data/ground-sample-v1.ground");
        let load = || p.build_with_ground(dir.path(), Some(ground));
        assert!(load().is_err());
        image::RgbaImage::new(3, 2).save(&path)?;
        assert!(load().unwrap_err().contains("2:1"));
        image::RgbaImage::new(4, 2).save(&path)?;
        let level = load().map_err(anyhow::Error::msg)?;
        let env = level.terrain.as_ref().unwrap().environment.as_ref().unwrap();
        assert_eq!(env.sky.as_ref().unwrap().panorama.as_ref(), Some(&path));
        let lights = crate::desktop::level::Lighting::load(&p, &level);
        assert_eq!(lights.lamps.len(), 2);
        assert_eq!(lights.lamps[0].at, Vec3::new(-2.,2.,-1.));
        assert_eq!(lights.lamps[0].color, Vec3::new(4.,2.,1.));
        assert_eq!(lights.lamps[1].at, Vec3::new(-1.,1.,-1.));
        Ok(())
    }

    #[test]
    fn outdoor_shader_and_camera_layout_agree() {
        let w::ShaderSource::Wgsl(src) = super::super::shader().source else { unreachable!() };
        let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
        use naga::valid::{Validator, ValidationFlags, Capabilities};
        let info = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&src)));
        let (_, cam) = module.global_variables.iter().find(|(_,v)| v.name.as_deref()==Some("cam")).unwrap();
        let naga::TypeInner::Struct { members, span } = &module.types[cam.ty].inner else { unreachable!() };
        assert_eq!(*span as usize, super::super::UNIFORMS*4);
        assert_eq!(members.iter().find(|m| m.name.as_deref()==Some("outdoor")).unwrap().offset as usize,
                   super::super::OUTDOOR_AT*4);
        for name in ["fs_sky", "fs_effect_alpha", "fs_effect_add"] {
            let idx = module.entry_points.iter().position(|ep| ep.name==name).unwrap();
            let mut bindings: Vec<_> = module.global_variables.iter().filter_map(|(id, v)| {
                let b = v.binding.as_ref()?;
                (b.group==0 && !info.get_entry_point(idx)[id].is_empty()).then_some(b.binding)
            }).collect();
            bindings.sort_unstable();
            assert_eq!(bindings, [0,14], "{name}");
        }
        for name in ["fs", "fs_zone", "fs_sky", "compact_ground"] {
            let idx = module.entry_points.iter().position(|ep| ep.name==name).unwrap();
            let mut bindings: Vec<_> = module.global_variables.iter().filter_map(|(id, v)| {
                let b = v.binding.as_ref()?;
                (b.group==1 && !info.get_entry_point(idx)[id].is_empty()).then_some(b.binding)
            }).collect();
            bindings.sort_unstable();
            assert_eq!(bindings, [0,1], "{name}");
        }
    }
}
