// Vertex program for the instruction table in machines.rs. The same point
// calculation feeds the depth, shadow, surface, inspection and colour passes.
@group(0) @binding(16) var movements:texture_2d<u32>;
fn motion_row(i:u32)->vec4f {
    let width=textureDimensions(movements,0).x;
    return bitcast<vec4f>(textureLoad(movements,vec2i(vec2u(i%width,i/width)),0));
}
fn motion_phase(index:f32)->f32 {
    if index==0. {return 0.;}
    let dims=textureDimensions(movements,0);
    let clock=motion_row(dims.x*dims.y-u32(index));
    return fract(clock.x+machine_seconds()*clock.y);
}
fn motion_ease(t:f32)->f32 {return .5-.5*cos(3.14159265*min(t,1.));}

// Upper bound, including the interval that straddles the clock origin.
// A heat key is one row, a path stop is two.
struct StopSpan { a:u32, b:u32, share:f32 }
fn stop_span(first:u32,count:u32,stride:u32,t:f32)->StopSpan {
    var lo=0u;
    var hi=count;
    while lo<hi {
        let mid=(lo+hi)/2u;
        if motion_row(first+mid*stride).x<=t {lo=mid+1u;} else {hi=mid;}
    }
    let i=first+((lo+count-1u)%count)*stride;
    let j=first+(lo%count)*stride;
    let a=motion_row(i).x-select(0.,1.,lo==0u);
    let b=motion_row(j).x+select(0.,1.,lo==count);
    return StopSpan(i,j,(t-a)/max(b-a,1.e-30));
}
fn machine_heat(address:u32)->f32 {
    let h=motion_row(address);
    let span=stop_span(address+1u,u32(h.z),1u,fract(motion_phase(h.x)+h.y));
    let v=mix(motion_row(span.a).y,motion_row(span.b).y,motion_ease(span.share));
    let dull=vec3f(.055,.001,0.);
    let red=vec3f(.42,.013,.002);
    let yellow=vec3f(.86,.54,.018);
    var rgb:vec3f;
    if v<.2 {rgb=dull*(v/.2);}
    else if v<.45 {rgb=mix(dull,red,(v-.2)/.25);}
    else if v<.75 {rgb=mix(red,yellow,(v-.45)/.3);}
    else {rgb=mix(yellow,vec3f(1.),(v-.75)/.25);}
    return -1.-f32(pack4x8unorm(vec4f(sqrt(rgb),0.)));
}
fn machine_light(own:vec2f,turn:vec3f,third:vec3f)->vec2f {
    if turn.z!=0. && all(third==vec3f(0.)) {
        let heat=u32(motion_row(u32(turn.z)).y);
        if heat!=0u {return vec2f(own.x,machine_heat(heat));}
    }
    return own;
}
fn motion_track(first:u32,count:u32,time:f32)->vec4f {
    let phase=time*f32(count);
    let k=first+(u32(phase)%count)*6u;
    let t=fract(phase);
    let s=1.-t;
    let ss=s*s;
    let tt=t*t;
    return motion_row(k)*(ss*ss*s)+motion_row(k+1u)*(5.*ss*ss*t)
        +motion_row(k+2u)*(10.*ss*s*tt)+motion_row(k+3u)*(10.*tt*t*ss)
        +motion_row(k+4u)*(5.*tt*tt*s)+motion_row(k+5u)*(tt*tt*t);
}
fn motion_cycle(first:u32,count:u32,time:f32)->vec4f {
    let span=stop_span(first,count,2u,time);
    let flags=motion_row(span.b);
    let t=select(select(motion_ease(span.share),span.share,flags.y!=0.),0.,flags.z!=0.);
    return mix(motion_row(span.a+1u),motion_row(span.b+1u),t);
}
fn motion_yaw(v:vec3f,sc:vec2f)->vec3f {
    return vec3f(v.x*sc.y+v.z*sc.x,v.y,v.z*sc.y-v.x*sc.x);
}
fn motion_rotate(v:vec3f,axis:vec3f,s:f32,c:f32)->vec3f {
    return v*c+cross(axis,v)*s+axis*dot(axis,v)*(1.-c);
}
struct MachineVertex { p:vec3f, n:vec3f }
fn machine_vertex(address:u32,point:vec3f,normal:vec3f)->MachineVertex {
    var p=point;
    var n=normal;
    var i=address+1u;
    let end=i+u32(motion_row(address).x);
    while i<end {
        let pivot=motion_row(i);
        let axle=motion_row(i+1u);
        i+=2u;
        if pivot.w==0. {
            p=pivot.xyz+motion_yaw(p,axle.xy);
            n=motion_yaw(n,axle.xy);
            continue;
        }
        let hinge=motion_row(i);
        let args=motion_row(i+1u);
        i+=2u;
        let phase=motion_phase(axle.w);
        let time=fract(phase+hinge.w);
        var angle=0.;
        var by=pivot.xyz;
        if pivot.w==1. {
            var part=phase;
            if args.y>0. {
                let tooth=phase*args.y;
                part=(floor(tooth)+motion_ease(fract(tooth)/args.z))/args.y;
            }
            angle=part*args.x+hinge.w;
        } else if pivot.w<=3. {
            let t=select(1.-motion_ease((time-args.y)/args.z),motion_ease(time/args.x),time<args.y);
            if pivot.w==2. {
                p+=by+axle.xyz*t;
                continue;
            }
            angle=args.w*t;
        } else {
            var path:vec4f;
            if pivot.w==4. {path=motion_cycle(u32(args.x),u32(args.y),time);}
            else {path=motion_track(u32(args.x),u32(args.y),time);}
            by+=path.xyz;
            angle=path.w;
        }
        let s=sin(angle);
        let c=cos(angle);
        p=by+hinge.xyz+motion_rotate(p-hinge.xyz,axle.xyz,s,c);
        n=motion_rotate(n,axle.xyz,s,c);
    }
    return MachineVertex(p,n);
}
