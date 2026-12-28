//! With a fixed sun, reuse the raw far-shadow binding and the first matrix
//! column. Painted surfaces already use all 16 fragment textures.
use super::{Landscape, Renderer, Vec3, ribbons, w, DeviceExt};
use gw_assets::{blockout::light::ZoneLight, zone_ground::Ground};

pub(crate) struct Daylight {
    pub(super) direction: Option<Vec3>,
    pub(super) grid: Option<[f32; 4]>,
    pub(super) air: Option<ribbons::Pass>,
}

// Binding 14 also accepts unfilterable depth. Cache all four corners in a
// single texel so one bilinear air sample costs one load, even at row wraps.
// Smooth the ground projection first: a thin post should not cast a hard
// vertical stripe through the full column of fog above it.
fn air_quads(pixels: &[[u8;4]], width: usize) -> Vec<[u8;4]> {
    let mut sun: Vec<u8> = pixels.iter().map(|p| p[0]).collect();
    let mut temp = vec![0; sun.len()];
    for (stride, len) in [(1, width), (width, sun.len()/width)] {
        for (i, v) in temp.iter_mut().enumerate() {
            let x = i / stride % len;
            let left = |d| sun[i - stride*x.min(d)] as u16;
            let right = |d| sun[i + stride*(len-1-x).min(d)] as u16;
            *v = ((left(2) + right(2) + 4*(left(1)+right(1)) + 6*sun[i] as u16 + 8) / 16) as u8;
        }
        std::mem::swap(&mut sun, &mut temp);
    }
    (0..sun.len()).map(|i| {
        let dx = usize::from(i%width+1 < width);
        let dz = if i+width < sun.len() { width } else { 0 };
        [sun[i], sun[i+dx], sun[i+dz], sun[i+dz+dx]]
    }).collect()
}

// At the far plane, metre-scale shadows project as straight streaks
// rising from the horizon. Integrate them over broad sky footprints.
// The coarse quads follow the full grid in the same texture layer.
fn sky_quads(pixels: &[[u8;4]], width: usize) -> Vec<[u8;4]> {
    let height = pixels.len()/width;
    let (w,h) = (width.min(16),height.min(16));
    let mut bins = vec![(0u32,0u32);w*h];
    for (i,p) in pixels.iter().enumerate() {
        let (x,z) = ((i%width)*w/width,(i/width)*h/height);
        let bin = &mut bins[z*w+x];
        bin.0 += u32::from(p[0]);
        bin.1 += 1;
    }
    let means: Vec<_> = bins.into_iter().map(|(sum,n)| [((sum+n/2)/n) as u8;4]).collect();
    air_quads(&means,w)
}

#[test]
fn daylight_sky_averages_shadow_columns() {
    let stripes: Vec<_> = (0..1024).map(|i| [if i%2==0 {255} else {0};4]).collect();
    assert_eq!(sky_quads(&stripes,32),vec![[128;4];256]);
    assert_eq!(sky_quads(&[[17;4];23],1),vec![[17;4];16]);
}

impl Landscape {
    pub(crate) fn clear_daylight(&mut self, r: &Renderer) {
        self.daylight = None;
        let Some(full) = self.full.as_deref_mut() else { return };
        full.bindings.terrain_light = None;
        if full.bindings.baked.take().is_some() {
            self.rebind_surfaces(r.device());
        }
    }

    pub(crate) fn install_daylight(&mut self, r: &Renderer, g: &Ground, light: &ZoneLight,
                                  direction: Option<Vec3>, pixels: Option<Vec<[u8; 4]>>,
                                  fill: Option<Vec<[u8;4]>>) {
        let Some(full) = self.full.as_deref_mut() else { return };
        full.bindings.terrain_light = None;
        let grid = pixels.map(|mut data| {
            // Ground has a free texture slot. Keep its two bilinear fields in
            // grid order, leaving the packed shadow/air binding used by models
            // alone. The terrain colour texture already requires this XY extent.
            if super::ground_shader::active().far() && !full.bindings.compact {
                let texture = r.device().create_texture(&w::TextureDescriptor {
                    label: Some("Filtered terrain daylight"),
                    size: w::Extent3d { width:g.width as u32, height:g.depth as u32,
                        depth_or_array_layers:1+u32::from(fill.is_some()) },
                    dimension: w::TextureDimension::D2,
                    mip_level_count: 1, sample_count: 1,
                    format: w::TextureFormat::Rgba8Unorm,
                    usage: w::TextureUsages::TEXTURE_BINDING | w::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                for (z,layer) in std::iter::once(&data).chain(fill.iter()).enumerate() {
                    let mut dst=texture.as_image_copy();
                    dst.origin.z=z as u32;
                    r.queue().write_texture(dst,bytemuck::cast_slice(layer),w::TexelCopyBufferLayout {
                        offset:0, bytes_per_row:Some(4*g.width as u32), rows_per_image:None,
                    },w::Extent3d { depth_or_array_layers:1, ..texture.size() });
                }
                full.bindings.terrain_light = Some(texture.create_view(&w::TextureViewDescriptor {
                    dimension:Some(w::TextureViewDimension::D2Array), ..Default::default()
                }));
            }
            // Linear packing also fits long narrow zones (up to a million cells).
            let air = self.environment.as_ref().and_then(|p| p.env.air)
                .map(|_| {
                    let mut layer = air_quads(&data, g.width);
                    layer.extend(sky_quads(&data, g.width));
                    layer
                });
            let rows = air.as_ref().map_or(data.len(),Vec::len).div_ceil(1024);
            data.resize(rows * 1024, [255;4]);
            for layer in [air,fill].into_iter().flatten() {
                let end = data.len() + rows * 1024;
                data.extend(layer);
                data.resize(end, [0;4]);
            }
            let layers = data.len() / (rows * 1024);
            let texture = r.device().create_texture_with_data(
                r.queue(),
                &w::TextureDescriptor {
                    label: Some("Baked sun and sky"),
                    size: w::Extent3d { width: 1024, height: rows as u32, depth_or_array_layers: layers as u32 },
                    dimension: w::TextureDimension::D2,
                    mip_level_count: 1, sample_count: 1,
                    format: w::TextureFormat::Rgba8Unorm,
                    usage: w::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                w::util::TextureDataOrder::LayerMajor,
                bytemuck::cast_slice(&data),
            );
            full.bindings.baked = Some(texture.create_view(&w::TextureViewDescriptor {
                dimension: Some(w::TextureViewDimension::D2Array),
                ..Default::default()
            }));
            [g.origin[0] as f32, g.origin[1] as f32, g.width as f32, g.depth as f32]
        });
        if grid.is_some() { self.rebind_surfaces(r.device()); }
        let Some(full) = self.full.as_deref() else { return };
        self.daylight = Some(Daylight {
            direction,
            grid,
            air: ribbons::Pass::new(r, light, grid.is_some() && self.environment.as_ref().is_some_and(|p| p.env.air.is_some()), &full.bindings),
        });
    }
}

#[test]
fn daylight_air_quads_filter_in_grid_space_and_preserve_constant_masks() {
    assert_eq!(air_quads(&[[41;4]; 7], 1), [[41;4]; 7]);
    let mut pixels = [[0;4]; 36];
    pixels[5][0] = 255;
    let q = air_quads(&pixels, 6);
    assert_eq!(q[6], [0;4]);
    assert_eq!(q[5][0], q[4][1]);
    assert_eq!(q[5][2], q[11][0]);
    assert_eq!(q[4][3], q[11][0]);
    assert!(q[5][0] > q[4][0] && q[4][0] > 0);
}
