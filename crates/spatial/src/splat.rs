//! Oriented 3D Gaussians. Input colors are linear RGB. Project on the CPU,
//! then draw one six-vertex instance per visible ellipse back to front.
use glam::{Mat3, Mat4, Quat, Vec2, Vec3, Vec4, vec2, vec3, vec4};
pub const SHADER: &str = include_str!("splat.wgsl");
pub const MAX_POINTS: usize = 2_000_000;

#[derive(Clone, Copy, Debug)]
pub struct Gaussian {
    pub center: Vec3,
    pub sigma: Vec3,
    pub rotation: Quat,
    pub rgb: Vec3,
    pub opacity: f32,
}
fn srgb(x: f32) -> f32 {
    if x < 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
fn encode(x: f32) -> f32 {
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    }
}
fn floats(b: &[u8]) -> f32 {
    f32::from_le_bytes(b[..4].try_into().unwrap())
}
impl Gaussian {
    fn checked(mut self) -> Result<Self, &'static str> {
        if !self.center.is_finite()
            || !self.sigma.is_finite()
            || self.sigma.min_element() <= 0.
            || !self.rgb.is_finite()
            || !(0. ..=1.).contains(&self.opacity)
            || !self.rotation.length_squared().is_finite()
            || self.rotation.length_squared() < 1e-14
        {
            return Err("invalid Gaussian position, axes, color, opacity or rotation");
        }
        self.rotation = self.rotation.normalize();
        Ok(self)
    }
}
/// Little-endian 32-byte .splat records (XYZ, positive scales, sRGB A, packed WXYZ).
pub fn load_splat(bytes: &[u8]) -> Result<Vec<Gaussian>, &'static str> {
    if bytes.is_empty() || bytes.len() % 32 != 0 || bytes.len() / 32 > MAX_POINTS {
        return Err("invalid .splat length");
    }
    bytes
        .chunks_exact(32)
        .map(|b| {
            let color = |i: usize| srgb(b[i] as f32 / 255.);
            let r = |i: usize| (b[i] as f32 - 128.) / 128.;
            Gaussian {
                center: vec3(floats(b), floats(&b[4..]), floats(&b[8..])),
                sigma: vec3(floats(&b[12..]), floats(&b[16..]), floats(&b[20..])),
                rgb: vec3(color(24), color(25), color(26)),
                opacity: b[27] as f32 / 255.,
                rotation: Quat::from_xyzw(r(29), r(30), r(31), r(28)),
            }
            .checked()
        })
        .collect()
}
pub fn to_splat(points: &[Gaussian]) -> Result<Vec<u8>, &'static str> {
    if points.is_empty() || points.len() > MAX_POINTS {
        return Err("invalid point count");
    }
    let mut bytes = Vec::with_capacity(points.len() * 32);
    for g in points {
        let g = g.checked()?;
        for x in g.center.to_array().into_iter().chain(g.sigma.to_array()) {
            bytes.extend(x.to_le_bytes());
        }
        for x in g.rgb.to_array() {
            bytes.push((255. * encode(x)).round() as u8);
        }
        bytes.push((255. * g.opacity).round() as u8);
        let [x, y, z, w] = g.rotation.to_array();
        for v in [w, x, y, z] {
            bytes.push((128. + 128. * v).round() as u8);
        }
    }
    Ok(bytes)
}

