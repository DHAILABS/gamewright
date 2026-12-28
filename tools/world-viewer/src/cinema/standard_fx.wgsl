fn deform(v:Point,t:f32,actor:vec3f)->vec3f{return stock_deform(v,t,actor);}
fn illuminate(v:Vertex)->vec4f{return stock_illuminate(v);}
fn emit(id:u32,corner:vec2f)->Sprite{
    let a=cell_seed(f32(id)+.371);
    let b=cell_seed(f32(id)+.651);
    let c=cell_seed(f32(id)+.256);
    let t=frame.now.eye.w;
    let snow=frame.state.w;
    let h=fract(c-t*(1.-snow*.91));
    let p=frame.actor.xyz+vec3f((a-.5)*17.+h,h*11.,(b-.5)*17.);
    let q=p+frame.right.xyz*corner.x*mix(.005,.021,snow)+frame.up.xyz*corner.y*mix(.111,.017,snow);
    return Sprite(frame.now.vp*vec4f(q,1.),corner,vec4f(.73,.85,1.,.45*max(frame.state.z,snow)),vec4f(0.,0.,0.,.06));
}
fn opacity(s:Sprite)->f32{return saturate(1.-dot(s.uv,s.uv));}
fn grade(uv:vec2f,c:vec3f,halo:vec3f)->vec3f{
    let center=uv-.5;
    let v=1.-frame.camera.w*smoothstep(.05,.5,dot(center,center));
    return tonemap((c+frame.camera.z*halo)*exp2(frame.camera.x)*v);
}
