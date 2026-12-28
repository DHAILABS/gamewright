//! The glass look over a still picture, drawn on the CPU.
//!
//! glass PICTURE.png OUT.png TINT HEADING.ttf BODY.ttf ICON.png...
//!
//! With GLASS_HUD set it draws the pieces of a HUD instead of an inventory, and
//! with GLASS_GPU as well it draws them on the graphics card, over an empty sky.
use anyhow::{Context, Result};
use glam::{Mat4, Vec2, vec2};
use world_viewer::{font::Type, glass::{Bar, Cell, Glass, Pane}, overlay::{Align, Overlay, TextStyle, srgb}, widgets::Rect};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [picture, out, tint, heading, body, icons @ ..] = &args[..] else { anyhow::bail!("see the top of glass.rs") };
    let font = |path: &str, px: f32| -> Result<&'static Type> {
        let bytes: &'static [u8] = Box::leak(std::fs::read(path).with_context(|| path.to_owned())?.into());
        Ok(Box::leak(Box::new(Type::em(bytes, px))))
    };
    let mut image = image::open(picture)?.to_rgba8();
    let icons = icons.iter().map(|p| Ok(image::open(p)?.to_rgba8())).collect::<Result<Vec<_>>>()?;
    let (w, h) = image.dimensions();
    let mut ui = Overlay::for_frame(Mat4::IDENTITY, w, h);
    let ui = &mut ui;
    let glass = Glass { tint: tint.parse()?, ..Default::default() };
    let (title, name) = (font(heading, 81.)?, font(heading, 64.5)?);
    let (small, prose) = (font(body, 30.)?, font(body, 36.)?);
    let center = TextStyle { align: Align::Center, ..Default::default() };

    if std::env::var_os("GLASS_GPU").is_some() {
        use world_viewer::landscape::{Camera, Landscape, Sight};
        let mut r = world_viewer::renderer::Renderer::headless()?;
        r.resize_frame(w, h);
        let mut plain = std::io::Cursor::new(vec![]);
        image::RgbaImage::from_pixel(512, 512, image::Rgba([128, 128, 255, 255])).write_to(&mut plain, image::ImageFormat::Png)?;
        let plain = &plain.into_inner()[..];
        let mut land = Landscape::try_configured(&r, &[[0.; 9]; 3], &[0, 1, 2], &[[plain; 3]; 6], false, false).map_err(anyhow::Error::msg)?;
        land.set_icons(&r, &icons);
        let sight = Sight { eye: glam::Vec3::Y * 2., forward: glam::Vec3::NEG_Z };
        let (words, keys) = (font(body, 27.)?, font(body, 21.)?);
        let paint = |ui: &mut Overlay| hud(ui, &glass, title, words, keys, icons.len() as u32);
        land.draw(&r, None, glam::Vec3::ZERO, Camera::Walk { sight, models: &[] }, paint);
        r.readback()?.save(out)?;
        return Ok(());
    }
    if std::env::var_os("GLASS_HUD").is_some() {
        hud(ui, &glass, title, font(body, 27.)?, font(body, 21.)?, icons.len() as u32);
        ui.rasterize(&mut image, &icons, &image::RgbaImage::new(1, 1));
        println!("{} triangles", ui.vertices().len() / 3);
        image.save(out)?;
        return Ok(());
    }
    glass.shade(ui, vec2(472., 111.), vec2(368., 111.), 0.49);
    let half = glass.heading(ui, vec2(472., 128.), "INVENTORY", title) * 0.5;
    glass.rule(ui, vec2(472. - half - 170., 102.), vec2(472. - half - 24., 102.));
    glass.rule(ui, vec2(472. + half + 24., 102.), vec2(472. + half + 170., 102.));

    let pane = Pane::turned(Rect::new(76., 186., 846., 718.), 0.2);
    glass.panel(ui, &pane);
    let cells = ["Back", "Torso", "Neck", "Arms", "Head", "Feet", "Legs", "Waist", "Hands", "Ring"];
    for (i, slot) in cells.iter().enumerate() {
        let r = Rect::new(44. + (i % 5) as f32 * 156., 58. + (i / 5) as f32 * 176., 146., 162.);
        let icon = (i % 2 == 0).then_some(i / 2).filter(|&k| k < icons.len());
        let state = match i { 4 => Cell::Chosen, 6 => Cell::Hovered, 9 => Cell::Locked, _ if icon.is_some() => Cell::Filled, _ => Cell::Empty };
        glass.cell(ui, &pane, r, state);
        let at = |x: f32, y: f32| pane.at(r.at + vec2(r.size.x * x, r.size.y * y));
        if let Some(icon) = icon {
            glass.shade(ui, at(0.5, 0.4), vec2(80., 70.), 0.55);
            ui.icon(at(0.5, 0.4) - Vec2::splat(52.), Vec2::splat(104.), icon as u32);
        }
        glass.shade(ui, at(0.5, 0.82), vec2(90., 40.), 0.54);
        glass.text(ui, at(0.5, 0.7), slot, small, center);
    }
    glass.shade(ui, pane.at(vec2(220., 600.)), vec2(230., 80.), 0.72);
    glass.text(ui, pane.at(vec2(120., 580.)), "Worn   8/14", prose, TextStyle::default());

    glass.shade(ui, vec2(1195., 520.), vec2(322., 129.), 0.72);
    glass.shade(ui, vec2(1195., 640.), vec2(315., 170.), 0.78);
    glass.heading(ui, vec2(1195., 496.), "STAG’S HOOD", name);
    glass.text(ui, vec2(1195., 520.), "Uncommon", small, center);
    glass.text(ui, vec2(1195., 585.), "Tiny notches climb the left\nantler. The hunter stopped\ncounting at nine.", prose, center);
    glass.rule(ui, vec2(993., 730.), vec2(1398., 730.));
    glass.diamond(ui, vec2(1195., 730.), 6.);
    glass.text(ui, vec2(1195., 750.), "Maximum hit points +2.", prose, center);
    // No oval here, to see what the halo does alone.
    glass.text(ui, vec2(100., 960.), "C  Character     K  Craft     /  Search items or effects     Esc  Close", small, TextStyle::default());
    let flat = Pane::flat(Rect::new(1480., 820., 380., 190.));
    glass.panel(ui, &flat);
    glass.text(ui, flat.at(vec2(28., 30.)), "Moss-Back Bear", small, TextStyle::default());
    glass.text(ui, flat.at(vec2(28., 80.)), "Level 7 · 42 m", small, TextStyle::default());

    let art = image::RgbaImage::new(1, 1);
    ui.rasterize(&mut image, &icons, &art);
    println!("{} triangles", ui.vertices().len() / 3);
    image.save(out)?;
    Ok(())
}

