//! A depth-only prediction, followed by conservative tests of *all* current
//! bounds. History is a cost heuristic only. A turn never needs a readback.
use super::*;
use crate::scene::{Bounds,frustum};
use super::FastMap as HashMap;
use std::ops::Range;

pub(crate) const FEATURES:w::Features = w::Features::MULTI_DRAW_INDIRECT.union(w::Features::INDIRECT_FIRST_INSTANCE);

#[repr(C)]
#[derive(Clone,Copy,bytemuck::Pod,bytemuck::Zeroable)]
struct Candidate {
    lo:[f32;3], history:u32,
    hi:[f32;3], offset:u32,
    count:u32, first:u32, instance:u32, indexed:u32,
}

struct Buffers {
    objects:w::Buffer, hidden:w::Buffer, args:w::Buffer, pyramid:w::Buffer, view:w::Buffer,
}
pub(super) struct Cull {
    pipelines:[w::ComputePipeline;3],
    buffers:Option<Buffers>,
}
/// The pyramid keeps the farthest depth, so it asks all four samples.
fn multisampled(source:&str)->String {
    let load="textureLoad(depth,vec2i(p),0)";
    assert!(source.contains(load));
    let [a,b,c,d]=[0,1,2,3].map(|i|format!("textureLoad(depth,vec2i(p),{i})"));
    source.replace("texture_depth_2d","texture_depth_multisampled_2d")
        .replace(load,&format!("min(min({a},{b}),min({c},{d}))"))
}
impl Cull {
    pub fn new(r:&Renderer,multisample:bool) -> Self {
        let d=r.device();
        let mut source=include_str!("visibility.wgsl").to_owned();
        if multisample {source=multisampled(&source);}
        let module=d.create_shader_module(w::ShaderModuleDescriptor {
            label:Some("visibility.wgsl"),source:w::ShaderSource::Wgsl(source.into()),
        });
        let pipelines=["seed","reduce","test_bounds"].map(|name|
            d.create_compute_pipeline(&w::ComputePipelineDescriptor {
                label:Some(name),layout:None,module:&module,entry_point:Some(name),
                compilation_options:Default::default(),cache:None,
            }));
        Self { pipelines,buffers:None }
    }
}

/// Corners of a mesh up to which equal models are drawn together, untested.
/// Drawing a model behind a hill then costs less than a draw of its own,
/// which some drivers take from the processor one at a time.
/// GW_BATCH_TRIANGLES=N sets another limit, to measure where it should lie.
fn together()->u32 {
    static LIMIT:std::sync::OnceLock<u32>=std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        if !cheaper::on("batches") {return 0;}
        let set=std::env::var("GW_BATCH_TRIANGLES").ok().and_then(|v|v.parse::<u32>().ok());
        set.unwrap_or(256).saturating_mul(3)
    })
}
/// Whether a run of placements goes as one draw. See-through surfaces are
/// sorted one placement at a time, so they never do.
fn joins(placements:usize,corners:u32,blend:bool,limit:u32)->bool {
    placements>1 && corners<=limit && !blend
}

type TileRanges = Vec<(Vec3, Vec3, Range<u32>)>;
fn tile_indices<'a>(points: &[[f32; 6]], tiles: impl IntoIterator<Item = &'a [u32]>) -> anyhow::Result<(Vec<u32>, TileRanges)> {
    let mut indices = Vec::new();
    let mut parts = Vec::new();
    for tile in tiles {
        if tile.is_empty() { continue; }
        anyhow::ensure!(tile.len() % 3 == 0, "incomplete landscape triangle");
        let mut bounds = Bounds::empty();
        for &i in tile {
            let v = points.get(i as usize).ok_or_else(|| anyhow::anyhow!("unknown landscape vertex {i}"))?;
            bounds.include(Vec3::from_slice(v));
        }
        let start = indices.len() as u32;
        indices.extend_from_slice(tile);
        parts.push((bounds.min, bounds.max, start..u32::try_from(indices.len())?));
    }
    anyhow::ensure!(!indices.is_empty(), "empty landscape mesh");
    Ok((indices, parts))
}

