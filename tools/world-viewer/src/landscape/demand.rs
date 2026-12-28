//! Each pending palette is consumed by its first visible run. Later lights,
//! reflections and the camera share the output until the next pose update.
use super::*;
use anyhow::{Result, ensure};
use gw_assets::skin::Skin;
use std::sync::{
    Arc, Mutex, OnceLock,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

// Every version of a figure follows the same joints. Hold one palette
// until the last version that needs it has submitted or been superseded.
pub(super) type Palette = Arc<Vec<[f32; 16]>>;
/// The mesh to draw, and one that is giving way to it with how far that is.
pub(super) struct Picked {
    pub(super) level: Option<usize>,
    pub(super) before: Option<(Option<usize>, f32)>,
}
#[derive(Clone, Copy)]
struct Change {
    level: usize,
    before: usize,
    since: std::time::Instant,
}
pub(super) struct Deform {
    group: w::BindGroup,
    palette: w::Buffer,
    vertices: u32,
    rounded: bool,
    pending: Mutex<Option<Palette>>,
    last: AtomicUsize,
    shadow: AtomicUsize,
    /// Simpler versions made by the engine, and this figure's copies of them.
    source: OnceLock<Arc<figure_versions::Versions>>,
    drawn: OnceLock<figure_versions::Drawn>,
    change: Mutex<Option<Change>>,
}
impl Deform {
    pub(super) fn new(
        group: &w::BindGroup,
        palette: &w::Buffer,
        vertices: u32,
        rounded: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            group: group.clone(),
            palette: palette.clone(),
            vertices,
            rounded,
            pending: Mutex::default(),
            last: AtomicUsize::new(0),
            shadow: AtomicUsize::new(0),
            source: OnceLock::new(),
            drawn: OnceLock::new(),
            change: Mutex::default(),
        })
    }
    pub(super) fn follow(&self, versions: Arc<figure_versions::Versions>) {
        let _ = self.source.set(versions);
    }
    pub(super) fn versions(&self) -> &[StandIn] {
        self.drawn.get().map_or(&[], |d| &d.stand_ins)
    }
    /// Give the simpler versions this pose. Only one that is drawn is deformed.
    pub(super) fn pose_versions(&self, r: &Renderer, pose: Option<&Arc<skin_bounds::Pose>>, cols: &Palette) {
        let Some(source) = self.source.get() else { return };
        if self.drawn.get().is_none() && let Some(drawn) = source.draw(r, cols.len(), pose) {
            let _ = self.drawn.set(drawn);
        }
        for animator in self.drawn.get().into_iter().flat_map(|d| &d.animators) {
            animator.follow(r, cols);
        }
    }
    /// Without the count of skipped poses: most versions are skipped by design.
    pub(super) fn queue_version(&self, cols: &Palette) {
        *self.pending.lock().unwrap() = Some(cols.clone());
    }
    /// The version for a figure whose rest size is `pixels` high, and during a
    /// change the one it had and how far the new one has come. Shadows take the
    /// version after the one the camera shows.
    fn version(&self, drawn: &figure_versions::Drawn, pixels: f32, camera: bool) -> Picked {
        let levels = &drawn.stand_ins;
        if !camera {
            let level = levels.len().checked_sub(1).map(|end| self.last.load(Relaxed).min(end));
            return Picked { level, before: None };
        }
        let now = std::time::Instant::now();
        let mut change = self.change.lock().unwrap();
        let old = change.map(|c| c.level);
        let level = levels.iter().enumerate().take_while(|(i, l)| {
            let hold = match old {
                Some(old) if old > *i => 1. + figure_versions::HOLD,
                Some(_) => 1. - figure_versions::HOLD,
                None => 1.,
            };
            pixels < l.below_pixels * hold
        }).count();
        let c = change.get_or_insert(Change { level, before: level, since: now });
        if c.level != level {
            *c = Change { level, before: c.level, since: now };
        }
        self.last.store(level, Relaxed);
        let t = (now - c.since).as_secs_f32() / figure_versions::CHANGE;
        let before = (c.before != level && t < 1.).then(|| (c.before.checked_sub(1), t));
        Picked { level: level.checked_sub(1), before }
    }
    pub(super) fn queue(&self, r: &Renderer, cols: Palette) {
        if self.pending.lock().unwrap().replace(cols).is_some() {
            r.metrics.skin_skipped.set(r.metrics.skin_skipped.get() + 1);
        }
    }
    pub(super) fn clear(&self) {
        self.pending.lock().unwrap().take();
    }
    pub(super) fn pick(
        &self,
        b: &Batch,
        vp: Option<Mat4>,
        center: Vec3,
        radius: Option<f32>,
        grown: f32,
        camera: bool,
        height: u32,
    ) -> Picked {
        if b.stand_ins.is_empty() && let Some(drawn) = self.drawn.get() {
            let size = drawn.size * grown;
            let pixels = vp.map_or(f32::INFINITY, |vp| {
                let w = (vp * center.extend(1.)).w;
                let near = size * vp.row(3).truncate().length();
                if w <= near { return f32::INFINITY; }
                0.5 * size * vp.row(1).truncate().length() * height as f32 / w
            });
            return self.version(drawn, pixels, camera);
        }
        Picked { level: self.pick_given(b, vp, center, radius, camera, height), before: None }
    }
    fn pick_given(
        &self,
        b: &Batch,
        vp: Option<Mat4>,
        center: Vec3,
        radius: Option<f32>,
        camera: bool,
        height: u32,
    ) -> Option<usize> {
        let shadow = self.shadow.load(Relaxed).checked_sub(1);
        if !camera && shadow.is_some() {
            return shadow;
        }
        let vp = vp?;
        let radius = radius?;
        let w = (vp * center.extend(1.)).w;
        let slope = vp.row(3).truncate().length();
        if w <= radius * slope || !w.is_finite() {
            return None;
        }
        let extent = if camera { height } else { SUN_SIDE };
        let diameter = radius * vp.row(1).truncate().length() * extent as f32 / w;
        let old = self.last.load(Relaxed);
        let mut selected = None;
        for (i, level) in b.stand_ins.iter().enumerate() {
            if Some(i) == shadow {
                break;
            }
            let h = if !camera {
                1.
            } else if old > i {
                1.10
            } else {
                0.90
            };
            if diameter >= level.below_pixels * h {
                break;
            }
            selected = Some(i);
        }
        if camera {
            self.last.store(selected.map_or(0, |k| k + 1), Relaxed);
        }
        selected
    }
}

