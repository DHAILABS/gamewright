// A soft dark patch under every body. It darkens what the depth buffer shows there,
// so it lies on bare ground, on a slope and on the heather alike.
struct Patches {
    // From the screen to a place relative to the eye, and back.
    to_place:mat4x4f,
    eye:vec4f,
    // Corner and size of the baked daylight in metres. No size: none is baked.
    grid:vec4f,
}
@group(0) @binding(0) var<uniform> view:Patches;
@group(0) @binding(1) var scene:texture_depth_2d;
@group(0) @binding(2) var baked:texture_2d_array<f32>;

struct Patch {
    @builtin(position) clip:vec4f,
    @location(0) @interpolate(flat) at:vec4f,
    @location(1) @interpolate(flat) axes:vec4f,
    @location(2) @interpolate(flat) above:f32,
}
@vertex fn vs(@builtin(vertex_index) i:u32,@location(0) at:vec4f,@location(1) axes:vec4f,@location(2) bounds:vec4f,@location(3) above:f32)->Patch {
    var lit=1.;
    let place=floor(at.xz+view.eye.xz-view.grid.xy);
    if view.grid.z>0. && all(place>=vec2f(0.)) && all(place<view.grid.zw) {
        let cell=i32(place.y)*i32(view.grid.z)+i32(place.x);
        lit=textureLoad(baked,vec2i(cell&1023,cell>>10u),0,0).x;
    }
    let corner=select(bounds.xy,bounds.zw,vec2<bool>((i&1u)!=0u,(i&2u)!=0u));
    // Where the land's own shadow lies already, only the touch of the feet is left, and nothing of
    // the long shadow that the sun alone draws (above is less than nought).
    let least=select(.4,0.,above<0.);
    return Patch(vec4f(corner,0.,1.),vec4f(at.xyz,at.w*mix(least,1.,lit)),axes,abs(above));
}
@fragment fn fs(v:Patch)->@location(0) vec4f {
    let depth=textureLoad(scene,vec2i(v.clip.xy),0);
    let screen=v.clip.xy/vec2f(textureDimensions(scene))*vec2f(2.,-2.)+vec2f(-1.,1.);
    let h=view.to_place*vec4f(screen,depth,1.);
    let d=h.xyz/h.w-v.at.xyz;
    let a=v.axes.xy;
    let b=v.axes.zw;
    let q=vec2f(dot(d.xz,a)/dot(a,a),dot(d.xz,b)/dot(b,b));
    let rim=max(0.,1.-dot(q,q));
    let level=smoothstep(-.6,-.2,d.y)*(1.-smoothstep(.2*v.above,v.above,d.y));
    return vec4f(0.,0.,0.,v.at.w*rim*rim*level);
}
