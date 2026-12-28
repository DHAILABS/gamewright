// Shared by every 3D scene shader. Keep in step with lights.rs.
struct LocalLight { place:vec4f, color:vec4f, aim:vec4f }
// Inverse square with a smooth cut at the range. A point light passes the cone test everywhere.
fn local_light_at(l:LocalLight,p:vec3f,n:vec3f)->vec3f {
    let delta=l.place.xyz-p;
    let d2=dot(delta,delta);
    let d=sqrt(max(d2,0.000001));
    let r=d/l.place.w;
    let window=clamp(1.-r*r*r*r,0.,1.);
    let dir=delta/d;
    let cone=smoothstep(l.aim.w,l.color.w,dot(-dir,l.aim.xyz));
    return l.color.rgb*(window*window/(1.+d2))*cone*max(dot(n,dir),0.);
}
