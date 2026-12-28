fn decode_srgb(c:vec3f)->vec3f {
    return select(pow((c+0.055)/1.055,vec3f(2.4)),c/12.92,c<=vec3f(0.04045));
}
struct Irradiance { sphere:vec4f, faces:array<vec4f,6> }
struct LocalCapture { half_size:vec4f, pixels:array<vec4u,36> }
struct Camera { vp:mat4x4f, player:vec4f, sun:mat4x4f, environment:vec4f, lamp:vec4f, intensity:vec4f, cutaway:vec4f, key:vec4f, eye_time:vec4f, weather:vec4f, trail:vec4f, room:vec4f, room_back:vec4f, room_fog:vec4f, room_air:vec4f, light_grid:vec4f, light_outside:vec4u, light_count:vec4f, lights:array<LocalLight,64>, pal:array<vec4f,18>, sun_far:array<mat4x4f,2>, sun_far_cfg:vec4f, sun_far_norm:vec4f, cut_view:vec4f, cut_screen:vec4f, cut_win:vec4f, cut_roof:vec4f, cut_floor:vec4f, footprint:vec4f, bounds:vec4f, stamp_count:vec4f, stamps:array<Stamp,16>, coat:vec4f, mist:vec4f, probes:array<Irradiance,8>, wind:vec4f, foliage:vec4f, actor:vec4f, solar:vec4f, lunar:vec4f, storm:vec4f, bands:vec4f, night_sky:vec4f, tile_tints:array<vec4f,6>, panels:array<RectShape,64>, captures:array<LocalCapture,8>, fog_banks:array<vec4f,10>, churn:array<vec4f,4>, churn_strength:vec4f, drops:Ripples, rock:vec4f, outdoor:Outdoor }
fn inside_room(p:vec3f)->bool {
    if closed_room {return true;}
    if open_land || cam.room.w<0.5 {return false;}
    if cam.bounds.x==0. {return true;}
    let d=p.xz-cam.footprint.xy;
    let a=cam.footprint.zw;
    // A pitched roof belongs to the weather on its outer side: over its line, and in its thickness
    // when the eye stands over the slope. From under it the same boards are the room's.
    if cam.room_air.w>0. {
        let across=vec2f(-a.y,a.x);
        let side=dot(d,across);
        let over=p.y-cam.room_air.z+cam.room_air.w*abs(side);
        let to_eye=cam.eye_time.xyz-p;
        if over>1.2 || (over>0. && to_eye.y+cam.room_air.w*sign(side)*dot(to_eye.xz,across)>0.) {return false;}
    }
    return p.y>=cam.bounds.z && p.y<=cam.bounds.w && abs(dot(d,a))<=cam.bounds.x
        && abs(dot(d,vec2f(-a.y,a.x)))<=cam.bounds.y;
}
// In a closed interior the renderer does not draw the sun's maps. The
// whole draw can skip daylight, the blocker search and the sun highlight.
fn no_sun()->bool {
    return closed_room || (!open_land && cam.room.w>=.5 && cam.bounds.x==0. && cam.room_back.w==0.);
}
@group(0) @binding(0) var<uniform> cam:Camera;
// cam.pal is the game's palette for the open air, in this order: sun on ground and on
// models, fill on ground from above and below, fill on models from above and below,
// zenith by day and by night, horizon by day, at dusk and by night, zenith at dusk
// (w says whether there is one), night tint, air by day (w: what cloud mutes) and by
// night (w: what rain mutes), and the sky that water mirrors.
// Light from the sky on what faces up and from the ground on what faces down. One
// colour all round is returned as it is, so it shades exactly as a constant did.
fn fill_light(above:vec3f,below:vec3f,n:vec3f)->vec3f {
    if all(above==below) {return above;}
    return mix(below,above,n.y*0.5+0.5);
}
@group(0) @binding(1) var depth_map:texture_depth_2d;
@group(0) @binding(2) var sun_sampler:sampler_comparison;
@group(0) @binding(10) var far_depth_maps:texture_depth_2d_array;
// Read the same views as unfiltered floats for blocker searches. GLSL
// shadow samplers support depth comparisons but cannot fetch raw texels.
@group(0) @binding(13) var sun_depth:texture_2d<f32>;
@group(0) @binding(14) var cascade_depth:texture_2d_array<f32>;
// Depth around the two lights that cast shadows, and the view of one cube face while it is drawn.
@group(0) @binding(6) var<uniform> face:mat4x4f;
@group(0) @binding(7) var lamp_depth_a:texture_depth_cube;
@group(0) @binding(8) var lamp_depth_b:texture_depth_cube;
// The share of a shadow-casting light that reaches p: 0 behind a model, 1 in the open.
// The cube stores depth along each face's axis, so the same number is rebuilt here.
fn lamp_shadow(map:texture_depth_cube,l:LocalLight,p:vec3f,n:vec3f)->f32 {
    let out=p-l.place.xyz;
    let reach=max(abs(out.x),max(abs(out.y),abs(out.z)));
    // Step off the surface by about two texels of the map so it does not shade itself.
    let v=out+n*(reach*0.009+0.012);
    let m=max(max(abs(v.x),max(abs(v.y),abs(v.z)))-0.01,0.051);
    let near=0.05;
    let far=max(l.place.w,0.1);
    return textureSampleCompareLevel(map,sun_sampler,v,far*(m-near)/(m*(far-near)));
}
// One bit per packed light for each cell of a square of ground around the player:
// the lights whose range touches that cell. Below it lies a wider square with cells eight
// times as long, for pixels past the first. Pixels past both use `light_outside`.
@group(0) @binding(9) var light_cells:texture_2d<u32>;
// See lights::pack_points. A negative half width marks a point with no
// shadow map. Its two panel vectors hold (position,-range²) and (RGB,1/range²).
const short_points = false;
// Micro-shadowing from ORM occlusion on direct light (Chan 2018).
// Leaves surfaces without an ORM map (ao == 1) unchanged.
fn micro_shadow(n:vec3f,l:vec3f,ao:f32)->f32 {
    if ao>=0.999 {return 1.;}
    return saturate(abs(dot(n,l))+2.*ao*ao-1.);
}
// Widen roughness as a normal map mips down and its filtered vector shortens (Toksvig).
fn toksvig_roughness(rough:f32,n_len:f32)->f32 {
    let r=clamp(n_len,0.001,1.);
    if r>=0.999 {return rough;}
    let a2=pow(clamp(rough,0.01,1.),4.);
    let s=max(2./a2-2.,0.);
    let s_new=s*r/(r+s*(1.-r));
    return clamp(pow(2./(s_new+2.),0.25),rough,1.);
}
// The scene's packed local lights. Zero lights add exactly nothing.
fn scene_lights(p:vec3f,n:vec3f)->vec3f {
    return scene_response(p,n,vec3f(1.),vec4f(0.),1.);
}
fn response(p:vec3f,n:vec3f,delta:vec3f,base:vec3f,orm:vec4f)->vec3f {
    if orm.w<=0. || dot(delta,delta)<1e-8 {return base;}
    let dir=normalize(delta);
    return base+specular(n,p,dir,max(dot(n,dir),0.),orm.w,orm.xyz);
}
fn scene_response(p:vec3f,n:vec3f,base:vec3f,orm:vec4f,ao:f32)->vec3f {
    return grid_response(p,n,base,orm,ao,!open_land && !closed_room);
}
// In a lamp-lit level a face can be within arm's reach of several sources.
// Leave ordinary illumination alone. Above unit white, roll the combined
// incident light towards twice white (2 - 1/x), with a continuous slope.
// One gain for all channels, diffuse and gloss. Emission stays separate.
fn lamp_gain(incident:vec3f)->f32 {
    if !no_sun() {return 1.;}
    let inv=1./max(1.,max(incident.r,max(incident.g,incident.b)));
    return inv*(2.-inv);
}
fn grid_response(p:vec3f,n:vec3f,base:vec3f,orm:vec4f,ao:f32,panels:bool)->vec3f {
    // One unshadowed point or spot needs neither a cell lookup nor a bit scan.
    if cam.light_count.x==1. && cam.light_count.y==0. && cam.light_count.z==0. && cam.lights[0].aim.w>=-2.5 {
        let l=cam.lights[0];
        let reach=l.place.xyz-p;
        let d2=dot(reach,reach);
        if d2>=l.place.w*l.place.w || dot(reach,n)<=0. {return vec3f(0.);}
        let dir=reach*inverseSqrt(max(d2,1e-12));
        let incident=local_light_at(l,p,n)*micro_shadow(n,dir,ao);
        return incident*lamp_gain(incident)*response(p,n,reach,base,orm);
    }
    var sum=vec3f(0.);
    var incident=vec3f(0.);
    let cell=(p.xz-cam.light_grid.xy)*cam.light_grid.z;
    var listed=cam.light_outside.xy;
    // See lights::Footprints. The central quarter of the fine grid has an extra mask for each height, two floors per row.
    let near_xz=(cell-vec2f(32.))*2.+16.;
    let floor_y=(p.y*.5-floor(cam.eye_time.y*.25)*2.)+8.;
    if all(near_xz>=vec2f(0.)) && all(near_xz<vec2f(32.)) && floor_y>=0. && floor_y<16. {
        let level=u32(floor_y);
        let offset=vec2u((level%2u)*32u,128u+(level/2u)*32u);
        listed=textureLoad(light_cells,vec2u(near_xz)+offset,0).xy;
    } else if all(cell>=vec2f(0.))&&all(cell<vec2f(cam.light_grid.w)) {listed=textureLoad(light_cells,vec2u(cell),0).xy;}
    else {
        let wide=(p.xz-bitcast<vec2f>(cam.light_outside.zw))*cam.light_grid.z*.125;
        if all(wide>=vec2f(0.))&&all(wide<vec2f(cam.light_grid.w)) {
            listed=textureLoad(light_cells,vec2u(wide)+vec2u(0u,u32(cam.light_grid.w)),0).xy;
        }
    }
    if all(listed==vec2u(0u)) {return sum;}
    // The eye, roughness and view-side masking factor are shared by all
    // the highlights on this surface.
    var gloss=Gloss();
    if orm.w>0. {gloss=gloss_at(n,p,orm.w);}
    let openness=2.*ao*ao;
    for(var word=0u;word<2u;word++){
        var bits=listed[word];
        while bits!=0u {
            let i=word*32u+firstTrailingBit(bits);
            bits&=bits-1u;
            var point=vec4f(0.);
            if short_points {point=cam.panels[i].right;}
            var d2=0.;
            var dir=vec3f(0.);
            var part=vec3f(0.);
            if point.w<0. {
                let reach=point.xyz-p;
                d2=dot(reach,reach);
                let projection=dot(reach,n);
                if d2>= -point.w || projection<=0. {continue;}
                // Project once for diffuse light and micro_shadow. Keep the
                // original dot(n,dir) below for sensitive glossy highlights.
                let scale=inverseSqrt(max(d2,1e-12));
                let facing=projection*scale;
                let micro=select(saturate(facing+openness-1.),1.,ao>=.999);
                if micro==0. {continue;}
                let colour=cam.panels[i].up;
                let ratio=max(d2,1e-6)*colour.w;
                let window=max(0.,1.-ratio*ratio);
                let diffuse=select(facing,projection*1000.,d2<1e-6);
                part=colour.rgb*(window*window/(1.+d2))*diffuse*micro;
                dir=reach*scale;
            } else {
                let place=cam.lights[i].place;
                let reach=place.xyz-p;
                d2=dot(reach,reach);
                let range2=place.w*place.w;
                if d2>=range2 {continue;}
                let panel=panels && cam.lights[i].aim.w < -2.5;
                if !panel && dot(reach,n)<=0. {continue;}
                dir=reach*inverseSqrt(max(d2,1e-12));
                if panel {
                    part=panel_response(cam.lights[i],cam.panels[i],p,n,base,orm);
                } else {
                    let lamp=cam.lights[i];
                    let l=select(dir,reach*1000.,d2<1e-6);
                    var cone=1.;
                    if lamp.aim.w> -1. {
                        cone=smoothstep(lamp.aim.w,lamp.color.w,dot(-l,lamp.aim.xyz));
                        if cone<=0. {continue;}
                    }
                    let ratio=max(d2,1e-6)/range2;
                    let window=max(0.,1.-ratio*ratio);
                    part=lamp.color.rgb*(window*window/(1.+d2))*cone*max(dot(n,l),0.);
                }
                part*=micro_shadow(n,dir,ao);
                if f32(i)+1.==cam.light_count.y {part*=lamp_shadow(lamp_depth_a,cam.lights[i],p,n);}
                if f32(i)+1.==cam.light_count.z {part*=lamp_shadow(lamp_depth_b,cam.lights[i],p,n);}
                if panel {sum+=part;continue;}
                if short_points && all(part==vec3f(0.)) {continue;}
            }
            var shade=base;
            if orm.w>0. && d2>=1e-8 {
                shade+=lamp_highlight(gloss,dir,max(dot(n,dir),0.),orm.xyz);
            }
            incident+=part;
            sum+=part*shade;
        }
    }
    return sum*lamp_gain(incident);
}
fn local_light(p:vec3f,n:vec3f)->vec3f {
    return local_response(p,n,vec3f(1.),vec4f(0.),1.);
}
fn local_response(p:vec3f,n:vec3f,base:vec3f,orm:vec4f,ao:f32)->vec3f {
    return lamp_response(p,n,base,orm,ao,!open_land && !closed_room);
}
fn lamp_response(p:vec3f,n:vec3f,base:vec3f,orm:vec4f,ao:f32,panels:bool)->vec3f {
    var light=vec3f(0.);
    if cam.lamp.w>0. {
        let delta=cam.lamp.xyz-p;
        let d=max(length(delta),0.001);
        let falloff=max(0.,1.-d/max(0.001,cam.lamp.w));
        let dir=delta/d;
        light=cam.intensity.rgb*falloff*falloff*(0.14+max(0.,dot(n,dir)))*micro_shadow(n,dir,ao);
        if falloff>0. {light*=response(p,n,delta,base,orm);}
    }
    if cam.light_count.x>0. {light+=grid_response(p,n,base,orm,ao,panels);}
    return light;
}
// The terrain caster bias covers the bilinear footprint. The blocker search
// and soft filter also move the centre of that footprint. Follow the actual
// triangle at those offsets, without moving the central lookup off the ground.
// The orthographic rows are perpendicular, with equal scales in X and Y.
// Transform the plane normal by the inverse transpose, then convert to UV.
fn shadow_gradient(m:mat4x4f,plane:vec3f)->vec2f {
    if all(plane==vec3f(0.)) {return vec2f(0.);}
    let q=(m*vec4f(plane,0.)).xyz;
    if q.z==0. {return vec2f(0.);}
    let rows=transpose(m);
    let ratio=dot(rows[2].xyz,rows[2].xyz)/dot(rows[0].xyz,rows[0].xyz);
    return vec2f(-2.,2.)*q.xy*(ratio/q.z);
}
fn tap_depth(z:f32,slope:vec2f,offset:vec2f)->f32 {
    // Never project a receiver behind the original surface across an edge.
    return z+min(0.,dot(slope,offset));
}
fn far_cascade(layer:i32,m:mat4x4f,bias:f32,p:vec3f,plane:vec3f)->vec2f {
    let q=(m*vec4f(p,1.)).xyz;
    let edge=max(abs(q.x),abs(q.y));
    if edge>=1. {return vec2f(1.,1.);}
    let fade=smoothstep(0.8,1.,edge);
    if q.z<=0.||q.z>=1. {return vec2f(1.,fade);}
    let uv=q.xy*vec2f(0.5,-0.5)+0.5;
    let z=q.z-bias;
    let slope=shadow_gradient(m,plane);
    var o=0.5/2048.;
    if cam.sun_far_cfg.y>0. {
        let px=vec2i(uv*2048.);
        var gap=0.;
        var samples=0.;
        for(var i=0;i<4;i++){
            let offset=vec2i((i&1)*4-2,(i>>1)*4-2);
            let at=clamp(px+offset,vec2i(0),vec2i(2047));
            let b=textureLoad(cascade_depth,at,layer,0).x;
            let ref_z=tap_depth(z,slope,(vec2f(at)+.5)/2048.-uv);
            if b<ref_z {gap+=ref_z-b;samples+=1.;}
        }
        if samples>0. {
            // Bias is 1.5 texels in normalized light-space depth.
            let separation=gap*1.5/(samples*bias);
            o*=clamp(separation*cam.sun_far_cfg.y*.024,1.,5.);
        }
    }
    let d=vec2f(o);
    let e=vec2f(o,-o);
    let lit=0.25*(
        textureSampleCompareLevel(far_depth_maps,sun_sampler,uv-d,layer,tap_depth(z,slope,-d))+
        textureSampleCompareLevel(far_depth_maps,sun_sampler,uv+e,layer,tap_depth(z,slope,e))+
        textureSampleCompareLevel(far_depth_maps,sun_sampler,uv-e,layer,tap_depth(z,slope,-e))+
        textureSampleCompareLevel(far_depth_maps,sun_sampler,uv+d,layer,tap_depth(z,slope,d)));
    return vec2f(lit,fade);
}
fn far_sunshine(p:vec3f,n:vec3f,lean:f32,plane:vec3f)->f32 {
    let c1=far_cascade(0,cam.sun_far[0],cam.sun_far_cfg.z,p+n*(cam.sun_far_norm.x*lean),plane);
    var out=1.;
    if c1.y>0.&&cam.sun_far_cfg.x>1.5 {
        let c2=far_cascade(1,cam.sun_far[1],cam.sun_far_cfg.w,p+n*(cam.sun_far_norm.y*lean),plane);
        out=mix(c2.x,1.,c2.y);
    }
    return mix(c1.x,out,c1.y);
}
// Search four neighbouring texels for blockers. Increase the filter footprint
// with receiver distance so contacts stay sharp while elevated casters soften.
fn near_visibility(uv:vec2f,z:f32,slope:vec2f)->f32 {
    if round2_lighting && cam.outdoor.options.x>0. && cam.sun_far_cfg.x<0. {return soft_sun(uv,z,slope);}
    if cam.sun_far_cfg.y<0. {
        let d=min(-cam.sun_far_cfg.y,6.)*.5/vec2f(textureDimensions(depth_map));
        let e=vec2f(d.x,-d.y);
        return .25*(textureSampleCompareLevel(depth_map,sun_sampler,uv+d,tap_depth(z,slope,d))
            +textureSampleCompareLevel(depth_map,sun_sampler,uv-d,tap_depth(z,slope,-d))
            +textureSampleCompareLevel(depth_map,sun_sampler,uv+e,tap_depth(z,slope,e))
            +textureSampleCompareLevel(depth_map,sun_sampler,uv-e,tap_depth(z,slope,-e)));
    }
    let center=textureSampleCompareLevel(depth_map,sun_sampler,uv,z);
    if cam.sun_far_cfg.y<=0. {return center;}
    let size=vec2i(textureDimensions(depth_map));
    let px=vec2i(uv*vec2f(size));
    var distance_sum=0.;
    var count=0.;
    for(var i=0;i<4;i++){
        let d=vec2i((i&1)*4-2,(i>>1)*4-2);
        let at=clamp(px+d,vec2i(0),size-1);
        let depth=textureLoad(sun_depth,at,0).x;
        let ref_z=tap_depth(z,slope,(vec2f(at)+.5)/vec2f(size)-uv);
        if depth<ref_z {distance_sum+=ref_z-depth;count+=1.;}
    }
    if count==0. {return center;}
    let radius=clamp(distance_sum/count*149.9*cam.sun_far_cfg.y,.45,6.);
    var total=center*2.;
    for(var i=0;i<12;i++){
        let a=f32(i)*2.399963;
        let off=vec2f(cos(a),sin(a))*radius*sqrt((f32(i)+.5)/12.)/vec2f(size);
        total+=textureSampleCompareLevel(depth_map,sun_sampler,uv+off,tap_depth(z,slope,off));
    }
    return total/14.;
}
// The fixed sun replaces the raw far-depth array with a 1024-wide RGBA
// grid. The binding is unfilterable, so interpolate at cell centres here.
fn daylight_cell(i:i32,layer:i32)->vec4f {
    return textureLoad(cascade_depth,vec2i(i&1023,i>>10u),layer,0);
}
fn daylight_lookup(p:vec3f,layer:i32)->vec4f {
    let outside=select(vec4f(0.),vec4f(1.),layer==0);
    if cam.sun_far_cfg.x>=0. {return outside;}
    let grid=cam.sun_far[0][0];
    let local=p.xz-grid.xy;
    if any(local<vec2f(0.)) || any(local>grid.zw) {return outside;}
    let xy=clamp(local-.5,vec2f(0.),grid.zw-1.);
    let lo=vec2i(xy);
    let hi=min(lo+1,vec2i(grid.zw)-1);
    let t=fract(xy);
    let a=lo.y*i32(grid.z);
    let b=hi.y*i32(grid.z);
    return mix(mix(daylight_cell(a+lo.x,layer),daylight_cell(a+hi.x,layer),t.x),
               mix(daylight_cell(b+lo.x,layer),daylight_cell(b+hi.x,layer),t.x),t.y);
}
fn daylight_at(p:vec3f)->vec4f {
    let v=daylight_lookup(p,0);
    // Leave a little indirect bounce even under a very narrow sky.
    // A cloud takes of both sun numbers.
    let open=cloud_pass(p);
    return vec4f(v.x*open,.25+.75*v.y,v.z*open,.25+.75*v.w);
}
// Keep one copy of each shadow filter after inlining. A disabled map
// projects everything outside the near square.
fn mapped_sun(p:vec3f,n:vec3f,lean:f32,plane:vec3f)->f32 {
    let q=(cam.sun*vec4f(p+n*(.05*lean),1.)).xyz;
    let fade=smoothstep(0.8,1.,max(abs(q.x),abs(q.y)));
    var sun=1.;
    if fade<1. && (cam.sun_far_cfg.x>=0. || (q.z>0. && q.z<1.)) {
        let uv=q.xy*vec2f(.5,-.5)+.5;
        sun=near_visibility(uv,q.z-.00024,shadow_gradient(cam.sun,plane));
    }
    if fade<=0. {return sun;}
    var far=1.;
    if cam.sun_far_cfg.x>.5 {far=far_sunshine(p,n,lean,plane);}
    return mix(sun,far,fade);
}
fn sunshine(p:vec3f)->f32 {
    return mapped_sun(p,vec3f(0.),0.,vec3f(0.));
}
// Sun on a model's surface. The map's texels are 23 mm wide, and a surface that
// leans away from the sun crosses more depth in one texel than the fixed margin
// allows, which stripes it with its own shadow. So look the shadow up a little off
// the surface on the side that is seen, by more the further it leans. The side is
// the triangle's own, whatever normal shades it, and a triangle turned from the
// sun is looked up where it is.
fn sun_on(p:vec3f,triangle:vec3f)->f32 {
    // Screen-space drops have one world position for the whole quad.
    let n=triangle*inverseSqrt(max(dot(triangle,triangle),1e-30));
    let facing=dot(n,cam.key.xyz);
    let lean=select(0.,sqrt(max(1.-facing*facing,0.)),facing>0.);
    return mapped_sun(p,n,lean,vec3f(0.));
}
struct Vertex { @builtin(position) clip:vec4f, @location(0) p:vec3f, @location(1) color:vec3f, @location(4) @interpolate(flat) keep_mesh:f32, @location(7) @interpolate(flat) own:vec2f }
// The share of the people's extra light that the surface being lit gets.
var<private> body_light:f32;
// People and foes stand off from the ground: more of the sky's light in shade, and
// a thin edge of it on the side away from the eye. `sun` is how much of the sun
// reaches the place. A factor on the sky's light, never light of their own.
struct Standing { more:f32, edge:vec3f }
fn standing(p:vec3f,n:vec3f,sun:f32)->Standing {
    let k=cam.outdoor.people;
    if body_light<=0. || k.x+k.y<=0. {return Standing(0.,vec3f(0.));}
    let own=body_light*mix(1.,k.z,saturate(sun));
    var edge=vec3f(0.);
    if k.y>0. {
        edge=own*k.y*pow(1.-saturate(dot(n,toward_eye(p))),3.)*saturate(.5+.5*n.y)*cam.pal[4].rgb;
    }
    return Standing(k.x*own,edge);
}
// Pale skin, white cloth and fleece throw back several times what grass does, and burn out
// or glow in any light that shows a dark coat. Where people have light of their own, a body's
// lighter surfaces come nearer the ground's, the more the darker the painted sky. Hue stays,
// lighter stays lighter, and what is as dark as the ground stays as it is. Lamps, fires and
// rooms light the whole of it.
fn open_share(c:vec3f)->f32 {
    let k=cam.outdoor.people;
    if body_light<=0. || k.x+k.y<=0. {return 1.;}
    let light=vec3f(.2126,.7152,.0722);
    let gloom=1.-saturate(dot(cam.outdoor.paint.rgb,light));
    return pow(max(dot(c,light)/.12,1.),-body_light*.5*(1.+gloom));
}
@group(0) @binding(3) var surfaces:texture_2d_array<f32>;
@group(0) @binding(4) var tile:sampler;
struct Ground {
    @builtin(position) @invariant clip:vec4f,
    @location(0) p:vec3f, @location(1) color:vec3f,
    @location(2) uv:vec2f, @location(3) a:vec3f, @location(4) b:vec3f, @location(5) water:vec2f, @location(6) grade:vec3f
}
fn is_wet(v:Ground)->bool {return !open_land && v.water.x>.001;}
fn on_grid()->bool {return open_land || cam.tile_tints[0].w<0.;}
// Match Haze::grid_distance for both the grid and the rock tile anchors.
fn zone_distance(metres:f32,detail:f32)->f32 {
    var d=metres/detail;
    if cam.bands.z>0. && cam.outdoor.sky.x>0. && d>64. {
        d+=(d-64.)*haze_stop(metres*cam.outdoor.sky.w).a*2.;
    }
    return d;
}
// Layer 6 is a closed grid top. A skin layer packs the cliff, morph
// step and optional shelf material. Its UV encodes the tile centre.
const SKIN_LAYER = 7.;
fn terrain_position(pos:vec3f,levels:vec3f,info:vec3f)->vec3f{
    let layer=info.x;
    if cam.rock.w>0. && layer>=SKIN_LAYER {
        let step=(u32(layer-SKIN_LAYER)>>3u)&3u;
        if step==0u {return pos;}
        let end=vec3f(39.,87.,183.)[step-1u];
        let start=select(end*.7,18.,step==1u && cam.bands.z>0.);
        let delta=vec2f(info.y%32.,floor(info.y/32.))-16.;
        let centre=vec3f(floor(pos.xz)+delta,info.z).xzy;
        let d=zone_distance(distance(cam.eye_time.xyz,centre),min(1.,cam.bands.y));
        if d>=end {return levels;}
        return mix(pos,levels,smoothstep(start,end,d));
    }
    if cam.bands.w<=0. {return pos;}
    let offset=abs(pos.xz-cam.player.xy)/cam.bands.w;
    let d=max(offset.x,offset.y);
    var y=pos.y;
    if d>cam.bands.x-.85 {y=mix(y,levels.x,smoothstep(cam.bands.x-.85,cam.bands.x-.12,d));}
    if d>cam.bands.y-.85 {y=mix(y,levels.y,smoothstep(cam.bands.y-.85,cam.bands.y-.12,d));}
    if d>cam.bands.z-.85 {y=mix(y,levels.z,smoothstep(cam.bands.z-.85,cam.bands.z-.12,d));}
    return vec3f(pos.x,y,pos.z);
}
@vertex fn vs(@location(0) pos:vec3f,@location(1) tint:vec3f,@location(2) layer_uv:vec3f)->Ground {
    return ground_vertex(pos,tint,layer_uv);
}
fn ground_vertex(pos:vec3f,tint:vec3f,layer_uv:vec3f)->Ground {
    let p=terrain_position(pos,tint,layer_uv);
    var color=select(tint,vec3f(1.),cam.bands.w>0. || cam.tile_tints[0].w<0.);
    var weights=max(vec3f(0.),1.-abs(layer_uv.x-vec3f(0.,1.,2.)));
    var extra=max(vec3f(0.),1.-abs(layer_uv.x-vec3f(3.,4.,5.)));
    var grade=tint;
    let skin=cam.rock.w>0. && layer_uv.x>=SKIN_LAYER;
    if cam.bands.w==0. && cam.bands.x<0. && layer_uv.x>=0. {
        // Landscape::replace_smooth. Keep the map tint separate from the slope.
        color=unpack4x8unorm(u32(tint.y)).rgb;
        grade=normalize(vec3f(tint.x,1.,tint.z));
    } else if skin {
        let code=u32(layer_uv.x-SKIN_LAYER);
        let cliff=f32(code&7u);
        let shelf=f32((code>>5u)&7u)-1.;
        let i=select(cliff,shelf,shelf>=0.);
        grade=vec3f(select(1.,0.,shelf>=0.),-2.,cliff);
        weights=max(vec3f(0.),1.-abs(i-vec3f(0.,1.,2.)));
        extra=max(vec3f(0.),1.-abs(i-vec3f(3.,4.,5.)));
    } else if cam.tile_tints[0].w<0. && tint.y>0. {
        let shift=vec3u(0,8,16);
        weights=vec3f((vec3u(u32(layer_uv.y))>>shift)&vec3u(255));
        extra=vec3f((vec3u(u32(layer_uv.z))>>shift)&vec3u(255));
        let count=dot(weights+extra,vec3f(1.));
        weights/=count;
        extra/=count;
    }
    let wet=select(0.,1.,layer_uv.x<=-2.);
    return Ground(cam.vp*vec4f(p,1.),p,color,layer_uv.yz,weights,extra,vec2f(wet,max(0.,-2.-layer_uv.x)),grade);
}
// Only interior samples move. All triangles in a tile use one morph
// fraction and arrive at the next index buffer before its distance threshold.
fn zone_fraction(p:vec3f,step:f32)->f32 {
    if step<0.5 {return 0.;}
    let centre=floor(p.xz/16.)*16.+8.;
    let d=zone_distance(distance(centre,cam.eye_time.xz),cam.bands.y);
    if step<1.5 {return smoothstep(76.,110.,d);}
    if step<2.5 {return smoothstep(152.,206.,d);}
    return smoothstep(320.,398.,d);
}
@vertex fn vs_zone_depth(@location(0) pos:vec3f,@location(3) dest:vec3f,@location(4) grade:vec3f,@location(5) info:vec3f)->@builtin(position) @invariant vec4f {
    if info.x<0. {return relief_vertex(pos,grade,info,false).clip;}
    // Skin pages bind their vertex stream twice. Grid targets use steps 0..3.
    if info.x>=SKIN_LAYER {
        return cam.vp*vec4f(terrain_position(pos,grade,info),1.);
    }
    let p=mix(pos,dest,zone_fraction(pos,info.x));
    return cam.vp*vec4f(p,1.);
}
@vertex fn vs_zone(@location(0) pos:vec3f,@location(1) tint:vec3f,@location(2) layer_uv:vec3f,
    @location(3) dest:vec3f,@location(4) grade:vec3f,@location(5) info:vec3f)->Ground {
    if info.x<0. {
        var relief=relief_vertex(pos,tint,layer_uv,true);
        // The patch UV holds packed paint weights, never a cliff tag.
        relief.uv.x=0.;
        return relief;
    }
    if layer_uv.x>=SKIN_LAYER {
        return ground_vertex(pos,tint,layer_uv);
    }
    let t=zone_fraction(pos,info.x);
    let tag=fract(max(0.,layer_uv.x))*8.;
    let layer=layer_uv.x-tag*.125;
    var v=ground_vertex(mix(pos,dest,t),tint,vec3f(layer,layer_uv.yz));
    if t>0. {
        let end=ground_vertex(dest,grade,vec3f(layer,info.yz));
        v.a=mix(v.a,end.a,t);
        v.b=mix(v.b,end.b,t);
        v.grade=mix(v.grade,end.grade,t);
    }
    if layer==6. {v.grade=-v.grade;}
    if cam.rock.w>0. && layer>=0. {v.uv.x=tag;}
    return v;
}
fn toward_eye(p:vec3f)->vec3f {
    if cam.sun_far_norm.w>0. {return -cam.cut_view.xyz;}
    return normalize(cam.eye_time.xyz-p);
}
struct Gloss { view:vec3f, a2:f32, k:f32, masking:f32, peak:f32, lean:f32 }
fn gloss_at(n:vec3f,point:vec3f,rough:f32)->Gloss {
    let view=toward_eye(point);
    let k=(rough+1.)*(rough+1.)/8.;
    let lean=dot(n,view);
    let masking=max(lean,0.001)*(1.-k)+k;
    return Gloss(view,rough*rough*rough*rough,k,masking,select(8.,56.,rough<0.055),lean);
}
// `highlight` for a lamp on the lit side, where `facing` is dot(n,dir) itself. With unit vectors
// the half vector is as long as twice its cosine to the eye, so it needs no normalising.
fn lamp_highlight(g:Gloss,dir:vec3f,facing:f32,f0:vec3f)->vec3f {
    let both2=2.+2.*dot(g.view,dir);
    if both2<1e-8 {return vec3f(0.);}
    let ndh=max(g.lean+facing,0.);
    let d=ndh*ndh/both2*(g.a2-1.)+1.;
    let seen=1./(4.*(facing*(1.-g.k)+g.k)*g.masking);
    let edge=max(1.-.5*sqrt(both2),0.);
    let edge2=edge*edge;
    return (f0+(1.-f0)*(edge2*edge2*edge))*min(g.a2/(d*d)*seen,g.peak);
}
fn highlight(g:Gloss,n:vec3f,dir:vec3f,facing:f32,f0:vec3f)->vec3f {
    let both=g.view+dir;
    if dot(both,both)<1e-8 {return vec3f(0.);}
    let h=normalize(both);
    let ndh=max(dot(n,h),0.);
    let d=ndh*ndh*(g.a2-1.)+1.;
    let seen=1./(4.*(facing*(1.-g.k)+g.k)*g.masking);
    let edge=1.-max(dot(h,g.view),0.);
    let fresnel=f0+(1.-f0)*(edge*edge*edge*edge*edge);
    return fresnel*min(g.a2/(d*d)*seen,g.peak);
}
fn specular(n:vec3f,point:vec3f,dir:vec3f,facing:f32,rough:f32,f0:vec3f)->vec3f {
    return highlight(gloss_at(n,point,rough),n,dir,facing,f0);
}
// Wet ground against a low sun mirrors far more than the picture can hold, and a road became one
// white patch. The ground's highlight has a soft ceiling; a dry ground's is far below it.
fn ground_shine(s:vec3f)->vec3f {return s/(1.+1.6*max(s.r,max(s.g,s.b)));}
struct GroundPaint {diffuse:vec3f,bump:vec3f,arm:vec3f,total:f32}
//%if march
fn ground_paint(v:Ground,base:vec3f,face:vec3f,compact:bool,px:vec3f,py:vec3f,visibility:vec2f)->GroundPaint {
//%old fn ground_paint(v:Ground,base:vec3f,face:vec3f,compact:bool,px:vec3f,py:vec3f)->GroundPaint {
//%end
    if on_grid() {
        let crag=!open_land && cam.rock.w>0. && !is_wet(v) && v.uv.x>0.;
        var ground=GroundPaint(vec3f(0.),vec3f(0.),vec3f(1.,.9,0.),1.);
        if !crag || v.uv.x<1. {
//%if march
            ground=zone_paint(v,base,face,compact,px,py,visibility);
//%old             ground=zone_paint(v,base,face,compact,px,py);
//%end
        }
        if crag {return rock_paint(v,base,face,compact,ground,px,py);}
        return ground;
    }
    // Non-grid landscapes use the original vertex UVs and layer weights.
    let uv=v.uv*0.5;
    let dx=dpdx(uv);
    let dy=dpdy(uv);
    let side=f32(textureDimensions(surfaces,0).x);
    let lod=clamp(log2(side*max(length(dx),length(dy))),0.,log2(side));
    var diffuse=vec3f(0.);
    var bump=vec3f(0.);
    var arm=vec3f(0.);
    var total=0.;
    // FXC cannot dynamically index shader inputs through a local matrix.
    for(var i=0;i<6;i++){
        var share=v.a.x;
        switch i {
            case 1: {share=v.a.y;}
            case 2: {share=v.a.z;}
            case 3: {share=v.b.x;}
            case 4: {share=v.b.y;}
            case 5: {share=v.b.z;}
            default: {}
        }
        if share>0.001 {
            let layer=i*3;
            let c=decode_srgb(textureSampleLevel(surfaces,tile,uv,layer,lod).rgb);
            let n=textureSampleLevel(surfaces,tile,uv,layer+1,lod).rgb*2.-1.;
            let m=textureSampleLevel(surfaces,tile,uv,layer+2,lod).rgb;
            let tilt=vec3f(n.x,n.z-1.,-n.y);
            let w=share*(0.35+m.x);
            diffuse+=c*cam.tile_tints[i].rgb*w;
            bump+=tilt*w;
            arm+=m*w;
            total+=w;
        }
    }
    if open_ground() && !is_wet(v) && total>.001 && v.b.y<.99 {
        // The game has painted its grass, heath and bare earth (paint.json). Rock is added here.
        let c=open_paint(v.p,face,diffuse/total);
        diffuse=mix(c*total,diffuse,v.b.y);
    }
    return GroundPaint(diffuse,bump,arm,total);
}
fn surface(v:Ground,base:vec3f,face:vec3f,marks:Marks,px:vec3f,py:vec3f)->vec3f {
//%if any
//%if far
    let daylight=terrain_daylight(v.p);
//%old     let daylight=daylight_at(v.p);
//%end
//%if contact
    let contact=ground_visibility(v,base,px,py);
//%old     let contact=vec2f(1.);
//%end
//%if march
    let paint=ground_paint(v,base,face,false,px,py,vec2f(contact.y,daylight.z));
//%old     let paint=ground_paint(v,base,face,false,px,py);
//%end
//%old     let paint=ground_paint(v,base,face,false,px,py);
//%end
    let total=paint.total;
    var diffuse=paint.diffuse;
    var arm=paint.arm;
    let bump=paint.bump;
    if total<0.001 {
        if inside_room(v.p) {return v.color*(cam.room.rgb+local_light(v.p,base));}
        if cam.light_count.x>0. {return v.color+v.color*scene_lights(v.p,base);}
        return v.color;
    }
    arm=mark_orm(arm/total,marks);
    diffuse/=total;
    // The first padding lane enables vertex modulation. Outside at night RGB
    // already scales the environment lighting, so never apply it twice.
    if !open_land && cam.tile_tints[0].w>0. && (cam.environment.x<0.5 || inside_room(v.p)) {
        diffuse*=v.color;
    }
    diffuse=diffuse*marks.factor+marks.bias;
    let n=mark_normal(normalize(base+(bump/total)*0.78),marks);
    let l=cam.key.xyz;
    var direct=max(0.,dot(n,l));
//%if any
//%old     let daylight=daylight_at(v.p);
//%end
    var seen=0.;
    if direct>0. {seen=ground_sun(v.p,daylight,face); direct*=seen;}
    diffuse=quiet_grass(diffuse,distance(v.p,cam.eye_time.xyz),seen);
    var ambient=fill_light(cam.pal[2].rgb,cam.pal[3].rgb,n)*mix(0.38,1.,arm.x)*daylight.y
//%if far
               +terrain_fill(v.p,n)*arm.x;
//%old                +ground_fill(v.p,n)*arm.x;
//%end
//%if contact
    // Apply contact after the live/baked shadow blend, including bounced fill.
    direct*=contact.x;
    ambient*=contact.y;
//%end
    let sun=cam.pal[0].rgb*direct;
    var orm=vec4f(0.);
    var spec=vec3f(0.075*(1.-arm.y)*direct);
    if cam.sun_far_norm.z>0. {
        let metal=clamp(arm.z,0.,1.);
        let f0=mix(vec3f(.04),diffuse,metal);
        orm=vec4f(f0,clamp(arm.y,.06,1.));
        spec=ground_shine(specular(n,v.p,cam.key.xyz,max(0.,dot(n,l)),clamp(arm.y,.06,1.),f0)*sun);
        spec+=f0*metal*ambient;
        diffuse*=1.-metal;
    }
    let weight=dot(v.a+v.b,vec3f(1.));
    // Under a roof the room's own light stands in for the sky, and lamps always count.
    if inside_room(v.p) {
        let share=cam.room_back.w;
        let indoors=diffuse*(cam.room.rgb*mix(0.38,1.,arm.x)+sun*share)+local_response(v.p,n,diffuse,orm,1.)+spec*share;
        return mix(v.color*(cam.room.rgb+local_light(v.p,base)),indoors,weight);
    }
    if !open_land && cam.intensity.w<0. {
        // The moor's shared ground palette owns the material boundary. Keep
        // the fine relief and mottling of the scan without turning all the
        // turf the same green. Cooled skylight reaches the bottom of folds.
        // Break the long flat lanes with the scanned soil detail. Use a
        // rotated, coarser octave for darker patches of wet peat in the grass.
        let grain=dot(diffuse,vec3f(.26,.62,.12));
        let lichen=cloud_noise(v.uv*vec2f(.7,.92));
        let stain=cloud_noise(vec2f(v.uv.x*.18+v.uv.y*.28,v.uv.y*.18-v.uv.x*.28));
        let relief=clamp(.46+grain*2.55+lichen*.23+stain*.22,.49,1.36);
        var earth=v.color*relief;
        // A ledge follows a bedding plane, even when a cliff curves around a bay.
        // Use the face normal before microdetail so mud and road stay untouched.
        let wall=1.-smoothstep(.42,.86,abs(base.y));
        if wall>.001 {
            let along=select(v.p.x,v.p.z,abs(base.x)>abs(base.z));
            let rise=v.p.y;
            let uvw=vec2f(along,rise);
            let grainy=cloud_noise(uvw*vec2f(3.3,9.1));
            let fold=cloud_noise(uvw*vec2f(.14,.27));
            let vein=along*.88+.12*rise+.64*fold+.046*grainy;
            let offset=cloud_noise(vec2f(floor(vein),.2));
            let seam=rise*.78+.13*along+.61*fold+.19*offset+.048*grainy;
            let lip=smoothstep(.75,.98,fract(seam));
            let joint=1.-smoothstep(0.,.15,fract(seam));
            let rain=cloud_noise(uvw*vec2f(1.35,.26));
            let cleft=(1.-smoothstep(.01,.11,fract(vein)))*smoothstep(.19,.69,rain);
            let tone=cloud_noise(vec2f(floor(vein)*.74,floor(seam)));
            let ledge=vec3f(.057,.068,.078)*(.63+tone*.79+grainy*.44+.48*lip-.48*joint-.44*cleft);
            let moss=smoothstep(.53,.86,fold*.56+rain*.34+lip*.34+grainy*.1);
            let mineral=mix(ledge,vec3f(.118,.134,.048),moss);
            let stone=(mineral*.86+.14*earth)*(.76+.47*relief);
            earth=mix(earth,stone*(.55+.45*smoothstep(.04,1.04,rise)),wall);
        }
        return earth*(ambient+sun)+spec*.28+local_response(v.p,n,earth,orm,1.);
    }
    var lit=diffuse*(ambient+sun)+spec;
    if !open_land && orm.w>0. && cam.environment.x>0.5 {
        return mix(v.color*(v.color+local_light(v.p,base)),lit*v.color+local_response(v.p,n,diffuse,orm,1.),weight);
    }
    // The legacy night path adds every local light after this function.
    if cam.environment.x<0.5&&cam.light_count.x>0. {lit+=scene_response(v.p,n,diffuse,orm,1.);}
    return mix(v.color,lit,weight);
}
// Average a wave over the pixel, approximating the box by a Gaussian
// of the same variance. The phase changes by dx and dy across its sides.
fn wave_weight(k:vec2f,dx:vec2f,dy:vec2f)->f32 {
    let phase=vec2f(dot(k,dx),dot(k,dy));
    return exp(-dot(phase,phase)/24.);
}
// Frequencies are multiples of 0.1 rad/s for a seamless 20*pi loop.
fn water_surface(v:Ground,dx:vec2f,dy:vec2f)->vec3f{
    if cam.outdoor.sky.x>0. && cam.tile_tints[0].w<0. {
        let sky_light=daylight_at(v.p);
        return zone_water(v,sunshine(v.p)*sky_light.x,sky_light.y,local_light(v.p,vec3f(0.,1.,0.)));
    }
    let uv=v.uv;
    let t=select(cam.eye_time.w,cam.wind.z*2.5,cam.intensity.w<0.);
    let to_eye=cam.eye_time.xyz-v.p;
    let view=toward_eye(v.p);
    let far=1.-smoothstep(12.,68.,length(to_eye));
    let a=vec2f(3.1,1.9);
    let b=vec2f(-2.7,6.4);
    let c=vec2f(18.,-11.);
    let keep=vec3f(wave_weight(a,dx,dy),wave_weight(b,dx,dy),wave_weight(c,dx,dy));
    let broad=keep.x*sin(dot(uv,a)+.6*t);
    let crosswind=keep.y*cos(dot(uv,b)-.8*t);
    let ripple=keep.z*sin(dot(uv,c)+1.4*t+crosswind);
    let fine_slope=far*vec2f(.038,.026);
    let slope=vec2f(.046*broad,.055*crosswind)+fine_slope*ripple;
    let n=normalize(vec3f(slope.x,1.,slope.y));
    let reflected=reflect(-view,n);
    let facing=clamp(dot(view,n),0.,1.);
    let fresnel=0.025+0.975*pow(1.-facing,5.);
    var sky=mix(horizon(),cam.pal[15].rgb,smoothstep(0.,0.6,reflected.y));
    // Reflection doubles the tilt. Spread the missing wave variance
    // over the two axes of the glint and preserve its integrated light.
    let spread=dot(1.-keep*keep,vec3f(.046*.046,.055*.055,dot(fine_slope,fine_slope)));
    let power=160./(1.+160.*spread);
    var glint=pow(saturate(dot(reflected,cam.key.xyz)),power)*(power+1.)/161.;
    let daylight=daylight_at(v.p);
    let light=sunshine(v.p)*daylight.x;
    sky*=daylight.y;
    if inside_room(v.p) {sky=cam.room_back.rgb;glint*=cam.room_back.w;}
    let depth=v.water.y/max(0.01,v.water.x);
    if cam.intensity.w<0. {
        // Wind roughens open fetch. The lee of a bank keeps a smoother
        // reflection. Move the ripple groups through a slowly turning field,
        // with a different motion at each wavelength. Fade the shortest
        // crests beyond the distance where they span a screen pixel.
        let distance_m=length(to_eye);
        let h=clamp(view.y,.02,1.);
        let footprint=distance_m/h;
        let fine=1.-smoothstep(21.,103.,footprint);
        let middle=1.-smoothstep(88.,390.,footprint);
        let fetch_depth=smoothstep(.035,.62,depth);
        let along=vec2f(.892,-.452);
        let across=vec2f(.452,.892);
        let uvw=vec2f(dot(uv,along),dot(uv,across));
        let seconds=cam.wind.z;
        let gust=cloud_noise(uvw*.091-vec2f(seconds*.037,0.));
        let turned=cloud_noise(uvw*.208+vec2f(0.,seconds*.029));
        let wind=.28+.54*gust+.15*fetch_depth;
        let phase=uvw+vec2f(turned*1.21+gust*2.22,gust*2.73-turned*.723);
        let swell=sin(phase.x*1.483+phase.y*.36-3.293*seconds);
        let slip=cos(phase.y*2.034-phase.x*1.825-4.607*seconds);
        let breaking=sin(phase.x*6.828+phase.y*2.125+slip*.93-7.819*seconds);
        let wrinkle=sin(phase.x*13.483-phase.y*6.436+breaking*.648-10.451*seconds);
        let flow=along*(swell*.043+breaking*.059*middle+wrinkle*.043*fine)
            +across*(slip*.048+middle*breaking*.021-fine*wrinkle*.029);
        let surface_n=normalize(vec3f(flow.x*wind,1.,flow.y*wind));
        let ray=reflect(-view,surface_n);
        let gleam=pow(1.-clamp(dot(view,surface_n),0.,1.),3.);
        let opening=.7*gust+.3*turned;
        let shallow=mix(v.color*vec3f(.741,.84,.87),v.color,opening);
        let pool=mix(shallow,v.color*vec3f(.46,.604,.76),fetch_depth)*(.76+.24*light);
        let cold=mix(cam.pal[15].rgb*.69,horizon(),.26+.481*opening);
        let rift=smoothstep(.938,.996,dot(ray,cam.key.xyz));
        let warm=cam.pal[8].rgb*vec3f(.99,.611,.265)*rift*light;
        let streak=smoothstep(.3,.77,opening+.16*breaking*middle+.12*slip);
        let canopy=cold*(.623+streak*.51)+warm;
        let reflected_sky=mix(pool,canopy,(.107+gleam*.451)*(.63+.37*light));
        let ripple_edge=smoothstep(.31,.68,opening+.13*breaking*middle-.06*slip);
        let shine=pow(max(0.,dot(ray,cam.key.xyz)),217.)*light*wind;
        let glimmer=local_light(v.p,surface_n)*(vec3f(.11)+v.color)*(.74+.18*slip+.15*breaking*middle);
        let froth=(1.-smoothstep(.029,.261,depth))*ripple_edge*(.72+.28*wrinkle*fine);
        return reflected_sky+glimmer+vec3f(.92,.81,.62)*shine*.374+vec3f(.046,.077,.074)*froth;
    }
    let bed=mix(vec3f(0.018,0.105,0.145),vec3f(0.135,0.36,0.31),exp(-depth*1.4));
    let shore=(1.-smoothstep(0.03,0.27,depth))*(0.5+0.5*crosswind);
    let waves=mix(bed*(0.55+0.45*light),sky,fresnel)+vec3f(1.,0.92,0.78)*(glint*2.5*light+0.19*shore);
    let ice=cam.intensity.w*(1.-smoothstep(0.12,0.62,depth+0.05*sin(uv.x*4.+uv.y*2.)));
    return mix(waves,vec3f(0.57,0.65,0.70)*(0.24+0.76*light),ice);
}
@fragment fn fs(input:Ground)->@location(0) vec4f {
    let px=dpdx(input.p);
    let py=dpdy(input.p);
    if cam.bands.w<0. && input.p.y>=cam.bands.x {discard;}
    if cam.storm.z>0. && input.p.y<cam.storm.w {discard;}
    return ground_fragment(input,px,py);
}
// Uncut ground. Keep every discard out of this entry point and what it calls,
// even in a branch that is never taken: with depth writes on, the card then
// shades ground that grass and models already hide. On a Radeon 680M that cost
// 11 of 42 ms. Mirrors clip with clip_below, and the height cut uses fs.
@fragment fn fs_zone(input:Ground)->@location(0) vec4f {
    return ground_fragment(input,dpdx(input.p),dpdy(input.p));
}
fn ground_fragment(input:Ground,px:vec3f,py:vec3f)->vec4f {
    var v=input;
    let uv_dx=dpdx(input.uv);
    let uv_dy=dpdy(input.uv);
    let normal = normalize(cross(py,px));
    let graded=cam.bands.w==0. && cam.bands.x<0. && !is_wet(v) && abs(normal.y)>0.;
    let top=select(normal*sign(normal.y),normalize(v.grade),graded);
    let light = max(dot(top,normalize(vec3f(-0.6,0.55,-0.8))),0.);
    let grain = fract(52.982*fract(dot(v.clip.xy,vec2f(0.06711,0.00583))));
    let line = abs(fract(v.p.y*0.5+0.5)-0.5);
    let contour = smoothstep(0.,max(0.002,fwidth(v.p.y)),line);
    var col = v.color*(0.42+light*0.95+grain*0.07)*(0.77+0.23*contour);
    if open_land || cam.player.w<0. {
        // Vertical stone has no Y component. Keep its visible face normal.
        var up=select(top,normal,on_grid());
        if on_grid() {
            if v.grade.y>0. {up=normalize(v.grade);}
            if v.grade.y<0. && v.grade.y> -1.5 && abs(normal.y)>0.573576 {up=normalize(-v.grade);}
        }
        if !open_land && cam.rock.w>0. && on_grid() && !is_wet(v) {
            up=crag_frame(&v,up,normal);
        }
        var marks=clear_marks();
        if !open_land && cam.stamp_count.x>0. && !is_wet(v) {marks=stamps(v.p,up,true,dot(v.a+v.b,vec3f(1.))>.001);}
        let lit=coated(surface(v,up,normal,marks,px,py),v.p,up);
        let tex=lit*marks.overlay_factor+marks.overlay_bias;
        // One call site keeps the atmospheric integration out of each
        // individual water, night and dry-ground branch after inlining.
        var colour=tex+marks.emission;
        if !open_land && !is_wet(v) && cam.environment.x>0.5 && !inside_room(v.p) && (cam.sun_far_norm.z<=0. || dot(v.a+v.b,vec3f(1.))<=.001) {
            colour=tex*(v.color+local_light(v.p,vec3f(0.,1.,0.)))+marks.emission;
        } else if is_wet(v) {
            colour=mix(tex,water_surface(v,uv_dx,uv_dy),smoothstep(0.,.9,v.water.x));
        }
        return vec4f(haze(colour,v.p),1.);
    }
    let q = (v.p.xz-cam.player.xy)/cam.player.w;
    let d = length(q);
    let f = dot(q,vec2f(sin(cam.player.z),-cos(cam.player.z)));
    if d < 0.033 { col=vec3f(0.012,0.025,0.035); }
    if d < 0.024 || (d<0.058 && f>d*0.94) { col=vec3f(1.,0.62,0.12); }
    if abs(d-0.069)<0.0018 { col=vec3f(1.,0.92,0.65); }
    return vec4f(col*(1.-0.35*smoothstep(0.65,1.3,d)),1.);
}
fn air_color()->vec3f {
    return mix(cam.pal[13].rgb,cam.pal[14].rgb,max(cam.key.w,cam.environment.x));
}
fn weather_transmission(p:vec3f)->f32 {
    let depth=max(distance(p,cam.eye_time.xyz)-1.5,0.);
    let density=cam.weather.y*cam.weather.y*cam.pal[17].z+cam.weather.x*cam.pal[17].w;
    return exp(-density*depth);
}
// On the open land the distance haze and weather share the palette's
// maximum fade. Keep any stronger fade into the sky at a sheet's edge.
fn weather_fade(fade:f32)->f32 {
    return select(1.,max(fade,cam.pal[16].z),open_ground());
}
fn air(c:vec3f,p:vec3f,sky:vec3f,fade:f32)->vec3f {
    let clear=mix(c,sky,fade);
    if cam.weather.x+cam.weather.y==0. {return clear;}
    let light=1.-cam.pal[13].w*cam.weather.x-cam.pal[14].w*cam.weather.z;
    let fog=mix(c*light,air_color(),weather_fade(fade));
    return mix(fog,clear*light,weather_transmission(p));
}
fn horizon()->vec3f {
    let t=cam.key.w;
    let dusk=mix(cam.pal[8].rgb,cam.pal[9].rgb,smoothstep(0.,0.55,t));
    return mix(dusk,cam.pal[10].rgb,smoothstep(0.45,1.,t));
}
// Air under a roof: none, exponential, or between two distances from the eye.
fn room_haze(c:vec3f,p:vec3f)->vec3f {
    if cam.room_fog.w<0.5||cam.environment.z>0.5 {return c;}
    let d=distance(p,cam.eye_time.xyz);
    var thick=1.-exp(-cam.room_air.x*d);
    if cam.room_fog.w>1.5 {thick=clamp((d-cam.room_air.x)/(cam.room_air.y-cam.room_air.x),0.,1.);}
    return mix(c,cam.room_fog.rgb,thick);
}
// The share of the horizon's colour at a distance: pal[16] is near, far, strength
// and the curve (smooth, linear, exponential). pal[17].x is 1 when the distance
// is from the camera and 0 when it is along the ground from the player, .y is the
// share of night's tint, and .z and .w are how thick full fog and full cloud are.
fn distant(p:vec3f)->f32 {
    let h=cam.pal[16];
    var d=distance(p.xz,cam.player.xy);
    if cam.pal[17].x>0.5 {d=distance(p,cam.eye_time.xyz);}
    if h.w<0.5 {return smoothstep(h.x,h.y,d)*h.z;}
    let t=clamp((d-h.x)/(h.y-h.x),0.,1.);
    if h.w<1.5 {return t*h.z;}
    return (1.-exp(-3.*t))/(1.-exp(-3.))*h.z;
}
fn radiance(i:u32,v:vec3f)->vec3f{
    let w=v*v;
    return cam.probes[i].faces[select(1u,0u,v.x>=0.)].xyz*w.x+cam.probes[i].faces[select(3u,2u,v.y>=0.)].xyz*w.y+cam.probes[i].faces[select(5u,4u,v.z>=0.)].xyz*w.z;
}
// Probe walls constrain the influence volume and correct the reflected ray
// for the distance between the receiving surface and the capture centre.
fn probe_weight(i:u32, p:vec3f, fallback:f32)->f32 {
    let region=cam.captures[i].half_size;
    if region.w==0. {return fallback;}
    let d=abs(p-cam.probes[i].sphere.xyz)/region.xyz;
    return 1.-smoothstep(.85,1.,max(d.x,max(d.y,d.z)));
}
fn room_texel(i:u32, coord:vec2i)->vec3f {
    // Reflect the filter footprint across the folded octahedron's edges.
    var q=coord;
    if q.x<0 || q.x>11 { q=vec2i(clamp(q.x,0,11),11-q.y); }
    if q.y<0 || q.y>11 { q=vec2i(11-q.x,clamp(q.y,0,11)); }
    let j=u32(q.x+12*q.y);
    let bits=cam.captures[i].pixels[j/4u][j%4u];
    let rgb=vec3u(bits,bits>>8u,bits>>16u) & vec3u(255u);
    return vec3f(rgb)*(exp2(f32(bits>>24u)-32.)/255.);
}
fn reflection_sample(i:u32,p:vec3f,ray:vec3f)->vec3f {
    let region=cam.captures[i].half_size;
    if region.w==0. {return radiance(i,ray);}
    let offset=p-cam.probes[i].sphere.xyz;
    let s=select(vec3f(-1.),vec3f(1.),ray>=vec3f(0.));
    let d=(region.xyz-s*offset)/max(abs(ray),vec3f(1e-8));
    let hit=offset+ray*min(min(d.x,d.y),d.z);
    var uv=hit.xy/max(dot(abs(hit),vec3f(1.)),1e-8);
    if hit.z<0. {uv=(vec2f(1.)-abs(uv.yx))*select(vec2f(-1.),vec2f(1.),uv>=vec2f(0.));}
    let xy=uv*6.+vec2f(5.5);
    let ij=vec2i(floor(xy));
    let f=fract(xy);
    return mix(mix(room_texel(i,ij),room_texel(i,ij+vec2i(1,0)),f.x),
               mix(room_texel(i,ij+vec2i(0,1)),room_texel(i,ij+vec2i(1)),f.x),f.y);
}
fn coated(input:vec3f,p:vec3f,n:vec3f)->vec3f{
    if open_land || closed_room {return input;}
    if all(cam.coat.xyz==vec3f(0.)) && cam.mist.z+cam.mist.w+cam.storm.x==0. {return input;}
    let view=toward_eye(p);
    let noise=cloud_noise(p.xz*5.+p.y*2.3);
    let wear=cam.coat.z*smoothstep(.42,.78,noise);
    var c=input*(1.-wear*.68);
    let wet=cam.coat.x*smoothstep(-.1,.85,n.y+noise*.28);
    let glossy=pow(1.-clamp(dot(n,view),0.,1.),4.);
    c=mix(c,c*.65+cam.pal[8].rgb*(.07+glossy*.38),wet);
    if cam.storm.x>0. {
        let basin=cloud_noise(p.xz*.57)+.13*noise;
        let pool=(1.-smoothstep(.42,.59,basin+.54*(1.-cam.storm.x)))*smoothstep(.94,.998,n.y);
        c=mix(c,mix(c*.44,cam.pal[8].rgb,.15+.7*glossy),pool);
    }
    if cam.mist.z+cam.mist.w>0. {
        var total=0.;
        var bounce=vec3f(0.);
        var coverage=0.;
        let reflected=reflect(-view,n);
        for(var i=0u;i<8u;i++){
            let sphere=cam.probes[i].sphere;
            if sphere.w<=0. {continue;}
            let weight=probe_weight(i,p,1.-smoothstep(.1,1.,distance(p,sphere.xyz)/sphere.w));
            if weight<=0. {continue;}
            coverage=max(coverage,weight);
            bounce+=weight*cam.mist.z*input*radiance(i,n);
            if cam.mist.w>0. {
                bounce+=weight*cam.mist.w*(.035+glossy*.48+wet*.18)*reflection_sample(i,p,reflected);
            }
            total+=weight;
        }
        c+=bounce*(coverage/max(0.000001,total));
    }
    let snow=cam.coat.y*smoothstep(.24,.88,n.y+noise*.28)*smoothstep(-.8,.2,p.y-cam.coat.w+noise*.36);
    return mix(c,c*.24+vec3f(.64,.73,.82)*(.22+.78*max(dot(n,cam.key.xyz),0.)),snow);
}
// Intersect the segment from the observer to the surface, including the
// case where both endpoints are clear. Falloff at the edge is continuous.
// Compact active banks on the CPU. Clear scenes skip the loop entirely.
fn bank_transmission(p:vec3f)->f32 {
    if open_land || closed_room || cam.fog_banks[0].w<=0. {return 1.;}
    let origin=vec3f(cam.player.x,cam.fog_banks[1].w,cam.player.y);
    let delta=p-origin;
    var optical=0.;
    for (var i=0u; i<10u; i+=2u) {
        let bank=cam.fog_banks[i];
        if bank.w<=0. {break;}
        let scale=cam.fog_banks[i+1u].xyz;
        let a=(origin-bank.xyz)*scale;
        let d=delta*scale;
        let q=max(dot(d,d),0.0000001);
        let t=-dot(a,d)/q;
        let nearest=a+t*d;
        let h=1.-dot(nearest,nearest);
        if h<=0. {continue;}
        let half_span=sqrt(h/q);
        let lo=max(0.,t-half_span);
        let hi=min(1.,t+half_span);
        if lo>=hi {continue;}
        // Simpson integration of a smooth core and feathered outer shelf.
        let time=vec3f(lo,0.5*(lo+hi),hi)-vec3f(t);
        let thickness=vec3f(h)-q*time*time;
        let weight=smoothstep(vec3f(0.),vec3f(0.74),thickness);
        optical+=bank.w*(hi-lo)*dot(weight,vec3f(1.,4.,1.))/6.;
    }
    return exp(-optical*length(delta));
}

