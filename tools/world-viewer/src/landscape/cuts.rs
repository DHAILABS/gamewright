//! Screen-window and roof cuts for seeing a character inside buildings.
use glam::{Mat4, Vec3};

pub(crate) const FLOATS: usize = 20;

/// Opens what stands between the camera and the hero, in a circle on the screen round
/// the hero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Window {
    /// Radius of the opening, as a share of the frame's height. Default 0.45.
    pub outer: f32,
    /// Width of its soft edge, as a share of the frame's height. Default 0.15.
    pub soft: f32,
    /// Geometry this close in front of the hero, in metres, is kept. Default 0.4.
    pub keep_m: f32,
    /// What is lower than this above the hero's feet, in metres, is kept: the foot of a
    /// cut wall stays standing and hides what lies outside the room. 0 cuts walls to the
    /// floor and below. Default 0.3.
    pub keep_below_m: f32,
    /// 0 to 1: how far the cut has grown in. The game ramps it as the camera pulls back
    /// (it decides when to cut; close in it sets nothing). Default 1.
    pub amount: f32,
}
impl Default for Window {
    fn default() -> Self {
        Self {
            outer: 0.45,
            soft: 0.15,
            keep_m: 0.4,
            keep_below_m: 0.3,
            amount: 1.,
        }
    }
}
impl Window {
    pub(crate) fn clean(self) -> Self {
        let d = Self::default();
        let outer = safe(self.outer, 0., 4., d.outer);
        Self {
            outer,
            soft: safe(self.soft, 0., 4., d.soft).min(outer),
            keep_m: safe(self.keep_m, 0., 64., d.keep_m),
            keep_below_m: safe(self.keep_below_m, 0., 64., d.keep_below_m),
            amount: safe(self.amount, 0., 1., d.amount),
        }
    }
}

/// Removes what is above the hero's head round the hero: roofs and upper floors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoofCut {
    /// Radius of the upright cylinder round the hero, metres. Default 7.
    pub radius: f32,
    /// Width of its soft edge, metres. Default 2.5.
    pub soft: f32,
    /// Height above the hero's feet from which things are removed, metres. Default 2.4.
    pub from_m: f32,
    /// How far behind the hero, measured from the camera, the cut still applies. Default 7.
    pub past_m: f32,
    /// 0 to 1: how far the cut has grown in, as for `Window`. Default 1.
    pub amount: f32,
}
impl Default for RoofCut {
    fn default() -> Self {
        Self {
            radius: 7.,
            soft: 2.5,
            from_m: 2.4,
            past_m: 7.,
            amount: 1.,
        }
    }
}
impl RoofCut {
    pub(crate) fn clean(self) -> Self {
        let d = Self::default();
        let radius = safe(self.radius, 0., 256., d.radius);
        Self {
            radius,
            soft: safe(self.soft, 0., 256., d.soft).min(radius),
            from_m: safe(self.from_m, 0., 128., d.from_m),
            past_m: safe(self.past_m, 0., 256., d.past_m),
            amount: safe(self.amount, 0., 1., d.amount),
        }
    }
}

fn safe(v: f32, low: f32, high: f32, or: f32) -> f32 {
    if v.is_finite() { v.clamp(low, high) } else { or }
}

