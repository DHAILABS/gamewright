//! The same view-local cover cache serves Design Mode and level. Only
//! roots in the resident window go to Scatter. They are never markers,
//! colliders, shadow casters, or part of the plan's exported mesh.
use super::*;
use crate::landscape::{Filled, RuleBatches, Slot};
use gw_assets::blockout::{CoverClass, CoverRule, TerrainData};
use std::{collections::BTreeMap, sync::Arc};

mod art;
mod contact;
mod grow;
use art::Colours;
use grow::{Filter, Root, TILE, Tile};

#[derive(Default)]
pub(super) struct Cover {
    grower: Grower,
    /// Growing the next window on its own thread. It has the grower meanwhile.
    growing: Option<std::thread::JoinHandle<(Grower,Grown)>>,
}
type Grown = Vec<(usize,Vec<Filled>)>;
/// A rule's index, its pools and how far it reaches.
type Order = Vec<(usize,Vec<Slot>,f32)>;

#[derive(Default)]
struct Grower {
    rules: Vec<Window>,
    colours: Colours,
    water: Vec<f32>,
}
impl Grower {
    fn grow(&mut self, t: &TerrainData, eye: Vec3, order: Order) -> Grown {
        let rules = &t.cover.as_ref().unwrap().spec.rules;
        order.into_iter().filter_map(|(i,slots,reach)| {
            let items = self.rules[i].stream(t,&rules[i],&self.water,&self.colours,eye,reach)?;
            Some((i,slots.into_iter().zip(items).map(|(s,roots)| s.fill(roots,eye)).collect()))
        }).collect()
    }
}

struct Window {
    filter: Filter,
    heights: Vec<f32>,
    tiles: BTreeMap<Tile,Vec<Root>>,
    previous: Option<(Tile,f32)>,
}

/// The rules that only dress the ground with plants, which the player's choice of ground cover
/// reaches. A large rule gives a place its outline, and one with a single side is stone.
fn dresses(rule: &CoverRule) -> bool {
    rule.class != CoverClass::Large && rule.two_sided != Some(false)
}

/// How far a rule is drawn, how it thins and which share of its roots stays. `plants` is the
/// share of that distance the player has chosen for plants, 0 for none; nothing else follows it.
fn visibility(rule: &CoverRule, far: f32, detail: f32, plants: f32) -> (f32,f32,f32) {
    let (default,spread,keep) = match rule.class {
        CoverClass::Cover => (60.,0.67,detail.min(1.)),
        CoverClass::Middle => (200.,0.25,detail.sqrt().min(1.)),
        CoverClass::Large => (far,0.,1.),
    };
    let reach = if rule.draw.is_none() && rule.class==CoverClass::Large { far }
        else { (rule.draw.unwrap_or(default)*detail).min(far) };
    let reach = if dresses(rule) { reach*plants } else { reach };
    // Negative spread carries the full-density radius for short carpet.
    // No rule IDs or model names participate in LOD selection.
    let carpet = rule.plant_shading() && rule.class==CoverClass::Cover
        && rule.density>=10. && rule.draw.is_some_and(|d|d<=30.);
    (reach,if carpet { -10.*detail } else { spread },keep)
}

fn tile_at(t: &TerrainData, eye: Vec3) -> glam::IVec2 {
    let o = t.ground.origin;
    ((eye.xz()-vec2(o[0] as f32,o[1] as f32)) / TILE as f32).floor().as_ivec2()
}

impl Window {
    fn stream(&mut self, t: &TerrainData, rule: &CoverRule, water: &[f32], colours: &Colours,
              eye: Vec3, reach: f32) -> Option<Vec<Vec<[f32;crate::landscape::ROW]>>> {
        let g = &t.ground;
        let here = tile_at(t,eye);
        let key = ((here.x,here.y),reach);
        if self.previous == Some(key) { return None; }
        self.previous = Some(key);
        // Distance between the two tile boxes. The entire next frame's
        // reach is resident even if the eye walks right to the edge.
        let within = |&(x,z): &Tile| {
            let dx = here.x.abs_diff(x).saturating_sub(1) as f32;
            let dz = here.y.abs_diff(z).saturating_sub(1) as f32;
            (dx*dx+dz*dz)*(TILE*TILE) as f32 <= reach*reach
        };
        self.tiles.retain(|k,_| within(k));
        let radius = (reach/TILE as f32).ceil() as i32+1;
        let range = |n:usize,c:i32| c.saturating_sub(radius).max(0)
            ..=c.saturating_add(radius).min((n as i32-1)/TILE);
        for z in range(g.depth,here.y) {
            for x in range(g.width,here.x) {
                let k = (x,z);
                if !within(&k) { continue; }
                self.tiles.entry(k).or_insert_with(|| self.filter.tile(t,rule,water,k,colours));
            }
        }
        let mut out = vec![vec![]; self.heights.len()];
        for root in self.tiles.values().flatten() {
            // The row the plants are drawn from; its last number, the own light, stays 0.
            let mut p = [0.;crate::landscape::ROW];
            p[..root.data.len()].copy_from_slice(&root.data);
            if !rule.plant_shading() { p[11] = self.heights[root.model]; }
            out[root.model].push(p);
        }
        Some(out)
    }
}

