//! Shared pass layout for live timing and synchronized offscreen capture.
//! Only the offscreen benchmark waits at a completion barrier.
use serde::Serialize;
use std::cell::{Cell, RefCell};
use wgpu as w;

// Two views (planar reflection and main), each with sun, cascades, six
// faces per local light and scene colour. The HUD is drawn only once.
pub(super) const PASSES: usize = 2 * (2 + crate::landscape::FAR_CASCADES + 6 * crate::lights::SHADOWED) + 7; // HUD and nested scene intervals
const QUERIES: usize = 2 * PASSES;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum GpuPass {
    Shadow,
    Cascade,
    Local,
    Mirror,
    Scene,
    SceneReusingShadows,
    Visibility,
    Terrain,
    Models,
    Water,
    Hud,
    Scale,
    Skin,
    Copy,
}

impl GpuPass {
    pub(super) fn scene_index(passes: &[Self]) -> Option<usize> {
        passes.iter().position(|p| matches!(p, Self::Scene | Self::SceneReusingShadows))
    }
}

// A live target adds the final scale pass to the capture layout. Track the
// order actually encoded so missing passes never reuse old query results.
pub(super) fn pass_writes<'a>(
    query: &'a w::QuerySet,
    passes: &mut Vec<GpuPass>,
    pass: GpuPass,
) -> w::RenderPassTimestampWrites<'a> {
    let first = 2 * passes.len() as u32;
    passes.push(pass);
    w::RenderPassTimestampWrites {
        query_set: query,
        beginning_of_pass_write_index: Some(first),
        end_of_pass_write_index: Some(first + 1),
    }
}

#[derive(Debug, Default, Serialize)]
pub struct GpuSample {
    /// Main-view depth passes saved by sharing the reflection's maps.
    pub shadow_passes_skipped: usize,
    pub shadow_ms: Option<f64>,
    pub cascades_ms: Option<f64>,
    pub local_shadows_ms: Option<f64>,
    pub reflection_ms: Option<f64>,
    pub visibility_ms: Option<f64>,
    pub terrain_ms: Option<f64>,
    pub models_ms: Option<f64>,
    pub water_ms: Option<f64>,
    pub scene_ms: Option<f64>,
    pub post_ms: Option<f64>,
    pub hud_ms: Option<f64>,
}

impl GpuSample {
    pub(super) fn decode(ticks: &[u64], period: f64, passes: &[GpuPass]) -> Self {
        let elapsed = |i: usize, j: usize| {
            ticks
                .get(j)?
                .checked_sub(*ticks.get(i)?)
                .map(|t| t as f64 * period)
        };
        // The mirror is encoded first, after its shadow maps. Keep their
        // identities until we know whether the main view actually reused them.
        let mirror = passes.iter().rposition(|p| *p == GpuPass::Mirror);
        let shared = match mirror {
            Some(i) if passes.get(i + 1) == Some(&GpuPass::SceneReusingShadows) => &passes[..i],
            _ => &[][..],
        };
        // A missing or inverted pair invalidates the entire category.
        let sum = |pass| {
            let mut total = None;
            for (i, &kind) in passes.iter().enumerate() {
                let category = if mirror.is_some_and(|m| i <= m) { GpuPass::Mirror } else { kind };
                if category == pass {
                    total = Some(total.unwrap_or(0.) + elapsed(2 * i, 2 * i + 1)?);
                }
            }
            total
        };
        // Charge shared maps once, to the reflection. Only report zero for
        // categories actually rendered there, never for disabled passes.
        let shadow = |pass| {
            if shared.contains(&pass) {
                Some(0.)
            } else {
                sum(pass)
            }
        };
        // Scene brackets the nested intervals. Its end immediately precedes post.
        let scene = GpuPass::scene_index(passes);
        let post = scene.and_then(|i| {
            let hud = passes.iter().position(|p| *p == GpuPass::Hud)?;
            elapsed(2 * i + 1, 2 * hud)
        });
        Self {
            shadow_passes_skipped: shared.iter().filter(|p| matches!(p,
                GpuPass::Shadow | GpuPass::Cascade | GpuPass::Local)).count(),
            shadow_ms: shadow(GpuPass::Shadow),
            cascades_ms: shadow(GpuPass::Cascade),
            local_shadows_ms: shadow(GpuPass::Local),
            reflection_ms: sum(GpuPass::Mirror),
            scene_ms: scene.and_then(|i| elapsed(2 * i, 2 * i + 1)),
            post_ms: post,
            visibility_ms: sum(GpuPass::Visibility),
            terrain_ms: sum(GpuPass::Terrain),
            models_ms: sum(GpuPass::Models),
            water_ms: sum(GpuPass::Water),
            hud_ms: sum(GpuPass::Hud),
        }
    }
}

