// Instanced quad. cell.xy carries time and seed angle.
fn fx_hash(q:vec2f)->f32 {
    var p=fract(vec3f(q.xyx)*vec3f(.1031,.103,.0973));
    p+=dot(p,p.yzx+33.33);
    return fract((p.x+p.y)*p.z);
}
fn fx_noise(q:vec2f)->f32 {
    let c=floor(q);
    let d=fract(q);
    let f=d*d*(3.-2.*d);
    return mix(mix(fx_hash(c),fx_hash(c+vec2f(1.,0.)),f.x),
        mix(fx_hash(c+vec2f(0.,1.)),fx_hash(c+vec2f(1.)),f.x),f.y);
}
fn fx_field(q:vec2f)->f32 {
    let m=mat2x2f(1.72,1.21,-1.21,1.72);
    let a=m*q+7.1;
    let b=m*a-1.7;
    return .5*fx_noise(q)+.27*fx_noise(a)+.15*fx_noise(b)+.08*fx_noise(m*b);
}
fn fx_line(d:f32,w:f32)->f32 {
    return 1.-smoothstep(0.,w,abs(d));
}
// Bodies that fly. The quad runs along the flight: uv.y is 1 at the front.
// `k` is its half length in half widths.
//
// One hue gives a whole fire: deep at the rim, the hue itself, and near white
// where it is hottest.
fn fx_heat(hue:vec3f,heat:f32)->vec3f {
    let top=max(max(hue.r,hue.g),max(hue.b,.001));
    let deep=hue*hue/top;
    let white=mix(hue,vec3f(top),.3);
    return mix(mix(deep*.5,hue,smoothstep(.06,.42,heat)),white,smoothstep(.55,.95,heat));
}
// A round, burning head with a torn tail that licks behind it.
fn fx_ball(q:vec2f,uv_y:f32,k:f32,t:f32,seed:f32,hue:vec3f)->vec4f {
    let back=(1.-uv_y)*2.*k-1.;
    let u=clamp(back/max(2.*k-2.,1.2),0.,1.);
    let sway=fx_field(vec2f(q.x*.7+seed,back*.6-t*6.))-.5;
    let x=q.x+sway*(.2+1.7*u)*smoothstep(0.,1.4,back);
    let lick=fx_field(vec2f(x*2.7-seed,back*1.25-t*10.));
    let head=length(vec2f(q.x,back))/.74;
    // Behind the head the flames close in, then tear into separate tongues.
    let wide=.76*pow(1.-u,.7)+.02;
    let tail=(1.-pow(abs(x)/wide,2.))*(1.-u*.75)-(lick-.3)*(.35+2.1*u);
    // The head stays round: small flames only fray its edge.
    let rim=1.-pow(head,4.)-(fx_field(vec2f(q.x*3.1+seed,back*3.1-t*7.))-.42)*1.*smoothstep(.4,1.,head);
    let heat=max(rim,select(-1.,tail*.8,back>0.));
    // The ball has a crust: dark plates drift over the glow.
    let crust=fx_field(vec2f(q.x*2.9+seed*1.7,back*2.9-t*2.2));
    let ball=1.-smoothstep(.55,.95,head);
    let shown=mix(heat*.5,.8-.85*smoothstep(.34,.6,crust)-.3*head*head,ball);
    let a=smoothstep(.02,.26,heat)*(1.-smoothstep(.88,1.,abs(q.x)))*(1.-smoothstep(.85,1.,u));
    return vec4f(fx_heat(hue,shown),a);
}
// A long crystal that turns about its flight: plates catch the light in turn.
fn fx_shard(q:vec2f,uv_y:f32,t:f32,seed:f32,hue:vec3f)->vec4f {
    let y=1.-2.*uv_y;
    let chip=.07*(fx_noise(vec2f(y*5.+seed,seed))-.5);
    let h=(select(pow(max(1.-(y+.42)/1.42,0.),.75),(y+1.)/.58,y<-.42)*.74+chip)*step(abs(y),1.);
    let x=q.x;
    let side=abs(x)/max(h,.001);
    let top=max(max(hue.r,hue.g),max(hue.b,.001));
    let turn=acos(clamp(x/max(h,.001),-1.,1.))+t*7.+seed;
    let plate=turn/1.0471976;
    let facing=(floor(plate)+.5)*1.0471976-t*7.-seed;
    let lit=pow(max(cos(facing-1.05),0.),2.);
    let seam=min(fract(plate),1.-fract(plate));
    let vein=fx_line(fx_noise(vec2f(x*3.+seed,y*4.))-.5,.05)*.25;
    let edge=smoothstep(.72,.98,side)+fx_line(seam,.05)*.55+vein;
    let body=1.-smoothstep(.95,1.02,side);
    let halo=exp(-max(abs(x)-h,0.)*8.)*(1.-body)*.22*(1.-smoothstep(.7,1.,abs(x)))*(1.-smoothstep(.8,1.,abs(y)));
    let ice=mix(hue*hue/top*.3,mix(hue,vec3f(top),.45),lit*.75)+vec3f(top)*edge*.45;
    return vec4f(mix(hue,ice,body),body*(.62+.38*lit)+halo);
}
fn fx_material(v:EffectVertex)->vec4f {
    let q=v.uv*2.-1.;
    let r=length(q);
    let t=v.cell.x;
    let seed=v.cell.y;
    var a=0.;
    var tint=vec3f(1.);
    switch u32(v.mode_layer.x+.5) {
        case 4u:{ a=exp(-6.*r*r)*(1.-smoothstep(.7,1.,r)); }
        case 5u,10u:{
            // The radial envelope is zero here, before either noise field.
            if r>=1. {return vec4f(0.);}
            let uv=q*2.3+vec2f(seed,t*2.);
            let wind=fx_field(uv*.86-t*.7);
            let n=fx_field(uv+wind*2.);
            let flame=1.-r+(.5-n)*.92;
            a=smoothstep(.02,.88,flame)*(1.-smoothstep(.68,1.,r));
            if v.mode_layer.x<6. {
                tint=vec3f(.85,.32,.11)+vec3f(.28,.85,1.6)*smoothstep(.4,1.,flame);
                a*=.32+1.5*fx_line(flame-.59,.19)+.9*flame;
            }
        }
        case 6u:{
            let n=fx_field(q*5.+seed+t*.9);
            let d=r-.77+(n-.5)*.105;
            a=fx_line(d,.033)+fx_line(d,.16)*n*.6+fx_line(d+.08,.009);
        }
        case 7u:{
            let theta=atan2(q.y,q.x);
            let sector=fract(theta*3.8197186+.5)-.5;
            let u=vec2f(sector*.2,r-.763);
            let glyph=abs(abs(u.x)+abs(u.y)*.63-.042);
            let spoke=fx_line(sector,.055)*smoothstep(.86,.9,r)*(1.-smoothstep(.91,.99,r));
            let braid=fx_line(abs(r-.56)-.07*cos(6.*theta),.013);
            a=fx_line(r-.87,.015)+fx_line(r-.846,.006)+fx_line(r-.67,.014)
                +fx_line(glyph,.009)+spoke+braid+fx_line(r-.45,.006);
            a+=.14*fx_line(r-.77,.22)+.08*fx_line(r-.53,.13);
        }
        case 8u:{
            a=exp(-r*r*14.)+.7*exp(-abs(q.y)*95.-abs(q.x)*3.)
                +.48*exp(-abs(q.x)*65.-abs(q.y)*5.);
            a*=1.-smoothstep(.72,1.,r);
        }
        case 11u:{
            let core=fx_line(q.x,.14);
            a=core+.56*fx_line(q.x,.51)+.24*fx_line(q.x,1.);
            tint=vec3f(.9+core);
        }
        case 9u:{
            let y=v.uv.y;
            let k=seed+floor(t*14.)*4.2;
            let j=vec2f(y*6.,k);
            let edge=4.*y*(1.-y);
            let path=(fx_field(j)*1.5-.75+.25*(fx_noise(j*11.)-.5))*edge;
            let d=abs(q.x-path);
            let fork=path+edge*(.36*sin(y*11.+k)+.21*(fx_field(j*3.)-.5));
            a=fx_line(d,.045)+.28*exp(-d*10.)+.65*fx_line(q.x-fork,.028)*edge;
            tint+=vec3f(1.8,.7,.1)*fx_line(d,.022);
        }
        case 12u,13u:{
            var body:vec4f;
            if v.mode_layer.x<12.5 {body=fx_ball(q,v.uv.y,v.cell.z,t,seed,v.color.rgb);}
            else {body=fx_shard(q,v.uv.y,t,seed,v.color.rgb);}
            // The caller multiplies by the layer's colour, these have shaded it already.
            return vec4f(body.rgb/max(v.color.rgb,vec3f(.001)),body.a);
        }
        default:{}
    }
    return vec4f(tint,a);
}

