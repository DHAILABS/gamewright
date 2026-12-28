use std::sync::OnceLock;
use std::time::Instant;

use font8x8::{UnicodeFonts, BASIC_FONTS};

use crate::checks::FarMetrics;
use crate::math::{linear_to_srgb, srgb_u8_to_linear, Vec3};
use crate::scene::SceneMesh;
use crate::texture::TextureAtlas;
use crate::tiling::build_tiled_scene;
use crate::transparent::{
    part_is_transparent, scene_has_cutout, scene_has_transparent, PartOpticalKind,
};
use crate::uv::sample_uv_checker;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TileKind {
    FrontLeft,
    Front,
    Left,
    BackRight,
    Top,
    Parts,
    MovedFrontLeft,
    MovedLeft,
    CutFrontLeft,
    CutTop,
    Far,
    Tiled,
    UvFrontLeft,
    UvFront,
    UvLeft,
    UvBackRight,
    UvTop,
    Maps,
    Atlas,
    PbrFrontLeft,
    PbrFront,
    PbrLeft,
    PbrBackRight,
    PbrTop,
    Pattern,
    Materials,
    Collision,
    Lod,
    Morphs,
}

impl TileKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::FrontLeft => "front left",
            Self::Front => "front",
            Self::Left => "left",
            Self::BackRight => "back right",
            Self::Top => "top",
            Self::Parts => "parts",
            Self::MovedFrontLeft => "moved: front left",
            Self::MovedLeft => "moved: left",
            Self::CutFrontLeft => "cut: front left",
            Self::CutTop => "cut: top",
            Self::Far => "far",
            Self::Tiled => "tiled",
            Self::UvFrontLeft => "uv: front left",
            Self::UvFront => "uv: front",
            Self::UvLeft => "uv: left",
            Self::UvBackRight => "uv: back right",
            Self::UvTop => "uv: top",
            Self::Maps => "maps",
            Self::Atlas => "atlas",
            Self::PbrFrontLeft => "pbr: front left",
            Self::PbrFront => "pbr: front",
            Self::PbrLeft => "pbr: left",
            Self::PbrBackRight => "pbr: back right",
            Self::PbrTop => "pbr: top",
            Self::Pattern => "pattern",
            Self::Materials => "materials",
            Self::Collision => "collision",
            Self::Lod => "lod",
            Self::Morphs => "morphs",
        }
    }

    pub fn is_moved(self) -> bool {
        matches!(self, Self::MovedFrontLeft | Self::MovedLeft)
    }

    pub fn is_cut(self) -> bool {
        matches!(self, Self::CutFrontLeft | Self::CutTop)
    }

    pub fn is_far(self) -> bool {
        matches!(self, Self::Far)
    }

    pub fn is_tiled(self) -> bool {
        matches!(self, Self::Tiled)
    }

    pub fn is_uv(self) -> bool {
        matches!(
            self,
            Self::UvFrontLeft | Self::UvFront | Self::UvLeft | Self::UvBackRight | Self::UvTop
        )
    }

    pub fn is_pbr_inspection(self) -> bool {
        matches!(
            self,
            Self::Maps
                | Self::Atlas
                | Self::PbrFrontLeft
                | Self::PbrFront
                | Self::PbrLeft
                | Self::PbrBackRight
                | Self::PbrTop
        )
    }

    pub fn is_atlas(self) -> bool {
        matches!(self, Self::Atlas)
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        match RenderMode::parse(raw)? {
            RenderMode::Tile(kind) => Ok(kind),
            _ => Err(format!(
                "beside_view: invalid view {raw:?}; expected a tile name ('front left', 'front', 'left', 'back right', 'top', 'parts', 'moved: front left', 'moved: left', 'cut: front left', 'cut: top', 'far', 'tiled', 'uv front left', ...)"
            )),
        }
    }
}

/// Optional reference picture to display alongside a chosen view on the sheet or render.
#[derive(Debug, Clone)]
pub struct BesideConfig {
    pub width: u32,
    pub height: u32,
    /// Decoded sRGB RGB8 pixels row-major top-to-bottom.
    pub rgb: Vec<u8>,
    pub view: TileKind,
}

