//! The ground is the authority for dimensions. Reject other encodings before
//! allocating pixels. In particular, an RGB file has no wetness channel.
use png::{BitDepth, ColorType, Decoder};
use std::{fs::File, io::BufReader, path::Path};

pub(super) fn read(path: &Path, width: usize, depth: usize) -> Result<Vec<[u8; 4]>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    decode(BufReader::new(file), width, depth)
}

fn decode(
    src: impl std::io::BufRead + std::io::Seek,
    width: usize,
    depth: usize,
) -> Result<Vec<[u8; 4]>, String> {
    let mut reader = Decoder::new(src).read_info().map_err(|e| e.to_string())?;
    let info = reader.info();
    if (info.width as usize, info.height as usize) != (width, depth) {
        return Err(format!(
            "expected {width}x{depth}, got {}x{}",
            info.width, info.height
        ));
    }
    if info.bit_depth != BitDepth::Eight
        || !matches!(info.color_type, ColorType::Rgb | ColorType::Rgba)
        || info.animation_control.is_some()
    {
        return Err("expected a single 8-bit RGB or RGBA PNG".into());
    }
    let stride = info.color_type.samples();
    let mut bytes = vec![0; width * depth * stride];
    reader.next_frame(&mut bytes).map_err(|e| e.to_string())?;
    reader.finish().map_err(|e| e.to_string())?;
    Ok(bytes
        .chunks_exact(stride)
        .map(|p| [p[0], p[1], p[2], p.get(3).copied().unwrap_or(0)])
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn png(colour: ColorType, depth: BitDepth) -> Cursor<Vec<u8>> {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, 2, 2);
        encoder.set_color(colour);
        encoder.set_depth(depth);
        let count = 4 * colour.samples() * if depth == BitDepth::Eight { 1 } else { 2 };
        {
            let mut writer = encoder.write_header().unwrap();
            writer
                .write_image_data(&(0..count as u8).collect::<Vec<_>>())
                .unwrap();
        }
        Cursor::new(data)
    }

    #[test]
    fn preserves_grid_order_and_treats_missing_alpha_as_dry() {
        let pixels = decode(png(ColorType::Rgb, BitDepth::Eight), 2, 2).unwrap();
        assert_eq!(
            pixels,
            [[0, 1, 2, 0], [3, 4, 5, 0], [6, 7, 8, 0], [9, 10, 11, 0]]
        );
        let pixels = decode(png(ColorType::Rgba, BitDepth::Eight), 2, 2).unwrap();
        assert_eq!(pixels[2], [8, 9, 10, 11]);
    }

    #[test]
    fn rejects_wrong_grid_and_format() {
        assert!(decode(png(ColorType::Rgb, BitDepth::Eight), 1, 4).is_err());
        assert!(decode(png(ColorType::Grayscale, BitDepth::Eight), 2, 2).is_err());
        assert!(decode(png(ColorType::Rgba, BitDepth::Sixteen), 2, 2).is_err());
        let mut truncated = png(ColorType::Rgba, BitDepth::Eight);
        truncated.get_mut().truncate(50);
        assert!(decode(truncated, 2, 2).is_err());
    }
}
