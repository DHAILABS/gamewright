//! Offline, human-readable sections and machine-readable search results.
use serde_json::json;
pub const GUIDE: &str = include_str!("../templates/stage/API.md");
pub fn search(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let terms: Vec<_> = args
        .iter()
        .filter(|x| *x != "--json" && *x != "--symbols")
        .flat_map(|v| v.split_whitespace())
        .map(|v| v.to_lowercase())
        .collect();
    if args.iter().any(|arg| arg == "--symbols") {
        let file = super::new::engine().join("api.json");
        if !file.is_file() {
            return Err("no local signature index, run cargo run --locked -p gw -- install --docs from source, then use the installed gw".into());
        }
        let index: serde_json::Value = serde_json::from_slice(&std::fs::read(file)?)?;
        let items = index["items"].as_array().ok_or("invalid API index")?;
        let results: Vec<_> = items
            .iter()
            .filter(|row| {
                let path = row["path"].as_str().unwrap_or_default().to_lowercase();
                terms.iter().all(|term| path.contains(term))
            })
            .collect();
        if args.iter().any(|arg| arg == "--json") {
            println!("{}", json!({"query":terms,"results":results}));
        } else {
            if results.is_empty() {
                return Err("no matching Rust paths".into());
            }
            for row in results {
                println!(
                    "{}\n    {}",
                    row["path"].as_str().unwrap_or_default(),
                    row["signature"].as_str().unwrap_or_default()
                );
                if let Some(s) = row["summary"].as_str().filter(|s| !s.is_empty()) {
                    println!("    {s}");
                }
            }
        }
        return Ok(());
    }
    let mut hits = vec![];
    for section in GUIDE.split("\n## ").skip(1) {
        let (title, body) = section.split_once('\n').unwrap();
        let lower = section.to_lowercase();
        if terms.iter().all(|key| lower.contains(key)) {
            hits.push(json!({"topic":title,"body":body.trim()}));
        }
    }
    if args.iter().any(|arg| arg == "--json") {
        println!("{}", json!({"query":terms,"results":hits}));
    } else if terms.is_empty() {
        println!("{GUIDE}")
    } else {
        if hits.is_empty() {
            return Err("no matching section, try gw api".into());
        }
        for h in hits {
            println!(
                "## {}\n{}\n",
                h["topic"].as_str().unwrap(),
                h["body"].as_str().unwrap()
            );
        }
    }
    Ok(())
}
