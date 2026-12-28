//! Styled button faces per pointer state across clickable engine controls, checked on real pixels.
//! Set GW_BUTTON_PREVIEWS to a directory to keep button-states.png.
use glam::{Vec2, Vec3, vec2};
use image::{Rgba, RgbaImage};
use std::sync::LazyLock;
use world_viewer::{
    action_strip::{Slot, Strip},
    font::{FONT, Type},
    landscape::{Camera, Landscape},
    overlay::srgb,
    panel::{ButtonFeedback, Panel},
    renderer::Renderer,
    widgets::{
        ArtBook, Buttons, Face, Rect, State, Theme,
        collection::Rows,
        confirmation::Dialog,
        guide::{Group, Guide},
        stats::{Stat, Table},
    },
};

static HEADING: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 24.));
static SMALL: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 15.));
static PREVIEW_HEADING: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 22.));
static PREVIEW_SMALL: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 14.));
static CAPTION: LazyLock<Type> = LazyLock::new(|| Type::new(FONT, 13.));

fn theme() -> Theme {
    Theme {
        surface: [0.02, 0.03, 0.05],
        raised: [0.06, 0.08, 0.12],
        border: [0.18, 0.22, 0.28],
        accent: [0.92, 0.72, 0.28],
        text: [0.91, 0.89, 0.84],
        muted: [0.42, 0.46, 0.52],
        positive: [0.22, 0.78, 0.42],
        heading: &HEADING,
        small: &SMALL,
    }
}

fn plain_maps() -> [[&'static [u8]; 3]; 6] {
    let png = |pixel: [u8; 4]| -> &'static [u8] {
        let mut out = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(512, 512, Rgba(pixel))
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner().leak()
    };
    [[
        png([40, 44, 50, 255]),
        png([128, 128, 255, 255]),
        png([255, 220, 0, 255]),
    ]; 6]
}

fn ground() -> (Vec<[f32; 9]>, Vec<u32>) {
    let v = [[-20., -20.], [20., -20.], [-20., 20.], [20., 20.]]
        .map(|[x, z]| [x, 0., z, 0.1, 0.1, 0.1, 0., x, z]);
    (v.to_vec(), vec![0, 2, 1, 1, 2, 3])
}

fn near(pixel: [u8; 4], rgb: [u8; 3]) -> bool {
    pixel[3] == 255 && (0..3).all(|i| pixel[i].abs_diff(rgb[i]) <= 2)
}

fn crop(image: &RgbaImage, b: Rect) -> Vec<[u8; 4]> {
    let x0 = (b.at.x.round() as u32).min(image.width());
    let y0 = (b.at.y.round() as u32).min(image.height());
    let x1 = ((b.at.x + b.size.x).round() as u32).min(image.width());
    let y1 = ((b.at.y + b.size.y).round() as u32).min(image.height());
    let mut out = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
    for y in y0..y1 {
        for x in x0..x1 {
            out.push(image.get_pixel(x, y).0);
        }
    }
    out
}

fn count_near(pixels: &[[u8; 4]], rgb: [u8; 3]) -> usize {
    pixels.iter().filter(|p| near(**p, rgb)).count()
}

fn loud_style() -> Buttons {
    Buttons {
        normal: Face {
            fill: [1., 0., 0.],
            opacity: 1.,
            border: [1., 1., 0.],
            border_width: 2.,
            text: [1., 1., 1.],
            image: None,
        },
        hover: Face {
            fill: [0., 1., 0.],
            opacity: 1.,
            border: [0., 1., 1.],
            border_width: 2.,
            text: [1., 1., 0.],
            image: None,
        },
        pressed: Face {
            fill: [0., 0., 1.],
            opacity: 1.,
            border: [1., 0., 1.],
            border_width: 2.,
            text: [0., 1., 1.],
            image: None,
        },
        disabled: Face {
            fill: srgb(0x808080),
            opacity: 1.,
            border: [1., 1., 1.],
            border_width: 2.,
            text: srgb(0x404040),
            image: None,
        },
    }
}