// How far a water surface has gone over into the distance, whatever its distance is: 0 for all but
// the open water beyond the loaded land.
var<private> water_gone:f32=0.;
fn haze(input:vec3f,p:vec3f)->vec3f{
    var c=mix(cam.pal[13].rgb,input,bank_transmission(p))+cam.storm.y*vec3f(.48,.62,1.)*select(1.,0.,inside_room(p));
    if !open_land && cam.mist.x>0. && !inside_room(p){
        let h=cam.eye_time.y-cam.mist.y;
        let end=p.y-cam.mist.y;
        let a=exp(clamp(-.45*h,-12.,4.));
        let b=exp(clamp(-.45*end,-12.,4.));
        let density=select(a,(a-b)/(.45*(end-h)),abs(end-h)>.001);
        c=mix(air_color(),c,exp(-cam.mist.x*distance(p,cam.eye_time.xyz)*max(0.,density)));
    }
    if !closed_room && open_ground() && cam.rock.z>0. {c=valley_mist(c,p);}
    if inside_room(p) {return room_haze(c,p);}
    if open_land || cam.outdoor.sky.x>0. {return zone_haze(c,p-cam.eye_time.xyz,false);}
    if cam.environment.z > 0.5 { return c*mix(vec3f(1.),vec3f(0.55,0.69,0.83),cam.key.w); }
    if cam.intensity.w<0. {
        // A thin bank of mist hugs the water. Keep the first few metres
        // clear, especially feet, deck edges, marks and small finds.
        let range=distance(p,cam.eye_time.xyz);
        let valley=(1.-smoothstep(.45,8.,p.y))*smoothstep(11.,94.,range);
        let mist=mix(c,cam.pal[13].rgb,valley*.13);
        // A projection to the horizontal skyline alone leaves cut-out roots
        // silhouetted against the roof. Blend the far branches into the
        // ceiling along the same view ray and bury each upper end in peat.
        let fog=distant(p);
        if p.y>17. {
            let sky=peat_canopy((p-cam.eye_time.xyz)/max(range,.001));
            let tip=smoothstep(71.,94.,p.y);
            let roof=mix(horizon(),sky,smoothstep(17.,37.,p.y));
            return mix(mist,roof,max(fog,tip));
        }
        return mix(mist,horizon(),fog);
    }
    return distance_haze(c,p);
}
fn distance_haze(c:vec3f,p:vec3f)->vec3f {
    if cam.environment.x>0.5 {return air(c,p,vec3f(0.008,0.025,0.048),max(smoothstep(24.,650.,distance(p.xz,cam.player.xy))*0.85,water_gone));}
    let tint=mix(vec3f(1.),cam.pal[12].rgb,smoothstep(0.,1.,cam.key.w)*cam.pal[17].y);
    var sky=horizon();
    if open_ground() {sky=far_air(p);}
    return air(c*tint,p,sky,max(distant(p),water_gone));
}
// What the open land's haze comes to: the horizon's colour near by, and further out the blue of the ranges
// behind it. Otherwise snowy fells at the world's edge stand as a white strip before blue mountains. PLACEHOLDER.
fn far_air(p:vec3f)->vec3f {
    let high=mix(cam.pal[6].rgb,cam.pal[7].rgb,cam.key.w);
    return mix(horizon(),mix(horizon()*.66,high*.76,.78),smoothstep(700.,4200.,distance(p,cam.eye_time.xyz)));
}
// A placement is either a scale along the model's own axes, a turn around up and a
// move, or three axes and a move. The first keeps the arithmetic it always had, with
// its own form for an even scale, so pictures made before these choices stay the same.
fn machine_seconds()->f32 {return cam.trail.w;}
fn fixed_point(p:vec3f,at:vec3f,size:vec3f,turn:vec3f,third:vec3f)->vec3f {
    if any(third!=vec3f(0.)) { return at+size*p.x+turn*p.y+third*p.z; }
    let c=cos(turn.x);let s=sin(turn.x);
    let even=at+vec3f(p.x*c-p.z*s,p.y,p.z*c+p.x*s)*size.x;
    let q=p*size;
    let stretched=at+vec3f(q.x*c-q.z*s,q.y,q.z*c+q.x*s);
    return select(stretched,even,size.x==size.y&&size.y==size.z);
}
fn model_point(p:vec3f,at:vec3f,size:vec3f,turn:vec3f,third:vec3f)->vec3f {
    if turn.z!=0. && all(third==vec3f(0.)) { return machine_vertex(u32(turn.z),p,vec3f(0.)).p; }
    return fixed_point(p,at,size,turn,third);
}
// One unit cube per occlusion query. Each vertex selects a box corner.
@vertex fn vs_box(@builtin(vertex_index) i:u32,@location(0) lo:vec3f,@location(1) hi:vec3f)
    -> @builtin(position) vec4f {
    let corners=array<u32,36>(
        0,1,3, 0,3,2, 4,6,7, 4,7,5,
        0,4,5, 0,5,1, 2,3,7, 2,7,6,
        0,2,6, 0,6,4, 1,5,7, 1,7,3);
    let mask=vec3u(corners[i]) & vec3u(1,2,4);
    return cam.vp*vec4f(select(lo,hi,mask!=vec3u(0)),1.);
}
@fragment fn fs_box()->@location(0) vec4f {return vec4f(0.);}

