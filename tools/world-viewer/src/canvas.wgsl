struct UiVertex {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) color:vec3f,
    @location(2) uv:vec3f,
    @location(3) @interpolate(flat) cell:vec3u,
}
@group(0) @binding(5) var icons:texture_2d_array<f32>;
@group(0) @binding(6) var icon_filter:sampler;
@group(0) @binding(7) var coverage:texture_2d<f32>;
@group(0) @binding(8) var artwork:texture_2d<f32>;
@group(0) @binding(9) var<uniform> icon_grid:vec4u;
@group(1) @binding(0) var overview:texture_2d<f32>;
@vertex fn vs_ui(@location(0) p:vec3f,@location(1) color:vec3f,@location(2) uv:vec3f)->UiVertex {
    let idx=u32(round(max(uv.z,0.)));
    let cols=max(icon_grid.x,1u);
    let per=max(cols*icon_grid.y,1u);
    let within=idx%per;
    return UiVertex(vec4f(p.xy,0.,1.),p,color,uv,vec3u(idx/per,within%cols,within/cols));
}
@fragment fn fs_ui(v:UiVertex)->@location(0) vec4f {
    let across=dpdx(v.uv.xy);
    let down=dpdy(v.uv.xy);
    if v.p.z< -3.5 {
        if abs(v.color.x)+abs(v.color.y)>v.color.z || any(abs(v.uv.xy-0.5)>vec2f(0.5)){return vec4f(0.);}
        // The third coordinate is how far the picture is faded out.
        let shown=textureSampleGrad(overview,icon_filter,v.uv.xy,across,down);
        return vec4f(shown.rgb,shown.a*(1.-v.uv.z));
    }
    if v.p.z< -2.5 {return textureSampleLevel(artwork,icon_filter,v.uv.xy,0.);}
    if v.p.z< -1.5 {return vec4f(v.color,textureSampleLevel(coverage,icon_filter,v.uv.xy,0.).r);}
    if v.p.z<0. {
        var uv=v.uv.xy;
        var layer=i32(round(v.uv.z));
        if icon_grid.x*icon_grid.y>1u {
            layer=i32(v.cell.x);
            let size=vec2f(f32(icon_grid.z),f32(icon_grid.w));
            let tex=vec2f(f32(icon_grid.x),f32(icon_grid.y))*size;
            let at=vec2f(f32(v.cell.y),f32(v.cell.z))*size;
            let lo=(at+vec2f(0.5))/tex;
            uv=clamp(uv,lo,max(lo,(at+size-vec2f(0.5))/tex));
        }
        let pixel=textureSampleLevel(icons,icon_filter,uv,layer,0.);
        return pixel * vec4f(v.color,-v.p.z);
    }
    return vec4f(v.color,v.p.z);
}