fn assert_state_colors(pixels: &[[u8; 4]], b: Rect, state: State, what: &str) {
    let area = (b.size.x * b.size.y) as usize;
    let perim = (b.size.x + b.size.y) as usize;
    let (fill, border) = match state {
        State::Normal => ([255, 0, 0], [255, 255, 0]),
        State::Hover => ([0, 255, 0], [0, 255, 255]),
        State::Pressed => ([0, 0, 255], [255, 0, 255]),
        State::Disabled => ([128, 128, 128], [255, 255, 255]),
    };
    assert!(
        count_near(pixels, fill) > area / 4,
        "{what} in {state:?} missing fill {fill:?}"
    );
    assert!(
        count_near(pixels, border) >= perim,
        "{what} in {state:?} missing border {border:?}"
    );
    for other in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [128, 128, 128]] {
        if other != fill {
            assert_eq!(
                count_near(pixels, other),
                0,
                "{what} in {state:?} leaked {other:?}"
            );
        }
    }
}

#[test]
fn the_default_look_is_unchanged() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    // This fixture samples a fixed 1008 x 630 design grid.
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    let t = theme();
    let slots = [
        Slot {
            action: 0u8,
            key: "1",
            title: "Strike",
            hint: "Hit",
            available_at: 0,
            enabled: true,
        },
        Slot {
            action: 1,
            key: "2",
            title: "Ward",
            hint: "Block",
            available_at: 250,
            enabled: true,
        },
        Slot {
            action: 2,
            key: "3",
            title: "Leap",
            hint: "Far",
            available_at: 0,
            enabled: false,
        },
    ];
    let strip = Strip {
        bounds: Rect::new(20., 500., 360., 48.),
        slots: &slots,
        now: 100,
    };
    let dialog = Dialog {
        bounds: Rect::new(520., 360., 420., 180.),
    };
    let rows = Rows {
        first: Rect::new(20., 260., 240., 32.),
        gap: 4.,
    };
    let mut table = Table::<4>::default();
    table.update(vec![
        Stat::new("a", "Strength", 14, ""),
        Stat::new("b", "Craft", 9, "").progress(5, Some(10)),
    ]);
    let paint_controls = |ui: &mut world_viewer::overlay::Overlay| {
        ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.01, 0.015, 0.02], 1.);
        t.key(ui, Rect::new(20., 20., 80., 28.), "Esc", false);
        t.key(ui, Rect::new(110., 20., 80., 28.), "Esc", true);
        t.tab(ui, Rect::new(20., 60., 160., 36.), "1", "Skills", false, false);
        t.tab(ui, Rect::new(190., 60., 160., 36.), "2", "Gear", false, true);
        t.tab(ui, Rect::new(360., 60., 160., 36.), "3", "Lore", true, false);
        t.prompt(ui, Rect::new(20., 110., 150., 32.), "Enter", "Confirm", false);
        t.prompt(ui, Rect::new(180., 110., 150., 32.), "Enter", "Confirm", true);
        t.check_button(ui, Rect::new(20., 160., 40., 40.), false);
        t.check_button(ui, Rect::new(70., 160., 40., 40.), true);
        strip.draw(ui, &t, Some(strip.bounds_of(0).unwrap().center()));
        dialog.draw(
            ui,
            &t,
            Some(dialog.buttons()[1].center()),
            "Leave?",
            "Unsaved work",
            ["No", "Yes"],
        );
        table.draw(ui, &t, rows, Some(rows.bounds(1).center()));
    };

    scene.draw(&r, None, Vec3::ZERO, camera, paint_controls);
    let default_sheet = r.readback()?;
    // Spot-check traditional unstyled colours: prompt idle draws no fill, check_button is green.
    assert!(default_sheet.get_pixel(140, 120).0[2] < 50);
    assert!(
        default_sheet.get_pixel(75, 168).0[1] > default_sheet.get_pixel(25, 168).0[1] + 40,
        "default check_button hover stayed green"
    );

    // Holding primary press with buttons: None must not alter a single pixel.
    scene.pressed = true;
    scene.draw(&r, None, Vec3::ZERO, camera, paint_controls);
    assert!(r.readback()? == default_sheet, "pressed leaked into buttons: None");

    // Turning a style on changes the sheet, and clearing it restores every byte.
    scene.buttons = Some(loud_style());
    scene.draw(&r, None, Vec3::ZERO, camera, paint_controls);
    assert!(r.readback()? != default_sheet);
    scene.buttons = None;
    scene.pressed = false;
    scene.draw(&r, None, Vec3::ZERO, camera, paint_controls);
    assert!(r.readback()? == default_sheet);

    let guide = Guide {
        title: "Controls",
        language: "English",
        close: "Close",
        footer: "Press F1 at any time",
        groups: [
            Group {
                title: "Movement",
                rows: vec![("WASD", "Walk")],
            },
            Group {
                title: "Panels",
                rows: vec![("Esc", "Back")],
            },
        ],
    };
    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        guide.draw(ui, &t, 0, Some(vec2(820., 126.)));
    });
    let default_guide = r.readback()?;
    scene.pressed = true;
    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        guide.draw(ui, &t, 0, Some(vec2(820., 126.)));
    });
    assert!(r.readback()? == default_guide);
    Ok(())
}

