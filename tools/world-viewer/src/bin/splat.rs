//! Standalone import and preview for Gaussian splat captures.
use anyhow::{Result, ensure};
use clap::Parser;
use glam::{Mat4, Vec3, vec3};
use std::path::PathBuf;
use world_viewer::{
    renderer::{COLOR, Renderer},
    splats::*,
};
#[derive(Parser)]
struct Opt {
    input: PathBuf,
    #[arg(short, long)]
    save: PathBuf,
    #[arg(long, default_value_t = 1280)]
    width: u32,
    #[arg(long, default_value_t = 720)]
    height: u32,
    /// Orbit angle about the Y axis in degrees.
    #[arg(long, default_value_t = 0.)]
    yaw: f32,
    #[arg(long, default_value_t = 1.)]
    zoom: f32,
    #[arg(long)]
    flip_y: bool,
}
fn main() -> Result<()> {
    let o = Opt::parse();
    ensure!(
        (1..=4032).contains(&o.width)
            && (1..=2520).contains(&o.height)
            && o.zoom > 0.
            && o.zoom.is_finite()
            && o.yaw.is_finite(),
        "invalid preview size or camera"
    );
    let f = std::fs::File::open(&o.input)?;
    ensure!(
        f.metadata()?.len() <= 512 * 1024 * 1024,
        "input exceeds 512 MiB"
    );
    let mut b = vec![];
    use std::io::Read;
    f.take(512 * 1024 * 1024 + 1).read_to_end(&mut b)?;
    let cloud = if o
        .input
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("ply"))
    {
        load_ply(&b)
    } else {
        load_splat(&b)
    }
    .map_err(anyhow::Error::msg)?;
    drop(b);
    let (mut lo, mut hi) = (cloud[0].center, cloud[0].center);
    for g in &cloud {
        let r = Vec3::splat(g.sigma.max_element() * 2.);
        lo = lo.min(g.center - r);
        hi = hi.max(g.center + r);
    }
    let center = (lo + hi) * 0.5;
    let size = (hi - lo).length().max(0.001);
    let angle = o.yaw.to_radians();
    let aspect = o.width as f32 / o.height as f32;
    let eye =
        center + vec3(angle.sin(), 0., -angle.cos()) * size * 1.12 / (o.zoom * aspect.min(1.));
    let vp = Mat4::perspective_lh(1., aspect, size * 0.001, size * 3. + center.distance(eye))
        * Mat4::look_at_lh(eye, center, if o.flip_y { -Vec3::Y } else { Vec3::Y });
    let mut frame = Projected::default();
    frame.update(&cloud, vp, [o.width, o.height], None);
    eprintln!(
        "{} visible of {} splats",
        frame.instances.len(),
        cloud.len()
    );
    let mut r = Renderer::headless()?;
    r.resize_frame(o.width, o.height);
    let mut pass = SplatPass::new(r.device(), COLOR, None);
    pass.upload(r.device(), r.queue(), &frame);
    let mut enc = r.device().create_command_encoder(&Default::default());
    {
        let mut target = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: r.color_target(),
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.006,
                        g: 0.009,
                        b: 0.019,
                        a: 1.,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.draw(&mut target);
    }
    r.queue().submit([enc.finish()]);
    r.readback()?.save(o.save)?;
    Ok(())
}
