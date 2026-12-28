//! AV1 in IVF: 4:2:0 in 8 or 10 bits, BT.709 in the narrow range, at the file's own size and rate.
//! It runs on the film's thread and up to eight that decode for it: four pictures beside each other and
//! the tiles of each, because not every machine has the decoder's assembler (Cargo.toml).
use super::{Out, Picture};
use re_rav1d::dav1d::{Decoder, Error, PixelLayout, PlanarImageComponent as Plane, Settings, pixel::MatrixCoefficients};
use std::{
    collections::VecDeque,
    fs::File,
    io::{self, BufReader, ErrorKind, Read},
    path::Path,
    sync::atomic::Ordering::Relaxed,
};

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, error.to_string())
}

/// Send the pictures from place `from` on, until nobody takes them. Places count on past the end,
/// as a loop does.
pub(super) fn play(path: &Path, from: u64, again: bool, out: &Out) -> io::Result<()> {
    let mut passed = 0;
    loop {
        let Some(length) = once(path, passed, from, out)? else { return Ok(()) };
        passed += length;
        if !again || length == 0 {
            return Ok(());
        }
    }
}

/// The pictures of a file as they lie in it, each still encoded.
struct Reader {
    file: BufReader<File>,
    rate: f64,
}
impl Reader {
    fn open(path: &Path) -> io::Result<Self> {
        let mut file = BufReader::with_capacity(1 << 16, File::open(path)?);
        let mut head = [0; 32];
        file.read_exact(&mut head)?;
        let word = |i: usize| u32::from_le_bytes(std::array::from_fn(|k| head[i + k]));
        let rate = f64::from(word(16)) / f64::from(word(20));
        if &head[..4] != b"DKIF" || &head[8..12] != b"AV01" || !(1. ..=60.).contains(&rate) {
            return Err(invalid("Expected AV1 in IVF with 1 to 60 pictures a second"));
        }
        Ok(Self { file, rate })
    }
    fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut head = [0; 12];
        match self.file.read_exact(&mut head) {
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
            other => other?,
        }
        let size = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        let mut data = vec![];
        if (&mut self.file).take(size.into()).read_to_end(&mut data)? < size as usize {
            return Err(invalid("The file ends within a picture"));
        }
        Ok(Some(data))
    }
}
/// Whether decoding can begin here: after the delimiter comes what describes the whole film.
fn is_key(data: &[u8]) -> bool {
    matches!(data, [0x12, 0, kind, ..] if kind >> 3 & 15 == 1)
}

/// One round, of which `passed` pictures came before: what lies from place `from` on. How many
/// pictures the file has, or nothing when nobody takes them any more.
fn once(path: &Path, passed: u64, from: u64, out: &Out) -> io::Result<Option<u64>> {
    let mut reader = Reader::open(path)?;
    let rate = reader.rate;
    let mut settings = Settings::new();
    // Up to four pictures beside each other, and the tiles of each. One core is the game's.
    settings.set_n_threads(std::thread::available_parallelism().map_or(1, |n| (n.get() - 1).clamp(1, 8)) as u32);
    settings.set_max_frame_delay(4);
    let mut decoder = Decoder::with_settings(&settings).map_err(invalid)?;
    // Read, and not decoded yet.
    let mut ahead: VecDeque<(u64, Vec<u8>)> = VecDeque::new();
    let (mut place, mut read_all) = (passed, false);
    // False when nobody takes them any more. Those before `from` are only decoded for others.
    let give = |p: re_rav1d::dav1d::Picture| -> io::Result<bool> {
        let place = p.timestamp().unwrap_or_default() as u64;
        Ok(place < from || out.picture(place, picture(&p, place - passed, rate)?))
    };
    loop {
        // Also on the way to the first picture that is wanted.
        if out.left() {
            return Ok(None);
        }
        // Who is behind reads up to the picture that is due, and leaves out everything before the last
        // keyframe on the way. Until there is one, the pictures come late, but they come.
        let due = from.max(out.shared.due.load(Relaxed));
        while !read_all && (ahead.is_empty() || place <= due) {
            let Some(data) = reader.next()? else { read_all = true; break };
            if place <= due && is_key(&data) {
                ahead.clear();
            }
            ahead.push_back((place, data));
            place += 1;
        }
        // The time of this round is over.
        if read_all && place <= due {
            ahead.clear();
        }
        let Some((at, data)) = ahead.pop_front() else { break };
        let mut sent = decoder.send_data(data, None, Some(at as i64), None);
        loop {
            let more = match sent {
                Ok(()) => false,
                Err(Error::Again) => true,
                Err(e) => return Err(invalid(e)),
            };
            // One look for what went in: a second would wait for all that are in the making.
            match decoder.get_picture() {
                Ok(p) => {
                    if !give(p)? {
                        return Ok(None);
                    }
                }
                Err(Error::Again) => (),
                Err(e) => return Err(invalid(e)),
            }
            if !more { break }
            sent = decoder.send_pending_data();
        }
    }
    // Nothing more goes in: what is still in the making comes out.
    loop {
        match decoder.get_picture() {
            Ok(p) => {
                if !give(p)? {
                    return Ok(None);
                }
            }
            Err(Error::Again) => return Ok(Some(place - passed)),
            Err(e) => return Err(invalid(e)),
        }
    }
}

