//! Source-level terrain switches for driver bisection. A uniform branch still
//! makes the driver compile both arms. Keep the source and auto layout in sync
//! even when surfaces are replaced after the initial pipeline creation.
use std::sync::OnceLock;

const FEATURES: [&str;9] = ["vary","contact","warp","contrast","haze_detail","sampler",
                            "far","march","tiles"];

#[derive(Clone, Copy)]
pub(super) struct Features([bool;FEATURES.len()]);

pub(super) fn active() -> Features {
    static OPTIONS: OnceLock<Features> = OnceLock::new();
    *OPTIONS.get_or_init(|| {
        let off = std::env::var("GW_GROUND_OFF").unwrap_or_default();
        Features::parse(&off)
    })
}

impl Features {
    fn parse(off: &str) -> Self {
        let mut enabled = [true;FEATURES.len()];
        for name in off.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if name=="all" {
                enabled.fill(false);
            } else if let Some(i) = FEATURES.iter().position(|&s|s==name) {
                enabled[i] = false;
            } else {
                eprintln!("GW_GROUND_OFF ignoring unknown feature {name:?}");
            }
        }
        Self(enabled)
    }

    fn enabled(self, name: &str) -> bool {
        if name=="any" { return self.0.contains(&true); }
        self.0[FEATURES.iter().position(|&s|s==name).expect("unknown ground shader marker")]
    }

    pub(super) fn contact(self) -> bool { self.enabled("contact") }
    pub(super) fn far(self) -> bool { self.enabled("far") }
    pub(super) fn sampler(self) -> bool { self.enabled("sampler") }

    // Ordinary WGSL is the enabled variant. Lines starting with //%old
    // supply the original code for the disabled variant of the innermost
    // block. Unrelated shader text passes through byte for byte.
    pub(super) fn assemble(self, source: &str) -> String {
        let mut out = String::with_capacity(source.len());
        let mut stack = Vec::new();
        let mut emit = true;
        for line in source.split_inclusive('\n') {
            if let Some(name) = line.strip_prefix("//%if ") {
                stack.push(emit);
                emit &= self.enabled(name.trim());
            } else if line.trim_end()=="//%end" {
                emit = stack.pop().expect("unmatched ground shader marker");
            } else if let Some(fallback) = line.strip_prefix("//%old ") {
                if !emit && stack.last()==Some(&true) { out.push_str(fallback); }
            } else if emit {
                out.push_str(line);
            }
        }
        assert!(stack.is_empty(),"unclosed ground shader marker");
        if !self.sampler() { out = out.replace("ground_sampler","decal_sampler"); }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use naga::valid::{Capabilities, ValidationFlags, Validator};

    /// How often `target` ends up in `block` once every call is copied in.
    fn copies(module: &naga::Module, block: &naga::Block, target: &str) -> usize {
        use naga::Statement as S;
        block.iter().map(|s| match s {
            S::Call { function, .. } => {
                let f = &module.functions[*function];
                usize::from(f.name.as_deref()==Some(target)) + copies(module,&f.body,target)
            }
            S::Block(b) => copies(module,b,target),
            S::If { accept, reject, .. } => copies(module,accept,target)+copies(module,reject,target),
            S::Switch { cases, .. } => cases.iter().map(|c| copies(module,&c.body,target)).sum(),
            S::Loop { body, continuing, .. } => copies(module,body,target)+copies(module,continuing,target),
            _ => 0,
        }).sum()
    }

    /// Shader compilers copy a function in at every call. Three calls of
    /// shade_lit once made each model program take 40 seconds to compile on a
    /// Mac, and a cold compile here five times longer.
    #[test]
    fn model_programs_contain_their_lighting_once() {
        let src = Features::parse("").assemble(&super::super::shader_template());
        let module = naga::front::wgsl::parse_str(&src).unwrap();
        let mut checked = 0;
        for e in &module.entry_points {
            let n = copies(&module,&e.function.body,"shade_lit");
            assert!(n<=1,"{} contains shade_lit {n} times",e.name);
            checked += n;
        }
        assert!(checked>=8,"only {checked} programs use shade_lit; was it renamed?");
    }

    #[test]
    fn ground_shader_variants() {
        // The simple lighting's shader is its own file; a fault in it would only show at a start.
        let simple = naga::front::wgsl::parse_str(crate::landscape::compact::SOURCE)
            .unwrap_or_else(|e|panic!("{}",e.emit_to_string(crate::landscape::compact::SOURCE)));
        Validator::new(ValidationFlags::all(),Capabilities::all()).validate(&simple)
            .unwrap_or_else(|e|panic!("{}",e.emit_to_string(crate::landscape::compact::SOURCE)));
        let template = super::super::shader_template();
        let all_off = Features::parse("all").assemble(&template);
        assert_eq!(all_off,Features::parse(&FEATURES.join(", ")).assemble(&template));
        if let Some(file) = std::env::var_os("GW_GROUND_REFERENCE") {
            assert!(all_off==std::fs::read_to_string(file).unwrap(),"all-off changed the reference shader");
        }
        for bits in 0..1<<FEATURES.len() {
            let off = FEATURES.iter().enumerate().filter_map(|(i,&name)|
                (bits & (1<<i) != 0).then_some(name)).collect::<Vec<_>>().join(",");
            let options = Features::parse(&off);
            let src = options.assemble(&template);
            assert!(!src.contains("//%"));
            for (i,marker) in ["fn ground_taps(","ground_contact","let warp=vec2f(cloud_noise",
                                "let gain=mix(inverseSqrt","let amount=haze_stop(actual","ground_sampler",
                                "var terrain_light:", "fn march_height(", "fn visible_feather("]
                                .iter().enumerate() {
                assert_eq!(src.contains(marker),bits & (1<<i)==0,"{off}: {marker}");
            }
            let module = naga::front::wgsl::parse_str(&src)
                .unwrap_or_else(|e|panic!("{off}: {}",e.emit_to_string(&src)));
            let info = Validator::new(ValidationFlags::all(),Capabilities::all()).validate(&module)
                .unwrap_or_else(|e|panic!("{off}: {}",e.emit_to_string(&src)));
            let mut full = vec![0,1,2,3,4,7,8,9,10,11,12,13,14,15,20,21];
            let mut compact = vec![0,1,2,3,4,14,20,21];
            let mut distant = vec![0,12,14,20,21];
            if options.sampler() {
                full.push(22);
                compact.push(22);
                distant.push(22);
            } else { compact.insert(5,12); }
            if options.contact() { full.push(23); compact.push(23); }
            if options.far() { full.push(24); distant.push(24); }
            for (name,expected,sky) in [
                ("fs",full.clone(),vec![0,1]),
                ("fs_zone",full,vec![0,1]),
                ("compact_ground",compact,vec![0,1]),
                ("fs_zone_far",distant,vec![]),
                ("vs_zone_far",vec![0],vec![]),
            ] {
                if name.ends_with("_far") && !options.far() {
                    assert!(!module.entry_points.iter().any(|p|p.name==name));
                    continue;
                }
                let index = module.entry_points.iter().position(|p|p.name==name).unwrap();
                let uses = info.get_entry_point(index);
                let mut bindings = [Vec::new(), Vec::new()];
                for (handle,g) in module.global_variables.iter() {
                    if !uses[handle].is_empty() && let Some(b) = &g.binding {
                        bindings[b.group as usize].push(b.binding);
                        if b.group==0 && b.binding==22 {
                            assert!(matches!(module.types[g.ty].inner,naga::TypeInner::Sampler { comparison:false }));
                        }
                        if b.group==0 && b.binding==23 {
                            assert!(matches!(module.types[g.ty].inner,naga::TypeInner::Image {
                                dim:naga::ImageDimension::D2, arrayed:false,
                                class:naga::ImageClass::Sampled { kind:naga::ScalarKind::Float,multi:false }
                            }));
                        }
                    }
                }
                for group in &mut bindings { group.sort_unstable(); }
                assert_eq!(bindings,[expected,sky],"{off}: {name}");
                // A discard makes the card shade hidden ground. Only the cut has one.
                assert_eq!(info.get_entry_point(index).may_kill,matches!(name,"fs"|"compact_ground"),"{off}: {name}");
                // Vulkan enables Naga's SPIR-V backend on Linux.
                #[cfg(target_os="linux")]
                {
                    use naga::back::spv;
                    let pipeline = spv::PipelineOptions { shader_stage:module.entry_points[index].stage,
                        entry_point:name.to_owned() };
                    let words = spv::write_vec(&module,&info,&Default::default(),Some(&pipeline)).unwrap();
                    if bits==0 || bits==(1<<FEATURES.len())-1 {
                        eprintln!("{name} GW_GROUND_OFF={off}, {} SPIR-V words",words.len());
                    }
                }
            }
        }
    }
}