@vertex fn vs_spell(
    @builtin(vertex_index) i:u32, @location(0) center:vec4f,
    @location(1) x:vec4f, @location(2) y:vec4f, @location(3) color:vec4f
)->EffectVertex {
    let uv=array<vec2f,6>(vec2f(0.,0.),vec2f(1.,0.),vec2f(1.,1.),
                          vec2f(0.,0.),vec2f(1.,1.),vec2f(0.,1.))[i];
    let p=center.xyz+x.xyz*(uv.x*2.-1.)+y.xyz*(1.-uv.y*2.);
    return EffectVertex(cam.vp*vec4f(p,1.),p,uv,color,
        vec4f(x.w,y.w,length(y.xyz)/max(length(x.xyz),.0001),0.),vec2f(center.w,0.));
}

// No per-mote uploads or GPU readback. A block contains 128 cyclic paths.
fn fx_random(key:u32)->f32 {
    var h=key*747796405u+2891336453u;
    h=((h>>((h>>28u)+4u))^h)*277803737u;
    return f32((h>>22u)^h)/4294967296.;
}
@vertex fn vs_field(
    @builtin(vertex_index) i:u32, @location(0) origin:vec4f,
    @location(1) drift:vec4f, @location(2) settings:vec4f, @location(3) color:vec4f
)->EffectVertex {
    let k=u32(drift.w)*128u+i/6u;
    let phase=fx_random(k);
    let theta=fx_random(k^0xf341u)*6.283185;
    let radius=sqrt(fx_random(k^0x6df32u))*settings.x;
    let age=fract(origin.w/settings.y+phase);
    let angle=age*6.283185+theta;
    var offset=vec3f(cos(theta),0.,sin(theta))*radius;
    var curl=settings.z*vec3f(sin(angle),.27*sin(angle*3.),cos(angle));
    let boxed=settings.x<0.;
    if boxed {
        // The motes of a place fill a box, -x wide and z high, and sway a little.
        offset=(vec3f(fx_random(k^0x6df32u),fx_random(k^0x2c1b3u),fx_random(k^0x91e10u))-.5)
              *vec3f(-settings.x,settings.z,-settings.x)-.5*drift.xyz*settings.y;
        curl=.45*vec3f(sin(angle),.4*sin(angle*2.),cos(angle));
    }
    let p=origin.xyz+offset+age*drift.xyz*settings.y+curl;
    let uv=array<vec2f,6>(vec2f(0.,0.),vec2f(1.,0.),vec2f(1.,1.),
                          vec2f(0.,0.),vec2f(1.,1.),vec2f(0.,1.))[i%6u];
    let axes=transpose(cam.vp);
    let clip=cam.vp*vec4f(p,1.);
    var size=abs(settings.w)*(.4+.85*fx_random(k^0x739au));
    var near_fade=1.;
    if settings.w<0. {
        near_fade=smoothstep(0.3,1.5,distance(p,cam.eye_time.xyz));
        // Limit the diameter to 0.45% of viewport height at any FOV.
        size=min(size,0.0045*max(clip.w,0.)/length(axes[1].xyz));
    }
    if boxed {
        // None in the face, and a far one still a point of light a pixel or two wide.
        near_fade=smoothstep(.6,2.5,distance(p,cam.eye_time.xyz));
        size=max(size,.0011*max(clip.w,0.)/length(axes[1].xyz));
    }
    let xy=(2.*uv-1.)*vec2f(length(axes[0].xyz),length(axes[1].xyz))*size;
    let fade=sin(age*3.141593)*(.7+.3*cos(4.*angle));
    return EffectVertex(clip+vec4f(xy,0.,0.),p,uv,
        vec4f(color.rgb,color.w*fade*near_fade),vec4f(0.),vec2f(4.,0.));
}

