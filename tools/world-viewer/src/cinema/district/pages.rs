//! Background geometry replacement. Pages use the same material table and
//! shader layout. The caller swaps its graph only when poll returns true.
use super::*;
use gw_assets::{
    queue::{Queue, UploadBudget},
    streaming::Stream,
};
use std::{collections::BTreeSet, path::PathBuf};
struct Pending {
    key: PathBuf,
    geometry: Geometry,
    offset: usize,
}
pub struct Pages {
    stream: Stream<PathBuf, MeshData>,
    pending: Option<Pending>,
    current: Option<PathBuf>,
}
impl Pages {
    pub fn new(cache_bytes: usize) -> Self {
        let queue = Queue::new(2, |p: PathBuf| {
            let m = MeshData::read(&p).map_err(|e| e.to_string())?;
            Ok((m.vertices.len() + m.elements.len(), m))
        });
        Self {
            stream: Stream::new(queue, cache_bytes),
            pending: None,
            current: None,
        }
    }
    pub fn resident_bytes(&self) -> usize {
        self.stream.bytes()
    }
    /// Request a page. Upload at most byte_limit bytes, in four-byte units.
    /// Changing the requested path abandons staging buffers without a draw.
    pub fn poll(
        &mut self,
        scene: &mut Scene,
        plan: &Plan,
        key: &Path,
        atlas: &Atlas,
        byte_limit: usize,
        history: &mut History,
    ) -> Result<bool> {
        ensure!(
            byte_limit >= 4 && plan.instanced && scene.district.is_some(),
            "invalid page target"
        );
        if self.pending.as_ref().is_some_and(|p| p.key != key) {
            self.pending = None
        }
        let wanted = BTreeSet::from([key.to_owned()]);
        let status = self.stream.poll(&wanted, &mut UploadBudget::new(1));
        if let Some((_, err)) = status.failed {
            anyhow::bail!("geometry page: {err}")
        }
        if !status.ready {
            return Ok(false);
        }
        let m = self
            .stream
            .visible()
            .next()
            .context("missing geometry page")?
            .1;
        let indices = (m.elements.len() / 4).try_into()?;
        atlas.validate(indices)?;
        check_slots(m.required_slots, plan)?;
        if self.current.as_deref() == Some(key) {
            return Ok(true);
        }
        ensure!(
            m.elements.len().max(m.vertices.len()) as u64 <= scene.device.limits().max_buffer_size,
            "page exceeds device limit"
        );
        let staged = self.pending.get_or_insert_with(|| {
            let make = |usage, size| {
                scene.device.create_buffer(&w::BufferDescriptor {
                    label: Some("geometry page"),
                    size,
                    usage: usage | w::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            };
            Pending {
                key: key.to_owned(),
                offset: 0,
                geometry: Geometry {
                    vertex: make(w::BufferUsages::VERTEX, m.vertices.len() as u64),
                    index: make(w::BufferUsages::INDEX, m.elements.len() as u64),
                    required_slots: m.required_slots,
                },
            }
        });
        let mut remaining = byte_limit / 4 * 4;
        let mut start = 0;
        for (buf, src) in [
            (&staged.geometry.vertex, &m.vertices),
            (&staged.geometry.index, &m.elements),
        ] {
            let at = staged.offset - start;
            if at < src.len() && remaining > 0 {
                let n = remaining.min(src.len() - at);
                scene.queue.write_buffer(buf, at as u64, &src[at..at + n]);
                staged.offset += n;
                remaining -= n;
            }
            start += src.len();
            if staged.offset < start {
                return Ok(false);
            }
        }
        let page = self.pending.take().unwrap();
        self.current = Some(page.key);
        scene.geometry = page.geometry;
        scene.indices = indices;
        let g = scene.district.as_mut().unwrap();
        g.count = 0;
        g.reset.clear();
        g.offsets.clear();
        history.reset();
        Ok(true)
    }
}
