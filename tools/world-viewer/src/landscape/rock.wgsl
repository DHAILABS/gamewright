// Joint strike is clockwise from north. Bedding dips across strike. Keep
// these coordinates in step with Wall::displace, including on model marks.
// RGB is linear albedo and W is the water film in dark vertical runs.
fn rock_material(p:vec3f,n:vec3f,base:vec3f)->vec4f {
    return rock_beds(p,n,base,cam.rock,distance(p,cam.eye_time.xyz)/cam.bands.y);
}
// `frame` is the strike, the dip and the beds in a metre; `range` metres to the eye.
fn rock_beds(p:vec3f,n:vec3f,base:vec3f,frame:vec4f,range:f32)->vec4f {
    let across=dot(p.xz,frame.xy);
    let strike=dot(p.xz,vec2f(frame.y,-frame.x));
    let bed=(p.y+across*frame.z)*frame.w+.12*sin(strike*.073+p.y*.043);
    let joint=(across+.095*p.y+.72*sin(strike*.31+p.y*.12))/3.8;
    let fault=(strike-.19*p.y+across*.23)/5.2;
    // Keep the value of a broad facet coherent between its two clefts.
    // Break the joints at the bedding so the eye reads blocks in shade.
    let row=floor(bed);
    let planes=vec2f(joint,fault);
    let block=cloud_hash(floor(planes)+vec2f(13.,37.)*row);
    let patches=cloud_noise(vec2f(strike+.61*across,p.y-.28*across)*1.17);
    var edge=(patches-.5)*.042;
    var wet=0.;
    var mottle=patches;
    let detail=1.-smoothstep(22.,46.,range);
    if detail>0. {
        let grain=cloud_noise(vec2f(strike-.54*across,p.y+.4*across)*3.2);
        let rain=cloud_noise(vec2f((strike+.79*across)*.85,p.y*.091));
        edge+=(grain-.5)*.034*detail;
        wet=smoothstep(.49,.87,rain+.14*(grain-.5))*detail;
        mottle+=.38*(grain-.5)*detail;
    }
    let f=fract(bed+edge);
    let lip=smoothstep(.74,.98,f);
    let seam=1.-smoothstep(.016,.115,f);
    let crack=abs(fract(planes+.5+edge)-.5);
    let cleft=1.-smoothstep(.008,.077,min(crack.x,crack.y));
    // Lose subpixel fractures, keeping the block and its exposed crown.
    let cuts=1.-smoothstep(85.,260.,range);
    let joint_depth=cleft*(.42+.23*block);
    let crevice=(1.-joint_depth*cuts)*(1.-.42*seam*cuts)*(1.-.32*wet);
    let top=smoothstep(.16,.85,n.y);
    let value=(.83+.72*block)*(1.+.53*top+.19*lip*cuts);
    let stone=base*vec3f(.92,.95,1.06)*value;
    let moss=top*smoothstep(.28,.57,mottle+.14*lip);
    let lichen=smoothstep(.59,.79,mottle+.13*top+.06*block);
    let growth=mix(vec3f(.105,.156,.038),vec3f(.42,.40,.275),lichen);
    let cover=max(.78*moss,(.34+.57*top)*lichen);
    return vec4f(mix(stone,growth*value,cover)*crevice,wet);
}

