//! Bounded, checksummed binary products for trusted local imports.
//! Paths derive from the recipe ID, never from a user-facing asset name.
use crate::fingerprint::Recipe;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Hit,
    Built,
    Uncached,
}

pub(crate) fn checksum(body: &[u8], id: &str) -> [u8; 32] {
    Sha256::new()
        .chain_update(id)
        .chain_update(body)
        .finalize()
        .into()
}

pub(crate) fn read(path: &Path, max: usize) -> Option<Vec<u8>> {
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > max as u64 {
        return None;
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(max.saturating_add(1) as u64)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() <= max).then_some(data)
}

/// Only publish complete writes. A failed publication leaves the previous file intact.
pub fn publish(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    let tmp = path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file.write_all(bytes).and_then(|()| {
        drop(file);
        fs::rename(&tmp, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

/// Cache a fixed-length product. Include dimensions and import version in the recipe.
/// A missing or damaged entry is rebuilt. A read-only directory still permits rendering.
pub fn fixed(
    dir: &Path,
    recipe: &Recipe,
    len: usize,
    build: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(Vec<u8>, Status), String> {
    checked(dir, recipe, len, Some(len), true, build)
}

/// A checksummed product whose encoded length depends on its content.
/// Check the bound on both reads and rebuilds. Cache writes remain optional.
pub fn bounded(
    dir: &Path,
    recipe: &Recipe,
    max: usize,
    build: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(Vec<u8>, Status), String> {
    bounded_with_writes(dir, recipe, max, true, build)
}

/// Read a bounded product even when the caller has exhausted its disk budget.
pub fn bounded_with_writes(
    dir: &Path,
    recipe: &Recipe,
    max: usize,
    write: bool,
    build: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(Vec<u8>, Status), String> {
    checked(dir, recipe, max, None, write, build)
}

fn checked(
    dir: &Path,
    recipe: &Recipe,
    max: usize,
    exact: Option<usize>,
    write: bool,
    build: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<(Vec<u8>, Status), String> {
    let id = recipe.id();
    let path = dir.join(format!("{id}.gwb"));
    let size = max.checked_add(32).ok_or("product too large")?;
    if let Some(mut bytes) = read(&path, size)
        && let Some(len) = bytes.len().checked_sub(32)
        && exact.is_none_or(|n| len == n)
        && bytes[len..] == checksum(&bytes[..len], &id)
    {
        bytes.truncate(len);
        return Ok((bytes, Status::Hit));
    }
    let mut bytes = build()?;
    if let Some(len) = exact
        && bytes.len() != len
    {
        return Err(format!("expected {len} bytes, got {}", bytes.len()));
    }
    let len = bytes.len();
    if len > max {
        return Err(format!("product is {len} bytes, limit is {max}"));
    }
    bytes.extend(checksum(&bytes, &id));
    let saved = write && fs::create_dir_all(dir).is_ok() && publish(&path, &bytes).is_ok();
    bytes.truncate(len);
    Ok((
        bytes,
        if saved {
            Status::Built
        } else {
            Status::Uncached
        },
    ))
}

/// A typed product of a trusted local import. The recipe covers both the
/// importer and its binary layout. A miss returns the original object, even
/// when the disk is full or the result is larger than the cache estimate.
#[cfg(feature = "import-cache")]
pub fn imported<T: serde::Serialize + serde::de::DeserializeOwned>(
    dir: &Path,
    recipe: &Recipe,
    max: usize,
    make: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    use bincode::Options;
    let codec = || bincode::DefaultOptions::new().with_fixint_encoding().with_limit(max as u64);
    let mut fresh = None;
    let mut make = Some(make);
    let result = bounded(dir, recipe, max, || {
        let value = make.take().unwrap()()?;
        let encoded = codec().serialize(&value).map_err(|e| e.to_string());
        fresh = Some(value);
        encoded
    });
    if let Some(value) = fresh { return Ok(value); }
    let (bytes, _) = result?;
    match codec().deserialize(&bytes) {
        Ok(value) => Ok(value),
        Err(_) => make.unwrap()(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variable_length_products_must_fit_the_callers_budget() {
        let dir = std::env::temp_dir().join(format!("gw-cache-limit-{}", std::process::id()));
        let recipe = Recipe::new("bounded-test.v1");
        let build = || Ok(vec![7; 19]);
        let (product, _) = bounded(&dir, &recipe, 48, build).unwrap();
        assert_eq!(product, vec![7; 19]);
        assert_eq!(
            bounded(&dir, &recipe, 19, || panic!()).unwrap().1,
            Status::Hit
        );
        assert!(bounded(&dir, &recipe, 18, build).is_err());
        assert!(bounded(&dir, &recipe, usize::MAX, build).is_err());
        assert!(fixed(&dir, &recipe, 20, build).is_err());
        fs::remove_file(dir.join(format!("{}.gwb", recipe.id()))).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn source_changes_corruption_and_overlapping_writers() {
        let dir = std::env::temp_dir().join(format!(
            "gw-blob-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let recipe = |src: &[u8]| {
            let mut r = Recipe::new("preview.v1");
            r.add("source", src).unwrap();
            r
        };
        let a = recipe(b"old");
        let b = recipe(b"new");
        let path = |r: &Recipe| dir.join(format!("{}.gwb", r.id()));
        let build = || Ok(vec![5; 16]);
        assert_eq!(fixed(&dir, &a, 16, build).unwrap().1, Status::Built);
        assert_eq!(fixed(&dir, &a, 16, || panic!()).unwrap().1, Status::Hit);
        fs::copy(path(&a), path(&b)).unwrap();
        assert_eq!(fixed(&dir, &b, 16, build).unwrap().1, Status::Built);
        let mut corrupt = fs::read(path(&a)).unwrap();
        corrupt[0] ^= 1;
        for data in [corrupt, vec![5; 49], vec![0; 31]] {
            fs::write(path(&a), data).unwrap();
            assert_eq!(
                fixed(&dir, &a, 16, build).unwrap(),
                (vec![5; 16], Status::Built)
            );
        }
        assert!(fixed(&dir, &a, 17, build).is_err());
        assert_eq!(fixed(&path(&a), &a, 16, build).unwrap().1, Status::Uncached);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ro = dir.join("read-only");
            fs::create_dir(&ro).unwrap();
            fs::set_permissions(&ro, fs::Permissions::from_mode(0o500)).unwrap();
            let (data, status) = fixed(&ro, &a, 16, build).unwrap();
            fs::set_permissions(&ro, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(data, vec![5; 16]);
            // Privileged test processes can write through permission bits.
            if !ro.join(format!("{}.gwb", a.id())).exists() {
                assert_eq!(status, Status::Uncached);
            }
            fs::remove_dir_all(ro).unwrap();
        }
        fs::remove_file(path(&a)).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let (data, state) = fixed(&dir, &a, 16, build).unwrap();
                    assert_eq!(data, vec![5; 16]);
                    assert_ne!(state, Status::Uncached);
                });
            }
        });
        assert_eq!(fixed(&dir, &a, 16, || panic!()).unwrap().1, Status::Hit);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
