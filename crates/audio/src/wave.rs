//! Native RIFF/WAVE reader for mono 48 kHz IMA ADPCM effect clips.
use super::{Clip, RATE};
const STEP: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];
fn word(b: &[u8]) -> usize {
    u16::from_le_bytes([b[0], b[1]]) as usize
}
fn int(b: &[u8]) -> usize {
    u32::from_le_bytes(b[..4].try_into().unwrap()) as usize
}
impl Clip {
    pub fn ima_wave(src: &[u8]) -> Result<Self, &'static str> {
        if src.len() < 12
            || src.len() > 16 * 1024 * 1024
            || &src[..4] != b"RIFF"
            || &src[8..12] != b"WAVE"
            || int(&src[4..]) != src.len() - 8
        {
            return Err("invalid RIFF");
        }
        let (mut fmt, mut data, mut count) = (None, None, None);
        let mut s = &src[12..];
        while s.len() >= 8 {
            let n = int(&s[4..]);
            if n > s.len() - 8 {
                return Err("short chunk");
            }
            let chunk = &s[8..8 + n];
            match &s[..4] {
                b"fmt " => fmt = Some(chunk),
                b"data" => data = Some(chunk),
                b"fact" if n >= 4 => count = Some(int(chunk)),
                _ => {}
            }
            s = s.get(8 + n + (n % 2)..).ok_or("missing chunk padding")?;
        }
        let f = fmt.ok_or("missing format")?;
        let data = data.ok_or("missing data")?;
        if !s.is_empty()
            || f.len() < 20
            || word(f) != 17
            || word(&f[2..]) != 1
            || int(&f[4..]) != RATE as usize
            || word(&f[14..]) != 4
        {
            return Err("expected mono 48 kHz IMA WAV");
        }
        let size = word(&f[12..]);
        if size < 5 || word(&f[18..]) != 1 + 2 * (size - 4) || !data.len().is_multiple_of(size) {
            return Err("bad block size");
        }
        let mut pcm = vec![];
        let mut emit = |v: i32| {
            let [a, b] = (v as i16).to_le_bytes();
            pcm.extend([a, b, a, b]);
        };
        for block in data.chunks_exact(size) {
            let mut v = word(block) as i16 as i32;
            let mut k = block[2] as i32;
            if k > 88 || block[3] != 0 {
                return Err("invalid predictor");
            }
            emit(v);
            for b in &block[4..] {
                for n in [*b & 15, *b >> 4] {
                    let step = STEP[k as usize];
                    let mut change = step >> 3;
                    for shift in 0..3 {
                        if n & (4 >> shift) != 0 {
                            change += step >> shift
                        }
                    }
                    v = (v + if n & 8 == 0 { change } else { -change }).clamp(-32768, 32767);
                    k = (k + [-1, -1, -1, -1, 2, 4, 6, 8][(n & 7) as usize]).clamp(0, 88);
                    emit(v)
                }
            }
        }
        if let Some(n) = count {
            if n > pcm.len() / 4 {
                return Err("short recording");
            }
            pcm.truncate(n * 4)
        }
        Clip::pcm(pcm).map_err(|_| "empty recording")
    }
}
#[test]
fn known_nibbles_and_truncation() {
    let bytes=b"RIFF\x2e\0\0\0WAVEfmt \x14\0\0\0\x11\0\x01\0\x80\xbb\0\0\0\0\0\0\x06\0\x04\0\x02\0\x05\0data\x06\0\0\0\0\0\0\0\x07\0";
    let c = Clip::ima_wave(bytes).unwrap();
    assert_eq!(c.frames(), 5);
    assert_eq!(c.0[4], 11);
    assert_eq!(c.0[8], 13);
    for i in 0..bytes.len() {
        assert!(Clip::ima_wave(&bytes[..i]).is_err())
    }
}
