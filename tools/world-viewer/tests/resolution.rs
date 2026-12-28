//! Exercise the actual multisample resolve and readback across preset changes.
use winit::dpi::PhysicalSize;
use world_viewer::renderer::{Multisample, Renderer, Resolution};

#[test]
fn switching_presets_rebuilds_the_colour_and_depth_targets() -> anyhow::Result<()> {
    let mut renderer = Renderer::headless()?;
    let window = PhysicalSize::new(1009, 631);
    for id in [2, 6, 10, 0] {
        let wanted = Resolution::from_id(id).size(window);
        renderer.resize_frame(wanted.width, wanted.height);
        let msaa = Multisample::sized(renderer.device(), renderer.extent());
        renderer.paint(None, &msaa, |_| {});
        let image = renderer.readback()?;
        assert_eq!(image.dimensions(), (wanted.width, wanted.height));
        assert_eq!(
            image.get_pixel(wanted.width - 1, wanted.height - 1).0,
            [0, 0, 0, 255]
        );
    }
    Ok(())
}

#[test]
fn depth_prepass_preserves_occlusion_and_cutaway() -> anyhow::Result<()> {
    use glam::Vec3;
    use world_viewer::landscape::{Batch, Camera, Landscape, Sight};
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(512, 512).write_to(&mut png, image::ImageFormat::Png)?;
    let bytes: &'static [u8] = png.into_inner().leak();
    let maps = [[bytes; 3]; 6];
    let make = |z: f32, rgb: [f32; 3]| {
        let mesh =
            [[-4., -2.], [4., -2.], [0., 5.]].map(|[x, y]| [x, y, z, rgb[0], rgb[1], rgb[2]]);
        let mut b = Batch::new(&r, &mesh);
        b.place(&r, &[[300., 0., 0., 1., 0.], [0., 0., 0., 1., 0.]]);
        b
    };
    let models = [make(-1., [0., 1., 0.]), make(1., [1., 0., 0.])];
    let camera = Camera::Walk {
        sight: Sight {
            eye: Vec3::new(0., 1., 4.),
            forward: -Vec3::Z,
        },
        models: &models,
    };
    for msaa in [false, true] {
        let render = |prepass: bool| -> anyhow::Result<_> {
            let mut scene =
                Landscape::configured(&r, &[[0.; 9]; 3], &[0, 1, 2], &maps, msaa, prepass);
            scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
            let full = r.readback()?;
            let initial = scene.stream_totals();
            assert_eq!(initial.0, 2);
            scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
            assert_eq!(scene.stream_totals(), initial);
            assert!(r.readback()? == full);
            let shifted = [make(-1., [0., 1., 0.]), {
                let mut b = make(1., [1., 0., 0.]);
                b.place(&r, &[[0.2, 0., 0., 1., 0.]]);
                b
            }];
            let Camera::Walk { sight, .. } = camera else {
                unreachable!()
            };
            scene.draw(
                &r,
                None,
                Vec3::ZERO,
                Camera::Walk {
                    sight,
                    models: &shifted,
                },
                |_| {},
            );
            let moved = scene.stream_totals();
            assert_eq!(initial.0, moved.0);
            assert!(moved.1 > initial.1);
            scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
            assert_eq!(scene.stream_totals().0, initial.0);
            assert!(r.readback()? == full);
            assert!(
                matches!(scene.inspect_pixel(&r,&models,[160,100])?,world_viewer::landscape::PixelHit::Model{batch:1,instance:1,world,..} if (world[2]-1.).abs()<0.001)
            );
            scene.cutaway = true;
            scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
            let cut = r.readback()?;
            assert!(
                matches!(scene.inspect_pixel(&r,&models,[160,100])?,world_viewer::landscape::PixelHit::Model{batch:0,instance:1,world,..} if (world[2]+1.).abs()<0.001)
            );
            let effect = world_viewer::particles::Effect {
                velocity: Vec3::ZERO,
                acceleration: Vec3::ZERO,
                spread: 0.,
                scatter: 0.,
                life: 1.,
                radius: [0.4; 2],
                color: glam::Vec4::new(0., 0., 1., 1.),
            };
            scene.particles.burst(Vec3::new(0., 1., -2.), effect, 1);
            scene.particles.advance(0.25);
            scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
            assert!(r.readback()? == cut, "occluded particle bled through");
            scene.particles.burst(Vec3::new(0., 1., 0.), effect, 1);
            scene.particles.advance(0.25);
            scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
            assert!(
                r.readback()?.get_pixel(160, 100)[2] > cut.get_pixel(160, 100)[2],
                "visible particle missing"
            );
            if !msaa && prepass {
                let ground = [[-2., -1., 0.], [2., -1., 0.], [0., 3., 0.]]
                    .map(|[x, y, z]| [x, y, z, 0., 0., 0., 0., 0., 0.]);
                scene.replace(&r, &ground, &[0, 1, 2]);
                scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
                assert!(
                    matches!(scene.inspect_pixel(&r,&models,[160,100])?,world_viewer::landscape::PixelHit::Ground{world} if world[2].abs()<0.001)
                );
                assert!(scene.inspect_pixel(&r, &models, [320, 200]).is_err());
                let empty = Camera::Walk {
                    sight: Sight {
                        eye: Vec3::Z,
                        forward: Vec3::Z,
                    },
                    models: &[],
                };
                scene.draw(&r, None, Vec3::ZERO, empty, |_| {});
                assert!(matches!(
                    scene.inspect_pixel(&r, &[], [160, 100])?,
                    world_viewer::landscape::PixelHit::Sky
                ));
                scene.particles.clear();
                let lake = Camera::Walk {
                    sight: Sight {
                        eye: Vec3::new(0., 2., 3.),
                        forward: Vec3::new(0., -2., -3.).normalize(),
                    },
                    models: &[],
                };
                let mut vertices = vec![];
                for x in [-12., -0.1, 0.1, 12.] {
                    let layer = if x < 0. {
                        -1.
                    } else {
                        world_viewer::landscape::water_layer(0.12)
                    };
                    for z in [-10., 6.] {
                        vertices.push([x, 0., z, 0.2, 0.3, 0.4, layer, x, z]);
                    }
                }
                scene.replace(
                    &r,
                    &vertices,
                    &[0, 1, 2, 2, 1, 3, 2, 3, 4, 4, 3, 5, 4, 5, 6, 6, 5, 7],
                );
                scene.draw(&r, None, Vec3::ZERO, lake, |_| {});
                let a = r.readback()?;
                scene.advance(0.35);
                scene.draw(&r, None, Vec3::ZERO, lake, |_| {});
                let b = r.readback()?;
                assert!((20..110).all(|x| a.get_pixel(x, 120) == b.get_pixel(x, 120)));
                assert!(
                    (200..300)
                        .filter(|&x| a.get_pixel(x, 120) != b.get_pixel(x, 120))
                        .count()
                        > 50
                );
                scene.draw(&r, None, Vec3::ZERO, lake, |_| {});
                assert!(b == r.readback()?);
            }
            Ok((full, cut))
        };
        let (full, cut) = render(false)?;
        let (fast, fast_cut) = render(true)?;
        assert!(full.get_pixel(160, 100)[0] > full.get_pixel(160, 100)[1]);
        assert!(cut.get_pixel(160, 100)[1] > cut.get_pixel(160, 100)[0]);
        assert!(full == fast, "occlusion mismatch at msaa={msaa}");
        assert!(cut == fast_cut, "cutaway mismatch at msaa={msaa}");
    }
    Ok(())
}

