//! Small string catalogues for menus, prompts and action descriptions.
//! Language tags accept regional subtags and POSIX spelling (nb_NO.UTF-8).
//! Values are plain text, without markup or recursive expansion.
mod table;
use anyhow::{Result, bail, ensure};
use std::collections::BTreeMap;
type Strings = BTreeMap<String, String>;
pub struct Catalogue {
    base: String,
    languages: BTreeMap<String, Strings>,
}
pub struct Language<'a> {
    pub tag: &'a str,
    layers: Vec<&'a Strings>,
}
fn normalize(tag: &str) -> String {
    tag.split(['.', '@'])
        .next()
        .unwrap_or("")
        .trim()
        .replace('_', "-")
        .to_ascii_lowercase()
}
fn parents(tag: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(tag), |s| s.rsplit_once('-').map(|p| p.0))
}
impl Catalogue {
    /// The base language declares the keys. Translations can omit keys.
    /// Reject typos, empty translations and duplicate normalized locale tags.
    pub fn load(base: &str, files: &[(&str, &str)]) -> Result<Self> {
        let base = normalize(base);
        let mut languages = BTreeMap::new();
        for &(name, json) in files {
            let tag = normalize(name);
            ensure!(
                tag.split('-')
                    .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric())),
                "invalid language {name}"
            );
            let values: Strings = serde_json::from_str(json)?;
            ensure!(
                values
                    .iter()
                    .all(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty()),
                "empty key or value in {tag}"
            );
            ensure!(
                languages.insert(tag, values).is_none(),
                "duplicate language {name}"
            );
        }
        let Some(master) = languages.get(&base) else {
            bail!("missing default language {base}")
        };
        ensure!(!master.is_empty(), "empty default language {base}");
        for (tag, strings) in &languages {
            for key in strings.keys() {
                ensure!(master.contains_key(key), "unknown key {tag}/{key}");
            }
        }
        Ok(Self { base, languages })
    }
    /// Resolve the closest available language, then each less-specific
    /// language and finally the base. Resolve once per locale change.
    pub fn select(&self, requested: &str) -> Language<'_> {
        let normalized = normalize(requested);
        let mut layers = vec![];
        let mut tag = None;
        for key in parents(&normalized) {
            if let Some((actual, strings)) = self.languages.get_key_value(key) {
                tag.get_or_insert(actual.as_str());
                if actual == &self.base {
                    break;
                }
                layers.push(strings);
            }
        }
        layers.push(&self.languages[&self.base]);
        Language {
            tag: tag.unwrap_or(&self.base),
            layers,
        }
    }
    /// Keys rendered through fallback. Useful for release checks.
    pub fn missing(&self, requested: &str) -> Vec<&str> {
        let tag = normalize(requested);
        let table = self.languages.get(&tag);
        self.languages[&self.base]
            .keys()
            .filter(|k| table.is_none_or(|t| !t.contains_key(*k)))
            .map(String::as_str)
            .collect()
    }
}
impl Language<'_> {
    /// Unknown keys remain visible for inspection.
    pub fn text<'a>(&'a self, key: &'a str) -> &'a str {
        self.layers
            .iter()
            .find_map(|table| table.get(key))
            .map_or(key, String::as_str)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn region_parent_and_default() {
        let cat = Catalogue::load(
            "en",
            &[
                ("en", r#"{"open":"Open","close":"Close","reset":"Reset"}"#),
                ("nb", r#"{"open":"Åpne","close":"Lukk"}"#),
                ("nb-no", r#"{"close":"Steng"}"#),
            ],
        )
        .unwrap();
        let l = cat.select("nb_NO.UTF-8");
        assert_eq!(
            (l.tag, l.text("open"), l.text("close"), l.text("reset")),
            ("nb-no", "Åpne", "Steng", "Reset")
        );
        assert_eq!(l.text("typo"), "typo");
        assert_eq!(cat.select("nb-SE").tag, "nb");
        assert_eq!(cat.select("ja").tag, "en");
        assert_eq!(cat.missing("nb"), ["reset"]);
    }
    #[test]
    fn reject_malformed_or_stale_translations() {
        let base = ("en", r#"{"pause":"Pause"}"#);
        for extra in [
            ("EN", "{}"),
            ("nb", r#"{"paused":"Stopp"}"#),
            ("nb", r#"{"pause":" "}"#),
            ("nb-", "{}"),
        ] {
            assert!(Catalogue::load("en", &[base, extra]).is_err());
        }
        assert!(Catalogue::load("en", &[]).is_err());
    }
}

impl Language<'_> {
    /// Integer cardinal selection. Falls back to the base language and then
    /// the other form when a regional form was omitted.
    pub fn cardinal<'a>(&'a self, key:&'a str, n:i64)->&'a str {
        let n=n.unsigned_abs();
        let suffix=match self.tag.split('-').next().unwrap_or_default(){
            "ar"=>match n {0=>"zero",1=>"one",2=>"two",_ if (3..=10).contains(&(n%100))=>"few",_ if n%100>=11=>"many",_=>"other"},
            "ru"|"uk"=>match (n%10,n%100){
                (1,11)=>"many",(1,_)=>"one",(2..=4,12..=14)=>"many",(2..=4,_)=>"few",_=>"many"
            },
            "ja"|"zh"|"ko"=>"other",
            "fr" if n<=1=>"one",
            _ if n==1=>"one",
            _=>"other",
        };
        for form in [suffix,"other"]{
            let lookup=format!("{key}.{form}");
            if let Some(text)=self.layers.iter().find_map(|map|map.get(&lookup)){return text}
        }
        self.text(key)
    }
}
#[test]
fn cardinal_variants(){
    let c=Catalogue::load("en",&[("en",r#"{"key.one":"one","key.few":"few","key.many":"many","key.other":"other"}"#),("ru","{}")]).unwrap();
    let l=c.select("ru-RU");assert_eq!(l.cardinal("key",21),"one");assert_eq!(l.cardinal("key",12),"many");assert_eq!(l.cardinal("key",23),"few");
    assert_eq!(c.select("en").cardinal("key",i64::MIN),"other");
}
