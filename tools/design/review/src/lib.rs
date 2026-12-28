//! Local, versioned proposals for adapters whose source data is managed elsewhere.
//! The game supplies a fixed catalog, a source fingerprint and its own validation.
#![forbid(unsafe_code)]
pub mod art;
use anyhow::{Context, Result, bail, ensure};
use gw_design_link::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};

pub trait Adapter {
    /// The revision must fingerprint the input data and schema.
    fn load(&self) -> Result<Project>;
    fn validate(&self, draft: &Parts) -> Result<()>;
    /// Return a machine-readable pointer back to the game's native record.
    fn location(&self, id: &str, part: &Part) -> Value;
    /// Translate changes to ordered relationships to the native owning records.
    fn progression_changes(&self, _p: &Project, _after: &Parts) -> Vec<Value> {
        vec![]
    }
    /// Game-specific implementation and verification steps for an agent.
    fn follow_up(&self, _before: &Part, _after: &Part) -> Vec<String> {
        vec![]
    }
}

#[derive(Serialize, Deserialize)]
struct Proposal {
    version: u64,
    base: String,
    summary: String,
    saved_at: u64,
    changes: Vec<Value>,
    #[serde(default)]
    assets: std::collections::BTreeMap<String, Value>,
    draft: Draft,
}

