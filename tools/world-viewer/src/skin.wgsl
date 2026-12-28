// Deform each indexed vertex once. The same output feeds both shadow and colour passes.
struct Vertex { p:vec3f, tint:vec3f, joints:vec4u, weights:vec4f, normal:vec3f }
// Eight words a vertex, as `bind_pose.rs` packs them.
struct Packed { x:f32, y:f32, z:f32, rg:u32, b_joint:u32, joints:u32, weights:u32, normal:u32 }
@group(0) @binding(0) var<storage,read> mesh:array<Packed>;
fn unpack(v:Packed)->Vertex {
    let w=vec3f(vec3u(v.weights,v.weights>>10u,v.weights>>20u)&vec3u(1023u))/1023.;
    var normal=vec3f(0.);
    if v.normal!=0x80008000u {
        let o=unpack2x16snorm(v.normal);
        normal=vec3f(o,1.-abs(o.x)-abs(o.y));
        let under=max(-normal.z,0.);
        normal=normalize(vec3f(o-select(vec2f(-under),vec2f(under),o>=vec2f(0.)),normal.z));
    }
    return Vertex(vec3f(v.x,v.y,v.z),vec3f(unpack2x16float(v.rg),unpack2x16float(v.b_joint&65535u).x),
        vec4u(vec3u(v.joints,v.joints>>10u,v.joints>>20u)&vec3u(1023u),v.b_joint>>16u),
        vec4f(1.-w.x-w.y-w.z,w),normal);
}
@group(0) @binding(1) var<storage,read> pose:array<mat4x4f>;
@group(0) @binding(2) var<storage,read_write> output:array<f32>;
// The posed normals, for batches shaded by them.
@group(0) @binding(3) var<storage,read_write> shading:array<f32>;
fn deform(i:u32)->vec3f {
    let v=unpack(mesh[i]);
    var pos=vec3f(0.);
    var normal=vec3f(0.);
    for(var k=0u;k<4u;k++){
        normal+=(pose[v.joints[k]]*vec4f(v.normal,0.)).xyz*v.weights[k];
        pos+=(pose[v.joints[k]]*vec4f(v.p,1.)).xyz*v.weights[k];
    }
    // Soft fill under the canopy. Sun exposure is evaluated in the colour pass.
    let n=normal/max(length(normal),0.0001);
    let fill=0.73+0.34*n.y+0.48*max(0.,dot(n,vec3f(-0.66,0.5,0.56)))+0.25*abs(n.z);
    for(var k=0u;k<3u;k++){
        output[6u*i+k]=pos[k];
        output[6u*i+3u+k]=v.tint[k]*fill;
    }
    return n;
}
@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id:vec3u){
    if id.x>=arrayLength(&mesh){return;}
    deform(id.x);
}
@compute @workgroup_size(64)
fn skin_rounded(@builtin(global_invocation_id) id:vec3u){
    let i=id.x;
    if i>=arrayLength(&mesh){return;}
    let n=deform(i);
    for(var k=0u;k<3u;k++){ shading[3u*i+k]=n[k]; }
}
