//! BC1, BC3 and BC5 mip chains, largest first, without a file header.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Compression {
    Bc1,
    Bc3,
    /// Two linear channels. Normal slots reconstruct positive Z after sampling.
    Bc5,
}
impl Compression {
    pub(super) fn stride(self) -> u32 {
        if self == Self::Bc1 { 8 } else { 16 }
    }
    fn format(self, srgb: bool) -> w::TextureFormat {
        use w::TextureFormat::*;
        match (self, srgb) {
            (Self::Bc1, true) => Bc1RgbaUnormSrgb,
            (Self::Bc1, false) => Bc1RgbaUnorm,
            (Self::Bc3, true) => Bc3RgbaUnormSrgb,
            (Self::Bc3, false) => Bc3RgbaUnorm,
            (Self::Bc5, _) => Bc5RgUnorm,
        }
    }
    pub(super) fn colours(self, a: u16, b: u16) -> [[u8; 4]; 4] {
        let expand = |c: u16| {
            let (r, g, b) = (c >> 11, (c >> 5) & 63, c & 31);
            [
                (r << 3 | r >> 2) as u8,
                (g << 2 | g >> 4) as u8,
                (b << 3 | b >> 2) as u8,
                255,
            ]
        };
        let (x, y) = (expand(a), expand(b));
        let mix = |i: u16, j: u16| {
            std::array::from_fn(|k| ((i * u16::from(x[k]) + j * u16::from(y[k])) / (i + j)) as u8)
        };
        if self == Self::Bc1 && a <= b {
            [x, y, mix(1, 1), [0; 4]]
        } else {
            [x, y, mix(2, 1), mix(1, 2)]
        }
    }

    fn decode(self, block: &[u8]) -> [[u8; 4]; 16] {
        if self == Self::Bc5 {
            let x = scalar(&block[..8]);
            let y = scalar(&block[8..]);
            return std::array::from_fn(|i| {
                let component = |v: u8| v as f32 / 127.5 - 1.;
                let z = (1. - component(x[i]).powi(2) - component(y[i]).powi(2))
                    .max(0.)
                    .sqrt();
                [x[i], y[i], (127.5 * (1. + z)).round() as u8, 255]
            });
        }
        let color = &block[block.len() - 8..];
        let palette = self.colours(
            u16::from_le_bytes([color[0], color[1]]),
            u16::from_le_bytes([color[2], color[3]]),
        );
        let alpha = (self == Self::Bc3).then(|| scalar(&block[..8]));
        std::array::from_fn(|i| {
            let mut p = palette[((color[4 + i / 4] >> (2 * (i % 4))) & 3) as usize];
            if let Some(a) = &alpha {
                p[3] = a[i];
            }
            p
        })
    }

    pub(super) fn expand(self, x: u32, y: u32, part: &[u8]) -> image::RgbaImage {
        let cols = x.div_ceil(4);
        let mut img = image::RgbaImage::new(x, y);
        for (i, block) in part.chunks_exact(self.stride() as usize).enumerate() {
            for (j, pixel) in self.decode(block).into_iter().enumerate() {
                let u = i as u32 % cols * 4 + j as u32 % 4;
                let v = i as u32 / cols * 4 + j as u32 / 4;
                if u < x && v < y {
                    img.put_pixel(u, v, image::Rgba(pixel));
                }
            }
        }
        img
    }

    pub(super) fn level_bytes(self, x: u32, y: u32) -> usize {
        // Dimensions have already been capped by the parser or the device.
        x.div_ceil(4) as usize * y.div_ceil(4) as usize * self.stride() as usize
    }
}

pub(super) fn ramp(a: u8, b: u8) -> [u8; 8] {
    let (a, b) = (a as u16, b as u16);
    std::array::from_fn(|k| match k {
        0 => a,
        1 => b,
        6 if a <= b => 0,
        7 if a <= b => 255,
        _ => {
            let k = k as u16;
            let n = if a > b { 7 } else { 5 };
            ((n + 1 - k) * a + (k - 1) * b) / n
        }
    } as u8)
}

fn scalar(block: &[u8]) -> [u8; 16] {
    let values = ramp(block[0], block[1]);
    let codes = u64::from_le_bytes(block.try_into().unwrap()) >> 16;
    std::array::from_fn(|i| values[((codes >> (i * 3)) & 7) as usize])
}

