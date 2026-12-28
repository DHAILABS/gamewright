struct Ellipse {
 @builtin(position) position:vec4f,
 @location(0) st:vec2f,
 @location(1) rgba:vec4f,
}
@vertex fn splat_vertex(@builtin(vertex_index) i:u32,
 @location(0) center:vec4f, @location(1) axes:vec4f, @location(2) color:vec4f)->Ellipse {
 let corner=vec2f(f32((0x32u>>i)&1u),f32((0x1cu>>i)&1u))*6.-3.;
 let p=center.xy+axes.xy*corner.x+axes.zw*corner.y;
 return Ellipse(vec4f(p,center.z,1.),corner,vec4f(color.rgb,center.w));
}
@fragment fn splat_pixel(v:Ellipse)->@location(0) vec4f{
 let r2=dot(v.st,v.st);
 if r2>9.{discard;}
 let weight=v.rgba.a*exp(-.5*r2);
 return vec4f(v.rgba.rgb*weight,weight);
}
