//! Share Scatter's pipelines, instance layout and one dispatch pass across
//! all the models in all rules. Only diagnostics read back draw arguments.
use super::*;

#[derive(Default)]
pub(crate) struct RuleBatches {
    rules: Vec<(String,Vec<Scatter>)>,
    stats: bool,
    queries: Option<w::QuerySet>,
    passes: Cell<u8>,
}

/// One model's pool on its way through another thread.
pub(crate) struct Slot {
    device: w::Device,
    queue: w::Queue,
    may_compute: bool,
    radius: f32,
    /// Plants are drawn nearest first.
    near_first: bool,
    capacity: usize,
    output: w::Buffer,
    gpu: Option<Compute>,
    spare: Option<(w::Buffer,w::BindGroup)>,
}
pub(crate) struct Filled {
    slot: Slot,
    items: Vec<[f32;crate::landscape::ROW]>,
    runs: Vec<crate::scene::Bounds>,
}

impl Slot {
    /// Send these roots to the buffer that is not being drawn from. The pool
    /// grows to a high water mark.
    pub(crate) fn fill(mut self, mut roots: Vec<[f32;crate::landscape::ROW]>, eye: Vec3) -> Filled {
        // The queue is locked while it copies, so no piece may be large.
        const PIECE: usize = 256*1024/(4*crate::landscape::ROW);
        if roots.len()>262144 {
            // Guard against a dense rule accidentally given an island-wide reach.
            roots.select_nth_unstable_by(262144,|a,b| a[12].total_cmp(&b[12]));
            roots.truncate(262144);
        }
        if self.near_first { roots = near_first(roots,eye); }
        if roots.len()>self.capacity {
            self.capacity = roots.len().next_power_of_two();
            (self.output,self.gpu) = Scatter::buffers(&self.device,self.may_compute,self.capacity,
                self.gpu.as_ref().map(|g| &g.pipe));
            self.spare = None;
        } else if let Some(g) = &mut self.gpu && !roots.is_empty() {
            let (input,group) = self.spare.take().unwrap_or_else(|| {
                let input = self.device.create_buffer(&w::BufferDescriptor {
                    label: Some("ground cover input"),
                    size: g.input.size(),
                    usage: g.input.usage(),
                    mapped_at_creation: false,
                });
                let group = Scatter::group(&self.device,&g.pipe,[&g.params,&input,&self.output,&g.args]);
                (input,group)
            });
            self.spare = Some((std::mem::replace(&mut g.input,input),std::mem::replace(&mut g.group,group)));
        }
        // The streamer publishes in tile order. Group nearby roots
        // without changing rank, placement order or the instance ABI.
        let mut runs = vec![];
        if let Some(g) = &self.gpu {
            for (i,piece) in roots.chunks(PIECE).enumerate() {
                self.queue.write_buffer(&g.input,(i*PIECE*4*crate::landscape::ROW) as u64,bytemuck::cast_slice(piece));
            }
            runs.extend(roots.chunks(RUN).map(|run| {
                let mut bounds=crate::scene::Bounds::empty();
                for p in run {
                    let at=Vec3::from_slice(p);
                    let radius=self.radius*p[3];
                    bounds.include(at-radius);
                    bounds.include(at+radius);
                }
                bounds
            }));
        }
        Filled { slot: self, items: roots, runs }
    }
}

/// A pipeline and what it reads from the scene.
type Pipe<'a> = (&'a w::RenderPipeline,&'a w::BindGroup);

impl RuleBatches {
    pub(crate) fn is_empty(&self) -> bool { self.rules.is_empty() }
    pub(crate) fn count(&self) -> usize { self.rules.len() }
    #[cfg(test)]
    pub(crate) fn limits(&self) -> Vec<f32> { self.rules.iter().flat_map(|(_,v)|v).map(|s|s.limit).collect() }
    #[cfg(test)]
    pub(crate) fn roots(&self) -> Vec<(&[[f32;crate::landscape::ROW]],usize)> {
        self.rules.iter().flat_map(|(_,v)|v).map(|s|(s.items.as_slice(),s.runs.len())).collect()
    }

