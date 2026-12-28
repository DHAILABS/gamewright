// Full-screen passes between the HDR scene and the 8-bit frame.
const round2_lighting = true;
struct Params {
    // exposure, tone curve (0 clamp, 1 Reinhard, 2 ACES), bloom strength, saturation
    look:vec4f,
    // contrast, vignette, bloom threshold, bloom knee
    more:vec4f,
    // occlusion strength (0 off), custom curve, smooth edges, unused
    ao:vec4f,
    curve:array<vec4f,4>,
}
@group(0) @binding(0) var<uniform> params:Params;
@group(0) @binding(1) var source:texture_2d<f32>;
@group(0) @binding(2) var smooth_edge:sampler;
@group(0) @binding(3) var glow:texture_2d<f32>;
@group(0) @binding(4) var occlusion:texture_2d<f32>;

struct Corner { @builtin(position) clip:vec4f, @location(0) uv:vec2f }
@vertex fn vs(@builtin(vertex_index) i:u32)->Corner {
    let uv=vec2f(f32((i<<1u)&2u),f32(i&2u));
    return Corner(vec4f(uv*vec2f(2.,-2.)+vec2f(-1.,1.),0.,1.),uv);
}
// Four bilinear taps average a 4x4 block of the source. That covers a
// half-size target with overlap and a quarter-size target exactly.
fn box(uv:vec2f)->vec3f {
    let t=1./vec2f(textureDimensions(source));
    return 0.25*(textureSampleLevel(source,smooth_edge,uv+t*vec2f(-1.,-1.),0.).rgb
        +textureSampleLevel(source,smooth_edge,uv+t*vec2f(1.,-1.),0.).rgb
        +textureSampleLevel(source,smooth_edge,uv+t*vec2f(-1.,1.),0.).rgb
        +textureSampleLevel(source,smooth_edge,uv+t*vec2f(1.,1.),0.).rgb);
}
// Keep only what is brighter than the threshold, with a soft knee below it.
@fragment fn fs_bright(p:Corner)->@location(0) vec4f {
    var c=min(max(box(p.uv),vec3f(0.)),vec3f(64.));
    if params.ao.x>0. {
        let occ=textureSampleLevel(occlusion,smooth_edge,p.uv,0.).r;
        let fade_hdr=1.-smoothstep(1.6,2.8,max(c.r,max(c.g,c.b)));
        c*=1.-params.ao.x*occ*fade_hdr;
    }
    let peak=max(c.r,max(c.g,c.b));
    let knee=max(params.more.w,0.0001);
    let soft=clamp(peak-params.more.z+knee,0.,2.*knee);
    let keep=max(soft*soft/(4.*knee),peak-params.more.z)/max(peak,0.0001);
    return vec4f(c*keep,1.);
}
@fragment fn fs_down(p:Corner)->@location(0) vec4f {
    return vec4f(box(p.uv),1.);
}
// A 3x3 tent, added onto the next larger level.
@fragment fn fs_up(p:Corner)->@location(0) vec4f {
    let t=1./vec2f(textureDimensions(source));
    var sum=vec3f(0.);
    for(var y=-1;y<=1;y++){
        for(var x=-1;x<=1;x++){
            let w=f32((2-abs(x))*(2-abs(y)));
            sum+=w*textureSampleLevel(source,smooth_edge,p.uv+t*vec2f(f32(x),f32(y)),0.).rgb;
        }
    }
    return vec4f(sum/16.,1.);
}
fn aces(x:vec3f)->vec3f {
    return clamp(x*(2.51*x+0.03)/(x*(2.43*x+0.59)+0.14),vec3f(0.),vec3f(1.));
}
// Contrast lifts white itself to `top`. Ease what lies between the knee and there in under
// white by one factor for all three colours, so light things keep their shading and hue.
// The higher the contrast, the lower the knee: none at 1, .91 at 1.06, .55 at 1.26.
fn soft_end(peak:f32)->f32 {
    let top=.18*pow(1./.18,params.more.x);
    let knee=max(1.-.8*(top-1.),.45);
    let over=peak-knee;
    if top<=1.0001 || over<=0. {return 1.;}
    return (knee+over/(1.+over*(1./(1.-knee)-1./(top-knee))))/peak;
}
// Inputs are linear. The display targets are decoded once at load.
// Ease the last tenth into a horizontal tangent at the sky target.
fn grade_curve(c:vec3f)->vec3f {
    let y=dot(c,vec3f(.2126,.7152,.0722));
    let scene=min(1.,.18*pow(y/.18,params.more.x));
    let u=saturate((scene-.9)*10.);
    let x=scene+(1.-scene)*u*u;
    var segment=0u;
    var t=x/.05;
    if x>=.45 {segment=3u; t=(x-.45)/.55;}
    else if x>=.18 {segment=2u; t=(x-.18)/.27;}
    else if x>=.05 {segment=1u; t=(x-.05)/.13;}
    let k=params.curve[segment];
    let value=k.x+t*(k.y+t*(k.z+t*k.w));
    return value*(1.+(c-y)/max(y,1.e-6));
}
// Smooth the stairs along edges, after Lottes' FXAA: find the edge a pixel lies
// on, follow it both ways to its ends, and mix in the neighbour across it by how
// reach along the step the pixel is. Brightness is judged as the eye will see it,
// not as light, or a bright sky would hide every edge against it.
fn seen(c:vec3f)->f32 {
    let y=max(dot(c,vec3f(.2126,.7152,.0722)),0.)*params.look.x;
    return sqrt(y/(y+.6));
}
fn seen_at(uv:vec2f)->f32 { return seen(textureSampleLevel(source,smooth_edge,uv,0.).rgb); }
fn scene_at(uv:vec2f)->vec3f {
    let here=textureSampleLevel(source,smooth_edge,uv,0.).rgb;
    if params.ao.z<=0. { return here; }
    let t=1./vec2f(textureDimensions(source));
    let m=seen(here);
    let n=seen_at(uv+vec2f(0.,-t.y)); let s=seen_at(uv+vec2f(0.,t.y));
    let w=seen_at(uv+vec2f(-t.x,0.)); let e=seen_at(uv+vec2f(t.x,0.));
    let high=max(m,max(max(n,s),max(w,e)));
    let range=high-min(m,min(min(n,s),min(w,e)));
    if range<max(.035,high*.125) { return here; }
    let nw=seen_at(uv+vec2f(-t.x,-t.y)); let ne=seen_at(uv+vec2f(t.x,-t.y));
    let sw=seen_at(uv+vec2f(-t.x,t.y)); let se=seen_at(uv+t);
    // Does the edge run level or upright?
    let level=abs(nw+sw-2.*w)+2.*abs(n+s-2.*m)+abs(ne+se-2.*e);
    let upright=abs(nw+ne-2.*n)+2.*abs(w+e-2.*m)+abs(sw+se-2.*s);
    let level_edge=level>=upright;
    let before=select(w,n,level_edge); let after=select(e,s,level_edge);
    let back=abs(before-m)>=abs(after-m);
    let across=select(vec2f(t.x,0.),vec2f(0.,t.y),level_edge)*select(1.,-1.,back);
    let along=select(vec2f(0.,t.y),vec2f(t.x,0.),level_edge);
    let other=select(after,before,back);
    let middle=.5*(m+other);
    let steep=.25*abs(other-m);
    // Between the two rows the filter reads their mean. It changes where the edge ends.
    let start=uv+across*.5;
    var reach=array<f32,2>(0.,0.);
    var gap=array<f32,2>(0.,0.);
    for(var side=0;side<2;side++){
        let way=along*select(-1.,1.,side==1);
        var at=1.;
        var d=0.;
        for(var i=0;i<5;i++){
            d=seen_at(start+way*at)-middle;
            if abs(d)>=steep || i==4 {break;}
            at+=select(1.5,exp2(f32(i)),i>0);
        }
        reach[side]=at; gap[side]=d;
    }
    let closer=select(1,0,reach[0]<reach[1]);
    // Only the pixels on the side where the step ends lean over it.
    let leans=(gap[closer]<0.)!=(m-middle<0.);
    var amount=select(0.,.5-reach[closer]/(reach[0]+reach[1]),leans);
    // A lone bright or dark dot has no edge to follow.
    let mean=(2.*(n+s+w+e)+nw+ne+sw+se)/12.;
    let lone=smoothstep(0.,1.,saturate(abs(mean-m)/range));
    // A spark shines by itself and is meant to be a dot.
    let spark=smoothstep(1.5,3.,max(here.r,max(here.g,here.b)));
    amount=max(amount,lone*lone*.6*(1.-spark));
    // Mix as seen, so one bright side does not win every edge.
    let there=textureSampleLevel(source,smooth_edge,uv+across,0.).rgb;
    let a=here/(1.+max(here.r,max(here.g,here.b))*params.look.x);
    let b=there/(1.+max(there.r,max(there.g,there.b))*params.look.x);
    let c=mix(a,b,amount);
    return c/max(1.-max(c.r,max(c.g,c.b))*params.look.x,1e-3);
}
// The filter alone, for scenes without post-processing.
@fragment fn fs_edges(p:Corner)->@location(0) vec4f { return vec4f(scene_at(p.uv),1.); }
@fragment fn fs_final(p:Corner)->@location(0) vec4f {
    var c=max(scene_at(p.uv),vec3f(0.));
    if params.ao.x>0. {
        let occ=textureSampleLevel(occlusion,smooth_edge,p.uv,0.).r;
        let fade_hdr=1.-smoothstep(1.6,2.8,max(c.r,max(c.g,c.b)));
        c*=1.-params.ao.x*occ*fade_hdr;
    }
    if params.look.z>0. {
        c+=textureSampleLevel(glow,smooth_edge,p.uv,0.).rgb*params.look.z;
    }
    c*=params.look.x;
    if round2_lighting && params.ao.y>0. {
        c=grade_curve(c);
    } else {
        if params.look.y>1.5 { c=aces(c); }
        else if params.look.y>0.5 { c=c/(1.+c); }
        c=clamp(c,vec3f(0.),vec3f(1.));
    }
    if params.look.w!=1. {
        c=max(mix(vec3f(dot(c,vec3f(0.2126,0.7152,0.0722))),c,params.look.w),vec3f(0.));
    }
    if round2_lighting && params.ao.y>0. {
        // Preserve RGB ratios for saturated highlights above display white.
        c/=max(1.,max(c.r,max(c.g,c.b)));
    } else if params.more.x!=1. {
        c=0.18*pow(c/0.18,vec3f(params.more.x));
        c*=soft_end(max(c.r,max(c.g,c.b)));
    }
    if params.more.y>0. {
        c*=1.-params.more.y*smoothstep(0.45,1.,length(p.uv-0.5)*1.4142);
    }
    return vec4f(c,1.);
}
