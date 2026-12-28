//! Løvfall. A fixed-time forest film captured from the same HDR passes as Lowline.
use anyhow::{Result, ensure};
use clap::Parser;
use glam::{Mat4, Vec3, vec3};
use std::{io::Write, path::PathBuf};
use world_viewer::{
    cinema::{self, Frame, History, PipelineCache, Scene},
    materialx::{Domain, Library, Quality},
    renderer::Renderer,
};

#[derive(Parser)]
struct Opt {
    #[arg(long, default_value = "captures/autumn")]
    assets: PathBuf,
    #[arg(long, default_value_t = 1280)]
    width: u32,
    #[arg(long, default_value_t = 720)]
    height: u32,
    #[arg(long, default_value_t = 30)]
    fps: u32,
    #[arg(long, value_delimiter = ',')]
    shots: Vec<f32>,
    #[arg(long)]
    film: bool,
    #[arg(long, default_value_t = 0)]
    start: u32,
    #[arg(long, default_value_t = 28)]
    end: u32,
}
fn ease(x: f32) -> f32 {
    let q = x.clamp(0., 1.);
    q * q * (3. - 2. * q)
}
fn at(t: f32, aspect: f32) -> (u32, Frame) {
    // In the macro shot, move around the bead in world space. Slow scene time
    // while continuing to sample camera motion at the presentation rate.
    let fall = ((t - 10.5) / 6.5).clamp(0., 1.);
    let drift = t.min(10.5) + 0.56 * fall + (t - 17.).max(0.);
    let drop = vec3(
        0.27 + 0.084 * fall,
        1.54 * (1. - fall * fall),
        2.15 + 0.053 * fall,
    );
    let turn = std::f32::consts::TAU * fall;
    let mut glass = 0.;
    let mut bead = 0.;
    let (shot, eye, target, fov, blur) = if t < 5. {
        let a = ease(t / 5.);
        (
            0,
            vec3(-2.18 + 3.08 * a, 1.24 + a * 0.51, -7.65 + 0.98 * a),
            vec3(-0.21, 1.42, 0.2),
            42. - 6. * a,
            0.008,
        )
    } else if t < 10.5 {
        let a = ease((t - 5.25) / 4.6);
        glass = 1.;
        (
            1,
            vec3(-0.62, 1.754, -4.82),
            vec3(0.18 + 0.78 * a, 1.43 + 0.45 * a, 6.0),
            24. - 15.1 * a,
            0.014,
        )
    } else if t < 17. {
        let radius = 0.092 + 0.34 * (1. - ease(fall * 4.)) + 0.3 * ease((fall - 0.78) / 0.22);
        bead = 1.;
        (
            2,
            drop + vec3(
                turn.sin(),
                0.22 * (turn * 1.5).cos() + 0.48 * ease((fall - 0.78) / 0.22),
                -turn.cos(),
            ) * radius,
            drop,
            39.,
            0.023,
        )
    } else if t < 20. {
        let a = ease((t - 17.) / 3.);
        (
            3,
            vec3(0.41 + a * 0.35, 0.21 + a * 0.19, 1.49 - a * 1.06),
            vec3(0.36, 1.05 * a, 2.25 + 3.95 * a),
            46.,
            0.004,
        )
    } else if t < 25. {
        let a = ease((t - 20.) / 5.);
        (
            4,
            vec3(2.55 - 2.21 * a, 1.69 + 0.29 * a, 3.21 - 0.78 * a),
            vec3(1.15, 1.86, 5.83),
            34. - 8. * a,
            0.015,
        )
    } else {
        let a = ease((t - 25.) / 3.);
        (
            5,
            vec3(1.44 + 0.53 * a, 1.43 + 0.81 * a, -7.94 - 1.68 * a),
            vec3(-0.31, 1.36, 1.88),
            36. + 6. * a,
            0.002,
        )
    };
    let sun = vec3(0.46, 0.48, 0.83).normalize();
    let center = vec3(0., 1.3, 2.);
    let mut f = Frame {
        view: Mat4::look_at_lh(eye, target, Vec3::Y),
        projection: Mat4::perspective_lh(f32::to_radians(fov), aspect, 0.018, 110.),
        light_view_projection: Mat4::orthographic_lh(-13., 13., -13., 13., 0.2, 75.)
            * Mat4::look_at_lh(center + sun * 39., center, Vec3::Y),
        focus: if shot == 0 {
            2.25 + ease((t - 2.) / 2.6) * 9.0
        } else {
            eye.distance(target)
        },
        aperture: blur,
        time: t,
        actor: drop,
        parameters: [glass, bead, drift, (t - 17.).max(0.)],
        ..Frame::default()
    };
    let anchor = vec3(0., 0.086, 6.);
    let pivot = |p: Vec3, r: Mat4| Mat4::from_translation(p) * r * Mat4::from_translation(-p);
    let breath = (drift * 2.1).sin();
    f.joints[1] = pivot(
        anchor,
        Mat4::from_scale(vec3(1., 1. + 0.003 * breath, 1. + 0.009 * breath)),
    );
    let notice = ease((drift - 5.4) / 2.36);
    let glance = ease((drift - 14.3) / 2.1);
    let yaw = 0.16 + 0.898 * notice - 0.73 * glance + 0.061 * (drift * 1.18).sin();
    let nod = -0.17 + 0.26 * notice - 0.126 * glance + 0.033 * breath;
    f.joints[2] = f.joints[1]
        * pivot(
            anchor + vec3(0.866, 1.582, 0.),
            Mat4::from_rotation_y(yaw) * Mat4::from_rotation_z(nod),
        );
    f.joints[3] = Mat4::from_translation(vec3(-0.82, 0.085, -5.08))
        * Mat4::from_rotation_y(0.15 + 0.042 * (drift * 1.3).sin())
        * pivot(
            vec3(0., 0.93, 0.),
            Mat4::from_rotation_x(0.048 + 0.019 * breath),
        );
    for (j, sign) in [(4, 1.), (5, -1.)] {
        let twitch = 0.37 * ((drift * 2.11 + sign).sin().max(0.)).powi(12);
        f.joints[j] = f.joints[2]
            * pivot(
                anchor + vec3(1.112, 1.847, sign * 0.088),
                Mat4::from_rotation_y(sign * twitch),
            );
    }
    // Both hands track the same pair of binoculars. Solve the two elbows in
    // the plane defined by the shoulder, wrist and outward bend direction.
    let raise = ease((t - 1.33) / 2.33) * (1. - ease((t - 25.14) / 1.88));
    let grip = vec3(
        0.007,
        1.17 + 0.457 * raise,
        0.338 + 0.089 * (raise * std::f32::consts::PI).sin() - 0.057 * raise,
    );
    f.joints[10] = f.joints[3] * Mat4::from_translation(grip);
    for (j, sign) in [(6, 1.), (8, -1.)] {
        let shoulder = vec3(0.007 + sign * 0.166, 1.385, 0.055);
        let elbow = vec3(0.007 + sign * 0.227, 1.130, 0.054);
        let wrist = vec3(0.007 + sign * 0.278, 0.910, 0.113);
        let goal = grip + vec3(sign * 0.14, -0.048, 0.);
        let d = shoulder.distance(goal);
        let axis = (goal - shoulder) / d;
        let pole = vec3(sign * 0.71, -1., 0.09);
        let l = shoulder.distance(elbow);
        let r = elbow.distance(wrist);
        let mid = (l * l - r * r + d * d) / (2. * d);
        let bend = shoulder
            + axis * mid
            + (pole - axis * pole.dot(axis)).normalize() * (l * l - mid * mid).max(0.).sqrt();
        let align = |a: Vec3, b: Vec3| {
            Mat4::from_quat(glam::Quat::from_rotation_arc(a.normalize(), b.normalize()))
        };
        f.joints[j] = f.joints[3]
            * Mat4::from_translation(shoulder)
            * align(elbow - shoulder, bend - shoulder)
            * Mat4::from_translation(-shoulder);
        f.joints[j + 1] = f.joints[3]
            * Mat4::from_translation(bend)
            * align(wrist - elbow, goal - bend)
            * Mat4::from_translation(-elbow);
    }
    (shot, f)
}

