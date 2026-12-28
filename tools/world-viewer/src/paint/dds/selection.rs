//! Checked byte offsets and a bounded tail of an authored mip chain.
use anyhow::Context;
use super::*;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct MipSelection {
    pub first: u32,
    pub size: [u32; 2],
    pub native_bc: bool,
    pub payload_bytes: u64,
    pub decode_peak_bytes: u64,
    offset: usize,
}
impl Dds<'_> {
    pub fn first_for_side(&self, side: u32) -> Result<u32> {
        (0..self.mip_count())
            .find(|i| self.size.iter().all(|v| (v >> i).max(1) <= side))
            .ok_or_else(|| anyhow::anyhow!("no DDS level fits {side}px"))
    }

    /// Estimate the selected destination and largest single fallback decode.
    /// Queued writes have a separate lifetime and must be budgeted by the caller.
    pub fn selection(&self, first: u32, bc: bool) -> Result<MipSelection> {
        ensure!(first < self.mip_count(), "mip index out of range");
        let size = self.size.map(|n| (n >> first).max(1));
        let offset = self
            .blocks
            .len()
            .checked_sub(chain_bytes(self.kind, size))
            .context("invalid mip offset")?;
        let native_bc = bc && size.iter().all(|n| n.is_multiple_of(4));
        let bytes = |i: u32| {
            size.iter()
                .map(|v| u64::from((v >> i).max(1)))
                .product::<u64>()
                * 4
        };
        let (payload_bytes, decode_peak_bytes) = if native_bc {
            ((self.blocks.len() - offset) as u64, 0)
        } else {
            ((0..levels(size)).map(bytes).sum(), bytes(0))
        };
        Ok(MipSelection {
            first,
            size,
            native_bc,
            payload_bytes,
            decode_peak_bytes,
            offset,
        })
    }

    /// Drop higher levels before GPU allocation and retain the rest verbatim on BC hardware.
    pub fn upload_from(&self, r: &Renderer, wrap: [Wrap; 2], first: u32) -> Result<Paint> {
        let bc = r
            .device()
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let plan = self.selection(first, bc)?;
        self.upload_selection(r, wrap, plan)
    }

    /// Search progressively smaller tails, including the 1x1 fallback. Failure
    /// reserves nothing and leaves the current asset in place.
    pub fn upload_bounded(
        &self,
        r: &Renderer,
        wrap: [Wrap; 2],
        side: u32,
        gpu_bytes: u64,
        decode_bytes: u64,
        allow_bc: bool,
    ) -> Result<(Paint, MipSelection)> {
        let bc = allow_bc
            && r.device()
                .features()
                .contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let first = self.first_for_side(side.min(r.device().limits().max_texture_dimension_2d))?;
        for i in first..self.mip_count() {
            let plan = self.selection(i, bc)?;
            if plan.payload_bytes <= gpu_bytes && plan.decode_peak_bytes <= decode_bytes {
                return Ok((self.upload_selection(r, wrap, plan)?, plan));
            }
        }
        bail!("DDS tail exceeds destination or decode budget")
    }

    /// As `upload_from`, away from the renderer's thread.
    pub(in crate::paint) fn upload_elsewhere(&self, d: &wgpu::Device, q: &wgpu::Queue, wrap: [Wrap; 2], first: u32) -> Result<Paint> {
        let p = self.selection(first, d.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC))?;
        Paint::send_blocks(d, &|_, write| write(q), self.kind, p.size, &self.blocks[p.offset..], self.srgb, wrap, p.native_bc)
    }

    fn upload_selection(&self, r: &Renderer, wrap: [Wrap; 2], p: MipSelection) -> Result<Paint> {
        Paint::upload_blocks(
            r,
            self.kind,
            p.size,
            &self.blocks[p.offset..],
            self.srgb,
            wrap,
            p.native_bc,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn tail_matches_authored_levels_for_all_shapes() {
        for (width, height) in [(1, 1), (1, 17), (7, 9), (32, 16), (31, 4)] {
            for usage in [Usage::Colour, Usage::Normal, Usage::Orm] {
                let image = RgbaImage::from_fn(width, height, |x, y| {
                    Rgba([
                        x as u8,
                        y as u8,
                        255,
                        if usage == Usage::Colour { 128 } else { 255 },
                    ])
                });
                let bytes = cook(&image, usage).unwrap();
                let d = Dds::parse(&bytes).unwrap();
                for i in 0..d.mip_count() {
                    let plan = d.selection(i, true).unwrap();
                    let [x, y] = plan.size;
                    let raw = &d.blocks[plan.offset..];
                    assert_eq!(raw.len(), chain_bytes(d.kind, plan.size));
                    assert_eq!(
                        d.kind.expand(x, y, &raw[..d.kind.level_bytes(x, y)]),
                        d.decode(i).unwrap()
                    );
                    let p = d.selection(i, false).unwrap();
                    assert_eq!(p.decode_peak_bytes, 4 * x as u64 * y as u64);
                    assert!(!p.native_bc);
                }
                assert!(d.selection(d.mip_count(), true).is_err());
                assert!(d.first_for_side(0).is_err());
                assert!(Dds::parse(&bytes[0..bytes.len() - 1]).is_err());
            }
        }
    }

    #[test]
    fn exact_live_level_is_shared_and_software_decode_is_bounded() {
        let mut r = Renderer::headless().unwrap();
        if r.is_compact() {
            return;
        }
        let image = RgbaImage::from_pixel(32, 16, Rgba([1, 2, 3, 255]));
        let t = gw_assets::Texture {
            bytes: cook(&image, Usage::Colour).unwrap(),
            wrap: [Wrap::Repeat; 2],
        };
        let d = Dds::parse(&t.bytes).unwrap();
        let (p, plan) = d.upload_bounded(&r, t.wrap, 32, 44, 32, false).unwrap();
        assert_eq!(p.size(), [4, 2]);
        assert_eq!(plan.payload_bytes, 44);
        assert_eq!(p.bytes(), 44);
        assert!(d.upload_bounded(&r, t.wrap, 32, 3, 32, false).is_err());
        let m = gw_assets::Material {
            base: Some(0),
            ..Default::default()
        };
        let load = |r: &mut Renderer, side| {
            crate::paint::limit_scenery(r, Some(side));
            crate::paint::load(r, std::slice::from_ref(&m), std::slice::from_ref(&t)).unwrap()
        };
        let a = load(&mut r, 16);
        let b = load(&mut r, 20);
        assert_eq!(crate::paint::tile_stats(&r).uploads, 1);
        let c = load(&mut r, 8);
        assert_eq!(crate::paint::tile_stats(&r).resident, 2);
        drop((a, b, c));
        assert_eq!(crate::paint::tile_stats(&r).resident, 0);
        let bad = gw_assets::Material {
            normal: Some(0),
            ..Default::default()
        };
        assert!(crate::paint::load(&r, &[bad], &[t]).is_err());
    }
}
