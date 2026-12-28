//! Slice 34: text on things without an image file (`part.text("ELIXIR", ...)`).
//!
//! The engine carries its own single-stroke font, drawn for meshwright in this file (capitals,
//! digits and common punctuation; small letters are set as small capitals). It is dedicated to the
//! public domain (CC0 1.0), like the rest of this file's data, so it needs no licence notice and no
//! dependency. A text is laid out on a grid (cap height 10 units), each stroke drawn with round
//! ends at a weight-dependent width, antialiased by distance, into an RGBA picture (the colour where
//! ink is, transparent elsewhere). That picture goes on the part as a `print` (or `paint`) decal, so
//! it bakes into the atlas in every style exactly as an imported label does. All arithmetic runs in
//! a fixed order, so a text gives the same bytes every time.

use std::sync::Arc;

use crate::image::{analyze_image_rgba, sha256_hex, ImageData, ImageSpec, ImageTileMode};

/// Units of the glyph grid per cap height.
pub const CAP_UNITS: f64 = 10.0;
/// Pixels per glyph unit in the rasterised picture (cap height 60 px).
const PX_PER_UNIT: f64 = 6.0;
/// Space between letters, in units.
pub const TRACKING: f64 = 2.2;
/// Line pitch, in units.
const LINE_PITCH: f64 = 15.0;
/// Margin round the text, in units.
const MARGIN: f64 = 2.5;
/// Stroke width at weight 1, in units.
const STROKE: f64 = 1.35;

