//! Compare logical edits and layout across physical scales.
use image::{Rgba, RgbaImage};
use world_viewer::{
    font::shaped,
    panel::{
        Panel,
        edit::{Edit, Line, Move},
    },
};

#[test]
fn multilingual_names_at_two_densities() {
    let samples = [
        ("NORWEGIAN", "Åse", "Åse · 42"),
        ("ARABIC", "مريم", "مريم · 42"),
        ("HEBREW", "יעל", "יעל · 42"),
        ("HINDI", "मीरा", "मीरा · 42"),
        ("MIXED", "Mira سلام", "Mira سلام · 42"),
    ];
    let gold = [233, 193, 123, 255];
    let ink = [242, 237, 223, 255];
    for scale in [1, 2] {
        let bg = RgbaImage::from_pixel(840 * scale, 530 * scale, Rgba([15, 24, 30, 255]));
        let mut panel = Panel::<()>::fitted(bg, [0; 2], [840, 530]);
        panel.text([38, 22, 500, 44], "Resident names", 38., ink, false);
        panel.text([40, 75, 140, 30], "SCRIPT", 16., gold, false);
        panel.text([201, 75, 200, 30], "MAP LABEL", 16., gold, false);
        panel.text([485, 75, 300, 30], "FIELD SELECTION", 16., gold, false);
        for (i, (script, name, sample)) in samples.iter().enumerate() {
            let y = 115 + i as u32 * 76;
            panel.fill([38, y, 764, 1], [82, 86, 79, 255]);
            panel.text([40, y + 10, 135, 56], script, 17., gold, false);
            let label = shaped::Line::new(sample, 31.);
            assert_eq!(label.missing(), 0);
            assert!(label.width < 250.);
            panel.text([201, y + 10, 250, 56], sample, 31., ink, false);
            panel.fill([470, y + 11, 332, 54], [70, 77, 76, 255]);
            panel.fill([471, y + 12, 330, 52], [23, 36, 44, 255]);
            let mut edit = Edit::default();
            edit.navigate(name, Move::Left, true);
            let line = Line {
                value: name,
                masked: false,
                size: 31.,
                ink,
                accent: gold,
                selection: [55, 96, 128, 255],
            };
            panel.edit_line([485, y + 12, 302, 52], line, Some(edit));
            let highlight = panel
                .pixels
                .enumerate_pixels()
                .filter(|(x, v, p)| {
                    *x >= 485 * scale
                        && *v >= y * scale
                        && *v < (y + 75) * scale
                        && p.0 == [55, 96, 128, 255]
                })
                .count();
            assert!(highlight > 8, "missing selection for {script}");
        }
        if let Some(dir) = std::env::var_os("GW_FONT_PREVIEWS") {
            panel
                .pixels
                .save(std::path::PathBuf::from(dir).join(format!("names-{scale}x.png")))
                .unwrap();
        }
    }
}
