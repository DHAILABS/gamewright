//! Atomic working-set changes for rigid v1 models. Owners in different cells
//! share the actual mesh and material buffers. Keep this cache across travel.
use super::*;
use anyhow::{Result, ensure};
use gw_assets::{detail::Representation, queue::Queue, rigid::Painted};
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::*},
    },
};

type Key = (String, Option<u32>);
struct Charge(Arc<AtomicU64>, u64);
impl Drop for Charge {
    fn drop(&mut self) {
        self.0.fetch_sub(self.1, AcqRel);
    }
}
#[derive(Clone)]
struct Job {
    key: Key,
    source: Representation,
    charge: Arc<Charge>,
}
impl PartialEq for Job {
    fn eq(&self, b: &Self) -> bool {
        self.key == b.key
    }
}
impl Eq for Job {}
impl PartialOrd for Job {
    fn partial_cmp(&self, b: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(b))
    }
}
impl Ord for Job {
    fn cmp(&self, b: &Self) -> std::cmp::Ordering {
        self.key.cmp(&b.key)
    }
}

struct Resident {
    batch: Batch,
    reserved: u64,
    retiring: Option<Arc<AtomicBool>>,
}
struct Want {
    source: Representation,
    owners: BTreeSet<String>,
    cpu: u64,
    gpu: u64,
}