fn piece_corner(side:u32)->vec3f{return vec3f(select(0.,select(.8,-.73,side==2u),side%2u==0u),0.,select(0.,select(.53,-.53,side==3u),side%2u==1u));}
// An asymmetric octahedron. Faces share a rigid transform but have separate normals.
@vertex fn vs_piece(@builtin(vertex_index) i:u32, @location(0) center:vec4f,
    @location(1) velocity:vec4f, @location(2) rot:vec4f, @location(3) color:vec4f)->EffectVertex {
    let side=i/3u%4u;
    let a=piece_corner(side);
    let b=piece_corner((side+1u)%4u);
    let top=select(-.58,1.55,i<12u);
    let c=vec3f(.1,top,.08);
    let x=vec3f(cos(rot.x),0.,sin(rot.x));
    let y=vec3f(-sin(rot.x)*sin(rot.y),cos(rot.y),cos(rot.x)*sin(rot.y));
    let m=mat3x3f(x,y,cross(x,y));
    let n=m*normalize(cross(c-a,b-a))*sign(top);
    let p=center.xyz+m*select(select(a,b,i%3u==1u),c,i%3u==2u)*center.w;
    let shade=.23+.77*max(0.,dot(n,normalize(vec3f(.4,.8,.3))));
    return EffectVertex(cam.vp*vec4f(p,1.),p,vec2f(.5),vec4f(color.rgb*shade,1.),vec4f(0.),vec2f(0.));
}