    pub(crate) fn add(&mut self, r: &Renderer, rule: &gw_assets::blockout::CoverRule, meshes: &[[Vec<[f32;6]>;2]])
        -> anyhow::Result<()>
    {
        let mut batches: Vec<Scatter> = vec![];
        for pair in meshes {
            let shared = batches.first().or_else(|| self.rules.first()?.1.first())
                .and_then(|s| s.gpu.as_ref()).map(|g| &g.pipe);
            let mut s = Scatter::with_pipeline(r,[&pair[0],&pair[1]],64,1.,1.,shared)
                .map_err(anyhow::Error::msg)?;
            if rule.plant_shading() {
                s.plant = Some(plant::Plant::new(r,pair,rule));
            }
            batches.push(s);
        }
        self.rules.push((rule.id.clone(),batches));
        Ok(())
    }

    pub(crate) fn diagnostics(&mut self, r: &Renderer) {
        self.stats = std::env::var("GW_COVER_STATS").as_deref() == Ok("1");
        let count = self.rules.len()*8;
        if self.stats && (1..=4096).contains(&count)
            && r.device().features().contains(w::Features::TIMESTAMP_QUERY_INSIDE_PASSES)
        {
            self.queries = Some(r.device().create_query_set(&w::QuerySetDescriptor {
                label: Some("cover rules"), ty: w::QueryType::Timestamp, count: count as u32,
            }));
        }
    }

    /// What another thread needs to fill the pools of one rule.
    pub(crate) fn slots(&self, r: &Renderer, rule: usize) -> Vec<Slot> {
        self.rules[rule].1.iter().map(|s| Slot {
            device: r.device().clone(), queue: r.queue().clone(),
            may_compute: Scatter::may_compute(r),
            radius: s.radius, capacity: s.capacity,
            near_first: s.plant.is_some() && cheaper::on("plant-order"),
            output: s.output.clone(), gpu: s.gpu.clone(), spare: s.spare.clone(),
        }).collect()
    }

    /// Draw from the pools that `Slot::fill` made. Replace only when the tile
    /// window changes, keeping the meshes and compute pipeline alive.
    pub(crate) fn publish(&mut self, rule: usize, filled: Vec<Filled>) {
        let mut old = vec![];
        for (s,f) in self.rules[rule].1.iter_mut().zip(filled) {
            let Slot { capacity,output,gpu,spare,.. } = f.slot;
            (s.capacity,s.output,s.gpu,s.spare) = (capacity,output,gpu,spare);
            s.runs = f.runs;
            old.push(std::mem::replace(&mut s.items,f.items));
        }
        crate::paint::free(old);
    }

    /// `reach` is where the rule's plants end, `full` where they end as authored.
    pub(crate) fn configure(&mut self, rule: usize, reach: f32, full: f32, spread: f32, rank: f32,
                            detail: f32, cut: Option<f32>) {
        for s in &mut self.rules[rule].1 {
            s.limit = reach;
            s.thins = full;
            s.split = (s.radius*24.).clamp(8.,64.)*detail;
            s.cover = [if s.plant.is_some() {2.} else {1.},spread,rank,cut.unwrap_or(f32::MAX)];
        }
    }

    // Called after per-frame rule configuration. Keep the resident window
    // unchanged when the camera climbs through a haze_open band.
    pub(crate) fn limit_by_haze(&mut self,haze:haze::Haze) {
        for s in self.rules.iter_mut().flat_map(|(_,v)|v) {
            if let Some(far)=haze.far {(s.limit,s.thins)=(s.limit.min(far),s.thins.min(far));}
            s.split*=haze.model_scale(s.split);
        }
    }

    pub(crate) fn bounds(&self)->impl Iterator<Item=(&w::Buffer,&[crate::scene::Bounds])> {
        self.rules.iter().flat_map(|(_,v)|v).filter_map(|s|
            (!s.runs.is_empty() && s.limit>0.).then_some((&s.gpu.as_ref()?.args,s.runs.as_slice())))
    }

    pub(crate) fn prepare(&self, r: &Renderer, vp: Mat4, eye: Vec3,
                          after_depth:Option<&mut w::CommandEncoder>) {
        self.passes.set(0);
        let compute = self.rules.iter().flat_map(|(_,v)| v).any(|s| s.gpu_driven() && !s.is_empty());
        let delayed=after_depth.is_some();
        let mut encoder = (compute && !delayed).then(|| r.device().create_command_encoder(&Default::default()));
        {
            let mut pass = after_depth.or(encoder.as_mut()).map(|e| e.begin_compute_pass(&Default::default()));
            for (i,(_,batches)) in self.rules.iter().enumerate() {
                let timing = self.timer(i,0).filter(|_| compute);
                if let (Some((q,j)),Some(p)) = (timing,pass.as_mut()) { p.write_timestamp(q,j); }
                for s in batches { s.gather(r,vp,eye,Breeze::default(),delayed,pass.as_mut()); }
                if let (Some((q,j)),Some(p)) = (timing,pass.as_mut()) { p.write_timestamp(q,j+1); }
            }
        }
        if compute {self.passes.set(1);}
        if let Some(e) = encoder {
            r.queue().submit([e.finish()]);
        }
    }