#[test]
fn each_state_has_its_own_look() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    // This fixture samples a fixed 1008 x 630 design grid.
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    let mut style = loud_style();
    for state in [&mut style.normal, &mut style.hover, &mut style.pressed, &mut style.disabled] {
        state.border_width = 4.;
    }
    let states = [
        (State::Normal, [255, 0, 0], [255, 255, 0]),
        (State::Hover, [0, 255, 0], [0, 255, 255]),
        (State::Pressed, [0, 0, 255], [255, 0, 255]),
        (State::Disabled, [128, 128, 128], [255, 255, 255]),
    ];
    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.; 3], 1.);
        for (i, (state, _, _)) in states.iter().enumerate() {
            let x = 40. + i as f32 * 220.;
            style.draw(ui, Rect::new(x, 60., 180., 64.), *state);
            style.button(ui, Rect::new(x, 160., 180., 64.), "H", &SMALL, *state);
        }
    });
    let img = r.readback()?;
    for (i, (state, fill, border)) in states.iter().enumerate() {
        let x = 40 + i as u32 * 220;
        let centre = img.get_pixel(x + 90, 60 + 32).0;
        assert!(near(centre, *fill), "{state:?} centre {centre:?} != {fill:?}");
        for (ex, ey) in [(x + 1, 92), (x + 178, 92), (x + 90, 61), (x + 90, 122)] {
            let edge = img.get_pixel(ex, ey).0;
            assert!(near(edge, *border), "{state:?} edge ({ex},{ey}) {edge:?} != {border:?}");
        }
    }
    // Pressed shifts the label 1 design unit lower than Normal and Hover.
    let label_top = |col: u32, fill: [u8; 3]| {
        (166..218)
            .find(|&y| (col + 8..col + 172).any(|x| !near(img.get_pixel(x, y).0, fill)))
            .expect("visible glyph")
    };
    let top_normal = label_top(40, [255, 0, 0]);
    let top_hover = label_top(260, [0, 255, 0]);
    let top_pressed = label_top(480, [0, 0, 255]);
    assert_eq!(top_normal, top_hover);
    assert_eq!(top_pressed, top_normal + 1);
    Ok(())
}

