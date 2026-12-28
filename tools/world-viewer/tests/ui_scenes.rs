use anyhow::Result;
use glam::{Vec2, vec2};
use image::{Rgba, RgbaImage};
use serde_json::{Value, json};
use std::sync::LazyLock;
use world_viewer::{
    font::{FONT, Type},
    landscape::Canvas,
    renderer::Renderer,
    widgets::{Layout, scene::*},
};
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/ui");
const AMBER: &str = "hud/bag/body/list/rows/amber/action";
static TITLE: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 34.));
fn assets() -> Assets {
    let mut a = Assets::default();
    a.fonts.insert("heading".into(), &TITLE);
    a.themes.insert(
        "night".into(),
        Style {
            margin: Some([24., 20., 24., 20.]),
            separation: Some(14.),
            ..Default::default()
        },
    );
    for (k, text, font) in [
        ("gold", [0.93, 0.55, 0.16], None),
        ("muted", [0.42, 0.55, 0.64], None),
        ("title", [0.96, 0.88, 0.69], Some("heading".into())),
    ] {
        a.variations.insert(
            k.into(),
            Style {
                text: Some(text),
                font,
                ..Default::default()
            },
        );
    }
    for (i, k) in ["amber", "jade", "ice", "opal", "red"].iter().enumerate() {
        a.icons.insert(k.to_string(), i as u32);
    }
    a
}
fn tree(value: Value) -> Result<Scene> {
    let d = tempfile::tempdir()?;
    std::fs::write(
        d.path().join("example"),
        json!({"version":1,"root":value}).to_string(),
    )?;
    Scene::load(d.path(), "example", &assets())
}
#[test]
fn inventory_is_independent_and_uses_the_rendered_geometry() -> Result<()> {
    let t = Template::load(ROOT, "inventory.ui.json", &assets())?;
    for (w, h) in [
        (1024, 640),
        (1280, 720),
        (1911, 1184),
        (1920, 1200),
        (3440, 1440),
        (3840, 2160),
    ] {
        for scale in [0.5, 1., 2.] {
            let mut s = t.instantiate();
            let l = Layout::new(w, h, scale);
            s.layout(l);
            let r = s.rect(AMBER).unwrap();
            let p = l.pixel(l.physical(r.center()));
            assert_eq!(s.hit_test(p), Some(AMBER), "{w} x {h} at {scale}");
            assert!(s.pointer_down(p));
            assert!(s.pointer_up(p));
            assert_eq!(s.events().next().unwrap().path, AMBER);
            let item = AMBER.replace("action", "name");
            let info = s.inspect();
            let name = info["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["path"] == item)
                .unwrap();
            assert!(name["text_color"][0].as_f64().unwrap() > 0.9);
            assert!(name["minimum"][1].as_f64().unwrap() * l.pixels_per_unit as f64 >= 15.999);
            s.set_visible("hud/bag", false)?;
            s.layout(l);
            assert!(s.rect(AMBER).is_none() && s.rect("hud/detail").is_none());
            assert!(s.focused().is_none());
        }
    }
    Ok(())
}

#[test]
fn floating_inspector_cancels_and_persists() -> Result<()> {
    let t = Template::load(ROOT, "inventory.ui.json", &assets())?;
    let mut s = t.instantiate();
    let l = Layout::new(1920, 1080, 1.);
    s.layout(l);
    let grab = vec2(20., 14.);
    let shift = vec2(90., 70.);
    let a = s.rect("hud/detail").unwrap().at;
    let b = s.rect("hud/bag").unwrap().at;
    assert!(s.pointer_down(b + grab));
    s.pointer_move(b + grab + shift);
    assert_eq!(s.rect("hud/detail").unwrap().at, a + shift);
    s.navigate(Navigation::Cancel);
    assert_eq!(s.rect("hud/detail").unwrap().at, a);
    s.pointer_down(a + grab);
    s.pointer_up(a + grab + shift);
    let saved = serde_json::to_string(&s.positions())?;
    let mut loaded = t.instantiate();
    loaded.restore(&serde_json::from_str(&saved)?)?;
    loaded.layout(l);
    assert_eq!(loaded.rect("hud/detail").unwrap().at, a + shift);
    loaded.pointer_down(b + grab);
    loaded.pointer_up(b + grab + shift);
    assert_eq!(loaded.rect("hud/detail").unwrap().at, a + shift);
    let small = Layout::new(1024, 640, 2.);
    loaded.layout(small);
    let title = loaded.rect("hud/detail").unwrap().at;
    assert!(title.min_element() >= 0. && title.y + 60. <= small.size.y);
    loaded.restore(&t.instantiate().positions())?;
    loaded.layout(l);
    assert_eq!(loaded.rect("hud/detail").unwrap().at, a);
    Ok(())
}

#[test]
fn invalid_files_do_not_escape_or_form_cycles() -> Result<()> {
    let d = tempfile::tempdir()?;
    let file = d.path().join("a");
    for data in [
        json!({"version":1,"extends":"a"}),
        json!({"version":1,"root":{"id":"a","type":"Control","children":[{"id":"b","instance":"a"}]}}),
        json!({"version":1,"root":{"id":"a","type":"Button"},"overrides":{"b":{"text":"x"}}}),
    ] {
        std::fs::write(&file, data.to_string())?;
        assert!(Scene::load(d.path(), "a", &assets()).is_err());
    }
    assert!(Scene::load(d.path(), &format!("{ROOT}/row.ui.json"), &assets()).is_err());
    for bad in [
        json!({"id":"x","type":"Panel","visiblee":false}),
        json!({"id":"x","type":"Icon","image":"missing"}),
        json!({"id":"a","type":"Control","children":[{"id":"x","type":"Button"},{"id":"x","type":"Button"}]}),
        json!({"id":"a","type":"Panel","dock":{"path":"a","target":"top","own":"bottom"}}),
    ] {
        assert!(tree(bad).is_err());
    }
    Ok(())
}

fn gems() -> Vec<RgbaImage> {
    [
        [255., 153., 40.],
        [53., 225., 175.],
        [94., 182., 250.],
        [198., 145., 252.],
        [250., 88., 68.],
    ]
    .map(|rgb| {
        RgbaImage::from_fn(128, 128, |x, y| {
            let p = (vec2(x as f32, y as f32) - Vec2::splat(63.5)) / 59.;
            let q = p * vec2(1.24, 1.);
            let a = q.y.atan2(q.x) + 0.15;
            let d = q.length() * (a - (a / 0.785398).round() * 0.785398).cos();
            let ring = if d < 0.47 {
                0.
            } else if d < 0.82 {
                1.
            } else {
                2.
            };
            let face = (a / 0.785398 + ring * 0.45).round() * 0.785398;
            let light = (0.7 + 0.44 * (face + 2.15 + ring * 0.73).cos() - 0.2 * p.y).max(0.14);
            let shine = 0.55 * (-42. * (p - vec2(-0.17, -0.36)).length_squared()).exp()
                + if d > 0.93 { 0.25 } else { 0. };
            let c = rgb.map(|v| (v * light + 255. * shine) as u8);
            Rgba([c[0], c[1], c[2], ((0.98 - d) * 3500.) as u8])
        })
    })
    .to_vec()
}
#[test]
fn rendered_clips_and_focus_follow_scrolling() -> Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1440, 900);
    let mut canvas = Canvas::new(&r, &gems(), false)?;
    canvas.interface_scale = 1.4;
    let mut scene = Scene::load(ROOT, "inventory.ui.json", &assets())?;
    let render = |canvas: &mut Canvas, s: &mut Scene| -> Result<_> {
        canvas.draw(&r, None, |ui| {
            ui.gradient(
                Vec2::ZERO,
                ui.layout().size,
                [
                    [0.006, 0.012, 0.024, 1.],
                    [0.016, 0.052, 0.07, 1.],
                    [0.003, 0.008, 0.013, 1.],
                    [0.005, 0.012, 0.021, 1.],
                ],
            );
            s.draw(ui);
        });
        r.readback()
    };
    let first = render(&mut canvas, &mut scene)?;
    let list = scene.rect("hud/bag/body/list").unwrap();
    if let Ok(dir) = std::env::var("GW_UI_PREVIEWS") {
        first.save(std::path::Path::new(&dir).join("inventory.png"))?;
    }
    let last = AMBER.replace("amber", "salt");
    assert_ne!(
        scene.hit_test(scene.rect(&last).unwrap().center()),
        Some(&*last)
    );
    for _ in 0..7 {
        assert!(scene.navigate(Navigation::Next));
    }
    assert_eq!(scene.focused(), Some(&*last));
    let button = scene.rect(&last).unwrap();
    assert!(list.contains(button.center()));
    assert_eq!(scene.hit_test(button.center()), Some(&*last));
    scene.navigate(Navigation::Submit);
    assert_eq!(scene.events().next().unwrap().action, Action::Submitted);
    let second = render(&mut canvas, &mut scene)?;
    let l = Layout::new(1440, 900, canvas.interface_scale);
    let lo = l.physical(list.at).round();
    let hi = l.physical(list.at + list.size).round();
    let mut changed = 0;
    for (x, y, p) in first.enumerate_pixels() {
        if p != second.get_pixel(x, y) {
            let v = vec2(x as f32, y as f32);
            assert!(
                v.cmpge(lo).all() && v.cmplt(hi).all(),
                "pixel escaped scroll {x} {y}"
            );
            changed += 1;
        }
    }
    assert!(changed > 1000);
    assert!(scene.scroll(list.center(), -1000.));
    assert_eq!(
        scene.hit_test(scene.rect(AMBER).unwrap().center()),
        Some(AMBER)
    );
    Ok(())
}

