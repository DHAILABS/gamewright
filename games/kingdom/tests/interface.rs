//! The retained UI templates are optional alternatives to the in-game HUD.
use anyhow::Result;
use world_viewer::{
    landscape::Canvas,
    renderer::Renderer,
    widgets::{Layout, scene::*},
};

#[test]
fn merchant_and_satchel() -> Result<()> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/ui");
    let assets = Assets::default();
    let shop = Template::load(root, "dialogue.ui.json", &assets)?;
    let bag = Template::load(root, "satchel.ui.json", &assets)?;
    for (w, h, scale) in [
        (1024, 640, 1.),
        (1440, 900, 1.4),
        (1920, 1080, 2.),
        (3440, 1440, 1.),
    ] {
        let l = Layout::new(w, h, scale);
        let mut s = shop.instantiate();
        s.layout(l);
        let buy = "dialogue/card/body/accept";
        assert_eq!(s.focused(), Some(buy));
        let mut reader = Reader::default();
        assert!(reader.update(&s, |words| {
            assert!(words.contains("two coins"));
            Ok(())
        })?);
        assert!(!reader.update(&s, |_| panic!())?);
        s.set_enabled(buy, false)?;
        s.layout(l);
        assert_ne!(s.focused(), Some(buy));
        assert!(s.navigate(Navigation::Submit));
        let event = s.events().next().unwrap();
        assert_eq!(event.action, Action::Submitted);
        assert_eq!(event.path, "dialogue/card/body/ask");
        let mut s = bag.instantiate();
        let last = "satchel/card/body/list/items/bells";
        s.set_text(last, "Klokker    2 / 4")?;
        s.layout(l);
        for _ in 0..3 {
            assert!(s.navigate(Navigation::Next));
        }
        assert_eq!(s.focused(), Some(last));
        assert!(reader.update(&s, |words| {
            assert!(words.contains("Klokker"));
            Ok(())
        })?);
        let p = s.rect(last).unwrap().center();
        assert!(p.cmpge(glam::Vec2::ZERO).all() && p.cmplt(l.size).all());
        assert_eq!(s.hit_test(p), Some(last));
        assert!(s.navigate(Navigation::Cancel));
        assert_eq!(s.events().next().unwrap().action, Action::Closed);
    }
    if let Some(dir) = std::env::var_os("GW_UI_PREVIEWS") {
        let mut r = Renderer::headless()?;
        r.resize_frame(1440, 900);
        let mut canvas = Canvas::new(&r, &[], false)?;
        canvas.interface_scale = 1.4;
        for (name, template) in [("dialogue", shop), ("satchel", bag)] {
            let mut s = template.instantiate();
            canvas.draw(&r, None, |ui| s.draw(ui));
            r.readback()?
                .save(std::path::Path::new(&dir).join(format!("{name}.png")))?;
        }
    }
    Ok(())
}