@vertex fn vs_prop(@location(13) own:vec2f,@location(10) tint:vec3f,@location(8) keep_mesh:f32,@location(0) p:vec3f,@location(1) color:vec3f,@location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,@location(6) third:vec3f)->Vertex {
    // Rule scatter reuses the plain instance stride. Its scale and quaternion
    // leave room for linear ground RGB and the reciprocal model height.
    if keep_mesh>=4. {
        let q=vec4f(size.yz,turn.xy);
        let pos=at+size.x*(p+2.*cross(q.xyz,cross(q.xyz,p)+q.w*p));
        let ground=vec3f(turn.z,third.xy);
        let root=1.-smoothstep(0.,.52,p.y*third.z);
        let albedo=mix(color*tint,ground,.78*root);
        return Vertex(cam.vp*vec4f(pos,1.),pos,albedo,keep_mesh-8.,own);
    }
    let pos=model_point(p,at,size,turn,third);
    return Vertex(cam.vp*vec4f(pos,1.),pos,color*tint,keep_mesh,machine_light(own,turn,third));
}
fn bayer4(px:vec2u)->f32 {
    let x=px.x&3u;
    let y=px.y&3u;
    let z=x^y;
    let k=((z&1u)<<3u)|((y&1u)<<2u)|(z&2u)|((y&2u)>>1u);
    return (f32(k)+0.5)*(1./16.);
}
fn building_cuts(clip:vec2f,p:vec3f){
    let depth=dot(p-cam.eye_time.xyz,cam.cut_view.xyz);
    var strength=0.;
    var px=vec2f(0.);
    var have_px=false;
    if cam.cut_win.w>0.&&depth<cam.cut_win.z&&p.y>cam.cut_floor.x {
        px=floor(clip)+0.5;
        have_px=true;
        let sd=(px-cam.cut_screen.xy)*cam.cut_screen.zw;
        let d2=dot(sd,sd);
        if d2<cam.cut_win.x*cam.cut_win.x {
            var fade=1.;
            let inner=cam.cut_win.x-cam.cut_win.y;
            if d2>inner*inner {fade=(cam.cut_win.x-sqrt(d2))/cam.cut_win.y;}
            strength=fade*cam.cut_win.w;
        }
    }
    if cam.cut_roof.w>0.&&p.y>cam.cut_roof.z&&depth<cam.cut_view.w {
        let rd=p.xz-cam.player.xy;
        let r2=dot(rd,rd);
        if r2<cam.cut_roof.x*cam.cut_roof.x {
            var fade=1.;
            let inner=cam.cut_roof.x-cam.cut_roof.y;
            if r2>inner*inner {fade=(cam.cut_roof.x-sqrt(r2))/cam.cut_roof.y;}
            strength=max(strength,fade*cam.cut_roof.w);
        }
    }
    if strength>0. {
        if !have_px {px=floor(clip)+0.5;}
        if bayer4(vec2u(px))<strength {discard;}
    }
}
fn detail_mask(clip:vec2f,level:f32){
    if level<= -8. {
        let interval=u32(-8.-level)&65535u;
        let threshold=bayer4(vec2u(clip))*255.;
        if threshold<f32(interval>>8u) || threshold>=f32(interval&255u) {discard;}
        return;
    }
    if level<0. {
        let far=level< -2.;
        let t=select(-1.,-3.,far)-level;
        if (bayer4(vec2u(clip))<t)!=far {discard;}
    }
}
// Project the character's upright centre segment onto the plane normal
// to this pixel's ray. Every wall layer on the ray gets the same soft rim.
fn character_cut(p:vec3f)->f32 {
    let eye=cam.eye_time.xyz;
    let body=cam.cutaway.xyz-eye;
    let len=length(body);
    let delta=p-eye;
    let along=dot(delta,body)/len;
    if along<=0.2 || along>=len-0.4 {return 0.;}

    let ray=normalize(delta);
    let centre=body-ray*dot(body,ray);
    let up=vec3f(0.,1.,0.)-ray*ray.y;
    // Looking straight down, the segment projects to a point.
    let h=clamp(-dot(centre,up)/max(dot(up,up),1e-8),-0.55,0.55);
    let radius=cam.cutaway.w;
    let rim=1.-smoothstep(radius-0.12,radius,length(centre+up*h));
    let ends=smoothstep(0.2,0.4,along)*smoothstep(0.4,0.55,len-along);
    return rim*ends*smoothstep(1.5,2.,len);
}
fn cutout(v:Vertex){
    if cam.storm.z>0. && v.p.y<cam.storm.w {discard;}
    // From a quarter up nothing is cut out of it; from a half up it takes no marks either.
    if v.keep_mesh>0.25 {return;}
    detail_mask(v.clip.xy,v.keep_mesh);
    if cam.environment.y>0. {
        let strength=cam.environment.y*character_cut(v.p);
        if bayer4(vec2u(v.clip.xy))<strength {discard;}
    }
    if cam.cut_win.w+cam.cut_roof.w>0. {building_cuts(v.clip.xy,v.p);}
}
@fragment fn fs_prop_fallback(v:Vertex){cutout(v);}
@fragment fn fs_whole_depth()->@location(0) vec4f {return vec4f(0.);}
@fragment fn fs_depth(v:Vertex)->@location(0) vec4f{
    cutout(v);
    return vec4f(0.);
}
// Batch::heat stores an explicit emission in the negative range of the dimming slot.
fn heated(slot:f32,original:vec3f)->vec3f {
    if slot>=0. {return original;}
    let rgb=unpack4x8unorm(u32(-1.-slot)).rgb;
    return 4.*rgb*rgb;
}
@fragment fn fs_prop(v:Vertex)->@location(0) vec4f{
    let n=normalize(cross(dpdy(v.p),dpdx(v.p)));
    let lit=shade_prop(v,n,heated(v.own.y,vec3f(0.)),true);
    cutout(v);
    return lit;
}
@fragment fn fs_visible(v:Vertex)->@location(0) vec4f{
    let result=shade_prop(v,normalize(cross(dpdy(v.p),dpdx(v.p))),heated(v.own.y,vec3f(0.)),true);
    detail_mask(v.clip.xy,v.keep_mesh);
    return result;
}
// Models with textured surfaces: the same passes with a texture coordinate.
// a: alpha cutoff, normal scale, roughness factor, metalness factor.
// b: occlusion strength, has normal map, has roughness map, unlit.
// c: the light the surface gives off, then the alpha of a see-through surface.
struct Look { a:vec4f, b:vec4f, c:vec4f, layers:vec4f, tint:vec4f, layer:vec4f, custom:vec4f, scroll:vec4f, optics:vec4f, vary:vec4f, mottle:vec4f, wash:array<vec4f,5>, relief:vec4f, life:vec4f }
@group(1) @binding(0) var paint_map:texture_2d<f32>;
@group(1) @binding(1) var paint_sampler:sampler;
@group(1) @binding(2) var<uniform> look:Look;
@group(1) @binding(3) var normal_map:texture_2d<f32>;
@group(1) @binding(4) var rough_map:texture_2d<f32>;
@group(1) @binding(5) var occlusion_map:texture_2d<f32>;
@group(1) @binding(6) var glow_map:texture_2d<f32>;
@group(1) @binding(7) var overlay_map:texture_2d<f32>;
@group(1) @binding(8) var unwrap_sampler:sampler;
// GL requires a single sampler per texture. Choose AO wrapping at bind time.
@group(1) @binding(9) var ao_sampler:sampler;
@group(1) @binding(10) var height_map:texture_2d<f32>;
// How far the pictures have come: the game's own offset, and the flow a material names for
// itself (look.life.xy, repeats a second). Paint.rs rounds the flow so that it closes with the clock.
fn moved()->vec2f { return look.scroll.xy+fract(look.life.xy*cam.eye_time.w); }
// How much of its glow a surface shows (look.life.z): 0 all of it, 1 what its placement
// leaves it (`Batch::dim`), 2 as much as it is day.
fn glow_share(dimmed:f32)->f32 {
    if dimmed<0. {return 0.;}
    if look.life.z==1. {return 1.-dimmed;}
    if look.life.z==2. {return 1.-cam.key.w;}
    return 1.;
}
struct Painted { @builtin(position) @invariant clip:vec4f, @location(0) p:vec3f, @location(1) color:vec3f, @location(2) uv:vec4f, @location(4) @interpolate(flat) keep_mesh:f32, @location(5) @interpolate(flat) tint:vec3f, @location(6) object:vec3f, @location(7) @interpolate(flat) own:vec2f }
// The same with the model's own normal, for rounded shading.
struct Rounded { @builtin(position) @invariant clip:vec4f, @location(0) p:vec3f, @location(1) color:vec3f, @location(2) uv:vec4f, @location(3) n:vec3f, @location(4) @interpolate(flat) keep_mesh:f32, @location(5) @interpolate(flat) tint:vec3f, @location(6) object:vec3f, @location(7) @interpolate(flat) own:vec2f }
// A direction across a placed model's surface follows the transform's cofactors,
// which keeps it square to the surface under any stretch or shear.
fn model_normal(n:vec3f,size:vec3f,turn:vec3f,third:vec3f)->vec3f {
    if any(third!=vec3f(0.)) { return cross(turn,third)*n.x+cross(third,size)*n.y+cross(size,turn)*n.z; }

    let c=cos(turn.x);let s=sin(turn.x);
    let q=n*size.yzx*size.zxy;
    return vec3f(q.x*c-q.z*s,q.y,q.z*c+q.x*s);
}
fn sway(pos:vec3f,at:vec3f,w:vec4f)->vec3f {
    if all(w.xyz==vec3f(0.)){return pos;}
    let speed=min(1.,length(cam.wind.xy));
    let dir=cam.wind.xy/max(.001,length(cam.wind.xy));
    let phase=cam.wind.z*1.04719755-dot(at.xz,dir)*.22;
    let gust=.45+.43*sin(phase)+.12*cos(2.*phase+.65);
    let force=(.22*speed+1.85*speed*speed*speed)*(.28+1.32*gust*gust);
    let local=pos-at;
    let leaf=6.283185*w.w+dot(local,vec3f(1.7,1.3,1.9));
    let bend=w.x*max(0.,local.y)*.145*(.48+.34*sin(phase*2.));
    let branch=w.y*min(.85,.065+.115*length(local))*(.58+.52*sin(phase*4.-1.47+leaf*.12));
    let flutter=w.z*.065*sin(phase*cam.foliage.w+leaf);
    var shift=dir*(bend+branch+flutter)*force;
    let delta=pos-cam.actor.xyz;
    if cam.actor.w>0. {
        shift+=cam.wind.w*(w.y+w.z)*delta.xz/max(.1,length(delta.xz))*(1.-smoothstep(0.,cam.actor.w,length(delta)));
    }
    return pos+vec3f(shift.x,flutter*force-.05*dot(shift,shift),shift.y);
}
@vertex fn vs_rounded(@location(13) own:vec2f,@location(10) tint:vec3f,@location(8) keep_mesh:f32,@location(0) p:vec3f,@location(1) color:vec3f,@location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,@location(6) third:vec3f,@location(9) weights:vec4f,@location(5) uv:vec4f,@location(7) n:vec3f)->Rounded {
    var q:MachineVertex;
    if turn.z!=0. && all(third==vec3f(0.)) { q=machine_vertex(u32(turn.z),p,n); }
    else { q=MachineVertex(fixed_point(p,at,size,turn,third),model_normal(n,size,turn,third)); }
    let pos=sway(q.p,at,weights);
    return Rounded(cam.vp*vec4f(pos,1.),pos,color*mix(vec3f(1.),cam.foliage.rgb,weights.z),uv,q.n,keep_mesh,tint,p,machine_light(own,turn,third));
}
// The model's normal on the side of the surface that is seen, or the face's own
// where the model gave none.
fn rounded(v:Rounded)->vec3f {
    let face=normalize(cross(dpdy(v.p),dpdx(v.p)));
    if dot(v.n,v.n)<1e-24 {return face;}
    let n=normalize(v.n);
    return select(n,-n,dot(n,face)<0.);
}
fn unrounded(v:Rounded)->Painted { return Painted(v.clip,v.p,v.color,v.uv,v.keep_mesh,v.tint,v.object,v.own); }
@vertex fn vs_painted(@location(13) own:vec2f,@location(10) tint:vec3f,@location(8) keep_mesh:f32,@location(0) p:vec3f,@location(1) color:vec3f,@location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,@location(6) third:vec3f,@location(9) weights:vec4f,@location(5) uv:vec4f)->Painted {
    let pos=sway(model_point(p,at,size,turn,third),at,weights);
    return Painted(cam.vp*vec4f(pos,1.),pos,color*mix(vec3f(1.),cam.foliage.rgb,weights.z),uv,keep_mesh,tint,p,machine_light(own,turn,third));
}
// A broken repeat, so a wall does not read as one picture tiled. look.vary:
// x how (0 not, 1 shifted, 2 courses slide), y the most turn in radians or
// the courses per picture,
// z slide step in pictures (0 any), w large patches per metre (0 none);
// look.mottle: x their tint, y their damp, z where a joint between courses
// runs, as a fraction of the picture from its top.
fn vary_hash(n:vec2f)->vec4f {
    let q=vec4f(dot(n,vec2f(127.1,311.7)),dot(n,vec2f(269.5,183.3)),dot(n,vec2f(419.2,371.9)),dot(n,vec2f(97.3,213.1)));
    return fract(sin(q)*43758.5453);
}
fn vary_noise(x:vec2f)->f32 {
    let i=floor(x);let f=fract(x);let u=f*f*(3.-2.*f);
    let a=vary_hash(i).x;let b=vary_hash(i+vec2f(1.,0.)).x;
    let c=vary_hash(i+vec2f(0.,1.)).x;let d=vary_hash(i+vec2f(1.,1.)).x;
    return mix(mix(a,b,u.x),mix(c,d,u.x),u.y);
}
fn turned(r:vec2f,v:vec2f)->vec2f {return vec2f(r.x*v.x-r.y*v.y,r.y*v.x+r.x*v.y);}
// Two places to take a picture's sample from, each with its turn as cosine
// and sine, mixed by w.
struct Taps {a:vec2f,b:vec2f,ra:vec2f,rb:vec2f,w:f32}
fn vary_taps(uv:vec2f)->Taps {
    if look.vary.x<1.5 {
        // Moved, and turned up to look.vary.y, by amounts that change over a
        // few repeats.
        let k=vary_noise(uv*.3)*5.;
        let i=floor(k);
        let ha=vary_hash(vec2f(i,7.));let hb=vary_hash(vec2f(i+1.,7.));
        let ta=(ha.z*2.-1.)*look.vary.y;let tb=(hb.z*2.-1.)*look.vary.y;
        let ra=vec2f(cos(ta),sin(ta));
        let rb=vec2f(cos(tb),sin(tb));
        return Taps(turned(ra,uv)+ha.xy,turned(rb,uv)+hb.xy,ra,rb,smoothstep(.3,.7,fract(k)));
    }
    // Each course slides along its length, by whole steps when asked.
    let course=floor((uv.y-look.mottle.z)*max(1.,look.vary.y));
    var slide=vary_hash(vec2f(course,13.)).x;
    if look.vary.z>0. {slide=floor(slide/look.vary.z)*look.vary.z;}
    let at=uv+vec2f(slide,0.);
    return Taps(at,at,vec2f(1.,0.),vec2f(1.,0.),0.);
}
fn vary_sample_grad(t:texture_2d<f32>,s:sampler,uv:vec2f,dx:vec2f,dy:vec2f)->vec4f {
    if closed_room || look.vary.x<.5 {return textureSampleGrad(t,s,uv,dx,dy);}
    let k=vary_taps(uv);
    let a=textureSampleGrad(t,s,k.a,turned(k.ra,dx),turned(k.ra,dy));
    if k.w<=0. {return a;}
    let b=textureSampleGrad(t,s,k.b,turned(k.rb,dx),turned(k.rb,dy));
    return mix(a,b,k.w);
}
fn vary_sample(t:texture_2d<f32>,s:sampler,uv:vec2f)->vec4f {
    let dx=dpdx(uv);let dy=dpdy(uv);
    if closed_room || look.vary.x<.5 {return textureSample(t,s,uv);}
    return vary_sample_grad(t,s,uv,dx,dy);
}
// A turned picture turns its normals with it: turn them back into the face's
// own frame. glTF stores +Y as up the image, against growing v.
fn unturned(r:vec2f,m:vec3f)->vec3f {
    let d=turned(vec2f(r.x,-r.y),vec2f(m.x,-m.y));
    return vec3f(d.x,-d.y,m.z);
}
fn vary_normal_grad(uv:vec2f,dx:vec2f,dy:vec2f)->vec3f {
    if closed_room || look.vary.x<.5 {return textureSampleGrad(normal_map,paint_sampler,uv,dx,dy).xyz*2.-1.;}
    let k=vary_taps(uv);
    let a=unturned(k.ra,textureSampleGrad(normal_map,paint_sampler,k.a,turned(k.ra,dx),turned(k.ra,dy)).xyz*2.-1.);
    if k.w<=0. {return a;}
    let b=unturned(k.rb,textureSampleGrad(normal_map,paint_sampler,k.b,turned(k.rb,dx),turned(k.rb,dy)).xyz*2.-1.);
    return mix(a,b,k.w);
}
fn vary_height_grad(uv:vec2f,dx:vec2f,dy:vec2f)->f32 {
    if closed_room || look.vary.x<.5 {return textureSampleGrad(height_map,paint_sampler,uv,dx,dy).r;}
    let k=vary_taps(uv);
    let a=textureSampleGrad(height_map,paint_sampler,k.a,turned(k.ra,dx),turned(k.ra,dy)).r;
    if k.w<=0. {return a;}
    let b=textureSampleGrad(height_map,paint_sampler,k.b,turned(k.rb,dx),turned(k.rb,dy)).r;
    return mix(a,b,k.w);
}
// Tangent frame from screen-space derivatives of position and UV, shared by
// normal mapping and UV-space parallax.
struct Frame { tu:vec3f, tv:vec3f, valid:bool }
fn uv_frame(face:vec3f,dp1:vec3f,dp2:vec3f,du1:vec2f,du2:vec2f)->Frame {
    let a=cross(dp2,face);let b=cross(face,dp1);
    let side=sign(dot(dp1,a));
    let along_u=(a*du1.x+b*du2.x)*side;
    let along_v=(a*du1.y+b*du2.y)*side;
    if dot(along_u,along_u)<1e-30||dot(along_v,along_v)<1e-30 {
        return Frame(vec3f(1.,0.,0.),vec3f(0.,1.,0.),false);
    }
    return Frame(normalize(along_u),normalize(along_v),true);
}
// Returns (bent normal.xyz, filtered normal length for Toksvig).
fn bent_frame(face:vec3f,fr:Frame,uv:vec2f,dx:vec2f,dy:vec2f)->vec4f {
    if !fr.valid {return vec4f(face,1.);}
    var m=vary_normal_grad(uv,dx,dy);
    var n_len=1.;
    if look.layers.w>0.5 {m.z=sqrt(max(0.,1.-dot(m.xy,m.xy)));}
    else {n_len=length(m);}
    return vec4f(normalize((fr.tu*m.x-fr.tv*m.y)*look.a.y+face*m.z),n_len);
}
// Parallax occlusion mapping: 5 steps head-on to 14 at grazing, with linear
// refine between the crossing steps. `view_uv` is (dot(view, T_u), dot(view, T_v)).
fn pom_march(uv:vec2f,dx:vec2f,dy:vec2f,view_uv:vec2f,vn:f32,depth_uv:f32)->vec2f {
    let graz=smoothstep(0.05,0.25,vn);
    if graz<=0. {return uv;}
    let steps=floor(mix(14.,5.,vn)+0.5);
    let layer_step=1./steps;
    let max_shift=-view_uv*(depth_uv*graz/max(vn,0.25));
    let delta_uv=max_shift*layer_step;
    var cur_uv=uv;
    var prev_uv=uv;
    var cur_layer=0.;
    var cur_h=1.-vary_height_grad(cur_uv,dx,dy);
    var prev_depth=cur_h;
    for(var i=0;i<14;i++){
        if cur_layer>=cur_h || f32(i)>=steps {break;}
        prev_uv=cur_uv;
        prev_depth=cur_h-cur_layer;
        cur_uv+=delta_uv;
        cur_layer+=layer_step;
        cur_h=1.-vary_height_grad(cur_uv,dx,dy);
    }
    let after=cur_h-cur_layer;
    let denom=prev_depth-after;
    let w=select(0.,clamp(-after/denom,0.,1.),denom>1e-6 && after<0.);
    return mix(cur_uv,prev_uv,w);
}
fn patch_noise(p:vec3f)->f32 {
    let i=floor(p);let f=fract(p);let u=f*f*(3.-2.*f);
    let x00=mix(patch_hash(i),patch_hash(i+vec3f(1.,0.,0.)),u.x);
    let x10=mix(patch_hash(i+vec3f(0.,1.,0.)),patch_hash(i+vec3f(1.,1.,0.)),u.x);
    let x01=mix(patch_hash(i+vec3f(0.,0.,1.)),patch_hash(i+vec3f(1.,0.,1.)),u.x);
    let x11=mix(patch_hash(i+vec3f(0.,1.,1.)),patch_hash(i+vec3f(1.,1.,1.)),u.x);
    return mix(mix(x00,x10,u.y),mix(x01,x11,u.y),u.z);
}
fn patch_hash(i:vec3f)->f32 {return fract(sin(dot(i,vec3f(127.1,311.7,74.7)))*43758.5453);}
// Large patches in world space: how much lighter or darker, and how damp.
fn patches(p:vec3f)->vec2f {
    if closed_room || look.vary.w<=0. {return vec2f(1.,0.);}
    let q=p*look.vary.w;
    // Value noise keeps near its middle: stretch it to reach both ends.
    let n=smoothstep(.25,.75,.65*patch_noise(q)+.35*patch_noise(q*2.7+vec3f(5.2,1.3,8.1)));
    var wet=0.;
    if look.mottle.y!=0. {wet=patch_noise(q*1.3+vec3f(19.,7.,3.));}
    return vec2f(1.+look.mottle.x*(2.*n-1.),look.mottle.y*smoothstep(.45,.65,wet));
}
// Coats over a surface. look.wash[0]: x which coat has a picture (0 none,
// else 1 or 2), y its repeats per metre. Then two vectors a coat: its foot
// and top in metres, up and noise; its tint and damp. The second texture
// coordinates hold each vertex's height above the floor below and depth
// below the roof above.
fn coat_cover(k:u32,p:vec3f,n:vec3f,hd:vec2f)->f32 {
    let m=look.wash[1u+2u*k];
    // Feet and streaks are on walls, not floors and ceilings.
    let side=1.-smoothstep(.5,.8,abs(n.y));
    let seed=vec3f(f32(k)*17.,3.,11.);
    var c=0.;
    if side>0. && m.x>0. && hd.x<m.x*(1.+.25*(.2+abs(m.w))) {
        let wobble=(patch_noise(p*1.9+seed)-.5)*(.2+m.w)*m.x*.5;
        c=max(c,(1.-smoothstep(m.x*.7,m.x,hd.x+wobble))*side);
    }
    if side>0. && m.y>0. && hd.y<1.75*m.y {
        // How far each streak runs down changes along the wall.
        let s=.7*patch_noise(vec3f(p.x*1.4,p.y*.12,p.z*1.4)+seed)+.3*patch_noise(vec3f(p.x*4.,p.y*.3,p.z*4.)+seed.yzx);
        let reach=m.y*(.25+1.5*s);
        c=max(c,(1.-smoothstep(reach*.3,reach,hd.y))*side);
    }
    if m.z>0. {c=max(c,m.z*smoothstep(.55,.85,n.y));}
    if c>0. && m.w>0. {c*=1.-m.w*smoothstep(.45,.75,patch_noise(p*4.1+seed.zxy));}
    return c;
}
fn coat_picture(p:vec3f,n:vec3f)->vec3f {
    let k=look.wash[0].y;let w=world_weights(n);
    return (textureSample(overlay_map,unwrap_sampler,p.zy*k)*w.x+textureSample(overlay_map,unwrap_sampler,p.xz*k)*w.y
        +textureSample(overlay_map,unwrap_sampler,p.xy*k)*w.z).rgb;
}
// A surface laid by world position rather than by its coordinates, for rock
// with no grain to follow: three samples on the planes square to X, Y and Z,
// mixed by how far the normal faces each. look.mottle.w holds repeats per
// metre; 0 keeps the coordinates.
fn world_weights(n:vec3f)->vec3f {
    let w=n*n*n*n;
    return w/max(w.x+w.y+w.z,1e-6);
}
fn world_sample_grad(
    t:texture_2d<f32>,s:sampler,w:vec3f,
    ux:vec2f,dxx:vec2f,dyx:vec2f,
    uy:vec2f,dxy:vec2f,dyy:vec2f,
    uz:vec2f,dxz:vec2f,dyz:vec2f,
)->vec4f {
    var sum=vec4f(0.);
    if w.x>0.001 {sum+=vary_sample_grad(t,s,ux,dxx,dyx)*w.x;}
    if w.y>0.001 {sum+=vary_sample_grad(t,s,uy,dxy,dyy)*w.y;}
    if w.z>0.001 {sum+=vary_sample_grad(t,s,uz,dxz,dyz)*w.z;}
    return sum;
}
// The normal tilted by the normal map on each plane, along that plane's own
// axes, returning (normal.xyz, weighted filtered normal length for Toksvig).
// glTF stores +Y as up the image, against growing v.
fn world_bent_grad(
    n:vec3f,w:vec3f,scale:f32,
    ux:vec2f,dxx:vec2f,dyx:vec2f,
    uy:vec2f,dxy:vec2f,dyy:vec2f,
    uz:vec2f,dxz:vec2f,dyz:vec2f,
)->vec4f {
    var tilt=vec3f(0.);
    var n_len=0.;
    if w.x>0.001 {
        let mx=vary_normal_grad(ux,dxx,dyx);
        tilt+=w.x*vec3f(0.,-mx.y,mx.x);
        n_len+=w.x*select(length(mx),1.,look.layers.w>0.5);
    }
    if w.y>0.001 {
        let my=vary_normal_grad(uy,dxy,dyy);
        tilt+=w.y*vec3f(my.x,0.,-my.y);
        n_len+=w.y*select(length(my),1.,look.layers.w>0.5);
    }
    if w.z>0.001 {
        let mz=vary_normal_grad(uz,dxz,dyz);
        tilt+=w.z*vec3f(mz.x,-mz.y,0.);
        n_len+=w.z*select(length(mz),1.,look.layers.w>0.5);
    }
    return vec4f(normalize(n+(tilt-n*dot(tilt,n))*scale),n_len);
}
// Samples and derivatives all happen here, before any discard. A surface that
// gives off light adds it after the light that falls on it, and the air between
// dims it as it dims everything else.
fn game_albedo(rgb:vec3f,uv:vec2f,p:vec3f,time:f32,params:vec4f)->vec3f {
    return rgb; // GAME_ALBEDO
}
// GW_BEGIN
const GW_COUNT=0;
struct GwLayer {spec:vec4f,trans:vec4f}
struct GwSurface {layer:GwLayer,base:vec3f,metal:f32,rough:f32,n:vec3f,glow:vec3f,alpha:f32,ao:f32}
fn gw_eval(v:Painted,face:vec3f)->GwSurface {return GwSurface();}
fn gw_vertex_layer(v:Painted,face:vec3f)->GwSurface {return GwSurface();}
fn gw_optics(src:vec3f,m:GwSurface,v:vec3f,l:vec3f,t:vec3f)->vec3f{return src;}
// GW_END
fn has_graph()->bool{return look.scroll.z>0. && look.scroll.z<=f32(GW_COUNT);}
// `rare` is a constant at every entry point, so the compiler drops the unused
// arms. Without it a surface has no water, coats, brushed metal, glass or
// graph, and no decal reaches the model. Keep the list in step with
// Surface::rare in paint.rs. The picture is the same either way.
fn shade_painted(v:Painted,face:vec3f,paint:vec3f,rare:bool)->vec4f {
    return painted_layer(v,face,paint,rare,false);
}
fn painted_layer(v:Painted,face:vec3f,paint:vec3f,rare:bool,blended:bool)->vec4f {
    body_light=v.own.x;
    // One call of shade_lit on purpose. Shader compilers copy a function in at
    // every call, and this one brings all lighting with it.
    let graph=rare && has_graph();
    var g=GwSurface();
    var base=paint;
    var glow=vec3f(0.);
    if graph {
        g=gw_eval(v,face);
        if blended && g.alpha<=0. {discard;}
        base=g.base;
        glow=g.glow;
    } else if dot(look.c.rgb,look.c.rgb)!=0. && cam.environment.w<=0.5 {
        glow=look.c.rgb*glow_share(v.own.y)*textureSample(glow_map,paint_sampler,v.uv.xy+moved()).rgb;
    }
    let lit=shade_lit(v,face,base,glow,g,rare);
    if !graph {return lit;}
    let view=toward_eye(v.p);
    var back=vec3f(0.);
    if g.layer.trans.w>0.{back=environment_ray(v.p,refract(-view,g.n,1./max(1.,g.layer.spec.w)));}
    return vec4f(gw_optics(lit.rgb,g,view,cam.key.xyz,back),saturate(g.alpha));
}
// The open sheet uses builtin_ripple_normal_png twice. Its waves average
// about five cycles per repeat, with total squared slope about .009 per
// layer. As a pixel covers more of them, carry their lost tilt into the
// GGX width (roughness to the fourth) instead of leaving a sharp mirror.
struct RippleFilter { keep:f32, rough:f32 }
fn ripple_filter(dx:vec2f,dy:vec2f)->RippleFilter {
    let rough=clamp(look.wash[3].y,.01,.5);
    if look.wash[0].x<=.5 {return RippleFilter(1.,rough);}
    let k=5.*6.2831853*look.wash[0].w;
    let keep=exp(-k*k*(dot(dx,dx)+dot(dy,dy))/48.);
    let tilt=.65*look.wash[1].w;
    let variance=.018*tilt*tilt*(1.-keep*keep);
    // Even a resolved ripple moves under a stationary eye.
    let width=max(.10,rough);
    return RippleFilter(keep,sqrt(sqrt(width*width*width*width+variance)));
}
// One moment of the water at a place: the ripples' tilt, what drifts on it, two noises
// for foam and the streaks of a fast flow.
struct WaterFilm { tilt:vec2f, albedo:vec3f, noise:vec2f, streak:f32 }
fn water_film(p:vec2f,flow:vec2f,t:f32,own:bool,shore:f32)->WaterFilm {
    let k=max(look.wash[0].w,0.001);
    let ripples=look.wash[1].w;
    let speed=length(flow);
    let still=1.-smoothstep(0.,0.15,speed);
    let drift=still*select(1.,.5,own);
    let drift_a=flow+vec2f(0.06,0.035)*drift;
    let drift_b=flow*0.72+vec2f(-flow.y,flow.x)*0.18+vec2f(-0.045,0.055)*drift;
    let uv_a=(p-drift_a*t)*k;
    let rot_b=vec2f(0.8,0.6);
    let uv_b=turned(rot_b,(p-drift_b*t)*(k*1.31))+vec2f(0.37,0.71);
    let na=textureSample(normal_map,paint_sampler,uv_a).xy*2.-1.;
    let nb=textureSample(normal_map,paint_sampler,uv_b).xy*2.-1.;
    var paint=vec3f(0.);
    // A still pool takes its bed from the original surface coordinates.
    if own || any(look.wash[1].xy!=vec2f(0.)) {
        let paint_a=textureSample(paint_map,paint_sampler,uv_a).rgb;
        let paint_b=textureSample(paint_map,paint_sampler,uv_b).rgb;
        paint=(paint_a+paint_b)*.5;
    }
    let nb_w=turned(vec2f(rot_b.x,-rot_b.y),vec2f(nb.x,-nb.y));
    let foam_p=p-drift_a*t;
    var streak=0.;
    if speed>0.15 && look.wash[2].a>0. {
        let dir=flow/speed;
        let fast=smoothstep(0.15,1.0,speed);
        if own {
            // The course bends, so draw the noise out along it on the spot.
            let q=foam_p*vec2f(5.5);
            let on=dir*3.1;
            let s=cloud_noise(q-1.5*on)+cloud_noise(q-0.5*on)+cloud_noise(q+0.5*on)+cloud_noise(q+1.5*on);
            streak=fast*smoothstep(0.56,0.74,s*0.25);
        } else {
            let perp=vec2f(-dir.y,dir.x);
            let along=dot(p,dir)-speed*t;
            let across=dot(p,perp);
            let warp=(cloud_noise(vec2f(across*3.0,along*1.1))-0.5)*0.35;
            let s1=cloud_noise(vec2f((across+warp)*9.5,along*1.2));
            let s2=cloud_noise(vec2f((across-warp)*19.0+3.7,along*2.6-t*0.7));
            streak=fast*smoothstep(0.60,0.86,s1*0.55+s2*0.45);
        }
    }
    // Outside the widest possible band, shore_line is identically zero.
    var noise=vec2f(0.);
    if look.wash[2].a>0. && shore<(0.26+min(speed,1.5)*0.12)*1.3 {
        noise=vec2f(cloud_noise(foam_p*7.5),cloud_noise(foam_p*18.5+vec2f(4.1,7.3)-drift_b*t*1.6));
    }
    return WaterFilm((vec2f(na.x,-na.y)+nb_w)*0.65*ripples,paint,noise,streak);
}
// Seconds after which a flow that differs from place to place starts again from
// where it is, so that it never winds up. A tenth of the water clock's round.
const FLOW_ROUND = 6.2831853;
// Swift water, by the flow its vertices bring: a tide that runs strongly over the deep, and a river that
// breaks. The water is drawn along at `DRIFT` at most. What its flow has over `WILD` is white water.
const DRIFT = 3.2;
const WILD = 3.3;
fn swift_drift(flow:vec2f)->vec2f {return flow*min(1.,DRIFT/max(length(flow),.001));}
// Long streaks along the flow, at one moment of its round.
fn swift_streaks(q:vec2f,on:vec2f)->f32 {
    let a=cloud_noise(q*1.9-2.*on)+cloud_noise(q*1.9-on)+cloud_noise(q*1.9)+cloud_noise(q*1.9+on)+cloud_noise(q*1.9+2.*on);
    let b=cloud_noise(q*4.7-1.5*on+9.)+cloud_noise(q*4.7-.5*on+9.)+cloud_noise(q*4.7+.5*on+9.)+cloud_noise(q*4.7+1.5*on+9.);
    return smoothstep(.55,.70,a*.2)*.75+smoothstep(.60,.76,b*.25)*.45;
}
// Small whirls in a strong tide. Each wanders in a square of its own, fills and is gone again.
// x: its foam, yz: the way its hollow leans.
fn swift_whirls(p:vec2f,t:f32)->vec3f {
    let q=p/17.;
    let cell=floor(q);
    let seed=cloud_hash(cell+5.1);
    let life=max(sin(t*(.10+.07*seed)+seed*40.),0.);
    if life<=0. {return vec3f(0.);}
    let round=t*(.05+.04*seed)+seed*17.;
    let wide=1.3+1.7*cloud_hash(cell-3.7);
    let d=(q-cell-.5-.22*vec2f(sin(round),cos(round*1.3+seed*9.)))*17.;
    let far=length(d);
    if far>wide*1.6 {return vec3f(0.);}
    let m=far/wide;
    let turn=select(-1.,1.,seed>.3);
    // Arms that wind inwards and go round faster in the middle.
    let arms=.5+.5*sin(2.*atan2(d.y,d.x)*turn+7.*log(m+.12)+t*1.7);
    let rim=1.-smoothstep(.7,1.6,m);
    let foam=life*rim*smoothstep(.55,.95,arms)*(.35+.4*smoothstep(.0,.35,m));
    let bowl=life*rim*.55*smoothstep(0.,.4,m)/max(far,.05);
    return vec3f(foam,d*bowl+vec2f(-d.y,d.x)*turn*bowl*.5*(arms-.5));
}
// x: foam, y: how strongly it runs over the deep, zw: how its top leans.
fn swift_water(p:vec2f,flow:vec2f,t:f32,depth:f32,shore:f32)->vec4f {
    let speed=length(flow);
    if speed<.35 {return vec4f(0.);}
    let strong=smoothstep(.35,1.3,speed);
    let wild=smoothstep(WILD,WILD+1.5,speed);
    let quick=smoothstep(1.8,3.,speed);
    let on=flow/speed;
    let drift=swift_drift(flow);
    let a=fract(t/FLOW_ROUND);
    let b=fract(a+.5);
    let w=abs(2.*a-1.);
    let qa=p-drift*(a-.5)*FLOW_ROUND;
    let qb=p-drift*(b-.5)*FLOW_ROUND+vec2f(3.7,8.3);
    let streaks=mix(swift_streaks(qa,on),swift_streaks(qb,on),w);
    let torn=mix(cloud_noise(qa*3.1),cloud_noise(qb*3.1),w);
    let fine=mix(cloud_noise(qa*8.3+4.),cloud_noise(qb*8.3+4.),w);
    let boil=.5*cloud_noise(p*2.3+vec2f(.3,-.2)*cam.weather.w)+.5*fine;
    // White water: solid where it breaks, and shreds round that.
    let broken=wild*smoothstep(.62-.45*wild,.80-.35*wild,.55*torn+.45*boil);
    // Foam drifts down along both banks.
    let bank=quick*(1.-smoothstep(.15,1.5,shore-.8*torn))*smoothstep(.36,.62,.6*torn+.4*fine);
    var foam=max(broken*.95,max(bank*.75,streaks*mix(.20,.55,quick)*strong));
    let deep=smoothstep(1.5,4.,depth)*(1.-quick)*strong;
    var lean=(vec2f(torn,fine)-.5)*(.18*strong+.35*wild)-on*(streaks-.3)*.10*strong;
    if deep>0. {
        let whirl=swift_whirls(p,cam.weather.w)*deep;
        foam=max(foam,whirl.x);
        lean+=whirl.yz;
    }
    return vec4f(foam,max(deep,.45*quick),lean);
}
// Water surface parameters when look.wash[0].z > 0.5, feeding into the
// shared material_light path so the 64-light loop is never duplicated.
struct WaterPrep { albedo:vec3f, n:vec3f, rough:f32, amount:f32, env:vec3f }
fn water_prep(v:Painted,face:vec3f,image:vec3f,mottle:vec2f,fr:Frame,dx:vec2f,dy:vec2f,ripples:RippleFilter)->WaterPrep {
    // wash[0].x: the vertices bring the flow, and wash[1].xy is where the water is
    // laid out from. Otherwise wash[1].xy is the flow of the whole surface.
    let own=look.wash[0].x>0.5;
    // Over 10 m from the bank such water says how far it is gone, 20 for all of it.
    if own {water_gone=saturate((v.uv.w-10.)*.1);}
    let said=select(look.wash[1].xy,v.uv.xy,own);
    let flow=select(said,swift_drift(said),own);
    let p=select(v.p.xz,v.p.xz+look.wash[1].xy,own);
    let clarity=max(look.wash[1].z,0.001);
    let deep=look.wash[2].rgb;
    let foam_k=look.wash[2].a;
    let refl_k=look.wash[3].x;
    let rough=ripples.rough;
    let t=cam.eye_time.w;
    let speed=length(flow);
    let still=1.-smoothstep(0.,0.15,speed);
    var film:WaterFilm;
    if own {
        // Two rounds half a round apart. Each is seen least where it starts again.
        let a=fract(t/FLOW_ROUND);
        let b=fract(a+0.5);
        let w=smoothstep(0.,1.,abs(2.*a-1.));
        let fa=water_film(p,flow,(a-0.5)*FLOW_ROUND,true,v.uv.w);
        let fb=water_film(p,flow,(b-0.5)*FLOW_ROUND,true,v.uv.w);
        // Two that differ flatten each other, two alike do not.
        let keep=mix(1./sqrt(w*w+(1.-w)*(1.-w)),1.,still);
        film=WaterFilm(mix(fa.tilt,fb.tilt,w)*keep,mix(fa.albedo,fb.albedo,w),mix(fa.noise,fb.noise,w),mix(fa.streak,fb.streak,w));
    } else {
        film=water_film(p,flow,t,false,v.uv.w);
    }
    if face.y<=0.5 {
        let side_n=bent_frame(face,fr,v.uv.xy+moved(),dx,dy).xyz;
        let side_albedo=mix(v.color*image*mottle.x*look.tint.rgb,look.layer.rgb,look.layer.w)*v.tint;
        return WaterPrep(side_albedo,side_n,0.25,1.,vec3f(0.));
    }
    let depth=v.uv.z;
    let shore=v.uv.w;
    var swift=vec4f(0.);
    // A wave that stands in the current leans as its sheet does.
    if own {
        swift=swift_water(p,said,t,depth,shore);
        swift=vec4f(swift.xy,swift.zw*ripples.keep+.7*face.xz/face.y*step(.35,length(said)));
    }
    let tilt=film.tilt*ripples.keep*(1.+.8*swift.y)+swift.zw+drip_slope(v.p,cam.drops);
    let n=normalize(vec3f(tilt.x,1.,tilt.y));
    // With a flow of its own the first coordinates carry no picture. Still water
    // has them alike everywhere, and some drivers then sample no number at all.
    var under=film.albedo;
    if !own {under=mix(image,film.albedo,1.-still);}
    let bed=v.color*under*mottle.x;
    // Deep, absorbing water returns very little diffuse lamp light. Keep the
    // shallow bed, foam and surface glints separate from that attenuation.
    let dark=1.-smoothstep(0.02,0.12,max(deep.r,max(deep.g,deep.b)));
    let absorption=select(1.,mix(1.,0.045,dark),inside_room(v.p));
    var water_col=mix(deep*absorption,bed,exp(-depth/clarity));
    water_col=mix(water_col*look.tint.rgb,look.layer.rgb,look.layer.w)*v.tint*(1.-.55*swift.y);
    let f_n1=film.noise.x;
    let f_n2=film.noise.y;
    let f_noise=f_n1*0.55+f_n2*0.45;
    let band=(0.26+min(speed,1.5)*0.12)*(0.4+0.9*f_n1);
    let shore_line=1.-smoothstep(0.01,max(0.04,band),shore);
    let shore_foam=shore_line*smoothstep(0.38,0.76,f_noise+0.32*(1.-smoothstep(0.,0.10,shore)));
    let churn=impact_foam(v.p,flow,t);
    let foam_mask=max(max(churn,swift.x),clamp((shore_foam+film.streak*0.52)*foam_k,0.,1.));
    let foam_col=vec3f(0.68,0.66,0.58);
    let view=toward_eye(v.p);
    let ndv=clamp(dot(n,view),0.,1.);
    let fresnel=(0.04+0.96*pow(1.-ndv,5.))*refl_k*(1.-foam_mask);
    let diffuse=mix(water_col*(1.-fresnel*0.65),foam_col,foam_mask);
    let reflected=reflect(-view,n);
    let env_col=select(
        mix(horizon(),cam.pal[15].rgb,smoothstep(0.,0.6,reflected.y)),
        // The lens already traces the room. Use its dark background for
        // misses rather than treating ambient irradiance as a luminous sky.
        cam.room_back.rgb*0.35,
        inside_room(v.p),
    );
    let rough_eff=clamp(mix(rough+.10*swift.y,0.85,foam_mask),0.01,1.0);
    let amount=refl_k*(1.-foam_mask);
    return WaterPrep(diffuse,n,rough_eff,amount,env_col*fresnel);
}
fn shade_lit(v:Painted,face:vec3f,paint:vec3f,emissive:vec3f,g:GwSurface,rare:bool)->vec4f {
    let base_uv=v.uv.xy+moved();
    let dp1=dpdx(v.p);let dp2=dpdy(v.p);
    let du1=dpdx(base_uv);let du2=dpdy(base_uv);
    let du1_ao=dpdx(v.uv.zw);let du2_ao=dpdy(v.uv.zw);
    let is_water=rare && look.wash[0].z>0.5;
    let graph=rare && has_graph();
    let use_world=look.mottle.w>0.;
    let use_relief=!closed_room && !use_world && look.relief.y>0.;
    let relief_s=look.relief.z;
    let use_world_detail=use_world || use_relief;
    let k_world=select(look.relief.y,look.mottle.w,use_world);
    let w_tri=world_weights(face);
    let dx_x=dp1.zy*k_world;let dy_x=dp2.zy*k_world;
    let dx_y=dp1.xz*k_world;let dy_y=dp2.xz*k_world;
    let dx_z=dp1.xy*k_world;let dy_z=dp2.xy*k_world;
    var wx_uv=v.p.zy*k_world;
    var wy_uv=v.p.xz*k_world;
    var wz_uv=v.p.xy*k_world;
    var uv_eff=base_uv;
    var uv_shifted=false;
    let fr=uv_frame(face,dp1,dp2,du1,du2);
    // Parallax occlusion mapping: fades to 0 between 8 and 12 m from the eye;
    // disabled on water or when cam.intensity.w >= 0.5.
    if !closed_room && !is_water && cam.intensity.w<0.5 && look.relief.x>0. {
        let eye_dist=distance(cam.eye_time.xyz,v.p);
        let dist_fade=1.-smoothstep(6.,10.,eye_dist);
        if dist_fade>0. {
            let view=toward_eye(v.p);
            let vn=clamp(dot(view,face),0.,1.);
            if use_world_detail {
                // Offset only the dominant projection; leave the blend band unshifted.
                let w_dom=max(w_tri.x,max(w_tri.y,w_tri.z));
                let dom_fade=smoothstep(0.6,0.9,w_dom);
                let eff_depth=look.relief.x*dist_fade*dom_fade;
                if eff_depth>1e-6 {
                    if w_tri.x>=w_tri.y && w_tri.x>=w_tri.z {
                        wx_uv=pom_march(wx_uv,dx_x,dy_x,vec2f(view.z,view.y),vn,eff_depth);
                    } else if w_tri.y>=w_tri.z {
                        wy_uv=pom_march(wy_uv,dx_y,dy_y,vec2f(view.x,view.z),vn,eff_depth);
                    } else {
                        wz_uv=pom_march(wz_uv,dx_z,dy_z,vec2f(view.x,view.y),vn,eff_depth);
                    }
                }
            } else if fr.valid {
                let eff_depth=look.relief.x*dist_fade;
                if eff_depth>1e-6 {
                    uv_eff=pom_march(base_uv,du1,du2,vec2f(dot(view,fr.tu),dot(view,fr.tv)),vn,eff_depth);
                    uv_shifted=true;
                }
            }
        }
    }
    var image=paint;
    if use_world {image=world_sample_grad(paint_map,paint_sampler,w_tri,wx_uv,dx_x,dy_x,wy_uv,dx_y,dy_y,wz_uv,dx_z,dy_z).rgb;}
    else if !use_relief && (uv_shifted || (!closed_room && look.vary.x>.5)) {image=vary_sample_grad(paint_map,paint_sampler,uv_eff,du1,du2).rgb;}
    var mottle=vec2f(1.,0.);
    if !use_relief {mottle=patches(v.p);}
    var albedo=v.color*image*mottle.x*(1.-.5*mottle.y);
    var coat_wet=0.;
    let coats=look.wash[1].xyz+look.wash[3].xyz;
    if rare && !is_water && coats.x+coats.y+coats.z>0. {
        var picture=vec3f(1.);
        if look.wash[0].x>.5 {picture=coat_picture(v.p,face);}
        for (var k=0u;k<2u;k++) {
            let c=coat_cover(k,v.p,face,v.uv.zw);
            let t=look.wash[2u+2u*k];
            var colour=albedo*t.rgb;
            if abs(look.wash[0].x-f32(k+1u))<.5 {colour=v.color*picture*t.rgb;}
            albedo=mix(albedo,colour,c);
            coat_wet=max(coat_wet,c*t.a);
        }
        albedo*=1.-.4*coat_wet;
    }
    if look.layers.x>0.5 {
        // The sRGB sampler decodes neutral 188 to linear 0.5. The exporter
        // already compensated the vertex colour headroom in this multiplier.
        albedo=clamp(albedo*2.*textureSample(overlay_map,unwrap_sampler,v.uv.zw).rgb,vec3f(0.),vec3f(1.));
    }
    albedo=game_albedo(mix(albedo*look.tint.rgb,look.layer.rgb,look.layer.w),base_uv,v.p,cam.eye_time.w,look.custom)*v.tint;
    if !closed_room && cam.rock.w>0. && look.mottle.w>.5 {
        let mineral=rock_material(v.p,face,albedo);
        albedo=mineral.rgb;
        coat_wet=max(coat_wet,mineral.w);
    }
    var glow=heated(v.own.y,emissive*v.tint+albedo*look.tint.w);
    if look.b.w>0.5 {
        if cam.environment.w>0.5 {return vec4f(albedo,1.);}
        return vec4f(haze(albedo+glow,v.p),1.);
    }
    // Base colour alone shades exactly as an untextured model does. In a closed room the light
    // below comes to the same, and one copy of the lamps is enough.
    if !closed_room && !is_water && !graph && look.b.x+look.b.y+look.b.z==0. && all(look.optics.xyz==vec3f(0.)) {return shade_prop(Vertex(v.clip,v.p,albedo,v.keep_mesh,v.own),face,glow,rare);}
    var marks=clear_marks();
    if rare && cam.stamp_count.x>0. && v.keep_mesh<.5 {marks=stamps(v.p,face,false,false);}
    albedo=albedo*marks.factor+marks.bias;
    var n=face;
    var n_len=1.;
    var open_sky=1.;
    var roughness=1.;
    var metalness=0.;
    var amount=select(marks.orm.w,1.,graph || look.b.z>0.5 || look.optics.y!=0.);
    if is_water {
        let wp=water_prep(v,face,image,mottle,fr,du1,du2,ripple_filter(dp1.xz,dp2.xz));
        albedo=wp.albedo*marks.factor+marks.bias;
        n=wp.n;
        roughness=wp.rough;
        amount=wp.amount;
        glow=emissive*v.tint+albedo*look.tint.w+wp.env;
    } else {
        if look.b.y>0.5 {
            if use_world_detail {
                let n_scale=select(look.a.y,look.a.y*relief_s,use_relief);
                let bn=world_bent_grad(face,w_tri,n_scale,wx_uv,dx_x,dy_x,wy_uv,dx_y,dy_y,wz_uv,dx_z,dy_z);
                n=bn.xyz;
                n_len=select(bn.w,mix(1.,bn.w,relief_s),use_relief);
            } else {
                let bn=bent_frame(face,fr,uv_eff,du1,du2);
                n=bn.xyz;
                n_len=bn.w;
            }
        }
        if look.b.x>0. && look.layers.z<0.5 {
            var ao=1.;
            if use_world_detail {ao=world_sample_grad(occlusion_map,ao_sampler,w_tri,wx_uv,dx_x,dy_x,wy_uv,dx_y,dy_y,wz_uv,dx_z,dy_z).r;}
            else if look.layers.y>0.5 {ao=textureSampleGrad(occlusion_map,ao_sampler,v.uv.zw,du1_ao,du2_ao).r;}
            else {ao=vary_sample_grad(occlusion_map,ao_sampler,uv_eff,du1,du2).r;}
            let ao_str=select(look.b.x,look.b.x*relief_s,use_relief);
            open_sky=mix(1.,ao,ao_str);
        }
        if look.b.z>0.5 {
            var m=vec4f(0.);
            if use_world_detail {m=world_sample_grad(rough_map,paint_sampler,w_tri,wx_uv,dx_x,dy_x,wy_uv,dx_y,dy_y,wz_uv,dx_z,dy_z);}
            else {m=vary_sample_grad(rough_map,paint_sampler,uv_eff,du1,du2);}
            if look.layers.x>0.5 && !use_relief {open_sky*=m.r;}
            let surf_r=clamp(m.g*look.a.z,0.06,1.);
            let surf_m=clamp(m.b*look.a.w,0.,1.);
            if use_relief {
                roughness=mix(clamp(look.relief.w,0.06,1.),surf_r,relief_s);
                metalness=surf_m*relief_s;
                amount=max(marks.orm.w,relief_s);
            } else {
                roughness=surf_r;
                metalness=surf_m;
            }
        }
        if look.b.z<0.5 && look.optics.y!=0. {roughness=clamp(look.a.z,.06,1.);}
        // Damp patches gloss over.
        roughness=mix(roughness,.3,mottle.y);
        roughness=mix(roughness,.22,coat_wet);
        if look.b.y>0.5 {roughness=toksvig_roughness(roughness,n_len);}
        if graph {
            open_sky*=saturate(g.ao);
            let source_rough=roughness;
            let source_metal=metalness;
            roughness=clamp(g.rough,.06,1.);
            metalness=saturate(g.metal);
            if look.scroll.w>0.5 && look.b.z>0.5 {
                roughness=clamp(mix(source_rough,g.rough,.28),.06,1.);
                metalness=max(source_metal,metalness);
            }
            if dot(g.n,g.n)>1e-10{n=normalize(select(g.n,n+g.n-face,look.scroll.w>0.5));}
        }
    }
    let channels=mark_orm(vec3f(open_sky,roughness,metalness),marks);
    let normal=mark_normal(n,marks);
    var tangent=vec4f(0.);
    if rare && look.optics.y!=0. {
        let axis=dpdx(v.p)*dpdy(v.uv.y)-dpdy(v.p)*dpdx(v.uv.y);
        let t=axis-normal*dot(axis,normal);
        if dot(t,t)>1e-18 {tangent=vec4f(normalize(t),look.optics.y);}
    }
    let base=material_light(v.p,normal,albedo,glow+marks.emission,channels,amount,tangent,look.optics.x,cross(dp2,dp1));
    if !rare || look.optics.z<=0. || cam.environment.w>0.5 {return base;}
    let ray=-toward_eye(v.p);
    let outward=select(normal,-normal,dot(ray,normal)>0.);
    let eta=1./look.optics.w;
    let ratio=(1.-eta)/(1.+eta);
    let fresnel=ratio*ratio+(1.-ratio*ratio)*pow(clamp(1.+dot(ray,outward),0.,1.),5.);
    let transmitted=environment_ray(v.p,refract(ray,outward,eta))*albedo;
    let reflected=environment_ray(v.p,reflect(ray,outward));
    let glass=haze(mix(transmitted,reflected,fresnel)+glow+marks.emission,v.p);
    return vec4f(mix(base.rgb,glass,look.optics.z),1.);
}
// Resolve a refracted or reflected ray against the local irradiance field.
// The transparent pass still composites the actual view through the pane.
fn environment_ray(p:vec3f,ray:vec3f)->vec3f {
    let sky=mix(horizon(),cam.pal[15].rgb,smoothstep(0.,.85,ray.y));
    let background=mix(cam.pal[5].rgb,sky,smoothstep(-.65,.05,ray.y));
    var c=vec3f(0.);
    var total=0.;
    for(var i=0u;i<8u;i++) {
        let sphere=cam.probes[i].sphere;
        if sphere.w>0. {
            let weight=probe_weight(i,p,1.-smoothstep(0.,sphere.w,distance(sphere.xyz,p)));
            if weight>0. {c+=weight*reflection_sample(i,p,ray);}
            total+=weight;
        }
    }
    return mix(background,c/max(total,.00001),min(1.,total));
}
// GGX normal distribution with UV-aligned axes of equal geometric mean.
fn brushed(n:vec3f,p:vec3f,t:vec4f,rough:f32,f0:vec3f,facing:f32)->vec3f{
    let view=toward_eye(p);
    let sum=view+cam.key.xyz;
    if dot(sum,sum)<1e-8 {return vec3f(0.);}
    let h=normalize(sum);
    let aspect=sqrt(1.-.9*abs(t.w));
    let width=select(aspect,1./aspect,t.w>0.);
    let axes=rough*rough*vec2f(width,1./width);
    let uv=vec2f(dot(t.xyz,h),dot(cross(n,t.xyz),h))/axes;
    let denom=dot(uv,uv)+pow(max(0.,dot(n,h)),2.);
    let k=(rough+1.)*(rough+1.)*.125;
    let seen=.25/((facing*(1.-k)+k)*(max(dot(n,view),.001)*(1.-k)+k));
    let fresnel=f0+(1.-f0)*pow(1.-clamp(dot(h,view),0.,1.),5.);
    return fresnel*min(8.,seen/max(axes.x*axes.y*denom*denom,1e-8));
}
fn material_light(p:vec3f,n:vec3f,albedo:vec3f,glow:vec3f,channels:vec3f,amount:f32,tangent:vec4f,scatter:f32,triangle:vec3f)->vec4f{
    if cam.environment.w>0.5 { return vec4f(albedo,1.); }
    let open_sky=channels.x;
    var diffuse=albedo;
    var orm=vec4f(0.);
    var mirror=vec3f(0.);
    var glint=vec3f(0.);
    let facing=max(dot(n,cam.key.xyz),0.);
    if amount>0. {
        let rough=max(.01,channels.y);
        let metal=channels.z;
        let f0=mix(vec3f(0.04),albedo,metal);
        diffuse=albedo*(1.-metal);
        orm=vec4f(f0*amount,rough);
        if !no_sun() {
            glint=amount*specular(n,p,cam.key.xyz,facing,rough,f0);
            if tangent.w!=0. {glint=amount*brushed(n,p,tangent,rough,f0,facing);}
        }
        // Ambient fallback outside the local probe.
        mirror=f0*metal;
    }
    let lamps=local_response(p,n,diffuse,orm,open_sky);
    if no_sun() {
        let around=cam.room.rgb*open_sky;
        return vec4f(haze(diffuse*around+lamps+mirror*around+glow,p),1.);
    }
    let daylight=daylight_at(p);
    let reach=sun_on(p,triangle)*daylight.z;
    let sunlight=cam.pal[1].rgb*reach*micro_shadow(n,cam.key.xyz,open_sky);
    let sun=sunlight*facing;
    let wrap=max(0.,(dot(n,cam.key.xyz)+.5)/1.5);
    let back=max(0.,-dot(n,cam.key.xyz));
    let scattered=sunlight*mix(facing,wrap+.4*back*back,scatter);
    let tint=model_tint(p);
    if inside_room(p) {
        let around=cam.room.rgb*open_sky;
        let beam=sun*cam.room_back.w;
        return vec4f(haze(diffuse*(around+scattered*cam.room_back.w)+lamps+mirror*around+glint*beam+glow,p),1.);
    }
    let ambient=fill_light(cam.pal[4].rgb,cam.pal[5].rgb,n)*open_sky*daylight.w
               +ground_fill(p,n)*open_sky;
    let stand=standing(p,n,reach);
    let open=diffuse*open_share(diffuse);
    let lit=open*tint*(ambient*(1.+stand.more)+scattered)+stand.edge*(.04+open)
        +lamps+tint*(mirror*ambient+glint*sun);
    return vec4f(haze(coated(lit,p,n)+glow,p),1.);
}
fn model_tint(p:vec3f)->vec3f {
    if cam.environment.x<=.5 {return vec3f(1.);}
    return vec3f(.39,.50,.71)*select(1.,.18,distance(p.xz,cam.player.xy)>35.);
}