    // Keep only issued stages in the resolved prefix. An unused timestamp
    // (e.g. GL depth fallback on Vulkan) has no completion to wait for.
    fn offset(&self, rule: usize, stage: usize) -> usize {
        let prior = (self.passes.get() & ((1<<stage)-1)).count_ones() as usize;
        (prior*self.rules.len()+rule)*2
    }

    fn timer(&self, rule: usize, stage: usize) -> Option<(&w::QuerySet,u32)> {
        Some((self.queries.as_ref()?,self.offset(rule,stage) as u32))
    }

    pub(crate) fn draw(&self, pass: &mut w::RenderPass, stage: usize,
                       legacy: Pipe, plants: Option<([&w::RenderPipeline;2],&w::BindGroup)>) {
        self.passes.set(self.passes.get() | (1<<stage));
        for (i,(_,batches)) in self.rules.iter().enumerate() {
            let timing = self.timer(i,stage);
            if let Some((q,j)) = timing { pass.write_timestamp(q,j); }
            // New opaque rules write depth in their colour pass, unless they
            // have a depth step. Legacy rules always need the same dithered
            // depth and colour pair.
            let pipe = match &batches[0].plant {
                Some(plant) => plants.map(|(pair,group)| (pair[plant.both as usize],group)),
                None => Some(legacy),
            };
            if let Some((pipeline,group)) = pipe {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0,group,&[]);
                for s in batches { s.draw(pass); }
            }
            if let Some((q,j)) = timing { pass.write_timestamp(q,j+1); }
        }
    }

    // Opt-in and synchronous for single-eye captures. Normal frames never
    // wait for a counter. Count colour submissions, including both LODs
    // during a crossfade, and time compute, depth and colour separately.
    pub(crate) fn report(&self, r: &Renderer) {
        if !self.stats { return; }
        let d = r.device();
        let batches = || self.rules.iter().flat_map(|(_,v)|v);
        let bytes = self.rules.len() as u64*64;
        let read = d.create_buffer(&w::BufferDescriptor {
            label: Some("cover counters"), size: bytes + batches().count() as u64*32,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ, mapped_at_creation:false,
        });
        let mut cmd = d.create_command_encoder(&Default::default());
        if let Some(q) = &self.queries {
            let resolve = d.create_buffer(&w::BufferDescriptor {
                label: Some("cover timestamps"), size: bytes, mapped_at_creation:false,
                usage: w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC,
            });
            let count = self.passes.get().count_ones()*self.rules.len() as u32*2;
            if count>0 {
                cmd.resolve_query_set(q,0..count,&resolve,0);
                cmd.copy_buffer_to_buffer(&resolve,0,&read,0,count as u64*8);
            }
        }
        for (j,s) in batches().enumerate() {
            if !s.is_empty() && let Some(g) = &s.gpu {
                cmd.copy_buffer_to_buffer(&g.args,0,&read,bytes+j as u64*32,32);
            }
        }
        r.queue().submit([cmd.finish()]);
        read.slice(..).map_async(w::MapMode::Read,|_| {});
        d.poll(w::Maintain::Wait);
        let data = read.slice(..).get_mapped_range();
        let times: &[u64] = bytemuck::cast_slice(&data[..bytes as usize]);
        let args: &[u32] = bytemuck::cast_slice(&data[bytes as usize..]);
        let mut j = 0;
        for (i,(id,models)) in self.rules.iter().enumerate() {
            let (mut instances,mut triangles) = (0u64,0u64);
            for s in models {
                if !s.is_empty() {
                    for k in 0..2 {
                        let n = if s.gpu_driven() { args[8*j+4*k+1] } else { s.counts.get()[k] };
                        instances += n as u64;
                        triangles += n as u64*(s.meshes[k].count/3) as u64;
                    }
                }
                j+=1;
            }
            let mut timing = "gpu_ms=unavailable".to_owned();
            if self.queries.is_some() {
                let ms = |k:usize| {
                    if self.passes.get() & (1<<k)==0 { return 0.; }
                    let p = self.offset(i,k);
                    times[p+1].saturating_sub(times[p]) as f64*r.queue().get_timestamp_period() as f64/1e6
                };
                timing = format!("gpu_ms={:.4} gather={:.4} depth={:.4} colour={:.4}",
                    ms(0)+ms(1)+ms(2)+ms(3),ms(0),ms(1)+ms(3),ms(2));
            }
            eprintln!("cover {id} instances={instances} triangles={triangles} {timing}");
        }
    }
}

