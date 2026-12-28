//! Offline texture cooking and strict, zero-copy inspection of 2D DDS chains.
//! The DX10 header preserves linear versus sRGB sampling across applications.
//! <https://learn.microsoft.com/windows/win32/direct3ddds/dds-header-dxt10>
use super::{Compression, Paint, Renderer, Wrap};
use anyhow::{Result, bail, ensure};
use image::RgbaImage;

mod encode;
mod selection;
pub use selection::MipSelection;
pub use encode::cook;
mod model;
pub use model::{CookReport, cook_materials};

const HEADER: usize = 148;
pub const MAX_SIDE: u32 = 8192;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Usage {
    /// Straight alpha with sRGB colour. Average radiance weighted by opacity.
    Colour,
    /// Four independent linear channels.
    Linear,
    /// Red occlusion, green perceptual roughness and blue metalness.
    Orm,
    /// Tangent-space unit vectors in RGB, positive Z. Alpha must be opaque.
    Normal,
}

fn validate(size: [u32; 2]) -> Result<()> {
    ensure!(
        size.iter().all(|n| (1..=MAX_SIDE).contains(n)),
        "DDS dimensions must be in 1..={MAX_SIDE}"
    );
    Ok(())
}

fn levels([w, h]: [u32; 2]) -> u32 {
    32 - w.max(h).leading_zeros()
}

fn chain_bytes(kind: Compression, [w, h]: [u32; 2]) -> usize {
    (0..levels([w, h]))
        .map(|i| kind.level_bytes((w >> i).max(1), (h >> i).max(1)))
        .sum()
}

/// A checked texture borrowing its complete mip chain from a DDS file.
#[derive(Debug)]
pub struct Dds<'a> {
    kind: Compression,
    size: [u32; 2],
    srgb: bool,
    blocks: &'a [u8],
}

impl<'a> Dds<'a> {
    /// Accept one 2D image with the full pyramid including 1x1. Legacy DXT1
    /// and DXT5 contain no colour-space tag and are treated as sRGB.
    pub fn parse(bytes: &'a [u8]) -> Result<Self> {
        ensure!(
            bytes.len() >= 128 && bytes.starts_with(b"DDS "),
            "missing DDS header"
        );
        let word = |i: usize| u32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap());
        ensure!(
            word(1) == 124 && word(19) == 32 && word(20) & 4 != 0,
            "invalid DDS pixel format"
        );
        ensure!(
            word(6) <= 1 && word(28) == 0 && word(2) & 0x800000 == 0,
            "only 2D DDS textures are supported"
        );
        let size = [word(4), word(3)];
        validate(size)?;
        ensure!(
            word(7).max(1) == levels(size),
            "expected complete mip chain"
        );
        use Compression::*;
        let (kind, srgb, offset) = match &bytes[84..88] {
            b"DXT1" => (Bc1, true, 128),
            b"DXT5" => (Bc3, true, 128),
            b"DX10" => {
                ensure!(bytes.len() >= HEADER, "truncated DDS DX10 header");
                ensure!(
                    word(33) == 3 && word(34) == 0 && word(35) == 1,
                    "expected a single 2D DDS image"
                );
                ensure!(matches!(word(36), 0 | 1 | 3), "unsupported DDS alpha mode");
                match word(32) {
                    71 => (Bc1, false, HEADER),
                    72 => (Bc1, true, HEADER),
                    77 => (Bc3, false, HEADER),
                    78 => (Bc3, true, HEADER),
                    83 => (Bc5, false, HEADER),
                    _ => bail!("expected BC1, BC3 or BC5 UNORM"),
                }
            }
            _ => bail!("unknown DDS FourCC"),
        };
        let blocks = &bytes[offset..];
        ensure!(
            blocks.len() == chain_bytes(kind, size),
            "DDS payload length does not match its dimensions and mip count"
        );
        Ok(Self {
            kind,
            srgb,
            size,
            blocks,
        })
    }

    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn compression(&self) -> Compression {
        self.kind
    }
    pub fn srgb(&self) -> bool {
        self.srgb
    }
    pub fn mip_count(&self) -> u32 {
        levels(self.size)
    }
    pub fn blocks(&self) -> &'a [u8] {
        self.blocks
    }
    /// Byte count of the complete uncompressed RGBA8 pyramid.
    pub fn rgba_bytes(&self) -> u64 {
        let [w, h] = self.size;
        (0..self.mip_count())
            .map(|i| u64::from((w >> i).max(1)) * u64::from((h >> i).max(1)) * 4)
            .sum()
    }

    /// Return one mip as RGBA8. BC5 decodes to a positive-Z normal map.
    pub fn decode(&self, level: u32) -> Result<RgbaImage> {
        ensure!(level < self.mip_count(), "mip index out of range");
        let [mut w, mut h] = self.size;
        let mut start = 0;
        for _ in 0..level {
            start += self.kind.level_bytes(w, h);
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
        Ok(self.kind.expand(
            w,
            h,
            &self.blocks[start..start + self.kind.level_bytes(w, h)],
        ))
    }

    /// Preserve authored levels even on devices that need RGBA fallback.
    pub fn upload(&self, r: &Renderer, wrap: [Wrap; 2]) -> Result<Paint> {
        self.upload_from(r, wrap, 0)
    }
}

fn header(size: [u32; 2], kind: Compression, srgb: bool) -> Vec<u8> {
    let [width, height] = size;
    let mut words = [0u32; 37];
    words[0] = u32::from_le_bytes(*b"DDS ");
    words[1] = 124;
    words[2] = 0x81007; // caps, width, height, pixel format, linear size
    words[3] = height;
    words[4] = width;
    words[5] = kind.level_bytes(width, height) as u32;
    words[7] = levels(size);
    words[19] = 32;
    words[20] = 4; // DDPF_FOURCC
    words[21] = u32::from_le_bytes(*b"DX10");
    words[27] = 0x1000; // DDSCAPS_TEXTURE
    if words[7] > 1 {
        words[2] |= 0x20000;
        words[27] |= 0x400008; // mipmap, complex
    }
    words[32] = match kind {
        Compression::Bc1 => 71 + u32::from(srgb),
        Compression::Bc3 => 77 + u32::from(srgb),
        Compression::Bc5 => 83,
    };
    words[33] = 3; // D3D10_RESOURCE_DIMENSION_TEXTURE2D
    words[35] = 1;
    words[36] = if kind == Compression::Bc3 { 1 } else { 3 };
    let mut out = Vec::with_capacity(HEADER + chain_bytes(kind, size));
    for word in words {
        out.extend(word.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests;
