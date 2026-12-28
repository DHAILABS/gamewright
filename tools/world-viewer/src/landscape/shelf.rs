//! What a place's things are made of, off the card until somebody comes near.
//!
//! A place can hold far more than one sees from anywhere in it. All of it lies on a shelf, a
//! file that goes with the place. What the eye may come to see goes to the card on another
//! thread, the nearest first, and is given back once the eye has gone on. A version that is only
//! drawn close by goes there only close by. When the card has little room, what lies farthest
//! waits.
//!
//! A `Batch` whose geometry is away has no corners, so no pass draws it. `gather` takes another
//! version that is there.
use crate::renderer::Room;
use super::{Batch, Renderer, Stretch, kept_shadows, still::{Loose, Pile}, w};
use glam::{Affine3A, Vec3};
use std::{fs::File, sync::{Arc, Mutex, atomic::{AtomicUsize, Ordering::Relaxed}, mpsc}};

/// Metres one walks before the list is made anew.
const STEP: f32 = 1.;
/// Pictures after which it is made anew in any case.
const REST: u32 = 30;
/// Metres to go in one picture that are no walk. What is that near is then fetched at once.
const LEAP: f32 = 30.;
const AT_ONCE: f32 = 50.;
/// Bytes that are on their way at a time, and at one time while the place loads.
const UNDERWAY: u64 = 12 << 20;
const LOADING: u64 = 64 << 20;
/// Threads that fetch at once.
const HANDS: usize = 4;
/// What the nearest things get however full the card is.
const LEAST: u64 = 128 << 20;
/// Share of the room that the system leaves this program, of which the rest stays free,
const FILL: f64 = 0.9;
/// and the share of it that may be missing before something is given back.
const SLACK: f64 = 0.04;
/// How often the card is asked.
const ASK: std::time::Duration = std::time::Duration::from_secs(2);

pub(super) struct Shelf {
    file: Option<File>,
    end: Mutex<u64>,
}
enum Place {
    File(u64),
    /// For a computer without room for the file.
    Memory(Box<[u8]>),
}
/// One version of one thing on the shelf.
pub(super) struct Stored {
    place: Place,
    bytes: usize,
    pub vertices: u32,
    pub corners: u32,
    pub rounded: bool,
    /// Short numbers for the corners, colours and normals as they are, second coordinates.
    short: bool,
    exact: bool,
    second: bool,
}

/// The file has no name, or loses it when the program ends, however that comes.
fn open() -> std::io::Result<File> {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!("gamewright-shelf-{}-{}", std::process::id(), NEXT.fetch_add(1, Relaxed)));
    let mut options = File::options();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_ATTRIBUTE_TEMPORARY: it stays in memory while there is some to spare.
        options.attributes(0x100).custom_flags(0x0400_0000); // FILE_FLAG_DELETE_ON_CLOSE
    }
    let file = options.open(&path)?;
    #[cfg(not(windows))]
    std::fs::remove_file(&path)?;
    Ok(file)
}
fn write_at(file: &File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::write_at(file, bytes, at)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_write(file, bytes, at)?;
        #[cfg(not(any(unix, windows)))]
        let n = { let _ = file; 0 };
        if n == 0 { return Err(std::io::ErrorKind::WriteZero.into()); }
        bytes = &bytes[n..];
        at += n as u64;
    }
    Ok(())
}
fn read_at(file: &File, mut bytes: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        #[cfg(unix)]
        let n = std::os::unix::fs::FileExt::read_at(file, bytes, at)?;
        #[cfg(windows)]
        let n = std::os::windows::fs::FileExt::seek_read(file, bytes, at)?;
        #[cfg(not(any(unix, windows)))]
        let n = { let _ = file; 0 };
        if n == 0 { return Err(std::io::ErrorKind::UnexpectedEof.into()); }
        bytes = &mut bytes[n..];
        at += n as u64;
    }
    Ok(())
}