// An opaque graph over a white surface. Only the graph's colour and PBR
// factors vary. Keep object-space shading per pixel (even across a long
// blade), and the same two-sided normals, local lights and sun as material_light.
// The depth pass has already applied all camera cuts. Runs with a fade or
// decals and scenes with extra lighting go through the general program.
fn layer_light(v:Painted,n:vec3f)->vec4f {
    let triangle=cross(dpdy(v.p),dpdx(v.p));
    let g=gw_vertex_layer(v,n);
    let base=v.color*g.base*v.tint;
    if cam.environment.w>.5 {return vec4f(base,1.);}
    let metal=saturate(g.metal);
    let diffuse=base*(1.-metal);
    let rough=clamp(g.rough,.06,1.);
    let f0=mix(vec3f(.04),base,metal);
    let lamps=lamp_response(v.p,n,diffuse,vec4f(f0,rough),1.,false);
    let facing=dot(n,cam.key.xyz);
    var beam=vec3f(0.);
    if facing>0. && !no_sun() {
        let sun=cam.pal[1].rgb*(sun_on(v.p,triangle)*facing);
        beam=sun*(diffuse+specular(n,v.p,cam.key.xyz,facing,rough,f0));
    }
    let glow=heated(v.own.y,vec3f(0.));
    let reflected=diffuse+f0*metal;
    if inside_room(v.p) {
        return vec4f(room_haze(reflected*cam.room.rgb+beam*cam.room_back.w+lamps+glow,v.p),1.);
    }
    let ambient=fill_light(cam.pal[4].rgb,cam.pal[5].rgb,n);
    let lit=model_tint(v.p)*(reflected*ambient+beam)+lamps+glow+cam.storm.y*vec3f(.48,.62,1.);
    if cam.environment.z>.5 {return vec4f(lit*mix(vec3f(1.),vec3f(.55,.69,.83),cam.key.w),1.);}
    return vec4f(distance_haze(lit,v.p),1.);
}
@fragment fn fs_painted_layer(v:Painted)->@location(0) vec4f {
    return layer_light(v,normalize(cross(dpdy(v.p),dpdx(v.p))));
}
@fragment fn fs_rounded_layer(v:Rounded)->@location(0) vec4f {
    return layer_light(unrounded(v),rounded(v));
}
// Leaves are flat cards, some of them metres long. One that turns its edge to the eye
// shows its whole picture squeezed into a streak, so it thins out before that. Its
// shadow stays. PLACEHOLDER: from which angle on. Call it before any discard.
fn edge_on(p:vec3f)->f32 {
    if look.a.x<=0. {return 1.;}
    let face=cross(dpdy(p),dpdx(p));
    return smoothstep(.13,.36,abs(dot(face,toward_eye(p)))/max(length(face),1e-12));
}
fn painted_cutout(v:Painted){
    if look.a.x>0. {
        let card=edge_on(v.p);
        if has_graph(){
            if gw_eval(v,normalize(cross(dpdy(v.p),dpdx(v.p)))).alpha<look.a.x{discard;}
        }else if textureSample(paint_map,paint_sampler,v.uv.xy+moved()).a<look.a.x {discard;}
        if card<=bayer4(vec2u(v.clip.xy)) {discard;}
    }
    cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
}
@fragment fn fs_painted_fallback(v:Painted){painted_cutout(v);}
@fragment fn fs_painted_depth(v:Painted)->@location(0) vec4f{
    painted_cutout(v);
    return vec4f(0.);
}
// How much of a pixel a cut-out surface keeps: the cut crosses it as wide as one
// pixel. Call it before any discard, for the derivative.
fn kept(alpha:f32)->f32 {
    return saturate((alpha-look.a.x)/max(fwidth(alpha),1e-4)+.5);
}
struct Kept {@location(0) none:vec4f, @builtin(sample_mask) samples:u32}
// The depth of a cut-out surface, with four samples a pixel. The colour pass
// draws only where the depth agrees, so it needs no cut of its own. Written as a
// mask and not as alpha to coverage: not every scene format has an alpha.
@fragment fn fs_painted_depth_soft(v:Painted)->Kept{
    var alpha=1.;
    if has_graph(){
        alpha=gw_eval(v,normalize(cross(dpdy(v.p),dpdx(v.p)))).alpha;
    }else{
        alpha=textureSample(paint_map,paint_sampler,v.uv.xy+moved()).a;
    }
    let count=u32(kept(alpha)*4.+.5);
    if count==0u || edge_on(v.p)<=bayer4(vec2u(v.clip.xy)) {discard;}
    cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
    // The first two of the four stand opposite each other.
    var masks=array<u32,5>(0u,1u,9u,11u,15u);
    return Kept(vec4f(0.),masks[count]);
}
@fragment fn fs_painted(v:Painted)->@location(0) vec4f{
    let texel=textureSample(paint_map,paint_sampler,v.uv.xy+moved());
    let lit=shade_painted(v,normalize(cross(dpdy(v.p),dpdx(v.p))),texel.rgb,true);
    let card=edge_on(v.p);
    if select(texel.a,lit.a,has_graph())<look.a.x || card<=bayer4(vec2u(v.clip.xy)) {discard;}
    cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
    return lit;
}
// World projection and broken repeats take their colour at the final
// coordinates in shade_lit. Only cutouts need the original alpha.
fn visible_paint(uv:vec2f)->vec3f {
    if look.mottle.w>0. || (look.relief.y<=0. && look.vary.x>.5) {return vec3f(1.);}
    return textureSample(paint_map,paint_sampler,uv+moved()).rgb;
}
// The depth pass already cut the holes.
@fragment fn fs_painted_visible(v:Painted)->@location(0) vec4f{
    let paint=visible_paint(v.uv.xy);
    let result=shade_painted(v,normalize(cross(dpdy(v.p),dpdx(v.p))),paint,true);
    detail_mask(v.clip.xy,v.keep_mesh);
    return result;
}
@fragment fn fs_rounded(v:Rounded)->@location(0) vec4f{
    let texel=textureSample(paint_map,paint_sampler,v.uv.xy+moved());
    let lit=shade_painted(unrounded(v),rounded(v),texel.rgb,true);
    let card=edge_on(v.p);
    if select(texel.a,lit.a,has_graph())<look.a.x || card<=bayer4(vec2u(v.clip.xy)) {discard;}
    cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
    return lit;
}
@fragment fn fs_rounded_visible(v:Rounded)->@location(0) vec4f{
    let paint=visible_paint(v.uv.xy);
    let result=shade_painted(unrounded(v),rounded(v),paint,true);
    detail_mask(v.clip.xy,v.keep_mesh);
    return result;
}
// The same two passes for surfaces that use none of the rare features.
@fragment fn fs_painted_lean(v:Painted)->@location(0) vec4f{
    let paint=visible_paint(v.uv.xy);
    let result=shade_painted(v,normalize(cross(dpdy(v.p),dpdx(v.p))),paint,false);
    detail_mask(v.clip.xy,v.keep_mesh);
    return result;
}
@fragment fn fs_rounded_lean(v:Rounded)->@location(0) vec4f{
    let paint=visible_paint(v.uv.xy);
    let result=shade_painted(unrounded(v),rounded(v),paint,false);
    detail_mask(v.clip.xy,v.keep_mesh);
    return result;
}
// The depth test rejects fragments behind solids. Resolve cutaways and
// empty texels before spending light and shadow work on a blended layer.
fn blended_surface(v:Painted,n:vec3f)->vec4f{
    var texel=vec4f(1.);
    if !has_graph() {texel=textureSample(paint_map,paint_sampler,v.uv.xy+moved());}
    let alpha=texel.a*look.c.a;
    if alpha==0. {discard;}
    cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
    let lit=painted_layer(v,n,texel.rgb,true,true);
    return vec4f(lit.rgb,alpha*lit.a);
}
@fragment fn fs_painted_blend(v:Painted)->@location(0) vec4f{
    return blended_surface(v,normalize(cross(dpdy(v.p),dpdx(v.p))));
}
@fragment fn fs_rounded_blend(v:Rounded)->@location(0) vec4f{
    return blended_surface(unrounded(v),rounded(v));
}
struct Shade { @builtin(position) clip:vec4f, @location(0) uv:vec2f, @location(1) pos:vec3f, @location(2) object:vec3f }
@vertex fn vs_painted_sun(@location(0) p:vec3f,@location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,@location(6) third:vec3f,@location(9) weights:vec4f,@location(5) uv:vec4f)->Shade {
    let pos=sway(model_point(p,at,size,turn,third),at,weights);
    return Shade(cam.sun*vec4f(pos,1.),uv.xy,pos,p);
}
// The same casters seen from a shadow-casting light, one cube face at a time.
@vertex fn vs_lamp(@location(0) p:vec3f,@location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,@location(6) third:vec3f)->@builtin(position) vec4f {
    return face*vec4f(model_point(p,at,size,turn,third),1.);
}
@vertex fn vs_painted_lamp(@location(0) p:vec3f,@location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,@location(6) third:vec3f,@location(9) weights:vec4f,@location(5) uv:vec4f)->Shade {
    let pos=sway(model_point(p,at,size,turn,third),at,weights);
    return Shade(face*vec4f(pos,1.),uv.xy,pos,p);
}
@fragment fn fs_painted_sun(v:Shade) {
    if has_graph() {
        if look.a.x>0. {
            let q=Painted(v.clip,v.pos,vec3f(1.),vec4f(v.uv,0.,0.),1.,vec3f(1.),v.object,vec2f(0.));
            if gw_eval(q,normalize(cross(dpdy(v.pos),dpdx(v.pos)))).alpha<look.a.x{discard;}
        }
    }else if textureSample(paint_map,paint_sampler,v.uv+moved()).a<look.a.x {discard;}
}
fn shade_prop(v:Vertex,face:vec3f,glow:vec3f,rare:bool)->vec4f{
    body_light=v.own.x;
    if cam.environment.w>0.5 { return vec4f(v.color,1.); }
    var marks=clear_marks();
    if rare && cam.stamp_count.x>0. && v.keep_mesh<.5 {marks=stamps(v.p,face,false,false);}
    let base=v.color*marks.factor+marks.bias;
    let n=mark_normal(face,marks);
    let triangle=cross(dpdy(v.p),dpdx(v.p));
    if marks.orm.w>0. {
        let channels=mark_orm(vec3f(1.,1.,0.),marks);
        return material_light(v.p,n,base,glow+marks.emission,channels,marks.orm.w,vec4f(0.),0.,triangle);
    }
    var light=cam.room.rgb;
    if !no_sun() {
        let daylight=daylight_at(v.p);
        let fill=fill_light(cam.pal[4].rgb,cam.pal[5].rgb,n)*daylight.w+ground_fill(v.p,n);
        let reach=sun_on(v.p,triangle)*daylight.z;
        let lit=fill+cam.pal[1].rgb*reach*max(dot(n,cam.key.xyz),0.);
        let stand=standing(v.p,n,reach);
        light=(lit+fill*stand.more+stand.edge*(1.+.04/max(base,vec3f(.02))))*open_share(base);
        if cam.environment.x>0.5 {
            light=vec3f(0.39,0.50,0.71)*lit;
            if distance(v.p.xz,cam.player.xy)>35. { light*=0.18; }
        }
        if inside_room(v.p) {light=cam.room.rgb+(lit-fill)*cam.room_back.w;}
    }
    let shaded=haze(coated(base*(light+local_light(v.p,n)),v.p,n)+glow+marks.emission,v.p);
    return vec4f(shaded,1.);
}
@vertex fn vs_sky(@builtin(vertex_index) id:u32)->Vertex{
    let xy=vec2f(f32((id<<1u)&2u),f32(id&2u))*2.-1.;
    return Vertex(vec4f(xy,0.,1.),vec3f(xy,0.),vec3f(0.),0.,vec2f(0.));
}
fn cloud_hash(p:vec2f)->f32 {
    let q=fract(vec3f(p.xyx)*vec3f(0.1031,0.103,0.0973));
    let r=q+dot(q,q.yzx+33.33);
    return fract((r.x+r.y)*r.z);
}
fn cloud_noise(p:vec2f)->f32 {
    let a=floor(p);
    let t=smoothstep(vec2f(0.),vec2f(1.),fract(p));
    return mix(mix(cloud_hash(a),cloud_hash(a+vec2f(1.,0.)),t.x),
               mix(cloud_hash(a+vec2f(0.,1.)),cloud_hash(a+1.),t.x),t.y);
}
fn cloudy(c:vec3f,uv:vec2f,pitch:f32)->vec3f{
    if cam.weather.x+cam.weather.y==0. {return c;}
    let yaw=cam.player.z;
    let f=cos(pitch)-uv.y*0.6*sin(pitch);
    let y=uv.y*0.6*cos(pitch)+sin(pitch);
    let plane=mat2x2f(vec2f(cos(yaw),sin(yaw)),vec2f(sin(yaw),-cos(yaw)))*vec2f(uv.x*0.96,f);
    let p=plane*(2.5/max(y,0.08))+cam.eye_time.xz*0.002;
    let noise=cloud_noise(p)*0.6+cloud_noise(p*2.6)*0.28+cloud_noise(p*6.)*0.12;
    let threshold=1.-cam.weather.x;
    let cloud=smoothstep(threshold-0.18,threshold+0.2,noise)*min(1.,cam.weather.x*4.);
    let shade=air_color()*(1.18-0.47*noise)+cam.storm.y*vec3f(.54,.69,1.);
    let color=mix(c,shade,cloud);
    return mix(color,air_color(),clamp(cam.weather.y*0.6+(1.-smoothstep(0.,0.33,y))*min(1.,cam.weather.x*2.+cam.weather.y*3.),0.,1.));
}
// A low, broken canopy under the roots, seen by diffuse light from one
// side. Project on the ceiling so lacunae move with a walker's parallax.
fn peat_sky(uv:vec2f)->vec3f {
    // Derive the ray from the actual walk projection. Its first two
    // rows carry right and up scaled by the field of view.
    let vp=transpose(cam.vp);
    let x=vp[0].xyz;
    let y=vp[1].xyz;
    let sight=normalize(vp[3].xyz+x*(uv.x/max(dot(x,x),.0001))+y*(uv.y/max(dot(y,y),.0001)));
    return peat_canopy(sight);
}
fn peat_canopy(sight:vec3f)->vec3f {
    let h=max(.0,sight.y);
    let gap=max(.16,(95.-cam.eye_time.y)*.01);
    let roof=sight.xz*(gap/max(h,.09))+cam.eye_time.xz*.01;
    let axis=vec2f(dot(roof,vec2f(.83,-.55)),dot(roof,vec2f(.55,.83)));
    let clock=cam.wind.z*.014;
    let warp=cloud_noise(axis*1.2);
    let drift=axis*vec2f(1.45,3.4)+vec2f(-clock,clock*.28)+warp*.62;
    let veil=.57*cloud_noise(drift)+.29*cloud_noise(drift*2.54)+.14*cloud_noise(drift*6.);
    let opening=smoothstep(.43,.78,veil);
    let glow=pow(clamp(dot(sight,cam.key.xyz)*.5+.5,0.,1.),7.);
    let shadow=cam.pal[6].rgb*(.73+.77*warp);
    let daylight=clamp(cam.pal[6].g/.061,.17,1.);
    let light=mix(vec3f(.128,.233,.268),vec3f(.54,.486,.38),glow)*daylight;
    let edge=1.-smoothstep(.0,.14,abs(veil-.61));
    let cloud=mix(shadow,light,opening)+edge*glow*vec3f(.092,.068,.032);
    // A walker in dense haar can no longer see bright gaps overhead.
    let roof_light=smoothstep(8.,76.,cam.pal[16].y);
    return mix(horizon(),cloud,smoothstep(.04,.57,h)*(.041+.959*roof_light));
}
@fragment fn fs_sky(v:Vertex)->@location(0) vec4f{
    if cam.room.w>0.5 && cam.bounds.x==0. { return vec4f(cam.room_back.rgb,1.); }
    if cam.outdoor.sky.x>0. {
        let ray=sky_ray(v.p.xy);
        return vec4f(zone_haze(zone_sky(ray),ray*cam.outdoor.sky.y,true),1.);
    }
    if cam.environment.z>0.5 { return vec4f(0.006,0.018,0.025,1.); }
    let pitch=cam.player.w+2.;
    if cam.intensity.w<0. {return vec4f(peat_sky(v.p.xy),1.);}
    let y=max(0.,v.p.y*0.6*cos(pitch)+sin(pitch));
    var top=mix(cam.pal[6].rgb,cam.pal[7].rgb,cam.key.w);
    // A dusk colour overhead takes the horizon's path: day, dusk, night.
    if cam.pal[11].w>0.5 {top=mix(mix(cam.pal[6].rgb,cam.pal[11].rgb,smoothstep(0.,0.55,cam.key.w)),cam.pal[7].rgb,smoothstep(0.45,1.,cam.key.w));}
    let base_sky=mix(horizon(),top,sqrt(y));
    var sky=base_sky;
    if cam.solar.w>0. {
        let screen=vec2f(v.p.x*.96,cos(pitch)-v.p.y*.6*sin(pitch));
        let yaw=cam.player.z;
        let h=mat2x2f(vec2f(cos(yaw),sin(yaw)),vec2f(sin(yaw),-cos(yaw)))*screen;
        let sight=normalize(vec3f(h.x,v.p.y*.6*cos(pitch)+sin(pitch),h.y));
        let gap=distance(sight,cam.solar.xyz);
        let glow=vec3f(1.,.63,.28)*exp(-gap*6.)*.55+vec3f(6.,4.,2.)*(1.-smoothstep(.012,.017,gap));
        let delta=(sight-cam.lunar.xyz)/.022;
        let lunar_normal=delta-cam.lunar.xyz*sqrt(max(0.,1.-dot(delta,delta)));
        let phase=max(0.,dot(lunar_normal,cam.solar.xyz));
        let disc=(1.-smoothstep(.88,1.,length(delta)))*vec3f(.78,.86,1.)*phase;
        let rayleigh=vec3f(.033,.061,.113)*(1.+pow(abs(dot(sight,cam.solar.xyz)),2.));
        sky+=(glow+disc+rayleigh*(1.-cam.key.w))*smoothstep(-.02,.02,sight.y);
    }
    sky+=cam.storm.y*vec3f(.54,.69,1.);
    if cam.environment.x>0.5 || cam.key.w>0.6 {
        let ray=normalize(vec3f(v.p.x*0.96,v.p.y*0.6*cos(pitch)+sin(pitch),cos(pitch)-v.p.y*0.6*sin(pitch)));
        let lon=atan2(ray.x,ray.z)+cam.player.z;
        let grid=vec2f(lon,asin(ray.y))*100.;
        let seed=fract(sin(dot(floor(grid),vec2f(37.17,91.79)))*42451.7);
        let star=smoothstep(0.966,1.,seed)*(1.-smoothstep(0.01,0.22,length(fract(grid)-0.5)));
        // The northern lights drift. Whole tenths of the clock: it goes round after 20 pi seconds.
        let drift=cam.eye_time.w*0.1;
        let fold=sin(lon*6.+sin(lon*11.+drift)*0.9+drift)*0.047;
        let light=exp(-abs(ray.y-0.23-fold)*10.)*(0.5+0.25*sin(lon*25.-2.*drift)+0.15*sin(lon*66.+3.*drift));
        let dusk=mix(vec3f(0.024,0.071,0.112),vec3f(0.002,0.004,0.02),smoothstep(-0.18,0.55,ray.y));
        if cam.environment.x<0.5 {return vec4f(cloudy(sky+vec3f(star*smoothstep(0.6,1.,cam.key.w)*smoothstep(0.,0.3,y)),v.p.xy,pitch),1.);}
        if cam.night_sky.w>=0. {
            let gradient=mix(cam.pal[10].rgb,cam.pal[7].rgb,smoothstep(-.18,.55,ray.y));
            let night=gradient+(sky-base_sky)+light*cam.night_sky.rgb+vec3f(star*cam.night_sky.w);
            return vec4f(cloudy(night,v.p.xy,pitch),1.);
        }
        return vec4f(cloudy(dusk+(sky-base_sky)+light*vec3f(0.016,0.18,0.13)+vec3f(star),v.p.xy,pitch),1.);
    }

    return vec4f(cloudy(sky,v.p.xy,pitch),1.);
}