/// A smooth tiled batch staged beside the displayed one. Prepare bounds,
/// normals and draw ranges on the loader, then feed the device one piece
/// per picture. Only the completed batch can be drawn.
pub struct TiledUpload {
    radius: f32,
    points: std::sync::Arc<Vec<[f32; 6]>>,
    normals: std::sync::Arc<Vec<[f32; 3]>>,
    indices: Vec<u32>,
    parts: TileRanges,
    coords: Vec<[f32; 5]>,
    buffers: [Option<w::Buffer>; 4],
    sent: [usize; 4],
}
impl TiledUpload {
    pub fn prepare<'a>(
        points: std::sync::Arc<Vec<[f32; 6]>>,
        normals: std::sync::Arc<Vec<[f32; 3]>>,
        tiles: impl IntoIterator<Item = &'a [u32]>,
        compact: bool,
    ) -> anyhow::Result<Self> {
        let (indices, parts) = tile_indices(&points, tiles)?;
        anyhow::ensure!(normals.len() == points.len() && normals.iter().flatten().all(|n| n.is_finite()), "invalid landscape normals");
        let coords = if compact { Vec::new() } else {
            crate::paint::plain_uv(points.len() as u32).into_iter().map(|[u, v]| [u, v, 0., 0., 0.]).collect()
        };
        Ok(Self {
            radius: Batch::radius(&points), points, normals, indices, parts, coords,
            buffers: Default::default(), sent: [0; 4],
        })
    }

    pub fn advance(&mut self, r: &Renderer) -> Option<Batch> {
        use crate::upload::{FRAME_BYTES, buffer, write};
        use w::BufferUsages as Use;
        let mut left = FRAME_BYTES;
        let streams: [(&[u8], Use); 4] = [
            (bytemuck::cast_slice(self.points.as_slice()), Use::VERTEX),
            (bytemuck::cast_slice(self.normals.as_slice()), Use::VERTEX),
            (bytemuck::cast_slice(&self.indices), Use::INDEX),
            (bytemuck::cast_slice(&self.coords), Use::VERTEX),
        ];
        for (i, (bytes, usage)) in streams.into_iter().enumerate() {
            if bytes.is_empty() { continue; }
            let dest = self.buffers[i].get_or_insert_with(|| buffer(r.device(), bytes.len(), usage));
            if !write(r.queue(), dest, bytes, &mut self.sent[i], &mut left) { return None; }
        }
        let [vertices, normals, indices, coords] = std::mem::take(&mut self.buffers);
        let mut batch = Batch::of_buffer(vertices.unwrap(), self.points.len() as u32, self.radius);
        batch.indices = Some(indices.unwrap().into());
        batch.count = self.indices.len() as u32;
        batch.joined = true;
        batch.hiding.tiles = std::mem::take(&mut self.parts);
        if let Some(uv) = coords {
            batch.painted = Some(crate::paint::Painted::with_coordinates(r, uv, &[(0..batch.count, None)], false));
        }
        Some(batch.smooth_by(r, normals.unwrap()))
    }
}

impl Batch {
    /// One vertex and normal stream across all seams. Bounds include every
    /// corner referenced by a tile, including those shared with neighbours.
    pub fn tiled<'a>(r: &Renderer, points: &[[f32; 6]], tiles: impl IntoIterator<Item = &'a [u32]>) -> anyhow::Result<Self> {
        let (indices, parts) = tile_indices(points, tiles)?;
        let mut batch = Self::new(r, points).sharing_corners(r, &indices);
        batch.hiding.tiles = parts;
        Ok(batch)
    }

    pub(super) fn tiled_run(&self, instances: &Range<u32>) -> bool {
        !self.hiding.tiles.is_empty() && self.indices.is_some() && instances.len() == 1
            && !self.sways && !self.spinning && self.pose.is_none() && self.demand.is_none()
            && self.painted.as_ref().is_none_or(|p| !p.blend && p.sections.len() == 1
                && p.sections[0].0.start == 0 && p.sections[0].0.end >= self.count)
    }

    /// Keep adjacent visible spans together for the direct depth draws.
    pub(super) fn visible_tiles(&self, tr: glam::Affine3A, planes: &[glam::Vec4; 6],
                                mut visit: impl FnMut(Bounds, Range<u32>)) -> Vec<Range<u32>> {
        let mut spans: Vec<Range<u32>> = vec![];
        for &(lo, hi, ref span) in &self.hiding.tiles {
            let end = span.end.min(self.count);
            if span.start >= end { continue; }
            let (min, max) = detail::Body::new(tr, (lo, hi)).bounds();
            let bounds = Bounds { min, max };
            if !bounds.visible(planes) { continue; }
            visit(bounds, span.start..end);
            match spans.last_mut() {
                Some(last) if last.end == span.start => last.end = end,
                _ => spans.push(span.start..end),
            }
        }
        spans
    }
}

