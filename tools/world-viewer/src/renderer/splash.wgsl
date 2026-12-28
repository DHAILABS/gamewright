@group(0) @binding(0) var brand:texture_2d<f32>;
@group(0) @binding(1) var linear_sampler:sampler;
@group(0) @binding(2) var<uniform> frame:vec4f;

@vertex fn vs(@builtin(vertex_index) id:u32)->@builtin(position) vec4f{
    let uv=vec2f(f32((id<<1u)&2u),f32(id&2u));
    return vec4f(uv*2.-1.,0.,1.);
}

fn hash(p:vec2f)->f32{
    let h=fract(vec3f(p.xyx)*vec3f(0.1031,0.1030,0.0973));
    let q=h+dot(h,h.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
fn stars(p:vec2f,t:f32)->f32{
    let cell=floor(p);
    let h=hash(cell);
    let delta=fract(p)-vec2f(0.15+0.7*fract(h*117.),0.15+0.7*fract(h*39.));
    let b=smoothstep(0.76,1.,h);
    return b*exp(-dot(delta,delta)*1250.)*(0.36+0.23*sin(t*5.+h*312.));
}
fn art(uv:vec2f)->vec4f{
    return textureSampleLevel(brand,linear_sampler,uv,0.);
}
@fragment fn fs(@builtin(position) pos:vec4f)->@location(0) vec4f{
    let t=frame.z;
    let size=min(frame.y,frame.x*1.12);
    let p=(pos.xy-0.5*frame.xy)/size;
    let a=smoothstep(0.,0.17,t)*(1.-smoothstep(0.82,1.,t));
    let ink=vec3f(0.00065,0.0017,0.0055);
    let mint=vec3f(0.07,1.,0.78);
    let teal=vec3f(0.014,0.47,0.64);
    var col=ink+vec3f(0.001,0.01,0.021)*exp(-3.8*dot(p,p));
    let dust=stars(p*28.+vec2f(t*0.27,0.),t)+0.36*stars(p*53.-vec2f(0.,t*0.13),t);
    col+=vec3f(0.54,0.85,1.)*dust*smoothstep(0.26,0.62,length(p));
    // A grazing light travels along the curved edge of a dark planet.
    let h=length(p-vec2f(0.,2.76+0.026*(1.-t)))-2.46;
    let sun=exp(-6.0*p.x*p.x);
    let fire=exp(-80.*pow(abs(p.x-0.17+0.24*t),2.));
    col+=teal*sun*0.065*exp(-max(h,0.)*13.);
    col=mix(ink*0.42+teal*sun*0.006*exp(19.*min(h,0.)),col,smoothstep(-0.001,0.001,h));
    col+=sun*(teal*0.23+mint*fire*0.31)*exp(-abs(h)*155.);
    col+=sun*vec3f(0.43,0.97,1.)*exp(-abs(h)*940.);
    let mark=p+vec2f(0.,0.12);
    col+=mint*0.024*exp(-dot(mark,mark)*62.);
    let k=0.574+0.022*exp(-t*5.);
    let uv=(p+vec2f(0.,0.041))/vec2f(k,k*0.9375)+0.5;
    let d=vec2f(0.25)/(vec2f(k,k*0.9375)*size);
    let logo=0.25*(art(uv+d)+art(uv-d)+art(uv+vec2f(d.x,-d.y))+art(uv+vec2f(-d.x,d.y)));
    let head=1.-smoothstep(0.13,0.16,uv.y);
    let word=smoothstep(0.57,0.63,uv.y);
    let reveal=mix(smoothstep(0.04,0.21,t),smoothstep(0.10,0.27,t),word);
    let sweep=exp(-160.*pow(abs(p.x+0.33-t*0.82+0.17*p.y),2.));
    let rule=(1.-smoothstep(0.0002,0.001,abs(uv.y-0.0815)))*smoothstep(0.126,0.14,abs(p.x))*(1.-smoothstep(0.14,0.215,abs(p.x)));
    col+=mint*rule*0.46;
    col=mix(col,logo.rgb+vec3f(0.44,0.57,0.65)*sweep*(1.-head),logo.a*reveal);
    let spark=(uv-vec2f(0.430,0.495))*vec2f(1.,0.9375);
    col+=mint*exp(-length(spark)*42.)*exp(-180.*(t-0.34)*(t-0.34))*0.85;
    // Fade in display space and dither the dark gradients.
    let rgb=max(vec3f(0.),sqrt(col)*a+vec3f((hash(pos.xy)-0.5)*0.003*a));
    return vec4f(rgb*rgb,1.);
}