fn plan() -> Result<cinema::Plan> {
    let foliage = r#"{"nodes":{"albedo":{"op":"image","type":"color3","file":"atlas.png"}}}"#;
    cinema::compile(
        &mut Library::default(),
        &[("woodland", Domain::Surface, foliage)],
        Quality::Full,
        include_str!("../../../games/autumn/forest.wgsl"),
        3600,
    )
}
fn main() -> Result<()> {
    let opt = Opt::parse();
    ensure!(opt.width > 0 && opt.height > 0 && opt.fps > 0 && opt.start < opt.end && opt.end <= 28);
    let p = plan()?;
    let mut r = Renderer::headless()?;
    r.resize_frame(opt.width, opt.height);
    let mut s = Scene::new(&r, &mut PipelineCache::default(), &p, &opt.assets)?;
    let mut h = History::default();
    let mut data = std::io::stdout().lock();
    let start = std::time::Instant::now();
    let mut n = 0;
    for tick in opt.start * opt.fps..opt.end * opt.fps {
        let save = opt
            .shots
            .iter()
            .any(|t| (t * opt.fps as f32).round() as u32 == tick);
        if !(save || opt.film) {
            continue;
        }
        let (id, f) = at(
            tick as f32 / opt.fps as f32,
            opt.width as f32 / opt.height as f32,
        );
        let uniform = h.encode(&f, id, [opt.width, opt.height]);
        let mut enc = r.device().create_command_encoder(&Default::default());
        s.encode(r.queue(), &mut enc, r.color_target(), &uniform, None);
        r.queue().submit([enc.finish()]);
        let pixels = r.readback()?;
        if opt.film {
            data.write_all(pixels.as_raw())?;
        }
        if save {
            pixels.save(opt.assets.join(format!("view-{tick:04}.png")))?;
        }
        n += 1;
        if n % 60 == 0 {
            eprintln!("{n} frames in {:.2}s", start.elapsed().as_secs_f32());
        }
    }
    eprintln!(
        "Rendered {n} frames in {:.2}s",
        start.elapsed().as_secs_f32()
    );
    Ok(())
}
#[test]
fn check_forest() -> Result<()> {
    let plan = plan()?;
    assert_eq!(plan.maps.len(), 1);
    for i in 0..1680 {
        let (_, f) = at(i as f32 / 60., 16. / 9.);
        assert!(f.view.is_finite() && f.projection.is_finite() && f.focus > 0.018);
        assert!(f.joints.iter().all(|m| m.is_finite()));
    }
    Ok(())
}

#[test]
fn orbit_keeps_the_drop_in_focus_until_contact() {
    let aspect = 16. / 9.;
    let mut height = f32::INFINITY;
    let mut angle = 0.;
    let mut previous = Vec3::NEG_Z;
    for i in 0..156 {
        let (id, f) = at(10.5 + i as f32 / 24., aspect);
        assert_eq!(id, 2);
        assert!(f.actor.y < height && f.actor.y > 0.);
        height = f.actor.y;
        let camera_space = f.view.transform_point3(f.actor);
        assert!(camera_space.distance(Vec3::Z * f.focus) < 0.00001);
        let eye = f.view.inverse().transform_point3(Vec3::ZERO);
        let radial = ((eye - f.actor) * vec3(1., 0., 1.)).normalize();
        angle += previous.angle_between(radial);
        previous = radial;
    }
    assert!((angle - std::f32::consts::TAU).abs() < 0.05);
    let (id, contact) = at(17., aspect);
    assert_eq!(id, 3);
    assert_eq!(contact.actor.y, 0.);
    assert!((contact.parameters[2] - 11.06).abs() < 0.00001);
}