impl Default for Shelf {
    fn default() -> Self {
        let file = open().map_err(|e| eprintln!("No file for what stands far off, it stays in memory: {e}")).ok();
        Self { file, end: Mutex::new(0) }
    }
}
impl Shelf {
    pub fn put(&self, l: &Loose) -> Stored {
        let short = l.mesh.len() <= 1 << 16;
        let unit = |v: &f32| (0. ..=1.).contains(v);
        let exact = !l.mesh.iter().all(|v| v[3..].iter().all(unit))
            || !l.normals.iter().flatten().all(|v| (-1. ..=1.).contains(v));
        let second = l.coords.iter().any(|c| c[2].to_bits() | c[3].to_bits() | c[4].to_bits() != 0);
        let mut out: Vec<u8> = Vec::with_capacity(l.mesh.len() * 32 + l.indices.len() * 4);
        for v in &l.mesh { out.extend_from_slice(bytemuck::bytes_of::<[f32; 3]>(v.first_chunk().unwrap())); }
        for v in &l.mesh {
            let c: [f32; 3] = *v.last_chunk().unwrap();
            if exact { out.extend_from_slice(bytemuck::bytes_of(&c)); }
            else { out.extend_from_slice(bytemuck::bytes_of(&c.map(|c| (c * 65535.).round() as u16))); }
        }
        for n in &l.normals {
            if exact { out.extend_from_slice(bytemuck::bytes_of(n)); }
            else { out.extend_from_slice(bytemuck::bytes_of(&n.map(|n| (n * 32767.).round() as i16))); }
        }
        for c in &l.coords { out.extend_from_slice(bytemuck::bytes_of::<[f32; 2]>(c.first_chunk().unwrap())); }
        if second {
            for c in &l.coords { out.extend_from_slice(bytemuck::bytes_of::<[f32; 3]>(c.last_chunk().unwrap())); }
        }
        if short { for &i in &l.indices { out.extend_from_slice(&(i as u16).to_ne_bytes()); } }
        else { out.extend_from_slice(bytemuck::cast_slice(&l.indices)); }
        let bytes = out.len();
        let place = self.file.as_ref().and_then(|file| {
            let mut end = self.end.lock().unwrap();
            let at = *end;
            write_at(file, &out, at).ok()?;
            *end += bytes as u64;
            Some(Place::File(at))
        }).unwrap_or_else(|| Place::Memory(out.into_boxed_slice()));
        Stored {
            place, bytes, vertices: l.mesh.len() as u32, corners: l.indices.len() as u32,
            rounded: !l.normals.is_empty(), short, exact, second,
        }
    }
    fn take(&self, s: &Stored) -> std::io::Result<Loose> {
        let read;
        let bytes: &[u8] = match &s.place {
            Place::Memory(bytes) => bytes,
            Place::File(at) => {
                let mut b = vec![0; s.bytes];
                read_at(self.file.as_ref().expect("it was written there"), &mut b, *at)?;
                read = b;
                &read
            }
        };
        fn each<T: bytemuck::AnyBitPattern>(bytes: &[u8]) -> impl Iterator<Item = T> + '_ {
            bytes.chunks_exact(size_of::<T>()).map(bytemuck::pod_read_unaligned)
        }
        let n = s.vertices as usize;
        let (places, bytes) = bytes.split_at(12 * n);
        let (colours, bytes) = bytes.split_at(if s.exact { 12 } else { 6 } * n);
        let (normals, bytes) = bytes.split_at(if !s.rounded { 0 } else if s.exact { 12 } else { 6 } * n);
        let (first, bytes) = bytes.split_at(8 * n);
        let (second, corners) = bytes.split_at(if s.second { 12 * n } else { 0 });
        let join = |[x, y, z]: [f32; 3], [r, g, b]: [f32; 3]| [x, y, z, r, g, b];
        let at = each::<[f32; 3]>(places);
        Ok(Loose {
            mesh: if s.exact { at.zip(each(colours)).map(|(p, c)| join(p, c)).collect() }
                else { at.zip(each::<[u16; 3]>(colours)).map(|(p, c)| join(p, c.map(|c| f32::from(c) / 65535.))).collect() },
            normals: if s.exact { each(normals).collect() }
                else { each::<[i16; 3]>(normals).map(|n| n.map(|n| f32::from(n) / 32767.)).collect() },
            coords: if s.second { each::<[f32; 2]>(first).zip(each::<[f32; 3]>(second)).map(|([u, v], [x, y, z])| [u, v, x, y, z]).collect() }
                else { each::<[f32; 2]>(first).map(|[u, v]| [u, v, 0., 0., 0.]).collect() },
            indices: if s.short { each::<u16>(corners).map(u32::from).collect() } else { each(corners).collect() },
        })
    }
}

