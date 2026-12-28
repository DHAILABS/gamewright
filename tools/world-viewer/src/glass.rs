//! Clear glass over the live world: panes, cells and text in one pale ink.
//!
//! The world stays sharp behind the glass. A thin tint, a fine double outline
//! with cut corners and a dark halo round every letter carry the contrast.
//! Everything is drawn with the overlay's own triangles: no shader, no texture,
//! and edges stay smooth at any angle.
//!
//! ```ignore
//! let glass = Glass::default();
//! let pane = Pane::flat(Rect::new(60., 90., 640., 420.));
//! glass.panel(ui, &pane);
//! glass.cell(ui, &pane, Rect::new(24., 24., 120., 120.), Cell::Chosen);
//! glass.heading(ui, vec2(380., 60.), "INVENTORY", &TITLE);
//! glass.text(ui, pane.at(vec2(24., 180.)), "Worn 8/14", &BODY, TextStyle::default());
//! ```
use crate::{font::Type, overlay::{Color, Overlay, TextLayout, TextStyle, srgb}, widgets::Rect};
use glam::{Vec2, vec2};
use std::f32::consts::{FRAC_PI_2, TAU};

/// Straight pieces in a round corner.
const ROUND: usize = 5;

/// The look. All menus and the HUD should share one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glass {
    /// Text, lines and icons.
    pub ink: Color,
    /// Halos and shadows.
    pub dark: Color,
    /// What is chosen, pointed at or new, with a soft light round it. Nothing else.
    pub accent: Color,
    /// Extra darkness in the glass, 0 to 1. Zero is the clear look. Bright sky and
    /// snow need some.
    pub tint: f32,
    /// Scales lines, corners and shadows. One is right for a frame 1080 units high.
    pub weight: f32,
}
impl Default for Glass {
    fn default() -> Self {
        Self { ink: srgb(0xfff8e2), dark: srgb(0x061218), accent: srgb(0x45f0dc), tint: 0., weight: 1. }
    }
}

/// A sheet of glass with its own coordinates, from zero to `size`. It can be turned
/// and bent; everything placed through `at` follows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub size: Vec2,
    /// Top left, top right, bottom right, bottom left, in overlay units.
    pub corners: [Vec2; 4],
    /// How far the middle of the top and of the bottom edge hangs down.
    pub bow: [f32; 2],
    /// Length of the cut at each corner.
    pub cut: f32,
}
impl Pane {
    pub fn flat(r: Rect) -> Self {
        let (a, b) = (r.at, r.at + r.size);
        Self { size: r.size, corners: [a, vec2(b.x, a.y), b, vec2(a.x, b.y)], bow: [0.; 2], cut: 18. }
    }
    /// Turned away at the right by `turn`, a share of the height (at the left when it
    /// is negative), and bent like a window round the player.
    pub fn turned(r: Rect, turn: f32) -> Self {
        let mut pane = Self::flat(r);
        let d = r.size.y * turn.abs().min(0.9) * 0.5;
        let side = if turn < 0. { [0, 3] } else { [1, 2] };
        pane.corners[side[0]].y += d;
        pane.corners[side[1]].y -= d;
        pane.bow = [d * 0.55, -d * 0.55];
        pane
    }
    /// From pane coordinates to the overlay.
    pub fn at(&self, p: Vec2) -> Vec2 {
        let t = p / self.size;
        let [a, b, c, d] = self.corners;
        let hang = self.bow[0] + (self.bow[1] - self.bow[0]) * t.y;
        a.lerp(b, t.x).lerp(d.lerp(c, t.x), t.y) + Vec2::Y * hang * 4. * t.x * (1. - t.x)
    }
    /// From the overlay to pane coordinates, for the pointer.
    pub fn local(&self, p: Vec2) -> Vec2 {
        let mut q = self.size * 0.5;
        for _ in 0..12 {
            let miss = p - self.at(q);
            let x = self.at(q + Vec2::X) - self.at(q);
            let y = self.at(q + Vec2::Y) - self.at(q);
            let det = x.perp_dot(y);
            if det.abs() < 1e-6 { break; }
            q += vec2(miss.perp_dot(y), x.perp_dot(miss)) / det;
        }
        q
    }
    /// The outline of a cut rectangle on the pane, clockwise, with points close
    /// enough together to follow the bend.
    fn outline(&self, r: Rect, cut: f32) -> Vec<Vec2> {
        let cut = cut.min(r.size.min_element() * 0.5).max(0.);
        let (a, b) = (r.at, r.at + r.size);
        let corners = [
            vec2(a.x + cut, a.y), vec2(b.x - cut, a.y), vec2(b.x, a.y + cut), vec2(b.x, b.y - cut),
            vec2(b.x - cut, b.y), vec2(a.x + cut, b.y), vec2(a.x, b.y - cut), vec2(a.x, a.y + cut),
        ];
        let mut out = vec![];
        for (i, &from) in corners.iter().enumerate() {
            let to = corners[(i + 1) % 8];
            let steps = if i % 2 == 0 { self.steps(from.distance(to)) } else { 1 };
            out.extend((0..steps).map(|k| self.at(from.lerp(to, k as f32 / steps as f32))));
        }
        out.dedup_by(|a, b| a.distance_squared(*b) < 1e-4);
        out
    }
    /// As `outline`, with round corners.
    fn rounded(&self, r: Rect, radius: f32) -> Vec<Vec2> {
        let radius = radius.min(r.size.min_element() * 0.5).max(0.);
        let (a, b) = (r.at + radius, r.at + r.size - radius);
        let centers = [vec2(b.x, a.y), b, vec2(a.x, b.y), a];
        let mut out = vec![];
        for (i, c) in centers.iter().enumerate() {
            let turn = (i as f32 - 1.) * FRAC_PI_2;
            let bend: Vec<_> = (0..=ROUND).map(|k| *c + radius * Vec2::from_angle(turn + FRAC_PI_2 * k as f32 / ROUND as f32)).collect();
            let to = centers[(i + 1) % 4] + radius * Vec2::from_angle(turn + FRAC_PI_2);
            let from = bend[ROUND];
            out.extend(&bend);
            let steps = self.steps(from.distance(to));
            out.extend((1..steps).map(|k| from.lerp(to, k as f32 / steps as f32)));
        }
        out.iter_mut().for_each(|p| *p = self.at(*p));
        out.dedup_by(|a, b| a.distance_squared(*b) < 1e-4);
        out
    }
    fn steps(&self, length: f32) -> usize {
        if self.bow == [0.; 2] { 1 } else { ((length / 24.).ceil() as usize).clamp(1, 48) }
    }
}