pub(crate) struct CaptureTimer {
    query: w::QuerySet,
    resolve: w::Buffer,
    read: w::Buffer,
    period: f64,
    passes: RefCell<Vec<GpuPass>>,
    pending: Cell<bool>,
}
impl CaptureTimer {
    pub fn new(device: &w::Device, queue: &w::Queue) -> Self {
        let buffer = |usage| {
            device.create_buffer(&w::BufferDescriptor {
                label: Some("Capture timestamps"),
                size: (QUERIES * 8) as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        Self {
            query: device.create_query_set(&w::QuerySetDescriptor {
                label: Some("Capture passes"),
                ty: w::QueryType::Timestamp,
                count: QUERIES as u32,
            }),
            resolve: buffer(w::BufferUsages::QUERY_RESOLVE | w::BufferUsages::COPY_SRC),
            read: buffer(w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ),
            period: queue.get_timestamp_period() as f64 / 1e6,
            passes: RefCell::new(Vec::with_capacity(PASSES)),
            pending: Cell::new(false),
        }
    }
    pub fn writes(&self, pass: GpuPass) -> w::RenderPassTimestampWrites<'_> {
        pass_writes(&self.query, &mut self.passes.borrow_mut(), pass)
    }
    pub fn resolve(&self, encoder: &mut w::CommandEncoder) {
        let count = 2 * self.passes.borrow().len() as u32;
        encoder.resolve_query_set(&self.query, 0..count, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, u64::from(count) * 8);
        self.pending.set(true);
    }
    pub fn pending(&self) -> bool {
        self.pending.get()
    }
    pub fn finish(&self, device: &w::Device) -> Option<GpuSample> {
        if !self.pending.replace(false) {
            return None;
        }
        let mut passes = self.passes.borrow_mut();
        let slice = self.read.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(w::MapMode::Read, move |status| {
            let _ = tx.send(status);
        });
        device.poll(w::Maintain::Wait);
        if !matches!(rx.recv(), Ok(Ok(()))) {
            passes.clear();
            return None;
        }
        let ticks: [u64; QUERIES] = bytemuck::pod_read_unaligned(&slice.get_mapped_range());
        self.read.unmap();
        let sample = GpuSample::decode(&ticks, self.period, &passes);
        passes.clear();
        Some(sample)
    }
}

#[test]
fn missing_passes_and_inverted_ticks_are_not_costs() {
    let sample = GpuSample::decode(
        &[2, 8, 9, 15, 18, 20],
        0.5,
        &[GpuPass::Shadow, GpuPass::Scene, GpuPass::Hud],
    );
    assert_eq!(
        (
            sample.shadow_ms,
            sample.scene_ms,
            sample.post_ms,
            sample.hud_ms
        ),
        (Some(3.), Some(3.), Some(1.5), Some(1.))
    );
    let plain = GpuSample::decode(&[4, 2, 20, 50], 1., &[GpuPass::Scene]);
    assert!(
        plain.shadow_ms.is_none()
            && plain.scene_ms.is_none()
            && plain.post_ms.is_none()
            && plain.hud_ms.is_none()
    );
}

#[test]
fn shadow_totals_exclude_gaps_and_reject_incomplete_pairs() {
    use GpuPass::*;
    let sample = GpuSample::decode(
        &[1, 3, 4, 7, 8, 9, 10, 12, 17, 21, 22, 25, 26, 25, 30, 35],
        1.,
        &[
            Mirror, Mirror, Shadow, Cascade, Cascade, Local, Local, Scene,
        ],
    );
    assert_eq!(sample.reflection_ms, Some(5.));
    assert_eq!(sample.shadow_ms, Some(1.));
    assert_eq!(sample.cascades_ms, Some(6.));
    assert_eq!(sample.local_shadows_ms, None);
    assert_eq!(sample.scene_ms, Some(5.));
    assert_eq!(sample.post_ms, None);
}

#[test]
fn shared_maps_are_charged_once_and_only_explicit_reuse_is_zero() {
    use GpuPass::*;
    let ticks = [1, 3, 4, 7, 8, 9, 10, 12, 17, 21, 22, 25, 26, 28, 30, 35];
    let passes = [Shadow, Cascade, Cascade, Local, Mirror, SceneReusingShadows, Hud, Scale];
    let capture = GpuSample::decode(&ticks, 1., &passes[..7]);
    assert_eq!(capture.shadow_passes_skipped, 4);
    assert_eq!(capture.reflection_ms, Some(12.));
    assert_eq!((capture.shadow_ms, capture.cascades_ms, capture.local_shadows_ms),
               (Some(0.), Some(0.), Some(0.)));
    assert_eq!((capture.scene_ms, capture.post_ms), (Some(3.), Some(1.)));
    let live = super::GpuTimes::decode(&ticks, &passes, 1.);
    assert_eq!(live.gpu_shadow_passes_skipped, Some(4));
    assert_eq!(live.gpu_main_ms, Some(13.));
    assert_eq!(live.cost(), Some(0.025));

    let near = GpuSample::decode(&ticks, 1., &[Shadow, Mirror, SceneReusingShadows]);
    assert_eq!(near.shadow_passes_skipped, 1);
    assert_eq!((near.shadow_ms, near.cascades_ms, near.local_shadows_ms), (Some(0.), None, None));
    let missing = GpuSample::decode(&ticks, 1., &[Shadow, Mirror, Scene]);
    assert_eq!(missing.shadow_passes_skipped, 0);
    assert_eq!(missing.shadow_ms, None);
    let separate = GpuSample::decode(&ticks, 1., &[Shadow, Mirror, Shadow, Scene]);
    assert_eq!(separate.shadow_passes_skipped, 0);
    assert_eq!((separate.reflection_ms, separate.shadow_ms), (Some(5.), Some(1.)));
}

#[test]
fn nested_scene_timestamps_preserve_post() {
    use GpuPass::*;
    let sample = GpuSample::decode(&[0,30,1,3,3,15,15,19,19,25,36,39], 0.5,
        &[Scene, Models, Terrain, Water, Models, Hud]);
    assert_eq!((sample.terrain_ms, sample.models_ms, sample.water_ms), (Some(6.),Some(4.),Some(2.)));
    assert_eq!((sample.scene_ms,sample.post_ms),(Some(15.),Some(3.)));
}
