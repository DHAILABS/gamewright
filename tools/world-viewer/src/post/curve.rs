//! Four Hermite segments through five sRGB display targets. Keeping
//! the coefficients in the post uniform leaves one cubic per fragment.
const KNOTS: [f32;5] = [0., 0.05, 0.18, 0.45, 1.];

fn linear(s: f32) -> f32 {
    if s <= 0.04045 { s/12.92 } else { ((s+0.055)/1.055).powf(2.4) }
}

pub(crate) fn coefficients(display: [f32;5]) -> [[f32;4];4] {
    let y = display.map(linear);
    let dx: [f32;4] = std::array::from_fn(|i| KNOTS[i+1]-KNOTS[i]);
    let slope: [f32;4] = std::array::from_fn(|i| (y[i+1]-y[i])/dx[i]);
    // Harmonic mean of adjacent slopes, zero at a flat or turning point.
    // Use the secant at both ends. The shader eases the last tenth
    // into white so a neutral curve stays neutral from 0.45 to 0.9.
    let mut tangent = [slope[0],0.,0.,0.,slope[3]];
    for i in 1..4 {
        let (a,b) = (slope[i-1],slope[i]);
        if a*b>0. { tangent[i] = 2.*a*b/(a+b); }
    }
    std::array::from_fn(|i| {
        let change = y[i+1]-y[i];
        let a = tangent[i]*dx[i];
        let b = tangent[i+1]*dx[i];
        [y[i], a, 3.*change-2.*a-b, a+b-2.*change]
    })
}

#[test]
fn grade_curve_hits_targets_and_stays_in_each_interval() {
    for display in [[0.04,0.16,0.42,0.74,0.93], [0.002,0.027,0.21,0.64,0.97], [1.,0.,0.,1.,0.5], [0.,0.,1.,1.,1.]] {
        let y = display.map(linear);
        let mut previous = None;
        for (i,[a,b,c,d]) in coefficients(display).into_iter().enumerate() {
            let value = |t: f32| a+t*(b+t*(c+t*d));
            assert!((value(0.)-y[i]).abs()<1e-6 && (value(1.)-y[i+1]).abs()<1e-6);
            let width = KNOTS[i+1]-KNOTS[i];
            if let Some(slope) = previous { assert!(f32::abs(b/width-slope)<1e-5); }
            previous = Some((b+2.*c+3.*d)/width);
            for j in 0..=100 {
                let v = value(j as f32/100.);
                assert!(v>=y[i].min(y[i+1])-1e-6 && v<=y[i].max(y[i+1])+1e-6);
            }
        }
    }
}

#[test]
fn grade_curve_display_targets_and_highlight_shoulder() {
    // Neutral greys, unit exposure/contrast, before vignette and after
    // the output attachment's linear to sRGB conversion.
    let sample = |curve, scene: f32| {
        let x = scene.min(1.);
        let u = ((x-0.9)*10.).clamp(0.,1.);
        let x = x+(1.-x)*u*u;
        let i = KNOTS[1..4].partition_point(|&k| x>=k);
        let t = (x-KNOTS[i])/(KNOTS[i+1]-KNOTS[i]);
        let [a,b,c,d] = coefficients(curve)[i];
        let y = a+t*(b+t*(c+t*d));
        if y<=0.0031308 { 12.92*y } else { 1.055*y.powf(1./2.4)-0.055 }
    };
    let neutral = [0.,0.25,0.46,0.70,1.];
    for i in 0..=1000 {
        let x = i as f32/1000.;
        let expected = if x<=0.0031308 { 12.92*x } else { 1.055*x.powf(1./2.4)-0.055 };
        assert!((sample(neutral,x)-expected).abs()<0.01, "scene {x}");
    }
    let moor = [0.,0.06,0.30,0.72,0.96];
    for (x,target) in KNOTS.into_iter().zip(moor) {
        assert!((sample(moor,x)-target).abs()<1e-5);
    }
    assert!(sample(moor,0.99)<sample(moor,1.));
    assert!((sample(moor,0.999)-sample(moor,2.)).abs()<0.00005);
}

#[test]
fn grade_curve_shader_and_uniform_layout() {
    use naga::valid::{Capabilities, ValidationFlags, Validator};
    let src = include_str!("../post.wgsl");
    let module = naga::front::wgsl::parse_str(src).unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
    Validator::new(ValidationFlags::all(), Capabilities::all()).validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
    let (_,p) = module.global_variables.iter().find(|(_,v)| v.name.as_deref()==Some("params")).unwrap();
    let naga::TypeInner::Struct { span,.. } = module.types[p.ty].inner else { unreachable!() };
    assert_eq!(span as usize,super::PARAM_FLOATS*4);
}

// Does pale skin in full sun still show its shape and colour, and does the land below stay as it was?
#[test]
fn contrast_lifts_light_things_to_white_and_not_past_it() {
    // As `soft_end` in post.wgsl, which must read the same numbers.
    let src = include_str!("../post.wgsl");
    for part in ["let knee=max(1.-.8*(top-1.),.45);", "return (knee+over/(1.+over*(1./(1.-knee)-1./(top-knee))))/peak;",
        "c*=soft_end(max(c.r,max(c.g,c.b)));"] {
        assert!(src.contains(part), "{part}");
    }
    let shown = |contrast: f32, toned: f32| {
        let lift = |v: f32| 0.18*(v/0.18).powf(contrast);
        let (peak,top) = (lift(toned),lift(1.));
        let knee = (1.-0.8*(top-1.)).max(0.45);
        let over = peak-knee;
        if top<=1.0001 || over<=0. { return (peak,peak); }
        (peak,knee+over/(1.+over*(1./(1.-knee)-1./(top-knee))))
    };
    for contrast in [0.8,1.,1.06,1.14,1.24,1.26,1.5,2.] {
        let mut before = -1.;
        for i in 0..=1000 {
            let (peak,end) = shown(contrast,i as f32/1000.);
            assert!(end>before, "contrast {contrast}: two lights look the same at {i}");
            assert!(end<=1.00001 && end<=peak+1e-6);
            if peak<0.45 { assert_eq!(peak,end); }
            before = end;
        }
    }
    // The towns' mild contrast keeps its white: 251 of 255 where it was cut at 255.
    let (_,white) = shown(1.06,0.908);
    assert!(1.055*white.powf(1./2.4)-0.055>0.98, "{white}");
}
