//! Bounded, transactional hot reload. Poll at a low cadence on a local file.
use serde::de::DeserializeOwned;
use std::{io::Read, path::Path};
pub struct Tuning<T> {
    active: T,
    previous: Option<Vec<u8>>,
    pub revision: u64,
}
impl<T: DeserializeOwned> Tuning<T> {
    pub fn new(defaults: T) -> Self {
        Self {
            active: defaults,
            previous: None,
            revision: 0,
        }
    }
    pub fn get(&self) -> &T {
        &self.active
    }
    /// Refuse large or malformed files. Leave the last good value in use.
    /// Invalid edits are reported once until their bytes change.
    pub fn refresh(
        &mut self,
        path: &Path,
        validate: impl FnOnce(&T) -> Result<(), String>,
    ) -> Result<bool, String> {
        let mut data = vec![];
        std::fs::File::open(path)
            .and_then(|file| file.take(65537).read_to_end(&mut data))
            .map_err(|e| e.to_string())?;
        self.apply(data, validate)
    }
    pub fn apply(
        &mut self,
        data: Vec<u8>,
        validate: impl FnOnce(&T) -> Result<(), String>,
    ) -> Result<bool, String> {
        if data.len() > 65536 {
            return Err("maximum tuning file size is 64 KiB".into());
        }
        if self.previous.as_ref() == Some(&data) {
            return Ok(false);
        }
        self.previous = Some(data);
        let candidate =
            serde_json::from_slice(self.previous.as_deref().unwrap()).map_err(|e| e.to_string())?;
        validate(&candidate)?;
        self.active = candidate;
        self.revision = self.revision.saturating_add(1);
        Ok(true)
    }
}
#[test]
fn bad_edits_are_isolated() {
    let mut t = Tuning::new(1u8);
    let validate = |n: &u8| {
        if *n > 8 {
            Err("too high".into())
        } else {
            Ok(())
        }
    };
    assert!(t.apply(b"2".to_vec(), validate).unwrap());
    assert!(t.apply(b"9".to_vec(), validate).is_err());
    assert!(!t.apply(b"9".to_vec(), validate).unwrap());
    assert!(t.apply(b"{".to_vec(), validate).is_err());
    assert!(t.apply(vec![0; 65537], validate).is_err());
    assert_eq!((*t.get(), t.revision), (2, 1));
}