impl Renderer {
    /// Defer GPU deformation until a camera or a light consumes the mesh.
    /// The caller still advances motion, fitted joints and weapon sockets.
    pub fn set_skin_culling(&self, enabled: bool) {
        self.skinning.defer.set(enabled);
    }
    pub fn skin_culling(&self) -> bool {
        self.skinning.defer.get()
    }
    /// Cumulative dispatched vertices and superseded pending poses since the last trace drain.
    pub fn skin_work(&self) -> (usize, usize) {
        (
            self.metrics.skin_vertices.get(),
            self.metrics.skin_skipped.get(),
        )
    }
}

impl Batch {
    pub(super) fn actor_radius(&self) -> Option<f32> {
        self.stand_ins.iter().try_fold(self.draw_radius()?, |a, b| {
            Some(a.max(b.batch.draw_radius()?))
        })
    }
    /// Install only currently resident forms, ordered by decreasing pixel threshold.
    /// The primary may itself be a coarse fallback. Every animator must be updated
    /// from the same pose with its own checked joint mapping before drawing.
    pub fn set_skin_levels(
        &mut self,
        levels: Vec<(f32, Batch)>,
        shadow: Option<Batch>,
    ) -> Result<()> {
        let Some(d) = &self.demand else {
            anyhow::bail!("expected an animated batch")
        };
        let mut previous = f32::INFINITY;
        let mut next: Vec<StandIn> = Vec::new();
        for (limit, b) in levels {
            ensure!(
                b.demand.is_some() && b.stand_ins.is_empty() && limit > 0. && limit < previous,
                "invalid animated level or order"
            );
            previous = limit;
            next.push(StandIn {
                fade: 0.,
                batch: b,
                below_pixels: limit,
                handover: None,
            });
        }
        let slot = if let Some(b) = shadow {
            ensure!(
                b.demand.is_some() && b.stand_ins.is_empty(),
                "invalid animated shadow"
            );
            next.push(StandIn {
                fade: 0.,
                batch: b,
                below_pixels: 0.,
                handover: None,
            });
            next.len()
        } else {
            0
        };
        d.last.store(0, Relaxed);
        d.shadow.store(slot, Relaxed);
        self.stand_ins = next;
        Ok(())
    }
}

