struct Frame {
  vp: mat4x4f,
  eye: vec4f,
  // altar XZ, light count, collected
  state: vec4f,
  lights: array<vec4f,64>,
  room:vec4f,
  boxes:array<Blocker,97>,
}
@group(0) @binding(0) var<uniform> frame:Frame;
struct Output {
  @builtin(position) clip: vec4f,
  @location(0) world: vec3f,
  @location(1) normal: vec3f,
  @location(2) color: vec3f,
  @location(3) kind: f32,
}
@vertex fn vs(@location(0) p:vec3f,@location(1) n:vec3f,@location(2) color:vec3f,@location(3) kind:f32)->Output {
  if kind==4.0 {
    return Output(vec4f(p.x/504.-1.,1.-p.y/315.,0.,1.),p,n,color,kind);
  }
  var v=p;
  if kind==3.0 && frame.state.w>0.5 {v.y-=4.;}
  return Output(frame.vp*vec4f(v,1.),v,n,color,kind);
}

fn shadow(p:vec3f,light:vec3f)->f32{
    var factor=1.;
    for(var j=0u;j<u32(frame.room.z);j++){
        factor=min(factor,visibility(frame.boxes[j],p,light));
    }
    return factor;
}

@fragment fn fs(v:Output)->@location(0) vec4f {
    if v.kind==4.0 {return vec4f(v.color,v.normal.z);}
    let p=v.world;
    let n=normalize(v.normal);
    let eye=normalize(frame.eye.xyz-p);
    let k=v.kind;
    let floor_mat=k==6.;
    let wood=k==1. || k==5. || k==8.;
    let layer=select(select(1,0,floor_mat),2,wood);
    let up=abs(n.y)>.7;
    var tangent=select(normalize(cross(vec3f(0.,1.,0.),n)+vec3f(.00001,0.,0.)),vec3f(1.,0.,0.),up);
    var uv=vec2f(dot(p,tangent),dot(p,cross(n,tangent)));
    var contact=1.;
    var nearest=100.;
    for(var i=0u;i<u32(frame.room.z);i++){
        let b=frame.boxes[i];
        let q=local_xz(b,p.xz);
        let dist=length(max(abs(q)-b.size.xy,vec2f(0.)));
        if i>0u && i%3u==0u && dist<nearest{
            nearest=dist;
            if k==1. || k==5. {uv=vec2f(q.x,p.y);}
        }
        if n.y>.8 && p.y<.12 {
            contact=min(contact,.23+.77*smoothstep(0.,.46,dist));
        }
    }
    let wall=min(frame.room.x-abs(p.x),frame.room.y-abs(p.z));
    if up {contact*=.35+.65*smoothstep(0.,.42,wall);}
    else {contact*=.45+.55*smoothstep(0.,.39,min(p.y,3.6-p.y));}
    var m=mapped(layer,uv*select(.35,.51,wood),n,tangent,select(.56,1.4,wood));
    if floor_mat{
        m.base=mix(m.base,vec3f(dot(m.base,vec3f(.333))),.79)*.39+vec3f(.041);
        m.normal=normalize(mix(n,m.normal,.4));
        m.rough=.15+.16*m.rough;
    }else if wood{
        m.base=m.base*vec3f(1.65,3.6,4.9)+vec3f(.034,.020,.012);
        m.rough=.26+.25*m.rough;
    }else if k==7. {
        m.base=m.base*vec3f(1.02,1.,.98);
        m.rough=.75;
    }else{
        let metallic=k==9. || k==10.;
        m.base=v.color;
        m.rough=select(.56,.27,metallic);
        m.metal=select(0.,.84,metallic);
        m.normal=normalize(mix(n,m.normal,.12));
    }
    let f=pow(1.-max(0.,dot(eye,n)),4.);
    let reflected_dir=reflect(-eye,m.normal);
    let sky=vec3f(.24,.31,.42)*(.63+.37*m.normal.y);
    var color=m.base*sky*contact*m.ao;
    color+=mix(vec3f(.026),m.base,m.metal)*(.16+.84*max(0.,reflected_dir.y))*contact*(.4+f);
    let start=p+n*.018;
    for(var i=0u;i<u32(frame.state.z);i++){
        let lamp=frame.lights[i].xyz;
        let delta=lamp-p;
        if dot(delta,delta)<42. {
            let shade=shadow(start,lamp);
            let hot=vec3f(1.,.65,.38);
            for(var j=-1;j<=1;j++){
                let d=delta+vec3f(0.,f32(j)*.46,0.);
                color+=direct(m,eye,d,hot*1.75,.36)*shade;
            }
            let mid=(lamp+frame.lights[i^1u].xyz)*.5;
            let along=normalize(frame.lights[i&0xfffffffeu].xyz-mid);
            let strip=lamp+vec3f(-along.z,0.,along.x)*.25;
            let line=vec3f(strip.x,clamp(p.y,1.05,2.39),strip.z);
            color+=hot*.34*exp(-8.*distance(p,line))*shade;
            // A polished surface reflects the full vertical source, including its ends.
            if floor_mat && n.y>.8 {
                let t=max(0.,dot(reflected_dir.xz,strip.xz-p.xz)/max(.0001,dot(reflected_dir.xz,reflected_dir.xz)));
                let hit=p+t*reflected_dir;
                let offset=vec3f(hit.x-strip.x,hit.y-clamp(hit.y,1.05,2.39),hit.z-strip.z);
                let blur=.042+t*m.rough*m.rough*.91;
                color+=hot*.16*shade*exp(-dot(offset,offset)/(blur*blur));
            }
        }
    }
    for(var s=-1;s<=1;s+=2){
        let top=vec3f(f32(s)*1.18,3.43,p.z*.91);
        color+=direct(m,eye,top-p,vec3f(3.8,3.5,3.),.9)*shadow(start,top);
    }
    let well=vec3f(frame.state.x,1.24,frame.state.y);
    let cyan=vec3f(.16,.94,1.);
    color+=direct(m,eye,well-p,cyan*1.65,.47)*shadow(start,well);
    let ring=vec3f(0.,1.68,-frame.room.y+.48);
    color+=direct(m,eye,ring-p,vec3f(1.8,.83,.32),.75)*shadow(start,ring);
    if floor_mat {color*=.24+.76*contact;}
    if k==10. || k==9. {
        let streak=pow(max(0.,dot(reflected_dir,normalize(vec3f(-.6,.23,.93)))),8.);
        color+=m.base*(.08+streak*.82);
    }
    if k==2. {color=v.color*5.;}
    if k==5. {color+=vec3f(.16,.056,.009);}
    if k==3. {
        let reflected=pow(max(0.,dot(reflected_dir,normalize(vec3f(.4,.75,-.4)))),14.);
        let ray=refract(-eye,n,.65);
        let facets=abs(fract((p.y+dot(ray,vec3f(.63,.34,.47)))*2.4)-.5);
        let light=pow(max(0.,dot(ray,normalize(vec3f(.25,-.3,-1.)))),8.);
        color=color*.28+cyan*(.04+.92*f+.48*max(0.,-n.y)+light*(.07+facets*1.35))
              +vec3f(1.5)*reflected+vec3f(.26,.48,.5)*pow(facets*2.,18.);
    }
    if abs(p.z+frame.room.y)<.55{
        let radius=length(p.xy-ring.xy);
        color+=vec3f(1.,.46,.12)*.42*exp(-abs(radius-.825)*19.);
        color+=cyan*.18*exp(-6.*abs(radius-.19))*(1.-frame.state.w);
    }
    let radial=length((v.clip.xy-vec2f(504.,315.))/vec2f(690.,535.));
    color*=1.-.36*radial*radial;
    return vec4f(film(color*.79),1.);
}
