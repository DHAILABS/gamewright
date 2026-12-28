// Keep the stock graph stack and all lights, shadow and reflection paths.
fn deform(v:Point,t:f32,actor:vec3f)->vec3f{return stock_deform(v,t,actor);}
fn illuminate(v:Vertex)->vec4f{
    var m=v;
    // The two-sided cloth indicator is metadata, not a dirt amount.
    let face=unit_or(cross(dpdx(v.p),dpdy(v.p)),v.n);
    if v.instance.z==42. {
        m.instance.z=0.;
        m.n=select(-face,face,dot(face,frame.now.eye.xyz-v.p)>0.);
    }
    return stock_illuminate(m);
}
fn emit(id:u32,corner:vec2f)->Sprite{
    let count=u32(stage.counts.y);
    if count==0u{return Sprite(vec4f(-2.,0.,0.,1.),corner,vec4f(0.),vec4f(0.));}
    let s=stage.sources[id%count];
    let seed=f32(id/count)+s.delta.w;
    let h=fract(s.origin.w+cell_seed(seed+.7));
    let vel=vec3f(cell_seed(seed+.1)-.5,cell_seed(seed+.5),cell_seed(seed+.3)-.5);
    var p=s.origin.xyz+s.delta.xyz*h;
    var a=sin(3.14159*h);
    if s.delta.y< -5. {
        // Stable cells wrap around the camera. Tilt the quads along the fall
        // vector and fade streaks near the lens instead of expanding sprites.
        let span=s.tint.w;
        let xy=fract(vel.xz-s.origin.xz/span+.5)-.5;
        p+=vec3f(xy.x,0.,xy.y)*span;
        p+=frame.right.xyz*(corner.x*.004)+s.delta.xyz*(.011*corner.y);
        a*=.32*smoothstep(.4,2.,distance(p,frame.now.eye.xyz));
    }else{
        if id/count>=52u{return Sprite(vec4f(-2.,0.,0.,1.),corner,vec4f(0.),vec4f(0.));}
        p+=h*(vel*s.tint.w-vec3f(0.,h*.42,0.));
        p+=(frame.right.xyz*corner.x+frame.up.xyz*corner.y)*(.009+.011*h);
        a*=.81;
    }
    return Sprite(frame.now.vp*vec4f(p,1.),corner,vec4f(s.tint.rgb,a),vec4f(0.,0.,0.,.06));
}
fn opacity(s:Sprite)->f32{let f=saturate(1.-dot(s.uv,s.uv));return f*f;}
fn grade(uv:vec2f,c:vec3f,halo:vec3f)->vec3f{
    let lens=uv-.5;
    return tonemap((c+frame.camera.z*halo)*exp2(frame.camera.x)*(1.-frame.camera.w*smoothstep(.05,.5,dot(lens,lens))));
}