pub(super) fn flush(r: &Renderer, models: &[Batch], runs: &[VisibleRun]) {
    let mut jobs = Vec::new();
    for run in runs {
        if run.range.is_empty() {
            continue;
        }
        let Some(d) = &mesh_for(models, run).demand else {
            continue;
        };
        let Some(cols) = d.pending.lock().unwrap().take() else {
            continue;
        };
        r.upload_buffer(&d.palette, bytemuck::cast_slice(cols.as_slice()));
        r.metrics
            .skin_vertices
            .set(r.metrics.skin_vertices.get() + d.vertices as usize);
        jobs.push((&d.group, d.vertices.div_ceil(64), d.rounded));
    }
    if !jobs.is_empty() {
        // They go with the drawing that asks for them, in one hand-over.
        let poses = Animator::commands(r, jobs.into_iter());
        r.skinning.ahead.borrow_mut().push(poses);
    }
}

/// Map a canonical palette to traversal order, even when accessory nodes
/// appear before body nodes. Never map a missing or duplicate joint to root.
pub struct JointMap(Vec<usize>);
impl JointMap {
    pub fn new(source: &[&str], parents: &[Option<usize>], target: &Skin) -> Result<Self> {
        use std::collections::BTreeMap;
        let ids: BTreeMap<_, _> = source.iter().enumerate().map(|(i, &n)| (n, i)).collect();
        let target_names = target.joint_names();
        ensure!(
            source.len() == ids.len()
                && parents.len() == ids.len()
                && target_names.len() == ids.len(),
            "joint count or duplicate"
        );
        let mut seen = vec![false; ids.len()];
        let mut map = vec![];
        for name in target_names {
            let i = *ids
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("missing joint {name}"))?;
            ensure!(!seen[i], "ambiguous joint {name}");
            seen[i] = true;
            map.push(i);
        }
        for (i, p) in target.parents().iter().enumerate() {
            ensure!(
                p.map(|v| map[v]) == parents[map[i]],
                "parent mismatch for {}",
                source[map[i]]
            );
        }
        Ok(Self(map))
    }
    pub fn indices(&self) -> &[usize] {
        &self.0
    }
    pub fn palette(&self, source: &[Mat4]) -> Result<Vec<Mat4>> {
        ensure!(
            source.len() == self.0.len() && source.iter().all(|m| m.is_finite()),
            "invalid source palette"
        );
        Ok(self.0.iter().map(|&i| source[i]).collect())
    }
    pub fn check_binds(&self, source: &[Mat4], target: &Skin, tolerance: f32) -> Result<()> {
        ensure!(
            tolerance.is_finite() && tolerance >= 0.,
            "invalid bind tolerance"
        );
        let binds = target.bind_matrices();
        ensure!(binds.len() == self.0.len(), "wrong bind count");
        for (i, (a, b)) in self.palette(source)?.iter().zip(binds).enumerate() {
            ensure!(
                b.is_finite() && a.abs_diff_eq(b, tolerance),
                "bind mismatch at {i}"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn duplicate_joints_and_unusable_palettes_fail() {
        let s = Skin::default();
        assert!(JointMap::new(&["a", "a"], &[None, Some(0)], &s).is_err());
        let m = JointMap(vec![1, 0]);
        assert!(m.palette(&[Mat4::IDENTITY]).is_err());
        assert!(m.palette(&[Mat4::NAN, Mat4::IDENTITY]).is_err());
        assert_eq!(
            m.palette(&[Mat4::IDENTITY, Mat4::ZERO]).unwrap()[0],
            Mat4::ZERO
        );
    }

    #[test]
    #[ignore = "set GW_DETAIL_PROOF to the local v1 proof directory"]
    fn fitted_motion_and_shadow_union() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("GW_DETAIL_PROOF")?);
        let r = Renderer::headless_compact()?;
        r.set_skin_culling(true);
        for name in ["drowned_oarsman", "drowned_oarsman_woman"] {
            let dir = root.join(name);
            let json = |name: &str| -> Result<serde_json::Value> {
                Ok(serde_json::from_slice(&std::fs::read(dir.join(name))?)?)
            };
            let poses = json("poses.json")?;
            let frames = poses["frames"].as_array().unwrap();
            let source: Vec<_> = poses["joints"]
                .as_array()
                .unwrap()
                .iter()
                .map(|j| j.as_str().unwrap())
                .collect();
            let parents: Vec<Option<usize>> = serde_json::from_value(poses["parents"].clone())?;
            let mut levels = Vec::new();
            for role in ["close", "mid", "shadow"] {
                let mut skin = Skin::default();
                skin.append(&std::fs::read(dir.join(format!("{role}.glb")))?, |_, c| c)
                    .map_err(anyhow::Error::msg)?;
                let map = JointMap::new(&source, &parents, &skin)?;
                assert_eq!(
                    serde_json::to_value(map.indices())?,
                    json("runtime_to_source.json")?
                );
                let binds = skin.bind_matrices();
                let mut canonical = vec![Mat4::IDENTITY; binds.len()];
                for (i, &j) in map.indices().iter().enumerate() {
                    canonical[j] = binds[i];
                }
                map.check_binds(&canonical, &skin, 0.00001)?;
                canonical[0] = Mat4::ZERO;
                assert!(map.check_binds(&canonical, &skin, 0.00001).is_err());
                let n = skin.vertices.len();
                levels.push((PreparedSkin::for_mode(skin, true).upload(&r)?, map, n));
            }
            let mut animators = vec![];
            let mut actors = vec![];
            for x in [0., 18.] {
                let (_, a, mut b) = levels[0].0.instance(&r);
                let (_, a1, b1) = levels[1].0.instance(&r);
                let (_, a2, b2) = levels[2].0.instance(&r);
                b.set_skin_levels(vec![(140., b1)], Some(b2))?;
                animators.push([a, a1, a2]);
                b.place(&r, &[[x, 0., 0., 1., 0.]]);
                actors.push(b);
            }
            let before = r.skin_work().0;
            let land =
                Landscape::try_configured(&r, &[], &[], &[[&[]; 3]; 6], false, false).unwrap();
            for i in 0..frames.len() {
                let count = Animator::batch(&r, || {
                    for (who, group) in animators.iter().enumerate() {
                        let frame = &frames[(i + who) % frames.len()];
                        let src: Vec<[f32; 16]> =
                            serde_json::from_value(frame["palette"].clone()).unwrap();
                        let pose = src.iter().map(Mat4::from_cols_array).collect::<Vec<_>>();
                        for (k, a) in group.iter().enumerate() {
                            a.update(&r, &levels[k].1.palette(&pose).unwrap());
                        }
                    }
                });
                assert_eq!(count, 6);
                let start = r.skin_work().0;
                let mut sample = Sample::default();
                let camera = Camera::Walk {
                    sight: Sight {
                        eye: Vec3::new(0., 1., 4.),
                        forward: -Vec3::Z,
                    },
                    models: &actors,
                };
                land.draw_sampled(&r, None, Vec3::ZERO, camera, &mut sample, |_| {});
                assert_eq!(sample.visible_instances, 1);
                assert_eq!(r.skin_work().0 - start, levels[0].2);
                let mut stream = Stream::default();
                for _ in 0..2 {
                    let light = VisibleBatches::near(&r, &actors, Vec3::X * 18., 3., &mut stream);
                    assert_eq!(light.stand_in_instances, 1);
                }
                assert_eq!(r.skin_work().0 - start, levels[0].2 + levels[2].2);
                let vp = Mat4::orthographic_rh(-32., 32., -32., 32., 0., 150.)
                    * Mat4::look_at_rh(Vec3::Z * 80., Vec3::ZERO, Vec3::Y);
                let far = VisibleBatches::collect(
                    &r,
                    &actors,
                    vp,
                    BatchView::Camera(Barriers::default(), None),
                    SizeCull::None,
                    None,
                    &mut stream,
                );
                assert_eq!(far.stand_in_instances, 2);
                assert_eq!(
                    r.skin_work().0 - start,
                    levels[0].2 + levels[2].2 + 2 * levels[1].2
                );
            }
            println!(
                "{name} frames {} joints {} vertices {} vs eager {}",
                frames.len(),
                source.len(),
                r.skin_work().0 - before,
                2 * frames.len() * levels.iter().map(|v| v.2).sum::<usize>()
            );
            let rendered = r.readback()?;
            assert!(rendered.pixels().any(|p| p != rendered.get_pixel(0, 0)));
        }
        Ok(())
    }
}