/// Roots in one run stand close together and share one visibility word.
const RUN: usize = 32;

// Whole runs of roots, nearest the eye first. Solid plants write depth and
// colour together, so a near one saves the light of those behind it. The window
// is published anew for every tile the eye crosses, which keeps the order
// right to within a tile. A short last run stays last: runs are found by index.
fn near_first(roots: Vec<[f32;crate::landscape::ROW]>, eye: Vec3) -> Vec<[f32;crate::landscape::ROW]> {
    let (runs,rest) = roots.as_chunks::<RUN>();
    let mut order: Vec<_> = runs.iter().enumerate().map(|(i,run)| {
        let near = run.iter().map(|p| Vec3::from_slice(p).distance_squared(eye)).fold(f32::MAX,f32::min);
        (near,i)
    }).collect();
    order.sort_unstable_by(|a,b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut out = Vec::with_capacity(roots.len());
    for (_,i) in order { out.extend_from_slice(&runs[i]); }
    out.extend_from_slice(rest);
    out
}

// The solid pass submits each root just once. Stagger mesh switches by
// rank, then sink the last few percent of each root into the colour map.
fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.,1.);
    t*t*(3.-2.*t)
}

// `thins` is the reach as authored and `limit` where the plants end now.
/// Where along its reach a carpet begins to melt out: two thirds of the way at the authored reach,
/// and earlier the shorter a player's setting draws it, or its end shows as an edge (at Low from
/// 4 of 9 metres). Mirrored in scatter.wgsl.
fn melts_from(limit: f32, thins: f32) -> f32 {
    2./3. - 0.36*(1.-(limit/thins).min(1.))
}

fn melt(distance: f32, limit: f32, thins: f32) -> f32 {
    let from = melts_from(limit,thins);
    smooth((distance/limit-from)/(1.-from))
}

fn density(distance: f32, limit: f32, spread: f32, thins: f32) -> f32 {
    let keep = if spread<0. {
        1.-0.75*smooth((distance/(-spread)-1.)/1.2)
    } else {
        1.-spread*smooth((distance/thins-0.25)*2.)
    };
    keep*(1.-melt(distance,limit,thins))
}

pub(super) fn plant_lod(p: &mut [f32;crate::landscape::ROW], cfg: [f32;4], distance: f32, limit: f32,
                        split: f32, thins: f32) -> Option<usize> {
    let rank = p[12];
    if p[1]>cfg[3] || rank>=cfg[2] || distance>=limit { return None; }
    let keep = density(distance,limit,cfg[1],thins);
    let margin = (keep-rank/cfg[2]) / (1.-keep).max(0.001);
    if margin<=0. { return None; }
    let switch = if cfg[1]<0. { -cfg[1]*1.2 } else { split*p[3] };
    let jitter = (rank*127.).fract();
    let lod = usize::from(distance>=switch*(0.8+0.2*jitter));
    p[12] = melt(distance,limit,thins);
    p[3] *= smooth(margin*12.);
    Some(lod)
}

// CPU fallback, mirrored in scatter.wgsl. Rank is constant for the life
// of a root. Each root has its own smooth final fifth of visibility.
pub(super) fn masks(p: [f32;crate::landscape::ROW], cfg: [f32;4], distance: f32, limit: f32, split: f32,
    thins: f32) -> [Option<f32>;2]
{
    let reach = (thins*(1.-cfg[1]*p[12]*p[12])).min(limit);
    if p[1]>cfg[3] || p[12]>=cfg[2] || distance>=reach { return [None,None]; }
    let fade = |end:f32| {
        let t = ((distance/end-0.8)*5.).clamp(0.,1.);
        t*t*(3.-2.*t)
    };
    let split = (split*p[3]).min(reach*0.78);
    if distance>=split { return [None,Some(-1.-fade(reach))]; }
    let t = fade(split);
    [Some(-1.-t),(t>0.).then_some(-3.-t)]
}

