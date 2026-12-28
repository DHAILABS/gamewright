// A candlelit manuscript, rubbed wood, bronze, gold leaf and living ink.
fn deform(v:Point,t:f32,actor:vec3f)->vec3f{
    if v.instance.x==4. && v.instance.y>0.{
        let blink=1.-smoothstep(.013,.108,abs(fract((t-.89)/3.53+.5)-.5)*3.53);
        return v.p+vec3f(0.,-.014,.001)*blink*v.instance.y;
    }
    if v.instance.x==8.{
        return v.p+vec3f(.004*sin(14.*t+v.p.x*5.),.004*sin(t*21.+v.p.z),.001);
    }
    return stock_deform(v,t,actor);
}
fn grit(p:vec2f)->f32{return textureSampleLevel(gw_tex_1,paint_sampler,fract(p),0.).r;}
fn illuminate(v:Vertex)->vec4f{
    let k=u32(v.instance.x);
    let t=frame.now.eye.w;
    let p=v.p;
    if k==7u&&v.instance.y==1.&&dot(v.n,frame.now.eye.xyz-p)<0.{
        let paper=grit(v.uv*.74);
        let line=min(min(v.uv.x,1.-v.uv.x),min(v.uv.y,1.-v.uv.y)*.5);
        let edge=smoothstep(.0015,.0035,abs(line-.021));
        let stamp=1.-smoothstep(.003,.005,abs(length((v.uv-.5)*vec2f(1.,.52))-.089));
        let tex=textureSampleLevel(gw_tex_0,paint_sampler,v.uv,0.).r;
        let back=vec3f(.437,.244,.1)*(.63+paper*.6)*(.78+tex*.22);
        return vec4f(mix(vec3f(.077,.022,.011),back,edge*(1.-stamp)),.01);
    }
    if k==5u{return vec4f(v.tint*vec3f(1.,.893,.84),.08);}
    if k==8u{return vec4f(v.tint*(2.8+.28*sin(16.*t+5.*p.x)),.32);}
    if k==13u{
        let uv=p.xy*vec2f(.32,.35);
        let clouds=grit(uv+vec2f(.007*t,0.))+.4*grit(uv*2.8);
        return vec4f(v.tint*(.04+.76*clouds*clouds),.12);
    }
    if k==9u{
        let pos=v.instance.z;
        let value=smoothstep(pos-.006,pos+.004,frame.events.x);
        let edge=exp(-abs(frame.events.x-pos)*118.);
        let lit=value*(1.-smoothstep(12.7,15.8,t));
        return vec4f(vec3f(.069,.039,.013)+vec3f(.076,2.95,4.3)*lit*(1.+frame.events.y)+vec3f(2.,8.,11.)*edge*lit,.92);
    }
    if k==10u{return vec4f(v.tint*5.+vec3f(.11,.27,.31),.95);}
    var q=v;
    let n=unit_or(v.n,vec3f(0.,1.,0.));
    let a=abs(n);
    let uv=select(select(p.xz,p.zy,a.x>a.y),p.xy,a.z>max(a.x,a.y));
    let fine=grit(uv*3.1);
    let coarse=grit(uv*.53);
    if k==1u{
        let grain=grit(uv*vec2f(.42,5.1)+coarse*.013);
        q.tint*=.24+grain*.94+fine*.34;
    }else if k==0u||k==2u||k==12u{
        q.tint*=.38+fine*.47+coarse*.69;
        q.n=n+vec3f(fine-.5,coarse-.5,grit(uv*6.2)-.5)*select(.11,.41,k==0u);
    }else if k==3u{
        q.tint*=.77+grit(v.uv*2.1)*.55;
    }else if k==4u{
        let pore=grit(v.uv*4.);
        q.tint*=vec3f(.81,.785,.72)*(.77+pore*.44);
        q.instance.y=0.;
        q.n=n+vec3f(pore-.5,grit(v.uv*7.)-.5,0.)*.15;
    }else if k==7u{
        q.tint*=.81+fine*.44;
    }
    let c=stock_illuminate(q);
    let eye=unit_or(frame.now.eye.xyz-p,n);
    let rim=pow(1.-saturate(dot(n,eye)),3.)*saturate(n.y+.22);
    if k==4u{
        let soft=pow(saturate(dot(n,normalize(vec3f(-.63,.44,.71)))*.7+.31),1.23);
        let base=q.tint*soft*vec3f(.49,.32,.21);
        return vec4f(c.rgb*(.56+.23*soft)+base+rim*vec3f(.037,.115,.129),-.32);
    }
    if k==6u{
        let edge=pow(1.-abs(dot(n,eye)),2.);
        let warm=.32+.23*saturate(dot(n,vec3f(-.67,.18,.69)));
        let silver=q.tint*(vec3f(.89,.79,.71)*warm+vec3f(.14,.27,.38)*edge);
        return vec4f(c.rgb*.23+silver,.015);
    }
    let hair=select(.0,.33,k==6u||k==3u);
    return vec4f(c.rgb+rim*vec3f(.14,.33,.4)*hair,c.w);
}
fn emit(id:u32,corner:vec2f)->Sprite{
    let seed=f32(id);
    let t=frame.now.eye.w;
    let a=cell_seed(seed+.71);
    let b=cell_seed(seed+8.82);
    let c=cell_seed(seed+4.17);
    let e=cell_seed(seed+2.67);
    var p=vec3f((a-.5)*4.1+.069*sin(t+e*11.),fract(b+t*.022)*3.8,(c-.5)*3.2+.42+.034*cos(t+seed));
    var light=vec3f(1.03,.84,.41);
    var alpha=.27*e;
    var radius=.001+.004*e;
    if id%7u==0u{
        let u=fract(a+t*(.7+.83*c));
        let flame=frame.events.y;
        let angle=b*6.283+t*(3.+2.*a)+u*4.;
        let r=(.022+flame*.16)*(.3+e)*(.57+u);
        let center=mix(frame.actor.xyz,vec3f(-.164,1.14,.801),flame);
        p=center+vec3f(cos(angle)*r,u*(.074+flame*.62),sin(angle)*r);
        light=mix(vec3f(.13,2.97,4.33),vec3f(6.1,2.95,.34),step(.86,c));
        alpha=sin(3.14159*u)*smoothstep(3.93,4.2,t)*(1.-smoothstep(13.52,14.8,t));
        if t>20.{
            p=frame.actor.xyz+vec3f(cos(angle)*r*6.,-u*.37,sin(angle)*r*4.);
            alpha=sin(3.14159*u)*smoothstep(24.65,25.53,t)*.71;
        }
        radius=.0006+c*c*.0035;
        alpha*=.73;
    }
    let q=p+(frame.right.xyz*corner.x+frame.up.xyz*corner.y)*radius;
    return Sprite(frame.now.vp*vec4f(q,1.),corner,vec4f(light,alpha),vec4f(0.,0.,0.,.018));
}
fn opacity(s:Sprite)->f32{let u=saturate(1.-dot(s.uv,s.uv));return u*u;}
fn grade(uv:vec2f,c:vec3f,halo:vec3f)->vec3f{
    let d=uv-.5;
    let lit=(c+frame.camera.z*halo)*exp2(frame.camera.x)*(1.-frame.camera.w*smoothstep(.057,.48,dot(d,d)));
    let rgb=tonemap(lit);
    return max(vec3f(0.),rgb*vec3f(1.04,1.,.92)+vec3f(.001,.003,.006)*(1.-rgb));
}