#[test]
fn every_engine_control_shows_hover_and_pressed() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    // This fixture samples a fixed 1008 x 630 design grid.
    scene.interface_scale = 1080. / 630.;
    scene.buttons = Some(loud_style());
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    let t = theme();

    let mut check_three = |name: &str,
                           bounds: Rect,
                           draw: &dyn Fn(&mut world_viewer::overlay::Overlay, Option<Vec2>)|
     -> anyhow::Result<()> {
        let inside = Some(bounds.center());
        let outside = Some(vec2(2., 2.));
        let mut shots = Vec::new();
        for (cursor, pressed, expected) in [
            (outside, false, State::Normal),
            (outside, true, State::Normal),
            (inside, false, State::Hover),
            (inside, true, State::Pressed),
        ] {
            scene.pressed = pressed;
            scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
                ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.01; 3], 1.);
                draw(ui, cursor);
            });
            let pixels = crop(&r.readback()?, bounds);
            assert_state_colors(&pixels, bounds, expected, name);
            shots.push(pixels);
        }
        assert_eq!(shots[0], shots[1], "{name} outside changed on press");
        assert_ne!(shots[0], shots[2], "{name} hover matched normal");
        assert_ne!(shots[2], shots[3], "{name} pressed matched hover");
        assert_ne!(shots[0], shots[3], "{name} pressed matched normal");
        Ok(())
    };

    let key_rect = Rect::new(60., 60., 130., 38.);
    check_three("Theme::key", key_rect, &|ui, c| {
        t.key(ui, key_rect, "Craft", c.is_some_and(|p| key_rect.contains(p)));
    })?;

    let tab_rect = Rect::new(60., 60., 180., 40.);
    check_three("Theme::tab", tab_rect, &|ui, c| {
        t.tab(
            ui,
            tab_rect,
            "1",
            "Skills",
            false,
            c.is_some_and(|p| tab_rect.contains(p)),
        );
    })?;

    let prompt_rect = Rect::new(60., 60., 180., 38.);
    check_three("Theme::prompt", prompt_rect, &|ui, c| {
        t.prompt(
            ui,
            prompt_rect,
            "Enter",
            "Confirm",
            c.is_some_and(|p| prompt_rect.contains(p)),
        );
    })?;

    let check_rect = Rect::new(60., 60., 48., 48.);
    check_three("Theme::check_button", check_rect, &|ui, c| {
        t.check_button(ui, check_rect, c.is_some_and(|p| check_rect.contains(p)));
    })?;

    let dialog = Dialog {
        bounds: Rect::new(294., 220., 420., 180.),
    };
    let [cancel_rect, accept_rect] = dialog.buttons();
    check_three("Dialog::Cancel", cancel_rect, &|ui, c| {
        dialog.draw(ui, &t, c, "Leave?", "Unsaved work", ["No", "Yes"]);
    })?;
    check_three("Dialog::Accept", accept_rect, &|ui, c| {
        dialog.draw(ui, &t, c, "Leave?", "Unsaved work", ["No", "Yes"]);
    })?;

    let guide = Guide {
        title: "Controls",
        language: "English",
        close: "Close",
        footer: "Press F1 at any time",
        groups: [
            Group {
                title: "Movement",
                rows: vec![("WASD", "Walk")],
            },
            Group {
                title: "Panels",
                rows: vec![("Esc", "Back")],
            },
        ],
    };
    let guide_lang = Rect::new(595., 108., 166., 36.);
    let guide_close = Rect::new(771., 108., 132., 36.);
    check_three("Guide::Language", guide_lang, &|ui, c| {
        guide.draw(ui, &t, 0, c);
    })?;
    check_three("Guide::Close", guide_close, &|ui, c| {
        guide.draw(ui, &t, 0, c);
    })?;

    let rows = Rows {
        first: Rect::new(80., 120., 260., 36.),
        gap: 6.,
    };
    let mut table = Table::<4>::default();
    table.update(vec![
        Stat::new("a", "Strength", 14, ""),
        Stat::new("b", "Craft", 9, "").progress(5, Some(10)),
    ]);
    check_three("stats::Table::row", rows.bounds(1), &|ui, c| {
        table.draw(ui, &t, rows, c);
    })?;

    // Action strip covers all four states: Normal, Hover, Pressed, and Disabled (both !enabled and cooling).
    let slots = [
        Slot {
            action: 0u8,
            key: "1",
            title: "Strike",
            hint: "Close blow",
            available_at: 0,
            enabled: true,
        },
        Slot {
            action: 1,
            key: "2",
            title: "Ward",
            hint: "Cooling",
            available_at: 250,
            enabled: true,
        },
        Slot {
            action: 2,
            key: "3",
            title: "Leap",
            hint: "Blocked",
            available_at: 0,
            enabled: false,
        },
    ];
    let strip = Strip {
        bounds: Rect::new(120., 260., 420., 50.),
        slots: &slots,
        now: 100,
    };
    let b0 = strip.bounds_of(0).unwrap();
    let b1 = strip.bounds_of(1).unwrap();
    let b2 = strip.bounds_of(2).unwrap();
    check_three("Strip::ready", b0, &|ui, c| strip.draw(ui, &t, c))?;

    for (label, b) in [("Strip::cooling", b1), ("Strip::disabled", b2)] {
        for (cursor, pressed) in [(None, false), (Some(b.center()), false), (Some(b.center()), true)]
        {
            scene.pressed = pressed;
            scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
                ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.01; 3], 1.);
                strip.draw(ui, &t, cursor);
            });
            let pixels = crop(&r.readback()?, b);
            assert_state_colors(&pixels, b, State::Disabled, label);
        }
    }

    // Software Panel + ButtonFeedback: normal, paint_hover, and pressed paint all differ.
    let accent = [240, 195, 109, 255];
    let make_panel = |cursor: [u32; 2]| {
        let mut p = Panel::new(RgbaImage::from_pixel(200, 80, Rgba([22, 30, 40, 255])), cursor);
        p.fill([20, 16, 140, 40], [36, 48, 62, 255]);
        p.text([20, 16, 140, 40], "Start", 20., [238, 232, 220, 255], true);
        p.zone([20, 16, 140, 40], 1u8);
        p
    };
    let feedback = ButtonFeedback::default();
    let mut normal_panel = make_panel([2, 2]);
    feedback.paint_hover(&mut normal_panel, accent);
    feedback.paint(&mut normal_panel, accent);

    let mut hover_panel = make_panel([80, 36]);
    feedback.paint_hover(&mut hover_panel, accent);
    feedback.paint(&mut hover_panel, accent);

    let mut pressed_panel = make_panel([80, 36]);
    let mut held = ButtonFeedback::default();
    held.press(&pressed_panel);
    held.paint_hover(&mut pressed_panel, accent);
    held.paint(&mut pressed_panel, accent);

    assert_ne!(normal_panel.pixels, hover_panel.pixels);
    assert_ne!(hover_panel.pixels, pressed_panel.pixels);
    assert_ne!(normal_panel.pixels, pressed_panel.pixels);
    assert_eq!(hover_panel.pixels.get_pixel(20, 16).0, accent);
    assert_eq!(pressed_panel.pixels.get_pixel(80, 55).0, accent);
    Ok(())
}