@vertex fn vs_receiver_mask(@location(0) p:vec2f)->@builtin(position) vec4f {
    return vec4f(p,0.,1.);
}
@vertex fn vs_sun(@location(0) p:vec3f,@location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,@location(6) third:vec3f)->@builtin(position) vec4f {
    return cam.sun*vec4f(model_point(p,at,size,turn,third),1.);
}

struct Billboard {
    @builtin(position) clip:vec4f,
    @location(0) uv:vec2f,
    @location(1) color:vec4f,
}
@vertex fn vs_particle(@builtin(vertex_index) i:u32, @location(0) sphere:vec4f, @location(1) tint:vec4f)->Billboard {
    let corners=array<vec2f,6>(
        vec2f(-1.,-1.),vec2f(1.,-1.),vec2f(1.,1.),
        vec2f(-1.,-1.),vec2f(1.,1.),vec2f(-1.,1.));
    let uv=corners[i];
    let axes=transpose(cam.vp);
    let half_size=vec2f(length(axes[0].xyz),length(axes[1].xyz))*sphere.w;
    let center=cam.vp*vec4f(sphere.xyz,1.);
    if sphere.w<0. {
        if inside_room(sphere.xyz) {return Billboard(vec4f(2.,2.,2.,1.),uv,tint);}
        let velocity=cam.vp*vec4f(cam.trail.xyz,0.);
        let projected=(velocity.xy-center.xy*velocity.w/max(center.w,0.01))/vec2f(length(axes[0].xyz),length(axes[1].xyz));
        let dir=select(vec2f(0.,1.),projected/max(length(projected),0.0001),length(projected)>0.0001);
        let offset=-half_size*(vec2f(dir.y,-dir.x)*uv.x+dir*uv.y);
        return Billboard(center+velocity*uv.y+vec4f(offset,0.,0.),uv,tint);
    }
    return Billboard(center+vec4f(uv*half_size,0.,0.),uv,tint);
}
@fragment fn fs_particle(v:Billboard)->@location(0) vec4f {
    let r2=dot(v.uv,v.uv);
    let glow=0.34*pow(max(0.,1.-r2),3.)+0.66*(1.-smoothstep(0.01,0.15,r2));
    return vec4f(v.color.rgb,v.color.a*glow);
}