/// Keep the rule weights, masks, scatter slots and contact bake in the same order.
/// A bad mesh can occur in many rules, so check and report each name just once.
pub(super) fn retain_models(t: &mut TerrainData, models: &Models) {
    let Some(data) = &mut t.cover else { return };
    let mut usable = HashMap::new();
    for i in (0..data.spec.rules.len()).rev() {
        let rule = &mut data.spec.rules[i];
        rule.models.retain(|id, _| *usable.entry(id.clone()).or_insert_with(|| {
            if models.skipped.contains(id) || models.unplantable.contains(id) { return false; }
            match art::meshes(models, id) {
                Ok(_) => true,
                Err(e) => {
                    eprintln!("Cover model {id}: {e:#}. Left out");
                    false
                }
            }
        }));
        let empty = rule.models.is_empty();
        if empty || Filter::new(data, i).inspect_err(|e| {
            eprintln!("Cover rule {}: {e:#}. Left out", data.spec.rules[i].id);
        }).is_err() {
            data.spec.rules.remove(i);
            data.masks.remove(i);
        }
    }
}

impl Cover {
    pub(super) fn load(r: &Renderer, terrain: Option<&TerrainData>, models: &Models) -> Result<(Self, RuleBatches)> {
        let mut batches = RuleBatches::default();
        let mut cover = Self::default();
        if let Some(t) = terrain && let Some(data) = &t.cover {
            cover.grower.colours = Colours::load(t)?;
            if data.spec.rules.iter().any(|r|r.water.is_some()) {
                cover.grower.water = grow::water_distances(t);
            }
            for (i,rule) in data.spec.rules.iter().enumerate() {
                let mut meshes = Vec::new();
                let mut heights = vec![];
                for id in rule.models.keys() {
                    let pair = art::meshes(models,id)
                        .with_context(||format!("Cover rule {} model {id}",rule.id))?;
                    heights.push(1./pair[0].iter().map(|v|v[1]).fold(0.01,f32::max));
                    meshes.push(pair);
                }
                batches.add(r,rule,&meshes)?;
                cover.grower.rules.push(Window {
                    filter: Filter::new(data,i)?, heights, tiles: BTreeMap::new(), previous: None,
                });
            }
            batches.diagnostics(r);
        }
        Ok((cover,batches))
    }

    /// Keep the plants around the eye. Another thread grows and sends a new
    /// window, and the old one is drawn until that is ready: it reaches a tile
    /// farther than the eye sees. The first window, and one far from the last,
    /// are waited for.
    pub(super) fn update(&mut self, r: &Renderer, t: &Arc<TerrainData>, batches: &mut RuleBatches,
                         eye: Vec3, detail: f32, plants: f32, cut: Option<f32>) {
        let Some(data) = &t.cover else { return; };
        let detail = detail.clamp(0.5,2.);
        let mut reaches = vec![];
        for (i,rule) in data.spec.rules.iter().enumerate() {
            if i>=batches.count() { return; }
            let (reach,spread,rank) = visibility(rule,t.distances[2],detail,plants);
            let full = visibility(rule,t.distances[2],detail,1.).0;
            batches.configure(i,reach,full,spread,rank,detail,cut);
            reaches.push(reach);
        }
        if let Some(job) = &self.growing {
            if !job.is_finished() { return; }
            self.collect(batches);
        }
        let here = tile_at(t,eye);
        let mut wait = false;
        let order: Order = self.grower.rules.iter_mut().enumerate().filter_map(|(i,w)| {
            let reach = reaches[i];
            // A rule that isn't drawn grows nothing, and starts over when it comes back.
            if reach<=0. {
                w.previous = None;
                w.tiles.clear();
                return None;
            }
            match w.previous {
                Some(((x,z),old)) if (x,z)==(here.x,here.y) && old==reach => return None,
                Some(((x,z),old)) => wait |= old!=reach || x.abs_diff(here.x)>1 || z.abs_diff(here.y)>1,
                None => wait = true,
            }
            Some((i,batches.slots(r,i),reach))
        }).collect();
        if order.is_empty() { return; }
        if wait {
            for (i,filled) in self.grower.grow(t,eye,order) { batches.publish(i,filled); }
            return;
        }
        let (t,mut grower) = (t.clone(),std::mem::take(&mut self.grower));
        self.growing = Some(r.helpers.spawn(move || {
            let grown = grower.grow(&t,eye,order);
            (grower,grown)
        }));
    }

    /// Take in a window that is being grown, so that the rules are at hand.
    pub(super) fn collect(&mut self, batches: &mut RuleBatches) {
        if let Some(job) = self.growing.take() {
            let (grower,grown) = job.join().unwrap_or_else(|e| std::panic::resume_unwind(e));
            self.grower = grower;
            for (i,filled) in grown { batches.publish(i,filled); }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn submission_count(t:&TerrainData,models:&Models,eye:Vec3,vp:glam::Mat4)->Result<(usize,usize)> {
    let data=t.cover.as_ref().unwrap();
    let colours=Colours::load(t)?;
    let water=grow::water_distances(t);
    let mut total=(0,0);
    for (i,rule) in data.spec.rules.iter().enumerate() {
        let pairs=rule.models.keys().map(|id|art::meshes(models,id)).collect::<Result<Vec<_>>>()?;
        let mut window=Window {filter:Filter::new(data,i)?,heights:vec![1.;pairs.len()],
            tiles:BTreeMap::new(),previous:None};
        let settings=visibility(rule,t.distances[2],1.,1.);
        let items=window.stream(t,rule,&water,&colours,eye,settings.0).unwrap();
        for (m,roots) in pairs.iter().zip(items) {
            let (bins,_)=RuleBatches::estimate(m,&roots,vp,eye,settings,rule.plant_shading());
            let [_,n,tris]=bins[3];
            total.0+=n;
            total.1+=tris;
        }
    }
    Ok(total)
}