/// What goes to the card and comes back in one piece.
pub(super) enum What {
    /// One version of a thing, with buffers of its own.
    Own(Arc<Stored>),
    /// Things that lie still, in common buffers.
    Pile(Pile),
}
impl What {
    fn size(&self) -> (u32, u32, bool) {
        match self {
            Self::Own(s) => (s.vertices, s.corners, s.rounded),
            Self::Pile(p) => (p.vertices, p.corners(), p.rounded),
        }
    }
    fn bytes(&self) -> u64 {
        let (vertices, corners, rounded) = self.size();
        // In the steps of 64 KB that the card gives.
        (u64::from(vertices) * if rounded { 56 } else { 44 } + 4 * u64::from(corners)).next_multiple_of(1 << 16)
    }
    fn make(&self, shelf: &Shelf, d: &w::Device) -> std::io::Result<Made> {
        let l = match self {
            Self::Own(s) => shelf.take(s)?,
            Self::Pile(p) => p.lay(|s| shelf.take(s))?,
        };
        let parts: [&[u8]; 4] = [bytemuck::cast_slice(&l.mesh), bytemuck::cast_slice(&l.coords),
            bytemuck::cast_slice(&l.normals), bytemuck::cast_slice(&l.indices)];
        Ok(Made(Stretch::together(d, "near things", parts, w::BufferUsages::VERTEX | w::BufferUsages::INDEX)))
    }
}
/// Corners, coordinates, normals and indices.
struct Made([Option<Stretch>; 4]);

/// Where a version of a thing stands, and how close one has to be for it to be drawn.
struct Spot {
    lo: Vec3,
    hi: Vec3,
    /// Metres across.
    across: f32,
    /// Pixels across below which the next version takes over. 0 for the last.
    below: f32,
}
#[derive(Default)]
enum State {
    #[default]
    Away,
    Asked,
    Here(Made),
}
struct Unit {
    what: Arc<What>,
    bytes: u64,
    spots: Vec<Spot>,
    state: State,
}

/// What a `Batch` knows of its geometry on the shelf.
#[derive(Clone, Copy)]
pub(super) struct Kept {
    unit: usize,
    /// Its corners once they are there.
    count: u32,
    pub away: bool,
}
impl Kept {
    pub fn new(unit: usize, count: u32) -> Self { Self { unit, count, away: true } }
}
impl Batch {
    fn away(&self) -> bool { self.kept.is_some_and(|k| k.away) }
    /// `level`, 0 for the model itself, or the version next to it that is there: a coarser one first.
    pub(super) fn there(&self, level: usize) -> usize {
        let away = |l: &usize| l.checked_sub(1).map_or(self, |k| &self.stand_ins[k].batch).away();
        if !away(&level) { return level; }
        (level + 1..=self.stand_ins.len()).chain((0..level).rev()).find(|l| !away(l)).unwrap_or(level)
    }
    fn hold(&mut self, units: &[Unit], changed: &[bool], nothing: &w::Buffer) -> bool {
        let mut any = false;
        for s in &mut self.stand_ins { any |= s.batch.hold(units, changed, nothing); }
        let Some(kept) = self.kept.filter(|k| changed[k.unit]) else { return any };
        let made = match &units[kept.unit].state { State::Here(m) => Some(m), _ => None };
        let pick = |k: usize| made.and_then(|m| m.0[k].clone()).unwrap_or_else(|| nothing.into());
        self.mesh = pick(0);
        if let Some(p) = &mut self.painted { p.uv = pick(1); }
        if self.normals.is_some() { self.normals = Some(pick(2)); }
        self.indices = Some(pick(3));
        self.count = if made.is_some() { kept.count } else { 0 };
        self.kept = Some(Kept { away: made.is_none(), ..kept });
        true
    }
}

/// How the place is looked at.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub eye: Vec3,
    /// Pixels for one radian, with the detail setting in it.
    pub focal: f32,
    /// Metres after which nothing is drawn.
    pub reach: f32,
}
type Arrival = (usize, std::io::Result<Made>);