#[test]
fn a_face_can_carry_an_image() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), false, true);
    // This fixture samples a fixed 1008 x 630 design grid.
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    // Stack two images so the ArtBook texture is non-square (24 x 48) and index 1 sits below 0.
    let spacer = RgbaImage::from_pixel(24, 24, Rgba([30, 30, 30, 255]));
    let frame = RgbaImage::from_fn(24, 24, |x, y| {
        let left = x < 6;
        let right = x >= 18;
        let top = y < 6;
        let bottom = y >= 18;
        Rgba(match (left, right, top, bottom) {
            (true, _, true, _) => [255, 0, 0, 255],
            (_, true, true, _) => [0, 255, 0, 255],
            (true, _, _, true) => [0, 0, 255, 255],
            (_, true, _, true) => [255, 255, 0, 255],
            (true, _, _, _) | (_, true, _, _) | (_, _, true, _) | (_, _, _, true) => {
                [255, 255, 255, 255]
            }
            _ => [0, 255, 255, 255],
        })
    });
    let book = ArtBook::new(&[spacer, frame]);
    scene.set_art(&r, &[RgbaImage::new(1, 1)], &book.pixels);

    let plain = |v: u32| Face {
        fill: srgb(v),
        opacity: 1.,
        border: srgb(0x444444),
        border_width: 0.,
        text: [1.; 3],
        image: None,
    };
    let mut style = Buttons {
        normal: plain(0x20242A),
        hover: plain(0x20242A),
        pressed: plain(0x14181D),
        disabled: plain(0x181B20),
    };
    style.hover.image = Some(book.image(1, 6., 6.));
    scene.buttons = Some(style);

    let dst = Rect::new(100., 100., 180., 60.);
    for state in [State::Normal, State::Hover, State::Pressed, State::Disabled] {
        scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
            ui.rect(Vec2::ZERO, vec2(1008., 630.), [0.; 3], 1.);
            style.draw(ui, dst, state);
        });
        let img = r.readback()?;
        let pixels = crop(&img, dst);
        if state != State::Hover {
            for loud in [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [0, 255, 255]] {
                assert_eq!(
                    count_near(&pixels, loud),
                    0,
                    "hover image bled into {state:?}"
                );
            }
            continue;
        }
        // Corners remain 6 x 6 pixels even though dst is stretched 7.5x wide and 2.5x tall.
        assert!(near(img.get_pixel(102, 102).0, [255, 0, 0]), "top-left corner");
        assert!(near(img.get_pixel(277, 102).0, [0, 255, 0]), "top-right corner");
        assert!(near(img.get_pixel(102, 157).0, [0, 0, 255]), "bottom-left corner");
        assert!(near(img.get_pixel(277, 157).0, [255, 255, 0]), "bottom-right corner");
        assert!(near(img.get_pixel(190, 130).0, [0, 255, 255]), "stretched centre");
        // Just past the 6 px corner margin, edges are already white rather than stretched corner colour.
        assert!(near(img.get_pixel(112, 102).0, [255, 255, 255]), "top edge unstretched");
        assert!(near(img.get_pixel(102, 112).0, [255, 255, 255]), "left edge unstretched");
        assert!(near(img.get_pixel(268, 102).0, [255, 255, 255]), "top-right edge unstretched");
        assert!(near(img.get_pixel(112, 157).0, [255, 255, 255]), "bottom edge unstretched");
    }
    Ok(())
}