#[cfg(test)]
impl RuleBatches {
    // The CPU fallback's exact submission count, without allocating a device.
    pub(crate) fn estimate(meshes: &[Vec<[f32;6]>;2], roots: &[[f32;crate::landscape::ROW]], vp: Mat4,
                           eye: Vec3, visibility: (f32,f32,f32), plant: bool) -> ([[usize;3];4],f32) {
        let planes = crate::scene::frustum(vp).map(|p| p/p.truncate().length());
        let radius = meshes.iter().map(|m|Batch::radius(m)).fold(0.,f32::max);
        let split = (radius*24.).clamp(8.,64.);
        let (limit,spread,rank) = visibility;
        let mut counts = [[0;3];4];
        let mut area = 0.;
        for mut p in roots.iter().copied() {
            let at = Vec3::from_slice(&p);
            if !intersects_radius(&planes,at,radius*p[3]) { continue; }
            let d = eye.distance(at);
            let keep = if plant {
                let lod = plant_lod(&mut p,[2.,spread,rank,f32::MAX],d,limit,split,limit);
                [0,1].map(|i|(lod==Some(i)).then_some(0.))
            } else {
                masks(p,[1.,spread,rank,f32::MAX],d,limit,split,limit)
            };
            for (bin,range) in counts.iter_mut().zip([10.,15.,22.,limit]) {
                if d<=range && d<=limit { bin[0]+=1; }
            }
            for i in 0..2 {
                if keep[i].is_some() {
                    // Approximate fragment load without drawing pixels. Sum
                    // projected triangle areas before depth or dither. Ignore
                    // triangles crossing the near plane, include edge spill.
                    let q = glam::Quat::from_slice(&p[4..8]);
                    for tri in meshes[i].chunks_exact(3) {
                        let points = [0,1,2].map(|k| {
                            let pos = at+q*Vec3::from_slice(&tri[k])*p[3];
                            vp*pos.extend(1.)
                        });
                        if points.iter().any(|v|v.z<=0.) { continue; }
                        let [a,b,c] = points.map(|v|glam::vec2(v.x,v.y)/v.w);
                        if a.min(b).min(c).max_element()>1. || a.max(b).max(c).min_element()< -1. {
                            continue;
                        }
                        area += (b-a).perp_dot(c-a).abs()/8.;
                    }
                    for (bin,range) in counts.iter_mut().zip([10.,15.,22.,limit]) {
                        if d<=range {
                            bin[1]+=1;
                            bin[2]+=meshes[i].len()/3;
                        }
                    }
                }
            }
        }
        (counts,area)
    }
}

#[cfg(test)]
mod cover {
    use super::*;
    #[test]
    fn fades_overlap_and_rank_is_stable() {
        let mut p = [0.;crate::landscape::ROW];
        p[3] = 1.;
        let check = |p,rank,d| masks(p,[1.,0.5,rank,100.],d,60.,20.,60.);
        assert_eq!(check(p,1.,0.),[Some(-1.),None]);
        let [Some(near),Some(far)] = check(p,1.,18.) else { panic!() };
        assert!((near+1.5).abs()<0.001 && (near-far-2.).abs()<0.001);
        assert_eq!(check(p,1.,20.),[None,Some(-1.)]);
        assert!((check(p,1.,54.)[1].unwrap()+1.5).abs()<0.001);
        assert_eq!(check(p,1.,60.),[None,None]);
        p[12] = 0.8;
        assert_eq!(check(p,0.5,0.),[None,None]);
        assert_eq!(check(p,1.,44.),[None,None]);
        assert!(check(p,1.,5.)[0].is_some());
        p[1] = 101.;
        assert_eq!(check(p,1.,5.),[None,None]);
    }

