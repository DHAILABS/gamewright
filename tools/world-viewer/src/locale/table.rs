use super::*;

/// Import UTF-8 comma-separated catalogues. The first row is key,en,nb,... .
/// Empty translations inherit. The base language supplies every string.
/// Quoted values may contain commas, doubled quotes and line breaks.
impl Catalogue {
    pub fn from_csv(base: &str, table: &str) -> Result<Self> {
        ensure!(table.len() <= 16 * 1024 * 1024, "catalogue too large");
        let mut input = table.trim_start_matches('\u{feff}').chars().peekable();
        let mut columns = Vec::<(String, Strings)>::new();
        let mut line = 1;
        let base = normalize(base);
        while input.peek().is_some() {
            let start = line;
            let mut cells = vec![];
            loop {
                let mut text = String::new();
                if input.next_if_eq(&'"').is_some() {
                    loop {
                        match input.next() {
                            None => bail!("unclosed quote on line {start}"),
                            Some('"') => {
                                if input.next_if_eq(&'"').is_some() {
                                    text.push('"')
                                } else {
                                    break;
                                }
                            }
                            Some(ch) => {
                                if ch == '\n' {
                                    line += 1;
                                }
                                text.push(ch);
                            }
                        }
                    }
                } else {
                    while let Some(c) = input.next_if(|c| !matches!(*c, ',' | '\r' | '\n')) {
                        ensure!(c != '"', "unexpected quote on line {line}");
                        text.push(c);
                    }
                }
                cells.push(text);
                ensure!(cells.len() <= 129, "too many columns on line {line}");
                match input.next() {
                    None => break,
                    Some(',') => {}
                    Some('\n') => {
                        line += 1;
                        break;
                    }
                    Some('\r') => {
                        input.next_if_eq(&'\n');
                        line += 1;
                        break;
                    }
                    _ => bail!("unexpected character after quotation on line {line}"),
                }
            }
            let mut cells = cells.into_iter();
            let key = cells.next().unwrap();
            if columns.is_empty() {
                ensure!(
                    key == "key" && cells.len() > 0,
                    "expected key and languages in first row"
                );
                for lang in cells {
                    let tag = normalize(&lang);
                    ensure!(
                        tag.split('-')
                            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric())),
                        "invalid language {lang}"
                    );
                    ensure!(
                        !columns.iter().any(|(t, _)| *t == tag),
                        "duplicate language {lang}"
                    );
                    columns.push((tag, Strings::new()));
                }
                ensure!(
                    columns.iter().any(|(t, _)| *t == base),
                    "missing base language {base}"
                );
                continue;
            }
            ensure!(
                cells.len() == columns.len() && !key.trim().is_empty(),
                "invalid row on line {start}"
            );
            for ((tag, map), value) in columns.iter_mut().zip(cells) {
                if value.is_empty() && *tag != base {
                    continue;
                }
                ensure!(
                    !value.trim().is_empty(),
                    "missing {tag}/{key} on line {start}"
                );
                ensure!(
                    map.insert(key.clone(), value).is_none(),
                    "duplicate key {key} on line {start}"
                );
            }
        }
        let languages: BTreeMap<_, _> = columns.into_iter().collect();
        ensure!(
            languages.get(&base).is_some_and(|t| !t.is_empty()),
            "empty catalogue"
        );
        Ok(Self { base, languages })
    }
}

#[test]
fn quoted_csv_and_missing_translations() {
    let c = Catalogue::from_csv(
        "en",
        "\u{feff}key,en,nb\r\nstart,\"Go, \"\"now\"\"\",Gå\r\nnote,\"One\nTwo\",\n",
    )
    .unwrap();
    assert_eq!(c.select("en").text("start"), "Go, \"now\"");
    assert_eq!(c.select("nb_NO").text("note"), "One\nTwo");
    assert_eq!(c.missing("nb"), vec!["note"]);
    for table in [
        "key,en\na,b\na,c",
        "key,en\na,\"bad",
        "key,en,EN\na,b,c",
        "key,en\na,",
        "key,nb\nx,y",
        "key,en\nx,\"hi\"2",
        "key,en\nx,y,z",
    ] {
        assert!(Catalogue::from_csv("en", table).is_err(), "{table}");
    }
}
