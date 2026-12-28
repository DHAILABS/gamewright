// Two contiguous instance streams, one indirect command per detail level.
struct Params {
    planes:array<vec4f,6>, eye:vec4f, actor:vec4f, bounds:vec4f,
    // Rule mode, spread of ranked draw distances, rank cutoff, height cut.
    cover:vec4f,
    // x: the distance a rule's plants thin out by, as authored. It stays where it is
    // when the player draws them less far, which moves only the end (eye.w).
    thinning:vec4f
}
// One row as the models read it (landscape.rs ROW): position and scale, the rest of the
// transform, the cut flag and tint, and the share of the people's light.
struct Instance { v:array<f32,18> }
struct Draw { vertices:u32, count:atomic<u32>, first:u32, base:u32 }
@group(0) @binding(0) var<uniform> params:Params;
@group(0) @binding(1) var<storage,read> objects:array<Instance>;
@group(0) @binding(2) var<storage,read_write> visible:array<Instance>;
// One visibility word for each spatial run of roots, following the
// original two indirect commands. Populated only on the depth-pyramid path.
struct Commands { draws:array<Draw,2>, runs:array<u32> }
@group(0) @binding(3) var<storage,read_write> args:Commands;

fn emit(item:Instance,level:u32) {
    let index=atomicAdd(&args.draws[level].count,1u);
    visible[index+level*u32(params.bounds.w)]=item;
}
@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=u32(params.bounds.x){return;}
    if params.cover.x>0. && params.actor.w<0. && args.runs[id.x/32u]==0u {return;}
    var item=objects[id.x];
    let at=vec3f(item.v[0],item.v[1],item.v[2]);
    let size=item.v[3];
    let radius=size*params.bounds.y;
    let distance=length(params.eye.xyz-at);
    if distance>params.eye.w+radius {return;}
    for(var i=0u;i<6u;i++){
        if dot(params.planes[i],vec4f(at,1.)) < -radius {return;}
    }
    // Opaque plant rules. Match plant_lod in rules.rs, including the
    // independent stable-rank thinning and final third of the range.
    if params.cover.x==2. {
        let rank=item.v[12];
        if at.y>params.cover.w || rank>=params.cover.z || distance>=params.eye.w {return;}
        let spread=params.cover.y;
        let u=distance/params.eye.w;
        // melts_from in rules.rs.
        let start=2./3.-.36*(1.-min(1.,params.eye.w/params.thinning.x));
        let melt=smoothstep(0.,1.,(u-start)/(1.-start));
        var keep=1.-spread*smoothstep(.25,.75,distance/params.thinning.x);
        var split=params.bounds.z*size;
        if spread<0. {
            keep=1.-.75*smoothstep(1.,2.2,distance/(-spread));
            split=-spread*1.2;
        }
        keep*=1.-melt;
        let margin=(keep-rank/params.cover.z)/max(.001,1.-keep);
        if margin<=0. {return;}
        let lod=select(0u,1u,distance>=split*(.8+.2*fract(rank*127.)));
        item.v[12]=melt;
        item.v[3]*=smoothstep(0.,1.,margin*12.);
        emit(item,lod);
        return;
    }
    if params.cover.x>0. {
        let rank=item.v[12];
        let reach=min(params.thinning.x*(1.-params.cover.y*rank*rank),params.eye.w);
        if at.y>params.cover.w || rank>=params.cover.z || distance>=reach {return;}
        // Flag the compact quaternion/root-colour form with a +8 offset
        // on the same complementary screen-door masks used by model LOD.
        let split=min(params.bounds.z*size,reach*.78);
        if distance<split {
            let fade=smoothstep(.8*split,split,distance);
            item.v[12]=7.-fade;
            emit(item,0u);
            if fade>0. {
                item.v[12]=5.-fade;
                emit(item,1u);
            }
        } else {
            item.v[12]=7.-smoothstep(.8*reach,reach,distance);
            emit(item,1u);
        }
        return;
    }
    let level=select(0u,1u,distance>params.bounds.z*size);
    let flatten=max(0.,1.-length(at-params.actor.xyz)/max(params.actor.w,.001));
    item.v[4]*=1.-.82*flatten;
    emit(item,level);
}
