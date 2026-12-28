// Reversed camera depth. The multisample variant takes sample zero, as
// the volume pass does. The half-sized depth stays attached for early Z.
@group(0) @binding(0) var scene_depth:texture_depth_2d;
@group(0) @binding(1) var low_depth:texture_depth_2d;
@group(0) @binding(2) var light:texture_2d<f32>;

@vertex fn vs(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(vec2f(f32((i<<1u)&2u),f32(i&2u))*2.-1.,0.,1.);
}

struct Start { @location(0) black:vec4f, @builtin(frag_depth) z:f32 }
@fragment fn start(@builtin(position) pos:vec4f)->Start {
    let full_size=vec2f(textureDimensions(scene_depth));
    let low_size=ceil(full_size*.5);
    let at=vec2i(pos.xy*full_size/low_size);
    return Start(vec4f(0.),textureLoad(scene_depth,at,0));
}

// A bilinear footprint, renormalized on this side of a silhouette.
// If no sample belongs to a thin foreground object, leave it clear.
@fragment fn combine(@builtin(position) pos:vec4f)->@location(0) vec4f {
    let z=textureLoad(scene_depth,vec2i(pos.xy),0);
    let size=vec2i(textureDimensions(low_depth));
    let uv=pos.xy*vec2f(size)/vec2f(textureDimensions(scene_depth))-.5;
    let base=vec2i(floor(uv));
    var sum=vec3f(0.);
    var total=0.;
    for(var i=0;i<4;i++){
        let at=base+vec2i(i%2,i/2);
        let q=clamp(at,vec2i(0),size-1);
        let gap=abs(textureLoad(low_depth,q,0)-z)/max(z,1e-6);
        let f=1.-abs(uv-vec2f(at));
        let weight=f.x*f.y*(1.-smoothstep(.01,.05,gap));
        sum+=textureLoad(light,q,0).rgb*weight;
        total+=weight;
    }
    return vec4f(sum/max(total,1e-6),0.);
}