/// Graphdeco binary little-endian PLY with one float32 vertex table.
/// Higher-order spherical harmonics are skipped. The DC coefficients supply color.
pub fn load_ply(bytes: &[u8]) -> Result<Vec<Gaussian>, &'static str> {
    if !(bytes.starts_with(b"ply\n") || bytes.starts_with(b"ply\r\n")) {
        return Err("bad PLY magic");
    }
    let mut count = None;
    let mut names = Vec::new();
    let mut off = if bytes.starts_with(b"ply\n") { 4 } else { 5 };
    let header = &bytes[..bytes.len().min(65536)];
    loop {
        let n = header[off..]
            .iter()
            .position(|x| *x == b'\n')
            .ok_or("unterminated PLY header")?;
        let line = std::str::from_utf8(&header[off..off + n])
            .map_err(|_| "invalid PLY header")?
            .trim();
        off += n + 1;
        let fields = line.split_ascii_whitespace().collect::<Vec<_>>();
        match fields.as_slice() {
            ["format", "binary_little_endian", "1.0"] if count.is_none() => {
                names.push("#format");
            }
            ["comment" | "obj_info", ..] => {}
            ["element", "vertex", size] if count.is_none() && names.as_slice() == ["#format"] => {
                count = Some(size.parse::<usize>().map_err(|_| "bad PLY count")?);
                names.clear();
            }
            ["property", "float" | "float32", name]
                if count.is_some() && names.len() < 256 && !names.contains(name) =>
            {
                names.push(*name)
            }
            ["end_header"] => break,
            _ => return Err("expected binary little endian PLY with one float32 vertex element"),
        }
    }
    let count = count.ok_or("no PLY vertices")?;
    let stride = names.len() * 4;
    if !(1..=MAX_POINTS).contains(&count) || stride == 0 || bytes.len() - off != stride * count {
        return Err("invalid PLY vertex data length");
    }
    let mut slots = [0; 14];
    for (slot, name) in slots.iter_mut().zip([
        "x", "y", "z", "scale_0", "scale_1", "scale_2", "rot_0", "rot_1", "rot_2", "rot_3",
        "opacity", "f_dc_0", "f_dc_1", "f_dc_2",
    ]) {
        *slot = 4 * names
            .iter()
            .position(|s| *s == name)
            .ok_or("missing Gaussian PLY field")?;
    }
    bytes[off..]
        .chunks_exact(stride)
        .map(|row| {
            let a = slots.map(|i| floats(&row[i..]));
            if !a.iter().all(|v| v.is_finite()) {
                return Err("non-finite Gaussian PLY field");
            }
            let color = |i: usize| srgb((0.5 + 0.2820948 * a[i]).clamp(0., 1.));
            Gaussian {
                center: vec3(a[0], a[1], a[2]),
                sigma: vec3(a[3].exp(), a[4].exp(), a[5].exp()),
                rotation: Quat::from_xyzw(a[7], a[8], a[9], a[6]),
                opacity: 1. / (1. + (-a[10]).exp()),
                rgb: vec3(color(11), color(12), color(13)),
            }
            .checked()
        })
        .collect()
}