/// The font: one entry per character, `(char, advance, strokes)`. Strokes are separated by `|`; a
/// stroke is a polyline `x,y x,y ...` or an elliptical arc `a cx cy rx ry from to` (degrees,
/// counter-clockwise from +x; `to < from` runs clockwise). Baseline y = 0, cap height y = 10.
const GLYPHS: &[(char, f64, &str)] = &[
    ('A', 6.4, "0,0 3.2,10 6.4,0|1.1,3.4 5.3,3.4"),
    ('B', 6.3, "0,0 0,10 3.5,10|0,5.1 3.6,5.1|0,0 3.8,0|a 3.5 7.55 2.45 2.45 90 -90|a 3.8 2.55 2.55 2.55 90 -90"),
    ('C', 6.3, "a 3.4 5 3.4 5 42 318"),
    ('D', 6.3, "0,0 0,10 2.6,10|0,0 2.6,0|a 2.6 5 3.7 5 90 -90"),
    ('E', 5.6, "5.6,10 0,10 0,0 5.6,0|0,5.1 4.4,5.1"),
    ('F', 5.4, "5.4,10 0,10 0,0|0,5.1 4.3,5.1"),
    ('G', 6.6, "a 3.4 5 3.4 5 42 360|6.8,5 3.8,5"),
    ('H', 6.2, "0,0 0,10|6.2,0 6.2,10|0,5.1 6.2,5.1"),
    ('I', 3.6, "1.8,0 1.8,10|0,10 3.6,10|0,0 3.6,0"),
    ('J', 5.4, "5.4,10 5.4,2.8|a 2.7 2.8 2.7 2.8 0 -180"),
    ('K', 6.0, "0,0 0,10|6,10 0,3.8|2.3,6 6.2,0"),
    ('L', 5.4, "0,10 0,0 5.4,0"),
    ('M', 7.8, "0,0 0,10 3.9,2.6 7.8,10 7.8,0"),
    ('N', 6.2, "0,0 0,10 6.2,0 6.2,10"),
    ('O', 7.0, "a 3.5 5 3.5 5 0 360"),
    ('P', 6.0, "0,0 0,10 3.3,10|0,4.6 3.3,4.6|a 3.3 7.3 2.7 2.7 90 -90"),
    ('Q', 7.0, "a 3.5 5 3.5 5 0 360|4.3,2.4 7.2,-0.6"),
    ('R', 6.2, "0,0 0,10 3.3,10|0,4.6 3.3,4.6|a 3.3 7.3 2.7 2.7 90 -90|3.2,4.6 6.2,0"),
    ('S', 6.0, "a 3 7.5 2.9 2.5 25 270|a 3 2.5 3 2.5 90 -155"),
    ('T', 6.2, "0,10 6.2,10|3.1,10 3.1,0"),
    ('U', 6.2, "0,10 0,3.1|6.2,10 6.2,3.1|a 3.1 3.1 3.1 3.1 180 360"),
    ('V', 6.4, "0,10 3.2,0 6.4,10"),
    ('W', 8.6, "0,10 2.1,0 4.3,7.4 6.5,0 8.6,10"),
    ('X', 6.2, "0,10 6.2,0|0,0 6.2,10"),
    ('Y', 6.2, "0,10 3.1,5 6.2,10|3.1,5 3.1,0"),
    ('Z', 6.0, "0,10 6,10 0,0 6,0"),
    ('0', 6.0, "a 3 5 3 5 0 360|1.6,2.4 4.4,7.6"),
    ('1', 4.6, "0.6,8 2.6,10 2.6,0|0.4,0 4.8,0"),
    ('2', 6.0, "a 3 7 3 3 160 -35|5.46,5.28 0,0 6.1,0"),
    ('3', 6.0, "a 3 7.55 2.8 2.45 150 -90|a 3 2.5 3.1 2.5 90 -150"),
    ('4', 6.2, "4.6,0 4.6,10 0,3 6.2,3"),
    ('5', 6.0, "6,10 0.9,10 0.7,5.6|a 3 3.3 3 3.3 135 -150"),
    ('6', 6.0, "a 3 3.1 3 3.1 0 360|a 6.2 3.1 6.2 6.9 103 180"),
    ('7', 6.0, "0,10 6,10 2,0"),
    ('8', 6.0, "a 3 7.6 2.6 2.4 0 360|a 3 2.6 3 2.6 0 360"),
    ('9', 6.0, "a 3 6.9 3 3.1 0 360|a -0.2 6.9 6.2 6.9 -77 0"),
    ('.', 1.4, "0.7,0.35 0.7,0.36"),
    (',', 1.6, "1.0,0.6 0.4,-1.6"),
    (':', 1.4, "0.7,0.35 0.7,0.36|0.7,6 0.7,6.01"),
    (';', 1.6, "1.0,6 1.0,6.01|1.0,0.6 0.4,-1.6"),
    ('!', 1.4, "0.7,10 0.7,3|0.7,0.35 0.7,0.36"),
    ('?', 5.6, "a 2.8 7.5 2.8 2.5 160 -90|2.8,5 2.8,3|2.8,0.35 2.8,0.36"),
    ('-', 4.4, "0.4,4.6 4,4.6"),
    ('+', 5.6, "0.2,4.6 5.4,4.6|2.8,2 2.8,7.2"),
    ('=', 5.6, "0.2,3 5.4,3|0.2,6.2 5.4,6.2"),
    ('/', 5.0, "0,-1 5,11"),
    ('(', 3.0, "a 3.6 5 3.2 6.4 118 242"),
    (')', 3.0, "a -0.6 5 3.2 6.4 62 -62"),
    ('\'', 1.4, "0.7,10 0.7,7.2"),
    ('"', 3.4, "0.7,10 0.7,7.2|2.7,10 2.7,7.2"),
    ('%', 6.4, "0,0 6.4,10|a 1.4 8.4 1.4 1.6 0 360|a 5 1.6 1.4 1.6 0 360"),
    ('#', 6.4, "1.6,0 2.6,10|3.8,0 4.8,10|0,3.3 6.4,3.3|0,6.7 6.4,6.7"),
    ('*', 5.6, "2.8,10 2.8,4|0.2,8.5 5.4,5.5|0.2,5.5 5.4,8.5"),
    ('_', 6.0, "0,-1.2 6,-1.2"),
    ('&', 6.6, "6.4,0 1.2,6.6|a 2.6 8.1 1.6 1.9 -40 220|a 2.8 2.7 2.8 2.7 140 -40|5.0,0.8 6.6,3.4"),
    ('@', 8.4, "a 4.2 4.6 4.2 4.6 -30 300|a 4.1 4.6 1.6 2.2 0 360|5.7,6.8 5.7,3.2 6.6,2.4 7.6,3.2"),
    ('°', 3.2, "a 1.6 8.4 1.4 1.4 0 360"),
    (' ', 3.6, ""),
];