#[test]
fn modal_routing_focus_and_capture() -> Result<()> {
    let mut s = tree(json!({"id":"root","type":"Control","children":[
        {"id":"a","type":"Button","text":"A","size":[60,40],"focus":{"next":"../c"}},
        {"id":"b","type":"Button","text":"B","place":{"anchor":"top","offset":[0,0]}},
        {"id":"c","type":"Button","text":"C","place":{"anchor":"top_right","offset":[0,0]}},
        {"id":"glass","type":"Control","mouse_filter":"ignore"},
        {"id":"confirm","type":"Panel","modal":true,"visible":false,"size":[300,130],"place":{"anchor":"center","offset":[0,0]},"children":[
        {"id":"ok","type":"Button","text":"OK"}]}
    ]}))?;
    let l = Layout::new(1920, 1080, 1.);
    s.layout(l);
    let p = vec2(10., 10.);
    assert_eq!(s.hit_test(p), Some("root/a"));
    s.pointer_down(p);
    s.pointer_up(Vec2::splat(-10.));
    assert_eq!(s.events().count(), 0);
    s.navigate(Navigation::Next);
    assert_eq!(s.focused(), Some("root/c"));
    s.set_visible("root/confirm", true)?;
    s.layout(l);
    assert_eq!(s.focused(), Some("root/confirm/ok"));
    assert!(s.pointer_down(p));
    assert!(s.pointer_up(p));
    assert_eq!(s.events().count(), 0);
    s.navigate(Navigation::Cancel);
    assert_eq!(s.events().next().unwrap().action, Action::Closed);
    s.set_visible("root/confirm", false)?;
    s.layout(l);
    assert_eq!(s.focused(), Some("root/c"));
    s.set_paint_scale("root/a", 0.)?;
    s.layout(l);
    assert!(s.hit_test(p).is_none());
    Ok(())
}
#[test]
fn containers_direction_alignment_and_tabs() -> Result<()> {
    let l = Layout::new(1920, 1080, 1.);
    let mut s = tree(
        json!({"type":"HBox","id":"box","direction":"rtl","size":[300,80],"style":{"separation":12},"children":[
            {"id":"a","type":"Control","custom_minimum":[60,40],"size_x":{"expand":true}},
            {"id":"b","type":"Control","custom_minimum":[60,40],"size_x":{"expand":true,"ratio":2,"fill":false,"shrink":"end"}}
        ]}),
    )?;
    s.layout(l);
    assert_eq!(s.rect("box/a").unwrap().size.x, 116.);
    assert_eq!(s.rect("box/a").unwrap().at.x, 184.);
    assert_eq!(s.rect("box/b").unwrap().at.x, 0.);
    for kind in ["Grid", "Flow", "Tabs", "Split", "Aspect", "Margin"] {
        let mut children = vec![json!({"id":"a","type":"Control","custom_minimum":[72,40]})];
        if !matches!(kind, "Aspect" | "Margin") {
            children.push(json!({"id":"b","type":"Control","custom_minimum":[80,40]}));
        }
        let mut s = tree(
            json!({"type":kind,"id":"x","size":[140,140],"aspect":2,"columns":1,"children":children}),
        )?;
        s.layout(l);
        let a = s.rect("x/a").unwrap();
        match kind {
            "Grid" | "Flow" => assert_eq!(s.rect("x/b").unwrap().at.y, 48.),
            "Tabs" => {
                assert!(s.rect("x/b").is_none());
                s.pointer_down(vec2(110., 12.));
                s.pointer_up(vec2(110., 12.));
                assert!(s.rect("x/a").is_none());
                assert!(s.rect("x/b").is_some());
            }
            "Split" => assert_eq!(s.rect("x/b").unwrap().at.x, 80.),
            "Aspect" => assert_eq!(a.size.x / a.size.y, 2.),
            "Margin" => assert_eq!(a.at, Vec2::splat(12.)),
            _ => unreachable!(),
        }
    }
    Ok(())
}
#[test]
fn failed_reload_preserves_the_live_tree_and_good_reload_keeps_focus() -> Result<()> {
    let mut s = Scene::load(ROOT, "inventory.ui.json", &assets())?;
    let l = Layout::new(1440, 900, 1.4);
    s.layout(l);
    let p = s.rect(AMBER).unwrap().center();
    s.pointer_down(p);
    s.pointer_up(p);
    let before = s.inspect();
    assert!(
        s.reload(ROOT, "inventory.ui.json", &Assets::default())
            .is_err()
    );
    assert_eq!(s.inspect(), before);
    s.reload(ROOT, "inventory.ui.json", &assets())?;
    assert_eq!(s.focused(), Some(AMBER));
    assert_eq!(s.events().count(), 1);
    let mut a = assets();
    a.variations.get_mut("gold").unwrap().extends = Some("gold".into());
    assert!(Scene::load(ROOT, "inventory.ui.json", &a).is_err());
    Ok(())
}

