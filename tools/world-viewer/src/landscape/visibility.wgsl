// Reversed depth, so the minimum is farthest. Each group reads a 32 x 32 block and writes
// four levels (4, 8, 16, 32 pixels) without intervening global barriers.
struct View {
    vp: mat4x4f,
    size: vec2u,
    count: u32,
    tiles: u32,
}
struct Candidate {
    lo: vec3f, history: u32,
    hi: vec3f, offset: u32,
    count: u32, first: u32, instance: u32, indexed: u32,
}
@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var<storage,read> objects: array<Candidate>;
@group(0) @binding(2) var<storage,read_write> hidden: array<u32>;
@group(0) @binding(3) var<storage,read_write> args: array<u32>;
@group(0) @binding(4) var<storage,read_write> pyramid: array<f32>;
@group(0) @binding(5) var depth: texture_depth_2d;

fn emit(c:Candidate, visible:bool) {
    let i=c.offset;
    args[i]=c.count;
    args[i+1]=select(0u,1u,visible);
    args[i+2]=c.first;
    if c.indexed!=0u {
        args[i+3]=0u;
        args[i+4]=c.instance;
    } else {
        args[i+3]=c.instance;
    }
}
@compute @workgroup_size(64)
fn seed(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=view.tiles {return;}
    let c=objects[id.x];
    emit(c,hidden[c.history]==0u);
}
fn address(pixel:vec2u,level:u32)->u32 {
    let block=pixel>>vec2u(5u);
    let tile=block.y*((view.size.x+31u)/32u)+block.x;
    let side=8u>>level;
    let p=(pixel%vec2u(32u))>>vec2u(2u+level);
    let base=85u-(side*side*4u-1u)/3u;
    return tile*85u+base+p.y*side+p.x;
}
var<workgroup> scratch:array<f32,64>;
@compute @workgroup_size(8,8)
fn reduce(@builtin(global_invocation_id) id:vec3u,@builtin(local_invocation_id) local:vec3u) {
    let origin=id.xy*4u;
    var z=1.;
    for(var y=0u;y<4u;y++) {
        for(var x=0u;x<4u;x++) {
            let p=min(origin+vec2u(x,y),view.size-1u);
            z=min(z,textureLoad(depth,vec2i(p),0));
        }
    }
    let i=local.y*8u+local.x;
    scratch[i]=z;
    pyramid[address(origin,0u)]=z;
    for(var k=1u;k<=3u;k++) {
        workgroupBarrier();
        let step=1u<<(k-1u);
        if ((local.x|local.y)&(2u*step-1u))==0u {
            z=min(z,min(scratch[i+step],min(scratch[i+8u*step],scratch[i+9u*step])));
            scratch[i]=z;
            pyramid[address(origin,k)]=z;
        }
    }
}
fn occluded(c:Candidate)->bool {
    var lo=vec2f(1.);
    var hi=vec2f(0.);
    var nearest=0.;
    for(var k=0u;k<8u;k++){
        let p=select(c.lo,c.hi,(vec3u(k)&vec3u(1u,2u,4u))!=vec3u(0u));
        let q=view.vp*vec4f(p,1.);
        if q.w<=0. || q.z>=q.w {return false;}
        let uv=q.xy/q.w*vec2f(.5,-.5)+.5;
        lo=min(lo,uv);
        hi=max(hi,uv);
        nearest=max(nearest,q.z/q.w);
    }
    let size=vec2f(view.size);
    let a=vec2u(clamp(lo*size-1.,vec2f(0.),size-1.));
    let b=vec2u(clamp(hi*size+1.,vec2f(0.),size-1.));
    let span=max(b.x-a.x,b.y-a.y);
    if span>384u {return false;}
    let level=min(3u,firstLeadingBit(max(span,16u))-4u);
    let shift=level+2u;
    for(var y=a.y>>shift;y<=(b.y>>shift);y++) {
        for(var x=a.x>>shift;x<=(b.x>>shift);x++) {
            let pixel=vec2u(x,y)<<vec2u(shift);
            if pyramid[address(pixel,level)]<=nearest+0.000002 {return false;}
        }
    }
    return true;
}
@compute @workgroup_size(64)
fn test_bounds(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=view.count {return;}
    let c=objects[id.x];
    if c.indexed==2u {
        args[c.offset]=u32(c.count!=0u && !occluded(c));
        return;
    }
    let skip=occluded(c);
    if id.x<view.tiles {hidden[c.history]=u32(skip);}
    emit(c,!skip);
}
