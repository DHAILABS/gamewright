// All dimensions in metres. The packed field carries weather, grain, pits and water table.
fn ctx(uv:vec2f,x:f32)->GwInputs{
    return GwInputs(vec3f(0.),vec3f(0.),vec3f(0.,1.,0.),uv,frame.now.eye.w,vec4f(x,0.,0.,0.),vec3f(0.,0.,1.));
}
fn noise(uv:vec2f)->vec4f{return read_at(gw_tex_0,fract(uv));}
fn rand(a:f32)->f32{
    var i=bitcast<u32>(a)*747796405u+2891336453u;
    i=((i>>((i>>28u)+4u))^i)*277803737u;
    return f32((i>>22u)^i)/4294967296.;
}
fn deform(v:Point,t:f32,actor:vec3f)->vec3f{
    if v.instance.x==10.{
        let blink=1.-smoothstep(.027,.099,abs(fract(t*.324+.296)-.5)*3.086);
        return v.p+vec3f(0.,-.012,.003)*v.uv.y*blink;
    }
    if v.instance.x==7.{
        let wind=gust(ctx(v.p.xz*.15+vec2f(.117,-.078)*t,0.)).base.xy-.5;
        return foliage(v.p,1.-v.uv.y,wind*.19,actor);
    }
    if v.instance.y==18.{
        let phase=t*1.43+v.instance.z;
        let sway=smoothstep(.08,1.93,v.p.y);
        return v.p+vec3f(.053*sin(phase),.024*cos(phase),.059*cos(phase*.7))*sway;
    }
    return v.p;
}
fn covered(v:Vertex)->bool{
    if v.instance.x==7.{return abs(v.uv.x-.5)<sin(v.uv.y*3.14)*.49;}
    return true;
}
fn pulse(z:f32)->f32{
    let t=frame.now.eye.w;
    let stable=select(1.,.38,sin(t*33.+z)*sin(17.*t-z)>.92);
    return stable*(.93+.07*cos(t*2.+z));
}
fn emitted(v:Vertex)->vec3f{
    let k=i32(v.instance.x);let p=v.p;
    if k==4{
        let rib=select(1.,.66+.31*sin(p.y*152.),v.tint.g==.257);
        return v.tint*v.instance.w*pulse(floor(p.z))*rib;
    }
    if k==3||k==8||k==17{
        let index=v.instance.z;
        let uv=(vec2f(index%4.,floor(index*.25))+.004+.992*v.uv)*.25;
        var power=v.instance.w;
        if k==17{
            let paper=noise(v.uv*.41+p.zz*.27);
            return billboard(ctx(uv,.123)).base*v.tint*smoothstep(.16,.48,paper.r)+vec3f(.004);
        }
        if k==8{
            let value=select(select(frame.events.x,frame.events.y,p.z>12.),frame.events.z,p.z>23.);
            power=select(2.+value*4.,.025+value*4.5,index==6.);
        }
        let scan=1.-.13*sin(614.*v.uv.y+frame.now.eye.w*3.);
        return billboard(ctx(uv,power)).base*v.tint*scan*pulse(index*4.);
    }
    if k==6{
        let grid=vec2f((p.x+p.z)*.73,p.y*.47);
        let uv=fract(grid);
        let seed=dot(floor(grid),vec2f(159.7,17.5));
        let id=rand(seed);
        let open=step(.19,uv.x)*step(uv.x,.87)*step(.24,uv.y)*step(uv.y,.73)*step(.35,id);
        return mix(vec3f(.086,.63,1.),vec3f(1.,.37,.09),step(.78,id))*open*rand(seed+1.)*1.29;
    }
    return vec3f(0.);
}
fn air(p:vec3f,d:f32)->vec3f{
    let back=vec3f(.048,.221,.329)*(.6+.43*smoothstep(0.,14.,p.y));
    return mix(vec3f(.021,.031,.058),back,smoothstep(4.,30.,d));
}
fn haze(p:vec3f,d:f32,c:vec3f)->vec3f{
    let f=1.-exp(-d*(.012+.014*smoothstep(1.,9.,p.y)+.022*smoothstep(23.,73.,d)));
    return mix(c,air(p,d),f);
}
fn reflected(v:Vertex)->vec3f{
    let d=length(v.p-frame.now.eye.xyz);
    return haze(v.p,d,emitted(v)+v.tint*vec3f(.096,.143,.21));
}
fn horizon(uv:vec2f)->vec3f{return vec3f(.042,.19,.287)*(.73+.27*uv.y)*(1.+frame.events.z*.16);}
// Cylindrical highlights from the long roofs, windows and horizon.
fn chrome(r:vec3f,p:vec3f,rough:f32)->vec3f{
    let wall=select(-4.,4.,r.x>0.);
    let d=clamp((wall-p.x)/(r.x+.00001),0.,64.);
    let q=p+r*d;
    let sign=select(vec3f(1.,.029,.123),vec3f(.02,.62,1.),sin(floor((q.z+3.)/6.)*4.4+wall)>.1);
    let strip=1.-smoothstep(.035,.11+rough,abs(q.y-3.13));
    let back=vec3f(.07,.13,.19)*smoothstep(-.4,.23,r.y);
    let bars=pow(abs(sin(q.z*1.73)),select(17.,5.,rough>.32));
    return back+exp(-d*.092)*(sign*(.028+strip*3.6+bars*.82)+vec3f(.45,.51,.61)*pow(abs(r.y),8.));
}
fn road(v:Vertex,eye:vec3f,grain:vec4f)->vec4f{
    let p=v.p;let q=p.xz;let t=frame.now.eye.w;let distance=length(frame.now.eye.xyz-p);
    let f=noise(q*.061);let wet=frame.state.z;
    let scuff=impressions(q);
    let puddle=smoothstep(.31,.63,f.w*.78+grain.r*.22-.33*scuff);
    let ripple=ripples(q,t);
    let wobble=noise(q*vec2f(.28,.72)+vec2f(t*.016,t*.045)).xy-.5;
    let slope=(grain.gb-.5)*(.131-.115*puddle)+wobble*.06+ripple*.113;
    let uv=project(frame.now.vp*vec4f(p,1.));
    let perturb=slope*vec2f(.167,.84)*min(1.,4.4/distance);
    let ruv=uv+perturb;
    var reflected_color=read_at(reflection_map,ruv).rgb;
    if !economy {
        let blur=mix(.029,.003,puddle);
        reflected_color=.44*reflected_color+.28*(read_at(reflection_map,ruv+vec2f(0.,blur)).rgb+
                                                read_at(reflection_map,ruv-vec2f(0.,blur)).rgb);
    }
    let side=abs(q.x);
    let markers=step(abs(side-2.64),.049)*step(.18,fract(q.y*.14))+
        step(abs(q.y-17.),1.4)*step(side,2.96)*step(.48,fract(q.x*1.61));
    let broken=markers*smoothstep(.27,.56,grain.g);
    let slab=abs(fract(q*vec2f(.48,.28)+.5)-.5);
    let line=1.-smoothstep(.0004,.0029,min(slab.x,slab.y));
    let pigment=mix(vec3f(.041,.05,.063),vec3f(.61,.47,.231),broken)*(.19+grain.b)*(1.-.83*line);
    var a=Finish(pigment,normalize(vec3f(slope.x,1.,slope.y)),0.,.72,0.);
    let soil=smoothstep(2.,3.,side)*smoothstep(.25,.71,grain.r);
    a=deposit(a,wet*puddle,frame.state.w*(1.-scuff),soil,grain.rgb);
    var lighting=vec3f(.095,.17,.22);
    var streaks=vec3f(0.);
    let view=reflect(-eye,a.normal);
    for(var i=0;i<16;i++){
        let lamp=frame.lamps[i];let d=lamp.at.xyz-p;
        if dot(d,d)>170.{continue;}
        let light=lamp.energy.rgb*lamp.energy.a;
        lighting+=light/(.64+.45*dot(d,d));
        let h=normalize(normalize(d)+eye);
        let streak=exp(-h.x*h.x*72.-h.z*h.z*11.);
        streaks+=streak*light*(.21+.62*grain.b)/(.85+.05*dot(d,d));
    }
    let engine=frame.now.joints[93][3].xyz;
    let focus=engine.xz-q;
    let trail=focus*vec2f(.69,.31);
    streaks+=vec3f(.24,.81,1.)*exp(-dot(trail,trail))*.86;
    let beam=vec2f((abs(focus.x)-.73),focus.y-4.);
    streaks+=vec3f(.41,.84,1.4)*exp(-beam.x*beam.x*2.-beam.y*beam.y*.17)*1.66;
    let F=.19+.75*pow(1.-saturate(eye.y),3.);
    let spec=wet*(reflected_color*F*(.28+1.17*puddle)+streaks*(1.-.61*puddle));
    let shade=shadow(p,a.normal);
    let color=(lighting*a.dye+spec+vec3f(.021,.038,.065)*a.film)*(.39+.61*shade);
    return vec4f(haze(p,distance,color),wet*.62);
}
fn illuminate(v:Vertex)->vec4f{
    let k=u32(v.instance.x);
    let p=v.p;
    let d=length(frame.now.eye.xyz-p);
    let eye=normalize(frame.now.eye.xyz-p);
    let n=normalize(v.n);
    let uv=vec2f(p.x+p.z*.81,p.y+p.z*.45);
    let grain=noise(select(uv,p.xz,k==5u)*.35);
    if k==5u{return road(v,eye,grain);}
    let glow=emitted(v);
    if k==3u||k==4u||k==6u||k==8u{return vec4f(haze(p,d,glow+vec3f(.006,.009,.016)),.4);}
    let metal=k==2u;
    let raw=vec3f(grain.g-.5,grain.b-.5,grain.r-.5);
    let detail=select(select(.13,.037,metal),.018,k>=10u);
    var a=Finish(v.tint*(.85+.28*grain.y),normalize(n+detail*raw),select(.08,.97,metal),select(.61,.145,metal),0.);
    if k==17u{a.dye=glow*.64;}
    if k==1u||metal {
        let ox=oxidation(ctx(uv*.6,0.));
        let amount=smoothstep(.28,.65,grain.x*.7+grain.y*.25+grain.z*.12);
        a=layer(a,Finish(ox.base,normalize(n+raw*.4),ox.metal,ox.rough,0.),select(amount,.24*amount,metal));
    }
    if k==9u{a.rough=.15;a.metal=.47;a.film=.91;}
    if k==16u{a.rough=.232;a.metal=.38;a.film=.94;}
    if k==1u{
        let runoff=noise(uv*vec2f(1.4,.058));
        a.dye*=.46+.66*smoothstep(.24,.79,runoff.r);
        a.dye*=.46+.54*smoothstep(0.,.42,p.y+.08*runoff.b);
    }
    if k<10u||k==14u{
        a=deposit(a,frame.state.z*saturate(.27+n.y*.6+grain.z*.37),frame.state.w,0.,grain.rgb);
    }
    if k==10u||k==14u||metal {
        let grain2=noise(uv*2.36).rgb;
        let run=noise(uv*vec2f(1.7,.17)-vec2f(0.,frame.now.eye.w*.033)).rg;
        let drop=smoothstep(.74,.825,grain2.x*.72+run.x*.28);
        let creases=sin(v.uv.y*77.+grain.x*2.)*sin(v.uv.y*37.+v.uv.x*24.);
        a.normal=normalize(a.normal+(.017+drop*.36)*(grain2-.5)+select(vec3f(0.),vec3f(.008,.084,.035)*creases,k==14u));
        if k==14u{a.dye*=.83+.16*creases+.19*grain2.r;}
        a.film+=drop*.37;
    }
    let sh=shadow(p,a.normal);
    var c=a.dye*(vec3f(.033,.051,.087)+vec3f(.145,.32,.42)*sh*saturate(n.y+.09));
    let tangent=normalize(vec3f(.0001,1.,.0001)-n*n.y);
    let r=reflect(-eye,a.normal);
    var spec=fresnel(mix(vec3f(.029+.038*a.film),a.dye,a.metal),dot(eye,a.normal));
    if k>=10u&&k<=15u{spec*=.095;}
    c+=chrome(r,p,a.rough)*spec*select(.69,1.35,metal);
    var fog=vec3f(0.);
    for(var i=0;i<16;i++){
        let lamp=frame.lamps[i];
        let to=lamp.at.xyz-p;let d2=dot(to,to);
        if !economy && abs(to.z)<15.{fog+=shaft(p,frame.now.eye.xyz,lamp);}
        if d2>112.{continue;}
        let l=normalize(to);
        let radiance=lamp.energy.rgb*lamp.energy.a*(1.-smoothstep(60.,112.,d2))/(.62+.35*d2);
        if k>=10u{c+=portrait(k,a,eye,l,tangent,v.uv)*radiance*.58;}
        else{c+=direct(a,eye,l)*radiance*.64;}
        c+=bounce(p,n,lamp)*a.dye;
        if metal || k==9u{
            c+=radiance*pow(saturate(dot(r,l)),33.)*1.78;
        }
    }
    let cab=frame.now.joints[93][3].xyz;
    let headlight=cab-p;
    let attenuation=saturate((headlight.z+1.)*.3)/(1.+dot(headlight,headlight)*.21);
    c+=vec3f(.31,.68,.87)*attenuation*(a.dye+.2)*saturate(dot(normalize(headlight),n));
    if k>=10u && k<=15u {
        c+=portrait(k,a,eye,normalize(vec3f(.65,.39,.82)),tangent,v.uv)*vec3f(.37,.39,.43);
        c+=portrait(k,a,eye,normalize(vec3f(-.94,.16,.13)),tangent,v.uv)*vec3f(.064,.38,.56);
        c+=vec3f(.09,.29,.41)*pow(1.-saturate(dot(n,eye)),3.)*.30;
    }
    let ray=-eye;
    let along=clamp(dot(cab-frame.now.eye.xyz,ray),0.,d);
    let proximity=length(frame.now.eye.xyz+ray*along-cab);
    if proximity<9.{
        for(var j=-1;j<=1;j+=2){
            let origin=cab+vec3f(.69*f32(j),.06,-2.19);
            let light_dir=normalize(vec3f(.07*f32(j),-.29,-1.));
            fog+=vec3f(.42,.68,.92)*beam(frame.now.eye.xyz,ray,d,origin,light_dir,.164);
        }
    }
    return vec4f(haze(p,d,c)+fog,.04);
}
// Sprite batches use the engine depth fade. Every pressure pulse starts on a flange.
fn emit(id:u32,corner:vec2f)->Sprite{
    let t=frame.now.eye.w;
    let i=f32(id)+.678;
    let a=rand(i);let b=rand(i+.013);let c=rand(i+.195);
    let eye=frame.now.eye.xyz;
    var p=vec3f(0.);var tint=vec3f(0.);var alpha=0.;var extra=vec4f(0.,0.,0.,.05);
    if id<96u{
        let j=id/32u;
        let valve=array<vec3f,3>(vec3f(-3.14,1.24,7.),vec3f(3.14,1.24,17.),vec3f(-3.14,1.24,28.))[j];
        let age=fract(t*3.6+a);
        let phase=fract((t-age*.26-6.58-11.*f32(j))/4.1);
        let power=select(.08,1.,phase<.31)*select(1.,.19,frame.events[j]>.99);
        p=valve+vec3f(-sign(valve.x)*age*1.6*power,age*(.36*b+.07),age*(c-.5)*.35)+
             (frame.right.xyz*corner.x+frame.up.xyz*corner.y)*(.055+age*.29);
        tint=vec3f(.41,.72,1.)*(1.23+.56*b);alpha=power*(1.-age)*.58;
        extra=vec4f(1.,a,b,.08);
    }else if id<336u {
        let j=(id-96u)/80u;
        let valve=array<vec3f,3>(vec3f(-3.146,1.24,7.),vec3f(3.146,1.24,17.),vec3f(-3.146,1.24,28.))[j];
        let age=fract(t*.53+a);
        let birth=t-age/.53;
        let cycle=fract((birth-6.58-11.*f32(j))/4.1);
        let strength=select(.17,1.,cycle<.29)*select(1.,.26,frame.events[j]>.98);
        let speed=(1.-exp(-age*5.9))*strength;
        let drift=vec3f(-sign(valve.x)*speed*(1.1+b*1.52),age*(.72+age*1.5+c)+speed*(b-.43),age*(c-.5)*2.);
        p=valve+drift+(frame.right.xyz*corner.x+frame.up.xyz*corner.y)*(.046+age*1.115);
        tint=mix(vec3f(.16,.42,.67),vec3f(.65,.44,.37),b)*(.83+.51*strength);
        alpha=(1.-age)*(.031+strength*.275);
        extra=vec4f(1.,a,b,.36);
    }else if id<460u{
        let f=fract(a+t*.087);
        let source=vec3f(select(-3.43,3.43,b>.5),.16+f*.75,c*47.-5.);
        p=source+vec3f(sin(t*.65+c*32.)*f,0.,.2)+
            (frame.right.xyz*corner.x*2.8+frame.up.xyz*corner.y)*(.19+f*1.02);
        tint=mix(vec3f(.14,.29,.44),vec3f(.69,.13,.12),a);alpha=.114*sin(f*3.14159);
        extra=vec4f(1.,a,b,.59);
    }else{
        let snow=frame.state.w;
        let fall=fract(b-t*(.85+c*.44)*(1.-snow*.88));
        let base=vec3f((a-.5)*8.6,fall*13.,(c-.5)*50.+floor(eye.z/50.)*50.);
        p=vec3f(base.x+fall*.98,base.y,eye.z+fract((base.z-eye.z)/50.)*50.-25.);
        let dist=length(p-eye);
        let width=mix(.0017+dist*.00062,.015,snow);
        let trail=mix(.048+.156*b,.021,snow);
        p+=frame.right.xyz*corner.x*width+vec3f(.086,1.,.027)*corner.y*trail;
        tint=droplet(ctx(corner,abs(sin(p.z*.3)))).base+.45;
        alpha=(.14+.29*a)*(1.-smoothstep(10.,21.,dist))*smoothstep(.12,1.1,dist);
        if id%11u==0u {
            // Short crowns on the waterline, with droplets following ballistic arcs.
            let age=fract(t*4.1+a);
            let impact=vec2f(6.22*(b-.5),eye.z+fract(c-eye.z/19.)*19.-9.5);
            let radius=.028+.055*age;
            let size=.012+.019*age;
            p=vec3f(impact.x,age*(1.-age)*.192,impact.y)+
              frame.right.xyz*corner.x*radius+frame.up.xyz*corner.y*size;
            extra=vec4f(-1.,age,a,.006);
            alpha=(1.-age)*.34*(1.-snow);
        }
    }
    let cab=frame.now.joints[93][3].xyz;
    let delta=p-cab;
    let thrust=exp(-.17*dot(delta,delta));
    p+=vec3f(delta.x*.68,-.53,delta.z*.34)*thrust;
    tint+=vec3f(.48,.97,1.36)*thrust;
    return Sprite(frame.now.vp*vec4f(p,1.),corner,vec4f(tint,alpha),extra);
}
fn opacity(s:Sprite)->f32{
    let q=s.uv;
    if s.extra.x<-.5{
        return pow(saturate(1.-dot(q,q)),.65)*smoothstep(.32,.78,noise(q*.12+s.extra.zz).g);
    }
    if s.extra.x>.5{
        let uv=s.extra.yz+q*.119-vec2f(.015,.067)*frame.now.eye.w;
        let density=plume(ctx(uv,0.)).base.x;
        let warp=noise(uv*1.93).r;
        return pow(saturate(1.-dot(q,q)),1.6)*smoothstep(.16,.81,density*.71+warp*.34);
    }
    return (1.-abs(q.x))*(1.-q.y*q.y);
}
fn grade(uv:vec2f,c:vec3f,halo:vec3f)->vec3f{
    let p=uv-.5;
    let grain=rand(uv.x+uv.y*411.+frame.now.eye.w);
    let vignette=1.-.96*dot(p,p);
    var input=ctx(uv,0.);
    input.p=(c+.56*halo)*vignette;
    let rgb=tonemap(stock(input).base*.71);
    return pow(rgb,vec3f(1.16,1.08,1.04))+.004*(grain-.5)+vec3f(.0007,.0023,.005);

}