fn picture(p: &re_rav1d::dav1d::Picture, number: u64, rate: f64) -> io::Result<Picture> {
    if p.pixel_layout() != PixelLayout::I420 || !matches!(p.matrix_coefficients(), MatrixCoefficients::BT709 | MatrixCoefficients::Unspecified) {
        return Err(invalid("Expected 4:2:0 in BT.709"));
    }
    let size = [p.width(), p.height()];
    let half = size.map(|v| v.div_ceil(2));
    let plane = |which, [w, h]: [u32; 2]| {
        let (plane, stride) = (p.plane(which), p.stride(which) as usize);
        let rows = plane.chunks(stride).take(h as usize);
        let w = w as usize;
        let mut out = Vec::with_capacity(w * h as usize);
        match p.bit_depth() {
            8 => rows.for_each(|row| out.extend_from_slice(&row[..w])),
            depth => {
                out.resize(w * h as usize, 0);
                rows.zip(out.chunks_mut(w)).zip(0..).for_each(|((row, out), y)| finer(&row[..2 * w], depth as u32 - 8, y, out))
            }
        }
        out
    };
    Ok(Picture { size, planes: [plane(Plane::Y, size), plane(Plane::U, half), plane(Plane::V, half)], number, rate })
}
/// A row of more than 8 bits in 8. Neighbours are rounded differently, so a dark slope that has
/// fewer steps than pixels stays one.
/// Two million pixels a picture on one thread: in 16 bits and two at a time, the compiler makes it
/// many at a time.
fn finer(row: &[u8], more: u32, y: usize, out: &mut [u8]) {
    let up = [[0, 2], [3, 1]][y % 2].map(|v: u16| v << more >> 2);
    let one = |v: [u8; 2], up: u16| ((u16::from_le_bytes(v) + up) >> more).min(255) as u8;
    let ((pairs, last), (outs, end)) = (row.as_chunks::<4>(), out.as_chunks_mut::<2>());
    for ([a, b, c, d], out) in pairs.iter().zip(outs) {
        *out = [one([*a, *b], up[0]), one([*c, *d], up[1])];
    }
    if let ([a, b], [out]) = (last, end) {
        *out = one([*a, *b], up[0]);
    }
}

#[test]
fn ten_bits_keep_their_mean_in_eight() {
    for v in [64_u16, 65, 66, 67, 301, 940, 1023] {
        let row: Vec<u8> = v.to_le_bytes().repeat(8);
        let mut out = [[0; 8]; 2];
        for (y, out) in out.iter_mut().enumerate() { finer(&row, 2, y, out) }
        let sum: u32 = out.as_flattened().iter().copied().map(u32::from).sum();
        assert_eq!(sum, (u32::from(v) * 4).min(255 * 16), "{v}");
    }
}