pub(crate) fn uniforms(
    window: Option<Window>,
    roof_cut: Option<RoofCut>,
    player: Vec3,
    sight: super::Sight,
    vp: Mat4,
    frame: [u32; 2],
    display: [u32; 2],
) -> [f32; FLOATS] {
    if window.is_none() && roof_cut.is_none() {
        return [0.; FLOATS];
    }
    let Some(dir) = sight.forward.try_normalize() else {
        return [0.; FLOATS];
    };
    if !player.is_finite() || !sight.eye.is_finite() {
        return [0.; FLOATS];
    }
    let focus = player + Vec3::Y;
    let hero_depth = (focus - sight.eye).dot(dir);
    let mut out = [0.; FLOATS];
    let mut active = false;

    if let Some(w) = window.map(Window::clean).filter(|w| w.amount > 0. && w.outer > 0.) {
        let clip = vp * focus.extend(1.);
        if clip.w > 1e-4 && hero_depth > w.keep_m {
            let [rw, rh] = frame.map(|v| v.max(1) as f32);
            let [tw, th] = display.map(|v| v.max(1) as f32);
            let ndc = clip.truncate() / clip.w;
            out[4] = (ndc.x * 0.5 + 0.5) * rw;
            out[5] = (0.5 - ndc.y * 0.5) * rh;
            out[6] = tw / (rw * th);
            out[7] = 1. / rh;
            out[8] = w.outer;
            out[9] = w.soft;
            out[10] = hero_depth - w.keep_m;
            out[11] = w.amount;
            // The height under which the window keeps everything: none at 0.
            out[16] = if w.keep_below_m > 0. { player.y + w.keep_below_m } else { -1e30 };
            active = true;
        }
    }
    if let Some(rc) = roof_cut.map(RoofCut::clean).filter(|r| r.amount > 0. && r.radius > 0.)
        && hero_depth + rc.past_m > 0.
    {
        out[3] = hero_depth + rc.past_m;
        out[12] = rc.radius;
        out[13] = rc.soft;
        out[14] = player.y + rc.from_m;
        out[15] = rc.amount;
        active = true;
    }
    if !active {
        return [0.; FLOATS];
    }
    out[0] = dir.x;
    out[1] = dir.y;
    out[2] = dir.z;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_non_finite_fallbacks_clamp_cleanly() {
        let wd = Window::default();
        assert_eq!(
            (wd.outer, wd.soft, wd.keep_m, wd.keep_below_m, wd.amount),
            (0.45, 0.15, 0.4, 0.3, 1.)
        );
        let nan_w = Window {
            outer: f32::NAN,
            soft: f32::INFINITY,
            keep_m: f32::NEG_INFINITY,
            keep_below_m: f32::NAN,
            amount: f32::NAN,
        }
        .clean();
        assert_eq!(nan_w, wd);
        let capped_w = Window {
            outer: 0.1,
            soft: 0.3,
            keep_m: -5.,
            keep_below_m: -1.,
            amount: 2.,
        }
        .clean();
        assert_eq!(
            (capped_w.outer, capped_w.soft, capped_w.keep_m, capped_w.keep_below_m, capped_w.amount),
            (0.1, 0.1, 0., 0., 1.)
        );

        let rd = RoofCut::default();
        assert_eq!((rd.radius, rd.soft, rd.from_m, rd.past_m, rd.amount), (7., 2.5, 2.4, 7., 1.));
        let nan_r = RoofCut {
            radius: f32::NAN,
            soft: f32::NAN,
            from_m: f32::INFINITY,
            past_m: f32::NEG_INFINITY,
            amount: f32::NAN,
        }
        .clean();
        assert_eq!(nan_r, rd);
        let capped_r = RoofCut {
            radius: 1.5,
            soft: 4.,
            from_m: -2.,
            past_m: -10.,
            amount: -0.5,
        }
        .clean();
        assert_eq!(
            (capped_r.radius, capped_r.soft, capped_r.from_m, capped_r.past_m, capped_r.amount),
            (1.5, 1.5, 0., 0., 0.)
        );

        let vp = Mat4::perspective_rh(1.08, 1.6, 0.06, 240.)
            * Mat4::look_to_rh(Vec3::new(0., 2., 8.), Vec3::new(0., -0.1, -1.).normalize(), Vec3::Y);
        let sight = crate::landscape::Sight {
            eye: Vec3::new(0., 2., 8.),
            forward: -Vec3::Z,
        };
        assert_eq!(
            uniforms(None, None, Vec3::ZERO, sight, vp, [960, 600], [960, 600]),
            [0.; FLOATS]
        );
        assert_eq!(
            uniforms(
                Some(Window { amount: 0., ..wd }),
                Some(RoofCut { amount: 0., ..rd }),
                Vec3::ZERO,
                sight,
                vp,
                [960, 600],
                [960, 600],
            ),
            [0.; FLOATS]
        );
    }
}
