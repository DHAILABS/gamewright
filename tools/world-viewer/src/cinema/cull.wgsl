// Compact visible placements without a CPU readback or indirect-first-instance feature.
struct Candidate { pos:vec4f, old:vec4f, angles:vec4f, bounds:vec4f, key:vec4u }
struct Visible { pos:vec4f, old:vec4f, angles:vec4f, rig:vec4u }
struct Draw { size:u32, count:atomic<u32>, first:u32, base:i32, start:u32 }
struct Views { matrices:array<mat4x4f,3>, counts:vec4u }
@group(0) @binding(0) var<storage,read> candidates:array<Candidate>;
@group(0) @binding(1) var<storage,read_write> visible:array<Visible>;
@group(0) @binding(2) var<storage,read_write> draws:array<Draw>;
@group(0) @binding(3) var<uniform> views:Views;
fn inside(m:mat4x4f,b:vec4f)->bool{
    if b.w<0.{return true;}
    let rows=transpose(m);
    let clip=m*vec4f(b.xyz,1.);
    let w=rows[3].xyz;
    let x=rows[0].xyz;
    let y=rows[1].xyz;
    let z=rows[2].xyz;
    return clip.w-clip.x>= -b.w*length(w-x) && clip.w+clip.x>= -b.w*length(w+x)
        && clip.w-clip.y>= -b.w*length(w-y) && clip.w+clip.y>= -b.w*length(w+y)
        && clip.w-clip.z>= -b.w*length(w-z) && clip.z>= -b.w*length(z);
}
@compute @workgroup_size(64)
fn compact(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=views.counts.x{return;}
    let c=candidates[id.x];
    for(var k=0u;k<3u;k++){
        if k==2u && c.key.z!=0u {continue;}
        if inside(views.matrices[k],c.bounds){
            let index=k*views.counts.y+c.key.x;
            let start=k*views.counts.x+c.key.y;
            let dst=start+atomicAdd(&draws[index].count,1u);
            visible[dst]=Visible(c.pos,c.old,c.angles,vec4u((c.key.w >> 7u) & 32767u,c.key.w & 127u,c.key.w >> 22u,0u));
        }
    }
}