// Offline inspection. Reproject a single physical pixel into a 1x1 target.
@group(0) @binding(5) var<uniform> probe_pixel:vec4f;
struct ProbeVertex {
    @builtin(position) clip:vec4f,
    @location(0) world:vec3f,
    @location(1) @interpolate(flat) id:u32,
    @location(2) @interpolate(flat) keep_mesh:f32,
}
fn probe_vertex(p:vec3f,id:u32,keep_mesh:f32)->ProbeVertex {
    let clip=cam.vp*vec4f(p,1.);
    let xy=(clip.xy-clip.w*probe_pixel.xy)*probe_pixel.zw;
    return ProbeVertex(vec4f(xy,clip.zw),p,id,keep_mesh);
}
@vertex fn vs_probe_model(@location(8) keep_mesh:f32,@location(0) p:vec3f,@location(2) at:vec3f,@location(3) size:vec3f,@location(4) turn:vec3f,@location(6) third:vec3f,
    @builtin(instance_index) id:u32)->ProbeVertex {
    return probe_vertex(model_point(p,at,size,turn,third),id+2u,keep_mesh);
}
@vertex fn vs_probe_ground(@location(0) p:vec3f,@location(1) tint:vec3f,@location(2) layer_uv:vec3f)->ProbeVertex {
    return probe_vertex(terrain_position(p,tint,layer_uv),1u,0.);
}
@fragment fn fs_probe(v:ProbeVertex)->@location(0) vec4u {
    if v.id==1u && cam.bands.w<0. && v.world.y>=cam.bands.x {discard;}
    if v.id>1u {
        let px=vec2f((probe_pixel.x*0.5+0.5)*probe_pixel.z,(0.5-probe_pixel.y*0.5)*probe_pixel.w);
        cutout(Vertex(vec4f(px,v.clip.zw),v.world,vec3f(0.),v.keep_mesh,vec2f(0.)));
    }
    return vec4u(v.id,bitcast<vec3u>(v.world));
}