fn hud(ui: &mut Overlay, glass: &Glass, title: &'static Type, text: &'static Type, key: &'static Type, icons: u32) {
    let (left, center) = (TextStyle::default(), TextStyle { align: Align::Center, ..Default::default() });
    let health = srgb(0xc9372c);
    let face = |ui: &mut Overlay, p: Vec2, r: f32, k: u32| ui.round_icon(p, r, k % icons.max(1), glass.ink);
    face(ui, vec2(66., 62.), 42., 0);
    glass.portrait(ui, vec2(66., 62.), 42., true);
    glass.badge(ui, vec2(36., 96.), 21.);
    glass.text(ui, vec2(36., 80.), "5", text, center);
    glass.text(ui, vec2(126., 10.), "Einar", text, left);
    glass.text_in(ui, vec2(306., 10.), "In Combat", text, srgb(0xff9a84), left);
    let bar = Bar { share: 41. / 60., lost: 0.05, colour: health, hurt: true, parts: 0 };
    glass.bar(ui, Rect::new(121., 42., 279., 33.), &bar);
    glass.text(ui, vec2(260., 42.), "41 / 60", text, center);
    glass.bar(ui, Rect::new(121., 80., 236., 27.), &Bar { share: 3. / 7., colour: srgb(0xd98e2b), parts: 7, ..Default::default() });
    glass.text(ui, vec2(239., 77.), "3 / 7", text, center);
    for (i, harm) in [false, true, true].into_iter().enumerate() {
        let r = Rect::new(121. + i as f32 * 60., 116., 42., 42.);
        glass.effect(ui, r, harm);
        ui.icon(r.at + 5., r.size - 10., i as u32 % icons.max(1));
        glass.text(ui, r.at + vec2(21., 40.), "8 s", text, center);
    }
    for (i, (name, share)) in [("Mira", 8. / 44.), ("Finn", 0.65), ("Ragna", 0.), ("Torvald", 1.)].into_iter().enumerate() {
        let y = 225. + i as f32 * 65.;
        face(ui, vec2(68., y), 19., i as u32 + 1);
        glass.portrait(ui, vec2(68., y), 20., false);
        glass.text(ui, vec2(18., y - 12.), ["F2", "F3", "F4", "F5"][i], key, left);
        glass.text(ui, vec2(100., y - 34.), name, text, left);
        glass.bar(ui, Rect::new(97., y - 4., 193., 28.), &Bar { share, colour: health, ..Default::default() });
        glass.bar(ui, Rect::new(97., y + 24., 160., 9.), &Bar { share: 0.4 + 0.1 * i as f32, colour: srgb(0x4f93e6), ..Default::default() });
    }
    for i in 0..8 {
        let pane = Pane::flat(Rect::new(674. + i as f32 * 71., 986., 63., 63.));
        let r = Rect::new(0., 0., 63., 63.);
        glass.cell(ui, &pane, r, match i { 0 => Cell::Chosen, 6 => Cell::Empty, 7 => Cell::Hovered, _ => Cell::Filled });
        if i != 6 { ui.icon(pane.at(vec2(6., 6.)), Vec2::splat(51.), i % icons.max(1)); }
        if let Some(wait) = [None, Some((0.6, "3")), Some((0.2, "1")), Some((0.9, "12"))].get(i as usize).copied().flatten() {
            glass.cooling(ui, &pane, r, wait.0);
            glass.text(ui, pane.at(vec2(31., 16.)), wait.1, text, center);
        }
        glass.text(ui, pane.at(vec2(4., 0.)), &(i + 1).to_string(), key, left);
        if i < 5 { glass.dot(ui, vec2(760. + i as f32 * 24., 960.), i < 3); }
    }
    let list = Pane::flat(Rect::new(1480., 420., 380., 190.));
    glass.panel(ui, &list);
    glass.row(ui, &list, Rect::new(20., 24., 340., 40.));
    glass.text(ui, list.at(vec2(44., 28.)), "Enter Åsmund’s Cellar", text, left);
    glass.text(ui, list.at(vec2(44., 74.)), "Clear the Dug Rooms", text, left);
    glass.focus(ui, &list, Rect::new(30., 126., 320., 40.));
    glass.text(ui, list.at(vec2(44., 130.)), "Search", text, left);
    glass.shade(ui, vec2(960., 330.), vec2(520., 150.), 0.6);
    let half = glass.heading(ui, vec2(960., 350.), "LEVEL 6", title) * 0.5;
    glass.knot(ui, vec2(960. + half + 40., 325.), 120., 1.);
    glass.knot(ui, vec2(960. - half - 40., 325.), -120., 1.);
    glass.arc(ui, vec2(1800., 140.), 92., 0., 360., 2.7, 1.);
    glass.arc(ui, vec2(1800., 140.), 99., 200., 340., 1.35, 0.55);
    glass.text(ui, vec2(960., 905.), "Out of reach", text, center);
    glass.experience(ui, Rect::new(0., 1065., 1920., 15.), 0.62, 0.05);
}