#[test]
fn background_material_edit_survives_a_bad_save() -> anyhow::Result<()> {
    use glam::Vec3;
    use world_viewer::{
        landscape::{Camera, Landscape, Sight},
        materials::reload::{Source, Watch},
    };
    let dir = tempfile::tempdir()?;
    let paths = ["color.png", "normal.png", "arm.png"].map(|name| dir.path().join(name));
    let encode = |color: [u8; 4]| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(512, 512, image::Rgba(color))
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        &*bytes.into_inner().leak()
    };
    let maps = [
        encode([230, 30, 30, 255]),
        encode([128, 128, 255, 255]),
        encode([255, 230, 0, 255]),
    ];
    for (path, bytes) in paths.iter().zip(maps) {
        std::fs::write(path, bytes)?;
    }
    let mut r = Renderer::headless()?;
    r.resize_frame(160, 100);
    let vertices =
        [[-5., -5.], [5., -5.], [-5., 5.], [5., 5.]].map(|[x, z]| [x, 0., z, 0., 0., 0., 0., x, z]);
    let terrain =
        Landscape::configured(&r, &vertices, &[0, 2, 1, 1, 2, 3], &[maps; 6], false, true);
    let draw = || {
        terrain.draw(
            &r,
            None,
            Vec3::ZERO,
            Camera::Walk {
                sight: Sight::overhead(Vec3::ZERO, 0., 3.),
                models: &[],
            },
            |_| {},
        );
        r.readback()
    };
    let before = draw()?;
    std::fs::write(&paths[0], b"unfinished")?;
    let watch = Watch::start(
        vec![Source {
            paths: paths.clone(),
            embedded: maps,
        }],
        512,
    )?;
    let receive = || -> anyhow::Result<_> {
        let start = std::time::Instant::now();
        loop {
            if let Some(change) = watch.poll() {
                return Ok(change);
            }
            anyhow::ensure!(
                start.elapsed().as_secs() < 10,
                "timed out awaiting updated material"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    assert!(receive()?.result.is_err());
    assert!(before == draw()?);
    std::fs::write(&paths[0], encode([30, 230, 30, 255]))?;
    let change = receive()?;
    let material = change.result.map_err(anyhow::Error::msg)?;
    assert!(terrain.update_material(&r, 6, &material).is_err());
    terrain
        .update_material(&r, change.index, &material)
        .map_err(anyhow::Error::msg)?;
    let edited = draw()?;
    assert!(before.get_pixel(80, 50)[0] > edited.get_pixel(80, 50)[0]);
    assert!(before.get_pixel(80, 50)[1] < edited.get_pixel(80, 50)[1]);
    std::fs::write(&paths[0], maps[0])?;
    let change = receive()?;
    terrain
        .update_material(
            &r,
            change.index,
            &change.result.map_err(anyhow::Error::msg)?,
        )
        .map_err(anyhow::Error::msg)?;
    assert!(before == draw()?);
    Ok(())
}

#[test]
fn mirrored_sprite_rotates_around_corner_and_multiplies_alpha() -> anyhow::Result<()> {
    use glam::{UVec2, Vec2, Vec3};
    use world_viewer::{
        landscape::{Camera, Landscape},
        sprites::{Region, Sprite},
    };
    let mut r = Renderer::headless()?;
    r.resize_frame(1008, 630);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(512, 512).write_to(&mut png, image::ImageFormat::Png)?;
    let bytes: &'static [u8] = png.into_inner().leak();
    let mut stage = Landscape::new(&r, &[[0.; 9]; 3], &[0, 1, 2], &[[bytes; 3]; 6]);
    let atlas = image::RgbaImage::from_fn(8, 4, |x, _| {
        image::Rgba(if x < 4 {
            [0, 0, 255, 255]
        } else if x < 6 {
            [255, 0, 0, 255]
        } else {
            [0, 255, 0, 255]
        })
    });
    stage.set_icons(&r, &[atlas]);
    let mut sprite = Sprite::centered(
        Region::cell(0, UVec2::new(8, 4), UVec2::new(2, 1), 1).unwrap(),
        Vec2::new(300., 300.),
        Vec2::new(-200., 80.),
    );
    sprite.angle = std::f32::consts::FRAC_PI_2;
    sprite.pivot = Vec2::ZERO;
    sprite.tint = [0.5, 1., 1., 0.5];
    stage.draw(
        &r,
        None,
        Vec3::ZERO,
        Camera::Map {
            heading: 0.,
            span: 94.,
        },
        |ui| {
            ui.rect(Vec2::ZERO, Vec2::splat(500.), [0.; 3], 1.);
            ui.draw_sprite(sprite);
        },
    );
    let pixels = r.readback()?;
    // Sprite coordinates follow the full-window HUD's logical units.
    let layout = world_viewer::widgets::Layout::new(pixels.width(), pixels.height(), stage.interface_scale);
    let sample = |x, y| {
        let p = layout.physical(Vec2::new(x, y)).as_uvec2();
        pixels.get_pixel(p.x, p.y).0
    };
    let red = sample(250., 298.);
    let green = sample(250., 110.);
    assert!(red[0] > 50 && red[1..3] == [0, 0], "{red:?}");
    assert!(
        green[1] > red[0] && green[1] < 200 && green[0] == 0 && green[2] == 0,
        "{green:?}"
    );
    assert_eq!(sample(210., 150.), [0, 0, 0, 255]);
    Ok(())
}

#[test]
fn canvas_reuses_geometry_and_matches_pointer_after_resize() -> anyhow::Result<()> {
    use glam::vec2;
    use world_viewer::{landscape::Canvas, renderer::pointer};
    let mut r = Renderer::headless()?;
    assert!(
        Canvas::new(
            &r,
            &[image::RgbaImage::new(2, 2), image::RgbaImage::new(3, 2)],
            false
        )
        .is_err()
    );
    for msaa in [false, true] {
        let mut c = Canvas::new(&r, &[], msaa)?;
        for (w, h) in [(1008, 630), (1280, 480), (600, 850)] {
            r.resize_frame(w, h);
            let paint = |ui: &mut world_viewer::overlay::Overlay| {
                ui.rect(vec2(0., 0.), vec2(1008., 630.), [0.1; 3], 1.);
                ui.rect(vec2(100., 200.), vec2(250., 240.), [1., 0., 0.], 1.);
                ui.text(vec2(405., 300.), "SCORE", [1.; 3]);
            };
            c.draw(&r, None, paint);
            let stats = c.stream_totals();
            c.draw(&r, None, paint);
            assert_eq!(stats, c.stream_totals());
            let pixels = r.readback()?;
            for (x, y, pixel) in pixels.enumerate_pixels().step_by(77) {
                let q = pointer(
                    PhysicalSize::new(w, h),
                    winit::dpi::PhysicalPosition::new(x as f64 + 0.5, y as f64 + 0.5),
                );
                let d = (q - vec2(225., 320.)).abs() - vec2(125., 120.);
                if d.max_element().abs() > 3. {
                    assert_eq!(pixel[0] > 220 && pixel[1] == 0, d.max_element() < 0.);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn an_instance_stretches_along_its_own_axes_before_it_turns() -> anyhow::Result<()> {
    use glam::Vec3;
    use world_viewer::landscape::{Batch, Camera, Landscape, PixelHit, Sight};
    let mut r = Renderer::headless()?;
    r.resize_frame(320, 200);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::new(512, 512).write_to(&mut png, image::ImageFormat::Png)?;
    let bytes: &'static [u8] = png.into_inner().leak();
    let maps = [[bytes; 3]; 6];
    // A one-metre square standing on the ground. `facing` looks along z, `side` along x.
    let square = |side: bool| {
        [[-0.5, 0.], [0.5, 0.], [0.5, 1.], [-0.5, 0.], [0.5, 1.], [-0.5, 1.]].map(|[a, y]| {
            if side {
                [0., y, a, 1., 0., 0.]
            } else {
                [a, y, 0., 1., 0., 0.]
            }
        })
    };
    let scene = Landscape::configured(&r, &[[0.; 9]; 3], &[0, 1, 2], &maps, false, true);
    let hit = |mesh: &[[f32; 6]], place: &dyn Fn(&mut Batch), pixel| -> anyhow::Result<_> {
        let mut batch = Batch::new(&r, mesh);
        place(&mut batch);
        let models = [batch];
        let camera = Camera::Walk {
            sight: Sight {
                eye: Vec3::new(0., 1., 4.),
                forward: -Vec3::Z,
            },
            models: &models,
        };
        scene.draw(&r, None, Vec3::ZERO, camera, |_| {});
        scene.inspect_pixel(&r, &models, pixel)
    };
    let (above, beside) = ([160, 40], [205, 110]);
    let model = |hit: &PixelHit| match *hit {
        PixelHit::Model {
            world, transform, ..
        } => Some((world, transform)),
        _ => None,
    };
    // Unstretched, the square covers neither pixel.
    for pixel in [above, beside] {
        let plain = hit(&square(false), &|b| b.place(&r, &[[0., 0., 0., 1., 0.]]), pixel)?;
        assert!(model(&plain).is_none(), "{plain:?}");
    }
    // Taller only: it reaches the pixel above and stays as narrow as it was.
    let tall = |b: &mut Batch| b.place_scaled(&r, &[[0., 0., 0., 1., 3., 1., 0.]]);
    let (world, transform) = model(&hit(&square(false), &tall, above)?).expect("tall square");
    assert!(world[1] > 1.2 && world[0].abs() < 0.5, "{world:?}");
    assert_eq!(transform, glam::Affine3A::from_scale(Vec3::new(1., 3., 1.)));
    assert!(model(&hit(&square(false), &tall, beside)?).is_none());
    // Wider only.
    let wide = |b: &mut Batch| b.place_scaled(&r, &[[0., 0., 0., 3., 1., 1., 0.]]);
    let (world, _) = model(&hit(&square(false), &wide, beside)?).expect("wide square");
    assert!(world[0] > 0.6 && world[1] < 1., "{world:?}");
    assert!(model(&hit(&square(false), &wide, above)?).is_none());
    // Scale applies to the model's own axes: a square along z, stretched along z and
    // then turned a quarter, faces the camera three metres wide.
    let quarter = std::f32::consts::FRAC_PI_2;
    let turned = |b: &mut Batch| b.place_scaled(&r, &[[0., 0., 0., 1., 1., 3., quarter]]);
    let (world, _) = model(&hit(&square(true), &turned, beside)?).expect("turned square");
    assert!(world[0] > 0.6 && world[2].abs() < 0.01, "{world:?}");
    // The even call is the same placement with three equal scales.
    let even = |b: &mut Batch| b.place(&r, &[[0., 0., 0., 3., 0.]]);
    let (_, transform) = model(&hit(&square(false), &even, above)?).expect("even square");
    assert_eq!(transform, glam::Affine3A::from_scale(Vec3::splat(3.)));

    // Any transform: lean the square over so that its top is a metre and a half to
    // the right of its foot. No scale and turn can do that.
    let lean = glam::Affine3A::from_cols_array(&[1., 0., 0., 0.75, 1., 0., 0., 0., 1., 0., 0., 0.]);
    let leaning = |b: &mut Batch| b.place_affine(&r, &[lean]);
    // Near its top it now covers x = 0.9, where the upright square is not.
    let (top, low) = ([197, 104], [197, 133]);
    let upright = |b: &mut Batch| b.place(&r, &[[0., 0., 0., 1., 0.]]);
    assert!(model(&hit(&square(false), &upright, top)?).is_none());
    let (world, transform) = model(&hit(&square(false), &leaning, top)?).expect("leaning square");
    assert!(world[0] > 0.7 && world[1] > 0.7 && world[2].abs() < 0.01, "{world:?}");
    assert_eq!(transform, lean);
    // Lower down the lean has not carried it that far.
    assert!(model(&hit(&square(false), &leaning, low)?).is_none());
    // A turn inside a stretch, as one matrix: stretch along world x after turning.
    let turn_then_stretch = glam::Affine3A::from_scale(Vec3::new(3., 1., 1.))
        * glam::Affine3A::from_rotation_y(-quarter);
    let stretched = |b: &mut Batch| b.place_affine(&r, &[turn_then_stretch]);
    let (world, _) = model(&hit(&square(true), &stretched, beside)?).expect("stretched after turning");
    assert!(world[0] > 0.6 && world[2].abs() < 0.01, "{world:?}");
    // Transforms that cannot be drawn are left out, and the rest keep their order.
    let mut batch = Batch::new(&r, &square(false));
    let flat = glam::Affine3A::from_scale(Vec3::new(1., 0., 1.));
    let broken = glam::Affine3A::from_translation(Vec3::new(f32::NAN, 0., 0.));
    batch.place_affine(&r, &[flat, lean, broken]);
    assert_eq!(batch.placements().collect::<Vec<_>>(), [lean]);
    Ok(())
}

#[test]
fn an_offscreen_arcade_frame_lands_on_exact_pixels_and_colours() -> anyhow::Result<()> {
    use glam::{Vec2, vec2};
    use winit::keyboard::KeyCode;
    use world_viewer::{
        arcade::{self, Action, Game, Input},
        overlay::{Overlay, srgb},
    };
    struct Card;
    impl Game for Card {
        fn images(&self) -> Vec<image::RgbaImage> {
            vec![]
        }
        fn action(&mut self, _: Action) {}
        fn step(&mut self, _: &Input) {}
        fn draw(&self, ui: &mut Overlay) {
            let [width, height] = ui.frame();
            let pixel = ui.pixel_size();
            ui.rect(ui.pixel(Vec2::ZERO), vec2(width as f32, height as f32) * pixel, srgb(0x14161C), 1.);
            ui.rect(ui.pixel(vec2(30., 170.)), vec2(20., 20.) * pixel, srgb(0xF2C14E), 1.);
        }
    }
    // Wider than the design, the design's own size, and taller than it.
    for size in [[640, 360], [1008, 630], [300, 500]] {
        let frame = arcade::frame(&Card, size)?;
        assert_eq!([frame.width(), frame.height()], size);
        let at = |x, y| frame.get_pixel(x, y).0;
        let (ground, card) = ([0x14, 0x16, 0x1C, 255], [0xF2, 0xC1, 0x4E, 255]);
        for (x, y) in [(0, 0), (size[0] - 1, size[1] - 1), (29, 170), (30, 169), (50, 189), (49, 190)] {
            assert_eq!(at(x, y), ground, "{x} {y} in {size:?}");
        }
        for (x, y) in [(30, 170), (49, 170), (30, 189), (49, 189), (40, 180)] {
            assert_eq!(at(x, y), card, "{x} {y} in {size:?}");
        }
    }
    let input = Input::holding([KeyCode::ArrowRight, KeyCode::KeyS]);
    assert!(input.held(KeyCode::KeyS) && !input.held(KeyCode::ArrowLeft));
    assert!((input.direction() - Vec2::splat(0.5f32.sqrt())).length() < 1e-6);
    Ok(())
}
