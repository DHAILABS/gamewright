// Candlelight, rain through leaded panes and floating motes.
fn deform(v:Point,t:f32,actor:vec3f)->vec3f{
    if v.instance.x==7. {return v.p+vec3f(.006*sin(19.*t+v.p.z),.018*cos(11.*t+v.p.x),0.);}
    if v.instance.z==42. {
        let hem=v.uv.y*v.uv.y;
        let flutter=sin(t*5.3-v.uv.y*4.+v.uv.x*11.+v.p.x);
        return v.p+hem*vec3f(.014*flutter,.018*flutter,.021*cos(t*4.+v.uv.x*18.-v.uv.y*9.));
    }
    return v.p;
}
fn illuminate(v:Vertex)->vec4f{
    let k=u32(v.instance.x);
    let p=v.p;
    let t=frame.now.eye.w;
    let cape=v.instance.z==42.;
    var n=unit_or(v.n,vec3f(0.,1.,0.));
    let facet=unit_or(cross(dpdx(p),dpdy(p)),n);
    let view=unit_or(frame.now.eye.xyz-p,vec3f(0.,0.,1.));
    if cape {
        // Two-sided woven fabric. The normal follows the deformed links.
        n=select(-facet,facet,dot(facet,view)>0.);
    }
    if k==7u{return vec4f(v.tint*(2.14+.25*cos(t*13.+p.x)),.54);}
    if k==8u{
        let rain=pow(saturate(sin(214.*p.z+sin(8.*p.z))*cos(9.*p.y+19.*t+237.*p.z)),6.);
        return vec4f(v.tint*(1.56+rain+sin(p.z*3.6)*.17),.06);
    }
    // All slots have a white base and carry their pigment in the mesh.
    // The Economy path shades matte surfaces without the specular lobe.
    let grain=sin(p.x*423.+p.z*51.+sin(p.y*73.+p.x*14.)*3.)*sin(p.z*163.+sin(p.x*4.)*8.);
    let fiber=cos(p.y*753.)*sin(p.x*478.+p.z*412.);
    let albedo=v.tint*select(1.+.066*fiber,1.+grain*.21,k==1u);
    var light=vec3f(.076,.093,.14)*(.62+.39*n.y);
    var spec=vec3f(0.);
    let metal=k==2u;
    let eye=k==5u;
    let skin=k==4u;
    let hair=k==6u;
    let wrap=select(.09,.43,skin);
    for(var i=0u;i<10u;i++){
        let lamp=frame.lamps[i];
        let d=lamp.at.xyz-p;
        let d2=dot(d,d);
        if d2>=29. {continue;}
        let l=d*inverseSqrt(max(.0001,d2));

        let energy=lamp.energy.rgb*(1.-smoothstep(9.,29.,d2))/(.41+d2);
        let f=saturate((dot(l,n)+wrap)/(1.+wrap));
        light+=f*energy;
        if skin {light+=vec3f(.38,.078,.021)*saturate(-dot(l,n))*energy;}
        if economy && !(eye||metal||skin||hair) {continue;}
        let h=unit_or(l+view,n);
        let nh=select(saturate(dot(n,h)),sqrt(max(0.,1.-h.y*h.y)),hair);
        spec+=energy*pow(nh,select(28.,89.,eye||metal))*select(.018,.54,eye||metal)*f;
    }
    let rim=pow(1.-saturate(dot(n,view)),3.)*select(1.,.12,cape);
    let ambient=select(vec3f(.025,.043,.097),vec3f(.27,.158,.078),hair||k==3u);
    let direct=shadow(p,n)*saturate(dot(n,frame.direction.xyz));
    light+=direct*vec3f(.22,.25,.39);
    return vec4f(albedo*light+spec*select(vec3f(1.),albedo,metal)+rim*ambient,-.05);
}
fn emit(id:u32,corner:vec2f)->Sprite{
    let t=frame.now.eye.w;let seed=f32(id);
    let a=cell_seed(seed+.4); let b=cell_seed(seed+.9);let c=cell_seed(seed+.2);
    var p=vec3f((a-.5)*11.+.26*sin(t+b*8.),fract(b+t*.043)*4.,(c-.6)*9.);
    var size=vec2f(.007);var tint=vec4f(1.2,.73,.38,.36);
    if a<.38{
        p=vec3f((a-.19)*11.,fract(b-t*1.69)*4.,6.+c*3.);
        size=vec2f(.003,.125);tint=vec4f(.49,.69,.91,.64);
    }
    return Sprite(frame.now.vp*vec4f(p+frame.right.xyz*size.x*corner.x+frame.up.xyz*size.y*corner.y,1.),corner,tint,vec4f(0.,0.,0.,.03));
}
fn opacity(s:Sprite)->f32{return saturate(1.-dot(s.uv,s.uv));}
fn grade(uv:vec2f,c:vec3f,halo:vec3f)->vec3f{
    return tonemap((c+frame.camera.z*halo)*exp2(frame.camera.x)*(1.-frame.camera.w*smoothstep(.03,.52,dot(uv-.5,uv-.5))));
}