#[test]
#[ignore = "measure on target CPU"]
fn scene_cost() -> Result<()> {
    use std::time::Instant;
    for count in [500, 2000] {
        let rows: Vec<_> = (0..count)
            .map(|i| json!({"type":"Button","id":format!("row_{i}"),"text":"Item"}))
            .collect();
        let mut s=Template::compile(json!({"id":"scroll","type":"Scroll","children":[{"id":"list","type":"VBox","children":rows}]}),&Assets::default())?.instantiate();
        let mut ui = world_viewer::overlay::Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
        s.draw(&mut ui);
        let mut times = vec![];
        for tick in 0..100 {
            let mut ui =
                world_viewer::overlay::Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
            let now = Instant::now();
            s.pointer_move(vec2(50., tick as f32));
            s.draw(&mut ui);
            std::hint::black_box(ui.vertices());
            times.push(now.elapsed().as_micros());
        }
        times.sort();
        eprintln!(
            "{count} buttons warm hover + paint CPU us median={} p95={}",
            times[50], times[94]
        );
    }
    Ok(())
}

#[test]
fn generated_instances_translation_and_presets() -> Result<()> {
    let mut s = Template::from_root(ROOT,json!({"type":"Control","id":"hud","children":[
        {"type":"Label","id":"caption","direction":"rtl","overflow":"wrap","size":[150,20],
        "text":"المخزون 42 / 100 من الأحجار الكريمة في الحقيبة"},
        {"instance":"row.ui.json","id":"loot","size":[480,60],"overrides":{"name":{"text":"Glasstein fra sørkysten"}}}
    ]}),&assets())?.instantiate();
    let l = Layout::new(1920, 1080, 1.);
    s.layout(l);
    assert!(s.rect("hud/caption").unwrap().size.y > 35.);
    assert!(
        s.set_preset("hud/loot/action", "center", PresetMode::KeepSize)
            .is_err()
    );
    s.set_preset("hud/loot", "center", PresetMode::KeepSize)?;
    s.layout(l);
    let r = s.rect("hud/loot").unwrap();
    assert_eq!(r.center(), l.size * 0.5);
    s.set_preset("hud/loot", "top_left", PresetMode::KeepOffsets)?;
    s.layout(l);
    assert_eq!(s.rect("hud/loot").unwrap().center(), Vec2::ZERO);
    Ok(())
}

