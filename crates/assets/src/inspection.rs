//! Metadata for embedded animation tracks, independent of the sample clock.
use serde_json::{Value, json};

pub fn inspect_glb(bytes: &[u8]) -> Result<Value, String> {
    let file = gltf::Gltf::from_slice(bytes).map_err(|e| e.to_string())?;
    let has_skin = crate::skin::is_skinned(bytes)?;
    let mut result = if has_skin {
        let mut skin = crate::skin::Skin::default();
        skin.append(bytes, |_, color| color)?;
        let joints = skin.joint_names();
        let mut lo = glam::Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        for v in &skin.vertices {
            let p = glam::Vec3::from_slice(&v[0]);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        json!({"version":1,"kind":"skinned","triangles":skin.indices.len()/3,
            "bounds":(!skin.vertices.is_empty()).then(||[lo.to_array(),hi.to_array()]),
            "joints":joints,"joint_count":joints.len(),"morphs":skin.morphs.len(),
            "clips":file.animations().map(|a|a.name().unwrap_or_default()).collect::<Vec<_>>()})
    } else {
        let mut info = crate::Asset::from_glb(bytes)?.inspect();
        info["kind"] = json!("rigid");
        info
    };
    let mut animations = Vec::new();
    for a in file.animations() {
        let mut end = 0_f32;
        let mut start = f32::INFINITY;
        for sampler in a.samplers() {
            let acc = sampler.input();
            if acc.dimensions() != gltf::accessor::Dimensions::Scalar
                || acc.data_type() != gltf::accessor::DataType::F32
            {
                return Err(format!("animation {} needs float key times", a.index()));
            }
            let times = gltf::accessor::Iter::<f32>::new(acc, |b| {
                if b.index() == 0 {
                    file.blob.as_deref()
                } else {
                    None
                }
            })
            .ok_or_else(|| format!("animation {} has unreadable key times", a.index()))?;
            let mut prior = -1.;
            for time in times {
                if !time.is_finite() || time < 0. || time <= prior {
                    return Err(format!("animation {} has invalid key times", a.index()));
                }
                prior = time;
                start = start.min(time);
                end = end.max(time);
            }
        }
        if !start.is_finite() {
            return Err(format!("animation {} has no keys", a.index()));
        }
        animations.push(json!({"index":a.index(),"name":a.name().unwrap_or_default(),
            "start_seconds":start,"end_seconds":end,"duration_seconds":end-start,"channels":a.channels().count()}));
    }
    result["animations"] = json!(animations);
    Ok(result)
}