impl BesideConfig {
    /// Decode a reference picture (PNG or JPEG) from raw bytes.
    pub fn from_image_bytes(bytes: &[u8], view: TileKind) -> Result<Self, String> {
        if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
            Self::from_png_bytes(bytes, view)
        } else if bytes.starts_with(&[0xff, 0xd8]) {
            Self::from_jpeg_bytes(bytes, view)
        } else {
            Err("beside: unsupported reference image format; expected a PNG or JPEG file".to_string())
        }
    }

    pub fn from_jpeg_bytes(bytes: &[u8], view: TileKind) -> Result<Self, String> {
        let mut decoder = jpeg_decoder::Decoder::new(bytes);
        let data = decoder
            .decode()
            .map_err(|e| format!("beside: failed to decode JPEG image: {e}"))?;
        let info = decoder
            .info()
            .ok_or_else(|| "beside: JPEG image missing frame info".to_string())?;
        let w = info.width as u32;
        let h = info.height as u32;
        if w == 0 || h == 0 {
            return Err("beside: reference JPEG has zero width or height".to_string());
        }
        let num_px = (w as usize) * (h as usize);
        let mut rgb = vec![0_u8; num_px * 3];
        match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => {
                rgb.copy_from_slice(&data[..num_px * 3]);
            }
            jpeg_decoder::PixelFormat::L8 => {
                for i in 0..num_px {
                    let g = data[i];
                    rgb[i * 3] = g;
                    rgb[i * 3 + 1] = g;
                    rgb[i * 3 + 2] = g;
                }
            }
            jpeg_decoder::PixelFormat::L16 => {
                for i in 0..num_px {
                    let g = data[i * 2];
                    rgb[i * 3] = g;
                    rgb[i * 3 + 1] = g;
                    rgb[i * 3 + 2] = g;
                }
            }
            jpeg_decoder::PixelFormat::CMYK32 => {
                for i in 0..num_px {
                    let c = data[i * 4] as u32;
                    let m = data[i * 4 + 1] as u32;
                    let y = data[i * 4 + 2] as u32;
                    let k = data[i * 4 + 3] as u32;
                    rgb[i * 3] = ((c * k) / 255) as u8;
                    rgb[i * 3 + 1] = ((m * k) / 255) as u8;
                    rgb[i * 3 + 2] = ((y * k) / 255) as u8;
                }
            }
        }
        Ok(Self {
            width: w,
            height: h,
            rgb,
            view,
        })
    }

    pub fn from_png_bytes(bytes: &[u8], view: TileKind) -> Result<Self, String> {
        let mut decoder = png::Decoder::new(bytes);
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|e| format!("beside: failed to decode PNG header: {e}"))?;
        let mut buf = vec![0_u8; reader.output_buffer_size()];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| format!("beside: failed to decode PNG pixels: {e}"))?;
        let w = info.width;
        let h = info.height;
        if w == 0 || h == 0 {
            return Err("beside: reference PNG has zero width or height".to_string());
        }
        let data = &buf[..info.buffer_size()];
        let num_px = (w as usize) * (h as usize);
        let mut rgb = vec![0_u8; num_px * 3];
        let bg = [214.0_f32, 217.0_f32, 222.0_f32];
        match info.color_type {
            png::ColorType::Rgb => {
                rgb.copy_from_slice(&data[..num_px * 3]);
            }
            png::ColorType::Rgba => {
                for i in 0..num_px {
                    let a = data[i * 4 + 3] as f32 / 255.0;
                    let ia = 1.0 - a;
                    rgb[i * 3] = (data[i * 4] as f32 * a + bg[0] * ia).round() as u8;
                    rgb[i * 3 + 1] = (data[i * 4 + 1] as f32 * a + bg[1] * ia).round() as u8;
                    rgb[i * 3 + 2] = (data[i * 4 + 2] as f32 * a + bg[2] * ia).round() as u8;
                }
            }
            png::ColorType::Grayscale => {
                for i in 0..num_px {
                    let g = data[i];
                    rgb[i * 3] = g;
                    rgb[i * 3 + 1] = g;
                    rgb[i * 3 + 2] = g;
                }
            }
            png::ColorType::GrayscaleAlpha => {
                for i in 0..num_px {
                    let g = data[i * 2] as f32;
                    let a = data[i * 2 + 1] as f32 / 255.0;
                    let ia = 1.0 - a;
                    rgb[i * 3] = (g * a + bg[0] * ia).round() as u8;
                    rgb[i * 3 + 1] = (g * a + bg[1] * ia).round() as u8;
                    rgb[i * 3 + 2] = (g * a + bg[2] * ia).round() as u8;
                }
            }
            other => {
                return Err(format!("beside: unsupported PNG colour type {other:?}"));
            }
        }
        Ok(Self {
            width: w,
            height: h,
            rgb,
            view,
        })
    }

    /// Render the reference picture aspect-fitted inside a `tile_w x tile_h` RGB8 tile with bilinear filtering.
    pub fn fit_to_tile(&self, tile_w: u32, tile_h: u32) -> RenderedImage {
        let tw = tile_w as usize;
        let th = tile_h as usize;
        let bg = [214_u8, 217, 222];
        let mut out = vec![0_u8; tw * th * 3];
        for px in out.chunks_exact_mut(3) {
            px.copy_from_slice(&bg);
        }

        let sw = self.width as f64;
        let sh = self.height as f64;
        let scale = (tile_w as f64 / sw).min(tile_h as f64 / sh);
        let dst_w = (sw * scale).round().max(1.0).min(tile_w as f64) as usize;
        let dst_h = (sh * scale).round().max(1.0).min(tile_h as f64) as usize;
        let off_x = (tw - dst_w) / 2;
        let off_y = (th - dst_h) / 2;

        let src_w = self.width as usize;
        let src_h = self.height as usize;

        for dy in 0..dst_h {
            let fy = ((dy as f64 + 0.5) / dst_h as f64) * sh - 0.5;
            let y0 = (fy.floor() as isize).clamp(0, src_h as isize - 1) as usize;
            let y1 = (y0 + 1).min(src_h - 1);
            let ty = (fy - y0 as f64).clamp(0.0, 1.0);
            for dx in 0..dst_w {
                let fx = ((dx as f64 + 0.5) / dst_w as f64) * sw - 0.5;
                let x0 = (fx.floor() as isize).clamp(0, src_w as isize - 1) as usize;
                let x1 = (x0 + 1).min(src_w - 1);
                let tx = (fx - x0 as f64).clamp(0.0, 1.0);

                let i00 = (y0 * src_w + x0) * 3;
                let i10 = (y0 * src_w + x1) * 3;
                let i01 = (y1 * src_w + x0) * 3;
                let i11 = (y1 * src_w + x1) * 3;

                let out_idx = ((off_y + dy) * tw + (off_x + dx)) * 3;
                for c in 0..3 {
                    let top = self.rgb[i00 + c] as f64 * (1.0 - tx)
                        + self.rgb[i10 + c] as f64 * tx;
                    let bot = self.rgb[i01 + c] as f64 * (1.0 - tx)
                        + self.rgb[i11 + c] as f64 * tx;
                    let val = top * (1.0 - ty) + bot * ty;
                    out[out_idx + c] = val.round().clamp(0.0, 255.0) as u8;
                }
            }
        }

        RenderedImage {
            width: tile_w,
            height: tile_h,
            rgb: out,
        }
    }

    /// Prepend a square `target.height x target.height` labeled reference panel to the left of `target`.
    /// Used when `--beside` is combined with multi-seed lineups or single clip filmstrips.
    pub fn prepend_beside(&self, target: &RenderedImage) -> RenderedImage {
        let h = target.height;
        let mut ref_tile = self.fit_to_tile(h, h);
        let scale = if h >= 768 { 2 } else { 1 };
        draw_tile_label_scaled(
            &mut ref_tile.rgb,
            h as usize,
            h as usize,
            0,
            0,
            "reference",
            scale,
        );
        compose_side_by_side(&ref_tile, target)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderMode {
    Sheet,
    View,
    None,
    Tile(TileKind),
    Film(String),
    Dial(String),
    Looks,
    /// Several clips' filmstrips from one build (`"film walk, film attack"`).
    Films(Vec<String>),
    /// Slice 70: 8-frame side-and-front key-frame sheet for every clip (`--render clips`).
    Clips,
    Focus(String),
}

impl RenderMode {
    /// True for `Film`, `Films` and `Clips`: only clip sheets/filmstrips are drawn (no view, no sheet).
    pub fn is_film(&self) -> bool {
        matches!(self, Self::Film(_) | Self::Films(_) | Self::Clips)
    }

    /// Whether this mode draws the filmstrip/sheet of clip `name` (`Sheet` and `Clips` draw every clip's).
    pub fn wants_clip(&self, name: &str) -> bool {
        match self {
            Self::Sheet | Self::Clips => true,
            // Slice 9c: a film spec may carry a sampling ("strike: keys", "strike: 12").
            Self::Film(c) => crate::film_keys::split_film_spec(c).0 == name,
            Self::Films(cs) => cs.iter().any(|c| crate::film_keys::split_film_spec(c).0 == name),
            _ => false,
        }
    }

    /// The clip names a film mode asks for, in order.
    pub fn film_clips(&self) -> Vec<&str> {
        match self {
            Self::Film(c) => vec![crate::film_keys::split_film_spec(c).0],
            Self::Films(cs) => cs.iter().map(|c| crate::film_keys::split_film_spec(c).0).collect(),
            _ => Vec::new(),
        }
    }

    /// Refuse a film mode naming a clip the asset does not have (or `clips` on an asset with no clips).
    pub fn check_clips(&self, asset_name: &str, clips: &[crate::anim::Clip]) -> Result<(), String> {
        if matches!(self, Self::Clips) && clips.is_empty() {
            return Err(format!(
                "render: 'clips' requested, but asset {asset_name:?} has no clips"
            ));
        }
        for clip_name in self.film_clips() {
            if !clips.iter().any(|c| c.name == clip_name) {
                let avail: Vec<&str> = clips.iter().map(|c| c.name.as_str()).collect();
                return Err(format!(
                    "render: film {clip_name:?} requested, but asset {asset_name:?} has no clip named {clip_name:?} (available clips: [{}])",
                    avail.join(", ")
                ));
            }
        }
        Ok(())
    }

    /// Parse a render spec; a comma-separated list of films (`"film walk, film attack"`)
    /// becomes one `Films` mode. Other lists are split by the worker (`--render` accepts any
    /// comma-separated list of modes) and refused here.
    pub fn parse(raw: &str) -> Result<Self, String> {
        // Slice 35: an inside camera (`inside at=(0,1.6,2) look=(0,1.2,-1.7)`) is drawn as a focus
        // view; its points hold commas.
        if crate::focus_view::is_inside_spec(raw) {
            crate::focus_view::parse_inside_spec(raw)?;
            return Ok(Self::Focus(raw.trim().to_string()));
        }
        if raw.contains(',') {
            let items: Vec<&str> = raw.split(',').map(str::trim).collect();
            if items.iter().any(|s| s.is_empty()) {
                return Err(format!("render: empty entry in {raw:?}"));
            }
            let mut clips: Vec<String> = Vec::new();
            for item in &items {
                match Self::parse_one(item)? {
                    Self::Film(c) => {
                        if !clips.contains(&c) {
                            clips.push(c);
                        }
                    }
                    _ => {
                        return Err(format!(
                            "render: {raw:?} mixes films with other modes; one build call takes one mode or a list of films ('film walk, film attack')"
                        ))
                    }
                }
            }
            return Ok(if clips.len() == 1 {
                Self::Film(clips.remove(0))
            } else {
                Self::Films(clips)
            });
        }
        Self::parse_one(raw)
    }

    fn parse_one(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("film:")
            .or_else(|| lower.strip_prefix("film "))
        {
            let offset = trimmed.len() - rest.len();
            let clip_name = trimmed[offset..].trim();
            if clip_name.is_empty() {
                return Err(format!(
                    "render: invalid film mode {raw:?}; expected 'film <clip_name>'"
                ));
            }
            crate::film_keys::validate_film_spec(clip_name)?;
            return Ok(Self::Film(clip_name.to_string()));
        }
        if let Some(rest) = lower
            .strip_prefix("dial:")
            .or_else(|| lower.strip_prefix("dial "))
        {
            let offset = trimmed.len() - rest.len();
            let dial_name = trimmed[offset..].trim().to_ascii_lowercase().replace('-', "_");
            if dial_name.is_empty() {
                return Err(format!(
                    "render: invalid dial mode {raw:?}; expected 'dial: <dial_name>'"
                ));
            }
            return Ok(Self::Dial(dial_name));
        }
        if let Some(rest) = lower
            .strip_prefix("focus:")
            .or_else(|| lower.strip_prefix("focus "))
        {
            let offset = trimmed.len() - rest.len();
            let part_name = trimmed[offset..].trim();
            if part_name.is_empty() {
                return Err(format!(
                    "render: invalid focus mode {raw:?}; expected 'focus: <part_name>'"
                ));
            }
            return Ok(Self::Focus(part_name.to_string()));
        }
        let norm: String = lower
            .replace('_', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        match norm.as_str() {
            "sheet" => Ok(Self::Sheet),
            "view" => Ok(Self::View),
            "none" => Ok(Self::None),
            "front left" => Ok(Self::Tile(TileKind::FrontLeft)),
            "front" => Ok(Self::Tile(TileKind::Front)),
            "left" => Ok(Self::Tile(TileKind::Left)),
            "back right" => Ok(Self::Tile(TileKind::BackRight)),
            "top" => Ok(Self::Tile(TileKind::Top)),
            "parts" => Ok(Self::Tile(TileKind::Parts)),
            "moved: front left" | "moved front left" => {
                Ok(Self::Tile(TileKind::MovedFrontLeft))
            }
            "moved: left" | "moved left" => Ok(Self::Tile(TileKind::MovedLeft)),
            "cut: front left" | "cut front left" => Ok(Self::Tile(TileKind::CutFrontLeft)),
            "cut: top" | "cut top" => Ok(Self::Tile(TileKind::CutTop)),
            "far" => Ok(Self::Tile(TileKind::Far)),
            "tiled" => Ok(Self::Tile(TileKind::Tiled)),
            "uv" | "uv: front left" | "uv front left" => Ok(Self::Tile(TileKind::UvFrontLeft)),
            "uv: front" | "uv front" => Ok(Self::Tile(TileKind::UvFront)),
            "uv: left" | "uv left" => Ok(Self::Tile(TileKind::UvLeft)),
            "uv: back right" | "uv back right" => Ok(Self::Tile(TileKind::UvBackRight)),
            "uv: top" | "uv top" => Ok(Self::Tile(TileKind::UvTop)),
            "maps" => Ok(Self::Tile(TileKind::Maps)),
            "atlas" => Ok(Self::Tile(TileKind::Atlas)),
            "pbr" | "pbr: front left" | "pbr front left" => Ok(Self::Tile(TileKind::PbrFrontLeft)),
            "pbr: front" | "pbr front" => Ok(Self::Tile(TileKind::PbrFront)),
            "pbr: left" | "pbr left" => Ok(Self::Tile(TileKind::PbrLeft)),
            "pbr: back right" | "pbr back right" => Ok(Self::Tile(TileKind::PbrBackRight)),
            "pbr: top" | "pbr top" => Ok(Self::Tile(TileKind::PbrTop)),
            "pattern" => Ok(Self::Tile(TileKind::Pattern)),
            "materials" => Ok(Self::Tile(TileKind::Materials)),
            "collision" => Ok(Self::Tile(TileKind::Collision)),
            "lod" => Ok(Self::Tile(TileKind::Lod)),
            "morphs" | "morph" => Ok(Self::Tile(TileKind::Morphs)),
            "looks" => Ok(Self::Looks),
            "clips" => Ok(Self::Clips),
            _ => Err(format!(
                "render: invalid mode {raw:?}; valid modes are 'sheet', 'view', 'none', 'film <clip>', 'dial: <name>', 'looks', or a tile name ('front left', 'front', 'left', 'back right', 'top', 'parts', 'moved: front left', 'moved: left', 'cut: front left', 'cut: top', 'far', 'tiled', 'uv front left', 'maps', 'atlas', 'pbr front left', 'pattern', 'materials', 'collision', 'lod', 'morphs'; underscores allowed)"
            )),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderConfig {
    pub width: u32,
    pub height: u32,
    pub supersample: u32,
    pub azimuth_deg: f64,
    pub elevation_deg: f64,
    pub fov_y_deg: f64,
    pub margin_factor: f64,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            width: 768,
            height: 768,
            supersample: 2,
            azimuth_deg: 35.0,
            elevation_deg: 30.0,
            fov_y_deg: 30.0,
            margin_factor: 1.12,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderedImage {
    pub width: u32,
    pub height: u32,
    /// Packed RGB8 (sRGB) row-major top-to-bottom.
    pub rgb: Vec<u8>,
}

impl RenderedImage {
    pub fn encode_png(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            encoder.set_filter(png::FilterType::Sub);
            let mut writer = encoder
                .write_header()
                .map_err(|e| format!("PNG header error: {e}"))?;
            writer
                .write_image_data(&self.rgb)
                .map_err(|e| format!("PNG write error: {e}"))?;
        }
        Ok(out)
    }
}

#[derive(Debug, Clone)]
pub struct SheetRenderOutput {
    pub view: Option<RenderedImage>,
    pub sheet: Option<RenderedImage>,
    /// Per-part visibility across the geometry views (+ moved / cut views when present; None when RenderMode::None).
    pub visible_parts: Option<Vec<bool>>,
    /// Per-tile wall-clock render durations in milliseconds, in deterministic display order.
    pub tile_timings_ms: Vec<(String, f64)>,
}

/// Renderer boundary so alternative backends can be added later.
pub trait Renderer {
    fn render(&self, scene: &SceneMesh, config: &RenderConfig) -> Result<RenderedImage, String>;

    fn render_mode(
        &self,
        scene: &SceneMesh,
        moved_scene: Option<&SceneMesh>,
        mode: RenderMode,
    ) -> Result<SheetRenderOutput, String>;

    fn render_mode_with_beside(
        &self,
        scene: &SceneMesh,
        moved_scene: Option<&SceneMesh>,
        mode: RenderMode,
        beside: Option<&BesideConfig>,
    ) -> Result<SheetRenderOutput, String> {
        let _ = beside;
        self.render_mode(scene, moved_scene, mode)
    }
}

/// Dependency-free CPU triangle rasteriser with z-buffer, flat shading in linear light,
/// procedural y=0 ground & orthographic grids, 2x supersampling, bitmap labels, dedicated
/// parts legend strip, socket markers, moved-pose tiles, and ID visibility pass.
#[derive(Debug, Default, Clone, Copy)]
pub struct SoftwareRenderer;

const SRGB_LUT_SIZE: usize = 4096;
static SRGB_LUT: OnceLock<[u8; SRGB_LUT_SIZE]> = OnceLock::new();

#[inline]
fn linear_to_srgb_u8_fast(c: f32) -> u8 {
    let lut = SRGB_LUT.get_or_init(|| {
        let mut table = [0_u8; SRGB_LUT_SIZE];
        for (i, slot) in table.iter_mut().enumerate() {
            let lin = i as f32 / (SRGB_LUT_SIZE - 1) as f32;
            *slot = (linear_to_srgb(lin) * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        table
    });
    let idx = (c.clamp(0.0, 1.0) * (SRGB_LUT_SIZE - 1) as f32).round() as usize;
    lut[idx]
}

/// Shared framing computed once from the asset's bounding sphere (combined rest + moved when
/// joints exist) so all sheet tiles share one consistent scale.
#[derive(Debug, Clone, Copy)]
pub struct SceneFrame {
    pub target: Vec3,
    pub radius: f64,
    pub distance: f64,
    pub tan_half_fov: f64,
    pub ortho_half_extent: f64,
}

impl SceneFrame {
    pub fn from_scene(scene: &SceneMesh, fov_y_deg: f64, margin_factor: f64) -> Self {
        Self::from_scenes(scene, None, fov_y_deg, margin_factor)
    }

    pub fn from_scenes(
        rest: &SceneMesh,
        moved: Option<&SceneMesh>,
        fov_y_deg: f64,
        margin_factor: f64,
    ) -> Self {
        let combined_bounds = match moved {
            Some(m) => rest.bounds.union(m.bounds),
            None => rest.bounds,
        };
        let target = combined_bounds.center();
        let mut radius_sq = 0.0_f64;
        for scene in std::iter::once(rest).chain(moved) {
            for mesh in &scene.meshes {
                for tri in &mesh.triangles {
                    for v in &tri.v {
                        let d2 = v.sub(target).length_sq();
                        if d2 > radius_sq {
                            radius_sq = d2;
                        }
                    }
                }
            }
        }
        let radius = radius_sq.sqrt().max(0.05);
        let half_fov = (fov_y_deg * 0.5).to_radians();
        let tan_half_fov = half_fov.tan();
        let distance = (radius / half_fov.sin()) * margin_factor;
        let ortho_half_extent = distance * tan_half_fov;
        Self {
            target,
            radius,
            distance,
            tan_half_fov,
            ortho_half_extent,
        }
    }

    pub fn from_bounds(bounds: crate::math::Aabb, fov_y_deg: f64, margin_factor: f64) -> Self {
        let target = bounds.center();
        let (sx, sy, sz) = bounds.size();
        let radius = (0.5 * (sx * sx + sy * sy + sz * sz).sqrt()).max(0.01);
        let half_fov = (fov_y_deg * 0.5).to_radians();
        let tan_half_fov = half_fov.tan();
        let distance = (radius / half_fov.sin()) * margin_factor;
        let ortho_half_extent = distance * tan_half_fov;
        Self {
            target,
            radius,
            distance,
            tan_half_fov,
            ortho_half_extent,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum Projection {
    Perspective {
        tan_half_fov_x: f64,
        tan_half_fov_y: f64,
        near: f64,
    },
    Orthographic {
        half_w: f64,
        half_h: f64,
    },
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Camera {
    eye: Vec3,
    target: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    proj: Projection,
}

impl Camera {
    pub(crate) fn perspective(
        frame: SceneFrame,
        azimuth_deg: f64,
        elevation_deg: f64,
        aspect: f64,
    ) -> Self {
        Self::perspective_scaled(frame, azimuth_deg, elevation_deg, aspect, 1.0)
    }

    fn perspective_scaled(
        frame: SceneFrame,
        azimuth_deg: f64,
        elevation_deg: f64,
        aspect: f64,
        scale: f64,
    ) -> Self {
        let dist = frame.distance / scale;
        let (azimuth_deg, elevation_deg, near) = crate::focus_view::perspective_angles(
            azimuth_deg,
            elevation_deg,
            (dist * 0.01).clamp(1e-4, 0.1),
        );
        let az = azimuth_deg.to_radians();
        let el = elevation_deg.to_radians();
        let offset_dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos());
        let eye = frame.target.add(offset_dir.scale(dist));
        let forward = frame.target.sub(eye).normalize();
        let world_up = Vec3::new(0.0, 1.0, 0.0);
        let right = forward.cross(world_up).normalize();
        let up = right.cross(forward).normalize();
        Self {
            eye,
            target: frame.target,
            forward,
            right,
            up,
            proj: Projection::Perspective {
                tan_half_fov_x: frame.tan_half_fov * aspect,
                tan_half_fov_y: frame.tan_half_fov,
                near,
            },
        }
    }

    /// Slice 35: a perspective camera at `eye` looking along `forward` (an inside view).
    pub(crate) fn looking(eye: Vec3, forward: Vec3, fov_y_deg: f64) -> Self {
        let forward = forward.normalize();
        let world_up = if forward.y.abs() > 0.99 { Vec3::new(0.0, 0.0, -1.0) } else { Vec3::new(0.0, 1.0, 0.0) };
        let right = forward.cross(world_up).normalize();
        let up = right.cross(forward).normalize();
        let t = (fov_y_deg * 0.5).to_radians().tan();
        Self {
            eye,
            target: eye.add(forward),
            forward,
            right,
            up,
            proj: Projection::Perspective { tan_half_fov_x: t, tan_half_fov_y: t, near: 0.02 },
        }
    }

    fn ortho_front(frame: SceneFrame) -> Self {
        let forward = Vec3::new(0.0, 0.0, -1.0);
        let right = Vec3::new(1.0, 0.0, 0.0);
        let up = Vec3::new(0.0, 1.0, 0.0);
        let eye = frame.target.sub(forward.scale(frame.distance));
        Self {
            eye,
            target: frame.target,
            forward,
            right,
            up,
            proj: Projection::Orthographic {
                half_w: frame.ortho_half_extent,
                half_h: frame.ortho_half_extent,
            },
        }
    }

    fn ortho_left(frame: SceneFrame) -> Self {
        let forward = Vec3::new(-1.0, 0.0, 0.0);
        let right = Vec3::new(0.0, 0.0, -1.0);
        let up = Vec3::new(0.0, 1.0, 0.0);
        let eye = frame.target.sub(forward.scale(frame.distance));
        Self {
            eye,
            target: frame.target,
            forward,
            right,
            up,
            proj: Projection::Orthographic {
                half_w: frame.ortho_half_extent,
                half_h: frame.ortho_half_extent,
            },
        }
    }

    fn ortho_top(frame: SceneFrame) -> Self {
        let forward = Vec3::new(0.0, -1.0, 0.0);
        let up = Vec3::new(0.0, 0.0, -1.0);
        let right = Vec3::new(1.0, 0.0, 0.0);
        let eye = frame.target.sub(forward.scale(frame.distance));
        Self {
            eye,
            target: frame.target,
            forward,
            right,
            up,
            proj: Projection::Orthographic {
                half_w: frame.ortho_half_extent,
                half_h: frame.ortho_half_extent,
            },
        }
    }

    /// Slice 38: the near plane to clip at, in an inside or focus view that asks for it.
    fn near_plane(&self) -> Option<crate::near_clip::NearPlane> {
        match self.proj {
            Projection::Perspective { near, .. } => {
                crate::near_clip::plane(false, self.eye, self.forward, near)
            }
            Projection::Orthographic { .. } => None,
        }
    }

    #[inline]
    fn project(&self, p: Vec3, width: f64, height: f64) -> Option<(f64, f64, f64)> {
        let rel = p.sub(self.eye);
        let cz = rel.dot(self.forward);
        let cx = rel.dot(self.right);
        let cy = rel.dot(self.up);
        match self.proj {
            Projection::Perspective {
                tan_half_fov_x,
                tan_half_fov_y,
                near,
            } => {
                if cz <= near {
                    return None;
                }
                let inv_z = 1.0 / cz;
                let ndc_x = (cx * inv_z) / tan_half_fov_x;
                let ndc_y = (cy * inv_z) / tan_half_fov_y;
                let sx = (ndc_x + 1.0) * 0.5 * width;
                let sy = (1.0 - ndc_y) * 0.5 * height;
                Some((sx, sy, cz))
            }
            Projection::Orthographic { half_w, half_h } => {
                let ndc_x = cx / half_w;
                let ndc_y = cy / half_h;
                let sx = (ndc_x + 1.0) * 0.5 * width;
                let sy = (1.0 - ndc_y) * 0.5 * height;
                Some((sx, sy, cz))
            }
        }
    }

    #[inline]
    fn is_front_facing(&self, v0: Vec3, normal: Vec3) -> bool {
        match self.proj {
            Projection::Perspective { .. } => normal.dot(self.eye.sub(v0)) > 0.0,
            Projection::Orthographic { .. } => normal.dot(self.forward) < 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Backdrop {
    PerspectiveGround,
    OrthoElevation,
    OrthoTop,
    FlatLight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShadeMode {
    Material,
    PartIdColors,
    UvChecker,
}

const PART_PALETTE_SRGB: [[u8; 3]; 16] = [
    [220, 62, 54],
    [46, 125, 214],
    [54, 168, 82],
    [238, 146, 36],
    [148, 82, 204],
    [28, 178, 186],
    [230, 198, 42],
    [214, 72, 152],
    [130, 186, 48],
    [76, 94, 186],
    [232, 108, 92],
    [36, 138, 118],
    [176, 118, 62],
    [94, 176, 232],
    [186, 62, 106],
    [122, 142, 68],
];

const SOCKET_CROSS_COLOR: [u8; 3] = [212, 24, 128];

pub fn part_distinct_srgb(part_idx: usize) -> [u8; 3] {
    if part_idx < PART_PALETTE_SRGB.len() {
        PART_PALETTE_SRGB[part_idx]
    } else {
        let h = ((part_idx as f64) * 0.618_033_988_749_895).fract();
        hsl_to_srgb(h, 0.72, 0.52)
    }
}

fn hsl_to_srgb(h: f64, s: f64, l: f64) -> [u8; 3] {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h * 6.0;
    let x = c * (1.0 - ((hp % 2.0) - 1.0).abs());
    let (r1, g1, b1) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c * 0.5;
    [
        ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
    ]
}

/// Clip a triangle (with UVs and optional per-vertex colours) against `y <= cut_y`,
/// returning 0, 1, or 2 triangles preserving the original winding.
#[allow(clippy::type_complexity)]
#[inline]
fn clip_triangle_below_y_with_attrs(
    v: [Vec3; 3],
    uv: [[f64; 2]; 3],
    vc: Option<[[f32; 3]; 3]>,
    cut_y: f64,
) -> (
    [Option<([Vec3; 3], [[f64; 2]; 3], Option<[[f32; 3]; 3]>)>; 2],
    usize,
) {
    let in0 = v[0].y <= cut_y;
    let in1 = v[1].y <= cut_y;
    let in2 = v[2].y <= cut_y;
    if in0 && in1 && in2 {
        return ([Some((v, uv, vc)), None], 1);
    }
    if !in0 && !in1 && !in2 {
        return ([None, None], 0);
    }

    let mut poly = [Vec3::ZERO; 4];
    let mut poly_uv = [[0.0_f64; 2]; 4];
    let mut poly_c = [[0.0_f32; 3]; 4];
    let mut len = 0_usize;
    let ins = [in0, in1, in2];
    for i in 0..3 {
        let j = (i + 1) % 3;
        let a = v[i];
        let b = v[j];
        let ai = ins[i];
        let bi = ins[j];
        if ai {
            poly[len] = a;
            poly_uv[len] = uv[i];
            if let Some(cols) = vc {
                poly_c[len] = cols[i];
            }
            len += 1;
        }
        if ai != bi {
            let dy = b.y - a.y;
            let t = if dy.abs() > 1e-12 {
                ((cut_y - a.y) / dy).clamp(0.0, 1.0)
            } else {
                0.0
            };
            poly[len] = Vec3::new(
                a.x + (b.x - a.x) * t,
                cut_y,
                a.z + (b.z - a.z) * t,
            );
            poly_uv[len] = [
                uv[i][0] + (uv[j][0] - uv[i][0]) * t,
                uv[i][1] + (uv[j][1] - uv[i][1]) * t,
            ];
            if let Some(cols) = vc {
                let tf = t as f32;
                let ca = cols[i];
                let cb = cols[j];
                poly_c[len] = [
                    ca[0] + (cb[0] - ca[0]) * tf,
                    ca[1] + (cb[1] - ca[1]) * tf,
                    ca[2] + (cb[2] - ca[2]) * tf,
                ];
            }
            len += 1;
        }
    }

    if len == 3 {
        let c_out = vc.map(|_| [poly_c[0], poly_c[1], poly_c[2]]);
        (
            [
                Some(([poly[0], poly[1], poly[2]], [poly_uv[0], poly_uv[1], poly_uv[2]], c_out)),
                None,
            ],
            1,
        )
    } else if len == 4 {
        let c0 = vc.map(|_| [poly_c[0], poly_c[1], poly_c[2]]);
        let c1 = vc.map(|_| [poly_c[0], poly_c[2], poly_c[3]]);
        (
            [
                Some(([poly[0], poly[1], poly[2]], [poly_uv[0], poly_uv[1], poly_uv[2]], c0)),
                Some(([poly[0], poly[2], poly[3]], [poly_uv[0], poly_uv[2], poly_uv[3]], c1)),
            ],
            2,
        )
    } else {
        ([None, None], 0)
    }
}

/// Clip a triangle against the horizontal half-space `y <= cut_y`, returning 0, 1, or 2 triangles
/// preserving the original winding.
#[inline]
fn clip_triangle_below_y(v: [Vec3; 3], cut_y: f64) -> ([Option<[Vec3; 3]>; 2], usize) {
    let (res, count) = clip_triangle_below_y_with_attrs(v, [[0.0; 2]; 3], None, cut_y);
    ([res[0].map(|(tv, _, _)| tv), res[1].map(|(tv, _, _)| tv)], count)
}

type ClippedSmoothTri = ([Vec3; 3], [Vec3; 3], [[f64; 2]; 3], Option<[[f32; 3]; 3]>);

/// Clip a triangle, its per-vertex normals, UVs, and optional per-vertex colours against `y <= cut_y`.
#[inline]
fn clip_triangle_below_y_with_normals_uv_and_vc(
    v: [Vec3; 3],
    vn: [Vec3; 3],
    uv: [[f64; 2]; 3],
    vc: Option<[[f32; 3]; 3]>,
    cut_y: f64,
) -> ([Option<ClippedSmoothTri>; 2], usize) {
    let in0 = v[0].y <= cut_y;
    let in1 = v[1].y <= cut_y;
    let in2 = v[2].y <= cut_y;
    if in0 && in1 && in2 {
        return ([Some((v, vn, uv, vc)), None], 1);
    }
    if !in0 && !in1 && !in2 {
        return ([None, None], 0);
    }

    let mut poly_v = [Vec3::ZERO; 4];
    let mut poly_n = [Vec3::ZERO; 4];
    let mut poly_uv = [[0.0_f64; 2]; 4];
    let mut poly_c = [[0.0_f32; 3]; 4];
    let mut len = 0_usize;
    let ins = [in0, in1, in2];
    for i in 0..3 {
        let a = v[i];
        let b = v[(i + 1) % 3];
        let na = vn[i];
        let nb = vn[(i + 1) % 3];
        let uva = uv[i];
        let uvb = uv[(i + 1) % 3];
        let ai = ins[i];
        let bi = ins[(i + 1) % 3];
        if ai {
            poly_v[len] = a;
            poly_n[len] = na;
            poly_uv[len] = uva;
            if let Some(cols) = vc {
                poly_c[len] = cols[i];
            }
            len += 1;
        }
        if ai != bi {
            let dy = b.y - a.y;
            let t = if dy.abs() > 1e-12 {
                ((cut_y - a.y) / dy).clamp(0.0, 1.0)
            } else {
                0.0
            };
            poly_v[len] = Vec3::new(a.x + (b.x - a.x) * t, cut_y, a.z + (b.z - a.z) * t);
            let interp = na.scale(1.0 - t).add(nb.scale(t));
            poly_n[len] = if interp.length() > 1e-12 {
                interp.normalize()
            } else {
                na
            };
            poly_uv[len] = [
                uva[0] + (uvb[0] - uva[0]) * t,
                uva[1] + (uvb[1] - uva[1]) * t,
            ];
            if let Some(cols) = vc {
                let ca = cols[i];
                let cb = cols[(i + 1) % 3];
                let tf = t as f32;
                poly_c[len] = [
                    ca[0] + (cb[0] - ca[0]) * tf,
                    ca[1] + (cb[1] - ca[1]) * tf,
                    ca[2] + (cb[2] - ca[2]) * tf,
                ];
            }
            len += 1;
        }
    }

    if len == 3 {
        let c0 = vc.map(|_| [poly_c[0], poly_c[1], poly_c[2]]);
        (
            [
                Some((
                    [poly_v[0], poly_v[1], poly_v[2]],
                    [poly_n[0], poly_n[1], poly_n[2]],
                    [poly_uv[0], poly_uv[1], poly_uv[2]],
                    c0,
                )),
                None,
            ],
            1,
        )
    } else if len == 4 {
        let c0 = vc.map(|_| [poly_c[0], poly_c[1], poly_c[2]]);
        let c1 = vc.map(|_| [poly_c[0], poly_c[2], poly_c[3]]);
        (
            [
                Some((
                    [poly_v[0], poly_v[1], poly_v[2]],
                    [poly_n[0], poly_n[1], poly_n[2]],
                    [poly_uv[0], poly_uv[1], poly_uv[2]],
                    c0,
                )),
                Some((
                    [poly_v[0], poly_v[2], poly_v[3]],
                    [poly_n[0], poly_n[2], poly_n[3]],
                    [poly_uv[0], poly_uv[2], poly_uv[3]],
                    c1,
                )),
            ],
            2,
        )
    } else {
        ([None, None], 0)
    }
}

#[inline]
fn shade_material_normal(base_lin: [f32; 3], n: Vec3, key_dir: Vec3, front_facing: bool) -> [f32; 3] {
    if front_facing {
        let ndotl = n.dot(key_dir).max(0.0) as f32;
        let hemi = 0.5 * (n.y as f32) + 0.5;
        let light = 0.22 + 0.06 * hemi + 0.76 * ndotl;
        [
            (base_lin[0] * light).min(1.0),
            (base_lin[1] * light).min(1.0),
            (base_lin[2] * light).min(1.0),
        ]
    } else {
        let nb = n.scale(-1.0);
        let ndotl = nb.dot(key_dir).max(0.0) as f32;
        let light = 0.20 + 0.35 * ndotl;
        let dark = 0.44_f32 * light;
        [
            (base_lin[0] * dark).min(1.0),
            (base_lin[1] * dark).min(1.0),
            (base_lin[2] * dark).min(1.0),
        ]
    }
}

#[allow(clippy::too_many_arguments)]
fn render_view(
    scene: &SceneMesh,
    atlas: Option<&TextureAtlas>,
    frame: SceneFrame,
    cam: &Camera,
    width: u32,
    height: u32,
    supersample: u32,
    backdrop: Backdrop,
    shade_mode: ShadeMode,
    cut_y: Option<f64>,
    visible_acc: Option<&mut [bool]>,
) -> RenderedImage {
    render_view_with_mask(
        scene,
        atlas,
        frame,
        cam,
        width,
        height,
        supersample,
        backdrop,
        shade_mode,
        cut_y,
        visible_acc,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_view_with_mask(
    scene: &SceneMesh,
    atlas: Option<&TextureAtlas>,
    frame: SceneFrame,
    cam: &Camera,
    width: u32,
    height: u32,
    supersample: u32,
    backdrop: Backdrop,
    shade_mode: ShadeMode,
    cut_y: Option<f64>,
    visible_acc: Option<&mut [bool]>,
    mask_out: Option<&mut Vec<bool>>,
) -> RenderedImage {
    let ss = supersample.max(1);
    let ss_w = width * ss;
    let ss_h = height * ss;
    let num_pixels = (ss_w as usize) * (ss_h as usize);
    let near_plane = cam.near_plane();

    let mut color_buf = vec![[0.0_f32; 3]; num_pixels];
    let mut depth_buf = vec![f32::INFINITY; num_pixels];
    let mut part_id_buf = if visible_acc.is_some() {
        vec![u32::MAX; num_pixels]
    } else {
        Vec::new()
    };

    let key_dir = cam
        .up
        .scale(0.85)
        .add(cam.right.scale(-0.55))
        .add(cam.forward.scale(-0.55))
        .normalize();

    let wf = ss_w as f64;
    let hf = ss_h as f64;
    let is_ortho = matches!(cam.proj, Projection::Orthographic { .. });
    let track_id = !part_id_buf.is_empty();
    let has_scene_optical = scene_has_transparent(scene) || scene_has_cutout(scene);
    // When transparent parts exist, draw opaque/masked parts first and transparent parts second
    // so interiors show through glass in `parts` (and flat fallback) and interior parts stay visible.
    let mut part_order: Vec<usize> = (0..scene.meshes.len()).collect();
    if has_scene_optical && matches!(shade_mode, ShadeMode::PartIdColors | ShadeMode::Material) {
        // Slice 11b: transparent parts inside other transparent parts (a liquid in a vessel, a
        // flame in a chimney) draw before the vessel around them.
        let nest = crate::oit::transparent_nesting(scene);
        part_order.sort_by_key(|&i| (part_is_transparent(&scene.meshes[i]), std::cmp::Reverse(nest[i])));
    }
    // Slice 23b: every copy of a scatter takes its scatter's colour (identity without scatter).
    let colour_slots = if matches!(shade_mode, ShadeMode::PartIdColors) {
        crate::copy_groups::colour_slots(scene)
    } else {
        Vec::new()
    };
    let mut deferred_vis: Vec<bool> = if track_id && has_scene_optical {
        vec![false; scene.meshes.len()]
    } else {
        Vec::new()
    };
    let mut trans_covered: Vec<bool> = if has_scene_optical {
        vec![false; num_pixels]
    } else {
        Vec::new()
    };
    let trans_bg_lin: [f32; 3] = match backdrop {
        Backdrop::FlatLight => [0.88, 0.89, 0.91],
        _ => [0.24, 0.25, 0.27],
    };

    for part_idx in part_order {
        let mesh = &scene.meshes[part_idx];
        let opt_kind = if has_scene_optical {
            PartOpticalKind::of_mesh(mesh)
        } else {
            PartOpticalKind::Opaque
        };
        let is_trans_mesh = matches!(
            opt_kind,
            PartOpticalKind::Transparent | PartOpticalKind::TransparentMasked
        );
        let is_masked_mesh = matches!(
            opt_kind,
            PartOpticalKind::Masked | PartOpticalKind::TransparentMasked
        );
        if let Some(cy) = cut_y {
            if mesh.bounds.min.y > cy {
                continue;
            }
        }
        let part_lin_colors: Vec<[f32; 3]> = match shade_mode {
            ShadeMode::Material => mesh.colors.iter().map(|c| c.to_linear_rgb()).collect(),
            ShadeMode::PartIdColors => {
                let srgb = part_distinct_srgb(colour_slots.get(part_idx).copied().unwrap_or(part_idx));
                vec![[
                    srgb_u8_to_linear(srgb[0]),
                    srgb_u8_to_linear(srgb[1]),
                    srgb_u8_to_linear(srgb[2]),
                ]]
            }
            ShadeMode::UvChecker => vec![[1.0_f32; 3]],
        };
        let pid = part_idx as u32;
        let use_smooth = mesh.is_smooth && matches!(shade_mode, ShadeMode::Material);
        let part_simple_atlas = match shade_mode {
            ShadeMode::Material => atlas
                .and_then(|a| a.simple_atlas.as_ref())
                .filter(|sa| sa.mesh_uses_atlas.get(part_idx).copied().unwrap_or(false)),
            _ => None,
        };

        for (tri_idx, tri) in mesh.triangles.iter().enumerate() {
            let n = tri.normal;
            let front_facing = cam.is_front_facing(tri.v[0], n);
            if !front_facing && cut_y.is_none() {
                continue;
            }

            let tri_vc = match shade_mode {
                ShadeMode::Material => tri.vertex_colors,
                ShadeMode::PartIdColors | ShadeMode::UvChecker => None,
            };

            let tri_tex = if part_simple_atlas.is_some() {
                None
            } else {
                match shade_mode {
                    ShadeMode::Material => tri.texture_idx.and_then(|ti| {
                        let spec = mesh.textures.get(ti)?;
                        let (baked, factor) = atlas?.get_with_factor(spec)?;
                        Some((spec, baked, factor))
                    }),
                    ShadeMode::PartIdColors | ShadeMode::UvChecker => None,
                }
            };

            let tri_uvs: [[f64; 2]; 3] = match shade_mode {
                ShadeMode::Material => {
                    if let Some(sa) = part_simple_atlas {
                        sa.layout.atlas_uvs[part_idx][tri_idx]
                    } else if let Some((spec, _, _)) = tri_tex {
                        [
                            spec.map_uv(tri.uv[0]),
                            spec.map_uv(tri.uv[1]),
                            spec.map_uv(tri.uv[2]),
                        ]
                    } else {
                        tri.uv
                    }
                }
                ShadeMode::UvChecker => tri.uv,
                ShadeMode::PartIdColors => tri.uv,
            };

            if use_smooth {
                let base_lin = part_lin_colors[tri.color_idx];
                let baked_tex = tri_tex.map(|(_, b, _)| b);
                let tex_factor = tri_tex.map(|(_, _, f)| f).unwrap_or([1.0, 1.0, 1.0]);
                let (clipped_tris, clipped_count) = match cut_y {
                    Some(cy) => clip_triangle_below_y_with_normals_uv_and_vc(
                        tri.v,
                        tri.v_normals,
                        tri_uvs,
                        tri_vc,
                        cy,
                    ),
                    None => ([Some((tri.v, tri.v_normals, tri_uvs, tri_vc)), None], 1),
                };
                if clipped_count == 0 {
                    continue;
                }
                let z_bias = if !front_facing && cut_y.is_some() {
                    1e-4_f32
                } else {
                    0.0_f32
                };

                let near_list: Vec<ClippedSmoothTri> = match near_plane {
                    Some(np) => crate::near_clip::apply(
                        clipped_tris.into_iter().take(clipped_count).flatten().collect(),
                        &np,
                        |t| t.0,
                        |t, p| {
                            use crate::near_clip::{corners, mix, mix_n, mix_v3};
                            (
                                corners(p, |w| mix_v3(&t.0, w)),
                                corners(p, |w| mix_n(&t.1, w)),
                                corners(p, |w| mix(&t.2, w)),
                                t.3.map(|c| corners(p, |w| mix(&c, w))),
                            )
                        },
                    ),
                    None => Vec::new(),
                };
                let keep = if near_plane.is_some() { 0 } else { clipped_count };
                for (tri_verts, tri_norms, clipped_uv, tri_cols) in
                    clipped_tris.into_iter().take(keep).flatten().chain(near_list)
                {
                    let Some(p0) = cam.project(tri_verts[0], wf, hf) else {
                        continue;
                    };
                    let Some(p1) = cam.project(tri_verts[1], wf, hf) else {
                        continue;
                    };
                    let Some(p2) = cam.project(tri_verts[2], wf, hf) else {
                        continue;
                    };

                    let area = edge_fn(p0.0, p0.1, p1.0, p1.1, p2.0, p2.1);
                    if area.abs() < 1e-9 {
                        continue;
                    }

                    let (v0, v1, v2, wp0, wp1, wp2, n0, n1, n2, uv0, uv1, uv2, vc_ordered, inv_area) =
                        if area > 0.0 {
                            (
                                p0,
                                p1,
                                p2,
                                tri_verts[0],
                                tri_verts[1],
                                tri_verts[2],
                                tri_norms[0],
                                tri_norms[1],
                                tri_norms[2],
                                clipped_uv[0],
                                clipped_uv[1],
                                clipped_uv[2],
                                tri_cols,
                                1.0 / area,
                            )
                        } else {
                            (
                                p0,
                                p2,
                                p1,
                                tri_verts[0],
                                tri_verts[2],
                                tri_verts[1],
                                tri_norms[0],
                                tri_norms[2],
                                tri_norms[1],
                                clipped_uv[0],
                                clipped_uv[2],
                                clipped_uv[1],
                                tri_cols.map(|c| [c[0], c[2], c[1]]),
                                1.0 / -area,
                            )
                        };

                    let min_x = v0.0.min(v1.0).min(v2.0).floor().max(0.0) as i32;
                    let max_x = v0.0.max(v1.0).max(v2.0).ceil().min(wf - 1.0) as i32;
                    let min_y = v0.1.min(v1.1).min(v2.1).floor().max(0.0) as i32;
                    let max_y = v0.1.max(v1.1).max(v2.1).ceil().min(hf - 1.0) as i32;
                    if min_x > max_x || min_y > max_y {
                        continue;
                    }

                    let z0 = v0.2;
                    let z1 = v1.2;
                    let z2 = v2.2;
                    let inv_z0 = 1.0 / z0;
                    let inv_z1 = 1.0 / z1;
                    let inv_z2 = 1.0 / z2;

                    let dw0_dx = v2.1 - v1.1;
                    let dw0_dy = v1.0 - v2.0;
                    let dw1_dx = v0.1 - v2.1;
                    let dw1_dy = v2.0 - v0.0;
                    let dw2_dx = v1.1 - v0.1;
                    let dw2_dy = v0.0 - v1.0;

                    let (tex_wf, tex_hf) = if let Some(sa) = part_simple_atlas {
                        (sa.size as f64, sa.size as f64)
                    } else if let Some(bt) = baked_tex {
                        (bt.width as f64, bt.height as f64)
                    } else {
                        (1.0, 1.0)
                    };
                    let (uq0, uq1, uq2, vq0, vq1, vq2) = (
                        uv0[0] * inv_z0,
                        uv1[0] * inv_z1,
                        uv2[0] * inv_z2,
                        uv0[1] * inv_z0,
                        uv1[1] * inv_z1,
                        uv2[1] * inv_z2,
                    );
                    let db0_dx = dw0_dx * inv_area;
                    let db1_dx = dw1_dx * inv_area;
                    let db2_dx = dw2_dx * inv_area;
                    let db0_dy = dw0_dy * inv_area;
                    let db1_dy = dw1_dy * inv_area;
                    let db2_dy = dw2_dy * inv_area;
                    let dq_dx = db0_dx * inv_z0 + db1_dx * inv_z1 + db2_dx * inv_z2;
                    let dq_dy = db0_dy * inv_z0 + db1_dy * inv_z1 + db2_dy * inv_z2;
                    let duq_dx = db0_dx * uq0 + db1_dx * uq1 + db2_dx * uq2;
                    let duq_dy = db0_dy * uq0 + db1_dy * uq1 + db2_dy * uq2;
                    let dvq_dx = db0_dx * vq0 + db1_dx * vq1 + db2_dx * vq2;
                    let dvq_dy = db0_dy * vq0 + db1_dy * vq1 + db2_dy * vq2;
                    let ortho_lod = if is_ortho && (baked_tex.is_some() || part_simple_atlas.is_some()) {
                        let du_dx = db0_dx * uv0[0] + db1_dx * uv1[0] + db2_dx * uv2[0];
                        let du_dy = db0_dy * uv0[0] + db1_dy * uv1[0] + db2_dy * uv2[0];
                        let dv_dx = db0_dx * uv0[1] + db1_dx * uv1[1] + db2_dx * uv2[1];
                        let dv_dy = db0_dy * uv0[1] + db1_dy * uv1[1] + db2_dy * uv2[1];
                        let rx = (du_dx * tex_wf).hypot(dv_dx * tex_hf);
                        let ry = (du_dy * tex_wf).hypot(dv_dy * tex_hf);
                        (rx.max(ry) as f32).max(1e-6).log2()
                    } else {
                        0.0_f32
                    };

                    let start_x = min_x as f64 + 0.5;
                    let start_y = min_y as f64 + 0.5;
                    let mut w0_row = edge_fn(v1.0, v1.1, v2.0, v2.1, start_x, start_y);
                    let mut w1_row = edge_fn(v2.0, v2.1, v0.0, v0.1, start_x, start_y);
                    let mut w2_row = edge_fn(v0.0, v0.1, v1.0, v1.1, start_x, start_y);

                    for py in min_y..=max_y {
                        let row_offset = (py as usize) * (ss_w as usize);
                        let mut w0 = w0_row;
                        let mut w1 = w1_row;
                        let mut w2 = w2_row;
                        for px in min_x..=max_x {
                            if w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9 {
                                let b0 = w0 * inv_area;
                                let b1 = w1 * inv_area;
                                let b2 = w2 * inv_area;

                                let (z_exact, z, c0, c1, c2) = if is_ortho {
                                    let ze = b0 * z0 + b1 * z1 + b2 * z2;
                                    (ze, ze as f32 - z_bias, b0, b1, b2)
                                } else {
                                    let p0w = b0 * inv_z0;
                                    let p1w = b1 * inv_z1;
                                    let p2w = b2 * inv_z2;
                                    let inv_sum = 1.0 / (p0w + p1w + p2w);
                                    (
                                        inv_sum,
                                        inv_sum as f32 - z_bias,
                                        p0w * inv_sum,
                                        p1w * inv_sum,
                                        p2w * inv_sum,
                                    )
                                };

                                let idx = row_offset + (px as usize);
                                if z < depth_buf[idx] {
                                    if !(has_scene_optical && is_trans_mesh) {
                                        depth_buf[idx] = z;
                                    }
                                    let nx = n0.x * c0 + n1.x * c1 + n2.x * c2;
                                    let ny = n0.y * c0 + n1.y * c1 + n2.y * c2;
                                    let nz = n0.z * c0 + n1.z * c1 + n2.z * c2;
                                    let len = (nx * nx + ny * ny + nz * nz).sqrt();
                                    let n_px = if len > 1e-12 {
                                        Vec3::new(nx / len, ny / len, nz / len)
                                    } else {
                                        n
                                    };
                                    let px_base = if let Some(sa) = part_simple_atlas {
                                        let u = uv0[0] * c0 + uv1[0] * c1 + uv2[0] * c2;
                                        let v = uv0[1] * c0 + uv1[1] * c1 + uv2[1] * c2;
                                        let lod = if is_ortho {
                                            ortho_lod
                                        } else {
                                            let du_dx = (duq_dx - u * dq_dx) * z_exact;
                                            let du_dy = (duq_dy - u * dq_dy) * z_exact;
                                            let dv_dx = (dvq_dx - v * dq_dx) * z_exact;
                                            let dv_dy = (dvq_dy - v * dq_dy) * z_exact;
                                            let rx = (du_dx * tex_wf).hypot(dv_dx * tex_hf);
                                            let ry = (du_dy * tex_wf).hypot(dv_dy * tex_hf);
                                            (rx.max(ry) as f32).max(1e-6).log2()
                                        };
                                        sa.base_color_mips.sample_trilinear(u, v, lod)
                                    } else if let Some(bt) = baked_tex {
                                        let u = uv0[0] * c0 + uv1[0] * c1 + uv2[0] * c2;
                                        let v = uv0[1] * c0 + uv1[1] * c1 + uv2[1] * c2;
                                        let lod = if is_ortho {
                                            ortho_lod
                                        } else {
                                            let du_dx = (duq_dx - u * dq_dx) * z_exact;
                                            let du_dy = (duq_dy - u * dq_dy) * z_exact;
                                            let dv_dx = (dvq_dx - v * dq_dx) * z_exact;
                                            let dv_dy = (dvq_dy - v * dq_dy) * z_exact;
                                            let rx = (du_dx * tex_wf).hypot(dv_dx * tex_hf);
                                            let ry = (du_dy * tex_wf).hypot(dv_dy * tex_hf);
                                            (rx.max(ry) as f32).max(1e-6).log2()
                                        };
                                        let mut tex_c = bt.sample_trilinear(u as f32, v as f32, lod);
                                        tex_c[0] *= tex_factor[0];
                                        tex_c[1] *= tex_factor[1];
                                        tex_c[2] *= tex_factor[2];
                                        if let Some(vc) = vc_ordered {
                                            let f0 = c0 as f32;
                                            let f1 = c1 as f32;
                                            let f2 = c2 as f32;
                                            tex_c[0] *= (vc[0][0] * f0 + vc[1][0] * f1 + vc[2][0] * f2).clamp(0.0, 1.0);
                                            tex_c[1] *= (vc[0][1] * f0 + vc[1][1] * f1 + vc[2][1] * f2).clamp(0.0, 1.0);
                                            tex_c[2] *= (vc[0][2] * f0 + vc[1][2] * f1 + vc[2][2] * f2).clamp(0.0, 1.0);
                                        }
                                        tex_c
                                    } else {
                                        match vc_ordered {
                                            Some(vc) => {
                                                let f0 = c0 as f32;
                                                let f1 = c1 as f32;
                                                let f2 = c2 as f32;
                                                [
                                                    vc[0][0] * f0 + vc[1][0] * f1 + vc[2][0] * f2,
                                                    vc[0][1] * f0 + vc[1][1] * f1 + vc[2][1] * f2,
                                                    vc[0][2] * f0 + vc[1][2] * f1 + vc[2][2] * f2,
                                                ]
                                            }
                                            None => base_lin,
                                        }
                                    };
                                    let mut px_base_eff = px_base;
                                    if mesh
                                        .materials
                                        .first()
                                        .is_some_and(|m| m.base == crate::material::BaseMaterial::Granite)
                                    {
                                        let c_max = px_base_eff[0]
                                            .max(px_base_eff[1])
                                            .max(px_base_eff[2]);
                                        let c_min = px_base_eff[0]
                                            .min(px_base_eff[1])
                                            .min(px_base_eff[2]);
                                        let avg_l = (px_base_eff[0] + px_base_eff[1] + px_base_eff[2])
                                            * (1.0 / 3.0);
                                        if px_base_eff[2] > avg_l && (c_max - c_min) < 0.045 {
                                            let pull = 0.68_f32;
                                            px_base_eff[0] += (avg_l - px_base_eff[0]) * pull;
                                            px_base_eff[1] += (avg_l - px_base_eff[1]) * pull;
                                            px_base_eff[2] += (avg_l - px_base_eff[2]) * pull;
                                        }
                                    }
                                    let (tri_covers, tri_stains) = mesh.covers_at(tri_idx);
                                    if !tri_covers.is_empty() || !tri_stains.is_empty() {
                                        let pos_px = Vec3::new(
                                            wp0.x * c0 + wp1.x * c1 + wp2.x * c2,
                                            wp0.y * c0 + wp1.y * c1 + wp2.y * c2,
                                            wp0.z * c0 + wp1.z * c1 + wp2.z * c2,
                                        );
                                        if !tri_covers.is_empty() {
                                            crate::cover::apply_soft_covers_to_linear_rgb(
                                                tri_covers,
                                                tri_stains,
                                                pos_px,
                                                n_px,
                                                scene.tile,
                                                &mut px_base_eff,
                                            );
                                        }
                                        if !tri_stains.is_empty() {
                                            crate::stain::apply_stains_to_linear_rgb(
                                                tri_stains,
                                                pos_px,
                                                n_px,
                                                scene.tile,
                                                &mut px_base_eff,
                                            );
                                        }
                                    }
                                    let shaded =
                                        shade_material_normal(px_base_eff, n_px, key_dir, front_facing);
                                    if has_scene_optical && is_trans_mesh {
                                        if !deferred_vis.is_empty() {
                                            deferred_vis[part_idx] = true;
                                        }
                                        let alpha = 0.42_f32;
                                        let cur = if depth_buf[idx].is_infinite() && !trans_covered[idx] {
                                            trans_bg_lin
                                        } else {
                                            color_buf[idx]
                                        };
                                        trans_covered[idx] = true;
                                        color_buf[idx] = [
                                            cur[0] * (1.0 - alpha) + shaded[0] * alpha,
                                            cur[1] * (1.0 - alpha) + shaded[1] * alpha,
                                            cur[2] * (1.0 - alpha) + shaded[2] * alpha,
                                        ];
                                    } else {
                                        depth_buf[idx] = z;
                                        color_buf[idx] = shaded;
                                        if track_id {
                                            part_id_buf[idx] = pid;
                                        }
                                    }
                                }
                            }
                            w0 += dw0_dx;
                            w1 += dw1_dx;
                            w2 += dw2_dx;
                        }
                        w0_row += dw0_dy;
                        w1_row += dw1_dy;
                        w2_row += dw2_dy;
                    }
                }
                continue;
            }

            let (clipped_tris, clipped_count) = match cut_y {
                Some(cy) => clip_triangle_below_y_with_attrs(tri.v, tri_uvs, tri_vc, cy),
                None => ([Some((tri.v, tri_uvs, tri_vc)), None], 1),
            };
            if clipped_count == 0 {
                continue;
            }

            let light_factor = match shade_mode {
                ShadeMode::Material => {
                    if front_facing {
                        let ndotl = n.dot(key_dir).max(0.0) as f32;
                        let hemi = 0.5 * (n.y as f32) + 0.5;
                        0.22 + 0.06 * hemi + 0.76 * ndotl
                    } else {
                        let nb = n.scale(-1.0);
                        let ndotl = nb.dot(key_dir).max(0.0) as f32;
                        let light = 0.20 + 0.35 * ndotl;
                        0.44_f32 * light
                    }
                }
                ShadeMode::PartIdColors => {
                    let ndotl = n.dot(key_dir).max(0.0) as f32;
                    0.78 + 0.22 * ndotl
                }
                ShadeMode::UvChecker => {
                    let ndotl = n.dot(key_dir).max(0.0) as f32;
                    0.62 + 0.38 * ndotl
                }
            };

            let base_lin = match shade_mode {
                ShadeMode::Material => part_lin_colors[tri.color_idx],
                ShadeMode::PartIdColors | ShadeMode::UvChecker => part_lin_colors[0],
            };
            let solid_shaded = [
                (base_lin[0] * light_factor).min(1.0),
                (base_lin[1] * light_factor).min(1.0),
                (base_lin[2] * light_factor).min(1.0),
            ];
            let baked_tex = tri_tex.map(|(_, b, _)| b);
            let tex_factor = tri_tex.map(|(_, _, f)| f).unwrap_or([1.0, 1.0, 1.0]);
            let needs_uv = baked_tex.is_some()
                || part_simple_atlas.is_some()
                || shade_mode == ShadeMode::UvChecker;

            let near_list: Vec<_> = match near_plane {
                Some(np) => crate::near_clip::apply(
                    clipped_tris.into_iter().take(clipped_count).flatten().collect(),
                    &np,
                    |t| t.0,
                    |t, p| {
                        use crate::near_clip::{corners, mix, mix_v3};
                        (
                            corners(p, |w| mix_v3(&t.0, w)),
                            corners(p, |w| mix(&t.1, w)),
                            t.2.map(|c| corners(p, |w| mix(&c, w))),
                        )
                    },
                ),
                None => Vec::new(),
            };
            let keep = if near_plane.is_some() { 0 } else { clipped_count };
            for (tri_verts, clipped_uv, clipped_vc) in
                clipped_tris.into_iter().take(keep).flatten().chain(near_list)
            {
                let Some(p0) = cam.project(tri_verts[0], wf, hf) else {
                    continue;
                };
                let Some(p1) = cam.project(tri_verts[1], wf, hf) else {
                    continue;
                };
                let Some(p2) = cam.project(tri_verts[2], wf, hf) else {
                    continue;
                };

                let area = edge_fn(p0.0, p0.1, p1.0, p1.1, p2.0, p2.1);
                if area.abs() < 1e-9 {
                    continue;
                }

                let (v0, v1, v2, inv_area, uv0, uv1, uv2, vc_raw) = if area > 0.0 {
                    (
                        p0,
                        p1,
                        p2,
                        1.0 / area,
                        clipped_uv[0],
                        clipped_uv[1],
                        clipped_uv[2],
                        clipped_vc,
                    )
                } else {
                    let vc_swapped = clipped_vc.map(|c| [c[0], c[2], c[1]]);
                    (
                        p0,
                        p2,
                        p1,
                        1.0 / -area,
                        clipped_uv[0],
                        clipped_uv[2],
                        clipped_uv[1],
                        vc_swapped,
                    )
                };

                let vc_shaded = if baked_tex.is_none() {
                    vc_raw.map(|c| {
                        [
                            [
                                (c[0][0] * light_factor).min(1.0),
                                (c[0][1] * light_factor).min(1.0),
                                (c[0][2] * light_factor).min(1.0),
                            ],
                            [
                                (c[1][0] * light_factor).min(1.0),
                                (c[1][1] * light_factor).min(1.0),
                                (c[1][2] * light_factor).min(1.0),
                            ],
                            [
                                (c[2][0] * light_factor).min(1.0),
                                (c[2][1] * light_factor).min(1.0),
                                (c[2][2] * light_factor).min(1.0),
                            ],
                        ]
                    })
                } else {
                    vc_raw
                };

                let min_x = v0.0.min(v1.0).min(v2.0).floor().max(0.0) as i32;
                let max_x = v0.0.max(v1.0).max(v2.0).ceil().min(wf - 1.0) as i32;
                let min_y = v0.1.min(v1.1).min(v2.1).floor().max(0.0) as i32;
                let max_y = v0.1.max(v1.1).max(v2.1).ceil().min(hf - 1.0) as i32;
                if min_x > max_x || min_y > max_y {
                    continue;
                }

                let z0 = v0.2;
                let z1 = v1.2;
                let z2 = v2.2;
                let inv_z0 = 1.0 / z0;
                let inv_z1 = 1.0 / z1;
                let inv_z2 = 1.0 / z2;

                // Incremental edge-function stepping (exact f64 arithmetic)
                let dw0_dx = v2.1 - v1.1;
                let dw0_dy = v1.0 - v2.0;
                let dw1_dx = v0.1 - v2.1;
                let dw1_dy = v2.0 - v0.0;
                let dw2_dx = v1.1 - v0.1;
                let dw2_dy = v0.0 - v1.0;

                // Precompute UV interpolation and mipmap LOD derivative terms when textured or UV-checker.
                let db0_dx = dw0_dx * inv_area;
                let db0_dy = dw0_dy * inv_area;
                let db1_dx = dw1_dx * inv_area;
                let db1_dy = dw1_dy * inv_area;
                let db2_dx = dw2_dx * inv_area;
                let db2_dy = dw2_dy * inv_area;

                let (uq0, uq1, uq2) = (uv0[0] * inv_z0, uv1[0] * inv_z1, uv2[0] * inv_z2);
                let (vq0, vq1, vq2) = (uv0[1] * inv_z0, uv1[1] * inv_z1, uv2[1] * inv_z2);
                let dq_dx = db0_dx * inv_z0 + db1_dx * inv_z1 + db2_dx * inv_z2;
                let dq_dy = db0_dy * inv_z0 + db1_dy * inv_z1 + db2_dy * inv_z2;
                let duq_dx = db0_dx * uq0 + db1_dx * uq1 + db2_dx * uq2;
                let duq_dy = db0_dy * uq0 + db1_dy * uq1 + db2_dy * uq2;
                let dvq_dx = db0_dx * vq0 + db1_dx * vq1 + db2_dx * vq2;
                let dvq_dy = db0_dy * vq0 + db1_dy * vq1 + db2_dy * vq2;

                let (tex_wf, tex_hf, ortho_lod) = if let Some(sa) = part_simple_atlas {
                    let tw = sa.size as f64;
                    let th = sa.size as f64;
                    let ol = if is_ortho {
                        let du_dx = db0_dx * uv0[0] + db1_dx * uv1[0] + db2_dx * uv2[0];
                        let du_dy = db0_dy * uv0[0] + db1_dy * uv1[0] + db2_dy * uv2[0];
                        let dv_dx = db0_dx * uv0[1] + db1_dx * uv1[1] + db2_dx * uv2[1];
                        let dv_dy = db0_dy * uv0[1] + db1_dy * uv1[1] + db2_dy * uv2[1];
                        let rx = (du_dx * tw).hypot(dv_dx * th);
                        let ry = (du_dy * tw).hypot(dv_dy * th);
                        (rx.max(ry) as f32).max(1e-6).log2()
                    } else {
                        0.0
                    };
                    (tw, th, ol)
                } else if let Some(bt) = baked_tex {
                    let tw = bt.width as f64;
                    let th = bt.height as f64;
                    let ol = if is_ortho {
                        let du_dx = db0_dx * uv0[0] + db1_dx * uv1[0] + db2_dx * uv2[0];
                        let du_dy = db0_dy * uv0[0] + db1_dy * uv1[0] + db2_dy * uv2[0];
                        let dv_dx = db0_dx * uv0[1] + db1_dx * uv1[1] + db2_dx * uv2[1];
                        let dv_dy = db0_dy * uv0[1] + db1_dy * uv1[1] + db2_dy * uv2[1];
                        let rx = (du_dx * tw).hypot(dv_dx * th);
                        let ry = (du_dy * tw).hypot(dv_dy * th);
                        (rx.max(ry) as f32).max(1e-6).log2()
                    } else {
                        0.0
                    };
                    (tw, th, ol)
                } else {
                    (1.0, 1.0, 0.0)
                };

                let start_x = min_x as f64 + 0.5;
                let start_y = min_y as f64 + 0.5;
                let mut w0_row = edge_fn(v1.0, v1.1, v2.0, v2.1, start_x, start_y);
                let mut w1_row = edge_fn(v2.0, v2.1, v0.0, v0.1, start_x, start_y);
                let mut w2_row = edge_fn(v0.0, v0.1, v1.0, v1.1, start_x, start_y);

                // In cut views, give exposed back-faces a tiny 0.1 mm depth tie-breaker so a cut
                // wall's bottom back-face wins cleanly over a coplanar floor top underneath it.
                let z_bias = if !front_facing && cut_y.is_some() {
                    1e-4_f32
                } else {
                    0.0_f32
                };

                for py in min_y..=max_y {
                    let row_offset = (py as usize) * (ss_w as usize);
                    let mut w0 = w0_row;
                    let mut w1 = w1_row;
                    let mut w2 = w2_row;
                    for px in min_x..=max_x {
                        if w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9 {
                            let b0 = w0 * inv_area;
                            let b1 = w1 * inv_area;
                            let b2 = w2 * inv_area;

                            let z_exact = if is_ortho {
                                b0 * z0 + b1 * z1 + b2 * z2
                            } else {
                                1.0 / (b0 * inv_z0 + b1 * inv_z1 + b2 * inv_z2)
                            };
                            let z = (z_exact as f32) - z_bias;

                            let idx = row_offset + (px as usize);
                            if z < depth_buf[idx] {
                                if has_scene_optical
                                    && shade_mode == ShadeMode::PartIdColors
                                    && is_masked_mesh
                                {
                                    // Crisp perforated grid marker on masked cutout parts
                                    let cell = (ss as usize).max(1) * 3;
                                    let mx = ((px as usize) / cell) & 1;
                                    let my = ((py as usize) / cell) & 1;
                                    if mx == 1 && my == 1 {
                                        w0 += dw0_dx;
                                        w1 += dw1_dx;
                                        w2 += dw2_dx;
                                        continue;
                                    }
                                }
                                if has_scene_optical && is_trans_mesh {
                                    if !deferred_vis.is_empty() {
                                        deferred_vis[part_idx] = true;
                                    }
                                    if shade_mode == ShadeMode::PartIdColors {
                                        // Semi-transparent hatch blend so interiors show through on `parts`
                                        let stripe = ((px as usize + py as usize) % (6 * ss as usize))
                                            < (2 * ss as usize);
                                        let alpha = if stripe { 0.62_f32 } else { 0.30_f32 };
                                        let fg = if stripe {
                                            [
                                                (solid_shaded[0] * 0.65 + 0.35).min(1.0),
                                                (solid_shaded[1] * 0.65 + 0.35).min(1.0),
                                                (solid_shaded[2] * 0.65 + 0.35).min(1.0),
                                            ]
                                        } else {
                                            solid_shaded
                                        };
                                        let cur = if depth_buf[idx].is_infinite() && !trans_covered[idx] {
                                            trans_bg_lin
                                        } else {
                                            color_buf[idx]
                                        };
                                        trans_covered[idx] = true;
                                        color_buf[idx] = [
                                            cur[0] * (1.0 - alpha) + fg[0] * alpha,
                                            cur[1] * (1.0 - alpha) + fg[1] * alpha,
                                            cur[2] * (1.0 - alpha) + fg[2] * alpha,
                                        ];
                                        w0 += dw0_dx;
                                        w1 += dw1_dx;
                                        w2 += dw2_dx;
                                        continue;
                                    } else if shade_mode == ShadeMode::Material {
                                        let alpha = 0.42_f32;
                                        let cur = if depth_buf[idx].is_infinite() && !trans_covered[idx] {
                                            trans_bg_lin
                                        } else {
                                            color_buf[idx]
                                        };
                                        trans_covered[idx] = true;
                                        color_buf[idx] = [
                                            cur[0] * (1.0 - alpha) + solid_shaded[0] * alpha,
                                            cur[1] * (1.0 - alpha) + solid_shaded[1] * alpha,
                                            cur[2] * (1.0 - alpha) + solid_shaded[2] * alpha,
                                        ];
                                        w0 += dw0_dx;
                                        w1 += dw1_dx;
                                        w2 += dw2_dx;
                                        continue;
                                    }
                                }
                                depth_buf[idx] = z;
                                if needs_uv {
                                    let (u, v) = if is_ortho {
                                        (
                                            b0 * uv0[0] + b1 * uv1[0] + b2 * uv2[0],
                                            b0 * uv0[1] + b1 * uv1[1] + b2 * uv2[1],
                                        )
                                    } else {
                                        (
                                            (b0 * uq0 + b1 * uq1 + b2 * uq2) * z_exact,
                                            (b0 * vq0 + b1 * vq1 + b2 * vq2) * z_exact,
                                        )
                                    };
                                    let sample = if let Some(sa) = part_simple_atlas {
                                        let lod = if is_ortho {
                                            ortho_lod
                                        } else {
                                            let du_dx = (duq_dx - u * dq_dx) * z_exact;
                                            let du_dy = (duq_dy - u * dq_dy) * z_exact;
                                            let dv_dx = (dvq_dx - v * dq_dx) * z_exact;
                                            let dv_dy = (dvq_dy - v * dq_dy) * z_exact;
                                            let rx = (du_dx * tex_wf).hypot(dv_dx * tex_hf);
                                            let ry = (du_dy * tex_wf).hypot(dv_dy * tex_hf);
                                            (rx.max(ry) as f32).max(1e-6).log2()
                                        };
                                        sa.base_color_mips.sample_trilinear(u, v, lod)
                                    } else if let Some(bt) = baked_tex {
                                        let lod = if is_ortho {
                                            ortho_lod
                                        } else {
                                            let du_dx = (duq_dx - u * dq_dx) * z_exact;
                                            let du_dy = (duq_dy - u * dq_dy) * z_exact;
                                            let dv_dx = (dvq_dx - v * dq_dx) * z_exact;
                                            let dv_dy = (dvq_dy - v * dq_dy) * z_exact;
                                            let rx = (du_dx * tex_wf).hypot(dv_dx * tex_hf);
                                            let ry = (du_dy * tex_wf).hypot(dv_dy * tex_hf);
                                            (rx.max(ry) as f32).max(1e-6).log2()
                                        };
                                        let mut tex_c = bt.sample_trilinear(u as f32, v as f32, lod);
                                        tex_c[0] *= tex_factor[0];
                                        tex_c[1] *= tex_factor[1];
                                        tex_c[2] *= tex_factor[2];
                                        if let Some(vc) = vc_shaded {
                                            let (k0, k1, k2) = if is_ortho {
                                                (b0 as f32, b1 as f32, b2 as f32)
                                            } else {
                                                (
                                                    (b0 * inv_z0 * z_exact) as f32,
                                                    (b1 * inv_z1 * z_exact) as f32,
                                                    (b2 * inv_z2 * z_exact) as f32,
                                                )
                                            };
                                            tex_c[0] *= (vc[0][0] * k0 + vc[1][0] * k1 + vc[2][0] * k2).clamp(0.0, 1.0);
                                            tex_c[1] *= (vc[0][1] * k0 + vc[1][1] * k1 + vc[2][1] * k2).clamp(0.0, 1.0);
                                            tex_c[2] *= (vc[0][2] * k0 + vc[1][2] * k1 + vc[2][2] * k2).clamp(0.0, 1.0);
                                        }
                                        tex_c
                                    } else {
                                        sample_uv_checker(u, v)
                                    };
                                    color_buf[idx] = [
                                        (sample[0] * light_factor).clamp(0.0, 1.0),
                                        (sample[1] * light_factor).clamp(0.0, 1.0),
                                        (sample[2] * light_factor).clamp(0.0, 1.0),
                                    ];
                                } else {
                                    color_buf[idx] = match vc_shaded {
                                        None => solid_shaded,
                                        Some(vc) => {
                                            let (k0, k1, k2) = if is_ortho {
                                                (b0 as f32, b1 as f32, b2 as f32)
                                            } else {
                                                (
                                                    (b0 * inv_z0 * z_exact) as f32,
                                                    (b1 * inv_z1 * z_exact) as f32,
                                                    (b2 * inv_z2 * z_exact) as f32,
                                                )
                                            };
                                            [
                                                (vc[0][0] * k0 + vc[1][0] * k1 + vc[2][0] * k2)
                                                    .clamp(0.0, 1.0),
                                                (vc[0][1] * k0 + vc[1][1] * k1 + vc[2][1] * k2)
                                                    .clamp(0.0, 1.0),
                                                (vc[0][2] * k0 + vc[1][2] * k1 + vc[2][2] * k2)
                                                    .clamp(0.0, 1.0),
                                            ]
                                        }
                                    };
                                }
                                if track_id {
                                    part_id_buf[idx] = pid;
                                }
                            }
                        }
                        w0 += dw0_dx;
                        w1 += dw1_dx;
                        w2 += dw2_dx;
                    }
                    w0_row += dw0_dy;
                    w1_row += dw1_dy;
                    w2_row += dw2_dy;
                }
            }
        }
    }

    if !trans_covered.is_empty() {
        for (i, &cov) in trans_covered.iter().enumerate() {
            if cov && depth_buf[i].is_infinite() {
                depth_buf[i] = 1.0e6_f32;
            }
        }
    }

    if let Some(vis) = visible_acc {
        for &pid in &part_id_buf {
            if pid != u32::MAX {
                vis[pid as usize] = true;
            }
        }
        for (i, &dv) in deferred_vis.iter().enumerate() {
            if dv && i < vis.len() {
                vis[i] = true;
            }
        }
    }

    if let Some(mask) = mask_out {
        let out_w = width as usize;
        let out_h = height as usize;
        let ss_u = ss as usize;
        mask.clear();
        mask.resize(out_w * out_h, false);
        for y in 0..out_h {
            for x in 0..out_w {
                let mut hit = false;
                for sy in 0..ss_u {
                    let row = (y * ss_u + sy) * (ss_w as usize);
                    for sx in 0..ss_u {
                        if depth_buf[row + x * ss_u + sx].is_finite() {
                            hit = true;
                            break;
                        }
                    }
                    if hit {
                        break;
                    }
                }
                mask[y * out_w + x] = hit;
            }
        }
    }

    if ss_w * ss_h >= 1_500_000 {
        // Large views (768x768 @ 2x SS = 2.36M px, 1024x1024 @ 2x SS = 4.19M px) would otherwise
        // dominate the parallel sheet wall-clock; split backdrop + downsample into independent row bands.
        let out_h = height as usize;
        let out_w = width as usize;
        let ss_u = ss as usize;
        let ss_w_u = ss_w as usize;
        let inv_samples = 1.0_f32 / ((ss_u * ss_u) as f32);
        let mut rgb = vec![0_u8; out_w * out_h * 3];

        let bands = 4_usize;
        let rows_per_band = out_h.div_ceil(bands);
        let color_stride = rows_per_band * ss_u * ss_w_u;
        let rgb_stride = rows_per_band * out_w * 3;

        std::thread::scope(|s| {
            let mut color_chunks = color_buf.chunks_mut(color_stride);
            let mut depth_chunks = depth_buf.chunks(color_stride);
            let mut rgb_chunks = rgb.chunks_mut(rgb_stride);

            for band in 0..bands {
                let y_out_start = band * rows_per_band;
                if y_out_start >= out_h {
                    break;
                }
                let y_out_end = (y_out_start + rows_per_band).min(out_h);
                let c_chunk = color_chunks.next().unwrap();
                let d_chunk = depth_chunks.next().unwrap();
                let r_chunk = rgb_chunks.next().unwrap();
                let py_start = (y_out_start * ss_u) as u32;
                let py_end = (y_out_end * ss_u) as u32;

                s.spawn(move || {
                    shade_backdrop_rows(
                        c_chunk,
                        d_chunk,
                        ss_w,
                        ss_h,
                        py_start,
                        py_end,
                        cam,
                        frame,
                        backdrop,
                    );
                    let local_out_rows = y_out_end - y_out_start;
                    for ly in 0..local_out_rows {
                        for x in 0..out_w {
                            let mut acc = [0.0_f32; 3];
                            for sy in 0..ss_u {
                                let row = (ly * ss_u + sy) * ss_w_u;
                                for sx in 0..ss_u {
                                    let c = c_chunk[row + x * ss_u + sx];
                                    acc[0] += c[0];
                                    acc[1] += c[1];
                                    acc[2] += c[2];
                                }
                            }
                            let out_idx = (ly * out_w + x) * 3;
                            r_chunk[out_idx] = linear_to_srgb_u8_fast(acc[0] * inv_samples);
                            r_chunk[out_idx + 1] = linear_to_srgb_u8_fast(acc[1] * inv_samples);
                            r_chunk[out_idx + 2] = linear_to_srgb_u8_fast(acc[2] * inv_samples);
                        }
                    }
                });
            }
        });

        return RenderedImage { width, height, rgb };
    }

    shade_backdrop_rows(
        &mut color_buf,
        &depth_buf,
        ss_w,
        ss_h,
        0,
        ss_h,
        cam,
        frame,
        backdrop,
    );

    let out_w = width as usize;
    let out_h = height as usize;
    let ss_u = ss as usize;
    let inv_samples = 1.0_f32 / ((ss_u * ss_u) as f32);
    let mut rgb = vec![0_u8; out_w * out_h * 3];

    for y in 0..out_h {
        for x in 0..out_w {
            let mut acc = [0.0_f32; 3];
            for sy in 0..ss_u {
                let row = (y * ss_u + sy) * (ss_w as usize);
                for sx in 0..ss_u {
                    let c = color_buf[row + x * ss_u + sx];
                    acc[0] += c[0];
                    acc[1] += c[1];
                    acc[2] += c[2];
                }
            }
            let out_idx = (y * out_w + x) * 3;
            rgb[out_idx] = linear_to_srgb_u8_fast(acc[0] * inv_samples);
            rgb[out_idx + 1] = linear_to_srgb_u8_fast(acc[1] * inv_samples);
            rgb[out_idx + 2] = linear_to_srgb_u8_fast(acc[2] * inv_samples);
        }
    }

    RenderedImage { width, height, rgb }
}

/// Render the `parts` tile with a dedicated legend strip down its left side and the asset in the
/// remaining right area, at the sheet's 1.0x scale when it fits or scaled to fit (noted in label).
/// Also draws crosses on top of every socket and lists sockets in the legend as `socket <name>`.
pub(crate) fn render_parts_tile(
    scene: &SceneMesh,
    frame: SceneFrame,
    tile_w: u32,
    tile_h: u32,
    supersample: u32,
) -> (RenderedImage, String) {
    let strip_w = (tile_w * 34 / 100).max(160);
    let asset_w = tile_w - strip_w;
    let aspect = asset_w as f64 / tile_h as f64;

    // Try sheet's 1.0x scale first; shrink only if any vertex overflows the asset pane.
    let mut fit_scale = 1.0_f64;
    let cam_unit = Camera::perspective_scaled(frame, 35.0, 30.0, aspect, 1.0);
    let aw = asset_w as f64;
    let ah = tile_h as f64;
    let margin = (tile_w as f64 * 0.015).max(6.0);
    let avail_half_x = (aw * 0.5 - margin).max(1.0);
    let avail_half_y = (ah * 0.5 - margin).max(1.0);

    let mut max_ratio = 0.0_f64;
    for mesh in &scene.meshes {
        for tri in &mesh.triangles {
            for v in &tri.v {
                if let Some((sx, sy, _)) = cam_unit.project(*v, aw, ah) {
                    let rx = (sx - aw * 0.5).abs() / avail_half_x;
                    let ry = (sy - ah * 0.5).abs() / avail_half_y;
                    if rx > max_ratio {
                        max_ratio = rx;
                    }
                    if ry > max_ratio {
                        max_ratio = ry;
                    }
                }
            }
        }
    }
    if max_ratio > 1.0 {
        fit_scale = (0.96 / max_ratio).clamp(0.15, 0.99);
    }

    let cam_parts = Camera::perspective_scaled(frame, 35.0, 30.0, aspect, fit_scale);
    let asset_pane = render_view(
        scene,
        None,
        frame,
        &cam_parts,
        asset_w,
        tile_h,
        supersample,
        Backdrop::FlatLight,
        ShadeMode::PartIdColors,
        None,
        None,
    );

    let tw = tile_w as usize;
    let th = tile_h as usize;
    let sw = strip_w as usize;
    let mut rgb = vec![0_u8; tw * th * 3];

    // Fill left legend strip with clean off-white panel
    draw_rect_alpha(&mut rgb, tw, th, 0, 0, sw, th, [248, 249, 251], 1.0);
    // Blit asset pane into the right side of the tile
    blit_tile(&mut rgb, tw, &asset_pane, sw, 0);
    // Vertical divider between legend strip and asset pane
    for y in 0..th {
        set_px(&mut rgb, tw, th, sw, y, [176, 182, 190]);
    }

    // Label in top-left of the tile (noting scale if scaled down to fit beside the strip)
    let label = if fit_scale < 0.995 {
        format!("parts ({fit_scale:.2}x)")
    } else {
        "parts".to_string()
    };
    let label_scale = if tile_w >= 900 { 3 } else { 2 };
    let label_h = draw_tile_label_scaled(&mut rgb, tw, th, 0, 0, &label, label_scale);

    // Draw legend entries down the left strip below the label
    let text_scale = if tile_w >= 900 { 2 } else { 1 };
    let pad_x = 8 * text_scale;
    let mut y_cursor = 8 + label_h + 8 * text_scale;
    let swatch = 8 * text_scale;
    let gap = 5 * text_scale;
    let row_h = 11 * text_scale;
    let max_chars = ((sw.saturating_sub(pad_x * 2 + swatch + gap)) / (8 * text_scale)).max(6);

    const MAX_LISTED: usize = 16;
    // Slice 23b: one line per scatter, the asset's own parts one line each (no scatter: one line
    // per part, as before).
    let (_, legend_lines) = crate::copy_groups::legend(scene);
    let shown = legend_lines.len().min(MAX_LISTED);
    let extra = legend_lines.len().saturating_sub(MAX_LISTED);

    for line in legend_lines.iter().take(shown) {
        if y_cursor + row_h > th - 6 {
            break;
        }
        let mesh = &scene.meshes[line.mesh];
        let sc = part_distinct_srgb(line.slot);
        let opt_kind = PartOpticalKind::of_mesh(mesh);
        draw_rect_alpha(&mut rgb, tw, th, pad_x, y_cursor, swatch, swatch, sc, 1.0);
        match opt_kind {
            PartOpticalKind::Opaque => {}
            PartOpticalKind::Transparent | PartOpticalKind::TransparentMasked => {
                // Diagonal light hatch inside swatch marks transparent parts
                for dy in 0..swatch {
                    for dx in 0..swatch {
                        if (dx + dy) % (3 * text_scale) < text_scale {
                            set_px(&mut rgb, tw, th, pad_x + dx, y_cursor + dy, [242, 250, 255]);
                        }
                    }
                }
            }
            PartOpticalKind::Masked => {
                // Perforated 2x2 holes inside swatch mark masked (cutout) parts
                let step = (3 * text_scale).max(2);
                for dy in text_scale..swatch.saturating_sub(text_scale) {
                    for dx in text_scale..swatch.saturating_sub(text_scale) {
                        if (dx % step) < text_scale && (dy % step) < text_scale {
                            set_px(&mut rgb, tw, th, pad_x + dx, y_cursor + dy, [248, 249, 251]);
                        }
                    }
                }
            }
        }
        draw_rect_border(&mut rgb, tw, th, pad_x, y_cursor, swatch, swatch, [40, 44, 50]);
        let suffix = opt_kind.legend_suffix();
        let disp = if suffix.is_empty() {
            line.fitted(max_chars)
        } else {
            let base_max = max_chars.saturating_sub(suffix.len()).max(3);
            format!("{}{}", line.fitted(base_max), suffix)
        };
        draw_text(
            &mut rgb,
            tw,
            th,
            pad_x + swatch + gap,
            y_cursor,
            &disp,
            text_scale,
            [24, 28, 34],
        );
        y_cursor += row_h;
    }

    if extra > 0 && y_cursor + row_h <= th - 6 {
        let more = format!("+{extra} more");
        draw_text(
            &mut rgb,
            tw,
            th,
            pad_x + swatch + gap,
            y_cursor,
            &more,
            text_scale,
            [80, 86, 96],
        );
        y_cursor += row_h;
    }

    // List sockets in the legend as `socket <name>` with a small cross icon
    if !scene.sockets.is_empty() && y_cursor + row_h <= th - 6 {
        y_cursor += 4 * text_scale;
        for sock in &scene.sockets {
            if y_cursor + row_h > th - 6 {
                break;
            }
            let cx = pad_x + swatch / 2;
            let cy = y_cursor + swatch / 2;
            draw_cross(
                &mut rgb,
                tw,
                th,
                cx as i32,
                cy as i32,
                (3 * text_scale) as i32,
                text_scale as i32,
                SOCKET_CROSS_COLOR,
                false,
            );
            let disp = truncate_name(&format!("socket {}", sock.name), max_chars);
            draw_text(
                &mut rgb,
                tw,
                th,
                pad_x + swatch + gap,
                y_cursor,
                &disp,
                text_scale,
                [120, 20, 74],
            );
            y_cursor += row_h;
        }
    }

    // List skeleton bones indicator in legend when the asset has a skeleton
    if !scene.skeletons.is_empty() && y_cursor + row_h <= th - 6 {
        let total_bones: usize = scene.skeletons.iter().map(|sk| sk.bones.len()).sum();
        y_cursor += 4 * text_scale;
        if y_cursor + row_h <= th - 6 {
            let cy = (y_cursor + swatch / 2) as i32;
            let x0 = (pad_x + 1) as i32;
            let x1 = (pad_x + swatch - 1) as i32;
            draw_segment_clipped(&mut rgb, tw, th, 0, sw as i32, x0, cy, x1, cy, 2, [18, 22, 28]);
            draw_segment_clipped(&mut rgb, tw, th, 0, sw as i32, x0, cy, x1, cy, 1, [255, 214, 36]);
            draw_disc_clipped(&mut rgb, tw, th, 0, sw as i32, x0, cy, 2, [18, 22, 28]);
            draw_disc_clipped(&mut rgb, tw, th, 0, sw as i32, x0, cy, 1, [0, 220, 240]);
            let disp = truncate_name(&format!("bones ({total_bones})"), max_chars);
            draw_text(
                &mut rgb,
                tw,
                th,
                pad_x + swatch + gap,
                y_cursor,
                &disp,
                text_scale,
                [28, 72, 110],
            );
            let _ = y_cursor + row_h;
        }
    }

    // Draw small bones overlay on the asset pane when the asset has a skeleton
    if !scene.skeletons.is_empty() {
        draw_bones_overlay(&mut rgb, tw, th, sw, aw, ah, &cam_parts, &scene.skeletons, tile_w >= 900);
    }

    // Mark each socket on the asset pane with a crisp white-outlined cross
    let cross_arm = if tile_w >= 900 { 9 } else { 6 };
    let cross_thick = if tile_w >= 900 { 2 } else { 1 };
    for sock in &scene.sockets {
        if let Some((sx, sy, _)) = cam_parts.project(sock.position, aw, ah) {
            let px = sw as i32 + sx.round() as i32;
            let py = sy.round() as i32;
            if px >= sw as i32 && px < tw as i32 && py >= 0 && py < th as i32 {
                draw_cross(
                    &mut rgb,
                    tw,
                    th,
                    px,
                    py,
                    cross_arm,
                    cross_thick,
                    SOCKET_CROSS_COLOR,
                    true,
                );
            }
        }
    }

    (
        RenderedImage {
            width: tile_w,
            height: tile_h,
            rgb,
        },
        label,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_disc_clipped(
    rgb: &mut [u8],
    img_w: usize,
    img_h: usize,
    min_x: i32,
    max_x: i32,
    cx: i32,
    cy: i32,
    radius: i32,
    color: [u8; 3],
) {
    let r2 = radius * radius;
    for dy in -radius..=radius {
        let py = cy + dy;
        if py < 0 || py >= img_h as i32 {
            continue;
        }
        for dx in -radius..=radius {
            if dx * dx + dy * dy <= r2 {
                let px = cx + dx;
                if px >= min_x && px < max_x && px >= 0 && px < img_w as i32 {
                    set_px(rgb, img_w, img_h, px as usize, py as usize, color);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_segment_clipped(
    rgb: &mut [u8],
    img_w: usize,
    img_h: usize,
    min_x: i32,
    max_x: i32,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    color: [u8; 3],
) {
    let dx = (x1 - x0) as f64;
    let dy = (y1 - y0) as f64;
    let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
    for s in 0..=steps {
        let t = s as f64 / steps as f64;
        let px = (x0 as f64 + dx * t).round() as i32;
        let py = (y0 as f64 + dy * t).round() as i32;
        draw_disc_clipped(rgb, img_w, img_h, min_x, max_x, px, py, radius, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_bones_overlay(
    rgb: &mut [u8],
    tw: usize,
    th: usize,
    sw: usize,
    aw: f64,
    ah: f64,
    cam: &Camera,
    skeletons: &[crate::rig::Skeleton],
    hi_res: bool,
) {
    let min_x = sw as i32;
    let max_x = tw as i32;
    let outer_r = if hi_res { 3 } else { 2 };
    let inner_r = if hi_res { 2 } else { 1 };
    let head_outer_r = if hi_res { 6 } else { 4 };
    let head_inner_r = if hi_res { 4 } else { 2 };
    let tail_outer_r = if hi_res { 4 } else { 3 };
    let tail_inner_r = if hi_res { 2 } else { 1 };
    let dark = [18, 22, 28];
    let bone_col = [255, 214, 36];
    let joint_col = [0, 220, 240];
    let root_col = [255, 108, 42];
    let link_col = [210, 224, 240];

    let proj = |p: Vec3| -> Option<(i32, i32)> {
        cam.project(p, aw, ah)
            .map(|(sx, sy, _)| (sw as i32 + sx.round() as i32, sy.round() as i32))
    };

    for skel in skeletons {
        // 1. Faint dashed parent-child connectors when a child head is offset from its parent.
        for (bidx, bone) in skel.bones.iter().enumerate() {
            if let Some(pidx) = skel.parent_indices[bidx] {
                let pb = &skel.bones[pidx];
                let d_tail = bone.head.sub(pb.tail).length();
                let d_head = bone.head.sub(pb.head).length();
                if d_tail > 1e-4 && d_head > 1e-4 {
                    let anchor = if d_head < d_tail { pb.head } else { pb.tail };
                    if let (Some((ax, ay)), Some((bx, by))) = (proj(anchor), proj(bone.head)) {
                        let dx = (bx - ax) as f64;
                        let dy = (by - ay) as f64;
                        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i32;
                        let stride = if hi_res { 8 } else { 5 };
                        for s in 0..=steps {
                            if (s / stride) % 2 == 0 {
                                let t = s as f64 / steps as f64;
                                let px = (ax as f64 + dx * t).round() as i32;
                                let py = (ay as f64 + dy * t).round() as i32;
                                draw_disc_clipped(rgb, tw, th, min_x, max_x, px, py, inner_r, dark);
                                draw_disc_clipped(rgb, tw, th, min_x, max_x, px, py, 0, link_col);
                            }
                        }
                    }
                }
            }
        }

        // 2. Bone shafts (dark outline first, then high-contrast gold shaft).
        for bone in &skel.bones {
            if let (Some((hx, hy)), Some((tx, ty))) = (proj(bone.head), proj(bone.tail)) {
                draw_segment_clipped(rgb, tw, th, min_x, max_x, hx, hy, tx, ty, outer_r, dark);
                draw_segment_clipped(rgb, tw, th, min_x, max_x, hx, hy, tx, ty, inner_r, bone_col);
            }
        }

        // 3. Joint markers at heads (root highlighted) and small tips at tails.
        for (bidx, bone) in skel.bones.iter().enumerate() {
            if let Some((tx, ty)) = proj(bone.tail) {
                draw_disc_clipped(rgb, tw, th, min_x, max_x, tx, ty, tail_outer_r, dark);
                draw_disc_clipped(rgb, tw, th, min_x, max_x, tx, ty, tail_inner_r, [255, 255, 255]);
            }
            if let Some((hx, hy)) = proj(bone.head) {
                let c = if bidx == skel.root_index {
                    root_col
                } else {
                    joint_col
                };
                draw_disc_clipped(rgb, tw, th, min_x, max_x, hx, hy, head_outer_r, dark);
                draw_disc_clipped(rgb, tw, th, min_x, max_x, hx, hy, head_inner_r, c);
            }
        }
    }
}

fn truncate_name(name: &str, max_chars: usize) -> String {
    if name.chars().count() > max_chars {
        let mut s: String = name.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('.');
        s
    } else {
        name.to_string()
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cross(
    rgb: &mut [u8],
    img_w: usize,
    img_h: usize,
    cx: i32,
    cy: i32,
    arm: i32,
    half_thick: i32,
    color: [u8; 3],
    outline: bool,
) {
    let plot = |buf: &mut [u8], x: i32, y: i32, c: [u8; 3]| {
        if x >= 0 && y >= 0 && (x as usize) < img_w && (y as usize) < img_h {
            set_px(buf, img_w, img_h, x as usize, y as usize, c);
        }
    };

    if outline {
        let white = [255, 255, 255];
        for d in -(arm + 1)..=(arm + 1) {
            for t in -(half_thick + 1)..=(half_thick + 1) {
                plot(rgb, cx + d, cy + t, white);
                plot(rgb, cx + t, cy + d, white);
            }
        }
    }
    for d in -arm..=arm {
        for t in -half_thick..=half_thick {
            plot(rgb, cx + d, cy + t, color);
            plot(rgb, cx + t, cy + d, color);
        }
    }
}

/// Slice 27c: which parts the five geometry views see (plus moved and cutaway views), from the
/// same 512 px ID-only passes the flat renderer uses, so every look judges `hidden_parts` alike.
pub fn geometry_visibility(scene: &SceneMesh, moved_scene: Option<&SceneMesh>) -> Vec<bool> {
    let cfg = RenderConfig::default();
    let frame = SceneFrame::from_scenes(scene, moved_scene, cfg.fov_y_deg, cfg.margin_factor);
    let cam_front_left = Camera::perspective(frame, 35.0, 30.0, 1.0);
    let cam_front = Camera::ortho_front(frame);
    let cam_left = Camera::ortho_left(frame);
    let cam_back_right = Camera::perspective(frame, 215.0, 30.0, 1.0);
    let cam_top = Camera::ortho_top(frame);
    let mut passes: Vec<(&SceneMesh, &Camera, Option<f64>)> = vec![
        (scene, &cam_front_left, None),
        (scene, &cam_front, None),
        (scene, &cam_left, None),
        (scene, &cam_back_right, None),
        (scene, &cam_top, None),
    ];
    if let Some(moved) = moved_scene {
        passes.push((moved, &cam_front_left, None));
        passes.push((moved, &cam_left, None));
    }
    if let Some(cy) = scene.cutaway {
        passes.push((scene, &cam_front_left, Some(cy)));
        passes.push((scene, &cam_top, Some(cy)));
    }
    let n = scene.meshes.len();
    let mut merged = vec![false; n];
    for &(sc, cam, cy) in &passes {
        let mut local = vec![false; n];
        rasterize_id_only(sc, cam, 512, 512, cy, &mut local);
        for (d, s) in merged.iter_mut().zip(local) {
            *d |= s;
        }
    }
    // A part seen through glass or liquid is visible too (the painted and PBR renders see it): the
    // same views again with the transparent triangles of parts already seen peeled away, a few
    // layers deep (a liquid inside a bottle, a gem inside the liquid).
    for _layer in 0..3 {
        if !crate::transparent::scene_has_transparent(scene) {
            break;
        }
        let seen = merged.clone();
        let clear = |sc: &SceneMesh| -> SceneMesh {
            let mut c = sc.clone();
            for (pi, pm) in c.meshes.iter_mut().enumerate() {
                if !seen.get(pi).copied().unwrap_or(false) {
                    continue;
                }
                let mats = pm.materials.clone();
                let tm = pm.tri_material.clone();
                let mut ti = 0usize;
                pm.triangles.retain(|_| {
                    let m = tm.get(ti).copied().flatten().and_then(|i| mats.get(i)).or(mats.first());
                    ti += 1;
                    !m.is_some_and(|m| m.is_transparent())
                });
                pm.tri_material.clear();
            }
            c
        };
        let clear_scene = clear(scene);
        let clear_moved = moved_scene.map(clear);
        for &(sc, cam, cy) in &passes {
            let target = if std::ptr::eq(sc, scene) { &clear_scene } else { clear_moved.as_ref().unwrap_or(&clear_scene) };
            let mut local = vec![false; n];
            rasterize_id_only(target, cam, 512, 512, cy, &mut local);
            for (d, s) in merged.iter_mut().zip(local) {
                *d |= s;
            }
        }
        if merged == seen {
            break;
        }
    }
    merged
}

pub(crate) fn rasterize_id_only(
    scene: &SceneMesh,
    cam: &Camera,
    width: u32,
    height: u32,
    cut_y: Option<f64>,
    visible_acc: &mut [bool],
) {
    let num_pixels = (width as usize) * (height as usize);
    let mut depth_buf = vec![f32::INFINITY; num_pixels];
    let mut part_id_buf = vec![u32::MAX; num_pixels];

    let wf = width as f64;
    let hf = height as f64;
    let is_ortho = matches!(cam.proj, Projection::Orthographic { .. });
    let near_plane = cam.near_plane();

    for (part_idx, mesh) in scene.meshes.iter().enumerate() {
        if let Some(cy) = cut_y {
            if mesh.bounds.min.y > cy {
                continue;
            }
        }
        let pid = part_idx as u32;
        for tri in &mesh.triangles {
            if cut_y.is_none() && !cam.is_front_facing(tri.v[0], tri.normal) {
                continue;
            }
            let (clipped_tris, clipped_count) = match cut_y {
                Some(cy) => clip_triangle_below_y(tri.v, cy),
                None => ([Some(tri.v), None], 1),
            };
            let near_list: Vec<[Vec3; 3]> = match near_plane {
                Some(np) => crate::near_clip::apply(
                    clipped_tris.into_iter().take(clipped_count).flatten().collect(),
                    &np,
                    |t| *t,
                    |t, p| crate::near_clip::corners(p, |w| crate::near_clip::mix_v3(t, w)),
                ),
                None => Vec::new(),
            };
            let keep = if near_plane.is_some() { 0 } else { clipped_count };
            for tri_verts in clipped_tris.into_iter().take(keep).flatten().chain(near_list) {
                let Some(p0) = cam.project(tri_verts[0], wf, hf) else {
                    continue;
                };
                let Some(p1) = cam.project(tri_verts[1], wf, hf) else {
                    continue;
                };
                let Some(p2) = cam.project(tri_verts[2], wf, hf) else {
                    continue;
                };

                let area = edge_fn(p0.0, p0.1, p1.0, p1.1, p2.0, p2.1);
                if area.abs() < 1e-9 {
                    continue;
                }
                let (v0, v1, v2, inv_area) = if area > 0.0 {
                    (p0, p1, p2, 1.0 / area)
                } else {
                    (p0, p2, p1, 1.0 / -area)
                };

                let min_x = v0.0.min(v1.0).min(v2.0).floor().max(0.0) as i32;
                let max_x = v0.0.max(v1.0).max(v2.0).ceil().min(wf - 1.0) as i32;
                let min_y = v0.1.min(v1.1).min(v2.1).floor().max(0.0) as i32;
                let max_y = v0.1.max(v1.1).max(v2.1).ceil().min(hf - 1.0) as i32;
                if min_x > max_x || min_y > max_y {
                    continue;
                }

                let z0 = v0.2;
                let z1 = v1.2;
                let z2 = v2.2;
                let inv_z0 = 1.0 / z0;
                let inv_z1 = 1.0 / z1;
                let inv_z2 = 1.0 / z2;

                let dw0_dx = v2.1 - v1.1;
                let dw0_dy = v1.0 - v2.0;
                let dw1_dx = v0.1 - v2.1;
                let dw1_dy = v2.0 - v0.0;
                let dw2_dx = v1.1 - v0.1;
                let dw2_dy = v0.0 - v1.0;

                let start_x = min_x as f64 + 0.5;
                let start_y = min_y as f64 + 0.5;
                let mut w0_row = edge_fn(v1.0, v1.1, v2.0, v2.1, start_x, start_y);
                let mut w1_row = edge_fn(v2.0, v2.1, v0.0, v0.1, start_x, start_y);
                let mut w2_row = edge_fn(v0.0, v0.1, v1.0, v1.1, start_x, start_y);

                for py in min_y..=max_y {
                    let row_offset = (py as usize) * (width as usize);
                    let mut w0 = w0_row;
                    let mut w1 = w1_row;
                    let mut w2 = w2_row;
                    for px in min_x..=max_x {
                        if w0 >= -1e-9 && w1 >= -1e-9 && w2 >= -1e-9 {
                            let b0 = w0 * inv_area;
                            let b1 = w1 * inv_area;
                            let b2 = w2 * inv_area;
                            let z = if is_ortho {
                                (b0 * z0 + b1 * z1 + b2 * z2) as f32
                            } else {
                                (1.0 / (b0 * inv_z0 + b1 * inv_z1 + b2 * inv_z2)) as f32
                            };
                            let idx = row_offset + (px as usize);
                            if z < depth_buf[idx] {
                                depth_buf[idx] = z;
                                part_id_buf[idx] = pid;
                            }
                        }
                        w0 += dw0_dx;
                        w1 += dw1_dx;
                        w2 += dw2_dx;
                    }
                    w0_row += dw0_dy;
                    w1_row += dw1_dy;
                    w2_row += dw2_dy;
                }
            }
        }
    }

    for &pid in &part_id_buf {
        if pid != u32::MAX {
            visible_acc[pid as usize] = true;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn shade_backdrop_rows(
    color_buf: &mut [[f32; 3]],
    depth_buf: &[f32],
    ss_w: u32,
    ss_h: u32,
    py_start: u32,
    py_end: u32,
    cam: &Camera,
    frame: SceneFrame,
    backdrop: Backdrop,
) {
    let wf = ss_w as f64;
    let hf = ss_h as f64;

    match backdrop {
        Backdrop::FlatLight => {
            let bg = [0.84_f32, 0.85_f32, 0.87_f32];
            for (c, &d) in color_buf.iter_mut().zip(depth_buf.iter()) {
                if !d.is_finite() {
                    *c = bg;
                }
            }
        }
        Backdrop::PerspectiveGround => {
            let Projection::Perspective {
                tan_half_fov_x,
                tan_half_fov_y,
                ..
            } = cam.proj
            else {
                return;
            };
            let sky_horizon = [0.80_f32, 0.82_f32, 0.85_f32];
            let sky_zenith = [0.68_f32, 0.72_f32, 0.78_f32];
            let ground_base = [0.70_f32, 0.70_f32, 0.69_f32];
            let grid_minor = [0.54_f32, 0.55_f32, 0.56_f32];
            let grid_major = [0.30_f32, 0.32_f32, 0.34_f32];

            let fade_start = (frame.radius * 2.2).max(2.0);
            let fade_end = fade_start + (frame.radius * 3.5).max(4.0);
            let pixel_angle = (2.0 * tan_half_fov_y) / hf;

            for py in py_start..py_end {
                let ndc_y = 1.0 - ((py as f64 + 0.5) / hf) * 2.0;
                let base_dir = cam.forward.add(cam.up.scale(ndc_y * tan_half_fov_y));
                let row_offset = ((py - py_start) as usize) * (ss_w as usize);

                for px in 0..ss_w {
                    let idx = row_offset + (px as usize);
                    if depth_buf[idx].is_finite() {
                        continue;
                    }
                    let ndc_x = ((px as f64 + 0.5) / wf) * 2.0 - 1.0;
                    let raw = base_dir.add(cam.right.scale(ndc_x * tan_half_fov_x));

                    if raw.y < -1e-5 && cam.eye.y > 0.0 {
                        let t_raw = -cam.eye.y / raw.y;
                        let hit_x = cam.eye.x + t_raw * raw.x;
                        let hit_z = cam.eye.z + t_raw * raw.z;

                        let dx = hit_x - cam.target.x;
                        let dz = hit_z - cam.target.z;
                        let dist = (dx * dx + dz * dz).sqrt();
                        let fade = smoothstep(fade_end, fade_start, dist);
                        if fade <= 1e-4 {
                            color_buf[idx] = sky_horizon;
                        } else {
                            let foot = t_raw * raw.length() * pixel_angle;
                            let minor_alpha = grid_line_coverage(hit_x, hit_z, 0.1, 0.0022, foot)
                                * (1.0 - smoothstep(0.03, 0.09, foot));
                            let major_alpha =
                                grid_line_coverage(hit_x, hit_z, 1.0, 0.0055, foot * 1.25)
                                    * (1.0 - smoothstep(0.25, 0.8, foot));
                            let mut g = lerp_rgb(ground_base, grid_minor, minor_alpha as f32);
                            g = lerp_rgb(g, grid_major, major_alpha as f32);
                            color_buf[idx] = lerp_rgb(sky_horizon, g, fade as f32);
                        }
                    } else {
                        let inv_len = 1.0 / raw.length();
                        let dir_y = (raw.y * inv_len).clamp(0.0, 1.0);
                        let sky_t = dir_y.sqrt() as f32;
                        color_buf[idx] = lerp_rgb(sky_horizon, sky_zenith, sky_t);
                    }
                }
            }
        }
        Backdrop::OrthoElevation | Backdrop::OrthoTop => {
            let Projection::Orthographic { half_w, half_h } = cam.proj else {
                return;
            };
            let bg_above = [0.80_f32, 0.81_f32, 0.83_f32];
            let bg_below = [0.71_f32, 0.71_f32, 0.70_f32];
            let grid_minor = [0.64_f32, 0.65_f32, 0.67_f32];
            let grid_major = [0.36_f32, 0.38_f32, 0.41_f32];
            let ground_line = [0.16_f32, 0.24_f32, 0.20_f32];
            let axis_line = [0.26_f32, 0.32_f32, 0.38_f32];

            let foot = (2.0 * half_h) / hf;
            let show_minor = 1.0 - smoothstep(0.03, 0.09, foot);
            let show_major = 1.0 - smoothstep(0.25, 0.8, foot);
            let is_elev = matches!(backdrop, Backdrop::OrthoElevation);

            let target_u = cam.target.dot(cam.right);
            let target_v = cam.target.dot(cam.up);

            for py in py_start..py_end {
                let ndc_y = 1.0 - ((py as f64 + 0.5) / hf) * 2.0;
                let v = target_v + ndc_y * half_h;
                let row_offset = ((py - py_start) as usize) * (ss_w as usize);

                let v_minor = line_1d_coverage(v, 0.1, 0.0020, foot) * show_minor;
                let v_major = line_1d_coverage(v, 1.0, 0.0050, foot * 1.2) * show_major;
                let ground_cov = if is_elev {
                    axis_1d_coverage(v, 0.0075, foot * 1.6)
                } else {
                    axis_1d_coverage(v, 0.0060, foot * 1.3)
                };
                let base_bg = if is_elev && v < 0.0 {
                    bg_below
                } else {
                    bg_above
                };

                for px in 0..ss_w {
                    let idx = row_offset + (px as usize);
                    if depth_buf[idx].is_finite() {
                        continue;
                    }
                    let ndc_x = ((px as f64 + 0.5) / wf) * 2.0 - 1.0;
                    let u = target_u + ndc_x * half_w;

                    let u_minor = line_1d_coverage(u, 0.1, 0.0020, foot) * show_minor;
                    let u_major = line_1d_coverage(u, 1.0, 0.0050, foot * 1.2) * show_major;
                    let minor_a = u_minor.max(v_minor);
                    let major_a = u_major.max(v_major);

                    let mut c = lerp_rgb(base_bg, grid_minor, minor_a as f32);
                    c = lerp_rgb(c, grid_major, major_a as f32);
                    if is_elev {
                        c = lerp_rgb(c, ground_line, ground_cov as f32);
                    } else {
                        let u_axis = axis_1d_coverage(u, 0.0060, foot * 1.3);
                        c = lerp_rgb(c, axis_line, ground_cov.max(u_axis) as f32);
                    }
                    color_buf[idx] = c;
                }
            }
        }
    }
}

pub(crate) fn blit_tile(
    sheet: &mut [u8],
    sheet_w: usize,
    tile: &RenderedImage,
    dst_x: usize,
    dst_y: usize,
) {
    let tw = tile.width as usize;
    let th = tile.height as usize;
    for y in 0..th {
        let src_start = y * tw * 3;
        let dst_start = ((dst_y + y) * sheet_w + dst_x) * 3;
        sheet[dst_start..dst_start + tw * 3]
            .copy_from_slice(&tile.rgb[src_start..src_start + tw * 3]);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rect_alpha(
    rgb: &mut [u8],
    img_w: usize,
    img_h: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    color: [u8; 3],
    alpha: f32,
) {
    let x1 = (x0 + w).min(img_w);
    let y1 = (y0 + h).min(img_h);
    let inv_a = 1.0 - alpha;
    for y in y0..y1 {
        let row = y * img_w;
        for x in x0..x1 {
            let idx = (row + x) * 3;
            rgb[idx] = (rgb[idx] as f32 * inv_a + color[0] as f32 * alpha).round() as u8;
            rgb[idx + 1] =
                (rgb[idx + 1] as f32 * inv_a + color[1] as f32 * alpha).round() as u8;
            rgb[idx + 2] =
                (rgb[idx + 2] as f32 * inv_a + color[2] as f32 * alpha).round() as u8;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_rect_fill(
    rgb: &mut [u8],
    img_w: usize,
    img_h: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    color: [u8; 3],
) {
    let x1 = (x0 + w).min(img_w);
    let y1 = (y0 + h).min(img_h);
    for y in y0..y1 {
        let row = y * img_w;
        for x in x0..x1 {
            let idx = (row + x) * 3;
            rgb[idx] = color[0];
            rgb[idx + 1] = color[1];
            rgb[idx + 2] = color[2];
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_rect_border(
    rgb: &mut [u8],
    img_w: usize,
    img_h: usize,
    x0: usize,
    y0: usize,
    w: usize,
    h: usize,
    color: [u8; 3],
) {
    if w == 0 || h == 0 {
        return;
    }
    let x1 = (x0 + w - 1).min(img_w - 1);
    let y1 = (y0 + h - 1).min(img_h - 1);
    for x in x0..=x1 {
        set_px(rgb, img_w, img_h, x, y0, color);
        set_px(rgb, img_w, img_h, x, y1, color);
    }
    for y in y0..=y1 {
        set_px(rgb, img_w, img_h, x0, y, color);
        set_px(rgb, img_w, img_h, x1, y, color);
    }
}

#[inline]
fn set_px(rgb: &mut [u8], img_w: usize, img_h: usize, x: usize, y: usize, color: [u8; 3]) {
    if x < img_w && y < img_h {
        let idx = (y * img_w + x) * 3;
        rgb[idx] = color[0];
        rgb[idx + 1] = color[1];
        rgb[idx + 2] = color[2];
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_text(
    rgb: &mut [u8],
    img_w: usize,
    img_h: usize,
    x0: usize,
    y0: usize,
    text: &str,
    scale: usize,
    color: [u8; 3],
) {
    let mut cx = x0;
    for ch in text.chars() {
        let glyph = BASIC_FONTS.get(ch).or_else(|| BASIC_FONTS.get('?'));
        if let Some(rows) = glyph {
            for (gy, &bits) in rows.iter().enumerate() {
                for gx in 0..8 {
                    if (bits >> gx) & 1 != 0 {
                        for sy in 0..scale {
                            for sx in 0..scale {
                                set_px(
                                    rgb,
                                    img_w,
                                    img_h,
                                    cx + gx * scale + sx,
                                    y0 + gy * scale + sy,
                                    color,
                                );
                            }
                        }
                    }
                }
            }
        }
        cx += 8 * scale;
    }
}

fn draw_tile_label(
    rgb: &mut [u8],
    sheet_w: usize,
    sheet_h: usize,
    tile_x: usize,
    tile_y: usize,
    label: &str,
) -> usize {
    draw_tile_label_scaled(rgb, sheet_w, sheet_h, tile_x, tile_y, label, 2)
}

pub(crate) fn draw_tile_label_scaled(
    rgb: &mut [u8],
    sheet_w: usize,
    sheet_h: usize,
    tile_x: usize,
    tile_y: usize,
    label: &str,
    scale: usize,
) -> usize {
    let pad_x = 4 * scale;
    let pad_y = 3 * scale;
    let text_w = label.chars().count() * 8 * scale;
    let text_h = 8 * scale;
    let bx = tile_x + 8;
    let by = tile_y + 8;
    let bw = text_w + pad_x * 2;
    let bh = text_h + pad_y * 2;

    draw_rect_alpha(rgb, sheet_w, sheet_h, bx, by, bw, bh, [252, 252, 254], 0.86);
    draw_rect_border(rgb, sheet_w, sheet_h, bx, by, bw, bh, [155, 162, 172]);
    draw_text(
        rgb,
        sheet_w,
        sheet_h,
        bx + pad_x,
        by + pad_y,
        label,
        scale,
        [24, 28, 34],
    );
    bh
}

impl Renderer for SoftwareRenderer {
    fn render(&self, scene: &SceneMesh, config: &RenderConfig) -> Result<RenderedImage, String> {
        let has_tex = scene.meshes.iter().any(|m| !m.textures.is_empty());
        let atlas = if has_tex {
            Some(TextureAtlas::bake_for_scene(scene)?.0)
        } else {
            None
        };
        let frame = SceneFrame::from_scene(scene, config.fov_y_deg, config.margin_factor);
        let aspect = config.width as f64 / config.height as f64;
        let cam = Camera::perspective(frame, config.azimuth_deg, config.elevation_deg, aspect);
        Ok(render_view(
            scene,
            atlas.as_ref(),
            frame,
            &cam,
            config.width,
            config.height,
            config.supersample,
            Backdrop::PerspectiveGround,
            ShadeMode::Material,
            None,
            None,
        ))
    }

    fn render_mode(
        &self,
        scene: &SceneMesh,
        moved_scene: Option<&SceneMesh>,
        mode: RenderMode,
    ) -> Result<SheetRenderOutput, String> {
        self.render_mode_with_far_and_beside(scene, moved_scene, None, None, mode, None)
    }
}

/// Blit a small image into a larger buffer using crisp nearest-neighbour (hard pixel) scaling.
#[allow(clippy::too_many_arguments)]
fn blit_nearest(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    src: &RenderedImage,
    dst_x: usize,
    dst_y: usize,
    out_w: usize,
    out_h: usize,
) {
    let sw = src.width as usize;
    let sh = src.height as usize;
    if sw == 0 || sh == 0 || out_w == 0 || out_h == 0 {
        return;
    }
    for y in 0..out_h {
        let sy = (y * sh) / out_h;
        let dy = dst_y + y;
        if dy >= dst_h {
            break;
        }
        for x in 0..out_w {
            let sx = (x * sw) / out_w;
            let dx = dst_x + x;
            if dx >= dst_w {
                break;
            }
            let sidx = (sy * sw + sx) * 3;
            let didx = (dy * dst_w + dx) * 3;
            dst[didx] = src.rgb[sidx];
            dst[didx + 1] = src.rgb[sidx + 1];
            dst[didx + 2] = src.rgb[sidx + 2];
        }
    }
}

fn silhouette_iou_and_color_diff(
    near_rgb: &[u8],
    near_mask: &[bool],
    far_rgb: &[u8],
    far_mask: &[bool],
) -> (f64, f64) {
    let mut inter = 0_usize;
    let mut uni = 0_usize;
    let mut nr = 0.0_f64;
    let mut ng = 0.0_f64;
    let mut nb = 0.0_f64;
    let mut nc = 0_usize;
    let mut fr = 0.0_f64;
    let mut fg = 0.0_f64;
    let mut fb = 0.0_f64;
    let mut fc = 0_usize;

    for i in 0..near_mask.len() {
        let nm = near_mask[i];
        let fm = far_mask[i];
        if nm && fm {
            inter += 1;
        }
        if nm || fm {
            uni += 1;
        }
        if nm {
            let idx = i * 3;
            nr += near_rgb[idx] as f64 / 255.0;
            ng += near_rgb[idx + 1] as f64 / 255.0;
            nb += near_rgb[idx + 2] as f64 / 255.0;
            nc += 1;
        }
        if fm {
            let idx = i * 3;
            fr += far_rgb[idx] as f64 / 255.0;
            fg += far_rgb[idx + 1] as f64 / 255.0;
            fb += far_rgb[idx + 2] as f64 / 255.0;
            fc += 1;
        }
    }

    let iou = if uni == 0 {
        1.0
    } else {
        inter as f64 / uni as f64
    };
    let colour_diff = if nc == 0 || fc == 0 {
        1.0
    } else {
        let dr = nr / nc as f64 - fr / fc as f64;
        let dg = ng / nc as f64 - fg / fc as f64;
        let db = nb / nc as f64 - fb / fc as f64;
        ((dr * dr + dg * dg + db * db) / 3.0).sqrt()
    };
    (iou, colour_diff)
}

/// Compute low-resolution orthographic silhouette IoU and average silhouette colour difference
/// between the near and far forms from front and left.
pub fn compute_far_metrics(near_scene: &SceneMesh, far_scene: &SceneMesh) -> FarMetrics {
    compute_far_metrics_with_atlas(near_scene, far_scene, None)
}

pub fn compute_far_metrics_with_atlas(
    near_scene: &SceneMesh,
    far_scene: &SceneMesh,
    atlas: Option<&TextureAtlas>,
) -> FarMetrics {
    const RES: u32 = 64;
    let frame = SceneFrame::from_scenes(near_scene, Some(far_scene), 30.0, 1.12);
    let cam_front = Camera::ortho_front(frame);
    let cam_left = Camera::ortho_left(frame);

    let mut nf_mask = Vec::new();
    let nf_img = render_view_with_mask(
        near_scene,
        atlas,
        frame,
        &cam_front,
        RES,
        RES,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut nf_mask),
    );
    let mut ff_mask = Vec::new();
    let ff_img = render_view_with_mask(
        far_scene,
        atlas,
        frame,
        &cam_front,
        RES,
        RES,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut ff_mask),
    );

    let mut nl_mask = Vec::new();
    let nl_img = render_view_with_mask(
        near_scene,
        atlas,
        frame,
        &cam_left,
        RES,
        RES,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut nl_mask),
    );
    let mut fl_mask = Vec::new();
    let fl_img = render_view_with_mask(
        far_scene,
        atlas,
        frame,
        &cam_left,
        RES,
        RES,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut fl_mask),
    );

    let (front_iou, front_colour_diff) =
        silhouette_iou_and_color_diff(&nf_img.rgb, &nf_mask, &ff_img.rgb, &ff_mask);
    let (left_iou, left_colour_diff) =
        silhouette_iou_and_color_diff(&nl_img.rgb, &nl_mask, &fl_img.rgb, &fl_mask);

    FarMetrics {
        front_iou,
        left_iou,
        front_colour_diff,
        left_colour_diff,
    }
}

fn build_silhouette_overlay_img(
    near_mask: &[bool],
    far_mask: &[bool],
    res: u32,
) -> RenderedImage {
    let n = (res as usize) * (res as usize);
    let mut rgb = vec![0_u8; n * 3];
    for i in 0..n {
        let c = match (near_mask[i], far_mask[i]) {
            (true, true) => [48, 152, 118],  // overlap: teal-green
            (true, false) => [54, 112, 208], // near only: blue
            (false, true) => [228, 120, 38], // far only: orange
            (false, false) => [236, 238, 242],
        };
        let idx = i * 3;
        rgb[idx] = c[0];
        rgb[idx + 1] = c[1];
        rgb[idx + 2] = c[2];
    }
    RenderedImage {
        width: res,
        height: res,
        rgb,
    }
}

/// Render the two 512x512 tiles for the sheet's `far` column:
/// - Row 0 (`far`): near & far side-by-side at ~60 m apparent resolution, enlarged with hard pixels.
/// - Row 1 (`far: outline`): front & left overlaid silhouettes with IoU scores and legend.
pub(crate) fn render_far_column_tiles(
    near_scene: &SceneMesh,
    far_scene: &SceneMesh,
    atlas: Option<&TextureAtlas>,
    metrics: FarMetrics,
    tile: u32,
) -> (RenderedImage, RenderedImage) {
    let far_frame = SceneFrame::from_scenes(near_scene, Some(far_scene), 30.0, 1.12);
    // Apparent resolution at ~60 m in a 1080p 50 deg vertical FOV viewport:
    // ~19.3 px per metre of frame height (`2 * ortho_half_extent`).
    let low_res = (19.3 * 2.0 * far_frame.ortho_half_extent)
        .round()
        .clamp(16.0, 96.0) as u32;

    let cam_34 = Camera::perspective(far_frame, 35.0, 30.0, 1.0);
    let near_small = render_view(
        near_scene,
        atlas,
        far_frame,
        &cam_34,
        low_res,
        low_res,
        1,
        Backdrop::PerspectiveGround,
        ShadeMode::Material,
        None,
        None,
    );
    let far_small = render_view(
        far_scene,
        atlas,
        far_frame,
        &cam_34,
        low_res,
        low_res,
        1,
        Backdrop::PerspectiveGround,
        ShadeMode::Material,
        None,
        None,
    );

    let ts = tile as usize;
    let mut top_rgb = vec![0_u8; ts * ts * 3];
    draw_rect_alpha(&mut top_rgb, ts, ts, 0, 0, ts, ts, [238, 240, 244], 1.0);
    let box_sz = (ts * 45) / 100;
    let gap = (ts - box_sz * 2) / 3;
    let y0 = (ts - box_sz) / 2 + 6;
    let lx = gap;
    let rx = gap * 2 + box_sz;

    blit_nearest(&mut top_rgb, ts, ts, &near_small, lx, y0, box_sz, box_sz);
    blit_nearest(&mut top_rgb, ts, ts, &far_small, rx, y0, box_sz, box_sz);
    draw_rect_border(&mut top_rgb, ts, ts, lx, y0, box_sz, box_sz, [150, 156, 166]);
    draw_rect_border(&mut top_rgb, ts, ts, rx, y0, box_sz, box_sz, [150, 156, 166]);

    let cap_scale = if tile >= 900 { 2 } else { 1 };
    let cap_y = y0 + box_sz + 8 * cap_scale;
    let near_cap = format!("near ({low_res}px @ 60m)");
    let far_cap = format!("far ({low_res}px @ 60m)");
    draw_text(&mut top_rgb, ts, ts, lx + 4, cap_y, &near_cap, cap_scale, [36, 40, 48]);
    draw_text(&mut top_rgb, ts, ts, rx + 4, cap_y, &far_cap, cap_scale, [36, 40, 48]);

    let top_tile = RenderedImage {
        width: tile,
        height: tile,
        rgb: top_rgb,
    };

    // Row 1: front & left silhouette overlays
    const SIL_RES: u32 = 64;
    let cam_front = Camera::ortho_front(far_frame);
    let cam_left = Camera::ortho_left(far_frame);
    let mut nf_mask = Vec::new();
    let _ = render_view_with_mask(
        near_scene,
        None,
        far_frame,
        &cam_front,
        SIL_RES,
        SIL_RES,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut nf_mask),
    );
    let mut ff_mask = Vec::new();
    let _ = render_view_with_mask(
        far_scene,
        None,
        far_frame,
        &cam_front,
        SIL_RES,
        SIL_RES,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut ff_mask),
    );
    let mut nl_mask = Vec::new();
    let _ = render_view_with_mask(
        near_scene,
        None,
        far_frame,
        &cam_left,
        SIL_RES,
        SIL_RES,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut nl_mask),
    );
    let mut fl_mask = Vec::new();
    let _ = render_view_with_mask(
        far_scene,
        None,
        far_frame,
        &cam_left,
        SIL_RES,
        SIL_RES,
        1,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        Some(&mut fl_mask),
    );

    let ov_front = build_silhouette_overlay_img(&nf_mask, &ff_mask, SIL_RES);
    let ov_left = build_silhouette_overlay_img(&nl_mask, &fl_mask, SIL_RES);

    let mut bot_rgb = vec![0_u8; ts * ts * 3];
    draw_rect_alpha(&mut bot_rgb, ts, ts, 0, 0, ts, ts, [244, 245, 248], 1.0);
    blit_nearest(&mut bot_rgb, ts, ts, &ov_front, lx, y0, box_sz, box_sz);
    blit_nearest(&mut bot_rgb, ts, ts, &ov_left, rx, y0, box_sz, box_sz);
    draw_rect_border(&mut bot_rgb, ts, ts, lx, y0, box_sz, box_sz, [150, 156, 166]);
    draw_rect_border(&mut bot_rgb, ts, ts, rx, y0, box_sz, box_sz, [150, 156, 166]);

    let f_cap = format!("front IoU {:.2}", metrics.front_iou);
    let l_cap = format!("left IoU {:.2}", metrics.left_iou);
    draw_text(&mut bot_rgb, ts, ts, lx + 4, cap_y, &f_cap, cap_scale, [36, 40, 48]);
    draw_text(&mut bot_rgb, ts, ts, rx + 4, cap_y, &l_cap, cap_scale, [36, 40, 48]);

    // Compact legend at the bottom of the outline tile
    let leg_y = ts.saturating_sub(24 * cap_scale);
    let sw = 10 * cap_scale;
    let items: [([u8; 3], &str); 3] = [
        ([48, 152, 118], "both"),
        ([54, 112, 208], "near only"),
        ([228, 120, 38], "far only"),
    ];
    let mut cx = lx;
    for (col, txt) in items {
        draw_rect_alpha(&mut bot_rgb, ts, ts, cx, leg_y, sw, sw, col, 1.0);
        draw_rect_border(&mut bot_rgb, ts, ts, cx, leg_y, sw, sw, [50, 54, 60]);
        draw_text(
            &mut bot_rgb,
            ts,
            ts,
            cx + sw + 4 * cap_scale,
            leg_y + cap_scale,
            txt,
            cap_scale,
            [36, 40, 48],
        );
        cx += sw + (txt.len() * 8 + 14) * cap_scale;
    }

    let bot_tile = RenderedImage {
        width: tile,
        height: tile,
        rgb: bot_rgb,
    };
    (top_tile, bot_tile)
}

/// Render a 1024x1024 standalone `far` tile (top half: ~60m hard-pixel near vs far;
/// bottom half: front & left silhouette overlays).
fn render_far_single_tile(
    near_scene: &SceneMesh,
    far_scene: &SceneMesh,
    atlas: Option<&TextureAtlas>,
    metrics: FarMetrics,
) -> RenderedImage {
    const FULL: u32 = 1024;
    let fw = FULL as usize;
    let mut rgb = vec![0_u8; fw * fw * 3];
    let far_frame = SceneFrame::from_scenes(near_scene, Some(far_scene), 30.0, 1.12);
    let low_res = (19.3 * 2.0 * far_frame.ortho_half_extent)
        .round()
        .clamp(16.0, 96.0) as u32;
    let cam_34 = Camera::perspective(far_frame, 35.0, 30.0, 1.0);
    let near_small = render_view(
        near_scene,
        atlas,
        far_frame,
        &cam_34,
        low_res,
        low_res,
        1,
        Backdrop::PerspectiveGround,
        ShadeMode::Material,
        None,
        None,
    );
    let far_small = render_view(
        far_scene,
        atlas,
        far_frame,
        &cam_34,
        low_res,
        low_res,
        1,
        Backdrop::PerspectiveGround,
        ShadeMode::Material,
        None,
        None,
    );

    const SIL_RES: u32 = 64;
    let cam_front = Camera::ortho_front(far_frame);
    let cam_left = Camera::ortho_left(far_frame);
    let mut nf_mask = Vec::new();
    let _ = render_view_with_mask(near_scene, None, far_frame, &cam_front, SIL_RES, SIL_RES, 1, Backdrop::FlatLight, ShadeMode::Material, None, None, Some(&mut nf_mask));
    let mut ff_mask = Vec::new();
    let _ = render_view_with_mask(far_scene, None, far_frame, &cam_front, SIL_RES, SIL_RES, 1, Backdrop::FlatLight, ShadeMode::Material, None, None, Some(&mut ff_mask));
    let mut nl_mask = Vec::new();
    let _ = render_view_with_mask(near_scene, None, far_frame, &cam_left, SIL_RES, SIL_RES, 1, Backdrop::FlatLight, ShadeMode::Material, None, None, Some(&mut nl_mask));
    let mut fl_mask = Vec::new();
    let _ = render_view_with_mask(far_scene, None, far_frame, &cam_left, SIL_RES, SIL_RES, 1, Backdrop::FlatLight, ShadeMode::Material, None, None, Some(&mut fl_mask));
    let ov_front = build_silhouette_overlay_img(&nf_mask, &ff_mask, SIL_RES);
    let ov_left = build_silhouette_overlay_img(&nl_mask, &fl_mask, SIL_RES);

    draw_rect_alpha(&mut rgb, fw, fw, 0, 0, fw, fw, [240, 242, 246], 1.0);
    let box_sz = 400_usize;
    let gap = (fw - box_sz * 2) / 3;
    let lx = gap;
    let rx = gap * 2 + box_sz;
    let y_top = 64_usize;
    let y_bot = 552_usize;

    blit_nearest(&mut rgb, fw, fw, &near_small, lx, y_top, box_sz, box_sz);
    blit_nearest(&mut rgb, fw, fw, &far_small, rx, y_top, box_sz, box_sz);
    draw_rect_border(&mut rgb, fw, fw, lx, y_top, box_sz, box_sz, [150, 156, 166]);
    draw_rect_border(&mut rgb, fw, fw, rx, y_top, box_sz, box_sz, [150, 156, 166]);
    draw_text(&mut rgb, fw, fw, lx + 4, y_top + box_sz + 12, &format!("near ({low_res}px @ 60m)"), 2, [36, 40, 48]);
    draw_text(&mut rgb, fw, fw, rx + 4, y_top + box_sz + 12, &format!("far ({low_res}px @ 60m)"), 2, [36, 40, 48]);

    blit_nearest(&mut rgb, fw, fw, &ov_front, lx, y_bot, box_sz, box_sz);
    blit_nearest(&mut rgb, fw, fw, &ov_left, rx, y_bot, box_sz, box_sz);
    draw_rect_border(&mut rgb, fw, fw, lx, y_bot, box_sz, box_sz, [150, 156, 166]);
    draw_rect_border(&mut rgb, fw, fw, rx, y_bot, box_sz, box_sz, [150, 156, 166]);
    draw_text(&mut rgb, fw, fw, lx + 4, y_bot + box_sz + 12, &format!("front IoU {:.2}", metrics.front_iou), 2, [36, 40, 48]);
    draw_text(&mut rgb, fw, fw, rx + 4, y_bot + box_sz + 12, &format!("left IoU {:.2}", metrics.left_iou), 2, [36, 40, 48]);

    draw_tile_label_scaled(&mut rgb, fw, fw, 0, 0, "far", 3);
    RenderedImage {
        width: FULL,
        height: FULL,
        rgb,
    }
}

/// Render a multi-seed lineup image: each seed's front orthographic view side by side
/// on one shared `y = 0` ground line, at one shared scale, with a 1 m grid and `"seed N"` below each.
pub fn render_lineup(items: &[(i64, &SceneMesh)]) -> Result<RenderedImage, String> {
    render_lineup_with_view(items, LineupView::Front)
}

/// Render a labelled lineup image for seeds or forms using the default view
/// (`front left` for tiled forms lineups, `front` otherwise).
pub fn render_labeled_lineup(
    items: &[(String, &SceneMesh)],
    tiled_flank: Option<(&SceneMesh, f64)>,
) -> Result<RenderedImage, String> {
    let default_view = if tiled_flank.is_some() {
        LineupView::FrontLeft
    } else {
        LineupView::Front
    };
    render_labeled_lineup_with_view(items, tiled_flank, default_view)
}

/// Render a labelled lineup image for seeds or forms from a chosen `LineupView`
/// (`front`, `front left`, or `top`), optionally showing 3-copy tiled strips when
/// `tiled_flank` is `Some((flank_scene, tile_len))`.
pub fn render_labeled_lineup_with_view(
    items: &[(String, &SceneMesh)],
    tiled_flank: Option<(&SceneMesh, f64)>,
    view: LineupView,
) -> Result<RenderedImage, String> {
    if items.is_empty() {
        return Err("render_lineup: at least one scene is required".to_string());
    }

    // Bake one shared texture atlas across every scene in the lineup (deduplicating across forms/seeds).
    let mut all_scenes: Vec<&SceneMesh> = items.iter().map(|(_, s)| *s).collect();
    if let Some((flank, _)) = tiled_flank {
        all_scenes.push(flank);
    }
    let (atlas, _) = TextureAtlas::bake_for_scenes(&all_scenes)?;
    let atlas_opt = if atlas.is_empty() { None } else { Some(&atlas) };

    // When `tiled_flank` is supplied, construct owned 3-copy tiled scenes `[flank @ -tile, form @ 0, flank @ +tile]`.
    let owned_tiled: Option<Vec<(String, SceneMesh)>> = tiled_flank.map(|(flank_scene, tile_len)| {
        items
            .iter()
            .map(|(label, sc)| (label.clone(), build_tiled_scene(sc, flank_scene, tile_len)))
            .collect()
    });
    let effective_items: Vec<(String, &SceneMesh)> = match owned_tiled.as_ref() {
        Some(ts) => ts.iter().map(|(l, s)| (l.clone(), s)).collect(),
        None => items.to_vec(),
    };

    // Tiled FrontLeft uses tight bounding-sphere framing across the 3-copy scenes (matching Slice 7).
    if owned_tiled.is_some() && view == LineupView::FrontLeft {
        let mut combined_bounds = effective_items[0].1.bounds;
        for (_, ts) in &effective_items[1..] {
            combined_bounds = combined_bounds.union(ts.bounds);
        }
        let target = combined_bounds.center();
        let mut radius_sq = 0.0_f64;
        for (_, ts) in &effective_items {
            for m in &ts.meshes {
                for tri in &m.triangles {
                    for v in &tri.v {
                        let d2 = v.sub(target).length_sq();
                        if d2 > radius_sq {
                            radius_sq = d2;
                        }
                    }
                }
            }
        }
        let radius = radius_sq.sqrt().max(0.05);
        let half_fov = (30.0_f64 * 0.5).to_radians();
        let tan_half_fov = half_fov.tan();
        let distance = (radius / half_fov.sin()) * 1.12;
        let shared_frame = SceneFrame {
            target,
            radius,
            distance,
            tan_half_fov,
            ortho_half_extent: distance * tan_half_fov,
        };
        let cell_w: u32 = 512;
        let cell_h: u32 = 512;
        let cam_34 = Camera::perspective(shared_frame, 35.0, 30.0, 1.0);

        let rendered_cells: Vec<(String, RenderedImage)> = std::thread::scope(|s| {
            let handles: Vec<_> = effective_items
                .iter()
                .map(|(label, ts)| {
                    let lbl = label.clone();
                    let sc = *ts;
                    s.spawn(move || {
                        let img = render_view(
                            sc,
                            atlas_opt,
                            shared_frame,
                            &cam_34,
                            cell_w,
                            cell_h,
                            2,
                            Backdrop::PerspectiveGround,
                            ShadeMode::Material,
                            None,
                            None,
                        );
                        (lbl, img)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        return Ok(compose_lineup_strip(&rendered_cells, cell_w, cell_h));
    }

    let mut min_y = 0.0_f64;
    let mut max_y = 0.25_f64;
    let mut max_w = 0.25_f64;
    let mut max_d = 0.25_f64;
    for (_, scene) in &effective_items {
        let b = scene.bounds;
        let (w, _, d) = b.size();
        if b.min.y < min_y {
            min_y = b.min.y;
        }
        if b.max.y > max_y {
            max_y = b.max.y;
        }
        if w > max_w {
            max_w = w;
        }
        if d > max_d {
            max_d = d;
        }
    }

    let (cell_w, cell_h, rendered_cells): (u32, u32, Vec<(String, RenderedImage)>) = match view {
        LineupView::Front => {
            let span_y = (max_y - min_y).max(0.25);
            let pad_bottom = (span_y * 0.14).max(0.10);
            let pad_top = (span_y * 0.14).max(0.10);
            let view_min_y = min_y - pad_bottom;
            let view_max_y = max_y + pad_top;
            let desired_h = (view_max_y - view_min_y).max(0.25);
            let desired_w = (max_w * 1.24).max(0.25);

            let (cw, ch): (u32, u32) = if desired_w <= desired_h {
                let ch = 512_u32;
                let cw = ((desired_w / desired_h) * (ch as f64))
                    .round()
                    .clamp(280.0, 512.0) as u32;
                (cw, ch)
            } else {
                let cw = 512_u32;
                let ch = ((desired_h / desired_w) * (cw as f64))
                    .round()
                    .clamp(280.0, 512.0) as u32;
                (cw, ch)
            };

            let mpp = (desired_w / cw as f64).max(desired_h / ch as f64);
            let half_w = 0.5 * mpp * (cw as f64);
            let half_h = 0.5 * mpp * (ch as f64);
            let target_y = view_min_y + half_h;

            let cam_dist = (max_d + max_w + span_y) * 2.0 + 4.0;
            let shared_frame = SceneFrame {
                target: Vec3::new(0.0, target_y, 0.0),
                radius: half_h.max(half_w),
                distance: cam_dist,
                tan_half_fov: 0.2679,
                ortho_half_extent: half_h,
            };

            let cells = std::thread::scope(|s| {
                let handles: Vec<_> = effective_items
                    .iter()
                    .map(|(label, scene)| {
                        let lbl = label.clone();
                        let sc = *scene;
                        s.spawn(move || {
                            let cx = (sc.bounds.min.x + sc.bounds.max.x) * 0.5;
                            let cz = (sc.bounds.min.z + sc.bounds.max.z) * 0.5;
                            let target = Vec3::new(cx, target_y, cz);
                            let forward = Vec3::new(0.0, 0.0, -1.0);
                            let cam = Camera {
                                eye: target.sub(forward.scale(cam_dist)),
                                target,
                                forward,
                                right: Vec3::new(1.0, 0.0, 0.0),
                                up: Vec3::new(0.0, 1.0, 0.0),
                                proj: Projection::Orthographic { half_w, half_h },
                            };
                            let img = render_view(
                                sc,
                                atlas_opt,
                                shared_frame,
                                &cam,
                                cw,
                                ch,
                                2,
                                Backdrop::OrthoElevation,
                                ShadeMode::Material,
                                None,
                                None,
                            );
                            (lbl, img)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            (cw, ch, cells)
        }
        LineupView::Top => {
            let desired_w = (max_w * 1.24).max(0.25);
            let desired_h = (max_d * 1.24).max(0.25);
            let (cw, ch): (u32, u32) = if desired_w <= desired_h {
                let ch = 512_u32;
                let cw = ((desired_w / desired_h) * (ch as f64))
                    .round()
                    .clamp(280.0, 512.0) as u32;
                (cw, ch)
            } else {
                let cw = 512_u32;
                let ch = ((desired_h / desired_w) * (cw as f64))
                    .round()
                    .clamp(280.0, 512.0) as u32;
                (cw, ch)
            };
            let mpp = (desired_w / cw as f64).max(desired_h / ch as f64);
            let half_w = 0.5 * mpp * (cw as f64);
            let half_h = 0.5 * mpp * (ch as f64);
            let span_y = (max_y - min_y).max(0.25);
            let cam_dist = (max_d + max_w + span_y) * 2.0 + 4.0;
            let mid_y = (min_y + max_y) * 0.5;
            let shared_frame = SceneFrame {
                target: Vec3::new(0.0, mid_y, 0.0),
                radius: half_h.max(half_w),
                distance: cam_dist,
                tan_half_fov: 0.2679,
                ortho_half_extent: half_h,
            };
            let cells = std::thread::scope(|s| {
                let handles: Vec<_> = effective_items
                    .iter()
                    .map(|(label, scene)| {
                        let lbl = label.clone();
                        let sc = *scene;
                        s.spawn(move || {
                            let cx = (sc.bounds.min.x + sc.bounds.max.x) * 0.5;
                            let cz = (sc.bounds.min.z + sc.bounds.max.z) * 0.5;
                            let target = Vec3::new(cx, mid_y, cz);
                            let forward = Vec3::new(0.0, -1.0, 0.0);
                            let cam = Camera {
                                eye: target.sub(forward.scale(cam_dist)),
                                target,
                                forward,
                                right: Vec3::new(1.0, 0.0, 0.0),
                                up: Vec3::new(0.0, 0.0, -1.0),
                                proj: Projection::Orthographic { half_w, half_h },
                            };
                            let img = render_view(
                                sc,
                                atlas_opt,
                                shared_frame,
                                &cam,
                                cw,
                                ch,
                                2,
                                Backdrop::OrthoTop,
                                ShadeMode::Material,
                                None,
                                None,
                            );
                            (lbl, img)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            (cw, ch, cells)
        }
        LineupView::FrontLeft => {
            let cw = 512_u32;
            let ch = 512_u32;
            let target_y = (min_y + max_y) * 0.5;
            let half_y = ((max_y - min_y) * 0.5).max(0.125);
            let radius = ((max_w * 0.5).powi(2) + half_y.powi(2) + (max_d * 0.5).powi(2))
                .sqrt()
                .max(0.15);
            let tan_half_fov = (30.0_f64.to_radians() * 0.5).tan();
            let distance = (radius * 1.12) / tan_half_fov;
            let ortho_half_extent = distance * tan_half_fov;
            let cells = std::thread::scope(|s| {
                let handles: Vec<_> = effective_items
                    .iter()
                    .map(|(label, scene)| {
                        let lbl = label.clone();
                        let sc = *scene;
                        s.spawn(move || {
                            let cx = (sc.bounds.min.x + sc.bounds.max.x) * 0.5;
                            let cz = (sc.bounds.min.z + sc.bounds.max.z) * 0.5;
                            let var_frame = SceneFrame {
                                target: Vec3::new(cx, target_y, cz),
                                radius,
                                distance,
                                tan_half_fov,
                                ortho_half_extent,
                            };
                            let cam = Camera::perspective(var_frame, 35.0, 30.0, 1.0);
                            let img = render_view(
                                sc,
                                atlas_opt,
                                var_frame,
                                &cam,
                                cw,
                                ch,
                                2,
                                Backdrop::PerspectiveGround,
                                ShadeMode::Material,
                                None,
                                None,
                            );
                            (lbl, img)
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            (cw, ch, cells)
        }
    };

    Ok(compose_lineup_strip(&rendered_cells, cell_w, cell_h))
}

pub(crate) fn compose_lineup_strip(
    rendered_cells: &[(String, RenderedImage)],
    cell_w: u32,
    cell_h: u32,
) -> RenderedImage {
    let footer_h: usize = 44;
    let cw = cell_w as usize;
    let ch = cell_h as usize;
    let total_w = cw * rendered_cells.len();
    let total_h = ch + footer_h;
    let mut rgb = vec![0_u8; total_w * total_h * 3];

    draw_rect_alpha(&mut rgb, total_w, total_h, 0, ch, total_w, footer_h, [246, 247, 250], 1.0);

    for (idx, (label, cell_img)) in rendered_cells.iter().enumerate() {
        let x0 = idx * cw;
        blit_tile(&mut rgb, total_w, cell_img, x0, 0);
        if idx > 0 {
            for y in 0..total_h {
                set_px(&mut rgb, total_w, total_h, x0, y, [176, 182, 190]);
            }
        }
        let scale = 2_usize;
        let text_w = label.chars().count() * 8 * scale;
        let tx = x0 + cw.saturating_sub(text_w) / 2;
        let ty = ch + (footer_h.saturating_sub(8 * scale)) / 2;
        draw_text(&mut rgb, total_w, total_h, tx, ty, label, scale, [24, 28, 34]);
    }

    for x in 0..total_w {
        set_px(&mut rgb, total_w, total_h, x, ch, [176, 182, 190]);
    }

    RenderedImage {
        width: total_w as u32,
        height: total_h as u32,
        rgb,
    }
}

/// View angle for multi-seed (`--seeds`) and multi-form (`FORMS`) lineups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineupView {
    #[default]
    Front,
    FrontLeft,
    Top,
}

impl LineupView {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let norm: String = raw
            .trim()
            .to_ascii_lowercase()
            .replace('_', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        match norm.as_str() {
            "front" => Ok(Self::Front),
            "front left" => Ok(Self::FrontLeft),
            "top" => Ok(Self::Top),
            _ => Err(format!(
                "lineup_view: invalid view {raw:?}; valid views are 'front', 'front left', or 'top'"
            )),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Front => "front",
            Self::FrontLeft => "front left",
            Self::Top => "top",
        }
    }
}

/// Render a posed or rest scene from an explicit perspective camera (`eye -> target`, `fov_y_deg`)
/// at `(width, height)` with 2x supersampling and key light (used for dialogue-size portraits).
pub fn render_portrait_png(
    scene: &SceneMesh,
    eye: Vec3,
    target: Vec3,
    fov_y_deg: f64,
    width: u32,
    height: u32,
    neutral: bool,
) -> Result<Vec<u8>, String> {
    let w = width.clamp(64, 2048);
    let h = height.clamp(64, 2048);
    let dist = target.sub(eye).length().max(0.05);
    let forward = target.sub(eye).normalize();
    let world_up = Vec3::new(0.0, 1.0, 0.0);
    let right = forward.cross(world_up).normalize();
    let up = right.cross(forward).normalize();
    let tan_half_fov_y = (fov_y_deg.clamp(10.0, 110.0) * 0.5).to_radians().tan();
    let aspect = (w as f64) / (h as f64);
    let near = (dist * 0.01).clamp(1e-4, 0.05);
    let cam = Camera {
        eye,
        target,
        forward,
        right,
        up,
        proj: Projection::Perspective {
            tan_half_fov_x: tan_half_fov_y * aspect,
            tan_half_fov_y,
            near,
        },
    };
    let frame = SceneFrame {
        target,
        radius: dist * tan_half_fov_y,
        distance: dist,
        tan_half_fov: tan_half_fov_y,
        ortho_half_extent: dist * tan_half_fov_y,
    };
    let owned_neutral;
    let render_sc = if neutral {
        owned_neutral = crate::neutral::build_neutral_render_scene(scene);
        &owned_neutral
    } else {
        scene
    };
    let img = render_view_with_mask(
        render_sc,
        None,
        frame,
        &cam,
        w,
        h,
        2,
        Backdrop::FlatLight,
        ShadeMode::Material,
        None,
        None,
        None,
    );
    img.encode_png()
}

/// Render a multi-seed lineup image using the chosen view (`front`, `front left`, or `top`)
/// at one shared scale across all variants with `"seed N"` below each.
pub fn render_lineup_with_view(
    items: &[(i64, &SceneMesh)],
    view: LineupView,
) -> Result<RenderedImage, String> {
    let labeled: Vec<(String, &SceneMesh)> = items
        .iter()
        .map(|&(seed, sc)| (format!("seed {seed}"), sc))
        .collect();
    render_labeled_lineup_with_view(&labeled, None, view)
}

/// Render multi-seed variants side by side, optionally prepending a `--beside` reference image.
pub fn render_lineup_with_beside(
    variants: &[(i64, &SceneMesh)],
    beside: Option<&BesideConfig>,
) -> Result<RenderedImage, String> {
    render_lineup_with_view_and_beside(variants, LineupView::Front, beside)
}

/// Render multi-seed variants side by side with a chosen `LineupView` and optional `--beside` image.
pub fn render_lineup_with_view_and_beside(
    variants: &[(i64, &SceneMesh)],
    view: LineupView,
    beside: Option<&BesideConfig>,
) -> Result<RenderedImage, String> {
    let lineup = render_lineup_with_view(variants, view)?;
    Ok(match beside {
        Some(b) => b.prepend_beside(&lineup),
        None => lineup,
    })
}

impl SoftwareRenderer {
    pub fn render_mode_with_beside(
        &self,
        scene: &SceneMesh,
        moved_scene: Option<&SceneMesh>,
        mode: RenderMode,
        beside: Option<&BesideConfig>,
    ) -> Result<SheetRenderOutput, String> {
        self.render_mode_with_far_and_beside(scene, moved_scene, None, None, mode, beside)
    }

    pub fn render_mode_with_far(
        &self,
        scene: &SceneMesh,
        moved_scene: Option<&SceneMesh>,
        far_scene: Option<&SceneMesh>,
        far_metrics: Option<FarMetrics>,
        mode: RenderMode,
    ) -> Result<SheetRenderOutput, String> {
        self.render_mode_with_far_and_beside(scene, moved_scene, far_scene, far_metrics, mode, None)
    }

    pub fn render_mode_with_far_and_beside(
        &self,
        scene: &SceneMesh,
        moved_scene: Option<&SceneMesh>,
        far_scene: Option<&SceneMesh>,
        far_metrics: Option<FarMetrics>,
        mode: RenderMode,
        beside: Option<&BesideConfig>,
    ) -> Result<SheetRenderOutput, String> {
        let mut scenes_to_bake = vec![scene];
        if let Some(fs) = far_scene {
            scenes_to_bake.push(fs);
        }
        let (atlas, _) = TextureAtlas::bake_for_scenes(&scenes_to_bake)?;
        let atlas_opt = if atlas.is_empty() { None } else { Some(&atlas) };
        self.render_mode_with_far_atlas_and_beside(
            scene,
            moved_scene,
            far_scene,
            far_metrics,
            atlas_opt,
            mode,
            beside,
        )
    }

    pub fn render_mode_with_far_and_atlas(
        &self,
        scene: &SceneMesh,
        moved_scene: Option<&SceneMesh>,
        far_scene: Option<&SceneMesh>,
        far_metrics: Option<FarMetrics>,
        atlas: Option<&TextureAtlas>,
        mode: RenderMode,
    ) -> Result<SheetRenderOutput, String> {
        self.render_mode_with_far_atlas_and_beside(
            scene,
            moved_scene,
            far_scene,
            far_metrics,
            atlas,
            mode,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_mode_with_far_atlas_and_beside(
        &self,
        scene: &SceneMesh,
        moved_scene: Option<&SceneMesh>,
        far_scene: Option<&SceneMesh>,
        far_metrics: Option<FarMetrics>,
        atlas: Option<&TextureAtlas>,
        mode: RenderMode,
        beside: Option<&BesideConfig>,
    ) -> Result<SheetRenderOutput, String> {
        if mode == RenderMode::None {
            return Ok(SheetRenderOutput {
                view: None,
                sheet: None,
                visible_parts: None,
                tile_timings_ms: Vec::new(),
            });
        }

        let cut_y = scene.cutaway;
        let tile_len = scene.tile;
        if let RenderMode::Tile(kind) = mode {
            if kind.is_moved() && moved_scene.is_none() {
                return Err(format!(
                    "render: tile '{}' requested, but asset '{}' has no joints",
                    kind.label(),
                    scene.asset_name
                ));
            }
            if kind.is_cut() && cut_y.is_none() {
                return Err(format!(
                    "render: tile '{}' requested, but asset '{}' has no cutaway",
                    kind.label(),
                    scene.asset_name
                ));
            }
            if kind.is_far() && far_scene.is_none() {
                return Err(format!(
                    "render: tile '{}' requested, but script has no far() function",
                    kind.label()
                ));
            }
            if kind.is_tiled() && tile_len.is_none() {
                return Err(format!(
                    "render: tile '{}' requested, but asset '{}' has no tile length",
                    kind.label(),
                    scene.asset_name
                ));
            }
        }
        if let Some(b) = beside {
            if b.view.is_moved() && moved_scene.is_none() {
                return Err(format!(
                    "beside_view: tile '{}' requested, but asset '{}' has no joints",
                    b.view.label(),
                    scene.asset_name
                ));
            }
            if b.view.is_cut() && cut_y.is_none() {
                return Err(format!(
                    "beside_view: tile '{}' requested, but asset '{}' has no cutaway",
                    b.view.label(),
                    scene.asset_name
                ));
            }
            if b.view.is_far() && far_scene.is_none() {
                return Err(format!(
                    "beside_view: tile '{}' requested, but script has no far() function",
                    b.view.label()
                ));
            }
            if b.view.is_tiled() && tile_len.is_none() {
                return Err(format!(
                    "beside_view: tile '{}' requested, but asset '{}' has no tile length",
                    b.view.label(),
                    scene.asset_name
                ));
            }
        }

        let cfg = RenderConfig::default();
        let frame = SceneFrame::from_scenes(scene, moved_scene, cfg.fov_y_deg, cfg.margin_factor);
        let num_parts = scene.meshes.len();

        let cam_front_left = Camera::perspective(frame, 35.0, 30.0, 1.0);
        let cam_front = Camera::ortho_front(frame);
        let cam_left = Camera::ortho_left(frame);
        let cam_back_right = Camera::perspective(frame, 215.0, 30.0, 1.0);
        let cam_top = Camera::ortho_top(frame);

        // Helper: run multiple ID-only visibility passes in parallel and OR their masks deterministically.
        let run_id_passes_parallel = |passes: &[(&SceneMesh, &Camera, Option<f64>)]| -> (Vec<bool>, f64) {
            let t0 = Instant::now();
            let masks: Vec<Vec<bool>> = std::thread::scope(|s| {
                let handles: Vec<_> = passes
                    .iter()
                    .map(|&(sc, cam, cy)| {
                        s.spawn(move || {
                            let mut local = vec![false; num_parts];
                            rasterize_id_only(sc, cam, 512, 512, cy, &mut local);
                            local
                        })
                    })
                    .collect();
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });
            let mut merged = vec![false; num_parts];
            for m in masks {
                for (dst, src) in merged.iter_mut().zip(m.into_iter()) {
                    *dst |= src;
                }
            }
            (merged, t0.elapsed().as_secs_f64() * 1000.0)
        };

        if mode.is_film() {
            let mut id_passes: Vec<(&SceneMesh, &Camera, Option<f64>)> = vec![
                (scene, &cam_front_left, None),
                (scene, &cam_front, None),
                (scene, &cam_left, None),
                (scene, &cam_back_right, None),
                (scene, &cam_top, None),
            ];
            if let Some(moved) = moved_scene {
                id_passes.push((moved, &cam_front_left, None));
                id_passes.push((moved, &cam_left, None));
            }
            if let Some(cy) = cut_y {
                id_passes.push((scene, &cam_front_left, Some(cy)));
                id_passes.push((scene, &cam_top, Some(cy)));
            }
            let (visible, id_ms) = run_id_passes_parallel(&id_passes);
            return Ok(SheetRenderOutput {
                view: None,
                sheet: None,
                visible_parts: Some(visible),
                tile_timings_ms: vec![("id_pass".to_string(), id_ms)],
            });
        }

        if let RenderMode::Focus(ref part_name) = mode {
            let mut id_passes: Vec<(&SceneMesh, &Camera, Option<f64>)> = vec![
                (scene, &cam_front_left, None),
                (scene, &cam_front, None),
                (scene, &cam_left, None),
                (scene, &cam_back_right, None),
                (scene, &cam_top, None),
            ];
            if let Some(moved) = moved_scene {
                id_passes.push((moved, &cam_front_left, None));
                id_passes.push((moved, &cam_left, None));
            }
            if let Some(cy) = cut_y {
                id_passes.push((scene, &cam_front_left, Some(cy)));
                id_passes.push((scene, &cam_top, Some(cy)));
            }
            let t0 = Instant::now();
            let focus_img = crate::focus::render_flat_focus_tile(scene, part_name, atlas, beside)?;
            let focus_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let (visible, id_ms) = run_id_passes_parallel(&id_passes);
            return Ok(SheetRenderOutput {
                view: Some(focus_img),
                sheet: None,
                visible_parts: Some(visible),
                tile_timings_ms: vec![
                    ("id_pass".to_string(), id_ms),
                    (format!("focus: {part_name}"), focus_ms),
                ],
            });
        }

        if let RenderMode::Tile(kind) = mode {
            let mut id_passes: Vec<(&SceneMesh, &Camera, Option<f64>)> = vec![
                (scene, &cam_front_left, None),
                (scene, &cam_front, None),
                (scene, &cam_left, None),
                (scene, &cam_back_right, None),
                (scene, &cam_top, None),
            ];
            if let Some(moved) = moved_scene {
                id_passes.push((moved, &cam_front_left, None));
                id_passes.push((moved, &cam_left, None));
            }
            if let Some(cy) = cut_y {
                id_passes.push((scene, &cam_front_left, Some(cy)));
                id_passes.push((scene, &cam_top, Some(cy)));
            }

            const FULL: u32 = 1024;
            let ((visible, id_ms), (img, tile_ms)) = std::thread::scope(|s| {
                let h_id = s.spawn(|| run_id_passes_parallel(&id_passes));
                let h_tile = s.spawn(|| {
                    let t0 = Instant::now();
                    let rendered = match kind {
                        TileKind::Parts => render_parts_tile(scene, frame, FULL, FULL, 2).0,
                        TileKind::Pattern => {
                            crate::cloth::render_pattern_single_tile(scene, FULL, FULL)
                        }
                        TileKind::Materials => {
                            crate::neutral::render_materials_tile(scene, FULL, FULL)
                        }
                        TileKind::Collision => {
                            let cols = crate::collision::resolve_scene_colliders(scene);
                            crate::collision::render_collision_tile(scene, &cols, FULL, false)
                        }
                        TileKind::Lod => {
                            let levels = scene
                                .lod
                                .as_ref()
                                .map(|c| crate::lod::build_lod_chain(scene, c, far_scene))
                                .unwrap_or_default();
                            crate::lod::render_lod_tile(&levels, FULL)
                        }
                        TileKind::Morphs => crate::morph::render_morphs_tile(scene, FULL, false),
                        TileKind::Far => {
                            let fs = far_scene.expect("checked far_scene");
                            let fm = far_metrics
                                .unwrap_or_else(|| compute_far_metrics_with_atlas(scene, fs, atlas));
                            render_far_single_tile(scene, fs, atlas, fm)
                        }
                        TileKind::Tiled => {
                            let tl = tile_len.expect("checked tile_len");
                            let tiled_sc = build_tiled_scene(scene, scene, tl);
                            let t_frame = SceneFrame::from_scene(&tiled_sc, cfg.fov_y_deg, cfg.margin_factor);
                            let t_cam = Camera::perspective(t_frame, 35.0, 30.0, 1.0);
                            let mut out = render_view(
                                &tiled_sc,
                                atlas,
                                t_frame,
                                &t_cam,
                                FULL,
                                FULL,
                                2,
                                Backdrop::PerspectiveGround,
                                ShadeMode::Material,
                                None,
                                None,
                            );
                            draw_tile_label_scaled(
                                &mut out.rgb,
                                FULL as usize,
                                FULL as usize,
                                0,
                                0,
                                kind.label(),
                                3,
                            );
                            out
                        }
                        other => {
                            let (target_scene, cam, backdrop, shade_mode, tile_cut) = match other {
                                TileKind::FrontLeft => (
                                    scene,
                                    &cam_front_left,
                                    Backdrop::PerspectiveGround,
                                    ShadeMode::Material,
                                    None,
                                ),
                                TileKind::Front => (
                                    scene,
                                    &cam_front,
                                    Backdrop::OrthoElevation,
                                    ShadeMode::Material,
                                    None,
                                ),
                                TileKind::Left => (
                                    scene,
                                    &cam_left,
                                    Backdrop::OrthoElevation,
                                    ShadeMode::Material,
                                    None,
                                ),
                                TileKind::BackRight => (
                                    scene,
                                    &cam_back_right,
                                    Backdrop::PerspectiveGround,
                                    ShadeMode::Material,
                                    None,
                                ),
                                TileKind::Top => (
                                    scene,
                                    &cam_top,
                                    Backdrop::OrthoTop,
                                    ShadeMode::Material,
                                    None,
                                ),
                                TileKind::MovedFrontLeft => (
                                    moved_scene.expect("checked moved_scene"),
                                    &cam_front_left,
                                    Backdrop::PerspectiveGround,
                                    ShadeMode::Material,
                                    None,
                                ),
                                TileKind::MovedLeft => (
                                    moved_scene.expect("checked moved_scene"),
                                    &cam_left,
                                    Backdrop::OrthoElevation,
                                    ShadeMode::Material,
                                    None,
                                ),
                                TileKind::CutFrontLeft => (
                                    scene,
                                    &cam_front_left,
                                    Backdrop::PerspectiveGround,
                                    ShadeMode::Material,
                                    cut_y,
                                ),
                                TileKind::CutTop => (
                                    scene,
                                    &cam_top,
                                    Backdrop::OrthoTop,
                                    ShadeMode::Material,
                                    cut_y,
                                ),
                                TileKind::UvFrontLeft => (
                                    scene,
                                    &cam_front_left,
                                    Backdrop::PerspectiveGround,
                                    ShadeMode::UvChecker,
                                    None,
                                ),
                                TileKind::UvFront => (
                                    scene,
                                    &cam_front,
                                    Backdrop::OrthoElevation,
                                    ShadeMode::UvChecker,
                                    None,
                                ),
                                TileKind::UvLeft => (
                                    scene,
                                    &cam_left,
                                    Backdrop::OrthoElevation,
                                    ShadeMode::UvChecker,
                                    None,
                                ),
                                TileKind::UvBackRight => (
                                    scene,
                                    &cam_back_right,
                                    Backdrop::PerspectiveGround,
                                    ShadeMode::UvChecker,
                                    None,
                                ),
                                TileKind::UvTop => (
                                    scene,
                                    &cam_top,
                                    Backdrop::OrthoTop,
                                    ShadeMode::UvChecker,
                                    None,
                                ),
                                TileKind::Parts
                                | TileKind::Far
                                | TileKind::Tiled
                                | TileKind::Maps
                                | TileKind::Atlas
                                | TileKind::PbrFrontLeft
                                | TileKind::PbrFront
                                | TileKind::PbrLeft
                                | TileKind::PbrBackRight
                                | TileKind::PbrTop
                                | TileKind::Pattern
                                | TileKind::Materials
                                | TileKind::Collision
                                | TileKind::Lod
                                | TileKind::Morphs => unreachable!(),
                            };
                            let mut out = render_view(
                                target_scene,
                                atlas,
                                frame,
                                cam,
                                FULL,
                                FULL,
                                2,
                                backdrop,
                                shade_mode,
                                tile_cut,
                                None,
                            );
                            draw_tile_label_scaled(
                                &mut out.rgb,
                                FULL as usize,
                                FULL as usize,
                                0,
                                0,
                                other.label(),
                                3,
                            );
                            out
                        }
                    };
                    (rendered, t0.elapsed().as_secs_f64() * 1000.0)
                });
                (h_id.join().unwrap(), h_tile.join().unwrap())
            });

            let final_img = if let Some(b) = beside {
                let mut ref_tile = b.fit_to_tile(FULL, FULL);
                draw_tile_label_scaled(
                    &mut ref_tile.rgb,
                    FULL as usize,
                    FULL as usize,
                    0,
                    0,
                    "reference",
                    3,
                );
                compose_side_by_side(&img, &ref_tile)
            } else {
                img
            };

            return Ok(SheetRenderOutput {
                view: Some(final_img),
                sheet: None,
                visible_parts: Some(visible),
                tile_timings_ms: vec![
                    (kind.label().to_string(), tile_ms),
                    ("id_pass".to_string(), id_ms),
                ],
            });
        }

        if mode == RenderMode::View {
            let mut id_passes: Vec<(&SceneMesh, &Camera, Option<f64>)> = vec![
                (scene, &cam_front, None),
                (scene, &cam_left, None),
                (scene, &cam_back_right, None),
                (scene, &cam_top, None),
            ];
            if let Some(moved) = moved_scene {
                id_passes.push((moved, &cam_front_left, None));
                id_passes.push((moved, &cam_left, None));
            }
            if let Some(cy) = cut_y {
                id_passes.push((scene, &cam_front_left, Some(cy)));
                id_passes.push((scene, &cam_top, Some(cy)));
            }

            let ((view_img, view_vis, view_ms), (other_vis, id_ms)) = std::thread::scope(|s| {
                let h_view = s.spawn(|| {
                    let t0 = Instant::now();
                    let mut vis = vec![false; num_parts];
                    let img = render_view(
                        scene,
                        atlas,
                        frame,
                        &cam_front_left,
                        cfg.width,
                        cfg.height,
                        cfg.supersample,
                        Backdrop::PerspectiveGround,
                        ShadeMode::Material,
                        None,
                        Some(&mut vis),
                    );
                    (img, vis, t0.elapsed().as_secs_f64() * 1000.0)
                });
                let h_id = s.spawn(|| run_id_passes_parallel(&id_passes));
                (h_view.join().unwrap(), h_id.join().unwrap())
            });

            let mut visible = view_vis;
            for (dst, src) in visible.iter_mut().zip(other_vis.into_iter()) {
                *dst |= src;
            }
            let final_view = if let Some(b) = beside {
                let mut ref_tile = b.fit_to_tile(cfg.width, cfg.height);
                draw_tile_label_scaled(
                    &mut ref_tile.rgb,
                    cfg.width as usize,
                    cfg.height as usize,
                    0,
                    0,
                    "reference",
                    2,
                );
                compose_side_by_side(&view_img, &ref_tile)
            } else {
                view_img
            };
            return Ok(SheetRenderOutput {
                view: Some(final_view),
                sheet: None,
                visible_parts: Some(visible),
                tile_timings_ms: vec![
                    ("view".to_string(), view_ms),
                    ("id_pass".to_string(), id_ms),
                ],
            });
        }

        // Multi-view sheet:
        //   3x2 (1536x1024) base
        // + 1 col if jointed (moved: front left / moved: left)
        // + 1 col if cutaway (cut: front left / cut: top)
        // + 1 col if far form present (far / far: outline)
        // + 1 col if tiled (tiled / tiled: front)
        // + 1 col if beside reference image (chosen beside_view / reference)
        // Render standalone 768x768 view + all sheet tiles in parallel with std::thread::scope.
        const TILE: u32 = 512;
        let has_moved = moved_scene.is_some();
        let has_cut = cut_y.is_some();
        let has_far = far_scene.is_some();
        let has_tiled = tile_len.is_some();
        let has_pattern = crate::cloth::scene_has_cloth_pattern(scene);
        let has_beside = beside.is_some();
        let cols: usize = 3
            + usize::from(has_moved)
            + usize::from(has_cut)
            + usize::from(has_far)
            + usize::from(has_tiled)
            + usize::from(has_pattern)
            + usize::from(has_beside);
        let ts = TILE as usize;
        let sheet_w = ts * cols;
        let sheet_h = ts * 2;

        struct TileJob<'a> {
            label: &'static str,
            col: usize,
            row: usize,
            scene: &'a SceneMesh,
            cam: &'a Camera,
            backdrop: Backdrop,
            cut_y: Option<f64>,
            track_vis: bool,
        }

        let mut jobs: Vec<TileJob<'_>> = vec![
            TileJob {
                label: "front left",
                col: 0,
                row: 0,
                scene,
                cam: &cam_front_left,
                backdrop: Backdrop::PerspectiveGround,
                cut_y: None,
                track_vis: true,
            },
            TileJob {
                label: "front",
                col: 1,
                row: 0,
                scene,
                cam: &cam_front,
                backdrop: Backdrop::OrthoElevation,
                cut_y: None,
                track_vis: true,
            },
            TileJob {
                label: "left",
                col: 2,
                row: 0,
                scene,
                cam: &cam_left,
                backdrop: Backdrop::OrthoElevation,
                cut_y: None,
                track_vis: true,
            },
            TileJob {
                label: "back right",
                col: 0,
                row: 1,
                scene,
                cam: &cam_back_right,
                backdrop: Backdrop::PerspectiveGround,
                cut_y: None,
                track_vis: true,
            },
            TileJob {
                label: "top",
                col: 1,
                row: 1,
                scene,
                cam: &cam_top,
                backdrop: Backdrop::OrthoTop,
                cut_y: None,
                track_vis: true,
            },
        ];

        let mut next_col = 3_usize;
        if let Some(moved) = moved_scene {
            jobs.push(TileJob {
                label: "moved: front left",
                col: next_col,
                row: 0,
                scene: moved,
                cam: &cam_front_left,
                backdrop: Backdrop::PerspectiveGround,
                cut_y: None,
                track_vis: true,
            });
            jobs.push(TileJob {
                label: "moved: left",
                col: next_col,
                row: 1,
                scene: moved,
                cam: &cam_left,
                backdrop: Backdrop::OrthoElevation,
                cut_y: None,
                track_vis: true,
            });
            next_col += 1;
        }
        if let Some(cy) = cut_y {
            jobs.push(TileJob {
                label: "cut: front left",
                col: next_col,
                row: 0,
                scene,
                cam: &cam_front_left,
                backdrop: Backdrop::PerspectiveGround,
                cut_y: Some(cy),
                track_vis: true,
            });
            jobs.push(TileJob {
                label: "cut: top",
                col: next_col,
                row: 1,
                scene,
                cam: &cam_top,
                backdrop: Backdrop::OrthoTop,
                cut_y: Some(cy),
                track_vis: true,
            });
            next_col += 1;
        }
        let far_col = if has_far {
            let c = next_col;
            next_col += 1;
            Some(c)
        } else {
            None
        };
        let tiled_col = if has_tiled {
            let c = next_col;
            next_col += 1;
            Some(c)
        } else {
            None
        };
        let pattern_col = if has_pattern {
            let c = next_col;
            next_col += 1;
            Some(c)
        } else {
            None
        };
        let tiled_scene_opt = tile_len.map(|tl| build_tiled_scene(scene, scene, tl));
        let beside_col = next_col;

        let ((view_img, view_ms), (t_parts, parts_ms), far_tiles_res, tiled_tiles_res, tile_results) =
            std::thread::scope(|s| {
                let h_view = s.spawn(|| {
                    let t0 = Instant::now();
                    let img = render_view(
                        scene,
                        atlas,
                        frame,
                        &cam_front_left,
                        cfg.width,
                        cfg.height,
                        cfg.supersample,
                        Backdrop::PerspectiveGround,
                        ShadeMode::Material,
                        None,
                        None,
                    );
                    (img, t0.elapsed().as_secs_f64() * 1000.0)
                });

                let h_parts = s.spawn(|| {
                    let t0 = Instant::now();
                    let (img, _) = render_parts_tile(scene, frame, TILE, TILE, 2);
                    (img, t0.elapsed().as_secs_f64() * 1000.0)
                });

                let h_far = far_scene.map(|fs| {
                    s.spawn(move || {
                        let t0 = Instant::now();
                        let fm = far_metrics
                            .unwrap_or_else(|| compute_far_metrics_with_atlas(scene, fs, atlas));
                        let (t_top, t_bot) = render_far_column_tiles(scene, fs, atlas, fm, TILE);
                        (t_top, t_bot, t0.elapsed().as_secs_f64() * 1000.0)
                    })
                });

                let h_tiled = tiled_scene_opt.as_ref().map(|tsc| {
                    s.spawn(move || {
                        let t0 = Instant::now();
                        let t_frame = SceneFrame::from_scene(tsc, cfg.fov_y_deg, cfg.margin_factor);
                        let t_cam_34 = Camera::perspective(t_frame, 35.0, 30.0, 1.0);
                        let t_cam_front = Camera::ortho_front(t_frame);
                        let t_top = render_view(
                            tsc,
                            atlas,
                            t_frame,
                            &t_cam_34,
                            TILE,
                            TILE,
                            2,
                            Backdrop::PerspectiveGround,
                            ShadeMode::Material,
                            None,
                            None,
                        );
                        let t_bot = render_view(
                            tsc,
                            atlas,
                            t_frame,
                            &t_cam_front,
                            TILE,
                            TILE,
                            2,
                            Backdrop::OrthoElevation,
                            ShadeMode::Material,
                            None,
                            None,
                        );
                        (t_top, t_bot, t0.elapsed().as_secs_f64() * 1000.0)
                    })
                });

                let tile_handles: Vec<_> = jobs
                    .iter()
                    .map(|job| {
                        s.spawn(move || {
                            let t0 = Instant::now();
                            let mut local_vis = if job.track_vis {
                                vec![false; num_parts]
                            } else {
                                Vec::new()
                            };
                            let img = render_view(
                                job.scene,
                                atlas,
                                frame,
                                job.cam,
                                TILE,
                                TILE,
                                2,
                                job.backdrop,
                                ShadeMode::Material,
                                job.cut_y,
                                if job.track_vis {
                                    Some(&mut local_vis)
                                } else {
                                    None
                                },
                            );
                            (
                                job.label,
                                job.col,
                                job.row,
                                img,
                                local_vis,
                                t0.elapsed().as_secs_f64() * 1000.0,
                            )
                        })
                    })
                    .collect();

                let view_res = h_view.join().unwrap();
                let parts_res = h_parts.join().unwrap();
                let far_res = h_far.map(|h| h.join().unwrap());
                let tiled_res = h_tiled.map(|h| h.join().unwrap());
                let tiles_res: Vec<_> = tile_handles.into_iter().map(|h| h.join().unwrap()).collect();
                (view_res, parts_res, far_res, tiled_res, tiles_res)
            });

        let mut visible = vec![false; num_parts];
        let mut sheet_rgb = vec![0_u8; sheet_w * sheet_h * 3];
        let mut tile_timings_ms: Vec<(String, f64)> = Vec::with_capacity(tile_results.len() + 4);
        tile_timings_ms.push(("view".to_string(), view_ms));

        for (label, col, row, tile_img, local_vis, elapsed_ms) in &tile_results {
            blit_tile(&mut sheet_rgb, sheet_w, tile_img, col * ts, row * ts);
            for (dst, &src) in visible.iter_mut().zip(local_vis.iter()) {
                *dst |= src;
            }
            tile_timings_ms.push(((*label).to_string(), *elapsed_ms));
        }
        blit_tile(&mut sheet_rgb, sheet_w, &t_parts, ts * 2, ts);
        tile_timings_ms.push(("parts".to_string(), parts_ms));

        if let (Some(col), Some((t_far_top, t_far_bot, far_ms))) = (far_col, far_tiles_res.as_ref()) {
            blit_tile(&mut sheet_rgb, sheet_w, t_far_top, col * ts, 0);
            blit_tile(&mut sheet_rgb, sheet_w, t_far_bot, col * ts, ts);
            tile_timings_ms.push(("far".to_string(), *far_ms));
        }
        if let (Some(col), Some((t_tiled_top, t_tiled_bot, tiled_ms))) =
            (tiled_col, tiled_tiles_res.as_ref())
        {
            blit_tile(&mut sheet_rgb, sheet_w, t_tiled_top, col * ts, 0);
            blit_tile(&mut sheet_rgb, sheet_w, t_tiled_bot, col * ts, ts);
            tile_timings_ms.push(("tiled".to_string(), *tiled_ms));
        }
        if let Some(col) = pattern_col {
            let t0 = Instant::now();
            let (p_top, p_bot) = crate::cloth::render_pattern_column_tiles(scene, TILE);
            blit_tile(&mut sheet_rgb, sheet_w, &p_top, col * ts, 0);
            blit_tile(&mut sheet_rgb, sheet_w, &p_bot, col * ts, ts);
            tile_timings_ms.push(("pattern".to_string(), t0.elapsed().as_secs_f64() * 1000.0));
        }

        if let Some(b) = beside {
            // Blit the chosen view into (beside_col, row 0) and the fitted reference into (beside_col, row 1).
            if b.view == TileKind::Parts {
                blit_tile(&mut sheet_rgb, sheet_w, &t_parts, beside_col * ts, 0);
            } else if b.view == TileKind::Far {
                if let Some((t_far_top, _, _)) = far_tiles_res.as_ref() {
                    blit_tile(&mut sheet_rgb, sheet_w, t_far_top, beside_col * ts, 0);
                }
            } else if b.view == TileKind::Tiled {
                if let Some((t_tiled_top, _, _)) = tiled_tiles_res.as_ref() {
                    blit_tile(&mut sheet_rgb, sheet_w, t_tiled_top, beside_col * ts, 0);
                }
            } else if let Some((_, _, _, chosen_img, _, _)) =
                tile_results.iter().find(|(lbl, _, _, _, _, _)| *lbl == b.view.label())
            {
                blit_tile(&mut sheet_rgb, sheet_w, chosen_img, beside_col * ts, 0);
            }
            let ref_tile = b.fit_to_tile(TILE, TILE);
            blit_tile(&mut sheet_rgb, sheet_w, &ref_tile, beside_col * ts, ts);
        }

        // Tile divider lines
        let divider = [176, 182, 190];
        for c in 1..cols {
            let dx = ts * c;
            for y in 0..sheet_h {
                set_px(&mut sheet_rgb, sheet_w, sheet_h, dx, y, divider);
            }
        }
        for x in 0..sheet_w {
            set_px(&mut sheet_rgb, sheet_w, sheet_h, x, ts, divider);
        }

        // Top-left labels (parts tile already drew its own label inside its strip)
        for (label, col, row, _, _, _) in &tile_results {
            draw_tile_label(&mut sheet_rgb, sheet_w, sheet_h, col * ts, row * ts, label);
        }
        if let Some(col) = far_col {
            draw_tile_label(&mut sheet_rgb, sheet_w, sheet_h, col * ts, 0, "far");
            draw_tile_label(&mut sheet_rgb, sheet_w, sheet_h, col * ts, ts, "far: outline");
        }
        if let Some(col) = tiled_col {
            draw_tile_label(&mut sheet_rgb, sheet_w, sheet_h, col * ts, 0, "tiled");
            draw_tile_label(&mut sheet_rgb, sheet_w, sheet_h, col * ts, ts, "tiled: front");
        }
        if let Some(b) = beside {
            if b.view != TileKind::Parts {
                draw_tile_label(
                    &mut sheet_rgb,
                    sheet_w,
                    sheet_h,
                    beside_col * ts,
                    0,
                    b.view.label(),
                );
            }
            draw_tile_label(
                &mut sheet_rgb,
                sheet_w,
                sheet_h,
                beside_col * ts,
                ts,
                "reference",
            );
        }

        let sheet_img = RenderedImage {
            width: sheet_w as u32,
            height: sheet_h as u32,
            rgb: sheet_rgb,
        };

        Ok(SheetRenderOutput {
            view: Some(view_img),
            sheet: Some(sheet_img),
            visible_parts: Some(visible),
            tile_timings_ms,
        })
    }
}

pub(crate) fn render_scene_for_lineup(
    scene: &SceneMesh,
    frame: SceneFrame,
    width: u32,
    height: u32,
    view: &str,
) -> RenderedImage {
    let norm = view.trim().to_ascii_lowercase().replace('_', " ");
    let (cam, backdrop) = match norm.as_str() {
        "front" => (Camera::ortho_front(frame), Backdrop::OrthoElevation),
        "top" => (Camera::ortho_top(frame), Backdrop::OrthoTop),
        _ => (Camera::perspective(frame, 35.0, 30.0, 1.0), Backdrop::PerspectiveGround),
    };
    render_view(
        scene,
        None,
        frame,
        &cam,
        width,
        height,
        2,
        backdrop,
        ShadeMode::Material,
        None,
        None,
    )
}

pub(crate) fn compose_side_by_side(left: &RenderedImage, right: &RenderedImage) -> RenderedImage {
    let w = (left.width + right.width) as usize;
    let h = left.height.max(right.height) as usize;
    let mut rgb = vec![214_u8; w * h * 3];
    blit_tile(&mut rgb, w, left, 0, 0);
    blit_tile(&mut rgb, w, right, left.width as usize, 0);
    let divider = [176, 182, 190];
    let dx = left.width as usize;
    for y in 0..h {
        set_px(&mut rgb, w, h, dx, y, divider);
    }
    RenderedImage {
        width: w as u32,
        height: h as u32,
        rgb,
    }
}

#[inline]
fn edge_fn(ax: f64, ay: f64, bx: f64, by: f64, px: f64, py: f64) -> f64 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

#[inline]
fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if (edge1 - edge0).abs() < 1e-12 {
        return if x < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn grid_line_coverage(x: f64, z: f64, spacing: f64, half_width: f64, foot: f64) -> f64 {
    let dx = (x - (x / spacing).round() * spacing).abs();
    let dz = (z - (z / spacing).round() * spacing).abs();
    let d = dx.min(dz);
    let w = half_width.max(foot * 0.65);
    let aa = (foot * 0.65).max(1e-4);
    1.0 - smoothstep(w - aa * 0.5, w + aa * 0.5, d)
}

#[inline]
fn line_1d_coverage(v: f64, spacing: f64, half_width: f64, foot: f64) -> f64 {
    let d = (v - (v / spacing).round() * spacing).abs();
    let w = half_width.max(foot * 0.6);
    let aa = (foot * 0.6).max(1e-4);
    1.0 - smoothstep(w - aa * 0.5, w + aa * 0.5, d)
}

#[inline]
fn axis_1d_coverage(v: f64, half_width: f64, foot: f64) -> f64 {
    let d = v.abs();
    let w = half_width.max(foot * 0.9);
    let aa = (foot * 0.6).max(1e-4);
    1.0 - smoothstep(w - aa * 0.5, w + aa * 0.5, d)
}

/// Shared SceneFrame across an arbitrary list of posed scenes (used by filmstrips).
pub(crate) fn scene_frame_from_many(
    scenes: &[&SceneMesh],
    fov_y_deg: f64,
    margin_factor: f64,
) -> SceneFrame {
    let mut combined = scenes[0].bounds;
    for sc in scenes.iter().skip(1) {
        combined = combined.union(sc.bounds);
    }
    let target = combined.center();
    let mut radius_sq = 0.0_f64;
    for sc in scenes {
        for mesh in &sc.meshes {
            for tri in &mesh.triangles {
                for v in &tri.v {
                    let d2 = v.sub(target).length_sq();
                    if d2 > radius_sq {
                        radius_sq = d2;
                    }
                }
            }
        }
    }
    let radius = radius_sq.sqrt().max(0.05);
    let half_fov = (fov_y_deg * 0.5).to_radians();
    let tan_half_fov = half_fov.tan();
    let distance = (radius / half_fov.sin()) * margin_factor;
    let ortho_half_extent = distance * tan_half_fov;
    SceneFrame {
        target,
        radius,
        distance,
        tan_half_fov,
        ortho_half_extent,
    }
}

pub(crate) fn render_ortho_front_tile(
    scene: &SceneMesh,
    frame: SceneFrame,
    size: u32,
    atlas: Option<&TextureAtlas>,
) -> RenderedImage {
    let cam = Camera::ortho_front(frame);
    render_view(
        scene,
        atlas,
        frame,
        &cam,
        size,
        size,
        2,
        Backdrop::OrthoElevation,
        ShadeMode::Material,
        None,
        None,
    )
}

pub(crate) fn render_ortho_left_tile(
    scene: &SceneMesh,
    frame: SceneFrame,
    size: u32,
    atlas: Option<&TextureAtlas>,
) -> RenderedImage {
    let cam = Camera::ortho_left(frame);
    render_view(
        scene,
        atlas,
        frame,
        &cam,
        size,
        size,
        2,
        Backdrop::OrthoElevation,
        ShadeMode::Material,
        None,
        None,
    )
}

pub(crate) fn render_ortho_top_tile(
    scene: &SceneMesh,
    frame: SceneFrame,
    size: u32,
    atlas: Option<&TextureAtlas>,
) -> RenderedImage {
    let cam = Camera::ortho_top(frame);
    render_view(
        scene,
        atlas,
        frame,
        &cam,
        size,
        size,
        2,
        Backdrop::OrthoTop,
        ShadeMode::Material,
        None,
        None,
    )
}

pub(crate) fn render_front_left_tile(
    scene: &SceneMesh,
    frame: SceneFrame,
    size: u32,
    atlas: Option<&TextureAtlas>,
) -> RenderedImage {
    let cam = Camera::perspective(frame, 35.0, 30.0, 1.0);
    render_view(
        scene,
        atlas,
        frame,
        &cam,
        size,
        size,
        2,
        Backdrop::PerspectiveGround,
        ShadeMode::Material,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn blit_and_label(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    tile: &RenderedImage,
    x: usize,
    y: usize,
    label: &str,
    scale: usize,
) {
    blit_tile(dst, dst_w, tile, x, y);
    draw_tile_label_scaled(dst, dst_w, dst_h, x, y, label, scale);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_film_dividers(
    dst: &mut [u8],
    w: usize,
    h: usize,
    top_h: usize,
    top_cols: usize,
    top_tile: usize,
    bot_cols: usize,
    bot_tile: usize,
) {
    let divider = [176, 182, 190];
    for x in 0..w {
        set_px(dst, w, h, x, top_h, divider);
    }
    for c in 1..top_cols {
        let dx = c * top_tile;
        for y in 0..top_h {
            set_px(dst, w, h, dx, y, divider);
        }
    }
    for c in 1..bot_cols {
        let dx = c * bot_tile;
        for y in top_h..h {
            set_px(dst, w, h, dx, y, divider);
        }
    }
}

/// Check additional camera directions (from below, back, right, and low diagonals) whenever any
/// part was not seen in the 5 standard sheet views, so parts visible from below or close to the
/// ground (such as a table's far apron rail) do not trigger false `hidden_parts` warnings.
pub fn expand_visibility_extra_views(scene: &SceneMesh, visible: &mut [bool]) {
    if visible.len() != scene.meshes.len() || visible.iter().all(|&v| v) {
        return;
    }
    // Slice 35: a room (`mw.asset(..., interior=True)`) is also judged from views inside it.
    crate::focus_view::add_inside_visibility(scene, visible);
    if visible.iter().all(|&v| v) {
        return;
    }
    let cfg = RenderConfig::default();
    let frame = SceneFrame::from_scenes(scene, None, cfg.fov_y_deg, cfg.margin_factor);

    let ortho_from = |forward: Vec3, up: Vec3| -> Camera {
        let right = forward.cross(up).normalize();
        let eye = frame.target.sub(forward.scale(frame.distance));
        Camera {
            eye,
            target: frame.target,
            forward,
            right,
            up,
            proj: Projection::Orthographic {
                half_w: frame.ortho_half_extent,
                half_h: frame.ortho_half_extent,
            },
        }
    };

    let extra_cams = [
        // Orthographic from below (+Y), back (+Z), and right (+X)
        ortho_from(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 0.0, 1.0)),
        ortho_from(Vec3::new(0.0, 0.0, 1.0), Vec3::new(0.0, 1.0, 0.0)),
        ortho_from(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)),
        // Low ground-level diagonals (elevation +5 deg)
        Camera::perspective(frame, 45.0, 5.0, 1.0),
        Camera::perspective(frame, 135.0, 5.0, 1.0),
        Camera::perspective(frame, 225.0, 5.0, 1.0),
        Camera::perspective(frame, 315.0, 5.0, 1.0),
        // Upward-looking diagonals from below (elevation -25 deg)
        Camera::perspective(frame, 45.0, -25.0, 1.0),
        Camera::perspective(frame, 135.0, -25.0, 1.0),
        Camera::perspective(frame, 225.0, -25.0, 1.0),
        Camera::perspective(frame, 315.0, -25.0, 1.0),
    ];

    for cam in &extra_cams {
        rasterize_id_only(scene, cam, 256, 256, None, visible);
        if visible.iter().all(|&v| v) {
            break;
        }
    }
}