/// One stroke segment, in units.
type Seg = ([f64; 2], [f64; 2]);

fn parse_glyph(spec: &str, dx: f64, dy: f64, sx: f64, sy: f64, out: &mut Vec<Seg>) {
    for stroke in spec.split('|') {
        let s = stroke.trim();
        if s.is_empty() {
            continue;
        }
        let mut pts: Vec<[f64; 2]> = Vec::new();
        if let Some(rest) = s.strip_prefix("a ") {
            let v: Vec<f64> = rest.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            if v.len() != 6 {
                continue;
            }
            let (cx, cy, rx, ry, a0, a1) = (v[0], v[1], v[2], v[3], v[4], v[5]);
            let steps = (((a1 - a0).abs() / 10.0).ceil() as usize).max(2);
            for k in 0..=steps {
                let a = (a0 + (a1 - a0) * k as f64 / steps as f64).to_radians();
                pts.push([cx + rx * a.cos(), cy + ry * a.sin()]);
            }
        } else {
            for tok in s.split_whitespace() {
                let mut it = tok.split(',');
                if let (Some(x), Some(y)) = (it.next().and_then(|t| t.parse().ok()), it.next().and_then(|t| t.parse().ok())) {
                    pts.push([x, y]);
                }
            }
        }
        let tf = |p: [f64; 2]| [dx + p[0] * sx, dy + p[1] * sy];
        if pts.len() == 1 {
            out.push((tf(pts[0]), tf(pts[0])));
        }
        for w in pts.windows(2) {
            out.push((tf(w[0]), tf(w[1])));
        }
    }
}

/// The capital a character is drawn as (itself if it has no single-letter capital, as 'ß').
fn capital(c: char) -> char {
    let mut up = c.to_uppercase();
    match (up.next(), up.next()) {
        (Some(u), None) => u,
        _ => c,
    }
}

fn glyph(c: char) -> (f64, &'static str, bool) {
    let up = capital(c);
    let small = c.is_lowercase() && up != c;
    for &(g, adv, spec) in GLYPHS {
        if g == up {
            return (adv, spec, small);
        }
    }
    // Unknown characters show as an empty box, so a missing glyph is seen, not silently dropped.
    (5.0, "0,0 0,10 5,10 5,0 0,0", false)
}

/// Characters the built-in font draws (small letters are set as small capitals).
pub fn known(c: char) -> bool {
    let up = capital(c);
    c == '\n' || GLYPHS.iter().any(|&(g, _, _)| g == up)
}

/// Lay out `text` (lines split at `\n`, each centred) in glyph units. Returns the segments and the
/// block's width and height in units (without the margin), with y up from the last baseline.
pub fn layout(text: &str) -> (Vec<Seg>, f64, f64) {
    layout_tracked(text, TRACKING)
}

/// As `layout`, with `tracking` units between letters (slice 29c's `mw.text(spacing=)`).
pub fn layout_tracked(text: &str, tracking: f64) -> (Vec<Seg>, f64, f64) {
    let lines: Vec<&str> = text.split('\n').collect();
    let small_scale = 0.74;
    let widths: Vec<f64> = lines
        .iter()
        .map(|ln| {
            let mut w = 0.0;
            for (i, c) in ln.chars().enumerate() {
                let (adv, _, small) = glyph(c);
                if i > 0 {
                    w += tracking;
                }
                w += if small { adv * small_scale } else { adv };
            }
            w
        })
        .collect();
    let width = widths.iter().cloned().fold(0.0, f64::max);
    let n = lines.len();
    let height = CAP_UNITS + LINE_PITCH * (n.saturating_sub(1)) as f64;
    let mut segs = Vec::new();
    for (li, ln) in lines.iter().enumerate() {
        let base = LINE_PITCH * (n - 1 - li) as f64;
        let mut x = (width - widths[li]) * 0.5;
        for (i, c) in ln.chars().enumerate() {
            let (adv, spec, small) = glyph(c);
            if i > 0 {
                x += tracking;
            }
            let s = if small { small_scale } else { 1.0 };
            parse_glyph(spec, x, base, s, s, &mut segs);
            x += adv * s;
        }
    }
    (segs, width, height)
}