/// All that stands in a place and is not always on the card.
pub(crate) struct Stock {
    shelf: Arc<Shelf>,
    units: Vec<Unit>,
    come: (mpsc::Sender<Arrival>, mpsc::Receiver<Arrival>),
    underway: u64,
    held: u64,
    /// Still to be asked for, the nearest last.
    queue: Vec<usize>,
    last: Option<Look>,
    pictures: u32,
    /// Bytes that may be here, as far as the card says. The room was asked for at the time beside it.
    most: Option<u64>,
    room: (mpsc::Sender<Room>, mpsc::Receiver<Room>),
    asked: Option<std::time::Instant>,
}
impl Default for Stock {
    fn default() -> Self {
        Self {
            shelf: Default::default(), units: vec![], come: mpsc::channel(), underway: 0, held: 0, queue: vec![],
            last: None, pictures: 0, most: None, room: mpsc::channel(), asked: None,
        }
    }
}
impl Stock {
    pub(super) fn put(&self, l: &Loose) -> Stored { self.shelf.put(l) }
    pub(super) fn add(&mut self, what: What) -> usize {
        self.units.push(Unit { bytes: what.bytes(), what: Arc::new(what), spots: vec![], state: State::Away });
        self.units.len() - 1
    }
    /// `batch` stands here. What moves may get `astray` metres from it.
    pub(crate) fn stands(&mut self, batch: &Batch, at: Affine3A, astray: Option<f32>) {
        if batch.radius.is_none() { return; }
        let (center, reach) = batch.model_sphere(at);
        let (lo, hi) = match (batch.hiding.bounds, astray) {
            (Some((lo, hi)), None) => {
                let corners = (0..8).map(|i| at.transform_point3(Vec3::select(glam::BVec3::new(i & 1 > 0, i & 2 > 0, i & 4 > 0), hi, lo)));
                corners.fold((Vec3::INFINITY, Vec3::NEG_INFINITY), |(lo, hi), p| (lo.min(p), hi.max(p)))
            }
            _ => (center - reach - astray.unwrap_or(0.), center + reach + astray.unwrap_or(0.)),
        };
        // One that takes over by the size of its triangles does so by a setting.
        let below = |k: usize| batch.stand_ins.get(k).filter(|s| s.handover.is_none()).map_or(0., |s| s.below_pixels);
        let versions = std::iter::once(batch).chain(batch.stand_ins.iter().map(|s| &s.batch));
        for (k, version) in versions.enumerate() {
            if let Some(kept) = version.kept {
                self.units[kept.unit].spots.push(Spot { lo, hi, across: 2. * reach, below: below(k) });
            }
        }
    }
    /// Metres to the nearest place where the unit is drawn, and whether it is still worth keeping.
    fn need(unit: &Unit, look: &Look) -> (Option<f32>, bool) {
        let (mut nearest, mut keep) = (f32::INFINITY, false);
        for s in &unit.spots {
            let d = (look.eye.clamp(s.lo, s.hi) - look.eye).length();
            let until = if s.below > 0. { s.across * look.focal / s.below * 1.2 + 6. } else { f32::INFINITY }.min(look.reach);
            if d < until { nearest = nearest.min(d); }
            keep |= d < until * 1.25 + 8.;
        }
        (nearest.is_finite().then_some(nearest), keep)
    }
    fn plan(&mut self, look: &Look, changed: &mut [bool]) {
        let mut wanted = vec![];
        for (i, u) in self.units.iter_mut().enumerate() {
            let (near, keep) = Self::need(u, look);
            if let Some(d) = near { wanted.push((d, i)); }
            else if !keep && matches!(u.state, State::Here(_)) {
                u.state = State::Away;
                self.held -= u.bytes;
                changed[i] = true;
            }
        }
        wanted.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        // The nearest have the room there is.
        if let Some(most) = self.most {
            let mut sum = 0;
            let fits = wanted.iter().take_while(|(_, i)| { sum += self.units[*i].bytes; sum <= most }).count();
            if self.held > most {
                let near: super::FastSet<usize> = wanted[..fits].iter().map(|w| w.1).collect();
                for (i, u) in self.units.iter_mut().enumerate() {
                    if matches!(u.state, State::Here(_)) && !near.contains(&i) {
                        u.state = State::Away;
                        self.held -= u.bytes;
                        changed[i] = true;
                    }
                }
            }
            wanted.truncate(fits);
        }
        self.queue.clear();
        self.queue.extend(wanted.iter().rev().filter(|(_, i)| matches!(self.units[*i].state, State::Away)).map(|w| w.1));
    }
    fn arrive(&mut self, i: usize, made: std::io::Result<Made>, changed: &mut [bool]) {
        match made {
            Ok(made) => {
                self.units[i].state = State::Here(made);
                self.held += self.units[i].bytes;
                changed[i] = true;
            }
            // It is asked for again.
            Err(e) => {
                eprintln!("What stands near could not be read: {e}");
                self.units[i].state = State::Away;
            }
        }
    }
    /// What is wanted and nearer than `near`, at once and on several threads.
    fn fetch(&mut self, r: &Renderer, look: &Look, near: f32, loading: bool, changed: &mut [bool]) {
        loop {
            let (mut now, mut bytes) = (vec![], 0);
            while let Some(&i) = self.queue.last() {
                if bytes >= LOADING || Self::need(&self.units[i], look).0.is_none_or(|d| d >= near) { break; }
                bytes += self.units[i].bytes;
                now.push(i);
                self.queue.pop();
            }
            if now.is_empty() { return; }
            let (next, made) = (AtomicUsize::new(0), Mutex::new(vec![]));
            let (units, shelf, d) = (&self.units, &self.shelf, r.device());
            std::thread::scope(|s| {
                let work = || while let Some(&i) = now.get(next.fetch_add(1, Relaxed)) {
                    let one = units[i].what.make(shelf, d);
                    made.lock().unwrap().push((i, one));
                };
                for _ in 1..HANDS.min(now.len()) { s.spawn(work); }
                work();
            });
            for (i, one) in made.into_inner().unwrap() { self.arrive(i, one, changed); }
            if loading {
                // The copies on their way to the card would else all be there together.
                r.queue().submit(None);
                r.device().poll(w::Maintain::Wait);
            }
        }
    }
    fn ask_card(&mut self, r: &Renderer) {
        while let Ok(room) = self.room.1.try_recv() {
            let (fill, slack) = ((room.budget as f64 * FILL) as i64, (room.budget as f64 * SLACK) as i64);
            let spare = fill - room.used as i64;
            // A little too much is no reason to give anything back, and none to fetch more.
            let spare = if spare < -slack { spare } else { spare.max(0) };
            self.most = Some((self.held as i64 + spare).max(LEAST as i64) as u64);
        }
        if self.asked.is_none_or(|t| t.elapsed() >= ASK) {
            self.asked = Some(std::time::Instant::now());
            let (tell, info) = (self.room.0.clone(), r.info.clone());
            r.helpers.spawn(move || if let Some(room) = crate::renderer::card_room(&info) { let _ = tell.send(room); });
        }
    }
    /// Once a picture, before it is drawn: what has come is put in its batches, what is far is
    /// given back and what comes near is asked for.
    pub(crate) fn tend(&mut self, r: &Renderer, batches: &mut [Batch], look: Look) {
        if self.units.is_empty() || !look.eye.is_finite() { return; }
        let mut changed = vec![false; self.units.len()];
        while let Ok((i, made)) = self.come.1.try_recv() {
            self.underway -= self.units[i].bytes;
            self.arrive(i, made, &mut changed);
        }
        self.ask_card(r);
        let gone = self.last.map(|old| old.eye.distance(look.eye));
        self.pictures += 1;
        let turned = self.last.is_some_and(|old| (old.focal, old.reach) != (look.focal, look.reach));
        if gone.is_none_or(|d| d > STEP) || turned || self.pictures > REST {
            self.pictures = 0;
            self.last = Some(look);
            self.plan(&look, &mut changed);
            // Tools draw one picture and look at it.
            if gone.is_none() || !r.is_live() { self.fetch(r, &look, f32::INFINITY, true, &mut changed); }
            else if gone.is_some_and(|d| d > LEAP) { self.fetch(r, &look, AT_ONCE, false, &mut changed); }
        }
        while self.underway < UNDERWAY && let Some(i) = self.queue.pop() {
            let u = &mut self.units[i];
            if !matches!(u.state, State::Away) { continue; }
            u.state = State::Asked;
            self.underway += u.bytes;
            let (what, shelf, d, tell) = (u.what.clone(), self.shelf.clone(), r.device().clone(), self.come.0.clone());
            r.helpers.spawn(move || {
                let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| what.make(&shelf, &d)))
                    .unwrap_or_else(|_| Err(std::io::ErrorKind::Other.into()));
                let _ = tell.send((i, made));
            });
        }
        if changed.contains(&true) {
            r.metrics.models.set([self.held, self.units.iter().map(|u| u.bytes).sum()]);
            let nothing = r.paint.nothing(r.device());
            for b in batches {
                // Whoever remembers how it was drawn looks again.
                if b.hold(&self.units, &changed, nothing) { b.placed = kept_shadows::placing(); }
            }
        }
    }
}