#[test]
fn divider_uses_remaining_space_without_jumping() -> Result<()> {
    for direction in ["ltr", "rtl"] {
        let mut s = tree(
            json!({"type":"Split","id":"box","size":[400,80],"direction":direction,"children":[
                {"type":"Control","id":"a","custom_minimum":[40,10]},
                {"type":"Control","id":"b","custom_minimum":[160,10]}
            ]}),
        )?;
        s.layout(Layout::new(1920, 1080, 1.));
        let a = s.rect("box/a").unwrap();
        let sign = if direction == "ltr" { 1. } else { -1. };
        let start = a.center() + Vec2::X * sign * (a.size.x * 0.5 + 4.);
        assert!(s.pointer_down(start));
        s.pointer_move(start);
        assert_eq!(a, s.rect("box/a").unwrap());
        s.pointer_up(start + Vec2::X * sign * 24.);
        assert_eq!(s.rect("box/a").unwrap().size.x, a.size.x + 24.);
        assert_eq!(s.events().next().unwrap().action, Action::Changed);
    }
    Ok(())
}

#[test]
fn accessible_names_and_emphasis_preserve_action_identity() -> Result<()> {
    let mut s = tree(
        json!({"id":"open","type":"Button","text":"Open gate","accessible_name":"Open south gate","size":[200,60],"emphasis":[{"word":"gate","color":[1,0.6,0.2],"underline":true}]}),
    )?;
    s.layout(Layout::new(1280, 800, 1.));
    let data = s.semantics();
    assert_eq!(data["nodes"][0]["name"], "Open south gate");
    assert_eq!(data["nodes"][0]["role"], "button");
    assert!(
        s.set_emphasis(
            "open",
            vec![Emphasis {
                word: "x".into(),
                color: [2.; 3],
                underline: false
            }]
        )
        .is_err()
    );
    s.set_visible("open", false)?;
    s.layout(Layout::new(1280, 800, 1.));
    assert_eq!(s.semantics()["nodes"], json!([]));
    Ok(())
}

#[test]
fn focus_speech_and_retargeting() -> Result<()> {
    let mut s = tree(
        json!({"id":"menu","type":"Button","text":"Resume","accessible_name":"Continue game"}),
    )?;
    let l = Layout::new(1024, 640, 1.);
    s.layout(l);
    s.navigate(Navigation::Next);
    let mut reader = Reader::default();
    assert!(
        reader
            .update(&s, |_| Err(std::io::Error::other("offline")))
            .is_err()
    );
    assert!(reader.update(&s, |text| {
        assert_eq!(text, "Continue game, button");
        Ok(())
    })?);
    assert!(!reader.update(&s, |_| panic!())?);
    let mut tr = Transitions::default();
    tr.to(&s, "menu", 2., 1.)?;
    assert!(tr.advance(&mut s, 0.5, false));
    tr.to(&s, "menu", 1., 1.)?;
    assert!(!tr.advance(&mut s, 0., true));
    s.layout(l);
    assert_eq!(s.inspect()["nodes"][0]["scale"], 1.);
    Ok(())
}

#[test]
fn inventory_decorations_match_immediate_drawing() -> Result<()> {
    use world_viewer::{font::BODY, overlay::Overlay, widgets::Theme};
    let theme = Theme {
        surface: [0.02, 0.03, 0.04],
        raised: [0.1, 0.15, 0.2],
        accent: [1., 0.6, 0.1],
        text: [0.85; 3],
        border: [0.4; 3],
        positive: [0.; 3],
        muted: [0.; 3],
        heading: &BODY,
        small: &BODY,
    };
    let mut s = tree(json!({"id":"pack","type":"Control",
    "style":{"surface":theme.surface,"button":theme.raised,"accent":theme.accent,
             "text":theme.text,"border":theme.border},
    "children":[
        {"id":"card","type":"Panel","size":[300,180],"themed_frame":true,
         "place":{"anchor":"top_left","offset":[30,30]}},
        {"id":"mark","type":"Diamond","size":[12,14],"place":{"anchor":"top_left","offset":[70,112]}},
        {"id":"key","type":"KeyCap","text":"K","size":[30,30],"place":{"anchor":"top_left","offset":[48,64]}},
        {"id":"caption","type":"Label","text":"Craft","baseline":85,"size":[120,25],
         "place":{"anchor":"top_left","offset":[88,2]}}
    ]}))?;
    let overlay = || Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
    for hot in [false, true] {
        let ink = if hot { theme.accent } else { theme.text };
        s.set_hot("pack/key", hot)?;
        s.set_text_color("pack/caption", ink)?;
        let mut actual = overlay();
        s.draw(&mut actual);
        let mut reference = overlay();
        theme.frame(&mut reference, s.rect("pack/card").unwrap());
        reference.diamond(vec2(76., 119.), 6., theme.accent);
        theme.key(&mut reference, s.rect("pack/key").unwrap(), "K", hot);
        reference.label(vec2(88., 85.), "Craft", &BODY, ink);
        assert_eq!(actual.vertices(), reference.vertices());
    }
    assert!(s.set_hot("pack/card", true).is_err());
    assert!(s.set_text_color("pack/caption", [f32::NAN; 3]).is_err());
    Ok(())
}