struct Regions {
    offset: u64,
    count: u32,
    depth: Vec<Range<u32>>,
}

pub(super) struct ModelDraws {
    // Surface depth is drawn directly before the indirect commands exist.
    pub(super) ready: std::cell::Cell<bool>,
    args:w::Buffer,
    offsets:HashMap<(u32,usize),u64>,
    regions:HashMap<u32,Regions>,
}
impl ModelDraws {
    pub fn draw(&self,pass:&mut w::RenderPass,instances:Range<u32>,section:usize,indexed:bool,corners:usize)->bool {
        if let Some(tiles) = self.regions.get(&instances.start) {
            let draws = if self.ready.get() { tiles.count as usize } else { tiles.depth.len() };
            add_work(draws, tiles.depth.iter().map(|s| s.len()).sum());
            if self.ready.get() {
                if tiles.count > 0 { pass.multi_draw_indexed_indirect(&self.args, tiles.offset, tiles.count); }
            } else {
                for span in &tiles.depth { pass.draw_indexed(span.clone(), 0, instances.clone()); }
            }
            return true;
        }
        if !self.ready.get() { return false; }
        let Some(&offset)=self.offsets.get(&(instances.start,section)) else {return false};
        add_work(instances.len(), corners * instances.len());
        if indexed {pass.multi_draw_indexed_indirect(&self.args,offset,instances.len() as u32);}
        else {pass.multi_draw_indirect(&self.args,offset,instances.len() as u32);}
        true
    }
}
/// Which of the ground's programs a run of tiles gets.
#[derive(Clone,Copy,PartialEq,Debug)]
enum Paint { General, Land, Far }

/// Where the two smaller programs give the same picture as the general one.
pub(super) struct Small {
    /// Distance from which wholly painted tiles do, or infinity.
    pub far:f32,
    /// What lamps and decals can reach. Only filled in when `far` is finite.
    pub marked:Vec<(Vec3,f32)>,
    /// What decals can reach, or None when open land needs the general program.
    pub decals:Option<Vec<(Vec3,f32)>>,
}
impl Small {
    fn paint(&self,bounds:Bounds,nearest:f32,water:bool)->Paint {
        if water {Paint::General}
        else if nearest>=self.far && plain(bounds,&self.marked) {Paint::Far}
        else if self.decals.as_ref().is_some_and(|d|plain(bounds,d)) {Paint::Land}
        else {Paint::General}
    }
}

struct PageDraw {
    page:usize, water:bool, paint:Paint, first:u32, count:u32, triangles:u32,
}
pub(crate) struct Frame<'a> {
    land:&'a Landscape,
    renderer:&'a Renderer,
    cover:Option<(Mat4,Vec3,u32)>,
    pages:Vec<PageDraw>,
    args:w::Buffer,
    pipelines:[w::ComputePipeline;3],
    groups:[w::BindGroup;3],
    dispatch:[[u32;2];3],
}

/// Spheres that hold everything the packed lamps and decals can change.
pub(super) fn reaches(lights:&[f32],stamps:&[f32])->Vec<(Vec3,f32)> {
    let lamps=lights[4..].chunks_exact(12).take(lights[0] as usize)
        .map(|l|(Vec3::from_slice(l),l[3]));
    lamps.chain(decals(stamps)).collect()
}
/// The decals alone. The same bound as stamps() in decal.wgsl.
pub(super) fn decals(stamps:&[f32])->impl Iterator<Item=(Vec3,f32)> + '_ {
    stamps[4..].chunks_exact(crate::vfx::decal::STRIDE).take(stamps[0] as usize)
        .map(|s|(Vec3::from_slice(s),(2.*s[3]*s[3]+s[7]*s[7]).sqrt()))
}
fn plain(bounds:Bounds,marked:&[(Vec3,f32)])->bool {
    marked.iter().all(|&(at,reach)|bounds.distance_squared(at)>reach*reach)
}

