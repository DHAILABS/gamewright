// Directions in xyz and half extents in w. The local light holds the
// normal, centre and conservative sphere used by the shared light grid.
struct RectShape { right: vec4f, up: vec4f }

// Project a spherical polygon edge onto the receiver normal. The angle
// between rays is independent of their lengths, including after clipping.
fn panel_edge(a:vec3f,b:vec3f,n:vec3f)->f32 {
    let c=cross(a,b);
    let s=length(c);
    if s<1e-12 {return 0.;}
    return atan2(s,dot(a,b))*(dot(n,c)/s);
}

// Integrate diffuse and glossy in the same walk around the rectangle.
// Both lobes share the same horizon, and a shear leaves its rays unchanged.
fn panel_integral(centre:vec3f,x:vec3f,y:vec3f,n:vec3f,shear:vec3f,glossy:bool)->vec2f {
    var a=centre-x-y;
    var b=centre+x-y;
    var c=centre+x+y;
    var d=centre-x+y;
    var ha=dot(n,a);
    var exit_ray=vec3f(0.);
    var enter_ray=vec3f(0.);
    var total=vec2f(0.);
    for(var i=0u;i<4u;i++){
        let hb=dot(n,b);
        if ha>0. || hb>0. {
            var u=a;
            var v=b;
            if ha<=0. {
                u=mix(a,b,ha/(ha-hb));
                enter_ray=u;
            } else if hb<=0. {
                v=mix(a,b,ha/(ha-hb));
                exit_ray=v;
            }
            total.x+=panel_edge(u,v,n);
            if glossy {
                total.y+=panel_edge(u-shear*max(ha,0.),v-shear*max(hb,0.),n);
            }
        }
        let first=a;
        a=b;
        b=c;
        c=d;
        d=first;
        ha=hb;
    }
    total+=vec2f(panel_edge(exit_ray,enter_ray,n));
    // Half the projected edge integral divided by pi. Winding reverses
    // on the back of a two-sided emitter.
    return min(vec2f(1.),abs(total)*0.159154943);
}

fn panel_response(l:LocalLight,shape:RectShape,p:vec3f,n:vec3f,base:vec3f,orm:vec4f)->vec3f {
    let delta=l.place.xyz-p;
    let side=dot(-delta,l.aim.xyz);
    if abs(side)<1e-5 || (l.color.w>0. && side<0.) {return vec3f(0.);}
    let x=shape.right.xyz*shape.right.w;
    let y=shape.up.xyz*shape.up.w;
    if dot(n,delta)+abs(dot(n,x))+abs(dot(n,y))<=0. {return vec3f(0.);}
    let u=max(0.,abs(dot(delta,shape.right.xyz))-shape.right.w);
    let v=max(0.,abs(dot(delta,shape.up.xyz))-shape.up.w);
    let ratio2=(u*u+v*v+side*side)/(l.color.w*l.color.w);
    if ratio2>=1. {return vec3f(0.);}
    let window=1.-ratio2*ratio2;
    var shear=vec3f(0.);
    var fresnel=vec3f(0.);
    if orm.w>0. {
        // A roughness-dependent approximation of a glossy lobe. Shear
        // towards the mirror ray and narrow around it on polished surfaces.
        // At roughness one it reduces to a broad cosine distribution.
        let eye=cam.eye_time.xyz-p;
        let view=eye*inverseSqrt(max(dot(eye,eye),1e-10));
        let facing=clamp(dot(view,n),0.,1.);
        let alpha=orm.w*orm.w;
        let slope=(n*facing-view)/max(facing,0.08);
        shear=(1.-alpha)*(slope+n*(1.-alpha));
        fresnel=orm.xyz+(1.-orm.xyz)*pow(1.-facing,5.);
    }
    let weight=panel_integral(delta,x,y,n,shear,orm.w>0.);
    let lit=base*weight.x+fresnel*weight.y;
    return lit*l.color.rgb*(window*window);
}