// World-space ability effects: beams, ribbon trails, sprite sheets and arcs.
@group(1) @binding(7) var effect_sheets:texture_2d_array<f32>;
@group(1) @binding(8) var effect_sampler:sampler;

struct EffectVertex {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) uv:vec2f,
    @location(2) color:vec4f,
    @location(3) cell:vec4f,
    @location(4) @interpolate(flat) mode_layer:vec2f,
}

@vertex fn vs_effect(
    @location(0) p:vec3f,
    @location(1) uv:vec2f,
    @location(2) color:vec4f,
    @location(3) cell:vec4f,
    @location(4) mode_layer:vec2f,
)->EffectVertex {
    return EffectVertex(cam.vp*vec4f(p,1.),p,uv,color,cell,mode_layer);
}

fn haze_transmission(p:vec3f)->f32 {
    if inside_room(p) {
        if cam.room_fog.w<0.5||cam.environment.z>0.5 {return 1.;}
        let d=distance(p,cam.eye_time.xyz);
        var thick=1.-exp(-cam.room_air.x*d);
        if cam.room_fog.w>1.5 {thick=clamp((d-cam.room_air.x)/(cam.room_air.y-cam.room_air.x),0.,1.);}
        return 1.-thick;
    }
    if cam.outdoor.sky.x>0. {return zone_air(p-cam.eye_time.xyz,false).a;}
    if cam.environment.z>0.5 {return 1.;}
    var t_dist=1.-distant(p);
    if cam.environment.x>0.5 {
        t_dist=1.-smoothstep(24.,650.,distance(p.xz,cam.player.xy))*0.85;
    }
    if cam.weather.x+cam.weather.y!=0. {
        t_dist=mix(1.-weather_fade(1.-t_dist),t_dist,weather_transmission(p));
    }
    return t_dist*bank_transmission(p);
}

fn effect_color(v:EffectVertex)->vec4f {
    if v.mode_layer.x>3.5 {return v.color*fx_material(v);}
    let mode=v.mode_layer.x;
    var sample=vec4f(1.);
    if mode<0.5 {
        let d=abs(v.uv.y*2.-1.);
        sample=vec4f(1.,1.,1.,smoothstep(1.,0.,d));
    } else if mode<1.5 {
        let r=length(v.uv*2.-1.);
        sample=vec4f(1.,1.,1.,smoothstep(1.,0.,min(r,1.)));
    } else {
        let dims=vec2f(textureDimensions(effect_sheets));
        let half_px=0.5/max(dims,vec2f(1.));
        let u_local=select(v.uv.x,fract(v.uv.x),mode<2.5);
        var su=v.cell.x+clamp(u_local*v.cell.z,half_px.x,max(v.cell.z-half_px.x,half_px.x));
        if mode<2.5 && v.cell.z>0.999 {
            su=v.uv.x;
        }
        let sv=v.cell.y+clamp(v.uv.y*v.cell.w,half_px.y,max(v.cell.w-half_px.y,half_px.y));
        sample=textureSampleLevel(effect_sheets,effect_sampler,vec2f(su,sv),i32(v.mode_layer.y+0.5),0.);
    }
    return v.color*sample;
}

@fragment fn fs_effect_alpha(v:EffectVertex)->@location(0) vec4f {
    let c=effect_color(v);
    if c.a<=0.0001 {discard;}
    return vec4f(haze(c.rgb,v.p),c.a);
}

@fragment fn fs_effect_add(v:EffectVertex)->@location(0) vec4f {
    let c=effect_color(v);
    if c.a<=0.0001 {discard;}
    return vec4f(c.rgb*haze_transmission(v.p),c.a);
}

@vertex fn vs_terrain_sun(@location(0) p:vec3f,@location(1) tint:vec3f,@location(2) layer_uv:vec3f)->@builtin(position) vec4f {
    return cam.sun*vec4f(terrain_position(p,tint,layer_uv),1.);
}
@vertex fn vs_terrain_far(@location(0) p:vec3f,@location(1) tint:vec3f,@location(2) layer_uv:vec3f)->@builtin(position) vec4f {
    return face*vec4f(terrain_position(p,tint,layer_uv),1.);
}

// Deliberately small pixel programs for software D3D12. Preserve surface
// colours, alpha holes, cuts, local lights, haze and basic terrain materials.
fn compact_light(p:vec3f,n:vec3f,base:vec3f,visibility:vec2f)->vec4f {
    return compact_shaded(p,n,base,visibility,vec2f(1.),vec3f(0.));
}
// Who and what stands near, in the live map. All is lit outside it and while there is none.
// Without far maps the last bias is free: it says whether these programs read the live one.
fn compact_sunshine(p:vec3f,n:vec3f)->f32 {
    if cam.sun_far_cfg.w<.5 {return 1.;}
    let q=(cam.sun*vec4f(p+n*.045,1.)).xyz;
    let edge=max(abs(q.x),abs(q.y));
    if edge>=1. || q.z<=0. || q.z>=1. {return 1.;}
    let uv=q.xy*vec2f(.5,-.5)+.5;
    let z=q.z-.00024;
    let d=vec2f(.85,.35)/vec2f(textureDimensions(depth_map));
    let e=vec2f(d.y,-d.x);
    let lit=.25*(textureSampleCompareLevel(depth_map,sun_sampler,uv+d,z)
        +textureSampleCompareLevel(depth_map,sun_sampler,uv-d,z)
        +textureSampleCompareLevel(depth_map,sun_sampler,uv+e,z)
        +textureSampleCompareLevel(depth_map,sun_sampler,uv-e,z));
    return mix(lit,1.,smoothstep(.8,1.,edge));
}
// Marks for the simple lighting: rings, circles of an area, scorch. In colour alone, laid over the lit
// surface, so they read the same by day and by night. What they lie on is drawn once more (marks.rs):
// first what a mark lets through, then what it adds. The simple programs above and below know nothing
// of them.
struct Marked { @location(0) p:vec3f, @location(4) @interpolate(flat) keep_mesh:f32 }
var<private> mark_keeps:vec3f=vec3f(1.);
var<private> mark_adds:vec3f=vec3f(0.);
// The lines are those of the full programs. The forms below 10 are plain ones: a ring or a patch.
fn mark_form(q:vec2f,kind:u32,px:f32,metre:f32)->f32 {
    if kind>=10u {return outline(q,kind,px,metre);}
    let r=length(q);
    if kind==4u || kind==5u || kind==9u {return max(band(r-.83,.06),band(r-.66,.025));}
    return 1.-smoothstep(.25,.95,r);
}
fn lay_marks(p:vec3f,normal:vec3f,dx:vec3f,dy:vec3f)->bool {
    var any_mark=false;
    for(var i=i32(cam.stamp_count.x)-1;i>=0;i--){
        let s=cam.stamps[i];
        let rel=p-s.center.xyz;
        if dot(rel,rel)>2.*s.center.w*s.center.w+s.right.w*s.right.w {continue;}
        let axis=cross(s.down.xyz,s.right.xyz);
        let h=abs(dot(axis,rel))/s.right.w;
        if h>=1. || abs(dot(axis,normal))<.38 {continue;}
        let q=vec2f(dot(rel,s.right.xyz),dot(rel,s.down.xyz))/s.center.w;
        let opacity=s.tint.w*(1.-smoothstep(.75,1.,h));
        let uv=q*.5+.5;
        let scale=.5/s.center.w;
        let ux=vec2f(dot(dx,s.right.xyz),dot(dx,s.down.xyz))*scale;
        let uy=vec2f(dot(dy,s.right.xyz),dot(dy,s.down.xyz))*scale;
        var mask=0.;
        var keeps=vec3f(1.);
        var adds=vec3f(0.);
        if s.down.w>=16. {
            if max(abs(q.x),abs(q.y))>=1. {continue;}
            let paint=textureSampleGrad(decal_maps,decal_sampler,uv,i32(s.down.w)-16,ux,uy);
            mask=paint.a*opacity;
            keeps=vec3f(1.-mask);
            adds=paint.rgb*s.tint.rgb*opacity;
        } else {
            if dot(q,q)>=1. {continue;}
            mask=clamp(mark_form(q,u32(s.down.w),2.*max(length(ux),length(uy)),1./s.center.w),0.,1.)*opacity;
            keeps=mix(vec3f(1.),min(vec3f(1.),s.tint.rgb),mask);
            adds=max(s.tint.rgb-1.,vec3f(0.))*mask;
        }
        if mask<=0. {continue;}
        any_mark=true;
        var glow=s.glow_height.rgb;
        if s.layers.z>=0. {glow*=textureSampleGrad(decal_maps,decal_sampler,uv,i32(s.layers.z),ux,uy).rgb;}
        mark_keeps*=keeps;
        mark_adds=mark_adds*keeps+adds+glow*mask;
    }
    return any_mark;
}
// The haze already lies on the picture. It must not be taken with the light, and the mark has its own.
fn mark_added(p:vec3f)->vec4f {return vec4f(max(vec3f(0.),haze(mark_adds,p)-mark_keeps*haze(vec3f(0.),p)),0.);}
@fragment fn mark_ground_keeps(v:Ground)->@location(0) vec4f {
    let px=dpdx(v.p);
    let py=dpdy(v.p);
    if is_wet(v) || !lay_marks(v.p,normalize(cross(py,px)),px,py) {discard;}
    return vec4f(.5*mark_keeps,0.);
}
@fragment fn mark_ground_adds(v:Ground)->@location(0) vec4f {
    let px=dpdx(v.p);
    let py=dpdy(v.p);
    if is_wet(v) || !lay_marks(v.p,normalize(cross(py,px)),px,py) {discard;}
    return mark_added(v.p);
}
@fragment fn mark_thing_keeps(v:Marked)->@location(0) vec4f {
    let px=dpdx(v.p);
    let py=dpdy(v.p);
    if v.keep_mesh>=.5 || !lay_marks(v.p,normalize(cross(py,px)),px,py) {discard;}
    return vec4f(.5*mark_keeps,0.);
}
@fragment fn mark_thing_adds(v:Marked)->@location(0) vec4f {
    let px=dpdx(v.p);
    let py=dpdy(v.p);
    if v.keep_mesh>=.5 || !lay_marks(v.p,normalize(cross(py,px)),px,py) {discard;}
    return mark_added(v.p);
}
fn compact_shaded(p:vec3f,n:vec3f,base:vec3f,visibility:vec2f,contact:vec2f,glow:vec3f)->vec4f {
    var ambient=cam.pal[4].rgb*0.8;
    if cam.outdoor.sky.x>0. {ambient=fill_light(cam.pal[4].rgb,cam.pal[5].rgb,n);}
    ambient=(ambient*visibility.y+ground_fill(p,n))*contact.y;
    let direct=max(dot(n,cam.key.xyz),0.)*visibility.x*contact.x;
    var sun=vec3f(0.);
    var live=0.;
    if !no_sun() && (direct>0. || body_light>0.) {live=compact_sunshine(p,n);}
    if direct>0. {sun=cam.pal[1].rgb*direct*live;}
    var stand=standing(p,n,live*visibility.x*contact.x);
    if inside_room(p){ambient=cam.room.rgb;sun*=cam.room_back.w;stand=Standing(0.,vec3f(0.));}
    var lights=vec3f(0.);
    for (var i=0u;i<8u;i++) {
        let l=cam.lights[i];
        if l.place.w>0. {lights+=local_light_at(l,p,n);}
    }
    lights*=lamp_gain(lights);
    if body_light>0. {
        let open=base*select(open_share(base),1.,inside_room(p));
        return vec4f(haze(open*(ambient*(1.+stand.more)+sun+stand.edge)+base*lights+.04*stand.edge+glow,p),1.);
    }
    return vec4f(haze(base*(ambient+sun+lights)+glow,p),1.);
}
@fragment fn compact_ground(input:Ground)->@location(0) vec4f {
    let px=dpdx(input.p);
    let py=dpdy(input.p);
    if cam.bands.w<0. && input.p.y>=cam.bands.x {discard;}
    return compact_soil(input,px,py);
}
@fragment fn compact_ground_whole(input:Ground)->@location(0) vec4f {
    return compact_soil(input,dpdx(input.p),dpdy(input.p));
}
fn compact_soil(input:Ground,px:vec3f,py:vec3f)->vec4f {
    var v=input;
    let daylight=daylight_at(v.p);
    let n=normalize(cross(py,px));
    var layer=0;
    if v.a.y>.5 {layer=3;}
    if v.a.z>.5 {layer=6;}
    if v.b.x>.5 {layer=9;}
    if v.b.y>.5 {layer=12;}
    if v.b.z>.5 {layer=15;}
    let size=-cam.tile_tints[layer/3].w;
    let uv=v.uv*.5;
    let dx=dpdx(uv);
    let dy=dpdy(uv);
    if size>0. && v.water.x<.5 {
        var up=select(n,normalize(v.grade*sign(v.grade.y)),v.grade.y>0. || (v.grade.y<0. && v.grade.y> -1.5 && abs(n.y)>0.573576));
        if cam.rock.w>0. {up=crag_frame(&v,up,n);}
//%if march
        let paint=ground_paint(v,up,n,true,px,py,vec2f(1.));
//%old         let paint=ground_paint(v,up,n,true,px,py);
//%end
//%if contact
        return compact_shaded(v.p,up,quiet_grass(paint.diffuse/max(paint.total,.001),distance(v.p,cam.eye_time.xyz),daylight.x),daylight.xy,ground_visibility(v,up,px,py),vec3f(0.));
//%old         return compact_light(v.p,up,quiet_grass(paint.diffuse/max(paint.total,.001),distance(v.p,cam.eye_time.xyz),daylight.x),daylight.xy);
//%end
    }
    // Materials go over into each other. One of them alone at each pixel draws every border as the
    // hard edges of its triangles.
    var base=vec3f(0.);
    var total=0.;
    for (var i=0;i<6;i++) {
        var share=v.a.x;
        switch i {
            case 1: {share=v.a.y;}
            case 2: {share=v.a.z;}
            case 3: {share=v.b.x;}
            case 4: {share=v.b.y;}
            case 5: {share=v.b.z;}
            default: {}
        }
        if share>.001 {
            base+=textureSampleGrad(surfaces,tile,uv,i*3,dx,dy).rgb*share;
            total+=share;
        }
    }
    if total>.001 {base/=total;}
    else {base=textureSampleGrad(surfaces,tile,uv,0,dx,dy).rgb;}
    // The points' own colour over grey pictures (Landscape::ground_vertex_tint), in linear light.
    if cam.tile_tints[0].w>0. {base=decode_srgb(base)*v.color;}
    if v.water.x>.5 {
        if size>0. && cam.outdoor.sky.x>0. {
            return vec4f(haze(zone_water(v,daylight.x,daylight.y,vec3f(0.)),v.p),1.);
        }
        base=vec3f(.05,.25,.38);
    }
    return compact_light(v.p,n*sign(n.y),base,daylight.xy);
}
@fragment fn compact_props(v:Vertex)->@location(0) vec4f {
    body_light=v.own.x;
    let n=normalize(cross(dpdy(v.p),dpdx(v.p)));
    cutout(v);
    return compact_shaded(v.p,n,v.color,daylight_at(v.p).zw,vec2f(1.),heated(v.own.y,vec3f(0.)));
}
// The painted water (`water_prep`) in fewer means: its colours, two layers of ripples and a thin
// foam that go with the flow, the sky at a flat angle and the sun's glint. One pass, no screen copy.
fn compact_ripples(p:vec2f,flow:vec2f,t:f32)->vec2f {
    let k=max(look.wash[0].w,.001);
    let still=(1.-smoothstep(0.,.15,length(flow)))*select(1.,.5,look.wash[0].x>.5);
    let drift_a=flow+vec2f(.06,.035)*still;
    let drift_b=flow*.72+vec2f(-flow.y,flow.x)*.18+vec2f(-.045,.055)*still;
    let turn=vec2f(.8,.6);
    let a=textureSample(normal_map,paint_sampler,(p-drift_a*t)*k).xy*2.-1.;
    let b=textureSample(normal_map,paint_sampler,turned(turn,(p-drift_b*t)*(k*1.31))+vec2f(.37,.71)).xy*2.-1.;
    return (vec2f(a.x,-a.y)+turned(vec2f(turn.x,-turn.y),vec2f(b.x,-b.y)))*.65*look.wash[1].w;
}
// x: noise for the foam at the bank, y: streaks where the water runs fast.
fn compact_foam(p:vec2f,flow:vec2f,t:f32,far:f32,shore:f32)->vec2f {
    if look.wash[2].a==0. {return vec2f(0.);}
    let speed=length(flow);
    let still=1.-smoothstep(0.,.15,speed);
    let q=p-(flow+vec2f(.06,.035)*still)*t;
    var bank=0.;
    if shore<(.26+min(speed,1.5)*.12)*1.3 {
        bank=.55*cloud_noise(q*7.5)+.45*cloud_noise(q*18.5+vec2f(4.1,7.3));
    }
    var streak=0.;
    if speed>.15 {
        let on=flow/speed*3.1;
        let s=.5*(cloud_noise(q*5.5-.8*on)+cloud_noise(q*5.5+.8*on));
        streak=smoothstep(.15,1.,speed)*smoothstep(.58,.8,mix(s,.5,far));
    }
    return vec2f(mix(bank,.5,far),streak);
}
fn compact_water(v:Painted,face:vec3f)->vec4f {
    // As in `water_prep`: the vertices bring the flow, or the whole surface has one.
    let ripples=ripple_filter(dpdx(v.p.xz),dpdy(v.p.xz));
    let own=look.wash[0].x>.5;
    if own {water_gone=saturate((v.uv.w-10.)*.1);}
    let said=select(look.wash[1].xy,v.uv.xy,own);
    let flow=select(said,swift_drift(said),own);
    let p=select(v.p.xz,v.p.xz+look.wash[1].xy,own);
    let t=cam.eye_time.w;
    let far=smoothstep(25.,80.,distance(cam.eye_time.xyz,v.p));
    let still=1.-smoothstep(0.,.15,length(flow));
    let image=textureSample(paint_map,paint_sampler,v.uv.xy+moved()).rgb;
    var tilt:vec2f;
    var foam:vec2f;
    var under:vec3f;
    var swift=vec4f(0.);
    if own {
        swift=swift_water(p,said,t,v.uv.z,v.uv.w);
        // Two rounds half a round apart. Each is seen least where it starts again.
        let a=fract(t/FLOW_ROUND);
        let b=fract(a+.5);
        let w=smoothstep(0.,1.,abs(2.*a-1.));
        let ta=(a-.5)*FLOW_ROUND;
        let tb=(b-.5)*FLOW_ROUND;
        let keep=mix(1./sqrt(w*w+(1.-w)*(1.-w)),1.,still);
        tilt=mix(compact_ripples(p,flow,ta),compact_ripples(p,flow,tb),w)*keep;
        foam=mix(compact_foam(p,flow,ta,far,v.uv.w),compact_foam(p,flow,tb,far,v.uv.w),w);
        under=textureSample(paint_map,paint_sampler,p*look.wash[0].w).rgb;
        tilt=(tilt*(1.+.8*swift.y)+swift.zw)*ripples.keep;
    } else {
        tilt=compact_ripples(p,flow,t);
        foam=compact_foam(p,flow,t,far,v.uv.w);
        under=image;
        if any(look.wash[1].xy!=vec2f(0.)) {
            under=mix(textureSample(paint_map,paint_sampler,(p-flow*t)*look.wash[0].w).rgb,image,still);
        }
    }
    let indoors=inside_room(v.p);
    var day=vec2f(0.,1.);
    if !no_sun() {day=daylight_at(v.p).zw;}
    // The sides of a body of water, as a model.
    if abs(face.y)<=.5 {return compact_light(v.p,face,v.color*image*v.tint,day);}
    tilt+=drip_slope(v.p,cam.drops);
    let n=normalize(vec3f(tilt.x,1.,tilt.y));
    let view=toward_eye(v.p);
    let facing=max(dot(n,cam.key.xyz),0.);
    var ambient=cam.pal[4].rgb*.8;
    if cam.outdoor.sky.x>0. {ambient=fill_light(cam.pal[4].rgb,cam.pal[5].rgb,n);}
    ambient=ambient*day.y+ground_fill(v.p,n);
    var sun=cam.pal[1].rgb*(facing*day.x);
    if facing*day.x>0. {sun*=compact_sunshine(v.p,n);}
    if indoors {ambient=cam.room.rgb;sun*=cam.room_back.w;}
    var lights=vec3f(0.);
    for (var i=0u;i<8u;i++) {
        let l=cam.lights[i];
        if l.place.w>0. {lights+=local_light_at(l,v.p,n);}
    }
    lights*=lamp_gain(lights);
    let deep=look.wash[2].rgb;
    if face.y<0. {
        // From below: the sky in a wide round overhead, and round it the deep water.
        let sky=select(cam.pal[15].rgb*(.55*day.y),cam.room_back.rgb*.35,indoors);
        let open=smoothstep(.35,.85,-view.y+.6*(tilt.x+tilt.y));
        let water=mix(deep*look.tint.rgb,look.layer.rgb,look.layer.w)*v.tint*(ambient+sun+lights);
        return vec4f(haze(mix(water,sky,open),v.p),1.);
    }
    let depth=max(v.uv.z,0.);
    let shore=v.uv.w;
    let dark=1.-smoothstep(.02,.12,max(deep.r,max(deep.g,deep.b)));
    let absorption=select(1.,mix(1.,.045,dark),indoors);
    var water=mix(deep*absorption,v.color*under*patches(v.p).x,exp(-depth/max(look.wash[1].z,.001)));
    water=mix(water*look.tint.rgb,look.layer.rgb,look.layer.w)*v.tint*(1.-.55*swift.y);
    let band=max(.04,(.26+min(length(flow),1.5)*.12)*(.4+.9*foam.x));
    let line=(1.-smoothstep(.01,band,shore))*smoothstep(.38,.76,foam.x+.32*(1.-smoothstep(0.,.10,shore)));
    let white=max(max(impact_foam(v.p,flow,t),swift.x),clamp((line+foam.y*.52)*look.wash[2].a,0.,1.));
    // The mirror begins softly at the bank, so that the water has no edge of its own.
    let mirror=look.wash[3].x*(1.-white)*smoothstep(-.05,.4,shore);
    let fresnel=(.04+.96*pow(1.-clamp(dot(n,view),0.,1.),5.))*mirror;
    let base=mix(water*(1.-fresnel*.65),vec3f(.68,.66,.58),white);
    let sky=select(mix(horizon(),cam.pal[15].rgb,smoothstep(0.,.6,reflect(-view,n).y)),cam.room_back.rgb*.35,indoors);
    let rough=mix(ripples.rough,.85,white);
    let glint=mirror*specular(n,v.p,cam.key.xyz,facing,rough,vec3f(.04));
    let lit=base*(ambient+sun+lights+look.tint.w)+glint*sun+lights*(.03*mirror)+sky*fresnel;
    return vec4f(haze(lit,v.p),1.);
}
fn compact_material(v:Painted,normal:vec3f)->vec4f{
    body_light=v.own.x;
    if look.wash[0].z>.5 {
        let water=compact_water(v,normalize(cross(dpdy(v.p),dpdx(v.p))));
        cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
        return water;
    }
    let card=edge_on(v.p);
    if has_graph(){
        let g=gw_eval(v,normal);
        if look.a.x>0. && (kept(g.alpha)<=0. || card<=bayer4(vec2u(v.clip.xy))) {discard;}
        cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
        return vec4f(compact_light(v.p,g.n,v.color*g.base,daylight_at(v.p).zw).rgb+heated(v.own.y,g.glow),1.);
    }
    let texel=textureSample(paint_map,paint_sampler,v.uv.xy+moved());
    if look.a.x>0. && (kept(texel.a)<=0. || card<=bayer4(vec2u(v.clip.xy))) {discard;}
    cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
    return compact_shaded(v.p,normal,rock_model(v.p,normal,v.color*texel.rgb),daylight_at(v.p).zw,vec2f(1.),heated(v.own.y,vec3f(0.)));
}
@fragment fn compact_painted(v:Painted)->@location(0) vec4f {
    return compact_material(v,normalize(cross(dpdy(v.p),dpdx(v.p))));
}
@fragment fn compact_smooth(v:Rounded)->@location(0) vec4f {
    return compact_material(unrounded(v),normalize(v.n));
}
fn compact_layer(v:Painted,n:vec3f)->vec4f {
    body_light=v.own.x;
    let g=gw_vertex_layer(v,n);
    let lit=compact_light(v.p,n,v.color*g.base,daylight_at(v.p).zw);
    return vec4f(lit.rgb+heated(v.own.y,vec3f(0.)),1.);
}
@fragment fn compact_painted_layer(v:Painted)->@location(0) vec4f {
    return compact_layer(v,normalize(cross(dpdy(v.p),dpdx(v.p))));
}
@fragment fn compact_smooth_layer(v:Rounded)->@location(0) vec4f {
    return compact_layer(unrounded(v),normalize(v.n));
}