/// What a bar shows. Shares are of its whole width.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    pub share: f32,
    /// Lost just now: drawn pale after the filled part.
    pub lost: f32,
    /// Linear colour of the filled part, as `srgb` gives it.
    pub colour: Color,
    /// A heavier line while it is being hurt or is nearly empty.
    pub hurt: bool,
    /// Marks between this many equal parts; none for 0 or 1.
    pub parts: usize,
}

/// How a cell stands out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cell {
    Empty,
    #[default]
    Filled,
    Hovered,
    Chosen,
    /// There, but not to be used now.
    Locked,
}

/// A colour and opacity picked on a page that blends stored sRGB values, as
/// linear light with the opacity that looks the same over a middle tone.
fn seen(hex: u32, alpha: f32) -> [f32; 4] {
    let c = srgb(hex);
    let stored = |v: f32| v.powf(1. / 2.2);
    let back = 0.35f32;
    let (mut change, mut most) = (0., 0.);
    for v in c {
        let goal = (back + (stored(v) - back) * alpha).powf(2.2);
        change += (goal - back.powf(2.2)).abs();
        most += (v - back.powf(2.2)).abs();
    }
    [c[0], c[1], c[2], if most < 1e-4 { alpha } else { (change / most).clamp(0., 1.) }]
}
fn ramp(stops: &[(f32, [f32; 4])], t: f32) -> [f32; 4] {
    let i = stops.partition_point(|s| s.0 <= t);
    if i == 0 { return stops[0].1; }
    if i == stops.len() { return stops[i - 1].1; }
    let (a, b) = (stops[i - 1], stops[i]);
    let k = (t - a.0) / (b.0 - a.0).max(1e-6);
    std::array::from_fn(|n| a.1[n] + (b.1[n] - a.1[n]) * k)
}