#[test]
fn row_fill_alpha_bevel_and_runtime_override() -> Result<()> {
    use world_viewer::overlay::Overlay;
    let top = [0.75, 0.25, 0.1];
    let bottom = [0.1, 0.15, 0.2];
    let border = [0.3; 3];
    let mut s = tree(json!({"id":"row","type":"Panel","size":[140,32],
        "style":{"shade":[top,bottom],"surface_alpha":0.65,"bevel":[top,bottom],"border":border}}))?;
    for solid in [false, true] {
        let mut actual = Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
        let mut reference = Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
        if solid {
            s.set_surface("row", bottom)?;
        }
        s.draw(&mut actual);
        let row = s.rect("row").unwrap();
        if solid {
            row.paint(&mut reference, bottom, 0.65);
        } else {
            let a = [0.75, 0.25, 0.1, 0.65];
            let b = [0.1, 0.15, 0.2, 0.65];
            reference.gradient(row.at, row.size, [a, a, b, b]);
        }
        row.stroke(&mut reference, border, 1.);
        row.bevel(&mut reference, top, bottom);
        assert_eq!(actual.vertices(), reference.vertices());
    }
    assert!(tree(json!({"id":"row","type":"Panel","style":{"surface_alpha":1.1}})).is_err());
    Ok(())
}

#[test]
fn empty_button_keeps_authored_hit_area_under_a_separate_caption() -> Result<()> {
    let mut s = tree(json!({"id":"pack","type":"Control","children":[
        {"id":"action","type":"Button","size":[110,29],"accessible_name":"Craft",
         "place":{"anchor":"top_left","offset":[10,20]}},
        {"id":"caption","type":"Label","text":"Craft","mouse_filter":"ignore","baseline":41,
         "size":[110,29],"place":{"anchor":"top_left","offset":[10,20]}}
    ]}))?;
    for scale in [0.5, 0.875, 1., 2.] {
        let l = Layout::new(1920, 1080, scale);
        s.layout(l);
        let button = s.rect("pack/action").unwrap();
        assert_eq!(button.size, vec2(110., 29.));
        let height =
            world_viewer::overlay::Overlay::scaled(glam::Mat4::IDENTITY, 1920, 1080, scale)
                .text_height(&world_viewer::font::BODY)
                .max(16. / scale);
        assert!((s.rect("pack/caption").unwrap().at.y + height * 0.79 - 41.).abs() < 0.001);
        let inside = vec2(50., 48.99);
        let outside = vec2(50., 49.1);
        assert!(s.pointer_move(inside));
        assert_eq!(s.hovered(), Some("pack/action"));
        assert!(s.pointer_down(inside));
        s.pointer_move(outside);
        assert_eq!(s.hovered(), None);
        assert_eq!(s.pressed(), Some("pack/action"));
        s.pointer_up(outside);
        assert_eq!(s.pressed(), None);
        assert!(s.events().next().is_none());
    }
    s.set_surface("pack/action", [0.8, 0.6, 0.1])?;
    s.set_enabled("pack/caption", false)?;
    s.set_text_color("pack/caption", [0.2, 0.25, 0.3])?;
    let mut ui = world_viewer::overlay::Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
    s.draw(&mut ui);
    assert_eq!(ui.vertices()[0][3..6], [0.8, 0.6, 0.1]);
    assert!(ui.vertices().iter().any(|v| v[3..6] == [0.2, 0.25, 0.3]));
    s.set_text("pack/action", "Craft")?;
    s.layout(Layout::new(1920, 1080, 0.875));
    assert!(s.rect("pack/action").unwrap().size.y > 29.);
    Ok(())
}

#[test]
fn fractional_plate_matches_overlay_without_escaping_parent_clip() -> Result<()> {
    use world_viewer::overlay::Overlay;
    let mut scene = tree(json!({"id":"panel","type":"Panel","size":[96,40],
        "place":{"anchor":"top_left","offset":[12.5,268.5]},
        "style":{"surface":[0.1,0.2,0.3],"border":[0.8,0.5,0.2],
                 "bevel":[[1,1,1],[0.05,0.05,0.05]]}}))?;
    let raster = |ui: &Overlay| {
        let mut img = RgbaImage::new(160, 1080);
        ui.rasterize(&mut img, &[], &RgbaImage::new(1, 1));
        img
    };
    for scale in [1., 0.875] {
        let overlay = || Overlay::scaled(glam::Mat4::IDENTITY, 160, 1080, scale);
        let mut ui = overlay();
        scene.draw(&mut ui);
        let mut direct = overlay();
        let r = scene.rect("panel").unwrap();
        r.paint(&mut direct, [0.1, 0.2, 0.3], 0.98);
        r.stroke(&mut direct, [0.8, 0.5, 0.2], ui.pixel_size().max(1.));
        r.bevel(&mut direct, [1.; 3], [0.05; 3]);
        assert!(raster(&ui) == raster(&direct), "fractional edge at {scale}");
    }
    let mut clipped = tree(json!({"id":"clip","type":"Control","clip_contents":true,
        "size":[50,50],"children":[{"id":"panel","type":"Panel","size":[40,40],
        "place":{"anchor":"top_left","offset":[25,0]},
        "style":{"border_alpha":0,"surface":[1,0,0]}}]}))?;
    let mut ui = Overlay::for_frame(glam::Mat4::IDENTITY, 160, 1080);
    clipped.draw(&mut ui);
    assert_eq!(clipped.rect("clip").unwrap().size.x, 50.);
    assert_eq!(ui.vertices().len(), 6);
    let image = raster(&ui);
    assert!(image.get_pixel(49, 10)[0] > 240);
    assert_eq!(image.get_pixel(50, 10)[0], 0);
    assert_eq!(clipped.hit_test(vec2(51., 10.)), None);
    Ok(())
}

