//! Theora in Ogg, 4:2:0, at its file's own size and rate. All of it runs on the film's thread.
use super::{Out, Picture};
use ogg::reading::PacketReader;
use oxideav_theora::{FrameDecoder, PixelFormat, decode_identification_header, decode_setup_header};
use std::{
    fs::File,
    io::{self, BufReader},
    path::Path,
};

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

/// Send the pictures from place `from` on, until nobody takes them. Places count on past the end,
/// as a loop does.
pub(super) fn play(path: &Path, from: u64, again: bool, out: &Out) -> io::Result<()> {
    let mut passed = 0;
    loop {
        let Some(length) = once(path, passed, from.saturating_sub(passed), out)? else { return Ok(()) };
        passed += length;
        if !again || length == 0 {
            return Ok(());
        }
    }
}

/// One round from picture `from` to the end; `passed` came before it. How many pictures the file has, or nothing when nobody takes them
/// any more.
fn once(path: &Path, passed: u64, from: u64, out: &Out) -> io::Result<Option<u64>> {
    let mut pages = PacketReader::new(BufReader::new(File::open(path)?));
    let first = loop {
        let p = pages.read_packet_expected().map_err(invalid)?;
        if p.data.starts_with(b"\x80theora") {
            break p;
        }
        if !p.first_in_stream() {
            return Err(invalid("No Theora track"));
        }
    };
    let serial = first.stream_serial();
    let id = decode_identification_header(&first.data).map_err(invalid)?;
    let rate = f64::from(id.frn) / f64::from(id.frd);
    if !matches!(id.pf, PixelFormat::Yuv420)
        || !(1. ..=60.).contains(&rate)
        || id.picw < 2
        || id.pich < 2
        || id.picw % 2 != 0
        || id.pich % 2 != 0
        || id.coded_width() > 4096
        || id.coded_height() > 4096
    {
        return Err(invalid("Expected YUV 4:2:0, 1 to 60 pictures a second and at most 4096 pixels a side"));
    }
    let size = [id.picw, id.pich];
    let setup = loop {
        let p = pages.read_packet_expected().map_err(invalid)?;
        if p.stream_serial() != serial || p.data.starts_with(b"\x81theora") {
            continue;
        }
        break decode_setup_header(&p.data).map_err(invalid)?;
    };
    let mut decoder = FrameDecoder::new(id, setup).map_err(invalid)?;
    let mut number = 0;
    // What `from` is decoded from: the keyframe before it, and all since.
    let mut before: Vec<Vec<u8>> = vec![];
    while let Some(p) = pages.read_packet().map_err(invalid)? {
        if p.stream_serial() != serial {
            continue;
        }
        let last = p.last_in_stream();
        if number <= from && p.data.first().is_some_and(|b| b & 0x40 == 0) {
            before.clear();
        }
        if number < from {
            before.push(p.data);
        } else {
            for data in before.drain(..) {
                decoder.decode_frame(&data).map_err(invalid)?;
            }
            // A packet without data is the last picture once more.
            let decoded = decoder.decode_frame(&p.data).map_err(invalid)?;
            let c = decoder.crop_for_display(&decoded).map_err(invalid)?;
            let planes = [c.samples_y, c.samples_cb, c.samples_cr];
            if !out.picture(passed + number, Picture { size, planes, number, rate }) {
                return Ok(None);
            }
        }
        number += 1;
        if last {
            break;
        }
    }
    Ok(Some(number))
}
