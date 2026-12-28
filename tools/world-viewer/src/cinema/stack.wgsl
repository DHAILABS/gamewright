// The graph compiler supplies instance_surface() and profile(). All layers
// share UV and world position, each gets its own constant and signal bindings.
struct Profile {
    kind:u32, medium:u32, absorption:vec3f, scatter:vec3f, ior:f32,
    thickness:f32, waves:f32, rate:f32, foam:f32, flow:vec2f
}
fn unit_or(p:vec3f,fallback:vec3f)->vec3f{
    return select(fallback,p*inverseSqrt(max(1.e-12,dot(p,p))),dot(p,p)>1.e-10);
}
fn neutral(n:vec3f)->GwSurface{
    var a=GwSurface(vec3f(1.),0.,.4,n,vec3f(0.),1.,1.,GwLayer());
    a.layer.spec=vec4f(1.,1.,1.,1.5);
    a.layer.coat_n=vec4f(n,1.5);
    return a;
}
fn stack_layers(a:GwSurface,b:GwSurface,mask:f32,mode:u32,width:f32,n:vec3f)->GwSurface{
    var t=mask*saturate(b.alpha);
    var s=a;
    if mode==1u{
        // A height map drives coverage. The transition width is in mask units.
        t=smoothstep(.5-.5*width,.5+.5*width,mask)*saturate(b.alpha);
    }
    if mode==2u{
        s.layer.coat=mix(a.layer.coat,vec4f(b.base,b.rough),t);
        s.layer.coat_n=vec4f(unit_or(mix(a.layer.coat_n.xyz,b.n,t),n),mix(a.layer.coat_n.w,max(1.,b.layer.spec.w),t));
        return s;
    }
    if mode==3u{
        // Rotate the detail normal from the geometric frame into the base frame.
        let axis=cross(n,a.n);
        let bend=cross(axis,b.n);
        let mapped=b.n+bend+cross(axis,bend)/max(.0001,1.+dot(n,a.n));
        s.n=unit_or(mix(a.n,mapped,t),a.n);
        s.base*=mix(vec3f(1.),b.base,t);
        s.ao*=mix(1.,b.ao,t);
        s.rough=sqrt(mix(a.rough*a.rough,b.rough*b.rough,t));
        return s;
    }
    s.base=mix(a.base,b.base,t);
    s.n=unit_or(mix(a.n,b.n,t),n);
    s.metal=mix(a.metal,b.metal,t);
    s.rough=sqrt(mix(a.rough*a.rough,b.rough*b.rough,t));
    s.glow=mix(a.glow,b.glow,t);
    s.alpha=t+a.alpha*(1.-t);
    s.ao=mix(a.ao,b.ao,t);
    s.layer.coat=mix(a.layer.coat,b.layer.coat,t);
    s.layer.coat_n=mix(a.layer.coat_n,b.layer.coat_n,t);
    s.layer.spec=mix(a.layer.spec,b.layer.spec,t);
    s.layer.fibre=mix(a.layer.fibre,b.layer.fibre,t);
    s.layer.film=mix(a.layer.film,b.layer.film,t);
    s.layer.trans=mix(a.layer.trans,b.layer.trans,t);
    s.layer.depth=mix(a.layer.depth,b.layer.depth,t);
    s.layer.scatter=mix(a.layer.scatter,b.layer.scatter,t);
    s.layer.velvet=mix(a.layer.velvet,b.layer.velvet,t);
    return s;
}
fn surface_at(v:Vertex)->GwSurface{
    let eye=unit_or(frame.now.eye.xyz-v.p,vec3f(0.,0.,-1.));
    let ctx=GwInputs(v.p,v.p,unit_or(v.n,vec3f(0.,1.,0.)),v.uv,frame.now.eye.w,frame.events,eye);
    var a=instance_surface(u32(v.instance.x),ctx);
    a.base*=v.tint;
    return a;
}
fn is_kind(v:Vertex)->u32{
    let k=profile(u32(v.instance.x)).kind;
    return select(k,u32(v.instance.y),k==0u);
}
fn covered(v:Vertex)->bool{
    if profile(u32(v.instance.x)).medium!=0u{return false;}
    if !needs_cutout(u32(v.instance.x)){return true;}
    return surface_at(v).alpha>=.5;
}
// Analytic height and both partial derivatives, shared by the displaced
// geometry and the surface normal. Time is the pose time, including motion history.
fn wave_field(p:vec2f,t:f32,m:Profile)->vec3f{
    var result=wave_impulse(p,t);
    if ocean_override(){return result;}
    let scale=1./max(.4,m.waves*9.);
    for(var i=0u;i<4u;i++){
        let k=f32(i);
        let dir=gw_rotate(m.flow,array<f32,4>(0.,.46,-.87,.13)[i]);
        let freq=(1.25+k*k*.91)*scale;
        let phase=dot(dir,p)*freq-t*m.rate*sqrt(freq);
        let amp=m.waves/(1.+k*k*1.6);
        result+=amp*vec3f(sin(phase),dir*freq*cos(phase));
    }
    return result;
}
fn stock_deform(v:Point,t:f32,actor:vec3f)->vec3f{
    let m=profile(u32(v.instance.x));
    if m.medium==2u{
        return v.p+vec3f(0.,wave_field(v.p.xz,t,m).x,0.);
    }
    if m.kind==7u||v.instance.y==7.{
        let gust=sin(t*2.+dot(v.p,vec3f(.8,.2,.3)))*.079;
        let wind=frame.wind.xy*(gust+.046*sin(t*3.4+v.p.y*1.8));
        return foliage(v.p,saturate(v.uv.y),wind,actor);
    }
    return v.p;
}