#[test]
fn overlay_text_floor_matches_baseline_and_glyphs() -> Result<()> {
    use world_viewer::overlay::Overlay;
    static SMALL: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 14.));
    let mut a = assets();
    a.fonts.insert("small".into(), &SMALL);
    let row = json!({"id":"caption","type":"Label","text":"Pack","baseline":30,
        "size":[100,0],"style":{"font":"small","text":[1,1,1]},
        "place":{"anchor":"top_left","offset":[10,0]}});
    a.text_floor_px = Some(14.);
    let mut s = Template::compile(row.clone(), &a)?.instantiate();
    for scale in [0.5, 0.875, 1., 2.] {
        let overlay = || Overlay::scaled(glam::Mat4::IDENTITY, 1920, 1080, scale);
        let mut ui = overlay();
        s.draw(&mut ui);
        let mut direct = overlay();
        direct.label(vec2(10., 30.), "Pack", &SMALL, [1.; 3]);
        assert_eq!(
            s.rect("caption").unwrap().size.y,
            direct.text_height(&SMALL)
        );
        assert_eq!(ui.vertices(), direct.vertices());
    }
    a.text_floor_px = Some(f32::NAN);
    assert!(Template::compile(row, &a).is_err());
    Ok(())
}

#[test]
fn button_looks_follow_capture_and_inherit_each_property() -> Result<()> {
    use world_viewer::overlay::Overlay;
    let mut s = tree(
        json!({"id":"root","type":"Control","style":{"hover":{"border_alpha":0.4}},
        "children":[{"id":"row","type":"Button","size":[80,30],
        "place":{"anchor":"top_left","offset":[10,10]},
        "style":{"button":[0.1,0.1,0.1],"border":[0.3,0.3,0.3],
          "hover":{"fill":[1,0,0],"border":[0,1,0]},
          "pressed":{"fill":[0,1,0],"border":[0,0,1]},
          "disabled":{"fill":[0,0,1],"surface_alpha":0.8,"border_alpha":0}}}]}),
    )?;
    let paint = |s: &mut Scene| {
        let mut ui = Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
        s.draw(&mut ui);
        ui.vertices().to_vec()
    };
    let normal = paint(&mut s);
    assert_eq!(normal[0][2..6], [1., 0.1, 0.1, 0.1]);
    let at = vec2(30., 20.);
    s.pointer_move(at);
    let hover = paint(&mut s);
    assert_eq!(hover[0][2..6], [1., 1., 0., 0.]);
    assert_eq!(hover[6][2..6], [0.4, 0., 1., 0.]);
    s.pointer_down(at);
    let down = paint(&mut s);
    assert_eq!(down[0][2..6], [1., 0., 1., 0.]);
    assert_eq!(down[6][2..6], [1., 0., 0., 1.]);
    assert!(down[30][0] > down[6][0]); // focus ring sits inside the pressed border
    s.set_enabled("root/row", false)?;
    let disabled = paint(&mut s);
    assert_eq!(disabled.len(), 6);
    assert_eq!(disabled[0][2..6], [0.8, 0., 0., 1.]);
    assert!(
        tree(json!({"id":"bad","type":"Button","style":{"hover":{"border_alpha":1.1}}})).is_err()
    );
    assert!(tree(json!({"id":"bad","type":"Panel","style":{"border_alpha":-0.1}})).is_err());
    Ok(())
}

#[test]
fn authored_border_matches_one_overlay_unit_at_fractional_density() -> Result<()> {
    use world_viewer::overlay::Overlay;
    let mut scene = tree(json!({"id":"pack","type":"Control",
    "style":{"border_width":1,"border":[1,0,0],"surface_alpha":1,
             "surface":[0,0,0],"button":[0,0,0]},
    "children":[
        {"id":"plate","type":"Panel","size":[142,37],
         "place":{"anchor":"top_left","offset":[12.5,268.5]}},
        {"id":"row","type":"Button","size":[142,29],
         "place":{"anchor":"top_left","offset":[12.5,318.5]}}
    ]}))?;
    let overlay = || Overlay::scaled(glam::Mat4::IDENTITY, 1280, 800, 0.875 * 1080. / 800.);
    let mut ui = overlay();
    scene.draw(&mut ui);
    let mut direct = overlay();
    for path in ["pack/plate", "pack/row"] {
        let r = scene.rect(path).unwrap();
        r.paint(&mut direct, [0.; 3], 1.);
        r.stroke(&mut direct, [1., 0., 0.], 1.);
    }
    assert_eq!(ui.vertices(), direct.vertices());
    let raster = |ui: &Overlay| {
        let mut frame = RgbaImage::new(1280, 800);
        ui.rasterize(&mut frame, &[], &RgbaImage::new(1, 1));
        frame
    };
    assert!(raster(&ui) == raster(&direct));
    assert!(tree(json!({"id":"bad","type":"Panel","style":{"border_width":-1}})).is_err());
    Ok(())
}

