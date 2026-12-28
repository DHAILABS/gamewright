use super::*;
/// All parameters not named in either override list retain their authored
/// defaults. Dynamic pin indices address the four per-frame material signals.
pub struct Instance<'a> {
    pub graph: &'a str,
    pub constants: &'a [(&'a str, f32)],
    pub signals: &'a [(&'a str, usize)],
}
impl<'a> Instance<'a> {
    pub fn new(graph: &'a str) -> Self {
        Self {
            graph,
            constants: &[],
            signals: &[],
        }
    }
}
/// Deduplicate identical material functions and select a preset by instance.x.
/// This path handles opaque and masked materials (including image-backed masks).
pub fn compile_surfaces(
    lib: &mut Library,
    materials: &[Instance<'_>],
    quality: Quality,
    particles: u32,
) -> Result<Plan> {
    ensure!(
        !materials.is_empty() && materials.len() <= 256,
        "expected 1..256 instances"
    );
    let mut functions: Vec<(String, &str)> = Vec::new();
    let mut cases = String::from(
        "fn instance_surface(id:u32,input:GwInputs)->GwSurface{var v=input;switch id{",
    );
    for (index, material) in materials.iter().enumerate() {
        let p = lib.compile_bound(material.graph, quality, 12)?;
        let id = functions
            .iter()
            .position(|(_, source)| *source == material.graph)
            .unwrap_or_else(|| {
                let id = functions.len();
                functions.push((format!("material_{id}"), material.graph));
                id
            });
        let mut values = p.defaults();
        for &(key, value) in material.constants {
            p.set(&mut values, key, value)?;
        }
        let mut args = values.map(|value| format!("f32({value:?})"));
        for &(key, channel) in material.signals {
            ensure!(channel < 4, "channel outside frame signals");
            let pin = p
                .report
                .parameters
                .iter()
                .position(|(name, _)| name == key)
                .with_context(|| format!("unknown material pin {key}"))?;
            args[pin] = format!("input.params[{channel}]");
        }
        cases += &format!(
            "case {index}u:{{v.params=vec4f({});return material_{id}(v);}}\n",
            args.join(",")
        );
    }
    cases += "default:{return GwSurface();}}}\n";
    cases +=
        "fn profile(id:u32)->Profile{return Profile();}fn needs_cutout(id:u32)->bool{return true;}";
    cases += include_str!("stack.wgsl");
    cases += include_str!("stock.wgsl");
    cases += STANDARD_EFFECTS;
    let graphs = functions
        .iter()
        .map(|(name, source)| (name.as_str(), Domain::Surface, *source))
        .collect::<Vec<_>>();
    compile(lib, &graphs, quality, &cases, particles)
}

#[cfg(test)]
mod tests {
    use super::*;
    const MATERIAL: &str = r#"{"nodes":{"gw_r":{"op":"constant","type":"float","value":0.36},"s":{"op":"gltf_pbr","type":"surfaceshader","roughness":"@gw_r","base_color":[0.6,0.5,0.4]}}}"#;
    #[test]
    fn no_game_shader_required() -> Result<()> {
        let mut library = Library::default();
        let mut cold = Instance::new(MATERIAL);
        cold.constants = &[("gw_r", 0.43)];
        let mut live = Instance::new(MATERIAL);
        live.signals = &[("gw_r", 2)];
        let plan = compile_surfaces(&mut library, &[cold, live], Quality::Full, 0)?;
        assert_eq!(plan.code.matches("fn material_0(").count(), 1);
        assert!(!plan.code.contains("fn material_1("));
        assert!(plan.code.contains("input.params[2]"));
        assert_eq!(plan.draws.len(), 8);
        let bad = Instance {
            graph: MATERIAL,
            constants: &[],
            signals: &[("gw_r", 4)],
        };
        assert!(compile_surfaces(&mut library, &[bad], Quality::Full, 0).is_err());
        Ok(())
    }
    #[test]
    fn texture_alpha_reaches_both_depth_passes() -> Result<()> {
        let mask = r#"{"nodes":{"map":{"op":"image","type":"float","file":"mask.png"},"s":{"op":"gltf_pbr","type":"surfaceshader","alpha":"@map","alpha_mode":1}}}"#;
        let plan = compile_surfaces(
            &mut Library::default(),
            &[Instance::new(mask)],
            Quality::Economy,
            300,
        )?;
        assert_eq!(plan.maps.len(), 1);
        let passes = plan
            .draws
            .iter()
            .filter(|d| d.fs == "cutout" && d.slots.contains(&2))
            .count();
        assert_eq!(passes, 2);
        Ok(())
    }
}

#[cfg(test)]
mod integration {
    use super::*;
    use glam::{Mat4, Vec3};
    #[test]
    fn render_rebind_and_invalidate_history() -> Result<()> {
        let mut renderer = crate::renderer::Renderer::headless()?;
        renderer.resize_frame(160, 96);
        let dir = tempfile::tempdir()?;
        let mut bytes = Vec::new();
        for (x, y) in [(-0.75f32, -0.5), (0.75, -0.5), (0., 0.75)] {
            for v in [x, y, 0., 0., 0., -1., x, y, 1., 1., 1., 0., 0., 0., 0.] {
                bytes.extend(v.to_le_bytes());
            }
            bytes.extend([1, 0, 0, 0, 255, 0, 0, 0]);
        }
        std::fs::write(dir.path().join("vertices.bin"), bytes)?;
        std::fs::write(
            dir.path().join("indices.bin"),
            bytemuck::cast_slice(&[0u32, 1, 2]),
        )?;
        let source = r#"{"nodes":{"gw_energy":{"op":"constant","type":"float","value":0.0},
            "heat":{"op":"multiply","type":"color3","in1":[1.0,0.02,0.0],"in2":"@gw_energy"},
            "s":{"op":"gltf_pbr","type":"surfaceshader","emissive":"@heat","base_color":[0.05,0.05,0.05]}}}"#;
        let mut mat = Instance::new(source);
        mat.signals = &[("gw_energy", 0)];
        let plan = compile_surfaces(&mut Library::default(), &[mat], Quality::Full, 0)?;
        let mut cache = PipelineCache::default();
        let mut history = History::default();
        let mut f = Frame {
            view: Mat4::look_at_lh(Vec3::NEG_Z * 2., Vec3::ZERO, Vec3::Y),
            projection: Mat4::perspective_lh(0.98, 160. / 96., 0.03, 100.),
            ..Frame::default()
        };
        let mut scene = Scene::new(&renderer, &mut cache, &plan, dir.path())?;
        let draw =
            |scene: &mut Scene, history: &mut History, frame: &Frame, id: u32| -> Result<_> {
                let uniforms = history.encode(frame, id, [160, 96]);
                let mut enc = renderer
                    .device()
                    .create_command_encoder(&Default::default());
                scene.encode(
                    renderer.queue(),
                    &mut enc,
                    renderer.color_target(),
                    &uniforms,
                    None,
                );
                renderer.queue().submit([enc.finish()]);
                renderer.readback()
            };
        let cold = draw(&mut scene, &mut history, &f, 1)?;
        f.time = 0.02;
        f.parameters[0] = 3.;
        let hot = draw(&mut scene, &mut history, &f, 1)?;
        assert!(hot[(80, 48)].0[0].saturating_sub(cold[(80, 48)].0[0]) > 70);
        f.time = 0.04;
        f.joints[1] = Mat4::from_translation(Vec3::X * 1.3);
        let moved = draw(&mut scene, &mut history, &f, 1)?;
        assert!(moved[(80, 48)].0[0] < hot[(80, 48)].0[0]);
        f.time = 0.;
        f.joints[1] = Mat4::IDENTITY;
        f.parameters[0] = 0.;
        let reset = draw(&mut scene, &mut history, &f, 2)?;
        assert_eq!(cold, reset);
        cache.warm(renderer.device(), &plan)?;
        assert_eq!(cache.len(), 1);
        Ok(())
    }
}
