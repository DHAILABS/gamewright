//! A stretch of a buffer on the card.
//!
//! Direct3D 12 gives a buffer no less than 64 KB, however little is in it, and rounds a larger one
//! up to as many. A small model with a buffer each for its corners, colours, normals and indices
//! takes ten times what it is made of. So they lie in one buffer and are read from their stretch.
use super::w;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stretch {
    buffer: w::Buffer,
    at: u64,
    bytes: u64,
}
impl From<w::Buffer> for Stretch {
    fn from(buffer: w::Buffer) -> Self { Self { at: 0, bytes: buffer.size(), buffer } }
}
impl From<&w::Buffer> for Stretch {
    fn from(buffer: &w::Buffer) -> Self { buffer.clone().into() }
}
impl Stretch {
    /// All of it, to draw from. The range is there so that it reads like a buffer.
    pub fn slice(&self, _: std::ops::RangeFull) -> w::BufferSlice<'_> { self.buffer.slice(self.at..self.at + self.bytes) }
    pub fn size(&self) -> u64 { self.bytes }
    pub fn usage(&self) -> w::BufferUsages { self.buffer.usage() }
    /// What it lies in.
    pub fn buffer(&self) -> &w::Buffer { &self.buffer }

    /// One buffer with these after each other. Whatever is empty gets no stretch.
    pub fn together<const N: usize>(d: &w::Device, label: &str, parts: [&[u8]; N], usage: w::BufferUsages) -> [Option<Self>; N] {
        let room = |bytes: &[u8]| (bytes.len() as u64).next_multiple_of(w::COPY_BUFFER_ALIGNMENT);
        let size: u64 = parts.iter().map(|b| room(b)).sum();
        if size == 0 { return [const { None }; N]; }
        let buffer = d.create_buffer(&w::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: true });
        let mut end = 0;
        let out = {
            let mut all = buffer.slice(..).get_mapped_range_mut();
            parts.map(|bytes| {
                let at = end;
                end += room(bytes);
                all[at as usize..][..bytes.len()].copy_from_slice(bytes);
                (!bytes.is_empty()).then(|| Self { buffer: buffer.clone(), at, bytes: bytes.len() as u64 })
            })
        };
        buffer.unmap();
        out
    }
}