// Opaque distant scenery. Keep the sun, haze and cutouts, bypass the local
// light list, panels, probes, decals and the multi-tap penumbra filter.
fn scenery_light(p:vec3f,n:vec3f,base:vec3f)->vec3f {
    let q=(cam.sun*vec4f(p+n*.035,1.)).xyz;
    let uv=q.xy*vec2f(.5,-.5)+.5;
    let shadow=textureSampleCompareLevel(depth_map,sun_sampler,uv,q.z-.00024);
    let vis=mix(shadow,1.,smoothstep(.8,1.,max(abs(q.x),abs(q.y))));
    let daylight=daylight_at(p);
    var ambient=cam.pal[4].rgb*.8;
    if cam.outdoor.sky.x>0. {ambient=fill_light(cam.pal[4].rgb,cam.pal[5].rgb,n);}
    ambient=ambient*daylight.w+ground_fill(p,n);
    var sun=cam.pal[1].rgb*max(dot(n,cam.key.xyz),0.)*vis*daylight.z;
    if inside_room(p){ambient=cam.room.rgb;sun*=cam.room_back.w;}
    return base*(ambient+sun);
}
@fragment fn scenery_plain(v:Vertex)->@location(0) vec4f {
    let n=normalize(cross(dpdy(v.p),dpdx(v.p)));
    cutout(v);
    return vec4f(haze(scenery_light(v.p,n,v.color)+heated(v.own.y,vec3f(0.)),v.p),1.);
}
// The blue ranges beyond the world's edge (Batch::own_light -2). The far land's haze would take them
// whole, so they are the sky's own colours, darker and bluer the nearer a range is. In place of a colour
// they carry how near (r), how much snow (g) and how high on its side (b). Fog and rain hide them.
fn far_range(p:vec3f,n:vec3f,how:vec3f)->vec3f {
    let low=horizon();
    let high=mix(cam.pal[6].rgb,cam.pal[7].rgb,cam.key.w);
    let lit=saturate(dot(n,cam.key.xyz));
    var c=mix(low*mix(.80,.55,how.r),high*mix(.92,.62,how.r),mix(.62,.90,how.r))*(.90+.13*lit);
    c=mix(c,low*(.92+.10*lit),.62*how.g);
    let visible=smoothstep(0.,.5,how.b)*.75+.25*smoothstep(0.,.12,how.b);
    return air(c,p,far_air(p),1.-visible);
}
// `round`: a batch with normals of its own. The far land (Batch::own_light -1) is one, and has the paint of
// the ground near the hero. No other program carries that paint: it is long, and each would compile it.
fn scenery_surface(v:Painted,n:vec3f,round:bool)->vec4f {
    if round && v.own.x< -1.5 {return vec4f(far_range(v.p,n,v.color),1.);}
    let card=edge_on(v.p);
    // Preserve custom graphs (including their alpha) on mixed-material props.
    if has_graph() {
        let lit=shade_painted(v,n,vec3f(1.),true);
        if look.a.x>0. && (kept(lit.a)<=0. || card<=bayer4(vec2u(v.clip.xy))) {discard;}
        cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
        return lit;
    }
    let uv=v.uv.xy+moved();
    let texel=textureSample(paint_map,paint_sampler,uv);
    // The depth pass cut the holes. A harder cut here would leave its edges bare.
    let bare=look.a.x>0. && (kept(texel.a)<=0. || card<=bayer4(vec2u(v.clip.xy)));
    var base=v.color*texel.rgb;
    if look.layers.x>0.5 {
        base=saturate(base*2.*textureSample(overlay_map,unwrap_sampler,v.uv.zw).rgb);
    }
    base=game_albedo(mix(base*look.tint.rgb,look.layer.rgb,look.layer.w),uv,v.p,cam.eye_time.w,look.custom)*v.tint;
    base=rock_model(v.p,n,base);
    if round && v.own.x<0. && open_ground() {base=open_paint(v.p,n,base);}
    var glow=base*look.tint.w;
    if any(look.c.rgb!=vec3f(0.)){glow+=look.c.rgb*glow_share(v.own.y)*textureSample(glow_map,paint_sampler,uv).rgb*v.tint;}
    glow=heated(v.own.y,glow);
    if bare {discard;}
    cutout(Vertex(v.clip,v.p,v.color,v.keep_mesh,vec2f(0.)));
    if look.b.w>0.5 && cam.outdoor.sky.x<=0. {return vec4f(base+glow,1.);}
    if look.b.w>0.5 {return vec4f(haze(base+glow,v.p),1.);}
    return vec4f(haze(scenery_light(v.p,n,base)+glow,v.p),1.);
}
@fragment fn scenery_painted(v:Painted)->@location(0) vec4f {
    return scenery_surface(v,normalize(cross(dpdy(v.p),dpdx(v.p))),false);
}
@fragment fn scenery_rounded(v:Rounded)->@location(0) vec4f {
    return scenery_surface(unrounded(v),rounded(v),true);
}

// Advect a field of short, curved strokes in units of the churn radius.
// A stroke stays inside its own jittered cell, so noise cannot join a row
// of bright samples into one long spoke. The grid expands with the boil.
fn foam_piece(p:vec2f,flow:vec2f,rotation:vec2f,age:f32,curl:f32,rim:f32)->f32 {
    let grid=turned(rotation,p-flow*age)/(0.09*(1.+0.36*age));
    let cell=floor(grid);
    let seed=cloud_hash(cell+17.3);
    let jitter=vec2f(cloud_hash(cell+3.8),cloud_hash(cell-6.2))-0.5;
    let local=fract(grid)-0.5-0.30*jitter;
    let angle=curl+1.1*jitter.x;
    let drift=turned(rotation,p*0.36+flow);
    let direction=select(rotation,drift/max(length(drift),0.001),length(drift)>0.001);
    let tangent=turned(vec2f(cos(angle),sin(angle)),direction);
    // Shorten and thin the strokes into isolated flecks near the edge.
    let half_len=mix(0.19+0.12*seed,0.065,rim);
    let x=dot(local,tangent)/half_len;
    let y=dot(local,vec2f(-tangent.y,tangent.x))+0.075*angle*(x*x-0.4)*(1.-rim);
    let width=mix(0.080+0.055*jitter.y,0.043,rim);
    let stroke=1.-smoothstep(0.14,1.,x*x+y*y/(width*width));
    return stroke*smoothstep(0.04+0.52*rim,0.36+0.52*rim,seed);
}
fn impact_foam(p:vec3f,flow:vec2f,t:f32)->f32 {
    var foam=0.;
    for(var i=0u;i<4u;i++){
        let foot=cam.churn[i];
        if foot.w==0. {break;}
        let delta=p.xz-foot.xz;
        let r2=dot(delta,delta);
        if r2>=foot.w*foot.w || abs(p.y-foot.y)>0.3 {continue;}
        let r=sqrt(r2);
        let d=r/foot.w;
        let q=delta/foot.w;
        let current=flow/max(foot.w,0.6);
        let rim=smoothstep(0.35,1.,d);
        let curl=2.6*(cloud_noise(q*3.2+vec2f(0.12,-0.08)*t)-0.5);
        // Crossfade two rotated fields as they flow away from the impact.
        let phase=fract(t*0.8);
        let a=foam_piece(q,current,vec2f(0.8,0.6),(phase-0.5)/0.8,curl,rim);
        let b=foam_piece(q,current,vec2f(0.96,-0.28),(fract(phase+0.5)-0.5)/0.8,curl,rim);
        let threads=mix(a,b,abs(2.*phase-1.))*(1.-rim);
        // The boiling centre has its own short, tumbling scales. Let it
        // dissolve into filaments instead of extending their axes to r=0.
        let boil=0.6*cloud_noise(delta*6.7+t*1.3)+0.4*cloud_noise(delta*16.-t*2.);
        let core=1.-smoothstep(0.20,0.39,d+0.36*(0.5-boil));
        foam=max(foam,cam.churn_strength[i]*max(core*(0.35+0.56*boil),threads*0.55));
    }
    return foam;
}

struct FallingWater {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) n:vec3f,
    @location(2) uv:vec2f,
    @location(3) @interpolate(flat) params:vec4f,
    @location(4) @interpolate(flat) right:vec3f,
    @location(5) breakup:f32,
}
@vertex fn vs_fall(@builtin(vertex_index) i:u32, @location(0) a:vec4f,
    @location(1) b:vec4f, @location(2) axis:vec4f, @location(3) params:vec4f,
    @location(4) profile:vec4f)->FallingWater {
    let corner=array<vec2f,6>(vec2f(-1.,0.),vec2f(1.,0.),vec2f(1.,1.),
                              vec2f(-1.,0.),vec2f(1.,1.),vec2f(-1.,1.))[i];
    if params.w>2.5 {
        // A great fall seen across the land, or the wet rock beside it: a: a row's middle and the metres
        // down to it, b: the next row's, axis: across and the width, profile: the next width and the
        // shares of the whole way. It comes a little towards the eye, off rock drawn in wide squares.
        let middle=mix(a,b,corner.y);
        let wet=params.w>3.5;
        let q=middle.xyz+axis.xyz*(corner.x*.5*mix(axis.w,profile.x,corner.y)*select(1.,2.1,wet));
        let p=q+toward_eye(q)*(.5+.014*distance(q,cam.eye_time.xyz))*select(1.,.7,wet);
        return FallingWater(cam.vp*vec4f(p,1.),p,cross(axis.xyz,vec3f(0.,1.,0.)),vec2f(corner.x,middle.w),params,axis.xyz,mix(profile.y,profile.z,corner.y));
    }
    if params.w>0. {
        let uv=vec2f(corner.x,2.*corner.y-1.);
        let view=toward_eye(a.xyz);
        if params.w>1.5 {
            // Detached water. Project the velocity before stretching so even
            // a drop coming almost straight at the eye reads as a thin line.
            let clip=cam.vp*vec4f(a.xyz,1.);
            let velocity=cam.vp*vec4f(b.xyz,0.);
            let axes=transpose(cam.vp);
            let projection=vec2f(length(axes[0].xyz),length(axes[1].xyz));
            let motion=(velocity.xy*clip.w-clip.xy*velocity.w)/projection;
            var along=vec2f(0.,-1.);
            if dot(motion,motion)>1e-8 {along=normalize(motion);}
            let across=vec2f(along.y,-along.x);
            // Cap width and length together, preserving the rain-streak shape.
            let radius=min(a.w,0.0035*max(clip.w,0.)/projection.y);
            let offset=(across*uv.x+along*(uv.y*params.y))*radius*projection;
            return FallingWater(clip+vec4f(offset,0.,0.),a.xyz,view,uv,params,vec3f(0.),0.);
        }
        let side=cross(view,b.xyz);
        let across=select(vec3f(1.,0.,0.),normalize(side),dot(side,side)>0.000001);
        let p=a.xyz+across*uv.x*a.w+(cross(across,view)*a.w+b.xyz*0.009)*uv.y;
        return FallingWater(cam.vp*vec4f(p,1.),p,view,uv,params,across,0.);
    }
    let centre=mix(a,b,corner.y);
    let u=max(centre.w,0.);
    let p=centre.xyz+axis.xyz*(corner.x*axis.w*0.5*(1.+0.2*u*u));
    let slope=mix(profile.x,profile.y,corner.y);
    let gaps=mix(profile.z,profile.w,corner.y);
    let up=vec3f(0.,1.,0.);
    let n=cross(axis.xyz,up)*sin(slope)-up*cos(slope);
    return FallingWater(cam.vp*vec4f(p,1.),p,n,vec2f(corner.x,centre.w),params,axis.xyz,gaps);
}

// A great fall: a closed veil at the lip, two or three strands over the ledges, mist at the foot. The strands
// stand still, the water runs down in them. `at`: -1 to 1 across and the metres down, `way`: the share of
// the whole way, `look`: the lip's width, its own number, seconds, and 4 for the wet rock. Colour and cover.
fn great_fall(at:vec2f,way:f32,look:vec4f,fine:f32)->vec4f {
    let own=look.y*37.;
    let x=at.x*look.x*.5;
    let d=at.y;
    let sway=1.5*(cloud_noise(vec2f(d*.035,own))-.5);
    if look.w>3.5 {
        let ragged=cloud_noise(vec2f(x*.6+own,d*.05))-.5;
        let wet=(1.-smoothstep(.30,.95,abs(at.x)+.5*ragged))*smoothstep(0.,.03,way)*(1.-smoothstep(.93,1.,way));
        return vec4f(.040,.046,.050,.55*wet);
    }
    let q=x+sway+own;
    let broad=cloud_noise(vec2f(q*1.1,(d-17.*look.z)*.055));
    let thread=cloud_noise(vec2f(q*2.7,(d-20.*look.z)*.11));
    let drops=mix(.5,cloud_noise(vec2f(q*6.5,(d-23.*look.z)*.35)),fine);
    let run=.5*broad+.32*thread+.18*drops;
    let open=smoothstep(.12,.40,way)*(1.-smoothstep(.80,.97,way));
    let strand=smoothstep(.34,.56,cloud_noise(vec2f(q*.75+3.,d*.016+own))+.5*(1.-open));
    let mist=smoothstep(.74,1.,way);
    let edge=1.-smoothstep(.50,1.,abs(at.x)+.40*(thread-.5)+.10*open);
    let veil=edge*strand*(.42+.62*run)*smoothstep(0.,.012,way);
    let cloud=(1.-smoothstep(.15,1.,abs(at.x)+.3*(broad-.5)))*(.50+.45*broad)*(1.-smoothstep(.985,1.,way));
    let white=smoothstep(.34,.66,run+.12*way);
    return vec4f(mix(mix(vec3f(.46,.58,.64),vec3f(.93,.97,.99),white),vec3f(.90,.94,.96),mist),mix(veil,cloud,.85*mist));
}
@fragment fn fs_fall_blend(v:FallingWater)->@location(0) vec4f {
    // Take derivatives while the whole quad is active, before skipping gaps.
    let triangle=cross(dpdy(v.p),dpdx(v.p));
    var n=v.n;
    var color=vec3f(0.87,0.98,1.);
    var alpha=0.76*(1.-smoothstep(0.1,1.,dot(v.uv,v.uv)));
    if v.params.w>2.5 {
        let veil=great_fall(v.uv,v.breakup,v.params,1.-smoothstep(250.,900.,distance(v.p,cam.eye_time.xyz)));
        color=veil.rgb;
        alpha=veil.a;
        n=normalize(n*select(1.,-1.,dot(n,toward_eye(v.p))<0.)+vec3f(0.,.7,0.));
    } else if v.params.w>1.5 {
        // A soft tail and a narrow, translucent head in the sheet's colours.
        color=mix(vec3f(0.09,0.23,0.29),vec3f(0.93,0.99,1.),0.62);
        alpha=v.params.x*(1.-smoothstep(0.,1.,abs(v.uv.x)))
            *smoothstep(-1.,0.45,v.uv.y)*(1.-smoothstep(0.55,1.,v.uv.y));
    } else if v.params.w==0. {
        let u=max(v.uv.y,0.);
        let drop=u*u;
        let x=v.uv.x*0.5+v.params.y*23.;
        // Equal increments of flight time separate further as the water falls.
        // The chute uses negative time with faster streaks. Both sides
        // sample the same phase, width and lighting at time zero.
        let travel=(u+0.65*min(v.uv.y,0.))*v.params.x-v.params.z;
        let bend=cloud_noise(vec2f(x*5.,travel*2.1))-0.5;
        let s=x+bend*(0.016+0.12*drop)+0.013*u*sin(41.*x+travel*8.);
        if v.breakup>0. {
            let clusters=cloud_noise(vec2f(s*5.,travel*18.));
            alpha=smoothstep(0.65*v.breakup-0.18,0.65*v.breakup,clusters);
            if alpha==0. {return vec4f(0.);}
        } else {alpha=1.;}
        let threads=cloud_noise(vec2f(s*31.,travel*7.));
        let edge=abs(v.uv.x)+(0.46-threads)*0.18+bend*0.12;
        if edge>=1. {return vec4f(0.);}
        let broad=cloud_noise(vec2f(s*9.,travel*2.6));
        let fine=cloud_noise(vec2f(s*95.,travel*22.));
        let flecks=cloud_noise(vec2f(s*139.,travel*59.));
        let body=0.35*broad+0.4*threads+0.17*fine+0.08*flecks;
        let threshold=0.08+0.48*smoothstep(0.06,0.88,u)+0.10*v.breakup;
        let strands=smoothstep(threshold-0.065,threshold+0.065,body);
        let air=smoothstep(0.33,0.77,body+0.18*drop);
        color=mix(vec3f(0.09,0.23,0.29),vec3f(0.93,0.99,1.),air)*(0.48+fine*0.55+flecks*0.44);
        alpha*=(0.52+0.3*air+0.16*(1.-u))*strands*(1.-smoothstep(0.83,1.,edge));
        // The depth buffer is bound for testing here. Feather at the landing.
        alpha*=1.-smoothstep(0.94,1.,drop);
        n=normalize(n+v.right*((threads-0.5)*0.7+(fine-0.5)*0.35));
        if dot(n,toward_eye(v.p))<0. {n=-n;}
    }
    // Zero alpha is a no-op in this depth-tested, non-depth-writing pass.
    if alpha==0. {return vec4f(0.);}
    let lit=material_light(v.p,n,color,vec3f(0.),vec3f(1.,0.3,0.),0.42,vec4f(0.),0.35,triangle);
    if v.params.w>1.5 && v.params.w<2.5 {
        // Keep a nearby lantern's HDR highlight from overpowering the alpha.
        let peak=max(lit.r,max(lit.g,lit.b));
        alpha*=1.2/max(1.2,peak);
    }
    return vec4f(lit.rgb,alpha);
}

// Modulate the lit stone, including its own colour, mortar and coat. Keep
// the atlas linear: a painted 128 is neutral, not an sRGB colour to decode.
struct CrackVertex {
    @builtin(position) clip:vec4f,
    @location(0) p:vec3f,
    @location(1) n:vec3f,
    @location(2) x:vec3f,
    @location(3) uv:vec2f,
    @location(4) tint_lip:vec4f,
    @location(5) row:f32,
}
@vertex fn vs_crack(@location(0) p:vec3f, @location(1) n:vec3f, @location(2) x:vec3f,
    @location(3) uv:vec2f, @location(4) tint_lip:vec4f, @location(5) row:f32,
    @location(6) sphere:vec4f, @location(7) width:f32)->CrackVertex {
    // One decision for every vertex of a strip, even across clipped faces.
    // At 1/0.45 pixels across, the footprint fade has already reached zero.
    let range=40.+sphere.w;
    let delta=sphere.xyz-cam.eye_time.xyz;
    let depth=(cam.vp*vec4f(sphere.xyz,1.)).w;
    let nearest=max(0.,depth-sphere.w);
    var clip=cam.vp*vec4f(p,1.);
    if dot(delta,delta)>=range*range || width*cam.light_count.w*0.45<nearest {
        clip=vec4f(0.,0.,-1.,1.);
    }
    return CrackVertex(clip,p,n,x,uv,tint_lip,row);
}
@fragment fn fs_crack_blend(v:CrackVertex)->@location(0) vec4f {
    let dx=dpdx(v.uv);
    let dy=dpdy(v.uv);
    let d=distance(v.p,cam.eye_time.xyz);
    let footprint=max(length(dx),length(dy))/abs(v.row);
    if (v.row<0. && look.custom.y>0.) || v.p.y>=look.custom.x || d>=40. || footprint>=0.45 {discard;}
    let close=1.-smoothstep(2.5,4.,d);
    var uv=v.uv;
    if close>0. {
        // Break up long, stretched strokes with a few mm of displacement
        // fixed to the stone. Stay inside the atlas gutter.
        let grain=vary_noise(26.*(v.p.xz+v.p.y*vec2f(.81,-.63)));
        uv.y+=abs(v.row)*.032*(grain-.5)*close;
    }
    let a=textureSampleGrad(paint_map,paint_sampler,uv,dx,dy);
    if a.a<0.004 {discard;}
    let m=textureSampleGrad(normal_map,paint_sampler,uv,dx,dy).xyz*2.-1.;
    let h=textureSampleGrad(height_map,paint_sampler,uv,dx,dy).r;
    let orm=textureSampleGrad(rough_map,paint_sampler,uv,dx,dy).rgb;
    // A painted lip may be narrower than a pixel. Measure its bank across
    // 4% of the strip as well. Green points up, against increasing V.
    var bank=0.;
    if close>0. {
        let across=vec2f(0.,abs(v.row)*.02);
        bank=textureSampleGrad(height_map,paint_sampler,uv+across,dx,dy).r
            -textureSampleGrad(height_map,paint_sampler,uv-across,dx,dy).r;
    }
    // At arm's length compare opposing slopes under the same grid lights.
    let slope=(v.x*m.x+cross(v.n,v.x)*(m.y+1.6*bank*close))/max(m.z,.18);
    let n=normalize(v.n+mix(.78,2.,close)*slope);
    let reference=normalize(v.n-2.*close*slope);
    let lit=local_light(v.p,n);
    let other=local_light(v.p,reference);
    let ambient=vec3f(.04)+select(vec3f(.23),cam.room.rgb,inside_room(v.p));
    let relief=clamp((lit+ambient)/(other+ambient),vec3f(.4),vec3f(1.75));
    let contrast=(lit-other)/(lit+other+vec3f(.12));
    let recess=mix(.22,1.,orm.r)*mix(.38,1.,smoothstep(.03,.94,h));
    let stone=a.rgb*(255./128.)*v.tint_lip.rgb;
    // Preserve stone texture inside the cut. Let a lit bevel catch light
    // independently of the dark paint at its foot.
    let edge=smoothstep(.26,.66,h);
    let bevel=stone*mix(.4,1.,edge)+edge*contrast*2.2;
    let paint=mix(stone*recess*relief,bevel,close);
    // Dark cores at a distance, where a crack reads by its shadow; a
    // lighter floor at arm's length, where its lips carry it.
    let gain=clamp(paint,vec3f(mix(.1,.2,close)),vec3f(1.))+v.tint_lip.a*(1.-.4*orm.g)*clamp(paint-1.,vec3f(0.),vec3f(1.15));
    let fade=(1.-smoothstep(25.,40.,d))*(1.-smoothstep(.12,.45,footprint))*haze_transmission(v.p);
    let coverage=max(a.a,min(abs(bank)*1.7,4.*a.a));
    let alpha=mix(a.a,smoothstep(.14,.7,coverage),close);
    return vec4f(.5*mix(vec3f(1.),gain,alpha*fade),0.);
}