impl Landscape {
    pub(super) fn visibility<'a>(&'a self,r:&'a Renderer,vp:Mat4,eye:Vec3,models:&[Batch],
                                visible:&mut VisibleBatches,small:&Small)->Option<Frame<'a>> {
        self.model_draws.set(0);
        let full = self.full.as_ref()?;
        let surface = self.pages.is_empty();
        if surface {
            // Only continuous open ground, with the normal opaque prepass.
            // A cut, an editor level or a mirror retains its own pass order.
            if self.rock.frame[3] >= 0. || self.count == 0 || full.prepass.is_none()
                || full.bindings.compact || self.terrain_bands.is_some_and(|b| b[3] != 0.)
                || models.first().is_some_and(|m| m.cells.is_some()) { return None; }
        } else if self.terrain_bands.is_some() || full.zone_depth.is_none() { return None; }
        if !self.culling || self.inside_terrain
            || !r.indirect || !r.device().features().contains(FEATURES)
            || r.scene_format()==COLOR {return None;}
        let planes=frustum(vp);
        let haze=self.haze_lod(eye);
        let mut history=0u32;
        let mut pages:Vec<PageDraw>=vec![];
        let mut objects=vec![];
        for (page,mesh) in self.pages.iter().enumerate() {
            for water in [false,true] {
                for tile in mesh.tiles.iter().filter(|tile| tile.water==water) {
                    let id=history;
                    history+=1;
                    if !tile.bounds.visible(&planes) {continue;}
                    let nearest=tile.bounds.distance_squared(eye).sqrt();
                    if haze.hidden(nearest) {continue;}
                    let range=&tile.ranges[tile.lod(eye,self.detail,haze)];
                    if range.is_empty() {continue;}
                    // Split contiguous draws without changing depth order,
                    // candidate indices or visibility history.
                    let paint=small.paint(tile.bounds,nearest,water);
                    if pages.last().is_none_or(|p| p.page!=page || p.water!=water || p.paint!=paint) {
                        pages.push(PageDraw {page,water,paint,first:objects.len() as u32,count:0,triangles:0});
                    }
                    let run=pages.last_mut().unwrap();
                    run.count+=1;
                    run.triangles+=range.len() as u32/3;
                    objects.push(Candidate {
                        lo:tile.bounds.min.to_array(),hi:tile.bounds.max.to_array(),history:id,
                        offset:objects.len() as u32*5,count:range.len() as u32,
                        first:range.start,instance:0,indexed:1,
                    });
                }
            }
        }
        let tally=|kind| pages.iter().filter(|p|p.paint==kind).map(|p|p.count).sum();
        self.zone_programs.set([tally(Paint::General),tally(Paint::Land),tally(Paint::Far)]);
        if !surface && objects.is_empty() {return None;}
        let tiles=objects.len() as u32;
        let mut offsets=HashMap::default();
        let mut regions=HashMap::default();
        let limit=self.model_batches.unwrap_or_else(together);
        let mut draws=0;
        let mut offset=tiles*5;
        for (number,run) in visible.runs.iter().enumerate() {
            if run.range.is_empty() || visible.joins.has(number) {continue;}
            let batch=mesh_for(models,run);
            if batch.cells.is_some() {continue;}
            // Leave moving bounds and tiny instanced runs on the direct path.
            if surface && (batch.spinning || batch.demand.is_some() || batch.pose.is_some()) {continue;}
            let Some((local,radius))=batch.pose_sphere.or_else(||batch.radius.map(|r|(Vec3::ZERO,r))) else {continue};
            let indexed=u32::from(batch.indices.is_some());
            // The distant height field and the ranges each surround the
            // camera. Their whole-mesh spheres can never reject anything.
            if surface && batch.tiled_run(&run.range) && objects.len() + batch.hiding.tiles.len() <= 262144 {
                let instance = run.range.start;
                let tr = placement(visible.placements[instance as usize][..12].try_into().unwrap());
                let start = offset;
                let depth = batch.visible_tiles(tr, &planes, |bounds, span| {
                    objects.push(Candidate {
                        lo:bounds.min.to_array(), hi:bounds.max.to_array(), history:0, offset,
                        count:span.end-span.start, first:span.start, instance, indexed,
                    });
                    offset += 5;
                });
                let count = (offset - start) / 5;
                draws += count as usize;
                regions.insert(instance, Regions { offset: u64::from(start) * 4, count, depth });
                continue;
            }
            let mut add=|section,span:Range<u32>,blend:bool| {
                if span.is_empty() || objects.len()+run.range.len()>262144 {return;}
                // Without an offset of its own a section is drawn with the
                // whole run as its instances, in both passes.
                if (surface && !blend && span.len() <= limit as usize) || joins(run.range.len(),span.len() as u32,blend,limit) {draws+=1; return;}
                draws+=run.range.len();
                offsets.insert((run.range.start,section),offset as u64*4);
                for instance in run.range.clone() {
                    let tr:&[f32;12]=visible.placements[instance as usize][..12].try_into().unwrap();
                    if blend {
                        // See-through sections are still sorted one placement at a time.
                        offsets.insert((instance,section),offset as u64*4);
                    }
                    let center=if batch.pose_sphere.is_some() {placement(tr).transform_point3(local)}
                        else {Vec3::from_slice(tr)};
                    let r=reach(tr,radius);
                    let r=if batch.sways {self.breeze.sway_radius(r)} else {r};
                    let bounds=Bounds {min:center-r,max:center+r};
                    objects.push(Candidate {
                        lo:bounds.min.to_array(),hi:bounds.max.to_array(),history:0,offset,
                        count:span.len() as u32,first:span.start,instance,indexed,
                    });
                    offset+=4+indexed;
                }
            };
            if let Some(p)=&batch.painted {
                for (section,(span,surface)) in p.sections.iter().enumerate() {
                    add(section,span.start..span.end.min(batch.count),surface.blend);
                }
            } else {add(0,0..batch.count,false);}
        }
        self.model_draws.set(draws);
        if surface && objects.is_empty() { return None; }
        // Even a model-only dispatch binds the history array.
        let history = history.max(1);
        let cover=(self.relief.is_some() && !self.cover.is_empty()).then_some((vp,eye,offset));
        for (_,runs) in self.cover.bounds().filter(|_|cover.is_some()) {
            for b in runs {
                objects.push(Candidate {
                    lo:b.min.to_array(),hi:b.max.to_array(),history:0,offset,
                    count:u32::from(b.visible(&planes) && !haze.hidden(b.distance_squared(eye).sqrt())),first:0,instance:0,indexed:2,
                });
                offset+=1;
            }
        }
        let size=r.extent();
        let blocks=[size.width.div_ceil(32),size.height.div_ceil(32)];
        let count=objects.len() as u32;
        let d=r.device();
        let bytes=count.next_power_of_two() as u64;
        let pyramid_size=u64::from(blocks[0])*u64::from(blocks[1])*85*4;
        if pyramid_size.max(bytes*48).max(u64::from(history)*4)>d.limits().max_storage_buffer_binding_size as u64
            || count.div_ceil(64)>d.limits().max_compute_workgroups_per_dimension {return None;}
        let msaa=self.msaa.borrow();
        // OpenGL cannot read the depth of several samples.
        if msaa.enabled() && msaa.depth().is_none() {return None;}
        let mut cache=self.visibility.borrow_mut();
        let Cull { pipelines,buffers }=cache.get_or_insert_with(||Cull::new(r,msaa.enabled()));
        if buffers.as_ref().is_none_or(|b| b.objects.size()<bytes*48 || b.hidden.size()<u64::from(history)*4
                                       || b.pyramid.size()<pyramid_size) {
            use w::BufferUsages as U;
            let alloc=|size,usage| d.create_buffer(&w::BufferDescriptor {
                label:Some("zone visibility"),size,usage,mapped_at_creation:false,
            });
            *buffers=Some(Buffers {
                objects:alloc(bytes*48,U::STORAGE|U::COPY_DST),
                hidden:alloc(u64::from(history)*4,U::STORAGE),
                args:alloc(bytes*20,U::STORAGE|U::INDIRECT|U::COPY_SRC),
                pyramid:alloc(pyramid_size,U::STORAGE),
                view:alloc(80,U::UNIFORM|U::COPY_DST),
            });
        }
        let b=buffers.as_ref().unwrap();
        let mut params=[0u32;20];
        params[..16].copy_from_slice(&vp.to_cols_array().map(f32::to_bits));
        params[16..].copy_from_slice(&[size.width,size.height,count,tiles]);
        r.queue().write_buffer(&b.view,0,bytemuck::cast_slice(&params));
        r.queue().write_buffer(&b.objects,0,bytemuck::cast_slice(&objects));
        let resources=[b.view.as_entire_binding(),b.objects.as_entire_binding(),b.hidden.as_entire_binding(),
            b.args.as_entire_binding(),b.pyramid.as_entire_binding(),w::BindingResource::TextureView(msaa.depth().unwrap_or(&r.depth))];
        let group=|i:usize,bindings:&[usize]| d.create_bind_group(&w::BindGroupDescriptor {
            label:Some("zone visibility"),layout:&pipelines[i].get_bind_group_layout(0),
            entries:&bindings.iter().map(|&slot|w::BindGroupEntry {
                binding:slot as u32,resource:resources[slot].clone(),
            }).collect::<Vec<_>>(),
        });
        visible.indirect=Some(ModelDraws {ready:std::cell::Cell::new(!surface),args:b.args.clone(),offsets,regions});
        Some(Frame {land:self,renderer:r,cover,pages,args:b.args.clone(),pipelines:pipelines.clone(),
            groups:[group(0,&[0,1,2,3]),group(1,&[0,4,5]),group(2,&[0,1,2,3,4])],
            dispatch:[[tiles.div_ceil(64),1],blocks,[count.div_ceil(64),1]]})
    }
}

