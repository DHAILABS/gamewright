@group(0) @binding(11) var decal_maps:texture_2d_array<f32>;
@group(0) @binding(12) var decal_sampler:sampler;
@group(0) @binding(15) var decal_data:texture_2d_array<f32>;
struct Stamp { center:vec4f, right:vec4f, down:vec4f, tint:vec4f, orm:vec4f, glow_height:vec4f, layers:vec4f }
fn band(d:f32,width:f32)->f32{return 1.-smoothstep(width*.32,width,abs(d));}
fn facets(q:vec2f)->f32{
    let cell=floor(q);
    let p=fract(q);
    var best=vec2f(9.);
    for(var i=0;i<9;i++){
        let off=vec2f(f32(i%3),f32(i/3))-1.;
        let r=cell+off;
        let d=length(off+.13+.74*vec2f(fx_hash(r),fx_hash(r+5.71))-p);
        best=vec2f(min(best.x,d),min(best.y,max(best.x,d)));
    }
    return best.y-best.x;
}
// Lines that stay a pixel wide far away and even at any size. `px` is a pixel and `metre` a
// metre of the ground, both in units of the stamp's radius.
fn drawn(d:f32,half:f32,px:f32)->f32{
    let soft=max(px,half*.22);
    return (1.-smoothstep(half-soft*.5,half+soft*.5,abs(d)))*min(1.,half*2./max(px,1e-4));
}
fn outline(q:vec2f,kind:u32,px:f32,metre:f32)->f32{
    let r=length(q);
    if kind==12u {
        let rim=.985-metre*.05;
        let field=.09*smoothstep(rim-metre*.7,rim,r)*step(r,rim);
        return max(field,max(drawn(r-rim,metre*.032,px),.6*drawn(r-rim+metre*.12,metre*.014,px)));
    }
    // Along the rim from the nearest diagonal, where a diamond stands.
    let a=abs(q);
    let along=(max(a.x,a.y)-min(a.x,a.y))*.70711;
    let studs=drawn(along+abs(r-.8),select(.17,.12,kind==11u),px);
    if kind==11u {return studs;}
    // The arc swells towards its middle and runs out thin at both ends.
    let open=smoothstep(.27,.27+max(px,.03),along);
    let arc=drawn(r-.8,mix(.04,.098,smoothstep(.27,.52,along)),px)*open;
    return max(studs,arc);
}
fn ink(q:vec2f,kind:u32)->f32 {
    let r=length(q);
    let phi=atan2(q.y,q.x);
    let grain=fx_noise(q*103.);
    let n=.72*fx_field(q*6.5)+.28*grain;
    let rim=1.-smoothstep(.68,1.,r);
    switch kind {
        case 0u:{
            let streak=fx_noise(vec2f(cos(phi),sin(phi))*46.);
            let edge=r+.48*(n-.5)+.35*(streak-.5);
            return (1.-smoothstep(.46,.96,edge))*(.65+.35*grain);
        }
        case 1u:{
            let bent=q+vec2f(n-.5,grain-.5)*.048;
            let d=facets(4.*bent);
            let hairline=band(facets(9.*bent),.055);
            return rim*min(1.,band(d,.115)+.32*hairline+.68*band(r,.35));
        }
        case 2u:{
            let sector=abs(fract(phi*.95493+.5)-.5);
            let tip=band(sector*r,.028)+band(abs(sector*r-.13)-.10*fract(r*5.),.022);
            return rim*min(1.,.39*n+tip*.46+band(facets(q*6.+n*.08),.097)*.69);
        }
        case 3u:{
            let h=abs(q.x)-.23;
            let y=q.y+sign(q.x)*.25;
            let sole=length(vec2f(h*1.08,y*.44));
            return (1.-smoothstep(.105,.139,sole))*(.74+.26*n)*step(.22,fract((y+abs(h)*.5)*14.))*step(.044,abs(y-.085));
        }
        case 4u:{
            let tick=fract(phi*1.90986+.5)-.5;
            return max(band(r-.83,.025),max(band(r-.76,.009),band(tick,.058)*band(r-.81,.15)))+.14*rim;
        }
        case 5u:{
            let sector=fract(phi*2.54648+.5)-.5;
            let rune=band(abs(sector)*.27+abs(r-.74)*.84-.067,.016);
            let braid=band(abs(r-.45)-.13*cos(4.*phi),.013);
            return max(max(rune,braid),max(band(r-.86,.012),band(r-.62,.018)));
        }
        case 6u,8u:{
            let blob=smoothstep(.26,.46,n+.45-r);
            let dots=smoothstep(.66,.78,fx_noise(q*25.))*rim;
            return max(dots,blob)*select(.95,.43+grain*.52,kind==8u);
        }
        case 7u:{
            let d=abs(q.x)+q.y*.87;
            return max(band(d+.36,.12),band(d-.06,.10))*rim;
        }
        default:{return rim*(.32*n+.68*band(fract((r+n*.06)*6.)-.5,.14));}
    }
}
// Terrain colour-only stamps retain their historical post-lighting blend.
// Material paint has to reach the albedo before evaluating the lights.
struct Marks {
    factor:vec3f, bias:vec3f, orm:vec4f, emission:vec3f, slope:vec3f,
    overlay_factor:vec3f, overlay_bias:vec3f
}
fn clear_marks()->Marks{
    return Marks(vec3f(1.),vec3f(0.),vec4f(0.),vec3f(0.),vec3f(0.),vec3f(1.),vec3f(0.));
}
fn mark_normal(n:vec3f,m:Marks)->vec3f{
    if all(m.slope==vec3f(0.)){return n;}
    return normalize(n+m.slope-n*dot(n,m.slope));
}
fn mark_orm(base:vec3f,m:Marks)->vec3f{
    return base*(1.-m.orm.w)+m.orm.xyz;
}
fn stamps(p:vec3f,normal:vec3f,ground:bool,weighted:bool)->Marks{
    // Project derivatives before the per-stamp coverage branches.
    let dx=dpdx(p);
    let dy=dpdy(p);
    var result=clear_marks();
    var height=0.;
    for(var i=i32(cam.stamp_count.x)-1;i>=0;i--){
        let s=cam.stamps[i];
        let rel=p-s.center.xyz;
        // Include both corners of a square image and the full projection depth.
        if dot(rel,rel)>2.*s.center.w*s.center.w+s.right.w*s.right.w {continue;}
        let n=cross(s.down.xyz,s.right.xyz);
        let h=abs(dot(n,rel))/s.right.w;
        if h>=1. || abs(dot(n,normal))<.38 {continue;}
        let q=vec2f(dot(rel,s.right.xyz),dot(rel,s.down.xyz))/s.center.w;
        let opacity=s.tint.w*(1.-smoothstep(.75,1.,h));
        let uv=q*.5+.5;
        let scale=.5/s.center.w;
        let ux=vec2f(dot(dx,s.right.xyz),dot(dx,s.down.xyz))*scale;
        let uy=vec2f(dot(dy,s.right.xyz),dot(dy,s.down.xyz))*scale;
        var mask=0.;
        var tint=vec3f(1.);
        var pigment=vec3f(0.);
        if s.down.w>=16. {
            if max(abs(q.x),abs(q.y))>=1. {continue;}
            let paint=textureSampleGrad(decal_maps,decal_sampler,uv,i32(s.down.w)-16,ux,uy);
            mask=paint.a*opacity;
            tint=vec3f(1.-mask);
            pigment=paint.rgb*s.tint.rgb*opacity;
        } else {
            if dot(q,q)>=1. {continue;}
            let kind=u32(s.down.w);
            if kind>=10u {
                mask=outline(q,kind,2.*max(length(ux),length(uy)),1./s.center.w);
            } else {
                mask=ink(q,kind);
            }
            mask=clamp(mask,0.,1.)*opacity;
            tint=mix(vec3f(1.),min(vec3f(1.),s.tint.rgb),mask);
            pigment=max(s.tint.rgb-1.,vec3f(0.))*mask;
        }
        if mask<=0. {continue;}
        let material=s.layers.x>=0. || s.layers.y>=0. || s.orm.w>0. || s.glow_height.w!=0.;
        result.factor*=tint;
        result.bias*=tint;
        result.overlay_bias*=tint;
        if ground && !(weighted && material) {
            result.overlay_factor*=tint;
            result.overlay_bias+=pigment;
        } else {
            result.bias+=pigment;
            if ground && s.down.w>=16. {
                // A later painted layer can cover an older opaque overlay.
                result.overlay_factor=mix(result.overlay_factor,vec3f(1.),mask);
            }
        }
        if s.layers.x>=0. {
            // RGB tangent normal, +Y towards the top of the source image.
            let enc=textureSampleGrad(decal_data,decal_sampler,uv,i32(s.layers.x),ux,uy).rgb;
            let t=(enc*255.-128.)/127.;
            let slope=(s.right.xyz*t.x-s.down.xyz*t.y)/max(.1,t.z);
            result.slope=mix(result.slope,slope,mask);
        }
        var finish=s.orm;
        if s.layers.y>=0. {
            let rgb=textureSampleGrad(decal_data,decal_sampler,uv,i32(s.layers.y),ux,uy).rgb;
            finish=vec4f(rgb*select(vec3f(1.),finish.rgb,finish.w>0.),1.);
        }
        // Premultiplied channels preserve the underlying material through fades.
        if finish.w>0.{result.orm=mix(result.orm,finish,mask);}
        var emission=s.glow_height.rgb;
        if s.layers.z>=0. {
            emission*=textureSampleGrad(decal_maps,decal_sampler,uv,i32(s.layers.z),ux,uy).rgb;
        }
        result.emission+=emission*mask;
        height+=s.glow_height.w*mask;
    }
    // Reconstruct a world-space slope from the final mask. Screen derivatives
    // follow the projected pattern through rotation, perspective and animation.
    let delta=vec2f(dpdx(height),dpdy(height));
    let tx=cross(dy,normal);
    let ty=cross(normal,dx);
    let det=dot(dx,tx);
    if height!=0. && abs(det)>1e-12 {
        result.slope-=(tx*delta.x+ty*delta.y)/det;
    }
    result.slope/=max(1.,length(result.slope)*.5);
    if ground {
        // Factor out the post-lighting blend from the accumulated colour.
        let divisor=max(result.overlay_factor,vec3f(1e-7));
        result.factor/=divisor;
        result.bias/=divisor;
    }
    return result;
}