impl Paint {
    /// Upload a complete chain including padded blocks for the 2x2 and 1x1
    /// levels. Devices without BC support expand the same levels to RGBA8.
    pub fn compressed(
        r: &Renderer,
        kind: Compression,
        size: [u32; 2],
        data: &[u8],
        srgb: bool,
        wrap: [Wrap; 2],
    ) -> Result<Self> {
        ensure!(
            size.iter().all(|n| n.is_multiple_of(4)),
            "unaligned block texture dimensions"
        );
        Self::upload_blocks(r, kind, size, data, srgb, wrap, true)
    }

    pub(super) fn upload_blocks(
        r: &Renderer,
        kind: Compression,
        size: [u32; 2],
        data: &[u8],
        srgb: bool,
        wrap: [Wrap; 2],
        allow_bc: bool,
    ) -> Result<Self> {
        Self::send_blocks(r.device(), &|bytes, write| r.upload(bytes, || write(r.queue())),
            kind, size, data, srgb, wrap, allow_bc)
    }
    /// `send` runs each write to the queue. Any thread may do this.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn send_blocks(
        device: &w::Device,
        send: &dyn Fn(usize, &dyn Fn(&w::Queue)),
        kind: Compression,
        size: [u32; 2],
        data: &[u8],
        srgb: bool,
        wrap: [Wrap; 2],
        allow_bc: bool,
    ) -> Result<Self> {
        ensure!(
            kind != Compression::Bc5 || !srgb,
            "BC5 requires a linear colour space"
        );
        ensure!(
            size.iter()
                .all(|&n| n > 0 && n <= device.limits().max_texture_dimension_2d),
            "invalid block texture dimensions"
        );
        let [width, height] = size;
        let levels = 32 - width.max(height).leading_zeros();
        let mut mips = vec![];
        let mut remaining = data;
        for level in 0..levels {
            let (x, y) = ((width >> level).max(1), (height >> level).max(1));
            let bytes = kind.level_bytes(x, y);
            let (part, rest) = remaining
                .split_at_checked(bytes)
                .context("truncated BC mip chain")?;
            mips.push((level, x, y, part));
            remaining = rest;
        }
        ensure!(remaining.is_empty(), "trailing BC data");
        let native = allow_bc && size.iter().all(|n| n.is_multiple_of(4))
            && device
                .features()
                .contains(w::Features::TEXTURE_COMPRESSION_BC);
        let format = if native {
            kind.format(srgb)
        } else if srgb {
            w::TextureFormat::Rgba8UnormSrgb
        } else {
            w::TextureFormat::Rgba8Unorm
        };
        let texture = device.create_texture(&w::TextureDescriptor {
            label: Some("block texture"),
            size: w::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, x, y, part) in mips {
            let mut copy = texture.as_image_copy();
            copy.mip_level = level;
            let cols = x.div_ceil(4);
            let expanded;
            let (bytes, stride, w, h) = if native {
                (part, cols * kind.stride(), cols * 4, y.next_multiple_of(4))
            } else {
                expanded = kind.expand(x, y, part).into_raw();
                (expanded.as_slice(), 4 * x, x, y)
            };
            send(bytes.len(), &|queue| queue.write_texture(
                copy,
                bytes,
                w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
                w::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            ));
        }
        Ok(Self {
            view: texture.create_view(&Default::default()),
            size,
            wrap,
            normal_xy: kind == Compression::Bc5,
            compressed_bytes: native.then_some(data.len() as u64),
        })
    }
    pub fn is_compressed(&self) -> bool {
        self.compressed_bytes.is_some()
    }
}
#[test]
fn palette_modes_and_alpha() {
    use Compression::*;
    let mut block = [0u8; 16];
    block[12] = 255;
    assert_eq!(Bc1.decode(&block[8..])[0], [0; 4]);
    block[1] = 255;
    block[2] = 7 | (6 << 3);
    assert_eq!(Bc3.decode(&block)[0], [0, 0, 0, 255]);
    assert_eq!(Bc3.decode(&block)[1], [0; 4]);
    block[0] = 255;
    block[1] = 0;
    block[2] = 2;
    assert_eq!(Bc3.decode(&block)[0][3], 218);
}
