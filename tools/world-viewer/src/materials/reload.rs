//! Development-only source polling. Work runs off the render thread, with
//! at most one completed material waiting for the client and one in progress.
use super::{Maps, Prepared};
use gw_assets::fingerprint::Recipe;
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver},
    time::Duration,
};

pub struct Source {
    pub paths: [PathBuf; 3],
    pub embedded: Maps,
}
impl Source {
    /// Check a source once for use by command-line previews.
    pub fn changed(self, size: u32) -> Result<Option<Prepared>, String> {
        Ok(Entry::new(self).read(size)?.map(|(_, value)| value))
    }
}
pub struct Update {
    pub index: usize,
    pub result: Result<Prepared, String>,
}
pub struct Watch {
    receiver: Receiver<Update>,
    stop: mpsc::Sender<()>,
}

fn key(bytes: [&[u8]; 3]) -> String {
    let mut recipe = Recipe::new("terrain.pbr.v1");
    for (role, bytes) in ["albedo", "normal", "arm"].into_iter().zip(bytes) {
        recipe.add(role, bytes).unwrap();
    }
    recipe.id()
}
struct Entry {
    paths: [PathBuf; 3],
    current: String,
    error: Option<String>,
}
impl Entry {
    fn new(source: Source) -> Self {
        Self {
            paths: source.paths,
            current: key(source.embedded),
            error: None,
        }
    }
    fn read(&self, size: u32) -> Result<Option<(String, Prepared)>, String> {
        let mut buffers = [Vec::new(), Vec::new(), Vec::new()];
        for (path, buffer) in self.paths.iter().zip(&mut buffers) {
            *buffer = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        let maps = buffers.each_ref().map(Vec::as_slice);
        let id = key(maps);
        if id == self.current {
            return Ok(None);
        }
        let material = Prepared::decode(maps, size)?;
        Ok(Some((id, material)))
    }
    fn scan(&mut self, size: u32) -> Option<Result<Prepared, String>> {
        match self.read(size) {
            Ok(Some((id, material))) => {
                self.error = None;
                self.current = id;
                Some(Ok(material))
            }
            Ok(None) => {
                self.error = None;
                None
            }
            Err(e) if self.error.as_ref() == Some(&e) => None,
            Err(e) => {
                self.error = Some(e.clone());
                Some(Err(e))
            }
        }
    }
}
impl Watch {
    /// Supply sources in the same order as the active array of materials.
    pub fn start(sources: Vec<Source>, size: u32) -> std::io::Result<Self> {
        let (tx, receiver) = mpsc::sync_channel(1);
        let (stop, exit) = mpsc::channel();
        std::thread::Builder::new()
            .name("gw-materials".into())
            .spawn(move || {
                let mut entries: Vec<_> = sources.into_iter().map(Entry::new).collect();
                loop {
                    for (index, entry) in entries.iter_mut().enumerate() {
                        if !matches!(exit.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                            return;
                        }
                        if let Some(result) = entry.scan(size)
                            && tx.send(Update { index, result }).is_err()
                        {
                            return;
                        }
                    }
                    if !matches!(
                        exit.recv_timeout(Duration::from_millis(750)),
                        Err(mpsc::RecvTimeoutError::Timeout)
                    ) {
                        return;
                    }
                }
            })?;
        Ok(Self { receiver, stop })
    }
    pub fn poll(&self) -> Option<Update> {
        self.receiver.try_recv().ok()
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}
#[test]
fn keep_previous_material_on_invalid_edit() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let paths = ["color.png", "normal.png", "arm.png"].map(|p| dir.path().join(p));
    let encode = |n, color| {
        let mut data = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(n, n, image::Rgba([color, 0, 0, 255]))
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
        data.into_inner()
    };
    let original: &'static [u8] = encode(4, 12).leak();
    for p in &paths {
        std::fs::write(p, original)?;
    }
    let mut entry = Entry::new(Source {
        paths: paths.clone(),
        embedded: [original; 3],
    });
    let initial = entry.current.clone();
    assert!(entry.scan(4).is_none());
    for bad in [vec![0], encode(8, 1)] {
        std::fs::write(&paths[1], bad)?;
        assert!(entry.scan(4).unwrap().is_err());
        assert!(entry.scan(4).is_none());
        assert_eq!(entry.current, initial);
    }
    std::fs::write(&paths[1], encode(4, 27))?;
    let updated = entry.scan(4).unwrap().unwrap();
    assert_eq!(updated.channels[1][2].get_pixel(0, 0)[0], 27);
    assert_ne!(entry.current, initial);
    assert!(entry.scan(4).is_none());
    std::fs::write(&paths[1], original)?;
    assert!(entry.scan(4).unwrap().is_ok());
    assert_eq!(entry.current, initial);
    Ok(())
}
