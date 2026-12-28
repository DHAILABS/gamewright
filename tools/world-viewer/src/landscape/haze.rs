//! Distance haze alone bounds visibility for every direction. A bank or
//! layer may be dense on one ray and transparent on the adjacent one.
use super::*;
use gw_assets::blockout::{Environment,environment::HazeStop};

#[derive(Clone,Copy,Default)]
pub(crate) struct Haze<'a> {
    stops:&'a [HazeStop],
    inverse:f32,
    pub far:Option<f32>,
    pub fine:bool,
}

impl Landscape {
    pub(crate) fn limit_cover_by_haze(&mut self,eye:Vec3) {
        if self.outdoor() && self.relief.is_some() {
            self.cover.limit_by_haze(Haze::new(self.environment.as_ref().map(|p| &p.env),eye.y,true));
        }
    }
    pub(crate) fn haze_lod(&self,eye:Vec3)->Haze<'_> {
        let env=self.environment.as_ref().filter(|_|self.outdoor()).map(|p| &p.env);
        Haze::new(env,eye.y,self.relief.is_some())
    }
}
impl<'a> Haze<'a> {
    pub fn new(env:Option<&'a Environment>,height:f32,fine:bool)->Self {
        let Some(e)=env.filter(|_|fine) else {return Self {fine,..Self::default()}};
        let scale=e.haze_open.map_or(1.,|h|h.at(height));
        let stops=e.haze.as_deref().unwrap_or_default();
        // Amount need not be monotone. Only cut beyond the final crossing.
        let far=stops.last().filter(|s|s.amount>=0.98).map(|_| {
            let Some(i)=stops.iter().rposition(|s|s.amount<0.98) else {return 0.};
            let (a,b)=(stops[i],stops[i+1]);
            (a.at+(b.at-a.at)*(0.98-a.amount)/(b.amount-a.amount))*scale
        });
        Self {stops,inverse:1./scale,far,fine}
    }

    // Same curve and interpolation as haze_stop in environment.wgsl.
    pub fn amount(self,metres:f32)->f32 {
        let d=metres*self.inverse;
        let Some(mut a)=self.stops.first().copied() else {return 0.};
        if d<=a.at {return a.amount;}
        for &b in &self.stops[1..] {
            if d<=b.at {return a.amount+(b.amount-a.amount)*((d-a.at)/(b.at-a.at));}
            a=b;
        }
        a.amount
    }
    pub fn grid_distance(self,d:f32,detail:f32)->f32 {
        let base=d/detail;
        if !self.fine || base<=64. {return base;}
        base+(base-64.)*self.amount(d)*2.
    }
    pub fn model_scale(self,d:f32)->f32 {
        1./(1.+2.*self.amount(d))
    }
    pub fn hidden(self,nearest:f32)->bool {
        self.far.is_some_and(|f|nearest>=f)
    }
}

#[test]
fn haze_range_and_nonmonotone_stops() {
    let e:Environment=serde_json::from_value(serde_json::json!({
        "haze_open":{"from":0,"to":10,"scale":2},
        "haze":[{"at":0,"colour":[0,0,0],"amount":0},
                {"at":50,"colour":[0,0,0],"amount":1},
                {"at":100,"colour":[0,0,0],"amount":0.5},
                {"at":200,"colour":[0,0,0],"amount":1}]
    })).unwrap();
    let a=Haze::new(Some(&e),0.,true);
    assert!(!a.hidden(50.) && !a.hidden(195.) && a.hidden(197.));
    assert_eq!(a.amount(150.),0.75);
    assert_eq!(a.grid_distance(50.,1.),50.);
    assert!(a.grid_distance(150.,1.)>208.);
    let b=Haze::new(Some(&e),10.,true);
    assert!(!b.hidden(390.) && b.hidden(393.));
    assert_eq!(a.model_scale(150.),b.model_scale(300.));
    let off=Haze::new(Some(&e),0.,false);
    assert!(!off.hidden(500.) && off.model_scale(100.)==1.);
}