/// NDC center and alpha, two projected one-sigma axes, linear radiance.
#[derive(Default)]
pub struct Projected {
    pub instances: Vec<[f32; 12]>,
    /// The instances as they come, and which goes where: small keys sort faster than whole rows.
    found: Vec<[f32; 12]>,
    order: Vec<u64>,
}
impl Projected {
    pub fn update(&mut self, points: &[Gaussian], vp: Mat4, size: [u32; 2], clip: Option<Vec4>) {
        self.instances.clear();
        self.found.clear();
        self.order.clear();
        if size.contains(&0) {
            return;
        }
        let pixel = vec2(2. / size[0] as f32, 2. / size[1] as f32);
        let r = vp.transpose();
        // Cull against the 3D frustum before linearizing projection. A nearly
        // side-on, off-screen ellipsoid otherwise projects to a huge ellipse.
        let planes = [
            r.w_axis + r.x_axis,
            r.w_axis - r.x_axis,
            r.w_axis + r.y_axis,
            r.w_axis - r.y_axis,
        ]
        .map(|p| p / p.truncate().length());
        for g in points {
            let p = g.center.extend(1.);
            if clip.is_some_and(|plane| plane.dot(p) < 0.) {
                continue;
            }
            let h = vp * p;
            if h.w <= 1e-5 || h.z < 0. || h.z > h.w || g.opacity < 1. / 255. {
                continue;
            }
            let extent = g.sigma.max_element() * 3.;
            if planes.iter().any(|plane| plane.dot(p) < -extent) {
                continue;
            }
            let c = h.truncate() / h.w;
            // Jacobian of clip.xy / clip.w composed with R * diag(scale).
            let jac = |row: Vec4, v: f32| (row - r.w_axis * v).truncate() / h.w;
            let rot = Mat3::from_quat(g.rotation).transpose();
            // Far beside the picture the linear projection stretches without bound, back over
            // the picture. There the shape is that at the picture's edge.
            let x = (rot * jac(r.x_axis, c.x.clamp(-1.25, 1.25))) * g.sigma;
            let y = (rot * jac(r.y_axis, c.y.clamp(-1.25, 1.25))) * g.sigma;
            let cov = vec2(x.length_squared(), y.length_squared());
            let xy = x.dot(y);
            let blur = cov + pixel * pixel * 0.25;
            let bounds = vec2(blur.x.sqrt(), blur.y.sqrt());
            if !bounds.is_finite() || (c.truncate().abs() - 3. * bounds).cmpgt(Vec2::ONE).any() {
                continue;
            }
            // Cholesky factor of the 2x2 screen covariance, including a half-pixel filter.
            let skew = xy / bounds.x;
            let height = (blur.y - skew * skew).max(0.).sqrt();
            let energy =
                ((cov.x * cov.y - xy * xy).max(0.) / (blur.x * blur.y - xy * xy).max(1e-30)).sqrt();
            let alpha = g.opacity * energy.min(1.);
            if alpha < 1. / 255. || !alpha.is_finite() || height <= 0. {
                continue;
            }
            let mut row = [0.; 12];
            row[..4].copy_from_slice(&c.extend(alpha).to_array());
            row[4..8].copy_from_slice(&vec4(bounds.x, skew, 0., height).to_array());
            row[8..].copy_from_slice(&g.rgb.extend(0.).to_array());
            // The furthest first, and of two as far the one that came first. No depth here is below 0.
            self.order.push(u64::from(!c.z.abs().to_bits()) << 32 | self.found.len() as u64);
            self.found.push(row);
        }
        self.order.sort_unstable();
        self.instances.extend(self.order.iter().map(|&key| self.found[key as u32 as usize]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn point(z: f32) -> Gaussian {
        Gaussian {
            center: Vec3::Z * z,
            rotation: Quat::from_rotation_z(0.72),
            sigma: vec3(0.16, 0.03, 0.075),
            rgb: vec3(0.22, 0.02, 0.9),
            opacity: 0.84,
        }
    }
    #[test]
    fn splat_round_trip() {
        let g = point(3.);
        let mut data = to_splat(&[g]).unwrap();
        assert_eq!(data.len(), 32);
        let p = load_splat(&data).unwrap()[0];
        assert_eq!(p.center, g.center);
        assert_eq!(p.sigma, g.sigma);
        assert!((p.opacity - g.opacity).abs() < 0.004);
        assert!(p.rgb.distance(g.rgb) < 0.01);
        assert!(p.rotation.dot(g.rotation) > 0.999);
        assert!(load_splat(&data[1..]).is_err());
        data[28..].fill(128);
        assert!(load_splat(&data).is_err());
        assert!(load_splat(&[]).is_err());
    }
    #[test]
    fn ply_orders_properties_and_converts_log_scales() {
        let mut b = String::from("ply\nformat binary_little_endian 1.0\nelement vertex 1\n");
        for field in "x z y rot_1 rot_2 rot_0 rot_3 f_dc_1 f_dc_2 f_dc_0 f_rest_0 scale_1 scale_0 scale_2 opacity".split_whitespace(){
        b+=&format!("property float {field}\n");
    }
        b += "end_header\n";
        let mut bytes = b.into_bytes();
        for f in [
            1_f32,
            3.,
            2.,
            0.,
            0.,
            1.,
            0.,
            0.,
            0.,
            0.,
            0.,
            0.,
            2_f32.ln(),
            0.,
            0.,
        ] {
            bytes.extend(f.to_le_bytes());
        }
        let g = load_ply(&bytes).unwrap()[0];
        assert_eq!(g.center, vec3(1., 2., 3.));
        assert_eq!(g.sigma, vec3(2., 1., 1.));
        assert_eq!(g.rotation, Quat::IDENTITY);
        assert_eq!(g.opacity, 0.5);
        assert!((g.rgb.x - 0.21404).abs() < 1e-4);
        bytes.pop();
        assert!(load_ply(&bytes).is_err());
        assert!(load_ply(b"ply\nformat ascii 1.0\nend_header\n").is_err());
    }
    #[test]
    fn projection_clips_sorts_and_preserves_ellipses() {
        let mat = Mat4::perspective_lh(1., 1., 0.07, 120.);
        let mut frame = Projected::default();
        let mut side = point(0.071);
        side.center.x = 3.;
        frame.update(
            &[point(2.), point(-1.), point(5.), point(0.95), side],
            mat,
            [512, 512],
            None,
        );
        assert_eq!(frame.instances.len(), 3);
        let a = &frame.instances;
        assert!(a[0][2] > a[1][2] && a[1][2] > a[2][2]);
        assert!(a[1][5].abs() > 0.03 && a[1][4] > a[1][7]);
        frame.update(
            &[point(2.), point(5.)],
            mat,
            [512, 512],
            Some(vec4(0., 0., 1., -3.)),
        );
        assert_eq!(frame.instances.len(), 1);
    }
}
