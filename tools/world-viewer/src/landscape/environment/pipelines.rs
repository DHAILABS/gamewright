//! Mirror wgpu-hal 24's Vulkan stage compilation without a GPU or a draw.
use super::{Disabled, w};
use super::super::{ribbons, shader_with};
use w::naga::{back::{pipeline_constants::process_overrides, spv}, front::wgsl,
              valid::{Capabilities, ValidationFlags, Validator}};

fn stages(src: &str) -> usize {
    let module = wgsl::parse_str(src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
    let info = Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
    let compilation = w::PipelineCompilationOptions::default();
    for ep in &module.entry_points {
        let (m,i) = process_overrides(&module,&info,compilation.constants)
            .unwrap_or_else(|e| panic!("{} pipeline constants: {e:?}",ep.name));
        let pipeline = spv::PipelineOptions { shader_stage: ep.stage, entry_point: ep.name.clone() };
        spv::write_vec(&m,&i,&Default::default(),Some(&pipeline))
            .unwrap_or_else(|e| panic!("{} SPIR-V: {e:?}",ep.name));
    }
    module.entry_points.len()
}

#[test]
fn daylight_vulkan_pipeline_switch_matrix() {
    let keys = ["air","soft","bounce","curve","banks","mist","shader"];
    let mut total = 0;
    for mask in 0..1<<keys.len() {
        let list = keys.iter().enumerate().filter_map(|(i,k)| (mask & (1<<i)!=0).then_some(*k))
            .collect::<Vec<_>>().join(",");
        let off = Disabled::parse(&list);
        let w::ShaderSource::Wgsl(src) = shader_with(&off).source else { unreachable!() };
        total += stages(&src);
        total += stages(&off.specialize(include_str!("../../post.wgsl").into()));
        // Also compile legacy sheets for a plan with no air key.
        total += stages(&ribbons::shader_source(&off,false));
        if !off.air { total += stages(&ribbons::shader_source(&off,true)); }
    }
    println!("{total} Vulkan stage checks across {} switch combinations",1<<keys.len());
}
