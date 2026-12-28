struct Params { origin:vec4f, wind:vec4f, tint:vec4f, launch:vec4f, clock:vec4f, offset:vec4f, boxes:array<vec4f,16> }
struct Piece { center:vec4f, velocity:vec4f, rotation:vec4f, color:vec4f }
@group(0) @binding(0) var<uniform> u:Params;
@group(0) @binding(1) var<storage,read_write> pieces:array<Piece>;
@group(0) @binding(2) var<storage,read_write> draw_args:vec4u;
fn rand(k:u32)->f32{
    var h=k*747796405u+2891336453u;
    h=((h>>((h>>28u)+4u))^h)*277803737u;
    return f32((h>>22u)^h)/4294967296.;
}
@compute @workgroup_size(64) fn integrate(@builtin(global_invocation_id) id:vec3u){
    if id.x>=u32(u.clock.w){return;}
    let window=u32(u.launch.w);
    let count=u32(u.clock.w);
    let now=u32(u.clock.y);
    let active_count=min(count,(now*count+max(window,1u)-1u)/max(window,1u));
    if id.x==0u {draw_args=vec4u(24u,active_count,0u,0u);}
    if id.x>=active_count{return;}
    let birth=(id.x*window)/count;
    let k=id.x+u32(u.clock.z)*13933u;
    var p=pieces[id.x];
    let dt=1./120.;
    if u32(u.clock.x)<=birth {
        let theta=rand(k)*6.283185;
        let dir=vec3f(cos(theta),0.,sin(theta));
        let scale=u.tint.w*(.16+.84*pow(rand(k+17u),3.));
        p.center=vec4f(u.origin.xyz+u.offset.xyz+dir*rand(k+37u)*.2+vec3f(0.,scale,0.),scale);
        let velocity=dir*u.launch.x*(.12+.88*sqrt(rand(k+71u)))+vec3f(0.,u.launch.y*(.23+rand(k+11u)),0.);
        p.velocity=vec4f(velocity,rand(k+5u)*24.-12.);
        p.rotation=vec4f(theta,rand(k+31u)*6.,rand(k+41u),scale);
    }
    var pos=p.center.xyz;
    var vel=p.velocity.xyz;
    var spin=p.velocity.w;
    for(var tick=max(u32(u.clock.x),birth);tick<u32(u.clock.y);tick++){
        let drag=.35+.55*p.rotation.z;
        let r=pos-u.origin.xyz-u.offset.xyz;
        vel+=u.offset.w*vec3f(-r.z,0.,r.x)*dt/(.2+dot(r.xz,r.xz));
        vel+=(u.wind.xyz-vel)*drag*dt+vec3f(0.,-9.81*dt,0.);
        // Sweep the centre against boxes expanded by the fragment radius.
        let step=vel*dt;
        var normal=vec3f(0.);
        var fraction=1.;
        for(var i=0u;i<16u;i+=2u){
            if u.boxes[i].w==0. {break;}
            let lo=u.boxes[i].xyz-vec3f(p.rotation.w*.56);
            let hi=u.boxes[i+1u].xyz+vec3f(p.rotation.w*.56);
            let parallel=abs(step)<vec3f(.0000001);
            if any(parallel & ((pos<lo)|(pos>hi))){continue;}
            let inverse=1./select(step,vec3f(1.),parallel);
            let a=(lo-pos)*inverse;
            let b=(hi-pos)*inverse;
            let entry=select(min(a,b),vec3f(-1e20),parallel);
            let exit_t=select(max(a,b),vec3f(1e20),parallel);
            let t=max(entry.x,max(entry.y,entry.z));
            if t>=0. && t<=fraction && t<=min(exit_t.x,min(exit_t.y,exit_t.z)){
                fraction=t;
                normal=select(select(vec3f(0.,0.,1.),vec3f(0.,1.,0.),t==entry.y),vec3f(1.,0.,0.),t==entry.x)*(-sign(step));
            }
        }
        pos+=step*fraction;
        if dot(normal,normal)>0. {
            vel-=normal*((1.+u.wind.w)*dot(normal,vel));
            pos+=normal*.0001;
            spin*=.67;
        }
        p.rotation.x+=spin*dt;
        p.rotation.y+=spin*.73*dt;
        let floor_y=u.origin.w+p.rotation.w*.56;
        if pos.y<floor_y && vel.y<0. {
            pos.y=floor_y+(floor_y-pos.y)*u.wind.w;
            vel*=vec3f(.69,-u.wind.w,.69);
            if vel.y<.12 {vel.y=0.;pos.y=floor_y;}
            spin*=.67;
        }
    }
    let t=f32(now-birth)*dt/max(dt,u.launch.z-f32(birth)*dt);
    p.center=vec4f(pos,p.rotation.w*(1.-smoothstep(.68,1.,t)));
    p.velocity=vec4f(vel,spin);
    p.color=vec4f(u.tint.rgb*(.35+.9*p.rotation.z)*exp(-3.7*t)+vec3f(.05,.037,.03),1.);
    pieces[id.x]=p;
}