// The open world: its ground near the hero and the land one sees from afar, with one paint. There
// cam.rock is where the metres of this frame lie on the land (xy) and, negative, the beds in a
// metre (w), so the paint stays where it is when the ground is loaded round another place.
fn open_ground()->bool {return cam.rock.w<0.;}
// How much of steep ground is stone, with a broken edge.
fn open_stone(q:vec3f,n:vec3f)->f32 {
    let ragged=cloud_noise(q.xz/5.3+q.y*vec2f(.11,-.07))*.6+cloud_noise(q.xz/1.7)*.4;
    return 1.-smoothstep(.68,.80,n.y+.17*(ragged-.5));
}
// One of the great pieces of a rock wall `at` metres along and up it: how light it is, and how near the
// cleft between two of them. No two are alike in size or in the way they lean. `soft` metres of the
// cleft are lost at this distance.
fn open_block(at:vec2f,size:vec2f,soft:f32)->vec2f {
    let q=at/size;
    let cell=floor(q);
    var first=vec2f(9.);
    var second=9.;
    for (var i=0;i<9;i++) {
        let c=cell+vec2f(f32(i%3-1),f32(i/3-1));
        let light=cloud_hash(c);
        let d=(c+.1+.8*vec2f(cloud_hash(c+vec2f(31.,7.)),cloud_hash(c+vec2f(5.,43.)))-q)*mix(vec2f(.75,1.2),vec2f(1.25,.8),light);
        let m=length(d);
        if m<first.x {second=first.x;first=vec2f(m,light);} else {second=min(second,m);}
    }
    let cleft=1.-smoothstep(.0,.9+soft,(second-first.x)*size.x*.5);
    return vec2f(first.y,cleft/(1.+.5*soft));
}
// A thin line where a slow field crosses its middle: a crack that runs on through every piece.
fn open_crack(p:vec2f,soft:f32)->f32 {
    return (1.-smoothstep(.0,.030+soft,abs(cloud_noise(p)-.5)))*smoothstep(.35,.6,cloud_noise(p*.7+19.));
}
// Mist over fjord and valley floor: it halves every 14 m upwards and lies in long banks. cam.rock.z is
// how thick it is; the first 60 m round the eye stay clear.
fn valley_mist(c:vec3f,p:vec3f)->vec3f {
    let k=.05;
    let way=distance(p,cam.eye_time.xyz);
    let a=exp(-k*max(cam.eye_time.y,0.));
    let b=exp(-k*max(p.y,0.));
    let rise=max(p.y,0.)-max(cam.eye_time.y,0.);
    let mean=select(a,(a-b)/(k*rise),abs(rise)>.01);
    let q=p.xz+cam.rock.xy;
    let bank=.55+.9*cloud_noise(q/vec2f(260.,150.)+vec2f(.004*cam.weather.w,0.));
    let thick=1.-exp(-.0038*cam.rock.z*bank*mean*max(way-60.,0.));
    return mix(c,mix(horizon(),vec3f(.80,.84,.88)*dot(horizon(),vec3f(.3333)),.55),.88*thick);
}
fn open_paint(p:vec3f,n:vec3f,base:vec3f)->vec3f {
    let q=vec3f(p.x+cam.rock.x,p.y,p.z+cam.rock.y);
    let range=distance(p,cam.eye_time.xyz);
    let wide=cloud_noise(q.xz/61.+vec2f(3.7,1.3));
    let close=cloud_noise(q.xz/13.+vec2f(.4,8.1));
    // No meadow is one green: wet and dry, long and grazed. Near the hero the game's own paint says it.
    let streak=cloud_noise(vec2f(q.x+.4*q.z,q.z-.4*q.x)*vec2f(.045,.17));
    let varied=mix(vec3f(.72,.83,.74),vec3f(1.30,1.13,.92),.6*wide+.4*close)
        *mix(vec3f(.70,.79,.74),vec3f(1.16,1.10,1.02),smoothstep(.18,.72,.6*streak+.4*cloud_noise(q.xz/4.3)));
    var c=base*mix(vec3f(1.),varied,smoothstep(60.,240.,range));
    let stone=open_stone(q,n);
    if stone<=0. {return c;}
    // The beds of the near rock are too small to be seen from afar: there one sees buttresses, great
    // blocks and the clefts between them. Near by the beds only lie over that, softly.
    let far=.70+.22*smoothstep(50.,220.,range);
    let frame=vec4f(.8,.6,.09,-cam.rock.w);
    let grey=vec3f(.122,.119,.117)*(.8+.4*wide);
    var rock=rock_beds(q,n,grey,frame,range).rgb*(1.-far);
    {
        let along=q.x*.6-q.z*.8;
        let sway=vec2f(cloud_noise(vec2f(along*.021+2.3,q.y*.017)),cloud_noise(vec2f(along*.019,q.y*.023)+4.7))-.5;
        let bent=vec2f(along,q.y)+34.*sway+7.*(vec2f(close,cloud_noise(vec2f(along*.09,q.y*.08)+4.7))-.5);
        // Great ones lean one way and small ones the other, so no row of them runs level.
        let big=open_block(vec2f(bent.x-.38*bent.y,bent.y+.30*bent.x),vec2f(37.,58.),range*.0011);
        let small=open_block(vec2f(bent.x+.31*bent.y+9.,bent.y-.42*bent.x),vec2f(11.,17.),range*.0011);
        let gully=cloud_noise(vec2f(along*.045+.3*close,q.y*.009));
        let stain=cloud_noise(vec2f(along*.21+.6*close,q.y*.03+3.1));
        // Strata and cracks take no notice of the pieces.
        let bed=(q.y+.17*along+11.*sway.y)*.105;
        let strata=cloud_noise(vec2f(along*.011,bed))*.65+cloud_noise(vec2f(along*.03+5.,bed*2.7))*.35;
        let crack=max(open_crack(vec2f(bent.x*.034+.012*bent.y,bent.y*.011),range*.00003),.7*open_crack(vec2f(bent.x*.013,bent.y*.041-.02*bent.x)+8.,range*.00003));
        let bluff=grey*mix(vec3f(.90,.95,1.08),vec3f(1.16,1.07,.94),.55*big.x+.45*strata)
            *(.90+.24*big.x+.22*small.x)*(.80+.40*strata)*mix(1.,.76,big.y)*mix(1.,.90,small.y)*mix(1.,.62,crack)
            *mix(.50,1.06,smoothstep(.10,.42,gully))*mix(.88,1.03,smoothstep(.2,.6,stain));
        // Grass and moss on every tread, and in the clefts where earth has gathered.
        let moss=smoothstep(.34,.62,n.y+.22*(close-.5))*.85;
        rock+=mix(bluff,vec3f(.115,.158,.056)*(.75+.5*close),moss)*1.35*far;
    }
    // In full daylight the pale lichen would stand out like snow.
    rock/=.85+2.6*dot(rock,vec3f(.2126,.7152,.0722));
    return mix(c,rock,stone);
}

