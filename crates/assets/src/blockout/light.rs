//! Fixed outdoor light and thin layers of air over the metre grid.
use super::environment::{Environment, Mist, Shaft, Sun, positive, powered};
use crate::zone_ground::Ground;
use std::{fs::File, io::BufReader, path::Path};

#[derive(Debug, PartialEq)]
pub struct ZoneLight {
    pub sun: Option<Sun>,
    pub bake: bool,
    pub breaks: Option<Vec<u8>>,
    pub shafts: Vec<Shaft>,
    pub mist: Vec<Mist>,
}

impl Environment {
    pub(super) fn validate_light(&self, terrain: bool) -> Result<(), String> {
        if let Some(s) = self.sun
            && (!(0.0..=360.).contains(&s.bearing)
                || !(0.0..=90.).contains(&s.elevation)
                || !powered(s.colour, s.strength))
        {
            return Err("sun needs bearing 0..360, elevation 0..90 and non-negative colour and strength".into());
        }
        if !terrain && (self.light.is_some() || !self.mist.is_empty()) {
            return Err("light and mist require terrain".into());
        }
        if let Some(light) = &self.light {
            if light
                .breaks
                .as_ref()
                .is_some_and(|name| name.is_absolute() || name.to_string_lossy().trim().is_empty())
            {
                return Err("light.breaks needs a relative grey PNG path".into());
            }
            if light.shafts.len() > 12 {
                return Err("light.shafts allows at most 12 cones".into());
            }
            for (i, s) in light.shafts.iter().enumerate() {
                if !s.at.into_iter().all(f32::is_finite)
                    || glam::Vec3::from(s.toward).try_normalize().is_none()
                    || !positive(s.radius)
                    || !positive(s.length)
                    || !powered(s.colour, s.strength)
                {
                    return Err(format!(
                        "light.shafts[{i}] needs finite at, nonzero toward, positive radius and length and non-negative colour and strength"
                    ));
                }
            }
        }
        for (i, m) in self.mist.iter().enumerate() {
            if m.line.len() < 2
                || m.line.iter().flatten().any(|p| !p.is_finite())
                || m.line
                    .windows(2)
                    .any(|w| !positive(glam::Vec2::from(w[0]).distance(w[1].into())))
                || !m.height.is_finite()
                || !positive(m.thickness)
                || !positive(m.width)
                || !powered(m.colour, m.density)
            {
                return Err(format!(
                    "mist[{i}] needs a line of distinct consecutive XZ points, finite height, positive thickness and width and non-negative colour and density"
                ));
            }
        }
        Ok(())
    }

    pub(super) fn load_light(&self, ground: &Ground) -> Result<Option<ZoneLight>, String> {
        let bake = self.light.is_some()
            || self.sun.is_some()
            || self.air.is_some()
            || self.bounce.is_some();
        if !bake && self.mist.is_empty() {
            return Ok(None);
        }
        let light = self.light.as_ref();
        let breaks = light
            .and_then(|l| l.breaks.as_ref())
            .map(|path| {
                decode_breaks(path, ground.width, ground.depth)
                    .map_err(|e| format!("environment.light.breaks {}: {e}", path.display()))
            })
            .transpose()?;
        Ok(Some(ZoneLight {
            sun: self.sun,
            bake,
            breaks,
            shafts: light.map(|l| l.shafts.clone()).unwrap_or_default(),
            mist: self.mist.clone(),
        }))
    }
}

fn decode_breaks(path: &Path, width: usize, depth: usize) -> Result<Vec<u8>, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut reader = png::Decoder::new(BufReader::new(file))
        .read_info()
        .map_err(|e| e.to_string())?;
    let info = reader.info();
    if info.width as usize != width
        || info.height as usize != depth
        || info.color_type != png::ColorType::Grayscale
        || info.bit_depth != png::BitDepth::Eight
        || info.animation_control.is_some()
        || info.trns.is_some()
    {
        return Err(format!(
            "expected an 8-bit grey PNG, {width} × {depth}, without alpha"
        ));
    }
    let mut bytes = vec![0; width * depth];
    reader.next_frame(&mut bytes).map_err(|e| e.to_string())?;
    reader.finish().map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn light_contract() {
        let shaft = json!({"at":[0,240,0],"toward":[0.2,-1,0.1],"radius":6,
            "length":260,"colour":[1,0.9,0.7],"strength":0.4});
        let mist = json!({"line":[[-300,100],[-100,160]],"height":12,"thickness":6,
            "width":60,"density":0.6,"colour":[0.6,0.65,0.66]});
        let mut data = json!({"sun":{"bearing":90,"elevation":0,"colour":[1,1,1],"strength":1},
            "light":{"breaks":"look/breaks.png","shafts":vec![shaft.clone();12]},"mist":[mist]});
        let parse = |data| serde_json::from_value::<Environment>(data).unwrap();
        let env = parse(data.clone());
        assert!(env.validate_light(true).is_ok());
        assert!(env.validate_light(false).is_err());
        assert!(glam::Vec3::from(env.sun.unwrap().direction()).abs_diff_eq(glam::Vec3::X, 1e-6));
        data["light"]["breaks"] = json!("/tmp/absolute.png");
        assert!(parse(data.clone()).validate_light(true).is_err());
        data["light"]["breaks"] = json!("look/breaks.png");
        data["light"]["shafts"].as_array_mut().unwrap().push(shaft);
        assert!(parse(data.clone()).validate_light(true).is_err());
        data["light"]["shafts"].as_array_mut().unwrap().pop();
        data["light"]["shafts"][0]["toward"] = json!([0, 0, 0]);
        assert!(parse(data.clone()).validate_light(true).is_err());
        data["light"]["shafts"] = json!([]);
        data["mist"][0]["line"] = json!([[1, 1], [1, 1]]);
        assert!(parse(data.clone()).validate_light(true).is_err());
        data["light"]["break"] = json!(1);
        assert!(serde_json::from_value::<Environment>(data).is_err());
    }

    #[test]
    fn light_png_is_one_grey_sample_per_cell() {
        let path = std::env::temp_dir().join(format!("gw-breaks-{}.png", std::process::id()));
        let write = |colour, bytes: &[u8]| {
            let mut encoder = png::Encoder::new(File::create(&path).unwrap(), 2, 2);
            encoder.set_color(colour);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(bytes)
                .unwrap();
        };
        write(png::ColorType::Grayscale, &[0, 128, 255, 4]);
        assert_eq!(decode_breaks(&path, 2, 2).unwrap(), [0, 128, 255, 4]);
        assert!(decode_breaks(&path, 1, 4).is_err());
        write(png::ColorType::Rgb, &[10; 12]);
        assert!(decode_breaks(&path, 2, 2).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
