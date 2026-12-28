use std::fs;
use std::path::PathBuf;

use crate::atlas::{AtlasLayout, CopyGroup, PackedChart, PartUvMetrics};
use crate::bake::{AtlasTexel, BakedAtlasMasks};

// Slice 35 (MWMASK04): charts changed (weights, hidden faces, bevels, turned charts).
const CACHE_MAGIC: &[u8; 8] = b"MWMASK04";
const MAX_DISK_CACHE_FILES: usize = 16;

/// Resolve the directory used for cross-process look mask caching.
/// Honours `MESHWRIGHT_LOOK_CACHE` when set; defaults to `<temp_dir>/meshwright_look_cache`.
/// Set `MESHWRIGHT_LOOK_CACHE=0` or `off` to disable disk caching.
pub fn look_cache_dir() -> Option<PathBuf> {
    if let Ok(val) = std::env::var("MESHWRIGHT_LOOK_CACHE") {
        let trimmed = val.trim();
        if trimmed.is_empty()
            || trimmed == "0"
            || trimmed.eq_ignore_ascii_case("off")
            || trimmed.eq_ignore_ascii_case("none")
        {
            return None;
        }
        return Some(PathBuf::from(trimmed));
    }
    Some(std::env::temp_dir().join("meshwright_look_cache"))
}

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new(cap: usize) -> Self {
        Self {
            buf: Vec::with_capacity(cap),
        }
    }
    fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn i32(&mut self, v: i32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn usize(&mut self, v: usize) {
        self.u64(v as u64);
    }
    fn f32(&mut self, v: f32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn f64(&mut self, v: f64) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    fn str(&mut self, s: &str) {
        let b = s.as_bytes();
        self.u32(b.len() as u32);
        self.buf.extend_from_slice(b);
    }
    fn f32_slice(&mut self, s: &[f32]) {
        self.u32(s.len() as u32);
        for &x in s {
            self.f32(x);
        }
    }
    fn i32_slice(&mut self, s: &[i32]) {
        self.u32(s.len() as u32);
        for &x in s {
            self.i32(x);
        }
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        if self.pos.checked_add(n)? > self.data.len() {
            return None;
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Some(s)
    }
    fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn usize(&mut self) -> Option<usize> {
        usize::try_from(self.u64()?).ok()
    }
    fn f32(&mut self) -> Option<f32> {
        Some(f32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn str(&mut self) -> Option<String> {
        let len = self.u32()? as usize;
        let bytes = self.take(len)?;
        std::str::from_utf8(bytes).ok().map(|s| s.to_string())
    }
    fn f32_vec(&mut self) -> Option<Vec<f32>> {
        let len = self.u32()? as usize;
        let bytes = self.take(len.checked_mul(4)?)?;
        let mut out = Vec::with_capacity(len);
        for chunk in bytes.chunks_exact(4) {
            out.push(f32::from_le_bytes(chunk.try_into().unwrap()));
        }
        Some(out)
    }
    fn i32_vec(&mut self) -> Option<Vec<i32>> {
        let len = self.u32()? as usize;
        let bytes = self.take(len.checked_mul(4)?)?;
        let mut out = Vec::with_capacity(len);
        for chunk in bytes.chunks_exact(4) {
            out.push(i32::from_le_bytes(chunk.try_into().unwrap()));
        }
        Some(out)
    }
}

pub(crate) fn encode_masks_bin(cache_key: u64, masks: &BakedAtlasMasks) -> Vec<u8> {
    let n_px = masks.gbuf.len();
    let mut w = Writer::new(n_px * 48 + 4096);
    w.buf.extend_from_slice(CACHE_MAGIC);
    w.u64(cache_key);

    // AtlasLayout
    let l = &masks.layout;
    w.u32(l.atlas_size);
    w.u32(l.gutter_px);
    w.f64(l.texel_density_ppm);
    w.f64(l.packing_efficiency);

    w.u32(l.copy_groups.len() as u32);
    for cg in &l.copy_groups {
        w.usize(cg.rep_mesh_idx);
        w.u32(cg.members.len() as u32);
        for &m in &cg.members {
            w.usize(m);
        }
    }

    w.u32(l.charts.len() as u32);
    for ch in &l.charts {
        w.usize(ch.chart_id);
        w.usize(ch.rep_mesh_idx);
        w.u32(ch.px_x);
        w.u32(ch.px_y);
        w.u32(ch.px_w);
        w.u32(ch.px_h);
        w.u8(u8::from(ch.rotated));
        w.u8(u8::from(ch.is_buried));
        w.f64(ch.u_min);
        w.f64(ch.v_min);
        w.f64(ch.u_max);
        w.f64(ch.v_max);
    }

    w.u32(l.chart_tris.len() as u32);
    for tris in &l.chart_tris {
        w.u32(tris.len() as u32);
        for &ti in tris {
            w.usize(ti);
        }
    }

    w.u32(l.atlas_uvs.len() as u32);
    for mesh_uvs in &l.atlas_uvs {
        w.u32(mesh_uvs.len() as u32);
        for tri_uv in mesh_uvs {
            for c in tri_uv {
                w.f64(c[0]);
                w.f64(c[1]);
            }
        }
    }

    w.u32(l.tangents.len() as u32);
    for mesh_t in &l.tangents {
        w.u32(mesh_t.len() as u32);
        for tri_t in mesh_t {
            for c in tri_t {
                w.f32(c[0]);
                w.f32(c[1]);
                w.f32(c[2]);
                w.f32(c[3]);
            }
        }
    }

    w.u32(l.tri_chart_id.len() as u32);
    for mesh_c in &l.tri_chart_id {
        w.u32(mesh_c.len() as u32);
        for &cid in mesh_c {
            w.usize(cid);
        }
    }

    w.u32(l.part_metrics.len() as u32);
    for pm in &l.part_metrics {
        w.usize(pm.mesh_idx);
        w.str(&pm.part_name);
        w.f64(pm.texel_density_ppm);
        w.f64(pm.max_stretch);
        w.f64(pm.world_area_m2);
        w.usize(pm.charts);
    }
    // Slice 9c's per-part visible stretch (format MWMASK03).
    w.u32(l.visible_stretch.len() as u32);
    for vs in &l.visible_stretch {
        w.f64(vs.share_over);
        w.f64(vs.max);
    }

    // G-buffer
    w.u32(masks.gbuf.len() as u32);
    for t in &masks.gbuf {
        w.u32(t.mesh_idx);
        w.u32(t.tri_idx);
        w.i32(t.chart_id);
        w.f32(t.bary[0]);
        w.f32(t.bary[1]);
        w.f32(t.bary[2]);
        w.u8(u8::from(t.strict_inside));
    }

    // Metadata vectors
    w.u32(masks.rep_to_members.len() as u32);
    for grp in &masks.rep_to_members {
        w.u32(grp.len() as u32);
        for &m in grp {
            w.usize(m);
        }
    }
    w.u32(masks.longest_axes.len() as u32);
    for &a in &masks.longest_axes {
        w.usize(a);
    }
    w.u32(masks.is_round_mesh.len() as u32);
    for &b in &masks.is_round_mesh {
        w.u8(u8::from(b));
    }
    w.f32(masks.asset_height_m);
    w.f64(masks.base_period_m);

    // Mask buffers
    w.f32_slice(&masks.mask_ao);
    w.f32_slice(&masks.mask_edge_wear);
    w.f32_slice(&masks.mask_cavity);
    w.f32_slice(&masks.mask_crevice_line);
    w.f32_slice(&masks.mask_height);
    w.f32_slice(&masks.mask_up);
    w.u32(masks.rounded_normal_w.len() as u32);
    for n in &masks.rounded_normal_w {
        w.f32(n[0]);
        w.f32(n[1]);
        w.f32(n[2]);
    }
    w.i32_slice(&masks.mask_chart_id);

    w.u32(masks.bake_misses.len() as u32);
    for (name, missed, total) in &masks.bake_misses {
        w.str(name);
        w.usize(*missed);
        w.usize(*total);
    }
    w.buf
}

pub(crate) fn decode_masks_bin(expected_key: u64, data: &[u8]) -> Option<BakedAtlasMasks> {
    let mut r = Reader::new(data);
    if r.take(8)? != CACHE_MAGIC {
        return None;
    }
    if r.u64()? != expected_key {
        return None;
    }

    let atlas_size = r.u32()?;
    let gutter_px = r.u32()?;
    let texel_density_ppm = r.f64()?;
    let packing_efficiency = r.f64()?;

    let cg_len = r.u32()? as usize;
    let mut copy_groups = Vec::with_capacity(cg_len);
    for _ in 0..cg_len {
        let rep_mesh_idx = r.usize()?;
        let m_len = r.u32()? as usize;
        let mut members = Vec::with_capacity(m_len);
        for _ in 0..m_len {
            members.push(r.usize()?);
        }
        copy_groups.push(CopyGroup {
            rep_mesh_idx,
            members,
        });
    }

    let ch_len = r.u32()? as usize;
    let mut charts = Vec::with_capacity(ch_len);
    for _ in 0..ch_len {
        charts.push(PackedChart {
            chart_id: r.usize()?,
            rep_mesh_idx: r.usize()?,
            px_x: r.u32()?,
            px_y: r.u32()?,
            px_w: r.u32()?,
            px_h: r.u32()?,
            rotated: r.u8()? != 0,
            is_buried: r.u8()? != 0,
            u_min: r.f64()?,
            v_min: r.f64()?,
            u_max: r.f64()?,
            v_max: r.f64()?,
        });
    }

    let ct_len = r.u32()? as usize;
    let mut chart_tris = Vec::with_capacity(ct_len);
    for _ in 0..ct_len {
        let n = r.u32()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(r.usize()?);
        }
        chart_tris.push(v);
    }

    let au_len = r.u32()? as usize;
    let mut atlas_uvs = Vec::with_capacity(au_len);
    for _ in 0..au_len {
        let n = r.u32()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push([
                [r.f64()?, r.f64()?],
                [r.f64()?, r.f64()?],
                [r.f64()?, r.f64()?],
            ]);
        }
        atlas_uvs.push(v);
    }

    let tg_len = r.u32()? as usize;
    let mut tangents = Vec::with_capacity(tg_len);
    for _ in 0..tg_len {
        let n = r.u32()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push([
                [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
                [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
                [r.f32()?, r.f32()?, r.f32()?, r.f32()?],
            ]);
        }
        tangents.push(v);
    }

    let tc_len = r.u32()? as usize;
    let mut tri_chart_id = Vec::with_capacity(tc_len);
    for _ in 0..tc_len {
        let n = r.u32()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(r.usize()?);
        }
        tri_chart_id.push(v);
    }

    let pm_len = r.u32()? as usize;
    let mut part_metrics = Vec::with_capacity(pm_len);
    for _ in 0..pm_len {
        part_metrics.push(PartUvMetrics {
            mesh_idx: r.usize()?,
            part_name: r.str()?,
            texel_density_ppm: r.f64()?,
            max_stretch: r.f64()?,
            world_area_m2: r.f64()?,
            charts: r.usize()?,
        });
    }
    let vs_len = r.u32()? as usize;
    let mut visible_stretch = Vec::with_capacity(vs_len);
    for _ in 0..vs_len {
        visible_stretch.push(crate::uv_visible::VisibleStretch { share_over: r.f64()?, max: r.f64()? });
    }

    let gb_len = r.u32()? as usize;
    let mut gbuf = Vec::with_capacity(gb_len);
    for _ in 0..gb_len {
        gbuf.push(AtlasTexel {
            mesh_idx: r.u32()?,
            tri_idx: r.u32()?,
            chart_id: r.i32()?,
            bary: [r.f32()?, r.f32()?, r.f32()?],
            strict_inside: r.u8()? != 0,
        });
    }

    let rtm_len = r.u32()? as usize;
    let mut rep_to_members = Vec::with_capacity(rtm_len);
    for _ in 0..rtm_len {
        let n = r.u32()? as usize;
        let mut v = Vec::with_capacity(n);
        for _ in 0..n {
            v.push(r.usize()?);
        }
        rep_to_members.push(v);
    }

    let la_len = r.u32()? as usize;
    let mut longest_axes = Vec::with_capacity(la_len);
    for _ in 0..la_len {
        longest_axes.push(r.usize()?);
    }
    let ir_len = r.u32()? as usize;
    let mut is_round_mesh = Vec::with_capacity(ir_len);
    for _ in 0..ir_len {
        is_round_mesh.push(r.u8()? != 0);
    }
    let asset_height_m = r.f32()?;
    let base_period_m = r.f64()?;

    let mask_ao = r.f32_vec()?;
    let mask_edge_wear = r.f32_vec()?;
    let mask_cavity = r.f32_vec()?;
    let mask_crevice_line = r.f32_vec()?;
    let mask_height = r.f32_vec()?;
    let mask_up = r.f32_vec()?;
    let rn_len = r.u32()? as usize;
    let mut rounded_normal_w = Vec::with_capacity(rn_len);
    for _ in 0..rn_len {
        rounded_normal_w.push([r.f32()?, r.f32()?, r.f32()?]);
    }
    let mask_chart_id = r.i32_vec()?;

    let bm_len = r.u32()? as usize;
    let mut bake_misses = Vec::with_capacity(bm_len);
    for _ in 0..bm_len {
        bake_misses.push((r.str()?, r.usize()?, r.usize()?));
    }

    Some(BakedAtlasMasks {
        layout: AtlasLayout {
            atlas_size,
            gutter_px,
            texel_density_ppm,
            packing_efficiency,
            copy_groups,
            charts,
            chart_tris,
            atlas_uvs,
            tangents,
            tri_chart_id,
            part_metrics,
            visible_stretch,
        },
        gbuf,
        rep_to_members,
        longest_axes,
        is_round_mesh,
        asset_height_m,
        base_period_m,
        mask_ao,
        mask_edge_wear,
        mask_cavity,
        mask_crevice_line,
        mask_height,
        mask_up,
        rounded_normal_w,
        mask_chart_id,
        bake_misses,
        stage_timings_ms: vec![("disk_cache_hit".to_string(), 0.0)],
    })
}

/// Try loading cached `BakedAtlasMasks` from the disk cache for `cache_key`.
pub(crate) fn load_masks_from_disk(cache_key: u64) -> Option<BakedAtlasMasks> {
    let dir = look_cache_dir()?;
    let path = dir.join(format!("{cache_key:016x}.mwmasks"));
    let bytes = fs::read(&path).ok()?;
    decode_masks_bin(cache_key, &bytes)
}

/// Persist `BakedAtlasMasks` to disk atomically (write temp file + rename) and prune old files.
pub(crate) fn save_masks_to_disk(cache_key: u64, masks: &BakedAtlasMasks) {
    let Some(dir) = look_cache_dir() else {
        return;
    };
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(format!("{cache_key:016x}.mwmasks"));
    if path.exists() {
        return;
    }
    let bytes = encode_masks_bin(cache_key, masks);
    let tmp = dir.join(format!("{cache_key:016x}.{}.tmp", std::process::id()));
    if fs::write(&tmp, &bytes).is_ok() {
        let _ = fs::rename(&tmp, &path);
    }

    // Keep disk cache bounded
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) != Some("mwmasks") {
                    return None;
                }
                let mtime = e
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::UNIX_EPOCH);
                Some((mtime, p))
            })
            .collect();
        if files.len() > MAX_DISK_CACHE_FILES {
            files.sort_by_key(|(t, _)| *t);
            for (_, old) in files.iter().take(files.len() - MAX_DISK_CACHE_FILES) {
                let _ = fs::remove_file(old);
            }
        }
    }
}
