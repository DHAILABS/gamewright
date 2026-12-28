use super::*;
fn wg(typ: &str) -> &'static str {
    match width(typ) {
        2 => "vec2f",
        3 => "vec3f",
        4 => "vec4f",
        _ => "f32",
    }
}
fn value(ty: &str, s: &str, port: &str) -> Result<String> {
    if s.is_empty() {
        return Ok(match port {
            "normal"
            | "geometry_normal"
            | "geometry_coat_normal"
            | "clearcoat_normal"
            | "coat_normal" => "ctx.n",
            "curve_direction" | "tangent" | "geometry_tangent" | "geometry_coat_tangent" => {
                "vec3f(1.,0.,0.)"
            }
            "attenuation_distance" => "1.e6",
            "position" => "ctx.object",
            "texcoord" => "ctx.uv",
            "note" => "",
            _ => bail!("missing input {port}"),
        }
        .into());
    }
    if matches!(ty, "boolean" | "integer" | "string" | "filename") {
        return Ok(s.to_string());
    }
    let parts = s
        .split(',')
        .map(|s| Ok(format!("{:?}", number(s)?)))
        .collect::<Result<Vec<_>>>()?;
    Ok(format!("{}({})", wg(ty), parts.join(",")))
}
pub fn expression(
    id: &str,
    n: &Node,
    sig: &Signature,
    emitted: &Map<&str, String>,
    r: &mut Report,
) -> Result<String> {
    let mut arguments = Map::new();
    for (k, (ty, default, _)) in sig {
        let val = match n.inputs.get(k) {
            Some(v) => {
                if let Some(from) = link(v) {
                    emitted[from].clone()
                } else {
                    value(ty, &literal(ty, v)?, k)?
                }
            }
            None => value(ty, default, k)?,
        };
        arguments.insert(k.as_str(), val);
    }
    let op = n.op.as_str();
    if arguments.get("alpha_mode").is_some_and(|m| m == "2")
        || n.inputs.contains_key("opacity")
        || n.inputs.contains_key("geometry_opacity")
    {
        r.blend = true;
    }
    if arguments.get("alpha_mode").is_some_and(|m| m == "1") {
        r.mask = true;
    }
    let ty = wg(&n.ty);
    let a = |p: &str| arguments.get(p).map(String::as_str).unwrap_or("");
    let (x, y, z) = (a("in"), a("in1"), a("in2"));
    let (fg, bg, w) = (a("fg"), a("bg"), a("mix"));
    let uv = a("texcoord");
    let normal = a("normal");
    let cast = |v: &str| format!("{ty}({v})");
    let (lo, hi) = (cast(a("low")), cast(a("high")));
    let mut e = match op {
        "gltf_pbr" | "standard_surface" | "disney_principled" | "open_pbr_surface"
        | "UsdPreviewSurface" => layers::surface(op, &arguments, n),
        "deon_hair_absorption_from_melanin" => format!(
            "gw_melanin({},{},{},{})",
            a("melanin_concentration"),
            a("melanin_redness"),
            a("eumelanin_color"),
            a("pheomelanin_color")
        ),
        "chiang_hair_absorption_from_color" => format!(
            "gw_fibre_absorption({},{})",
            a("color"),
            a("azimuthal_roughness")
        ),
        "chiang_hair_bsdf" => format!(
            "gw_fibre({},{},{},{},{},{},{},{},{},{},{})",
            a("normal"),
            a("curve_direction"),
            a("absorption_coefficient"),
            a("tint_R"),
            a("tint_TT"),
            a("tint_TRT"),
            a("roughness_R"),
            a("roughness_TT"),
            a("roughness_TRT"),
            a("ior"),
            a("cuticle_angle")
        ),
        "surface" => format!("gw_surface_opacity({},{})", a("bsdf"), a("opacity")),
        "gw_view" => "ctx.eye".into(),
        "convert" => {
            let from = width(&sig["in"].0);
            match (from, width(&n.ty)) {
                (_, _) if n.ty == "surfaceshader" => format!(
                    "GwSurface(vec3f({x}{}),0.,0.5,ctx.n,vec3f(0.),1.,1.,GwLayer())",
                    match from {
                        2 => ",0.",
                        4 => ".xyz",
                        _ => "",
                    }
                ),
                (1, _) => format!("{ty}({x})"),
                (2, 3) => format!("vec3f({x},0.)"),
                (2, 4) => format!("vec4f({x},0.,1.)"),
                (3, 4) => format!("vec4f({x},1.)"),
                (_, 2) => format!("{x}.xy"),
                (_, 3) => format!("{x}.xyz"),
                _ => x.into(),
            }
        }
        "gw_normalblend" => format!("gw_reorient({},{},{})", a("base"), a("detail"), a("weight")),
        "surfacematerial" => a("surfaceshader").into(),
        "time" => {
            ensure!(
                !n.inputs.contains_key("fps"),
                "custom time rates unsupported"
            );
            r.animated = true;
            "ctx.time".into()
        }
        "constant" => {
            if let Some(i) = r.parameters.iter().position(|(s, _)| s == id) {
                format!("ctx.params[{i}]")
            } else {
                a("value").into()
            }
        }
        "position" | "normal" => {
            ensure!(
                matches!(a("space"), "world" | "object"),
                "unsupported space"
            );
            if op == "position" {
                if a("space") == "world" {
                    "ctx.p".into()
                } else {
                    "ctx.object".into()
                }
            } else {
                "ctx.n".into()
            }
        }
        "texcoord" => {
            ensure!(a("index") == "0", "only UV0 is bound");
            "ctx.uv".into()
        }
        "image"
        | "tiledimage"
        | "hextiledimage"
        | "triplanarprojection"
        | "gltf_image"
        | "gltf_normalmap"
        | "gw_parallax" => layers::image(n, &arguments, r)?,
        "add" | "subtract" | "multiply" | "divide" | "modulo" => {
            let sign = match op {
                "add" => "+",
                "subtract" => "-",
                "multiply" => "*",
                "divide" => "/",
                _ => "%",
            };
            format!("{y} {sign} {ty}({z})")
        }
        "min" | "max" => format!("{op}({y},{ty}({z}))"),
        "power" => format!("pow({y},{ty}({z}))"),
        "safepower" => format!("sign({y})*pow(abs({y}),{ty}({z}))"),
        "invert" => format!("{}-{x}", cast(a("amount"))),
        "absval" => format!("abs({x})"),
        "ln" => format!("log({x})"),
        "magnitude" => format!("length({x})"),
        "dot" => x.into(),
        "atan2" => format!("atan2({},{})", a("iny"), a("inx")),
        "floor" | "ceil" | "round" | "fract" | "sign" | "sin" | "cos" | "tan" | "asin" | "acos"
        | "sqrt" | "exp" | "normalize" => format!("{op}({x})"),
        "clamp" => format!("clamp({x},{lo},{hi})"),
        "smoothstep" => format!("smoothstep({lo},{hi},{x})"),
        "remap" => {
            let (l, h, o, p) = (
                cast(a("inlow")),
                cast(a("inhigh")),
                cast(a("outlow")),
                cast(a("outhigh")),
            );
            format!("{o}+({p}-{o})*(({x}-{l})/({h}-{l}))")
        }
        "contrast" => format!("({x}-{0})*{1}+{0}", cast(a("pivot")), cast(a("amount"))),
        "mincomponent" | "maxcomponent" => {
            let f = &op[..3];
            (1..width(&sig["in"].0))
                .fold(format!("{x}[0]"), |prev, i| format!("{f}({prev},{x}[{i}])"))
        }
        "distance" => format!("distance({y},{z})"),
        "dotproduct" => format!("dot({y},{z})"),
        "crossproduct" => format!("cross({y},{z})"),
        "reflect" => format!("reflect({x},{normal})"),
        "refract" => format!("refract({x},{normal},{})", a("ior")),
        "place2d" => {
            let (pivot, s, off, rot) = (a("pivot"), a("scale"), a("offset"), a("rotate"));
            if a("operationorder") == "0" {
                format!("gw_rotate(({uv}-{pivot})/{s},-radians({rot}))+{pivot}-{off}")
            } else {
                format!("gw_rotate({uv}-{pivot}-{off},-radians({rot}))/{s}+{pivot}")
            }
        }
        "rotate2d" => format!("gw_rotate({x},radians({}))", a("amount")),
        "ifgreater" | "ifgreatereq" | "ifequal" => {
            let cmp = match op {
                "ifgreater" => ">",
                "ifgreatereq" => ">=",
                _ => "==",
            };
            format!("select({z},{y},{} {cmp} {})", a("value1"), a("value2"))
        }
        "combine2" => format!("{ty}({y},{z})"),
        "combine3" => format!("{ty}({y},{z},{})", a("in3")),
        "combine4" => format!("{ty}({y},{z},{},{})", a("in3"), a("in4")),
        "extract" => {
            let i = a("index")
                .parse::<usize>()
                .context("expected constant index")?;
            ensure!(i < width(&sig["in"].0), "index {i} out of bounds");
            format!("{x}[{i}]")
        }
        "mix" => format!("mix({bg},{fg},{w})"),
        "plus" | "minus" | "difference" | "screen" | "overlay" => {
            let c = match op {
                "plus" => format!("{fg}+{bg}"),
                "minus" => format!("{bg}-{fg}"),
                "difference" => format!("abs({fg}-{bg})"),
                "screen" => format!("1.-(1.-{fg})*(1.-{bg})"),
                _ => format!("select(1.-2.*(1.-{fg})*(1.-{bg}),2.*{fg}*{bg},{bg}<{ty}(0.5))"),
            };
            format!("mix({bg},{c},{w})")
        }
        "luminance" | "saturate" => {
            let l = format!("vec3f(dot({x}.rgb,{}))", a("lumacoeffs"));
            if op == "luminance" {
                l
            } else {
                format!("mix({l},{x}.rgb,{})", a("amount"))
            }
        }
        "rgbtohsv" | "hsvtorgb" => format!("gw_{op}({x}.rgb)"),
        "ramplr" | "ramptb" | "splitlr" | "splittb" => {
            let (v0, v1, c) = if op.ends_with("lr") {
                (a("valuel"), a("valuer"), "x")
            } else {
                (a("valuet"), a("valueb"), "y")
            };
            let f = if op.starts_with("split") {
                format!("step({}, {uv}.{c})", a("center"))
            } else {
                format!("saturate({uv}.{c})")
            };
            format!("mix({v0},{v1},{f})")
        }
        "ramp4" => format!(
            "mix(mix({},{},saturate({uv}.x)),mix({},{},saturate({uv}.x)),saturate({uv}.y))",
            a("valuetl"),
            a("valuetr"),
            a("valuebl"),
            a("valuebr")
        ),
        "checkerboard" => format!(
            "mix({},{},gw_checker({uv}*{}+{}))",
            a("color1"),
            a("color2"),
            a("uvtiling"),
            a("uvoffset")
        ),
        "bump" => format!("gw_bump(ctx.p,{normal},{},{})", a("height"), a("scale")),
        "normalmap" => format!(
            "gw_normalmap(ctx.p,ctx.uv,{normal},{x},vec2f({}))",
            a("scale")
        ),
        _ => {
            let q = if op.ends_with("2d") {
                format!("vec3f({uv},0.)")
            } else {
                a("position").to_owned()
            };
            let amp = a("amplitude");
            if op.starts_with("fractal") {
                let oct = a("octaves")
                    .parse::<u32>()
                    .context("expected a literal octave count")?;
                ensure!((1..=8).contains(&oct), "expected 1 to 8 octaves");
                r.noise_evaluations += oct;
                format!(
                    "gw_fbm({q},{oct}u,{},{})*{amp}",
                    a("lacunarity"),
                    a("diminish")
                )
            } else {
                r.noise_evaluations += 1;
                match op {
                    "noise2d" | "noise3d" => format!("gw_noise({q})*{amp}+{}", a("pivot")),
                    "cellnoise2d" | "cellnoise3d" => format!("gw_hash(floor({q})).x"),
                    "worleynoise2d" | "worleynoise3d" => {
                        ensure!(a("style") == "0", "only Euclidean Worley noise supported");
                        format!("gw_worley({q},{},{})", a("jitter"), op.ends_with("3d"))
                    }
                    _ => bail!("unsupported {op}"),
                }
            }
        }
    };
    if ty == "vec4f" && matches!(op, "luminance" | "saturate" | "rgbtohsv" | "hsvtorgb") {
        e = format!("vec4f({e},{x}.a)");
    }
    Ok(e)
}
