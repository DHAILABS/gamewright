// Honey-coloured highlights and cool shadows in linear colour.
fn gw_grade(c:vec3f, uv:vec2f)->vec3f {
    let luma=dot(c,vec3f(.2126,.7152,.0722));
    let gold=smoothstep(.18,.88,luma);
    let shade=vec3f(.012,.017,.034)*(1.-gold)*(1.-.4*uv.y);
    return c*mix(vec3f(.97,1.,1.05),vec3f(1.04,1.,.95),gold)+shade;
}