impl Frame<'_> {
    /// Zones predict depth from tiles. Open land already has the exact
    /// model prepass and ground, including all cutouts and MSAA samples.
    pub(crate) fn after_depth(&self) -> bool { self.pages.is_empty() }
    // Only created by a landscape with the full pipelines.
    fn full(&self) -> &super::Full { self.land.full.as_ref().unwrap() }
    pub(super) fn draw(&self,pass:&mut w::RenderPass,water:Option<bool>)->u32 {
        let mut triangles=0;
        // The depth prediction (water=None) always keeps vs_zone_depth.
        let mut bound=Paint::General;
        let bind=|pass:&mut w::RenderPass,paint| {
            let full=self.full();
            let (pipeline,group,sky)=match paint {
                Paint::General => {
                    let (p,g)=full.zone_pipeline.as_ref().unwrap();
                    (p,g,full.panorama.zone.as_ref())
                }
                Paint::Land => {
                    let (p,g,s)=full.zone_land.as_ref().unwrap();
                    (p,g,Some(s))
                }
                Paint::Far => {
                    let (p,g)=full.zone_far.as_ref().unwrap();
                    (p,g,None)
                }
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0,group,&[]);
            if let Some(sky)=sky {pass.set_bind_group(1,sky,&[]);}
        };
        for run in &self.pages {
            if water.is_some_and(|w| w!=run.water) {continue;}
            // The simple lighting has one program for all. It only wants the marked tiles apart.
            let paint=if run.paint==Paint::Land && self.full().zone_land.is_none() {Paint::General} else {run.paint};
            if water.is_some() && bound!=paint {
                bound=paint;
                bind(pass,bound);
            }
            self.send(pass,run);
            triangles+=run.triangles;
        }
        if bound!=Paint::General {bind(pass,Paint::General);}
        triangles
    }
    fn send(&self,pass:&mut w::RenderPass,run:&PageDraw) {
        let page=&self.land.pages[run.page];
        pass.set_vertex_buffer(0,page.vertices.slice(..));
        pass.set_vertex_buffer(1,page.targets.slice(..));
        pass.set_index_buffer(page.indices.slice(..),w::IndexFormat::Uint32);
        pass.multi_draw_indexed_indirect(&self.args,u64::from(run.first)*20,run.count);
    }
    /// The dry tiles that a mark can reach, with the caller's program and group.
    pub(super) fn draw_marked(&self,pass:&mut w::RenderPass) {
        self.pages.iter().filter(|run| !run.water && run.paint==Paint::General).for_each(|run| self.send(pass,run));
    }
    pub(crate) fn encode(&self,encoder:&mut w::CommandEncoder,depth:&w::TextureView,
                         start:Option<w::RenderPassTimestampWrites>,terrain:Option<w::RenderPassTimestampWrites>,
                         visibility:Option<w::RenderPassTimestampWrites>) {
        let compute=|encoder:&mut w::CommandEncoder,i:usize| {
            let mut pass=encoder.begin_compute_pass(&w::ComputePassDescriptor {
                label:Some("zone visibility"),
                timestamp_writes:if i==0 {&start} else {&visibility}.as_ref().map(|pair|
                    w::ComputePassTimestampWrites {
                        query_set:pair.query_set,
                        beginning_of_pass_write_index:if i==2 {None} else {pair.beginning_of_pass_write_index},
                        end_of_pass_write_index:if i==2 {pair.end_of_pass_write_index} else {None},
                    }),
            });
            pass.set_pipeline(&self.pipelines[i]);
            pass.set_bind_group(0,&self.groups[i],&[]);
            pass.dispatch_workgroups(self.dispatch[i][0],self.dispatch[i][1],1);
        };
        if !self.after_depth() {
            compute(encoder,0);
            let (pipeline,group)=self.full().zone_depth.as_ref().unwrap();
            let mut pass=encoder.begin_render_pass(&w::RenderPassDescriptor {
                label:Some("predicted zone depth"),color_attachments:&[],
                depth_stencil_attachment:Some(w::RenderPassDepthStencilAttachment {
                    view:depth,depth_ops:Some(w::Operations {load:w::LoadOp::Clear(0.),store:w::StoreOp::Store}),
                    stencil_ops:None,
                }),
                timestamp_writes:terrain,
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0,group,&[]);
            self.draw(&mut pass,None);
        }
        compute(encoder,1);
        compute(encoder,2);
        if let Some((vp,eye,offset))=self.cover {
            let mut at=u64::from(offset)*4;
            for (dst,runs) in self.land.cover.bounds() {
                let bytes=runs.len() as u64*4;
                encoder.copy_buffer_to_buffer(&self.args,at,dst,32,bytes);
                at+=bytes;
            }
            self.land.cover.prepare(self.renderer,vp,eye,Some(encoder));
        }
    }
}
#[test]
fn only_tiles_a_lamp_or_decal_reaches_are_marked() {
    let lamps=[crate::lights::Light::point(Vec3::new(300.,0.,0.),10.,Vec3::ONE)];
    let lights=crate::lights::pack(&lamps,Vec3::ZERO).0;
    let mut stamps=vec![0.;crate::vfx::decal::FLOATS];
    stamps[0]=1.;
    stamps[4..8].copy_from_slice(&[0.,0.,400.,3.]);
    stamps[11]=4.;
    let marked=reaches(&lights,&stamps);
    assert_eq!(marked.len(),2);
    assert_eq!(marked[0],(Vec3::new(300.,0.,0.),10.));
    assert!((marked[1].1-34_f32.sqrt()).abs()<1e-5);
    let tile=|x:f32,z:f32|Bounds {min:Vec3::new(x,-1.,z),max:Vec3::new(x+16.,1.,z+16.)};
    assert!(!plain(tile(309.,0.),&marked) && plain(tile(311.,0.),&marked));
    assert!(!plain(tile(0.,405.),&marked) && plain(tile(0.,406.),&marked));
    assert!(plain(tile(0.,0.),&[]));
}
#[test]
fn only_small_equal_opaque_models_are_drawn_together() {
    assert!(joins(2,768,false,768) && joins(500,36,false,768));
    assert!(!joins(1,36,false,768) && !joins(500,771,false,768));
    assert!(!joins(500,36,true,768) && !joins(500,3,false,0));
}
#[test]
fn visibility_shader_is_valid() {
    let src=include_str!("visibility.wgsl");
    use naga::valid::{Validator,ValidationFlags,Capabilities};
    for src in [src,&multisampled(src)] {
        let m=naga::front::wgsl::parse_str(src).unwrap_or_else(|e|panic!("{}",e.emit_to_string(src)));
        Validator::new(ValidationFlags::all(),Capabilities::all()).validate(&m)
            .unwrap_or_else(|e|panic!("{}",e.emit_to_string(src)));
    }
}