impl Glass {
    /// A sheet of glass with its double outline and small diamonds at the sides.
    pub fn panel(&self, ui: &mut Overlay, pane: &Pane) {
        let whole = Rect { at: Vec2::ZERO, size: pane.size };
        let stops = [(0., seen(0xd4ecdb, 0.125)), (0.42, seen(0x10242a, 0.20)),
            (0.78, seen(0x0e212a, 0.28)), (1., seen(0xb3deda, 0.07))];
        // The light falls in at the upper left.
        self.sheet(ui, pane, whole, pane.cut, false, 0.6, &stops);
        let line = pane.outline(whole, pane.cut);
        self.edge(ui, &line, true, 2.1, 1.);
        let gap = 9. * self.weight;
        for (y, ends) in [(gap, pane.cut), (pane.size.y - gap, pane.cut)] {
            let n = pane.steps(pane.size.x).max(8);
            let line: Vec<_> = (0..=n).map(|i| {
                pane.at(vec2(ends + (pane.size.x - 2. * ends) * i as f32 / n as f32, y))
            }).collect();
            ui.smooth_line(&line, false, 1.3 * self.weight, self.ink, |_| 0.49);
        }
        for x in [gap, pane.size.x - gap] {
            let line = [pane.at(vec2(x, pane.cut * 1.6)), pane.at(vec2(x, pane.size.y - pane.cut * 1.6))];
            ui.smooth_line(&line, false, 1.3 * self.weight, self.ink, |_| 0.38);
        }
        if pane.size.y > 160. {
            for x in [0., pane.size.x] {
                for y in [0.3, 0.72] {
                    self.diamond(ui, pane.at(vec2(x, pane.size.y * y)), 4.8);
                }
            }
        }
    }
    /// A cell on a pane, in the pane's coordinates.
    pub fn cell(&self, ui: &mut Overlay, pane: &Pane, r: Rect, state: Cell) {
        let round = r.size.min_element() * 0.13;
        let stops = [(0., seen(0xddf1df, 0.09)), (0.45, seen(0x092028, 0.20)), (1., seen(0x09161b, 0.40))];
        self.sheet(ui, pane, r, round, true, 0., &stops);
        let line = pane.rounded(r, round);
        match state {
            Cell::Chosen => {
                self.shining(ui, pane, r, round);
                self.accented().diamond(ui, pane.at(r.at + vec2(r.size.x * 0.5, -3. * self.weight)), 6.75);
            }
            Cell::Hovered => self.lit(ui, &line, true, 2.4, 0.6),
            Cell::Filled => self.edge(ui, &line, true, 2.1, 0.7),
            Cell::Empty => self.edge(ui, &line, true, 2.1, 0.28),
            Cell::Locked => self.edge(ui, &line, true, 1.6, 0.2),
        }
    }
    /// What makes a chosen cell, over the glass of a filled one.
    fn shining(&self, ui: &mut Overlay, pane: &Pane, r: Rect, round: f32) {
        let w = self.weight;
        let shine = [(0., seen(0xfff8e2, 0.20)), (0.6, seen(0xf3eecb, 0.03)), (1., seen(0xfff8e2, 0.12))];
        self.sheet(ui, pane, r, round, true, 0., &shine);
        self.lit(ui, &pane.rounded(r.inset(-2.2 * w), round + 3. * w), true, 3.9, 1.);
        let inner = pane.rounded(r.inset(5.2 * w), round - 3. * w);
        ui.smooth_line(&inner, true, 1.5 * w, self.accent, |_| 0.6);
    }
    /// A chosen cell as the whole of a row, without the diamond on its upper edge: other rows
    /// lie close over it.
    pub fn chosen_row(&self, ui: &mut Overlay, pane: &Pane, r: Rect) {
        let round = (r.size.min_element() * 0.13).max(6.);
        let stops = [(0., seen(0xddf1df, 0.09)), (0.45, seen(0x092028, 0.20)), (1., seen(0x09161b, 0.40))];
        self.sheet(ui, pane, r, round, true, 0., &stops);
        self.shining(ui, pane, r, round);
    }
    /// The time a cell still has to wait: the share `left` is dark, and the
    /// dark gives way clockwise from the top. Draw it over the icon and before the number.
    pub fn cooling(&self, ui: &mut Overlay, pane: &Pane, r: Rect, left: f32) {
        let left = if left.is_finite() { left.clamp(0., 1.) } else { 0. };
        if left <= 0. { return; }
        let r = r.inset(1.5 * self.weight);
        let round = r.size.min_element() * 0.13;
        let middle = r.at + r.size * 0.5;
        // Where a ray from the middle leaves the round square, found by halving.
        let rim = |turn: f32| {
            let ray = Vec2::from_angle(turn - FRAC_PI_2);
            let (mut near, mut far) = (0., r.size.length());
            for _ in 0..18 {
                let mid = (near + far) * 0.5;
                let q = (ray * mid).abs() - (r.size * 0.5 - round);
                let outside = q.max(Vec2::ZERO).length() + q.max_element().min(0.) > round;
                if outside { far = mid } else { near = mid }
            }
            pane.at(middle + ray * near)
        };
        let n = ((left * 48.).ceil() as usize).max(1);
        let dark = seen(0x04090b, 0.8);
        let center = pane.at(middle);
        for i in 0..n {
            let at = |i: usize| rim(TAU * (1. - left * i as f32 / n as f32));
            ui.shaded([(center, dark), (at(i), dark), (at(i + 1), dark)]);
        }
        if left < 1. {
            // Both sides of the wedge in ink, faint, so the hand can be read.
            for turn in [0., TAU * (1. - left)] {
                ui.smooth_line(&[center, rim(turn)], false, 1.3 * self.weight, self.ink, |_| 0.35);
            }
        }
    }
    /// A bar with pointed ends. See `Bar`.
    pub fn bar(&self, ui: &mut Overlay, r: Rect, bar: &Bar) {
        let w = self.weight;
        let share = |v: f32| if v.is_finite() { v.clamp(0., 1.) } else { 0. };
        let (full, lost) = (share(bar.share), share(bar.share + bar.lost.max(0.)));
        let point = (10.5 * w).min(r.size.y * 0.45).min(r.size.x * 0.5);
        let fill = |ui: &mut Overlay, from: f32, to: f32, colour: &dyn Fn(f32) -> [f32; 4]| {
            let mut xs = vec![from, to];
            xs.extend([point, r.size.x - point].into_iter().filter(|x| (from..to).contains(x)));
            xs.sort_by(f32::total_cmp);
            let half = |x: f32| (x.min(r.size.x - x) / point.max(1e-3)).clamp(0., 1.) * 0.5;
            for x in xs.windows(2).filter(|x| x[1] > x[0]) {
                const ROWS: usize = 6;
                let vertex = |x: f32, row: usize| {
                    let y = 0.5 + half(x) * (2. * row as f32 / ROWS as f32 - 1.);
                    (r.at + vec2(x, y * r.size.y), colour(y))
                };
                for row in 0..ROWS {
                    let q = [vertex(x[0], row), vertex(x[1], row), vertex(x[1], row + 1), vertex(x[0], row + 1)];
                    ui.shaded([q[0], q[1], q[2]]);
                    ui.shaded([q[0], q[2], q[3]]);
                }
            }
        };
        let bed = seen(0x071418, 0.62);
        fill(ui, 0., r.size.x, &|_| bed);
        if lost > full {
            let pale = seen(0xfff8e2, 0.72);
            fill(ui, r.size.x * full, r.size.x * lost, &|_| pale);
        }
        if full > 0. {
            // Light above and shade below, mixed as stored values like the page.
            let shine = [(0., [1., 0.973, 0.886, 0.34]), (0.42, [1., 0.973, 0.886, 0.05]),
                (0.43, [0.016, 0.035, 0.043, 0.02]), (1., [0.016, 0.035, 0.043, 0.34])];
            let base = bar.colour.map(|v| v.max(0.).powf(1. / 2.2));
            fill(ui, 0., r.size.x * full, &|y| {
                let s = ramp(&shine, y);
                let mix = |n: usize| (base[n] + (s[n] - base[n]) * s[3]).powf(2.2);
                [mix(0), mix(1), mix(2), 1.]
            });
            if full < 1. {
                let x = (r.size.x * full).clamp(point, r.size.x - point);
                if (r.size.x * full - x).abs() < 0.5 {
                    ui.smooth_line(&[r.at + vec2(x, 0.), r.at + vec2(x, r.size.y)], false, 2.4 * w, self.ink, |_| 0.85);
                }
            }
        }
        for i in 1..bar.parts {
            let x = r.size.x * i as f32 / bar.parts as f32;
            ui.smooth_line(&[r.at + vec2(x, r.size.y * 0.55), r.at + vec2(x, r.size.y)], false, 1.35 * w, self.ink, |_| 0.5);
        }
        let (a, b, m) = (r.at, r.at + r.size, r.at.y + r.size.y * 0.5);
        let line = [vec2(a.x + point, a.y), vec2(b.x - point, a.y), vec2(b.x, m),
            vec2(b.x - point, b.y), vec2(a.x + point, b.y), vec2(a.x, m)];
        self.edge(ui, &line, true, if bar.hurt { 3.6 } else { 1.95 }, if bar.hurt { 1. } else { 0.8 });
    }
    /// The experience line along the whole width: `share` of the level, of which
    /// `gained` came just now.
    pub fn experience(&self, ui: &mut Overlay, r: Rect, share: f32, gained: f32) {
        let part = |v: f32| if v.is_finite() { v.clamp(0., 1.) } else { 0. };
        let (share, before) = (part(share), part(share - gained.max(0.)));
        let mut plain = |x: f32, to: f32, top: f32, low: f32, c: [f32; 4]| {
            let p = |x: f32, y: f32| (r.at + r.size * vec2(x, y), c);
            ui.shaded([p(x, top), p(to, top), p(to, low)]);
            ui.shaded([p(x, top), p(to, low), p(x, low)]);
        };
        plain(0., 1., 0., 1., seen(0x071418, 0.72));
        plain(0., before, 0., 0.4, seen(0xf7e2a0, 1.));
        plain(0., before, 0.4, 1., seen(0xc99f3c, 1.));
        let [red, green, blue] = self.accent;
        plain(before, share, 0., 1., [red, green, blue, 1.]);
        for i in 1..20 {
            let x = i as f32 / 20.;
            let top = if i % 5 == 0 { 0. } else { 0.5 };
            // Dark on the gold and pale on the empty part.
            let ink = if x < share { srgb(0x3a2a08) } else { self.ink };
            ui.smooth_line(&[r.at + r.size * vec2(x, top), r.at + r.size * vec2(x, 1.)], false, 1.5 * self.weight, ink, |_| 0.6);
        }
        ui.smooth_line(&[r.at, r.at + vec2(r.size.x, 0.)], false, 1.5 * self.weight, self.ink, |_| 0.7);
        if before < share {
            self.glow(ui, &[r.at + r.size * vec2(before, 0.), r.at + r.size * vec2(share, 0.)], false, 1.);
        }
        self.diamond(ui, r.at + r.size * vec2(share, 0.4), 9.);
    }
    /// An open arc in ink, clockwise from one angle to another, in degrees from the right.
    pub fn arc(&self, ui: &mut Overlay, center: Vec2, radius: f32, from: f32, to: f32, width: f32, alpha: f32) {
        let turn = (to - from).clamp(0., 360.);
        let n = ((turn / 360. * (radius * 0.9).clamp(16., 96.)).ceil() as usize).max(2);
        let closed = turn >= 360.;
        let line: Vec<_> = (0..n + usize::from(!closed)).map(|i| {
            center + radius * Vec2::from_angle((from + turn * i as f32 / n as f32).to_radians())
        }).collect();
        self.edge(ui, &line, closed, width, alpha);
    }
    /// The ring round a portrait and its two open arcs. Draw the picture first, with
    /// `Overlay::round_icon`. The ring is heavier in a fight.
    pub fn portrait(&self, ui: &mut Overlay, center: Vec2, radius: f32, fight: bool) {
        self.arc(ui, center, radius, 0., 360., if fight { 4.5 } else { 2.7 }, 1.);
        for from in [20., 200.] {
            self.arc(ui, center, radius + 6.75 * self.weight, from, from + 140., 1.35, 0.55);
        }
    }
    /// A dark diamond with an ink line, for a level number. `r` is half its width.
    pub fn badge(&self, ui: &mut Overlay, p: Vec2, r: f32) {
        let line = [p - Vec2::Y * r, p + Vec2::X * r, p + Vec2::Y * r, p - Vec2::X * r];
        ui.smooth_fill(&line, srgb(0x0a1c21), 0.94);
        self.edge(ui, &line, true, 2.25, 1.);
    }
    /// The bed and frame of an effect: round for help, a cut square for harm.
    pub fn effect(&self, ui: &mut Overlay, r: Rect, harm: bool) {
        let middle = r.at + r.size * 0.5;
        if harm {
            let line = Pane::flat(r).outline(Rect { at: Vec2::ZERO, size: r.size }, 6. * self.weight);
            let [red, green, blue, a] = seen(0x2a0f0d, 0.78);
            ui.smooth_fill(&line, [red, green, blue], a);
            Self { ink: srgb(0xff9a84), ..*self }.edge(ui, &line, true, 2.1, 1.);
        } else {
            let radius = r.size.min_element() * 0.5 - self.weight;
            let line: Vec<_> = (0..32).map(|i| middle + radius * Vec2::from_angle(TAU * i as f32 / 32.)).collect();
            let [red, green, blue, a] = seen(0x07161b, 0.7);
            ui.smooth_fill(&line, [red, green, blue], a);
            self.edge(ui, &line, true, 2.1, 1.);
        }
    }
    /// The knot at one end of a large word, with its line running away from the word:
    /// to the right when `line` is above zero and to the left below it.
    pub fn knot(&self, ui: &mut Overlay, p: Vec2, line: f32, scale: f32) {
        let k = 1.5 * scale;
        let away = line.signum();
        let at = |x: f32, y: f32| p + vec2(x * away, y) * k;
        let strokes: [&[[f32; 2]]; 6] = [
            &[[0., 0.], [15., -10.], [42., 8.], [55., 0.], [42., -8.], [15., 10.], [0., 0.]],
            &[[8., 0.], [15., -5.], [29., 4.]],
            &[[47., 0.], [42., 3.], [29., -6.]],
            &[[21., -6.], [30., -12.], [38., -6.]],
            &[[21., 6.], [30., 12.], [38., 6.]],
            &[],
        ];
        for (i, s) in strokes.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let mut points: Vec<_> = s.iter().map(|[x, y]| at(*x, *y)).collect();
            if i == 0 { points.pop(); }
            self.edge(ui, &points, i == 0, 1.8, 1.);
        }
        let long = line.abs() / k;
        self.edge(ui, &[at(55., 0.), at(55. + long, 0.)], false, 1.8, 1.);
        self.edge(ui, &[at(60., 5.), at(55. + long * 0.5, 5.)], false, 1.8, 1.);
        self.diamond(ui, at(55. + long, 0.), 6.);
    }
    /// A small open or filled diamond in a row, for things counted one by one.
    pub fn dot(&self, ui: &mut Overlay, p: Vec2, full: bool) {
        let r = 7.8 * self.weight;
        let line = [p - Vec2::Y * r, p + Vec2::X * r, p + Vec2::Y * r, p - Vec2::X * r];
        if full { ui.smooth_fill(&line, self.ink, 1.); }
        self.edge(ui, &line, true, 2.1, 1.);
    }
    /// Text with its dark halo. Placed, wrapped and measured like `Overlay::label_at`.
    pub fn text(&self, ui: &mut Overlay, p: Vec2, text: &str, font: &'static Type, style: TextStyle) -> TextLayout {
        self.text_in(ui, p, text, font, self.ink, style)
    }
    /// As `text`, in another colour, for the few that mean something.
    pub fn text_in(&self, ui: &mut Overlay, p: Vec2, text: &str, font: &'static Type, color: Color, style: TextStyle) -> TextLayout {
        let layout = ui.measure_text(p, text, font, style);
        let scale = ui.text_scale(font);
        for line in &layout.lines {
            ui.label_haloed(line.baseline, &line.text, font, color, self.dark, scale, 0.);
        }
        layout
    }
    /// One line from `p`, a point on its baseline, `scale` times its size. It measures nothing
    /// and keeps nothing: for short text that many places draw anew in every frame.
    pub fn line_in(&self, ui: &mut Overlay, p: Vec2, text: &str, font: &'static Type, color: Color, scale: f32) {
        let scale = scale * ui.text_scale(font);
        ui.label_haloed(p, text, font, color, self.dark, scale, 0.);
    }
    /// One line of widely set capitals centred on `p`, a point on its baseline.
    /// Returns its width.
    pub fn heading(&self, ui: &mut Overlay, p: Vec2, text: &str, font: &'static Type) -> f32 {
        let scale = ui.text_scale(font);
        let gap = font.height() * scale * 0.052;
        let width = ui.text_width(font, text) + gap * text.chars().count().saturating_sub(1) as f32;
        ui.label_haloed(p - vec2(width * 0.5, 0.), text, font, self.ink, self.dark, scale, gap);
        width
    }
    /// A soft dark oval behind text or a picture without a cell. Put it under
    /// longer text over busy ground. It fades as `tint` grows: on a bright scene
    /// an oval is a smudge, and the halo reads well there without it.
    pub fn shade(&self, ui: &mut Overlay, center: Vec2, radii: Vec2, strength: f32) {
        let stops = [(0., 0.96), (0.24, 0.89), (0.48, 0.82), (0.63, 0.57), (0.78, 0.32), (0.89, 0.12), (1., 0.)];
        const N: usize = 40;
        let point = |i: usize, r: f32| center + radii * r * Vec2::from_angle(std::f32::consts::TAU * i as f32 / N as f32);
        let ink = |a: f32| seen(0x09191d, a * strength.clamp(0., 1.) * (1. - 2. * self.tint).clamp(0., 1.));
        for w in stops.windows(2) {
            let (a, b) = (ink(w[0].1), ink(w[1].1));
            for i in 0..N {
                ui.shaded([(point(i, w[0].0), a), (point(i + 1, w[0].0), a), (point(i + 1, w[1].0), b)]);
                ui.shaded([(point(i, w[0].0), a), (point(i + 1, w[1].0), b), (point(i, w[1].0), b)]);
            }
        }
    }
    /// A thin rule that fades out at both ends.
    pub fn rule(&self, ui: &mut Overlay, from: Vec2, to: Vec2) {
        let line: Vec<_> = (0..=8).map(|i| from.lerp(to, i as f32 / 8.)).collect();
        ui.smooth_line(&line, false, 1.5 * self.weight, self.ink, |t| 1. - (2. * t - 1.).abs());
    }
    /// A small filled diamond, the only ornament.
    pub fn diamond(&self, ui: &mut Overlay, p: Vec2, r: f32) {
        let r = r * self.weight;
        let at = |r: f32| [p - Vec2::Y * r, p + Vec2::X * r, p + Vec2::Y * r, p - Vec2::X * r];
        ui.smooth_fill(&at(r + 1.5 * self.weight), self.dark, 0.5);
        ui.smooth_fill(&at(r), self.ink, 1.);
    }
    /// The field that takes what is typed.
    pub fn focus(&self, ui: &mut Overlay, pane: &Pane, r: Rect) {
        self.lit(ui, &pane.rounded(r, (9. * self.weight).min(r.size.y * 0.3)), true, 2.25, 0.8);
    }
    /// The chosen row of a list: a line over and under it and a light fill, all
    /// fading to both ends, and a diamond at the left.
    pub fn row(&self, ui: &mut Overlay, pane: &Pane, r: Rect) {
        const N: usize = 16;
        let fade = |t: f32| (t.min(1. - t) / 0.12).clamp(0., 1.);
        let [red, green, blue] = self.accent;
        for i in 0..N {
            let at = |i: usize, y: f32| {
                let t = i as f32 / N as f32;
                (pane.at(r.at + r.size * vec2(t, y)), [red, green, blue, 0.07 * fade(t)])
            };
            ui.shaded([at(i, 0.), at(i + 1, 0.), at(i + 1, 1.)]);
            ui.shaded([at(i, 0.), at(i + 1, 1.), at(i, 1.)]);
        }
        for y in [0., 1.] {
            let line: Vec<_> = (0..=N).map(|i| pane.at(r.at + r.size * vec2(i as f32 / N as f32, y))).collect();
            ui.smooth_line(&line, false, 9. * self.weight, self.accent, |t| 0.10 * fade(t));
            ui.smooth_line(&line, false, 2.25 * self.weight, self.accent, |t| 0.75 * fade(t));
        }
        self.accented().diamond(ui, pane.at(r.at + vec2(0., r.size.y * 0.5)), 6.);
    }
    /// The same glass with the accent in place of ink.
    pub fn accented(&self) -> Self {
        Self { ink: self.accent, ..*self }
    }
    /// An accent line with its light. `strength` is that of the light.
    fn lit(&self, ui: &mut Overlay, line: &[Vec2], closed: bool, width: f32, strength: f32) {
        self.glow(ui, line, closed, strength);
        self.accented().edge(ui, line, closed, width, 1.);
    }
    /// Light round a line, thinner the farther out it is.
    fn glow(&self, ui: &mut Overlay, line: &[Vec2], closed: bool, strength: f32) {
        for (width, alpha) in [(24., 0.03), (17., 0.05), (11., 0.08), (6.5, 0.14)] {
            ui.smooth_line(line, closed, width * self.weight, self.accent, |_| alpha * strength);
        }
    }
    /// An ink line over its own shadow.
    fn edge(&self, ui: &mut Overlay, line: &[Vec2], closed: bool, width: f32, alpha: f32) {
        let w = self.weight;
        let low: Vec<_> = line.iter().map(|p| *p + Vec2::Y * 1.5 * w).collect();
        ui.smooth_line(&low, closed, (width + 3.) * w, self.dark, |_| 0.28 * alpha);
        ui.smooth_line(&low, closed, (width + 1.) * w, self.dark, |_| 0.45 * alpha);
        ui.smooth_line(line, closed, width * w, self.ink, |_| alpha);
    }
    /// Fill a rectangle with cut or round corners on the pane. `colour` takes the place from 0 to 1.
    fn sheet(&self, ui: &mut Overlay, pane: &Pane, r: Rect, cut: f32, round: bool, lean: f32, stops: &[(f32, [f32; 4])]) {
        let cut = cut.min(r.size.min_element() * 0.5).max(0.);
        let columns = pane.steps(r.size.x).max(6);
        // How far in from the end of the corner a round one is, by its angle.
        let bend: Vec<f32> = (1..ROUND).map(|i| cut * (1. - (FRAC_PI_2 * i as f32 / ROUND as f32).cos())).collect();
        let mut xs = vec![0.];
        if round { xs.extend(&bend); }
        xs.extend((0..=columns).map(|i| cut + (r.size.x - 2. * cut) * i as f32 / columns as f32));
        if round { xs.extend(bend.iter().rev().map(|x| r.size.x - x)); }
        xs.push(r.size.x);
        // The bands follow the light, so its slant has no steps, and each stop is a line of them.
        let mut levels = vec![0.];
        for w in stops.windows(2) {
            let n = ((w[1].0 - w[0].0) * 8.).ceil().max(1.) as usize;
            levels.extend((1..=n).map(|i| w[0].0 + (w[1].0 - w[0].0) * i as f32 / n as f32));
        }
        let tint = seen(0x09191d, self.tint.clamp(0., 1.));
        let vertex = |x: f32, level: f32| {
            let mut lost = (cut - x).max(x - (r.size.x - cut)).max(0.);
            if round { lost = cut - (cut * cut - lost * lost).max(0.).sqrt(); }
            let across = lean * x / r.size.x;
            let y = (((1. + lean) * level - across) * r.size.y).clamp(lost, r.size.y - lost);
            let top = ramp(stops, (across + y / r.size.y) / (1. + lean));
            // The clear look over the extra darkness, as one layer.
            let a = top[3] + tint[3] * (1. - top[3]);
            let mix = |n: usize| (top[n] * top[3] + tint[n] * tint[3] * (1. - top[3])) / a.max(1e-6);
            (y, (pane.at(r.at + vec2(x, y)), [mix(0), mix(1), mix(2), a]))
        };
        for x in xs.windows(2) {
            for l in levels.windows(2) {
                let q = [vertex(x[0], l[0]), vertex(x[1], l[0]), vertex(x[1], l[1]), vertex(x[0], l[1])];
                // A side without height is a corner, or the band is not in this column.
                if q[2].0 > q[1].0 { ui.shaded([q[0].1, q[1].1, q[2].1]); }
                if q[3].0 > q[0].0 { ui.shaded([q[0].1, q[2].1, q[3].1]); }
            }
        }
    }
}