    #[test]
    fn carpet_and_ring() {
        assert_eq!(density(10.,22.,-10.,22.),1.);
        assert!((density(22.,30.,-10.,30.)-0.22).abs()<0.01);
        for (limit,spread) in [(22.,-10.),(60.,0.67),(200.,0.25)] {
            let mut last = 1.;
            for step in 0..=100 {
                let d = limit*step as f32/100.;
                let keep = density(d,limit,spread,limit);
                assert!(keep<=last);
                last = keep;
                let mut submitted = 0;
                for k in 0..1000 {
                    let mut p = [0.;crate::landscape::ROW];
                    p[3] = 1.;
                    p[12] = k as f32/1000.;
                    if plant_lod(&mut p,[2.,spread,1.,100.],d,limit,20.,limit).is_some() {
                        submitted+=1;
                        assert!((0.0..=1.).contains(&p[3]));
                        assert!((0.0..=1.).contains(&p[12]));
                    }
                }
                assert!((submitted as f32-keep*1000.).abs()<=1.01);
            }
            assert_eq!(last,0.);
        }
    }

    #[test]
    fn a_nearer_end_leaves_the_plants_before_it_as_thick() {
        // A short carpet and a moor rule, drawn to 0.6 and 0.4 of their reach.
        for (full,spread) in [(22.,-10.),(61.,0.67),(96.,0.25)] {
            for share in [0.6,0.4] {
                let limit = full*share;
                // Up to where the soft end begins all is as at the full reach.
                for step in 0..=100 {
                    let d = limit*melts_from(limit,full)*step as f32/100.;
                    assert_eq!(density(d,limit,spread,full),density(d,full,spread,full),"{full} {share} {d}");
                }
                assert_eq!(density(limit,limit,spread,full),0.);
                assert!(density(limit*0.9,limit,spread,full)>0.);
            }
        }
    }

    #[test]
    fn near_runs_come_first_and_stay_whole() {
        let eye = Vec3::new(5.,2.,-3.);
        // Seven runs scattered over the ground and a short one, as published.
        let place = [90.,10.,50.,0.,70.,30.,20.,1.];
        let roots: Vec<[f32;crate::landscape::ROW]> = (0..7*RUN+5).map(|i| {
            let mut p = [0.;crate::landscape::ROW];
            p[0] = place[i/RUN]+(i%RUN) as f32*0.1;
            p[12] = i as f32;
            p
        }).collect();
        let sorted = near_first(roots.clone(),eye);
        let runs: Vec<_> = sorted.chunks(RUN).map(|run| {
            assert!(run.windows(2).all(|w| w[1][12]==w[0][12]+1.),"a run was split");
            run[0][12] as usize/RUN
        }).collect();
        assert_eq!(runs,[3,1,6,5,2,4,0,7]);
        let mut back = sorted;
        back.sort_unstable_by(|a,b| a[12].total_cmp(&b[12]));
        assert_eq!(back,roots);
        assert_eq!(near_first(roots[..5].to_vec(),eye),roots[..5]);
    }

    /// The scene's layout shows the vertex step the camera, the shadow
    /// sampler, both lamp cubes, the lamp cells and the daylight. A lookup of
    /// anything else at a plant's corner would fail when the scene is built.
    #[test]
    fn lit_corners_read_what_the_vertex_step_may() {
        use naga::valid::{Validator,ValidationFlags,Capabilities};
        let w::ShaderSource::Wgsl(src) = crate::landscape::shader().source else { unreachable!() };
        let module = naga::front::wgsl::parse_str(&src).unwrap();
        let info = Validator::new(ValidationFlags::all(),Capabilities::all()).validate(&module).unwrap();
        let mut checked = 0;
        for (i,e) in module.entry_points.iter().enumerate() {
            if !e.name.starts_with("vs_plant") { continue; }
            checked += 1;
            let uses = info.get_entry_point(i);
            for (handle,g) in module.global_variables.iter() {
                if !uses[handle].is_empty() && let Some(b) = &g.binding {
                    assert!(b.group==0 && [0,2,7,8,9,14].contains(&b.binding),
                        "{} reads group {} binding {}",e.name,b.group,b.binding);
                }
            }
        }
        assert_eq!(checked,3);
    }

    #[test]
    fn validate_scatter_and_landscape_shaders() {
        use naga::valid::{Validator,ValidationFlags,Capabilities};
        let w::ShaderSource::Wgsl(src) = crate::landscape::shader().source else { unreachable!() };
        for code in [include_str!("../scatter.wgsl"),src.as_ref()] {
            let module = naga::front::wgsl::parse_str(code)
                .unwrap_or_else(|e| panic!("{}",e.emit_to_string(code)));
            Validator::new(ValidationFlags::all(),Capabilities::all()).validate(&module)
                .unwrap_or_else(|e| panic!("{}",e.emit_to_string(code)));
        }
    }
}