pub struct Review<A> {
    adapter: A,
    dir: PathBuf,
}
impl<A: Adapter> Review<A> {
    pub fn new(adapter: A, dir: PathBuf) -> Self {
        Self { adapter, dir }
    }
    fn latest(&self) -> Result<u64> {
        if !self.dir.try_exists()? {
            return Ok(0);
        }
        let mut n = 0;
        while self.file(n + 1).try_exists()? {
            n += 1;
        }
        Ok(n)
    }
    fn file(&self, n: u64) -> PathBuf {
        self.dir.join(format!("{n:08}.json"))
    }
    fn read(&self, n: u64) -> Result<Proposal> {
        let proposal: Proposal = serde_json::from_reader(fs::File::open(self.file(n))?)?;
        ensure!(proposal.version == n, "Wrong proposal number");
        Ok(proposal)
    }
    fn original(p: &Project) -> Draft {
        Draft {
            parts: p.parts.clone(),
            flags: p.flags.clone(),
        }
    }
    fn check(&self, p: &Project, d: &Draft) -> Result<()> {
        ensure!(
            p.parts.keys().eq(d.parts.keys()),
            "This adapter edits existing records only"
        );
        p.validate(&d.parts).map_err(anyhow::Error::msg)?;
        ensure!(
            d.flags.iter().all(|f| !f.task.trim().is_empty()
                && (d.parts.contains_key(&f.part)
                    || p.flags
                        .iter()
                        .any(|old| old.task == f.task && old.part == f.part))),
            "Invalid review flag"
        );
        self.adapter.validate(&d.parts)
    }
    fn open(&self) -> Result<(Project, String, u64)> {
        let mut p = self.adapter.load()?;
        let base = p.revision.clone();
        let n = self.latest()?;
        p.proposals = true;
        p.versions = vec![Version {
            number: 0,
            summary: "Source catalog".into(),
        }];
        for i in 1..=n {
            let entry = self.read(i)?;
            ensure!(
                entry.base == base || entry.draft.parts.is_empty(),
                "Catalog changed since proposal {i}. Review --changes before choosing a new --reviews directory."
            );
            p.versions.push(Version {
                number: i,
                summary: entry.summary,
            });
            if i == n {
                p.flags = entry.draft.flags;
                let mut draft = Self::original(&p);
                draft.parts.extend(entry.draft.parts);
                if let Some(g) = &p.progression {
                    g.refresh(&mut draft.parts).map_err(anyhow::Error::msg)?;
                }
                self.check(&p, &draft)?;
                p.parts = draft.parts;
            }
        }
        p.revision = format!("{base}/{n}");
        self.check(&p, &Self::original(&p))?;
        Ok((p, base, n))
    }
    fn diff(&self, p: &Project, after: &Parts) -> Vec<Value> {
        let mut changes = self.adapter.progression_changes(p, after);
        for (id, before) in &p.parts {
            let next = &after[id];
            if before == next {
                continue;
            }
            let fields: Vec<_> = next
                .values
                .iter()
                .filter(|(key, v)| {
                    before.values[*key] != **v
                        && !p.progression.as_ref().is_some_and(|g| {
                            g.derived(id, key)
                                || (key.as_str() == progression::DIRECT
                                    && g.tracks.contains_key(id))
                        })
                })
                .map(|(key, v)| json!({"field":key,"before":before.values[key],"after":v}))
                .collect();
            if fields.is_empty() && before.needs == next.needs {
                continue;
            }
            let refs: Vec<_> = after
                .iter()
                .filter(|(_, part)| p.references(part).any(|k| k == id) || part.needs.contains(id))
                .map(|(key, _)| key)
                .collect();
            changes.push(json!({"part":id,"kind":next.kind,"source":self.adapter.location(id,next),"fields":fields,
                "follow_up":self.adapter.follow_up(before,next),"required_by":refs,"needs_before":before.needs,"needs_after":next.needs}));
        }
        changes
    }
    pub fn request(&self, request: Request) -> Result<Reply> {
        match request {
            Request::Open => Ok(Reply::Project(Box::new(self.open()?.0))),
            Request::Save {
                revision,
                draft,
                summary,
            } => {
                let (p, base, n) = self.open()?;
                ensure!(
                    revision == p.revision,
                    "Source or proposals changed. Reload before saving."
                );
                self.check(&p, &draft)?;
                let mut assets = if n > 0 {
                    self.read(n)?.assets
                } else {
                    Default::default()
                };
                for flag in &draft.flags {
                    if let Some(file) = p.art.files.get(&flag.part)
                        && !p.flags.contains(flag)
                        && !flag.resolved
                    {
                        let owners: Vec<_> = p
                            .art
                            .links
                            .iter()
                            .filter(|(_, ids)| ids.contains(&flag.part))
                            .map(|(id, _)| id)
                            .collect();
                        assets.insert(
                            flag.part.clone(),
                            json!({"file":file,"sha256":art::stamp(file)?,"used_by":owners}),
                        );
                    }
                }
                let changes = self.diff(&p, &draft.parts);
                let original = self.adapter.load()?;
                ensure!(original.revision == base, "Source changed during save");
                let mut draft = draft;
                draft.parts.retain(|id, part| {
                    if let Some(g) = &original.progression {
                        // Persist only source edits. Rebuild the inverse links on open/restore.
                        for (key, value) in &mut part.values {
                            if g.derived(id, key) {
                                *value = original.parts[id].values[key].clone();
                            }
                        }
                    }
                    part.kind != art::KIND && original.parts.get(id) != Some(part)
                });
                let entry = Proposal {
                    assets,
                    version: n + 1,
                    base,
                    summary: if summary.trim().is_empty() {
                        "Design proposal".into()
                    } else {
                        summary
                    },
                    saved_at: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_secs(),
                    changes,
                    draft,
                };
                fs::create_dir_all(&self.dir)?;
                let mut tmp = tempfile::NamedTempFile::new_in(&self.dir)?;
                serde_json::to_writer(&mut tmp, &entry)?;
                tmp.as_file().sync_all()?;
                tmp.persist_noclobber(self.file(n + 1))
                    .context("Another proposal arrived. Reload before saving.")?;
                Ok(Reply::Project(Box::new(self.open()?.0)))
            }
            Request::Restore { number } => {
                let (p, _, n) = self.open()?;
                ensure!(number <= n, "Unknown proposal");
                let mut d = Self::original(&self.adapter.load()?);
                if number > 0 {
                    let snapshot = self.read(number)?.draft;
                    d.parts.extend(snapshot.parts);
                    if let Some(g) = &p.progression {
                        g.refresh(&mut d.parts).map_err(anyhow::Error::msg)?;
                    }
                    d.flags = snapshot.flags;
                }
                self.check(&p, &d)?;
                Ok(Reply::Restored(d))
            }
            _ => bail!("Unsupported action in a local review"),
        }
    }
    pub fn changes(&self, since: u64) -> Result<Value> {
        let n = self.latest()?;
        ensure!(since <= n, "Unknown proposal {since}");
        let current = self.adapter.load()?;
        let mut edits = vec![];
        let mut flags = vec![];
        let mut external = false;
        let mut assets = std::collections::BTreeMap::new();
        for i in since.max(1)..=n {
            let entry = self.read(i)?;
            external |= entry.base != current.revision;
            if i > since {
                edits.push(
                    json!({"version":i,"source_revision":entry.base,"saved_at":entry.saved_at,
                    "summary":entry.summary,"changes":entry.changes,"flags":entry.draft.flags}),
                );
            }
            assets = entry.assets;
            flags = entry.draft.flags;
        }
        flags.retain(|f| !f.resolved);
        assets.retain(|id, _| flags.iter().any(|f| &f.part == id));
        for (id, info) in &mut assets {
            let now = current
                .art
                .files
                .get(id)
                .and_then(|path| art::stamp(path).ok());
            info["current_sha256"] = json!(now);
            info["changed"] = json!(info["sha256"] != info["current_sha256"]);
        }
        Ok(
            json!({"format":1,"mode":"proposal","source":current.source,"source_revision":current.revision,
            "reviews":self.dir,"since":since,"latest":n,"external_edit":external,"revisions":edits,"open_tasks":flags,"artwork":assets,
            "next_steps":["Check open tasks and artwork paths against the current source and file fingerprints","Review field changes and dependents in the authoritative game source","Validate in the game before resolving flags"]}),
        )
    }
    pub fn run(&self, args: &[String]) -> Result<()> {
        match args {
            [] => {
                self.open()?;
                let editor = match env::var_os("GW_DESIGN_EDITOR") {
                    Some(path) => PathBuf::from(path),
                    None if env::current_exe()?
                        .file_stem()
                        .is_some_and(|s| s == "gw-design") =>
                    {
                        env::current_exe()?
                    }
                    _ => bail!("Launch through gw-design --adapter"),
                };
                launch(editor, |req| {
                    self.request(req)
                        .unwrap_or_else(|e| Reply::Error(format!("{e:#}")))
                })?;
            }
            [cmd] if cmd == "--validate" => {
                let (p, _, n) = self.open()?;
                let mut counts = std::collections::BTreeMap::<String, usize>::new();
                for part in p.parts.values() {
                    *counts.entry(part.kind.clone()).or_default() += 1;
                }
                println!(
                    "{}",
                    json!({"valid":true,"title":p.title,"version":n,"counts":counts,"source":p.source,"reviews":self.dir})
                );
            }
            [cmd, rest @ ..] if cmd == "--changes" || cmd == "--watch" => {
                let mut since = match rest {
                    [] => 0,
                    [arg, n] if arg == "--since" => n.parse()?,
                    _ => bail!("Expected --since N"),
                };
                let mut cursor = None;
                loop {
                    let report = self.changes(since)?;
                    since = report["latest"].as_u64().unwrap();
                    let stamp = (
                        since,
                        report["source_revision"].clone(),
                        report["artwork"].clone(),
                    );
                    if cursor.as_ref() != Some(&stamp) {
                        println!("{report}");
                        std::io::stdout().flush()?;
                        cursor = Some(stamp);
                    }
                    if cmd == "--changes" {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            }
            _ => bail!("Expected --validate, --changes or --watch [--since N]"),
        }
        Ok(())
    }
}

pub fn default_dir(name: &str) -> Result<PathBuf> {
    let root = env::var_os("XDG_DATA_HOME")
        .or_else(|| env::var_os("LOCALAPPDATA"))
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|p| p.join(".local/share")))
        .context("Specify --reviews DIR")?;
    Ok(root.join(Path::new("gamewright/design/reviews")).join(name))
}