#[test]
fn plain_button_and_artwork_share_a_draw_and_drag_capture() -> Result<()> {
    use world_viewer::{
        overlay::Overlay,
        widgets::{Buttons, Face},
    };
    let mut scene = tree(json!({"id":"pack","type":"Control","children":[
        {"id":"row","type":"Button","use_button_art":false,"size":[80,30],
         "place":{"anchor":"top_left","offset":[10,10]},
         "style":{"border_width":0,"button":[1,0,0],"pressed":{"fill":[0,1,0]}}},
        {"id":"key","type":"KeyCap","text":"K","size":[30,30],
         "place":{"anchor":"top_left","offset":[100,10]}},
        {"id":"other","type":"Button","size":[80,30],
         "place":{"anchor":"top_left","offset":[140,10]}}
    ]}))?;
    let normal = Face {
        fill: [0., 0., 1.],
        opacity: 1.,
        border: [0.; 3],
        border_width: 0.,
        text: [1.; 3],
        image: None,
    };
    let art = Buttons {
        normal,
        hover: normal,
        pressed: Face {
            fill: [0., 1., 1.],
            ..normal
        },
        disabled: normal,
    };
    let paint = |s: &mut Scene| {
        let mut ui = Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
        ui.buttons = Some(art);
        s.draw(&mut ui);
        assert_eq!(ui.buttons, Some(art));
        let mut image = RgbaImage::new(1920, 1080);
        ui.rasterize(&mut image, &[], &RgbaImage::new(1, 1));
        [30, 105, 160].map(|x| image.get_pixel(x, 20).0)
    };
    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let normal = [red, blue, blue];
    assert_eq!(paint(&mut scene), normal);
    for (path, x, down) in [
        ("pack/row", 30., [[0, 255, 0, 255], blue, blue]),
        ("pack/other", 160., [red, blue, [0, 255, 255, 255]]),
    ] {
        let inside = vec2(x, 20.);
        let outside = vec2(x, 60.);
        assert!(scene.pointer_down(inside));
        assert_eq!(paint(&mut scene), down);
        scene.pointer_move(outside);
        assert_eq!(scene.pressed(), Some(path));
        assert_eq!(paint(&mut scene), normal);
        scene.pointer_move(inside);
        assert_eq!(paint(&mut scene), down);
        scene.pointer_up(outside);
        assert!(scene.events().next().is_none());
        assert_eq!(scene.pressed(), None);
    }
    Ok(())
}

#[test]
fn meters_paint_in_order_without_relayout() -> Result<()> {
    use world_viewer::overlay::Overlay;
    let mut s = tree(json!({"id":"sheet","type":"Control","children":[
        {"id":"hp","type":"Meter","accessible_name":"Health","size":[251,13],"fill_inset":2,
         "style":{"surface":[0,0,0],"border_width":1,"border":[1,1,1],"accent":[1,0,0]}},
        {"id":"xp","type":"Meter","size":[100,2],"value":3,"cap":4,
         "place":{"anchor":"top_left","offset":[0,20]},"style":{"surface":[0,0,0],"accent":[0,1,0]}},
        {"id":"review","type":"Panel","size":[60,30],"style":{"surface":[0,0,1],"surface_alpha":0.5,"border_alpha":0}}
    ]}))?;
    let overlay = || Overlay::scaled(glam::Mat4::IDENTITY, 1920, 1080, 0.875);
    for (v, cap, fraction) in [
        (25., 100., 0.25),
        (120., 100., 1.),
        (-1., 100., 0.),
        (10., 0., 0.),
    ] {
        s.set_value("sheet/hp", v, cap)?;
        let mut ui = overlay();
        s.draw(&mut ui);
        let mut direct = overlay();
        let hp = s.rect("sheet/hp").unwrap();
        hp.paint(&mut direct, [0.; 3], 1.);
        hp.stroke(&mut direct, [1.; 3], 1.);
        if fraction > 0. {
            direct.rect(vec2(2., 2.), vec2(247. * fraction, 9.), [1., 0., 0.], 1.);
        }
        direct.rect(vec2(0., 20.), vec2(100., 2.), [0.; 3], 1.);
        direct.rect(vec2(0., 20.), vec2(75., 2.), [0., 1., 0.], 1.);
        direct.rect(Vec2::ZERO, vec2(60., 30.), [0., 0., 1.], 0.5);
        assert_eq!(ui.vertices(), direct.vertices());
        let info = s.semantics();
        assert_eq!(info["nodes"][0]["role"], "meter");
        assert_eq!(info["nodes"][0]["value"], json!(fraction * cap));
    }
    assert!(s.set_value("sheet/review", 1., 2.).is_err());
    assert!(s.set_value("sheet/hp", f32::NAN, 2.).is_err());
    assert!(tree(json!({"id":"bad","type":"Meter","cap":-1})).is_err());
    Ok(())
}

#[test]
fn one_detail_card_resizes_and_queries_overlapping_controls() -> Result<()> {
    let mut s = tree(
        json!({"id":"sheet","type":"Control","mouse_filter":"ignore","children":[
            {"id":"card","type":"Button","size":[533,88]},
            {"id":"key","type":"Button","size":[40,30],"place":{"anchor":"top_left","offset":[350,430]}},
            {"id":"decoration","type":"Panel","mouse_filter":"ignore","size":[900,540]}
        ]}),
    )?;
    let l = Layout::new(1920, 1080, 1.);
    let p = vec2(360., 440.);
    for rows in [3, 4, 5, 6, 7, 3] {
        let h = 88. + 37. * (7 - rows) as f32;
        s.set_size("sheet/card", vec2(533., h))?;
        s.set_offset("sheet/card", vec2(338., 496. - h))?;
        s.layout(l);
        let card = s.rect("sheet/card").unwrap();
        assert_eq!(card.at, vec2(338., 496. - h));
        assert_eq!(card.size, vec2(533., h));
        assert_eq!(s.hit_test(p), Some("sheet/key"));
        assert_eq!(
            s.hit_test_all(p).collect::<Vec<_>>(),
            ["sheet/key", "sheet/card"]
        );
        assert_eq!(s.hit_test(card.at - Vec2::Y), None);
    }
    s.set_enabled("sheet/key", false)?;
    s.layout(l);
    assert_eq!(s.hit_test_all(p).collect::<Vec<_>>(), ["sheet/card"]);
    assert!(s.set_size("sheet/card", vec2(-1., 1.)).is_err());
    assert!(s.set_offset("sheet/card", Vec2::NAN).is_err());
    let mut stack =
        tree(json!({"id":"stack","type":"VBox","children":[{"id":"a","type":"Panel"}]}))?;
    assert!(stack.set_offset("stack/a", Vec2::ZERO).is_err());
    Ok(())
}

