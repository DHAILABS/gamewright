fn deform(v:Point,t:f32,actor:vec3f)->vec3f{
    if v.instance.x==10.{
        let blink=1.-smoothstep(.018,.111,abs(fract((t-33.6)/3.166+.5)-.5)*3.166);
        return v.p+vec3f(0.,-.012,.003)*v.uv.y*blink;
    }
    return stock_deform(v,t,actor);
}
// Vesper Optics. The reflected surface library owns all optical interfaces.
fn weathering(p:vec2f)->f32{
    return textureSampleLevel(gw_tex_0,paint_sampler,fract(p),0.).r;
}
fn illuminate(v:Vertex)->vec4f{
    let k=u32(v.instance.x);
    let clock=frame.now.eye.w;
    let t=frame.events.w;
    let p=v.p;
    let pulse=frame.events.z;
    if k==21u{
        // Old phosphor screens. A variable retrace line drifts over the sweep.
        let local=fract(v.uv*vec2f(2.,3.));
        let needle=fract(clock*.79+floor(p.x*3.)*.04);
        let trace=exp(-abs(local.x-needle)*89.);
        let band=.5+.5*sin(local.y*371.);
        let fuzz=weathering(v.uv*3.+clock*.034);
        let ret=exp(-abs(local.y-fract(clock*.26))*48.);
        var signal=surface_at(v).base*(1.36+fuzz+.31*band+ret);
        let graph=1.-smoothstep(.009,.02,abs(local.y-.72-.048*cos(local.x*119.+clock*4.)));
        signal+=vec3f(.11,.87,.73)*(trace*.61+.083*ret+graph*.68*step(.54,local.x));
        return vec4f(signal,.82);
    }
    if k==22u{
        let paper=surface_at(v).base;
        let fold=1.-.08*exp(-281.*abs(fract(v.uv.x*2.)-.546));
        let fibre=(.78+.32*weathering(v.uv*6.))*fold;
        return vec4f(paper*fibre*select(vec3f(.67,.82,.91),vec3f(1.19,1.035,.73),p.x< -1.4&&p.z> -1.),.11);
    }
    if k==23u{
        let u=abs(v.p.x-2.125);
        let a=atan2(v.p.y-1.631,u);
        let veins=smoothstep(.55,.89,cos(57.*a+8.*u));
        let scale=weathering(v.p.xy*4.8);
        let glint=pow(.5+.5*sin(66.*u+clock*4.),6.);
        return vec4f(mix(vec3f(1.59,.434,.024),vec3f(.16,.029,.01),veins)*(.52+scale)+glint*.25,.64);
    }
    if k==4u||k==5u{
        var power=.92+.03*sin(103.*t+floor(p.z)*2.);
        if k==4u&&abs(p.z+6.55)<.018{power*=.105+1.32*exp(-13.*abs(fract(clock*.82)-fract((p.y-1.30)*3.2)));}
        if k==4u&&p.y>3.4&&p.z< -4.{power*=1.-.85*step(.35,sin(clock*143.))*step(.5,sin(clock*11.));}
        if k==5u{
            power=.001+select(smoothstep(16.6,18.,t),pulse,p.y>1.69);
        }
        return vec4f(v.tint*power*exp(-distance(p,frame.now.eye.xyz)*.092),.73);
    }
    var q=v;
    let axis=abs(v.n);
    let uv=select(select(p.xy,p.zy,axis.x>axis.z),p.xz,axis.y>max(axis.x,axis.z));
    let grit=weathering(uv*1.52);
    let stain=weathering(uv*.39+vec2f(.36,.17));
    if k==7u||k==16u||k==1u||k==2u||k==0u{
        q.uv=uv*.63;
        q.uv=fract(q.uv);
        let fine=weathering(uv*vec2f(1.6,.45));
        q.tint*=.44+.38*grit+.54*stain;
        if k==16u{
            q.tint*=.23+.52*grit;
            q.p.x+=.047*stain;
            q.p.z+=.02*fine;
            q.n=normalize(q.n+vec3f(stain-.5,0.,fine-.5)*.19);
        }else{
            let amount=select(.036,.135,k==7u);
            q.n=normalize(q.n+amount*(vec3f(grit,stain,fine)-.5));
        }
    }
    if k==20u{
        let crystal=weathering(uv*4.);
        let rime=vec3f(.46,.77,.88)*(.53+.93*crystal+.35*grit);
        q.tint=rime;
        q.n=normalize(v.n+.31*(vec3f(crystal,grit,stain)-.5));
    }
    if k==3u{
        // Transfer print, polished seams and a recessed registration stripe.
        let a=abs(v.uv.x);
        let h=v.uv.y;
        if p.y>1.65&&dot(v.uv,v.uv)<.06{
            let seam=abs(a-(.073+clamp(.018-h,0.,.05)*.53));
            let lid=abs(h-.074+(a-.053)*(a-.053)*3.);
            if (seam<.0008&&h<.065)||(lid<.00068&&a>.026&&a<.073){q.tint*=.086;}
            if h<-.038&&h>-.049&&a>.041&&a<.066{
                if sin(floor(a*990.+.35)*32.)>.01{q.tint*=.055;}
            }
        }
        q.tint*=.97+.03*grit;
    }
    if k==7u&&p.y>.38&&p.z< -6.1{
        let ice=smoothstep(.47,.87,grit*.43+stain*.69);
        q.tint=mix(q.tint,vec3f(.28,.54,.72),ice*.54);
    }
    var res=stock_illuminate(q);
    if k==20u{res=vec4f(res.rgb+q.tint*.23,0.);}
    if k==6u{return res;}
    // Calibration laser from the clamp. Only the finished shell catches it.
    if (k==3u||k==2u||k==18u)&&t>27.98&&t<29.56&&abs(p.x)<.235&&p.y>1.61 {
        let gap=abs(p.y-(2.063-.449*smoothstep(27.98,29.56,t))+.05*p.z);
        let glow=3.4*exp(-500.*gap)+.37*exp(-39.*gap);
        res=vec4f(res.rgb+vec3f(.039,.85,1.)*glow,.87);
    }
    if k==10u{
        let diffuse=saturate(dot(q.n,normalize(vec3f(-.68,.49,.75))));
        res=vec4f(res.rgb*vec3f(.85,.79,.795)+q.tint*diffuse*vec3f(.59,.67,.72),res.a);
    }
    let eye=normalize(frame.now.eye.xyz-p);
    // Grazing highlights from the strips of the rear shutter.
    let r=reflect(-eye,normalize(q.n));
    let g=pow(1.-saturate(dot(eye,q.n)),3.);
    if k==1u||k==2u||k==18u||k==3u{
        let strip=pow(abs(sin(atan2(r.z,r.x)*8.)),16.);
        let light=vec3f(.10,.39,.52)*strip+vec3f(.48,.17,.04)*pow(saturate(-r.x),13.);
        let ledge=select(.3,1.,k==2u||k==18u);
        res=vec4f(res.rgb+light*(.07+g*.65)*ledge*exp(-.13*distance(p,frame.now.eye.xyz)),res.a);
    }
    if k==16u{
        let shift=(vec2f(grit,stain)-.5)*vec2f(.011,.039);
        let m=read_at(reflection_map,project(frame.now.vp*vec4f(p,1.))+shift);
        res=vec4f(res.rgb+m.rgb*m.a*(.035+.16*g)*smoothstep(.14,.78,stain),.48);
    }
    return res;
}
fn emit(id:u32,corner:vec2f)->Sprite{
    let clock=frame.now.eye.w;
    let t=frame.events.w;
    let a=cell_seed(f32(id)+.37);
    let b=cell_seed(f32(id)+.61);
    let c=cell_seed(f32(id)+.82);
    let d=cell_seed(f32(id)+.27);
    let right=frame.right.xyz;
    let up=frame.up.xyz;
    let s=select(-1.,1.,id%2u==1u);
    var p=vec3f(0.);
    var size=vec2f(0.);
    var color=vec4f(0.);
    var kind=0.;
    var delta=vec3f(0.);
    var fade=.02;
    if id<240u{
        // Light catches condensation spilling out of the door and floor drains.
        let h=fract(a+clock*(.095+b*.081));
        p=vec3f(s*(.85+2.*b-h*.94),.07+h*(.35+c),d*7.6-6.6);
        if id<68u{p=vec3f(s*(1.31-h),.06+.53*b+h*.7,-6.18+(c-.5)*2.1);}
        if id>=202u{p=vec3f(s*(.43+.18*c),.73+h*1.85,.27+.4*b);}
        size=vec2f(.19+.56*h)*(.46+d);
        color=vec4f(.09,.48,.60,.23*sin(3.14159*h));
        if p.z< -5.8{color=vec4f(.12,.48,.54,color.w*1.8*smoothstep(.93,2.7,t));}
        kind=1.;fade=.31;
    }else if id<510u{
        let second=id>=370u;
        let spark=select(13.71,15.04,second);
        let h=fract(b+t*1.78);
        let age=.59*h;
        let speed=vec3f((a-.5)*1.93,.3+1.51*c,(d-.6)*1.42);
        p=vec3f(select(-.303,.303,second),1.464,-.096)+speed*age-vec3f(0.,4.9*age*age,0.);
        let velocity=speed-vec3f(0.,9.8*age,0.);
        let line=unit_or(velocity,up);
        delta=corner.y*line*(.003+.009*length(velocity))+corner.x*right*.0023;
        let firing=step(spark,t-age)*(1.-step(spark+.58,t-age));
        color=vec4f(16.,3.3+c*4.,.62,.96*(1.-h*h)*firing);
        if id%13u==1u{
            p=vec3f(select(-.303,.303,second),1.464,-.099);
            delta=vec3f(0.);
            size=vec2f(.029+.011*sin(t*117.+a),.026);
            color=vec4f(5.,8.,13.,.86*step(spark,t)*(1.-step(spark+.58,t)));
        }
    }else if id<690u{
        // Cooling ports pulse at plate engagement. Vapour expands as it slows.
        let fire=select(13.76,15.1,id%2u!=0u);
        let face=t>23.;
        let nozzle=select(vec3f(.303*s,1.46,-.128),vec3f(.133*s,1.884,-.104),face);
        let begin=select(fire,27.62+b*.28,face);
        let age=clamp((t-begin-.4*c)/1.29,0.,1.);
        p=nozzle+vec3f(s*(.24+b*.43)*(1.-exp(-3.*age)),.08*b+age*age*(.52+a*.23)-.12*c,-age*.24+c*.13);
        size=vec2f(.017+.156*age);
        color=vec4f(.28,.64,.79,.42*sin(3.14159*age));
        fade=.074;kind=1.;
    }else if id<788u{
        // Breath bursts in the cold room. The emitter follows the courier.
        let age=fract(clock*.39+.431+.264*c);
        p=frame.actor.xyz+vec3f(.082,1.591,.18)+vec3f(.319*age+(a-.5)*.283*age,.28*age*age+.232*(b-.5)*age,.531*age);
        size=vec2f(.016+.118*age)*(.53+d*.71);
        color=vec4f(.23,.421,.56,.045*sin(3.14159*age)*smoothstep(3.,5.1,t));
        kind=1.;fade=.04;
    }else if id<1040u{
        // Rising gas at the near surface of the optical tanks.
        let age=fract(b+clock*(.231+.26*d));
        let x=(a-.5)*.209+.007*sin(24.*age+12.*b);
        let z=sqrt(max(.001,.153*.153-x*x));
        p=vec3f(1.27+.38*f32(id%5u)+x,1.194+.355*age,-2.54-z-.002);
        size=vec2f(.001+.0036*c);
        color=vec4f(.48,1.74,1.94,.58*sin(3.14159*age));
        kind=2.;fade=.002;
    }else if id<1160u{
        let age=fract(clock*.22+b);
        p=vec3f(-.79+(c-.5)*.62,.99+age*.52,-.896+(a-.48)*.357);
        size=vec2f(.11+.052*d);
        color=vec4f(.48,.82,.94,.096*sin(3.14159*age));
        kind=1.;fade=.07;
    }else{
        // Slow ice dust in the surgical beams.
        p=vec3f(5.*(a-.5)+.079*sin(t+b*9.),3.51*fract(b-clock*(.018+.025*d)),c*8.8-6.55);
        size=vec2f(.0007+.0022*d);
        color=vec4f(.47,.86,1.0,.32+.21*sin(5.*t+61.*c));
    }
    p+=delta+right*size.x*corner.x+up*size.y*corner.y;
    let clip=frame.now.vp*vec4f(p,1.);
    color.a*=smoothstep(.08,.38,clip.w);
    return Sprite(clip,corner,color,vec4f(kind,a,b,fade));
}
fn opacity(s:Sprite)->f32{
    let falloff=saturate(1.-dot(s.uv,s.uv));
    if s.extra.x>1.5{return smoothstep(.45,.79,length(s.uv))*smoothstep(0.,.26,falloff);}
    if s.extra.x>.5{
        let p=s.uv*.34+s.extra.yz;
        let smoke=weathering(p*.41+frame.now.eye.w*.031)*weathering(p*.082);
        return falloff*falloff*smoke*2.7;
    }
    return falloff;
}
fn grade(uv:vec2f,c:vec3f,halo:vec3f)->vec3f{
    let lens=uv-.5;
    let light=max(vec3f(0.),c+halo*frame.camera.z);
    let vig=1.-frame.camera.w*smoothstep(.052,.45,dot(lens,lens));
    let response=tonemap(light*exp2(frame.camera.x)*vig);
    let seed=dot(floor(uv*vec2f(textureDimensions(resolved_map))),vec2f(1.,2359.));
    let grain=cell_seed(seed+floor(frame.now.eye.w*30.)*1741.)-.5;
    return max(vec3f(.0015,.003,.005),response*vec3f(.965,1.007,.955)+grain*.009);
}