#[test]
fn preview_of_button_states() -> anyhow::Result<()> {
    let mut r = Renderer::headless()?;
    r.resize_frame(960, 600);
    let (v, idx) = ground();
    let mut scene = Landscape::configured(&r, &v, &idx, &plain_maps(), true, true);
    // This fixture samples a fixed 1008 x 630 design grid.
    scene.interface_scale = 1080. / 630.;
    let camera = Camera::Map {
        heading: 0.,
        span: 40.,
    };
    let t = Theme {
        surface: srgb(0x212E3D),
        raised: srgb(0x31455B),
        border: srgb(0x4A6178),
        accent: srgb(0xF0C36D),
        text: srgb(0xEFECE4),
        muted: srgb(0x7B8C9E),
        positive: srgb(0x52C47C),
        heading: &PREVIEW_HEADING,
        small: &PREVIEW_SMALL,
    };
    let style = Buttons::from_theme(&t);
    scene.buttons = Some(style);

    let cols = [196., 392., 588., 784.];
    let col_w = 180.;
    let strip_y = 368.;

    // Render hovered and pressed action-strip slots first so their floating tooltips do not
    // cover neighbouring grid rows, then composite their rendered slot pixels into the sheet.
    let render_strip_cell = |col_x: f32, pressed: bool| -> anyhow::Result<(u32, u32, RgbaImage)> {
        let slot = [Slot {
            action: 0u8,
            key: "1",
            title: "Strike",
            hint: "Close blow",
            available_at: 0,
            enabled: true,
        }];
        let bounds = Rect::new(col_x, strip_y, col_w, 46.);
        let strip = Strip {
            bounds,
            slots: &slot,
            now: 100,
        };
        scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
            ui.pressed = pressed;
            Rect::new(0., 0., 1008., 630.).paint(ui, srgb(0x111821), 1.);
            Rect::new(36., strip_y - 6., 936., 58.).paint(ui, srgb(0x16202C), 0.72);
            strip.draw(ui, &t, Some(bounds.center()));
        });
        let full = r.readback()?;
        let scale = 960. / 1008.;
        let px = (col_x * scale).floor() as u32;
        let py = ((strip_y - 2.) * scale).floor() as u32;
        let pw = ((col_w + 2.) * scale).ceil() as u32;
        let ph = (50. * scale).ceil() as u32;
        let sub = image::imageops::crop_imm(&full, px, py, pw, ph).to_image();
        Ok((px, py, sub))
    };
    let hover_slot = render_strip_cell(cols[1], false)?;
    let pressed_slot = render_strip_cell(cols[2], true)?;

    scene.draw(&r, None, Vec3::ZERO, camera, |ui| {
        Rect::new(0., 0., 1008., 630.).shade(ui, srgb(0x141D27), srgb(0x0B1016));
        let card = Rect::new(20., 16., 968., 598.);
        t.panel(ui, card);
        card.inset(2.).paint(ui, srgb(0x111821), 1.);
        Rect::new(22., 18., 964., 52.).shade(ui, srgb(0x1C2836), srgb(0x111821));

        ui.label(vec2(42., 50.), "Button states", t.heading, t.accent);
        for (i, (caption, color)) in [
            ("NORMAL", t.text),
            ("HOVER", t.accent),
            ("PRESSED", t.accent),
            ("DISABLED", t.muted),
        ]
        .iter()
        .enumerate()
        {
            t.center(
                ui,
                vec2(cols[i] + col_w * 0.5, 49.),
                caption,
                &CAPTION,
                *color,
            );
        }
        t.rule(ui, vec2(38., 68.), 932.);

        let row_specs: [(&str, f32, f32); 7] = [
            ("Button", 86., 38.),
            ("Key / Dialog", 154., 38.),
            ("Prompt / Guide", 222., 38.),
            ("Tab", 290., 40.),
            ("Action slot", strip_y, 46.),
            ("Stat row", 438., 60.),
            ("Check button", 530., 44.),
        ];
        for (idx, &(label, y, h)) in row_specs.iter().enumerate() {
            if idx % 2 == 0 {
                Rect::new(36., y - 6., 936., h + 12.).paint(ui, srgb(0x16202C), 0.72);
            }
            ui.label(
                vec2(44., y + h * 0.5 + 5.),
                label,
                t.small,
                t.text,
            );
        }

        let na = |ui: &mut world_viewer::overlay::Overlay, y: f32, h: f32| {
            t.center(
                ui,
                vec2(cols[3] + col_w * 0.5, y + h * 0.5 + 4.),
                "—",
                &CAPTION,
                t.muted,
            );
        };

        // 1. Plain styled Buttons::button (all four states)
        for (c, state) in [State::Normal, State::Hover, State::Pressed, State::Disabled]
            .into_iter()
            .enumerate()
        {
            style.button(
                ui,
                Rect::new(cols[c], 86., col_w, 38.),
                "Confirm",
                t.small,
                state,
            );
        }

        // 2. Theme::key (used standalone and for Confirmation::Dialog buttons)
        for (c, (active, pressed)) in [(false, false), (true, false), (true, true)]
            .into_iter()
            .enumerate()
        {
            ui.pressed = pressed;
            t.key(ui, Rect::new(cols[c], 154., col_w, 38.), "Accept", active);
        }
        na(ui, 154., 38.);

        // 3. Theme::prompt (used standalone and for Guide buttons)
        for (c, (hover, pressed)) in [(false, false), (true, false), (true, true)]
            .into_iter()
            .enumerate()
        {
            ui.pressed = pressed;
            t.prompt(
                ui,
                Rect::new(cols[c], 222., col_w, 38.),
                "F2",
                "English",
                hover,
            );
        }
        na(ui, 222., 38.);

        // 4. Theme::tab
        for (c, (hover, pressed)) in [(false, false), (true, false), (true, true)]
            .into_iter()
            .enumerate()
        {
            ui.pressed = pressed;
            t.tab(
                ui,
                Rect::new(cols[c], 290., col_w, 40.),
                "1",
                "Skills",
                false,
                hover,
            );
        }
        na(ui, 290., 40.);

        // 5. action_strip::Strip (Normal & Cooling/Disabled drawn directly; Hover & Pressed blitted cleanly)
        ui.pressed = false;
        let ready_slot = [Slot {
            action: 0u8,
            key: "1",
            title: "Strike",
            hint: "",
            available_at: 0,
            enabled: true,
        }];
        Strip {
            bounds: Rect::new(cols[0], strip_y, col_w, 46.),
            slots: &ready_slot,
            now: 100,
        }
        .draw(ui, &t, None);

        let cooling_slot = [Slot {
            action: 0u8,
            key: "1",
            title: "Strike",
            hint: "",
            available_at: 1600,
            enabled: true,
        }];
        Strip {
            bounds: Rect::new(cols[3], strip_y, col_w, 46.),
            slots: &cooling_slot,
            now: 100,
        }
        .draw(ui, &t, None);

        // 6. widgets::stats::Table (two-row mini table; row 1 shows Normal, Hover, Pressed)
        let mut stats_table = Table::<2>::default();
        stats_table.update(vec![
            Stat::new("a", "Strength", 14, ""),
            Stat::new("b", "Craft", 9, "").progress(6, Some(10)),
        ]);
        for (c, (hover, pressed)) in [(false, false), (true, false), (true, true)]
            .into_iter()
            .enumerate()
        {
            ui.pressed = pressed;
            let layout = Rows {
                first: Rect::new(cols[c], 438., col_w, 28.),
                gap: 4.,
            };
            let cursor = hover.then(|| layout.bounds(1).center());
            stats_table.draw(ui, &t, layout, cursor);
        }
        na(ui, 438., 60.);

        // 7. Theme::check_button
        for (c, (hover, pressed)) in [(false, false), (true, false), (true, true)]
            .into_iter()
            .enumerate()
        {
            ui.pressed = pressed;
            t.check_button(
                ui,
                Rect::new(cols[c] + (col_w - 44.) * 0.5, 530., 44., 44.),
                hover,
            );
        }
        na(ui, 530., 44.);
        ui.pressed = false;
    });

    let mut sheet = r.readback()?;
    for (px, py, sub) in [hover_slot, pressed_slot] {
        image::imageops::replace(&mut sheet, &sub, i64::from(px), i64::from(py));
    }
    assert_eq!(sheet.dimensions(), (960, 600));

    // Verify all four columns on row 0 differ visually.
    let scale = 960. / 1008.;
    let samples: Vec<_> = cols
        .iter()
        .map(|&cx| {
            image::imageops::crop_imm(
                &sheet,
                (cx * scale) as u32,
                (86. * scale) as u32,
                (col_w * scale) as u32,
                (38. * scale) as u32,
            )
            .to_image()
        })
        .collect();
    for i in 0..samples.len() {
        for j in i + 1..samples.len() {
            assert!(samples[i] != samples[j], "preview columns {i} and {j} identical");
        }
    }

    if let Some(dir) = std::env::var_os("GW_BUTTON_PREVIEWS") {
        sheet
            .save(std::path::Path::new(&dir).join("button-states.png"))
            .unwrap();
    }
    Ok(())
}