#[test]
fn art_region_and_scene_frame_match_cover() -> Result<()> {
    use world_viewer::{
        overlay::Overlay,
        widgets::{ArtBook, Rect},
    };
    let book = ArtBook::new(&[RgbaImage::new(200, 20), RgbaImage::new(160, 100)]);
    assert_eq!(book.region(1), Some(Rect::new(0., 20., 160., 100.)));
    assert_eq!(book.region(2), None);
    let size = vec2(882., 70.);
    let focus = vec2(0.5, 0.42);
    let mut a = assets();
    a.frames
        .insert("band".into(), book.cover_image(1, size, focus).unwrap());
    assert!(book.cover_image(1, Vec2::ZERO, focus).is_none());
    let mut s = Template::compile(
        json!({"id":"art","type":"Panel","size":size,"style":{"frame":"band"}}),
        &a,
    )?
    .instantiate();
    let mut actual = Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
    s.draw(&mut actual);
    let mut expected = Overlay::for_frame(glam::Mat4::IDENTITY, 1920, 1080);
    book.cover(&mut expected, 1, Rect::new(0., 0., 882., 70.), focus);
    assert_eq!(actual.vertices().len(), 6);
    assert_eq!(actual.vertices(), expected.vertices());
    Ok(())
}

#[test]
fn accessible_ranges_and_toggles_use_the_same_input_state() -> Result<()> {
    for rtl in [false, true] {
        let mut scene = tree(json!({"type":"VBox","id":"form","size":[480,280],
        "direction":if rtl {"rtl"} else {"ltr"},
        "children":[
            {"type":"Button","id":"input","checked":false,"text":"Mute"},
            {"type":"Meter","id":"gain","step":3,"value":5,"cap":10,"custom_minimum":[240,30],"accessible_name":"Gain"},
            {"type":"Meter","id":"peak","cap":100,"value":60,"custom_minimum":[240,30]},
            {"type":"Tabs","id":"options","children":[
                {"type":"Control","id":"audio","tab_title":"Audio"},
                {"type":"Control","id":"video","tab_title":"Graphics"}
            ]}
        ]}))?;
        scene.layout(Layout::new(960, 640, 1.));
        assert!(scene.focus_path("form/input"));
        assert!(scene.navigate(Navigation::Submit));
        assert_eq!(scene.events().next().unwrap().value, Some(1.));
        let r = scene.rect("form/input").unwrap();
        scene.pointer_down(r.center());
        scene.pointer_up(r.center());
        assert_eq!(scene.events().next().unwrap().value, Some(0.));
        scene.set_checked("form/input", true)?;
        assert!(!scene.focus_path("form/peak"));
        assert!(scene.focus_path("form/gain"));
        scene.navigate(if rtl {
            Navigation::Left
        } else {
            Navigation::Right
        });
        assert_eq!(scene.events().next().unwrap().value, Some(9.));
        assert!(scene.slide_step("form/gain", true));
        assert!(scene.slide_step("form/gain", false));
        assert_eq!(
            scene.events().map(|e| e.value.unwrap()).collect::<Vec<_>>(),
            [10., 9.]
        );
        assert!(!scene.slide_to("form/gain", f32::NAN));
        let r = scene.rect("form/gain").unwrap();
        let sign = if rtl { -1. } else { 1. };
        let low = r.center() - Vec2::X * sign * r.size.x * 0.49;
        assert!(scene.pointer_down(low));
        assert!(scene.pointer_move(low + Vec2::X * r.size.x * sign * 2.));
        assert!(scene.pointer_up(low + Vec2::X * r.size.x * sign * 2.));
        assert_eq!(
            scene.events().map(|e| e.value.unwrap()).collect::<Vec<_>>(),
            [0., 10.]
        );
        scene.set_enabled("form/gain", false)?;
        assert!(!scene.slide_step("form/gain", false));
        assert!(scene.select_tab("form/options", 1));
        assert!(scene.rect("form/options/video").is_some());
        let doc = scene.semantics();
        let nodes = doc["nodes"].as_array().unwrap();
        let item = |role: &str| nodes.iter().find(|v| v["role"] == role).unwrap();
        assert_eq!(item("checkbox")["checked"], true);
        assert_eq!(item("slider")["enabled"], false);
        assert_eq!(item("meter")["value"].as_f64(), Some(60.));
        assert_eq!(item("tabs")["tabs"][1]["name"], "Graphics");
        assert_eq!(item("tabs")["tabs"][1]["selected"], true);
    }
    for doc in [
        json!({"type":"Meter","id":"m","step":0}),
        json!({"type":"Button","id":"m","step":1}),
        json!({"type":"Meter","id":"m","checked":false}),
        json!({"type":"Meter","id":"m","step":2,"cap":1}),
    ] {
        assert!(tree(doc).is_err());
    }
    Ok(())
}