impl Overlay {
    /// One triangle with a colour and opacity at each corner.
    pub fn shaded(&mut self, corners: [(Vec2, [f32; 4]); 3]) {
        for (p, [r, g, b, a]) in corners {
            let p = p / (self.layout.size * 0.5) - Vec2::ONE;
            self.vertices.push([p.x, -p.y, a.clamp(0., 1.), r, g, b, 0., 0., 0.]);
        }
    }
    /// A line through `points` with mitred joints. Its sides fade over one physical
    /// pixel, so slanted and curved lines stay smooth. `alpha` takes the distance
    /// along the points from 0 to 1.
    pub fn smooth_line(&mut self, points: &[Vec2], closed: bool, width: f32, color: Color, alpha: impl Fn(f32) -> f32) {
        let n = points.len();
        if n < 2 { return; }
        let px = self.pixel_size();
        // Thinner than a pixel: keep the pixel and fade it.
        let thin = (width / px).min(1.);
        let half = width.max(px) * 0.5;
        let (inner, outer) = (half - px * 0.5, half + px * 0.5);
        let side = |i: usize| {
            let normal = |a: usize, b: usize| (points[b] - points[a]).normalize_or_zero().perp();
            let before = (closed || i > 0).then(|| normal((i + n - 1) % n, i));
            let after = (closed || i + 1 < n).then(|| normal(i, (i + 1) % n));
            let (a, b) = (before.or(after).unwrap(), after.or(before).unwrap());
            let sum = (a + b).normalize_or(a);
            sum / sum.dot(a).max(0.5)
        };
        let last = if closed { n } else { n - 1 };
        for i in 0..last {
            let j = (i + 1) % n;
            let a = |k: usize| alpha(k as f32 / last as f32).clamp(0., 1.) * thin;
            let (from, to) = (a(i), a(i + 1));
            let row = |k: usize, a: f32| {
                let s = side(k);
                [(-outer, 0.), (-inner, a), (inner, a), (outer, 0.)]
                    .map(|(d, a)| (points[k] + s * d, [color[0], color[1], color[2], a]))
            };
            let (p, q) = (row(i, from), row(j, to));
            for k in 0..3 {
                if k == 1 && inner <= 0. { continue; }
                self.shaded([p[k], q[k], q[k + 1]]);
                self.shaded([p[k], q[k + 1], p[k + 1]]);
            }
        }
    }
    /// A filled convex shape whose rim fades over one physical pixel.
    pub fn smooth_fill(&mut self, points: &[Vec2], color: Color, alpha: f32) {
        let n = points.len();
        if n < 3 { return; }
        let middle = points.iter().sum::<Vec2>() / n as f32;
        let px = self.pixel_size() * 0.5;
        let ink = |a: f32| [color[0], color[1], color[2], a];
        let grown = |p: Vec2, d: f32| {
            let v = p - middle;
            let l = v.length().max(1e-4);
            middle + v / l * (l + d).max(0.)
        };
        for i in 0..n {
            let (a, b) = (points[i], points[(i + 1) % n]);
            let (ai, bi, ao, bo) = (grown(a, -px), grown(b, -px), grown(a, px), grown(b, px));
            self.shaded([(middle, ink(alpha)), (ai, ink(alpha)), (bi, ink(alpha))]);
            self.shaded([(ai, ink(alpha)), (ao, ink(0.)), (bo, ink(0.))]);
            self.shaded([(ai, ink(alpha)), (bo, ink(0.)), (bi, ink(alpha))]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::BODY;
    use glam::Mat4;

    fn drawn(back: u8, paint: impl FnOnce(&mut Overlay)) -> image::RgbaImage {
        let mut ui = Overlay::for_frame(Mat4::IDENTITY, 960, 540);
        ui.set_scale(2.); // One unit is one pixel.
        paint(&mut ui);
        let mut image = image::RgbaImage::from_pixel(960, 540, image::Rgba([back, back, back, 255]));
        ui.rasterize(&mut image, &[], &Default::default());
        image
    }
    #[test]
    fn a_point_on_a_bent_pane_is_found_again() {
        for turn in [-0.3, 0., 0.25] {
            let pane = Pane::turned(Rect::new(40., 60., 700., 500.), turn);
            for p in [vec2(0., 0.), vec2(350., 250.), vec2(690., 30.), vec2(12., 480.)] {
                assert!(pane.local(pane.at(p)).distance(p) < 0.05, "{turn} {p}");
            }
        }
    }
    #[test]
    fn text_reads_on_white_and_on_black() {
        for back in [0, 128, 255] {
            let image = drawn(back, |ui| {
                Glass::default().text(ui, vec2(40., 40.), "HELLO", &BODY, TextStyle::default());
            });
            let luma: Vec<_> = image.pixels().map(|p| p.0[1]).collect();
            assert!(luma.iter().filter(|&&v| v > 235).count() > 40, "ink on {back}");
            if back > 0 {
                assert!(luma.iter().filter(|&&v| v < 70).count() > 100, "halo on {back}");
            }
        }
    }
    #[test]
    fn text_shows_after_any_number_of_triangles() {
        let lit = |triangles: usize| {
            let image = drawn(0, |ui| {
                for _ in 0..triangles { ui.shaded([(Vec2::ZERO, [0.; 4]); 3]); }
                Glass::default().text(ui, vec2(40., 40.), "HELLO", &BODY, TextStyle::default());
            });
            image.pixels().filter(|p| p.0[1] > 200).count()
        };
        assert!(lit(0) > 40);
        assert_eq!(lit(0), lit(1));
    }
    #[test]
    fn a_slanted_line_has_soft_sides_and_a_steady_weight() {
        let light = |b: Vec2| {
            let image = drawn(0, |ui| {
                ui.smooth_line(&[vec2(60., 60.), b], false, 3., [1.; 3], |_| 1.);
            });
            let shades: std::collections::HashSet<_> = image.pixels().map(|p| p.0[0]).collect();
            let sum: f32 = image.pixels().map(|p| (p.0[0] as f32 / 255.).powf(2.2)).sum();
            (shades.len(), sum / b.distance(vec2(60., 60.)))
        };
        let (shades, slanted) = light(vec2(400., 157.));
        let (_, level) = light(vec2(400., 60.));
        assert!(shades > 8, "{shades} shades");
        assert!((slanted - level).abs() < 0.25, "{slanted} against {level}");
    }
    #[test]
    fn a_bar_shows_its_share_and_what_was_lost() {
        let image = drawn(120, |ui| {
            let bar = Bar { share: 0.5, lost: 0.2, colour: srgb(0xc9372c), ..Default::default() };
            Glass::default().bar(ui, Rect::new(100., 100., 400., 40.), &bar);
        });
        let at = |x: u32| image.get_pixel(x, 118).0;
        assert!(at(200)[0] > 180 && at(200)[1] < 110, "filled {:?}", at(200));
        assert!(at(340)[0] > 180 && at(340)[1] > 180, "lost {:?}", at(340));
        assert!(at(440)[0] < 90, "empty {:?}", at(440));
        assert_eq!(image.get_pixel(102, 104).0[0], 120, "the end is pointed");
        // Wrong numbers draw an empty bar and nothing outside it.
        drawn(0, |ui| Glass::default().bar(ui, Rect::new(10., 10., 90., 12.), &Bar { share: f32::NAN, lost: f32::NAN, ..Default::default() }));
    }
    #[test]
    fn a_cooling_cell_clears_clockwise_from_the_top() {
        let image = drawn(200, |ui| {
            let pane = Pane::flat(Rect::new(100., 100., 100., 100.));
            Glass::default().cooling(ui, &pane, Rect::new(0., 0., 100., 100.), 0.25);
        });
        let dark = |x, y| image.get_pixel(x, y).0[0] < 120;
        assert!(dark(125, 125) && !dark(175, 125) && !dark(125, 175) && !dark(175, 175));
        assert!(!dark(101, 101), "the round corner stays free");
    }
    #[test]
    fn only_the_chosen_cell_carries_the_accent() {
        let teal = |state| {
            let image = drawn(40, |ui| {
                let pane = Pane::flat(Rect::new(100., 100., 100., 100.));
                Glass::default().cell(ui, &pane, Rect::new(0., 0., 100., 100.), state);
            });
            // Light outside the line as well as the line itself.
            (image.get_pixel(150, 199).0, image.get_pixel(150, 206).0)
        };
        let (_, glow) = teal(Cell::Chosen);
        assert!(glow[1] > glow[0] + 8, "{glow:?}");
        let (line, outside) = teal(Cell::Filled);
        assert!(line[0] >= line[1] && outside == [40, 40, 40, 255], "{line:?} {outside:?}");
    }
    #[test]
    fn small_text_keeps_its_contrast_on_snow() {
        // Lightest dark next to a letter's edge, against the ink: 4.5 to 1.
        let image = drawn(255, |ui| {
            Glass::default().text(ui, vec2(40., 40.), "HILT", &BODY, TextStyle::default());
        });
        let luma = |p: [u8; 4]| 0.0722 * srgb(p[2] as u32)[2] + 0.7152 * srgb(p[1] as u32)[2] + 0.2126 * srgb(p[0] as u32)[2];
        let ink: Vec<(u32, u32)> = image.enumerate_pixels().filter(|(_, _, p)| luma(p.0) > 0.8 && p.0[0] - p.0[2].min(p.0[0]) > 20).map(|(x, y, _)| (x, y)).collect();
        assert!(!ink.is_empty());
        let mut worst = 0_f32;
        for (x, y) in ink {
            // Two pixels out from the letter there must be dark on every side.
            let near = (-3_i32..=3).flat_map(|dx| (-3_i32..=3).map(move |dy| (dx, dy)))
                .map(|(dx, dy)| luma(image.get_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32).0)).fold(1_f32, f32::min);
            worst = worst.max(near);
        }
        assert!((0.93 + 0.05) / (worst + 0.05) > 4.5, "{worst}");
    }
    #[test]
    fn more_tint_darkens_the_glass_and_the_corners_stay_open() {
        let shade = |tint| {
            let image = drawn(230, |ui| {
                Glass { tint, ..Default::default() }.panel(ui, &Pane::flat(Rect::new(40., 40., 300., 180.)));
            });
            assert_eq!(image.get_pixel(41, 41).0[0], 230, "the cut corner");
            image.get_pixel(190, 130).0[0]
        };
        let (clear, dark) = (shade(0.), shade(0.6));
        assert!(clear > 180 && dark < clear - 60, "{clear} {dark}");
    }
}
