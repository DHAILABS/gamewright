//! Publish selected local asset directories, including files with no gameplay owner.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
pub const KIND: &str = "art_asset";

pub fn scan(project: &mut Project, dir: &Path, prefix: &str) -> Result<()> {
    if !project.kinds.contains_key(KIND) {
        project.kinds.insert(
            KIND.into(),
            Kind {
                fields: BTreeMap::from([
                    ("Name".into(), Field::Display),
                    ("File".into(), Field::Display),
                ]),
                defaults: None,
                accepts: vec![],
                spatial_only: false,
                collection: Some(Collection {
                    title: "Art".into(),
                    singular: "Asset".into(),
                    placement: None,
                    sections: vec![],
                }),
            },
        );
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let Some(file) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if file.starts_with('.') {
            continue;
        }
        let relative = if prefix.is_empty() {
            file.into()
        } else {
            format!("{prefix}/{file}")
        };
        if entry.file_type()?.is_dir() {
            scan(project, &path, &relative)?;
            continue;
        }
        if !entry.file_type()?.is_file()
            || !matches!(
                path.extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default()
                    .to_lowercase()
                    .as_str(),
                "png" | "jpg" | "jpeg" | "glb"
            )
        {
            continue;
        }
        let id = format!("art:{relative}");
        let title = path
            .file_stem()
            .unwrap()
            .to_string_lossy()
            .replace('_', " ");
        let record = Part {
            kind: KIND.into(),
            values: BTreeMap::from([
                ("Name".into(), json!(title)),
                ("File".into(), json!(relative)),
            ]),
            needs: vec![],
        };
        ensure!(
            project.parts.insert(id.clone(), record).is_none(),
            "Duplicate asset {id}"
        );
        project.fixed.push(id.clone());
        project.art.files.insert(id, path);
    }
    Ok(())
}

pub fn stamp(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

struct Folder(PathBuf);
impl Adapter for Folder {
    fn load(&self) -> Result<Project> {
        let mut p = Project {
            progression: None,
            art: Art::default(),
            title: self
                .0
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into(),
            source: self.0.display().to_string(),
            revision: format!(
                "{:x}",
                Sha256::digest(self.0.as_os_str().as_encoded_bytes())
            ),
            focus: String::new(),
            can_pick: false,
            proposals: true,
            zone: false,
            files: false,
            walk: false,
            kinds: BTreeMap::new(),
            parts: Parts::new(),
            fixed: vec![],
            cases: vec![],
            flags: vec![],
            versions: vec![],
            places: vec![],
        };
        scan(&mut p, &self.0, "")?;
        ensure!(
            !p.parts.is_empty(),
            "No GLB, PNG or JPEG files under {}",
            self.0.display()
        );
        Ok(p)
    }
    fn validate(&self, _: &Parts) -> Result<()> {
        Ok(())
    }
    fn location(&self, _: &str, part: &Part) -> Value {
        part.values["File"].clone()
    }
}
pub fn browse(path: &Path, args: &[String]) -> Result<()> {
    let root = path.canonicalize()?;
    let key = format!("{:x}", Sha256::digest(root.as_os_str().as_encoded_bytes()));
    Review::new(Folder(root), default_dir("art")?.join(&key[..20])).run(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remarks_track_replaced_artwork_without_modifying_it() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("sample.glb");
        fs::write(&path, b"initial").unwrap();
        let review = Review::new(Folder(root.path().into()), root.path().join("reviews"));
        let (p, _, _) = review.open().unwrap();
        let key = "art:sample.glb";
        let mut draft = Review::<Folder>::original(&p);
        draft.flags.push(Flag {
            part: key.into(),
            task: "Check silhouette".into(),
            resolved: false,
        });
        review
            .request(Request::Save {
                revision: p.revision,
                draft,
                summary: "Art".into(),
            })
            .unwrap();
        let saved = review.changes(0).unwrap();
        assert_eq!(saved["artwork"][key]["changed"], false);
        assert_eq!(saved["artwork"][key]["file"], path.to_str().unwrap());
        assert_eq!(fs::read(&path).unwrap(), b"initial");
        fs::write(&path, b"revised").unwrap();
        assert_eq!(review.changes(1).unwrap()["artwork"][key]["changed"], true);
        let (current, _, _) = review.open().unwrap();
        let mut done = Review::<Folder>::original(&current);
        done.flags[0].resolved = true;
        review
            .request(Request::Save {
                revision: current.revision,
                draft: done,
                summary: "Reviewed".into(),
            })
            .unwrap();
        assert_eq!(review.changes(1).unwrap()["open_tasks"], json!([]));
    }
}
