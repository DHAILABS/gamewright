//! The indexed HDR renderer's portable pose, camera and illumination inputs.
//! Store one History per viewport. Advance it only for submitted frames.
use glam::{Mat4, Vec3};
pub const BONES: usize = 96;
const SPAN: usize = 20 + BONES * 16;
pub const HISTORY_VALID: usize = 2 * SPAN + 25;
pub const PROBES: usize = 8;
pub const FLOATS: usize = SPAN * 2 + 236 + 7 * 4 + PROBES * 28;
/// Diffuse irradiance in +X,-X,+Y,-Y,+Z,-Z order. A zero radius disables a probe.
#[derive(Default, Clone, Copy, Debug)]
pub struct Irradiance {
    pub center: Vec3,
    pub radius: f32,
    pub faces: [Vec3; 6],
}
/// Diagnostic outputs bypass tone mapping, bloom and motion blur.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum View {
    #[default]
    Shaded,
    Motion,
    Depth,
    Reaction,
    Diffusion,
    PlanarReflection,
    LinearColor,
    Bloom,
    /// Distinct colours for the visible skinned palettes in this submission.
    /// Zero is an unbound surface. IDs may change with LOD or binding order.
    RigIds,
}
/// Linear HDR lighting, expressed in world metres. The light matrix on
/// Frame should point along the opposite of toward_sun.
#[derive(Clone, Copy, Debug)]
pub struct Environment {
    pub toward_sun: Vec3,
    pub sunlight: Vec3,
    pub sky: Vec3,
    pub fog_density: f32,
    pub fog_falloff: f32,
    pub cloud_cover: f32,
    pub wind: [f32; 2],
    pub water_level: f32,
    pub underwater: bool,
    pub underwater_absorption: Vec3,
    pub exposure_ev: f32,
    pub shutter_seconds: f32,
    pub bloom: f32,
    pub vignette: f32,
    pub probes: [Irradiance; PROBES],
    pub view: View,
    /// Maximum length of a screen-space contact shadow in metres.
    pub contact_length: f32,
    /// Approximate red-channel skin diffusion radius in metres.
    pub skin_radius: f32,
}
impl Default for Environment {
    fn default() -> Self {
        Self {
            toward_sun: Vec3::new(0.24, 1., 0.4).normalize(),
            sunlight: Vec3::ONE,
            sky: Vec3::new(0.12, 0.28, 0.46),
            fog_density: 0.,
            fog_falloff: 0.17,
            cloud_cover: 0.,
            wind: [0.8, 0.3],
            water_level: 0.,
            underwater: false,
            underwater_absorption: Vec3::new(0.43, 0.105, 0.052),
            exposure_ev: 0.,
            shutter_seconds: 0.0075,
            bloom: 0.52,
            vignette: 0.,
            probes: [Irradiance::default(); PROBES],
            view: View::Shaded,
            contact_length: 0.,
            skin_radius: 0.005,
        }
    }
}
impl Environment {
    fn pack(&self, data: &mut Vec<f32>) {
        let sun = self.toward_sun.try_normalize().unwrap_or(Vec3::Y);
        data.extend(sun.extend(self.fog_density.max(0.)).to_array());
        data.extend(
            self.sunlight
                .max(Vec3::ZERO)
                .extend(self.fog_falloff.max(0.))
                .to_array(),
        );
        data.extend(
            self.sky
                .max(Vec3::ZERO)
                .extend(self.cloud_cover.clamp(0., 1.))
                .to_array(),
        );
        data.extend([
            self.wind[0],
            self.wind[1],
            self.water_level,
            self.underwater as u32 as f32,
        ]);
        data.extend(
            self.underwater_absorption
                .max(Vec3::ZERO)
                .extend(0.)
                .to_array(),
        );
        data.extend([
            self.exposure_ev.clamp(-16., 16.),
            self.shutter_seconds.clamp(0., 1.),
            self.bloom.max(0.),
            self.vignette.clamp(0., 1.),
        ]);
        let count = self
            .probes
            .iter()
            .rposition(|p| p.radius > 0.)
            .map_or(0, |i| i + 1);
        data.extend([
            count as f32,
            self.view as u32 as f32,
            self.contact_length.clamp(0., 2.),
            self.skin_radius.clamp(0., 0.1),
        ]);
        for probe in &self.probes {
            data.extend(probe.center.extend(probe.radius).to_array());
            for face in probe.faces {
                data.extend(face.extend(0.).to_array());
            }
        }
    }
}
pub struct Frame {
    pub environment: Environment,
    pub view: Mat4,
    pub projection: Mat4,
    pub light_view_projection: Mat4,
    pub joints: [Mat4; BONES],
    pub actor: Vec3,
    pub speed: f32,
    pub time: f32,
    pub rain: f32,
    pub snow: f32,
    pub focus: f32,
    pub aperture: f32,
    pub parameters: [f32; 4],
    /// Centre, scattering radius, linear RGB and intensity.
    pub lamps: [[f32; 8]; 16],
    /// X, Z, heading, deposition time.
    pub tracks: [[f32; 4]; 16],
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            environment: Environment::default(),
            view: Mat4::IDENTITY,
            projection: Mat4::IDENTITY,
            light_view_projection: Mat4::IDENTITY,
            joints: [Mat4::IDENTITY; BONES],
            actor: Vec3::ZERO,
            speed: 0.,
            time: 0.,
            rain: 0.,
            snow: 0.,
            focus: 3.,
            aperture: 0.,
            parameters: [0.; 4],
            lamps: [[0.; 8]; 16],
            tracks: [[0., 0., 0., -100.]; 16],
        }
    }
}
impl Frame {
    /// Thin-lens perspective. Distances are metres except the focal length
    /// and sensor height. Return false without mutating the frame on bad input.
    pub fn set_lens(
        &mut self,
        focal_mm: f32,
        sensor_height_mm: f32,
        f_number: f32,
        focus_m: f32,
        aspect: f32,
        clip: [f32; 2],
    ) -> bool {
        let focal = focal_mm * 0.001;
        let sensor = sensor_height_mm * 0.001;
        if ![focal, sensor, f_number, focus_m, aspect, clip[0], clip[1]]
            .iter()
            .all(|v| v.is_finite() && *v > 0.)
            || focus_m <= focal
            || clip[0] >= clip[1]
        {
            return false;
        }
        let fov = 2. * (sensor / (2. * focal)).atan();
        if !(0.001..3.14).contains(&fov) {
            return false;
        }
        let matrix = Mat4::perspective_lh(fov, aspect, clip[0], clip[1]);
        let radius = focal * focal / (2. * f_number * (focus_m - focal) * sensor);
        if !matrix.is_finite() || !radius.is_finite() {
            return false;
        }
        self.projection = matrix;
        self.aperture = radius;
        self.focus = focus_m;
        true
    }
}
#[derive(Default)]
pub struct History {
    pose: Vec<f32>,
    actor: Vec3,
    view_id: u32,
    size: [u32; 2],
    sample: usize,
}
impl History {
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// Changing the view ID, resizing or seeking invalidates the temporal sample.
    pub fn encode(&mut self, f: &Frame, view_id: u32, size: [u32; 2]) -> Vec<f32> {
        let dt = f.time - self.pose.get(19).copied().unwrap_or(f.time);
        let valid = self.view_id == view_id && self.size == size && dt > 0. && dt < 0.13;
        let mut projection = f.projection;
        if valid {
            let j = self.sample % 8;
            projection.z_axis.x += ([0., -0.5, 0.5, -0.75, 0.25, -0.25, 0.75, -0.875][j]
                + 0.109375)
                / size[0].max(1) as f32;
            projection.z_axis.y +=
                [-0.33, 0.33, -0.78, -0.11, 0.56, -0.56, 0.11, 0.78][j] / size[1].max(1) as f32;
        }
        let camera = f.view.inverse();
        let mut data = Vec::with_capacity(FLOATS);
        data.extend((projection * f.view).to_cols_array());
        data.extend(camera.w_axis.truncate().extend(f.time).to_array());
        for joint in &f.joints {
            data.extend(joint.to_cols_array());
        }
        if valid {
            data.extend_from_slice(&self.pose);
        } else {
            data.extend_from_within(..SPAN);
        }
        self.pose.clear();
        self.pose.extend_from_slice(&data[..SPAN]);
        self.view_id = view_id;
        self.size = size;
        self.sample = self.sample.wrapping_add(1);
        data.extend(f.light_view_projection.to_cols_array());
        data.extend(camera.x_axis.to_array());
        data.extend(camera.y_axis.to_array());
        data.extend([
            dt,
            valid as u32 as f32,
            f.rain.clamp(0., 1.),
            f.snow.clamp(0., 1.),
        ]);
        data.extend(f.parameters);
        data.extend(f.actor.extend(f.speed).to_array());
        data.extend([
            f.focus,
            f.aperture,
            1. / projection.x_axis.x,
            1. / projection.y_axis.y,
        ]);
        data.extend(
            if valid { self.actor } else { f.actor }
                .extend(0.)
                .to_array(),
        );
        self.actor = f.actor;
        for lamp in &f.lamps {
            data.extend(lamp);
        }
        for track in &f.tracks {
            data.extend(track);
        }
        f.environment.pack(&mut data);
        debug_assert_eq!(data.len(), FLOATS);
        data
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lens_and_environment_layout() {
        let mut f = Frame::default();
        assert!(f.set_lens(50., 24., 2., 2., 1.5, [0.01, 200.]));
        let wide = f.aperture;
        assert!((f.projection.y_axis.y - 100. / 24.).abs() < 1e-5);
        assert!(f.set_lens(50., 24., 4., 2., 1.5, [0.01, 200.]));
        assert_eq!(wide * 0.5, f.aperture);
        assert!(!f.set_lens(50., 24., 0., 2., 1.5, [0.01, 200.]));
        assert_eq!(wide * 0.5, f.aperture);
        f.environment.probes[7].radius = 1.;
        f.environment.probes[7].faces[5] = Vec3::Z;
        let data = History::default().encode(&f, 0, [1280, 720]);
        assert_eq!(data[FLOATS - 2], 1.);
        assert_eq!(data[FLOATS - 28 * 8 - 4], 8.);
        assert!(FLOATS * 4 <= 16384);
    }
    #[test]
    fn velocity_includes_skin_and_resets_on_discontinuities() {
        let mut h = History::default();
        let mut f = Frame::default();
        let first = h.encode(&f, 1, [1280, 720]);
        assert_eq!(first.len(), FLOATS);
        f.time = 0.016;
        f.joints[3] = Mat4::from_translation(Vec3::Y);
        let second = h.encode(&f, 1, [1280, 720]);
        assert_eq!(second[SPAN..SPAN * 2], first[..SPAN]);
        assert_ne!(second[20..SPAN], first[20..SPAN]);
        for (id, t, w) in [
            (2, 0.032, 1280),
            (2, 0.048, 640),
            (2, 1., 640),
            (2, 0.5, 640),
        ] {
            f.time = t;
            let line = h.encode(&f, id, [w, 720]);
            assert_eq!(line[..SPAN], line[SPAN..SPAN * 2]);
            assert_eq!(line[2 * SPAN + 25], 0.);
        }
    }
}
