struct Pane {
 vp:mat4x4f,
 // From a point of the pane's middle plane to the picture that was taken through it.
 picture:mat4x4f,
 at:vec4f,      // the foot, and the side the eye is on
 across:vec4f,  // the pane's own right, and how far a film stands out
 front:vec4f,   // where it looks, and the time in seconds
 shape:vec4f,   // half width and height, middle
 eye:vec4f,     // and the corner
 film:vec4f,    // the colour at the edge, and how far the view has come in
 back:vec4f,    // what is seen where nothing stands, and the density of the fog before the pane
 fog:vec4f,     // and how much of the picture is in
}
@group(0) @binding(0) var<uniform> pane:Pane;
@group(0) @binding(1) var view_map:texture_2d<f32>;
@group(0) @binding(2) var view_sampler:sampler;
struct Seen { @builtin(position) clip:vec4f, @location(0) p:vec3f, @location(1) on:vec2f }
@vertex fn pane_vertex(@builtin(vertex_index) i:u32)->Seen {
 let corner=vec2f(f32((0x32u>>i)&1u),f32((0x1cu>>i)&1u))*2.-1.;
 let on=pane.shape.zw+corner*(pane.shape.xy+pane.across.w);
 let p=pane.at.xyz+pane.across.xyz*on.x+vec3f(0.,on.y,0.)+pane.front.xyz*(pane.at.w*pane.across.w);
 return Seen(pane.vp*vec4f(p,1.),p,on);
}
fn edge(p:vec2f)->f32 {
 let q=abs(p-pane.shape.zw)-pane.shape.xy+pane.eye.w;
 return length(max(q,vec2f(0.)))+min(max(q.x,q.y),0.)-pane.eye.w;
}
@fragment fn pane_pixel(v:Seen)->@location(0) vec4f {
 let d=edge(v.on)-pane.across.w;
 if d>0. {discard;}
 // Where the ray goes through the middle plane.
 let eye=dot(pane.eye.xyz-pane.at.xyz,pane.front.xyz);
 let here=dot(v.p-pane.at.xyz,pane.front.xyz);
 var q=v.p;
 if abs(eye-here)>.001 {q=pane.eye.xyz+(v.p-pane.eye.xyz)*(eye/(eye-here));}
 let clip=pane.picture*vec4f(q,1.);
 let away=v.on-pane.shape.zw;
 let turn=atan2(away.y,away.x);
 let t=pane.front.w;
 let wave=.5*sin(turn*7.+t*1.3)+.3*sin(turn*11.-t*.9)+.2*sin(turn*3.+t*.5);
 let rim=smoothstep(-.24,0.,d);
 let far=distance(v.p,pane.eye.xyz);
 // Without a picture: the colour beyond, lit from its middle, so that it is no wall.
 let out=length(away/pane.shape.xy);
 let plain=mix(pane.back.rgb,pane.film.rgb,.75-.5*smoothstep(0.,1.1,out)+.08*wave*out);
 var seen=pane.back.rgb;
 if clip.w>.001 && pane.fog.w>0. {
  let uv=clip.xy/clip.w*vec2f(.5,-.5)+.5+rim*rim*.018*vec2f(wave,cos(turn*5.+t));
  // Splats side by side on one surface leave a little open between them. That is no hole: what is
  // behind everything is only seen where little covers it.
  let sum=textureSampleLevel(view_map,view_sampler,uv,0.);
  seen=mix(seen,sum.rgb/max(sum.a,.01),smoothstep(.1,.6,sum.a));
 }
 seen=mix(plain,seen,pane.fog.w);
 var c=mix(seen,pane.film.rgb*(1.+.22*wave),rim*rim*.7);
 // The frame of light: a line along the edge, never thinner than a few points of the screen, and its
 // shine on what lies inside. It is several times as bright as the room, whatever the room's light.
 let wide=min(clamp(far*.005,.07,.3),min(pane.shape.x,pane.shape.y)*.3);
 let light=pane.film.rgb*4.+vec3f(.2,.26,.3);
 let shine=smoothstep(-wide*6.,0.,d);
 c+=light*(.3*shine*shine);
 c=mix(c,light*(1.+.12*wave),smoothstep(-wide*1.5,-wide*.8,d));
 c=mix(c,pane.fog.rgb,1.-exp(-pane.back.w*far));
 return vec4f(c,pane.film.w);
}