/// Rasterise `text` in `rgb` (sRGB) at stroke `weight` (1 = regular), on `background` (sRGB, or
/// transparent). Returns (width px, height px, RGBA, pixels per cap height).
pub fn rasterise(text: &str, rgb: [u8; 3], weight: f64, background: Option<[u8; 3]>) -> (u32, u32, Vec<u8>, f64) {
    let (segs, w_units, h_units) = layout(text);
    let half = STROKE * weight.clamp(0.3, 3.0) * 0.5;
    let pad = MARGIN + half + 1.6; // room for descending commas and the stroke's round ends
    let w = ((w_units + 2.0 * pad) * PX_PER_UNIT).ceil().max(4.0) as u32;
    let h = ((h_units + 2.0 * pad) * PX_PER_UNIT).ceil().max(4.0) as u32;
    let mut cover = vec![0.0f32; (w * h) as usize];
    // Pixel (i, j) has its centre at units ((i + 0.5) / S - pad, top - (j + 0.5) / S).
    let top = h_units + pad;
    for &(a, b) in &segs {
        let (x0, x1) = (a[0].min(b[0]) - half - 1.0, a[0].max(b[0]) + half + 1.0);
        let (y0, y1) = (a[1].min(b[1]) - half - 1.0, a[1].max(b[1]) + half + 1.0);
        let i0 = (((x0 + pad) * PX_PER_UNIT).floor().max(0.0)) as u32;
        let i1 = (((x1 + pad) * PX_PER_UNIT).ceil().max(0.0) as u32).min(w);
        let j0 = (((top - y1) * PX_PER_UNIT).floor().max(0.0)) as u32;
        let j1 = (((top - y0) * PX_PER_UNIT).ceil().max(0.0) as u32).min(h);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l2 = d[0] * d[0] + d[1] * d[1];
        for j in j0..j1 {
            let py = top - (j as f64 + 0.5) / PX_PER_UNIT;
            for i in i0..i1 {
                let px = (i as f64 + 0.5) / PX_PER_UNIT - pad;
                let t = if l2 > 0.0 { (((px - a[0]) * d[0] + (py - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let (qx, qy) = (a[0] + d[0] * t - px, a[1] + d[1] * t - py);
                let dist = (qx * qx + qy * qy).sqrt();
                let c = ((half - dist) * PX_PER_UNIT + 0.5).clamp(0.0, 1.0) as f32;
                let k = (j * w + i) as usize;
                if c > cover[k] {
                    cover[k] = c;
                }
            }
        }
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for &c in &cover {
        match background {
            None => {
                rgba.extend_from_slice(&rgb);
                rgba.push((c * 255.0).round() as u8);
            }
            Some(bg) => {
                for k in 0..3 {
                    let v = bg[k] as f32 + (rgb[k] as f32 - bg[k] as f32) * c;
                    rgba.push(v.round().clamp(0.0, 255.0) as u8);
                }
                rgba.push(255);
            }
        }
    }
    (w, h, rgba, CAP_UNITS * PX_PER_UNIT)
}

/// Slice 39c, round 2: the cap height in metres of a `part.text(...)` decal (None for other decals).
pub fn decal_cap_height_m(d: &crate::decal::DecalSpec) -> Option<f64> {
    let data = d.image.data.as_ref()?;
    if !data.name.starts_with("text ") || data.height == 0 {
        return None;
    }
    Some(d.size[1] * CAP_UNITS * PX_PER_UNIT / data.height as f64)
}

/// The picture for `part.text(...)`, ready to lay on as a decal: the image and its size in metres
/// for a cap height of `height` metres.
pub fn text_image(text: &str, height: f64, rgb: [u8; 3], weight: f64, background: Option<[u8; 3]>) -> Result<(ImageSpec, [f64; 2]), String> {
    if text.trim().is_empty() {
        return Err("text: give some characters to write (the text is empty)".to_string());
    }
    if text.chars().count() > 400 {
        return Err(format!("text: {} characters is too long for one call; split it (at most 400)", text.chars().count()));
    }
    if !height.is_finite() || height <= 0.0 {
        return Err(format!("height: invalid value {height}; the letters' cap height in metres, > 0"));
    }
    if !weight.is_finite() || !(0.3..=3.0).contains(&weight) {
        return Err(format!("weight: invalid value {weight}; 1 is regular, 0.3 to 3"));
    }
    let unknown: Vec<char> = text.chars().filter(|&c| !known(c)).collect();
    if !unknown.is_empty() {
        let mut shown: Vec<String> = unknown.iter().map(|c| format!("{c:?}")).collect();
        shown.dedup();
        return Err(format!(
            "text: the built-in font has no {} (it draws A-Z, a-z as small capitals, 0-9 and . , : ; ! ? - + = / ( ) ' \" % # * _ & @ °)",
            shown.join(", ")
        ));
    }
    let (w, h, rgba, cap_px) = rasterise(text, rgb, weight, background);
    let mut hashed = rgba.clone();
    hashed.extend_from_slice(&w.to_le_bytes());
    hashed.extend_from_slice(&h.to_le_bytes());
    let sha256 = sha256_hex(&hashed);
    let analysis = analyze_image_rgba(w, h, &rgba);
    let m_per_px = height / cap_px;
    let size = [w as f64 * m_per_px, h as f64 * m_per_px];
    let short: String = text.chars().take(24).collect::<String>().replace('\n', " / ");
    let data = ImageData {
        name: format!("text \"{short}\""),
        source: "meshwright built-in stroke font (CC0)".to_string(),
        sha256,
        use_kind: "decal".to_string(),
        default_size_m: size[0],
        width: w,
        height: h,
        has_alpha: background.is_none(),
        rgba,
        analysis,
    };
    let spec = ImageSpec::new(Arc::new(data), Some(size[0]), None, None, None, 0.0, false, ImageTileMode::Plain, 0.0)?;
    Ok((spec, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_text_same_bytes_and_every_glyph_draws_ink() {
        let a = rasterise("ELIXIR No. 7", [20, 20, 20], 1.0, None);
        let b = rasterise("ELIXIR No. 7", [20, 20, 20], 1.0, None);
        assert_eq!(a.2, b.2);
        for &(c, _, spec) in GLYPHS {
            if c == ' ' {
                assert!(spec.is_empty());
                continue;
            }
            let (_, _, rgba, _) = rasterise(&c.to_string(), [0, 0, 0], 1.0, None);
            assert!(rgba.chunks(4).any(|p| p[3] > 200), "glyph {c:?} drew no ink");
        }
    }

    #[test]
    fn layout_centres_lines_and_sizes_follow_the_cap_height() {
        let (_, w1, h1) = layout("AB");
        let (_, w2, h2) = layout("AB\nA");
        assert!((w1 - w2).abs() < 1e-9);
        assert!((h2 - h1 - LINE_PITCH).abs() < 1e-9);
        let (_, size) = text_image("SHOP", 0.1, [0, 0, 0], 1.0, None).unwrap();
        // Cap height 0.1 m: the picture is a little taller (its margin) and about 2.6 caps wide.
        assert!(size[1] > 0.1 && size[1] < 0.2, "{size:?}");
        assert!(size[0] > 0.25 && size[0] < 0.45, "{size:?}");
        assert!(text_image("é", 0.1, [0, 0, 0], 1.0, None).unwrap_err().contains("no 'é'"));
    }
}