/// All byte limits are per cache. Owners are stable cell/scene IDs supplied
/// by the game. A rejected generation never removes the current visible cut.
pub struct Models {
    device: w::Device,
    cpu_limit: u64,
    gpu_limit: u64,
    cpu: Arc<AtomicU64>,
    queued: Arc<AtomicU64>,
    generation: u64,
    committed: u64,
    peak_cpu: u64,
    peak_gpu: u64,
    uploads: u64,
    evictions: u64,
    workers: Queue<Job, Painted>,
    preparing: BTreeMap<Key, Job>,
    next: BTreeMap<Key, Want>,
    live: BTreeMap<Key, Resident>,
    current: BTreeMap<Key, BTreeSet<String>>,
    visible: Vec<Batch>,
    ids: Vec<(String, Key)>,
    failure: Option<String>,
}
impl Models {
    pub fn new(r: &Renderer, cpu_limit: u64, gpu_limit: u64, workers: usize) -> Self {
        let workers = workers.clamp(1, 8);
        Self {
            device: r.device().clone(),
            cpu_limit,
            gpu_limit,
            cpu: Default::default(),
            queued: Default::default(),
            generation: 0,
            committed: 0,
            peak_cpu: 0,
            peak_gpu: 0,
            uploads: 0,
            evictions: 0,
            workers: Queue::new(workers, |job: Job| {
                crate::calm::thread();
                job.source.rigid()
            }).budget(workers * 2, vec![]),
            preparing: BTreeMap::new(),
            next: BTreeMap::new(),
            live: BTreeMap::new(),
            current: BTreeMap::new(),
            visible: vec![],
            ids: vec![],
            failure: None,
        }
    }
    /// Replaces obsolete demand. Use an empty request to release the active
    /// world when even a coarse new cut cannot overlap the previous one.
    pub fn request(
        &mut self,
        r: &Renderer,
        items: impl IntoIterator<Item = (String, Representation)>,
    ) -> Result<u64> {
        ensure!(&self.device == r.device(), "renderer generation changed");
        let mut next = BTreeMap::<Key, Want>::new();
        for (owner, source) in items {
            let (cpu, gpu) = source.rigid_budget().map_err(anyhow::Error::msg)?;
            ensure!(cpu <= self.cpu_limit, "model exceeds preparation cap");
            let key = (source.id().to_owned(), crate::paint::scenery_side(r));
            next.entry(key)
                .or_insert_with(|| Want {
                    source,
                    owners: Default::default(),
                    cpu,
                    gpu,
                })
                .owners
                .insert(owner);
        }
        let current = self.current.keys().map(|k| self.live[k].reserved);
        let additional = next
            .iter()
            .filter(|(k, _)| !self.current.contains_key(*k))
            .map(|(_, w)| w.gpu);
        let peak = current
            .chain(additional)
            .try_fold(0u64, |n, b| n.checked_add(b));
        ensure!(
            peak.is_some_and(|n| n <= self.gpu_limit),
            "active and requested cuts exceed peak budget"
        );
        self.preparing.retain(|key, job| {
            if next.contains_key(key) {
                true
            } else {
                self.workers.cancel(job);
                false
            }
        });
        self.generation += 1;
        self.next = next;
        self.failure = None;
        self.retire(r);
        Ok(self.generation)
    }
    fn retire(&mut self, r: &Renderer) {
        self.live.retain(|key, v| {
            if self.current.contains_key(key) || self.next.contains_key(key) {
                v.retiring = None;
                return true;
            }
            if let Some(flag) = &v.retiring {
                if flag.load(Acquire) {
                    self.evictions += 1;
                    return false;
                }
            } else {
                let done = Arc::new(AtomicBool::new(false));
                v.retiring = Some(done.clone());
                r.queue()
                    .on_submitted_work_done(move || done.store(true, Release));
            }
            true
        });
    }
    fn gpu(&self) -> u64 {
        self.live.values().map(|v| v.reserved).sum()
    }
    /// Advance bounded preparation and upload. Only the owning render thread
    /// publishes. An upload must fit in one frame, or the caller can increase
    /// that frame's allowance. Poll returns the published generation.
    pub fn poll(
        &mut self,
        r: &Renderer,
        mut upload_bytes: u64,
        mut max_uploads: usize,
    ) -> Result<Option<u64>> {
        ensure!(&self.device == r.device(), "renderer generation changed");
        self.device.poll(w::Maintain::Poll);
        self.workers.poll();
        self.retire(r);
        if let Some(error) = &self.failure {
            anyhow::bail!("{error}");
        }
        if self.generation == self.committed {
            return Ok(Some(self.committed));
        }
        let mut gpu = self.gpu();
        for (key, want) in &self.next {
            if self.live.contains_key(key) {
                continue;
            }
            if let Some(job) = self.preparing.get(key) {
                if max_uploads == 0 || want.gpu > upload_bytes || want.gpu > self.gpu_limit - gpu {
                    continue;
                }
                let Some(result) = self.workers.take(job) else {
                    continue;
                };
                let job = self.preparing.remove(key).unwrap();
                let result = result.map_err(anyhow::Error::msg).and_then(|model| {
                    let mut images = 0u64;
                    for image in &model.textures {
                        let [width, height] = if image.bytes.starts_with(b"DDS ") {
                            crate::paint::dds::Dds::parse(&image.bytes)?.size()
                        } else {
                            let (w, h) =
                                image::ImageReader::new(std::io::Cursor::new(&image.bytes))
                                    .with_guessed_format()?
                                    .into_dimensions()?;
                            [w, h]
                        };
                        let (mut w, mut h) = (u64::from(width), u64::from(height));
                        ensure!(w.max(h) <= 8192, "oversize image");
                        loop {
                            images += 4 * w * h;
                            if w == 1 && h == 1 {
                                break;
                            }
                            w = (w / 2).max(1);
                            h = (h / 2).max(1);
                        }
                    }
                    ensure!(
                        images <= want.source.texture_bytes(),
                        "image exceeded declared budget"
                    );
                    let mut b =
                        crate::paint::with_scenery_side(r, key.1, || Batch::painted(r, &model))?;
                    if !model.normals.is_empty() {
                        b = b.smooth(r, &model.normals).map_err(anyhow::Error::msg)?;
                    }
                    Ok(b)
                });
                let batch = match result {
                    Ok(b) => b,
                    Err(e) => {
                        self.failure = Some(e.to_string());
                        return Err(e);
                    }
                };
                let queued = self.queued.clone();
                let amount = want.gpu;
                queued.fetch_add(amount, AcqRel);
                // Keep the staging charge through completion, even on travel.
                let hold = job.charge.clone();
                r.submit(
                    r.device()
                        .create_command_encoder(&Default::default())
                        .finish(),
                );
                r.queue().on_submitted_work_done(move || {
                    drop(hold);
                    queued.fetch_sub(amount, AcqRel);
                });
                gpu += amount;
                self.peak_gpu = self.peak_gpu.max(gpu);
                self.live.insert(
                    key.clone(),
                    Resident {
                        batch,
                        reserved: amount,
                        retiring: None,
                    },
                );
                upload_bytes -= amount;
                max_uploads -= 1;
                self.uploads += 1;
            } else if want.cpu <= self.cpu_limit - self.cpu.load(Acquire) {
                let bytes = self.cpu.fetch_add(want.cpu, AcqRel) + want.cpu;
                self.peak_cpu = self.peak_cpu.max(bytes);
                let job = Job {
                    key: key.clone(),
                    source: want.source.clone(),
                    charge: Arc::new(Charge(self.cpu.clone(), want.cpu)),
                };
                self.workers.request(job.clone());
                self.preparing.insert(key.clone(), job);
            }
        }
        self.workers.poll();
        if self.next.keys().any(|k| !self.live.contains_key(k)) {
            return Ok(None);
        }
        let mut old: BTreeMap<_, _> = self.ids.drain(..).zip(self.visible.drain(..)).collect();
        self.current.clear();
        for (k, want) in &self.next {
            self.current.insert(k.clone(), want.owners.clone());
            for owner in &want.owners {
                let id = (owner.clone(), k.clone());
                let b = old
                    .remove(&id)
                    .unwrap_or_else(|| self.live[k].batch.shared_rigid());
                self.visible.push(b);
                self.ids.push(id);
            }
        }
        drop(old);
        self.committed = self.generation;
        self.retire(r);
        Ok(Some(self.committed))
    }
    pub fn batches(&self) -> &[Batch] {
        &self.visible
    }
    pub fn place(
        &mut self,
        r: &Renderer,
        owner: &str,
        digest: &str,
        placements: &[[f32; 5]],
    ) -> Result<()> {
        ensure!(&self.device == r.device(), "renderer generation changed");
        let i = self
            .ids
            .iter()
            .position(|(name, k)| name == owner && k.0 == digest)
            .ok_or_else(|| anyhow::anyhow!("uncommitted cell model"))?;
        self.visible[i].place(r, placements);
        Ok(())
    }
    pub fn report(&self) -> serde_json::Value {
        let records:Vec<_>=self.live.iter().map(|(k,v)|json!({"digest":k.0,"side":k.1,"reserved_bytes":v.reserved,
            "active_owners":self.current.get(k),"requested_owners":self.next.get(k).map(|w|&w.owners),"retiring":v.retiring.is_some()})).collect();
        json!({"requested":self.generation,"published":self.committed,"failure":self.failure,"records":records,"uploads":self.uploads,
            "evictions":self.evictions,"cpu_reserved":self.cpu.load(Acquire),"prepared_or_loading":self.preparing.len(),
            "gpu_reserved":self.gpu(),"queued_upload_reservation":self.queued.load(Acquire),
            "retiring_reserved":self.live.values().filter(|v|v.retiring.is_some()).map(|v|v.reserved).sum::<u64>(),
            "peak_cpu_reserved":self.peak_cpu,"peak_gpu_reserved":self.peak_gpu})
    }
}
impl Batch {
    fn shared_rigid(&self) -> Self {
        debug_assert!(self.demand.is_none() && self.stand_ins.is_empty());
        Self {
            source: self.source.clone(),
            scenery: self.scenery,
            casts_sun_shadow: self.casts_sun_shadow,
            groups: Default::default(),
            masks: vec![],
            cells: None,
            mesh: self.mesh.clone(),
            indices: self.indices.clone(),
            joined: self.joined,
            count: self.count,
            instances: vec![],
            placed: 0,
            range_at: None,
            spinning: false,
            sways: self.sways,
            tints: vec![],
            dimmed: vec![],
            radius: self.radius,
            pose: None,
            guest: false,
            coverage: vec![],
            haze_scale: vec![],
            changes: Default::default(),
            pose_sphere: None,
            hiding: self.hiding.clone(),
            demand: None,
            vertices: self.vertices,
            painted: self.painted.clone(),
            normals: self.normals.clone(),
            own_light: self.own_light,
            stand_ins: vec![],
            still: None,
            kept: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gw_assets::detail::Manifest;
    use std::time::{Duration, Instant};
    fn drive(cache: &mut Models, r: &Renderer, id: u64) -> Result<()> {
        let start = Instant::now();
        while cache.poll(r, 64 << 20, 1)? != Some(id) {
            ensure!(
                start.elapsed() < Duration::from_secs(25),
                "timeout {}",
                cache.report()
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
    #[test]
    #[ignore = "set GW_DETAIL_PROOF to the local v1 proof directory"]
    fn two_cells_and_reversal() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("GW_DETAIL_PROOF")?);
        let path = root.join("birch4/manifest.json");
        let m = Manifest::open(&path).map_err(anyhow::Error::msg)?;
        for compact in [true, false] {
            let r = if compact {
                Renderer::headless_compact()?
            } else {
                Renderer::headless()?
            };
            let mid = m.select("mid", compact, None).map_err(anyhow::Error::msg)?;
            let far = m
                .select("shadow", compact, None)
                .map_err(anyhow::Error::msg)?;
            let close = m
                .select("close", compact, None)
                .map_err(anyhow::Error::msg)?;
            let mut c = Models::new(&r, 80 << 20, 48 << 20, 2);
            let start = || {
                [
                    ("a".to_string(), mid.clone()),
                    ("b".to_string(), mid.clone()),
                ]
            };
            let id = c.request(&r, start())?;
            assert!(c.poll(&r, 0, 1)?.is_none());
            drive(&mut c, &r, id)?;
            assert_eq!(c.batches().len(), 2);
            assert_eq!(c.batches()[0].mesh, c.batches()[1].mesh);
            assert_eq!(c.uploads, 1);
            c.place(&r, "a", mid.id(), &[[1., 0., 0., 1., 0.]])?;
            assert_eq!(c.batches()[1].placements().count(), 0);
            let stats = crate::paint::tile_stats(&r);
            assert_eq!(stats.resident, usize::from(!compact));
            for _ in 0..4 {
                c.request(&r, [("c".into(), close.clone())])?;
                c.poll(&r, 0, 0)?;
                assert_eq!(c.batches().len(), 2);
                let rev = c.request(&r, start())?;
                drive(&mut c, &r, rev)?;
                assert_eq!(c.uploads, 1);
            }
            let temp = tempfile::tempdir()?;
            let mut doc: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
            doc["levels"][1]["uri"] = json!("bad.glb");
            doc["levels"][1]["sha256"] = json!("0".repeat(64));
            std::fs::write(temp.path().join("bad.glb"), b"bad")?;
            let bad_path = temp.path().join("bad.json");
            std::fs::write(&bad_path, serde_json::to_vec(&doc)?)?;
            let bad = Manifest::open(&bad_path)
                .unwrap()
                .select("mid", false, None)
                .unwrap();
            let id = c.request(&r, [("bad".into(), bad)])?;
            assert!(drive(&mut c, &r, id).is_err());
            assert_eq!(c.batches().len(), 2);
            assert!(c.failure.is_some());
            for _ in 0..3 {
                let id = c.request(&r, [("c".into(), far.clone())])?;
                drive(&mut c, &r, id)?;
                let id = c.request(&r, start())?;
                drive(&mut c, &r, id)?;
                r.device().poll(w::Maintain::Wait);
                c.poll(&r, 0, 0)?;
                assert_eq!(c.live.len(), 1);
                assert!(c.peak_cpu <= c.cpu_limit && c.peak_gpu <= c.gpu_limit);
            }
            println!("compact {compact} cache {}", c.report());
            let id = c.request(&r, [])?;
            drive(&mut c, &r, id)?;
            r.device().poll(w::Maintain::Wait);
            c.poll(&r, 0, 0)?;
            assert_eq!(c.gpu(), 0);
            assert_eq!(crate::paint::tile_stats(&r).resident, 0);
        }
        Ok(())
    }

    #[test]
    #[ignore = "set GW_DETAIL_PROOF to the local v1 proof directory"]
    fn fitted_roles_and_appearance() -> Result<()> {
        let root = std::path::PathBuf::from(std::env::var("GW_DETAIL_PROOF")?);
        for actor in ["drowned_oarsman", "drowned_oarsman_woman"] {
            let m = Manifest::open(root.join(actor).join("manifest.json"))
                .map_err(anyhow::Error::msg)?;
            for role in ["close", "mid", "shadow"] {
                assert!(m.select(role, true, Some("wrong")).is_err());
                let rep = m
                    .select(role, true, m.appearance_key())
                    .map_err(anyhow::Error::msg)?;
                assert!(rep.fitted("changed").is_err());
                let skin = rep
                    .fitted(m.appearance_key().unwrap())
                    .map_err(anyhow::Error::msg)?;
                assert_eq!(skin.joint_names().len(), 65);
            }
        }
        Ok(())
    }
}