// Both meshes query the same continuous field. UV is free on land
// after the vertex stage. Pass coverage and material to ground_paint.
// Keep the response of vertical cut faces, which have no XZ footprint.
fn crag_frame(v:ptr<function,Ground>,up:vec3f,face:vec3f)->vec3f {
    if (*v).grade.y==0. {
        let tag=(*v).uv.x;
        (*v).uv=vec2f(select(0.,1.,tag>.5),tag-1.);
        return face;
    }
    let p=(*v).p;
    let size=vec2f(textureDimensions(ground_colour,0));
    let local=p.xz-soil.grid.xy;
    let metres=distance(p,cam.eye_time.xyz);
    let lod=smoothstep(145.,530.,metres);
    let field=textureSampleLevel(ground_colour,ground_sampler,local/size,1,lod);
    var base=up;
    if (*v).grade.y<0. && (*v).grade.y> -1.5 {base=normalize(-(*v).grade);}
    (*v).uv=vec2f(0.);
    if field.b<=.015 {return base;}
    let cell=vec2i(clamp(floor(local),vec2f(0.),size-1.));
    let pair=u32(round(textureLoad(ground_colour,cell,1,0).a*255.));
    let layer=f32(pair&7u);
    if layer<1. {return base;}
    let w=clamp((field.b-.015)/.97,0.,1.);
    // The skin and terrain can have different vertex paint at the
    // same point. Give both the adjacent turf as their undercoat here.
    let turf=f32((pair>>3u)&7u)-1.;
    if turf>=0. && w<1. {
        let t=smoothstep(0.,.14,w);
        (*v).a=mix((*v).a,max(vec3f(0.),1.-abs(turf-vec3f(0.,1.,2.))),t);
        (*v).b=mix((*v).b,max(vec3f(0.),1.-abs(turf-vec3f(3.,4.,5.))),t);
    }
    (*v).uv=vec2f(w,layer-1.+select(0.,8.,(pair&64u)!=0u));
    // Interpolate the baked normal across the entire fringe. Facets
    // return inside the stone, independently of the mesh boundary.
    let xz=field.rg*2.-1.;
    let n=normalize(vec3f(xz.x,max(.001,1.-abs(xz.x)-abs(xz.y)),xz.y));
    let edge=mix(base,n,smoothstep(0.,.14,w));
    let facet=select(1.-smoothstep(.64,.91,n.y),1.,(*v).grade.y < -1.5);
    return normalize(mix(edge,face,facet*smoothstep(.76,1.,w)));
}

