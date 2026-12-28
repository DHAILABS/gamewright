//! A graphics program gets only the text it uses. The landscape's text holds every program of a
//! scene, and a driver reads all it is given: on average a program used a fifth of it. A program
//! whose own text has not changed is also the same program in the next version of a game, and in
//! a place with other materials, so the driver still has it.
//!
//! It works on the text itself: what stands outside every bracket is one item (a function, a
//! structure, a binding, a constant). An item is kept when its name occurs in one that is kept.
//! A name with two meanings keeps too much, never too little.
use std::{collections::HashMap, ops::Range};

/// Where every item of a text stands, and what it is called.
pub(super) struct Items {
    items: Vec<Range<usize>>,
    /// The items whose names occur in each item.
    needs: Vec<Vec<usize>>,
    names: HashMap<String, usize>,
    /// Directives, and what has no name.
    always: Vec<usize>,
}
impl Items {
    pub fn of(source: &str) -> Self {
        let mut found = Self { items: vec![], needs: vec![], names: HashMap::new(), always: vec![] };
        let s = source.as_bytes();
        let (mut i, mut start, mut depth) = (0, None, 0usize);
        let mut words: Vec<Range<usize>> = vec![];
        let mut said = vec![];
        while i < s.len() {
            match s[i] {
                b'/' if s.get(i + 1) == Some(&b'/') => {
                    while i < s.len() && s[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
                b'/' if s.get(i + 1) == Some(&b'*') => {
                    let mut open = 0;
                    loop {
                        match s.get(i..i + 2) {
                            Some(b"/*") => (open, i) = (open + 1, i + 2),
                            Some(b"*/") => (open, i) = (open - 1, i + 2),
                            Some(_) => i += 1,
                            None => i = s.len(),
                        }
                        if open == 0 || i == s.len() {
                            break;
                        }
                    }
                    continue;
                }
                c if c.is_ascii_whitespace() => {
                    i += 1;
                    continue;
                }
                c => {
                    // A lone semicolon after a structure belongs to nothing.
                    if start.is_none() && c == b';' {
                        i += 1;
                        continue;
                    }
                    start.get_or_insert(i);
                    if c.is_ascii_alphanumeric() || c == b'_' || !c.is_ascii() {
                        let from = i;
                        while i < s.len() && (s[i].is_ascii_alphanumeric() || s[i] == b'_' || !s[i].is_ascii()) {
                            i += 1;
                        }
                        words.push(from..i);
                        continue;
                    }
                    i += 1;
                    let ends = match c {
                        b'{' | b'(' | b'[' => {
                            depth += 1;
                            false
                        }
                        b'}' | b')' | b']' => {
                            depth = depth.saturating_sub(1);
                            depth == 0 && c == b'}'
                        }
                        b';' => depth == 0,
                        _ => false,
                    };
                    if ends {
                        let words = std::mem::take(&mut words);
                        found.push(source, start.take().unwrap()..i, &words);
                        said.push(words);
                    }
                }
            }
        }
        for words in said {
            let mut needs: Vec<_> = words.into_iter().filter_map(|w| found.names.get(&source[w]).copied()).collect();
            needs.sort_unstable();
            needs.dedup();
            found.needs.push(needs);
        }
        found
    }
    fn push(&mut self, source: &str, text: Range<usize>, words: &[Range<usize>]) {
        // Attributes stand before the word that says what an item is, `var<...>` between it and the name.
        let kind = words.iter().position(|w| {
            matches!(&source[w.clone()], "fn" | "struct" | "var" | "const" | "override" | "alias")
        });
        let name = kind.and_then(|k| {
            let mut angle = 0;
            let mut at = words[k].end;
            words[k + 1..].iter().find(|w| {
                angle += source[at..w.start].matches('<').count() as i32 - source[at..w.start].matches('>').count() as i32;
                at = w.end;
                angle == 0
            })
        });
        let number = self.items.len();
        match name {
            Some(name) => {
                self.names.insert(source[name.clone()].to_owned(), number);
            }
            None => self.always.push(number),
        }
        self.items.push(text);
    }
    /// The text that `entries` need, in its old order and without comments between items. None
    /// when one of them is not in it.
    pub fn trim(&self, source: &str, entries: &[&str]) -> Option<String> {
        let mut open = self.always.clone();
        for entry in entries {
            open.push(*self.names.get(*entry)?);
        }
        let mut kept = vec![false; self.items.len()];
        while let Some(i) = open.pop() {
            if !std::mem::replace(&mut kept[i], true) {
                open.extend(&self.needs[i]);
            }
        }
        let mut text = String::new();
        for (item, _) in self.items.iter().zip(&kept).filter(|(_, kept)| **kept) {
            text.push_str(&source[item.clone()]);
            text.push('\n');
        }
        Some(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_keeps_what_it_calls_and_nothing_else() {
        let source = "// fn no() {}\nenable f16;\nstruct Eye { at: vec3f, };\nstruct Rest { x: f32 }\n\
            @group(0) @binding(0) var<uniform> eye: Eye;\n@group(0) @binding(1) var<storage, read> rest: Rest;\n\
            const DEEP = array(1., 2.);\nalias Far = Eye;\n/* a /* b */ fn c() {} */\n\
            fn low(x: f32) -> f32 { if x > 1. { return DEEP[0]; } return x; }\nfn lone() { }\n\
            @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(eye.at, low(1.)); }\n\
            @fragment fn fs() -> @location(0) vec4f { return vec4f(rest.x); }";
        let items = Items::of(source);
        let text = items.trim(source, &["vs"]).unwrap();
        for there in ["enable f16;", "struct Eye", "var<uniform> eye", "const DEEP", "fn low", "@vertex fn vs"] {
            assert!(text.contains(there), "{there} is gone:\n{text}");
        }
        for gone in ["Rest", "rest", "alias", "lone", "fn fs", "fn no", "fn c"] {
            assert!(!text.contains(gone), "{gone} is still there:\n{text}");
        }
        assert!(items.trim(source, &["vs", "fs"]).unwrap().contains("var<storage, read> rest"));
        assert!(items.trim(source, &["nothing"]).is_none());
    }
    /// What an entry point reads decides its layout, so the two must agree on that to the letter.
    #[test]
    fn every_landscape_program_keeps_its_bindings_in_its_own_text() {
        let crate::renderer::w::ShaderSource::Wgsl(source) = crate::landscape::shader().source else { unreachable!() };
        let read = |text: &str| {
            let module = naga::front::wgsl::parse_str(text).unwrap_or_else(|e| panic!("{}", e.emit_to_string(text)));
            let info = naga::valid::Validator::new(Default::default(), naga::valid::Capabilities::all())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{e:?}"));
            let uses: Vec<_> = module.entry_points.iter().enumerate().map(|(i, e)| {
                // The compiler lists them in the order it first meets them, which says nothing.
                let mut uses: Vec<_> = module.global_variables.iter()
                    .filter(|(h, _)| !info.get_entry_point(i)[*h].is_empty())
                    .map(|(h, v)| (v.name.clone(), v.binding.clone().map(|b| (b.group, b.binding)), info.get_entry_point(i)[h]))
                    .collect();
                uses.sort_by_key(|(name, at, _)| (*at, name.clone()));
                (e.name.clone(), uses)
            }).collect();
            uses
        };
        let whole = read(&source);
        assert!(whole.len() > 40, "only {} entry points", whole.len());
        let items = Items::of(&source);
        let mut length = 0;
        for (name, uses) in &whole {
            let text = items.trim(&source, &[name]).unwrap();
            let own = read(&text);
            assert_eq!(own.iter().find(|(n, _)| n == name).map(|(_, u)| u), Some(uses), "{name}");
            length += text.len();
        }
        let share = length as f32 / (source.len() * whole.len()) as f32;
        eprintln!("{} entry points, {:.0} % of the text each", whole.len(), share * 100.);
        assert!(share < 0.5);
    }
}
