//! Versioned WebGPU payloads. Geometry and decoded images are shared by the
//! two tiers. The JavaScript reader constructs byte views into one download.
use super::*;
use std::collections::BTreeSet;

impl Recipe {
    /// Cook a complete WebGPU scene for cinema/web.js without a GPU. Serve
    /// the returned bytes with transport compression. The game supplies poses.
    pub fn web_bundle(&self, root: &Path) -> Result<Vec<u8>> {
        self.web_bundle_with_effects(root, STANDARD_EFFECTS)
    }

    /// Apply the same game module to both tiers of the portable scene.
    pub fn web_bundle_with_effects(&self, root: &Path, effects: &str) -> Result<Vec<u8>> {
        let mesh = MeshData::read(root)?;
        let mut blocks = vec![
            ("vertices".to_string(), mesh.vertices),
            ("indices".to_string(), mesh.elements),
        ];
        let mut maps = BTreeSet::new();
        for (name, quality) in [("full", Quality::Full), ("economy", Quality::Economy)] {
            let (mut plan, _) = self.compile_with_effects(quality, effects)?;
            check_slots(mesh.required_slots, &plan)?;
            if plan.instanced && name == "full" {
                blocks.push(("cull".to_owned(), include_bytes!("cull.wgsl").to_vec()));
            }
            for (file, _) in &mut plan.maps {
                // Namespace images independently of geometry and plans.
                maps.insert(file.clone());
                *file = format!("image/{file}");
            }
            blocks.push((name.to_string(), serde_json::to_vec(&plan)?));
        }
        for name in maps {
            let img = image::open(recipe::asset(root, &name)?)
                .with_context(|| format!("decode {name}"))?
                .into_rgba8();
            let mut data = Vec::with_capacity(img.len() + 8);
            data.extend(img.width().to_le_bytes());
            data.extend(img.height().to_le_bytes());
            data.extend(img.as_raw());
            blocks.push((format!("image/{name}"), data));
        }
        let lengths: Vec<_> = blocks.iter().map(|(k, v)| (k, v.len())).collect();
        let header = serde_json::to_vec(&lengths)?;
        let size = 12 + header.len() + lengths.iter().map(|e| e.1).sum::<usize>();
        ensure!(size <= u32::MAX as usize, "bundle exceeds 4 GiB");
        let mut bytes = Vec::with_capacity(size);
        bytes.extend(b"GWC1");
        bytes.extend(((gw_spatial::cinema::FLOATS * 4) as u32).to_le_bytes());
        bytes.extend((header.len() as u32).to_le_bytes());
        bytes.extend(header);
        for (_, block) in blocks {
            bytes.extend(block);
        }
        Ok(bytes)
    }
}
