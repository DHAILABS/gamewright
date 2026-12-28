//! Lower the different surface conventions to a common set of real-time lobes.
use super::*;
type Ports<'a> = Map<&'a str, String>;
pub fn surface(op: &str, p: &Ports, n: &Node) -> String {
    let a = |names: &str, f: &'static str| {
        names
            .split_whitespace()
            .find_map(|k| p.get(k))
            .map_or(f, String::as_str)
    };
    let weight = |names| a(names, "f32(1.)");
    let zero = |names| a(names, "f32(0.)");
    let white = |names| a(names, "vec3f(1.)");
    let albedo = white("base_color diffuseColor baseColor");
    let base = weight("base_weight base");
    let metal = zero("metallic metalness base_metalness");
    let rough = zero("specular_roughness roughness");
    let diffuse = zero("diffuse_roughness base_diffuse_roughness");
    let normal = if op == "UsdPreviewSurface" && !n.inputs.contains_key("normal") {
        "ctx.n"
    } else {
        a("normal geometry_normal", "ctx.n")
    };
    let emissive = a("emissive emission_color emissiveColor", "vec3f(0.)");
    let intensity = weight("emission_luminance emission emissive_strength");
    let opacity = if op == "standard_surface" {
        format!("dot({},vec3f(0.333333))", a("opacity", "vec3f(1.)"))
    } else {
        weight("alpha geometry_opacity opacity").into()
    };
    let mode = a("alpha_mode", "2");
    let cutoff = a("alpha_cutoff opacityThreshold", "0.");
    let ao = weight("occlusion");
    let coat = zero("clearcoat coat_weight coat");
    let coat_color = white("coat_color");
    let coat_n = if ["clearcoat_normal", "coat_normal", "geometry_coat_normal"]
        .iter()
        .any(|k| n.inputs.contains_key(*k))
    {
        a("clearcoat_normal coat_normal geometry_coat_normal", "ctx.n")
    } else {
        normal
    };
    let coat_r = zero("clearcoat_roughness clearcoatRoughness coat_roughness");
    let coat_ior = a("coat_ior coat_IOR", "1.5");
    let spec = weight("specular specular_weight");
    let f = if op == "UsdPreviewSurface" && a("useSpecularWorkflow", "0") == "1" {
        white("specularColor")
    } else {
        white("specular_color")
    };
    let ior = a("ior specular_ior specular_IOR", "1.5");
    let thin = zero("iridescence thin_film_weight thin_film_thickness");
    let film = zero("iridescence_thickness thin_film_thickness");
    let film_ior = weight("iridescence_ior thin_film_IOR thin_film_ior");
    let thickness = weight("thickness transmission_depth");
    let thickness = if op == "gltf_pbr" {
        thickness.to_owned()
    } else {
        format!("select(1.,{thickness},{thickness}>0.)")
    };
    let trans = zero("transmission_weight transmission specTrans");
    let tc = white("transmission_color attenuation_color");
    let dist = a("attenuation_distance", "1.");
    let dispersion = zero("dispersion transmission_dispersion_scale transmission_dispersion");
    let aniso =
        zero("anisotropic anisotropy_strength specular_anisotropy specular_roughness_anisotropy");
    let tangent = a("tangent geometry_tangent", "vec3f(1.,0.,0.)");
    let rotate = zero("anisotropy_rotation specular_rotation");
    let sss = zero("subsurface subsurface_weight");
    let scatter = white("subsurface_color");
    let sheen = a("sheen_color fuzz_color", "vec3f(0.)");
    let fuzz = weight("fuzz_weight sheen");
    let fuzz_r = zero("sheen_roughness fuzz_roughness");
    // Disney's scalar tints use a luminance-normalized base. The gloss port runs
    // in the opposite direction to roughness. A specular value of 0.5 is neutral.
    let (f, coat_r, sheen, scatter, tc) = if op == "disney_principled" {
        let tint = format!("({albedo}/max(0.0001,dot({albedo},vec3f(0.2126,0.7152,0.0722))))");
        (
            format!("(2.*mix(vec3f(1.),{tint},{}))", zero("specularTint")),
            format!("mix(.1,.001,{})", weight("clearcoatGloss")),
            format!("mix(vec3f(1.),{tint},{})", zero("sheenTint")),
            format!("({albedo}*{})", white("subsurfaceDistance")),
            albedo.to_owned(),
        )
    } else {
        (
            f.into(),
            coat_r.into(),
            sheen.into(),
            scatter.into(),
            tc.into(),
        )
    };
    format!("GwSurface({albedo}*{base}, {metal}, max({rough},0.35*{diffuse}), {normal}, {emissive}*{intensity}, gw_opacity({opacity},i32({mode}),{cutoff}), {ao}, GwLayer(
    vec4f({coat_color}*{coat},{coat_r}),vec4f({coat_n},{coat_ior}),
    vec4f({f}*{spec},{ior}),vec4f({tangent},{aniso}),
    vec4f({thin},{film},{film_ior},{rotate}),vec4f({tc},{trans}),
    vec4f({thickness},{dist},{dispersion},0.),vec4f({scatter},{sss}),vec4f({sheen}*{fuzz},{fuzz_r})))")
}
pub(super) const LOCAL: [&str; 12] = [
    "paint_map",
    "normal_map",
    "rough_map",
    "occlusion_map",
    "glow_map",
    "gw_local_05",
    "gw_local_06",
    "gw_local_07",
    "gw_local_08",
    "gw_local_09",
    "gw_local_10",
    "gw_local_11",
];
fn register(file: &str, srgb: bool, r: &mut Report) -> Result<&'static str> {
    ensure!(
        file.len() <= 255
            && file
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != "..")
            && !file.contains(['\\', ':']),
        "expected relative image name"
    );
    let pair = (file.to_string(), srgb);
    let i = if let Some(i) = r.maps.iter().position(|m| m == &pair) {
        i
    } else {
        ensure!(
            r.maps.len() < LOCAL.len(),
            "at most twelve independent maps per material"
        );
        r.image.get_or_insert(file.to_string());
        r.maps.push(pair);
        r.maps.len() - 1
    };
    r.texture_reads += 1;
    Ok(LOCAL[i])
}
pub fn image(n: &Node, p: &Ports, r: &mut Report) -> Result<String> {
    let a = |k: &str| p.get(k).map(|s| s.as_str()).unwrap_or("");
    let channels = match width(&n.ty) {
        1 => ".r",
        2 => ".rg",
        3 => ".rgb",
        _ => "",
    };
    let srgb = n.ty.starts_with("color");
    let mut uv = a("texcoord").to_string();
    let filter = a("filtertype");
    ensure!(
        matches!(filter, "linear" | "closest" | ""),
        "unsupported filter {filter}"
    );
    let mode = |v| -> Result<i32> {
        match v {
            "" | "periodic" => Ok(0),
            "clamp" => Ok(1),
            "mirror" => Ok(2),
            _ => bail!("unsupported address mode {v}"),
        }
    };
    let (u, v) = (mode(a("uaddressmode"))?, mode(a("vaddressmode"))?);
    let sample = |map: &str, coord: &str| {
        format!(
            "textureSampleLevel({map},paint_sampler,gw_address({coord},vec2i({u},{v}),vec2f(textureDimensions({map})),{}),0.){channels}",
            filter == "closest"
        )
    };
    if n.op == "triplanarprojection" {
        let pos = a("position");
        let mut sum = vec![];
        for (axis, project) in [("x", "zy"), ("y", "xz"), ("z", "xy")] {
            let map = register(a(&format!("file{axis}")), srgb, r)?;
            let read = sample(map, &format!("{pos}.{project}"));
            sum.push(format!(
                "{read}*gw_weights({},{}).{axis}",
                a("normal"),
                a("blend")
            ));
        }
        return Ok(sum.join("+"));
    }
    let map = register(a("file"), srgb, r)?;
    if n.op == "hextiledimage" {
        r.texture_reads += 2;
        return Ok(format!(
            "gw_hextile({map},paint_sampler,{uv}*{},{},{},{},{},{},{},{},{},{}){channels}",
            a("tiling"),
            a("rotation"),
            a("rotationrange"),
            a("scale"),
            a("scalerange"),
            a("offset"),
            a("offsetrange"),
            a("falloff"),
            a("falloffcontrast"),
            a("lumacoeffs")
        ));
    }
    if n.op == "gw_parallax" {
        r.texture_reads += 11;
        return Ok(format!(
            "gw_parallax({map},paint_sampler,ctx,{uv},{})",
            a("scale")
        ));
    }
    if n.op == "tiledimage" {
        uv = format!("{uv}*{}+{}", a("uvtiling"), a("uvoffset"));
    }
    if n.op.starts_with("gltf_") {
        uv = format!(
            "gw_rotate({uv}*{},radians({}))+{}",
            a("scale"),
            a("rotate"),
            a("offset")
        );
    }
    let val = sample(map, &uv);
    Ok(match n.op.as_str() {
        "gltf_normalmap" => format!("gw_normalmap(ctx.p,ctx.uv,ctx.n,{val},vec2f(1.))"),
        "gltf_image" if !a("factor").is_empty() => format!("{val}*{}", a("factor")),
        _ => val,
    })
}