fn rock_paint(v:Ground,base:vec3f,face:vec3f,compact:bool,ground:GroundPaint,dx:vec3f,dy:vec3f)->GroundPaint {
    let skin=v.grade.y < -1.5;
    let scree=v.uv.y>=8.;
    let i=i32(v.uv.y)&7;
    let axes=soil_planes(face);
    let k=1./(-cam.tile_tints[i].w);
    let range=distance(v.p,cam.eye_time.xyz)/cam.bands.y;
    let relief=select(1.-smoothstep(14.,36.,range),0.,compact);
    var image=vec3f(0.);
    var height=0.;
    var bump=vec3f(0.);
    for(var j=0;j<2;j++){
        var frame=axes.primary;
        if j==1 {frame=axes.secondary;}
        let w=select(axes.share,1.-axes.share,j==1);
        if w<=.001 {break;}
        let uv=bank_uv(frame,v.p)*k;
        let gx=bank_uv(frame,dx)*k;
        let gy=bank_uv(frame,dy)*k;
        let sample=textureSampleGrad(surfaces,tile,uv,i*3,gx,gy);
        image+=decode_srgb(sample.rgb)*w;
        height+=sample.a*w;
        if relief>0. {
            let tilt=textureSampleGrad(surfaces,tile,uv,i*3+1,gx,gy).xy*2.-1.;
            bump+=(frame.u*tilt.x-frame.v*tilt.y)*(.58*w*relief);
        }
    }
    let tile_colour=image*cam.tile_tints[i].rgb;
    let rock=rock_material(v.p,base,tile_colour);
    // Preserve loose scree on the apron. Bedding shows through on banks.
    let bedrock=select(1.,1.-smoothstep(.48,.86,base.y),scree && !skin);
    var colour=mix(tile_colour,rock.rgb,bedrock);
    var amount=v.uv.x;
    let ledge=skin && base.y>.69 && v.grade.x<.99;
    if amount<1. || ledge {
        // Break the edge in world space. Raised pieces of basalt come
        // through the turf first. The envelope keeps both endpoints fixed.
        let relief_height=select(0.,height-.5,soil.material[i].w>=0.);
        let grain=cloud_noise((v.p.xz+v.p.y*vec2f(.37,-.51))*1.42)-.5;
        let variation=(.48*grain+.55*relief_height)*(1.-.65*smoothstep(75.,360.,range));
        amount=clamp(amount+4.*amount*(1.-amount)*variation,0.,1.);
        if ledge {
            let top=ground_layers(v);
            let turf=select(top.first,top.second,top.first==i);
            let scale=1./(-cam.tile_tints[turf].w);
            let frame=axes.primary;
            let grass=textureSampleGrad(surfaces,tile,bank_uv(frame,v.p)*scale,3*turf,
                bank_uv(frame,dx)*scale,bank_uv(frame,dy)*scale);
            let cover=smoothstep(.69,.93,base.y-.22*variation)*(1.-v.grade.x)
                *smoothstep(.70,.99,v.uv.x)*smoothstep(.06,.54,grain+.36);
            colour=mix(colour,decode_srgb(grass.rgb)*cam.tile_tints[turf].rgb,.91*cover);
            bump*=1.-cover;
        }
    }
    // Include occlusion, roughness and relief in the same crossfade.
    let slope=bump-base*dot(base,bump);
    return GroundPaint(mix(ground.diffuse,colour,amount),mix(ground.bump,slope,amount),
        mix(ground.arm,vec3f(1.,.89-.49*rock.w,0.),amount),1.);
}

fn rock_model(p:vec3f,n:vec3f,base:vec3f)->vec3f {
    if cam.rock.w>0. && look.mottle.w>.5 {return rock_material(p,n,base).rgb;}
    return base;
}
