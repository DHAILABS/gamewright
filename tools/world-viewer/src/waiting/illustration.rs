//! Optional art for both a game's own pages and the scene worker's presenter.
//! Only a completed texture crosses threads. A caption is available from the first frame.
use crate::{font::Type, overlay::{Overlay, srgb}};
use glam::{Vec2, vec2};
use std::{sync::{Arc, OnceLock}, time::{Duration, Instant}};

#[derive(Clone, Debug)]
pub struct Illustration {
    pub texture: Arc<OnceLock<wgpu::Texture>>,
    pub fallback: Option<wgpu::Texture>,
    pub lines: &'static [(&'static str, &'static str)],
    pub first: usize,
    pub since: Instant,
    pub interval: Duration,
}

impl Illustration {
    pub fn picture(&self) -> Option<&wgpu::Texture> {
        self.texture.get().or(self.fallback.as_ref())
    }

    pub fn passage(&self) -> usize {
        let step = self.since.elapsed().as_nanos() / self.interval.as_nanos().max(1);
        self.first.wrapping_add(step as usize) % self.lines.len().max(1)
    }

    /// Fill the window, cropping around the centre without stretching.
    pub fn cover(ui: &mut Overlay, texture: &wgpu::Texture) {
        let size = ui.layout().size;
        let pixels = vec2(texture.width() as f32, texture.height() as f32);
        let scale = size / pixels;
        ui.overview(size * 0.5, size, Vec2::splat(0.5), scale / scale.max_element(), 0.);
    }

    /// Preserve verse breaks and wrap prose. Fit the source beneath the whole passage,
    /// even in the narrower space between a creator's controls.
    pub fn caption(&self, ui: &mut Overlay, left: f32, room: f32, font: &'static Type) {
        let size = ui.layout().size;
        // The menu and scene worker share this first baseline. Only the
        // horizontal room can change beside the roster or creator controls.
        let baseline = size.y * 0.145;
        let bottom = (size.y * 0.31).min(size.y * 0.5 - 124. * super::grown(size));
        if self.lines.is_empty() || self.interval.is_zero() || room <= 0. || bottom <= baseline { return; }
        let (text, source) = self.lines[self.passage()];
        let mid = left + room * 0.5;
        let height = size.y / 33.;
        let scale = height / font.height();
        let width = (room * 0.9).min(40. * height);
        let source_width = font.width(source);
        let mut widest = source_width * 0.86;
        let space = font.width(" ");
        let mut rows = Vec::new();
        // Measure each word once. Preserve the wording and original verse breaks.
        for line in text.lines() {
            let (mut start, mut at, mut used) = (0, 0, 0.);
            for word in line.split(' ') {
                let advance = font.width(word);
                if at > start && (used + space + advance) * scale > width {
                    rows.push((&line[start..at - 1], used));
                    widest = widest.max(used);
                    start = at;
                    used = 0.;
                }
                if at > start { used += space; }
                used += advance;
                at += word.len() + 1;
            }
            widest = widest.max(used);
            rows.push((&line[start..], used));
        }
        let lines = rows.len() as f32 + 1.4;
        let below = (lines + 0.5) * font.height() - font.ascent();
        let scale = scale.min(width / widest.max(1.)).min((bottom - baseline) / below);
        let high = font.height() * scale;
        let band = vec2((widest * scale + 3. * high).min(room), (lines + 1.) * high);
        let top = baseline - font.ascent() * scale;
        ui.rect(vec2(mid - band.x * 0.5, top - high * 0.5), band, srgb(0x071014), 0.84);
        let mut write = |y: f32, line: &str, width: f32, scale: f32, colour| {
            let at = vec2(mid - width * scale * 0.5, top + y * high + font.ascent() * scale);
            ui.label_scaled(at, line, font, srgb(colour), scale);
        };
        for (i, &(line, width)) in rows.iter().enumerate() {
            write(i as f32, line, width, scale, 0xfff8e2);
        }
        write(rows.len() as f32 + 0.4, source, source_width, scale * 0.86, 0xf8dd8c);
    }
}
