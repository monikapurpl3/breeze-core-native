//! Turns `words/*_<language>.json` into one function per message, so that a
//! message nobody wrote, a language that lacks one, or a name left out of one
//! is a build that fails, and a program carries only the messages it uses.
//!
//! The messages are ICU's, as far as they need to be: `{name}`, and
//! `{count, plural, =0{…} one{…} few{…} other{…}}`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::{env, fs};

const LANGUAGES: [&str; 7] = ["en", "fr", "hr", "it", "sl", "sr", "zh"];
/// Which forms a number can take in each.
const FORMS: [&[&str]; 7] = [
    &["one", "other"],
    &["one", "other"],
    &["one", "few", "other"],
    &["one", "other"],
    &["one", "two", "few", "other"],
    &["one", "few", "other"],
    &["other"],
];

#[derive(Debug)]
enum Part {
    Text(String),
    Name(String),
    Plural(String, Vec<(String, Vec<Part>)>),
}

/// The parts up to the end, or to the brace that closes them.
fn parse(s: &mut std::iter::Peekable<std::str::Chars>, of: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    while let Some(c) = s.next_if(|c| *c != '}') {
        if c != '{' {
            text.push(c);
            continue;
        }
        if !text.is_empty() {
            parts.push(Part::Text(std::mem::take(&mut text)));
        }
        let mut word = String::new();
        while let Some(c) = s.next_if(|c| *c != '}' && *c != ',') {
            word.push(c);
        }
        let name = word.trim().to_string();
        if s.next() == Some('}') {
            parts.push(Part::Name(name));
            continue;
        }
        let mut kind = String::new();
        while let Some(c) = s.next_if(|c| *c != ',') {
            kind.push(c);
        }
        assert_eq!(
            (kind.trim(), s.next()),
            ("plural", Some(',')),
            "{of}: only plurals"
        );
        let mut forms = Vec::new();
        loop {
            while s.next_if(|c| c.is_whitespace()).is_some() {}
            if s.next_if_eq(&'}').is_some() {
                break;
            }
            let mut form = String::new();
            while let Some(c) = s.next_if(|c| *c != '{') {
                form.push(c);
            }
            assert_eq!(s.next(), Some('{'), "{of}: a plural that does not end");
            forms.push((form.trim().to_string(), parse(s, of)));
            assert_eq!(s.next(), Some('}'), "{of}: a form that does not end");
        }
        parts.push(Part::Plural(name, forms));
    }
    if !text.is_empty() {
        parts.push(Part::Text(text));
    }
    parts
}

/// What a message needs to be told, and whether it is a number.
fn names(parts: &[Part], into: &mut BTreeMap<String, bool>) {
    for p in parts {
        match p {
            Part::Text(_) => {}
            Part::Name(n) => {
                into.entry(n.clone()).or_insert(false);
            }
            Part::Plural(n, forms) => {
                into.insert(n.clone(), true);
                forms.iter().for_each(|(_, f)| names(f, into));
            }
        }
    }
}

fn snake(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    if matches!(&out[..], "type" | "for" | "in" | "as" | "move" | "loop") {
        out + "_"
    } else {
        out
    }
}

/// Code that writes the parts into `o`.
fn code(parts: &[Part], language: usize, of: &str, o: &mut String) {
    for p in parts {
        match p {
            Part::Text(t) => write!(o, "o.push_str({t:?});").unwrap(),
            Part::Name(n) => write!(o, "let _ = write!(o, \"{{}}\", {});", snake(n)).unwrap(),
            Part::Plural(n, forms) => {
                let n = snake(n);
                let has = |f: &str| forms.iter().any(|(k, _)| k == f);
                // One form for every number is a choice; some of them is a mistake.
                for f in FORMS[language]
                    .iter()
                    .filter(|_| forms.len() > 1 || !has("other"))
                {
                    assert!(has(f), "{of}: {} needs the form {f:?}", LANGUAGES[language]);
                }
                write!(o, "match (i64::from({n}), form(self, i64::from({n}))) {{").unwrap();
                for (form, parts) in forms {
                    let when = match form.strip_prefix('=') {
                        Some(exactly) => format!("({exactly}, _)"),
                        None if form == "other" => continue,
                        None => {
                            assert!(
                                FORMS[language].contains(&&form[..]),
                                "{of}: {} has no form {form:?}",
                                LANGUAGES[language]
                            );
                            format!("(_, {form:?})")
                        }
                    };
                    write!(o, "{when} => {{").unwrap();
                    code(parts, language, of, o);
                    o.push('}');
                }
                o.push_str("_ => {");
                code(
                    &forms.iter().find(|f| f.0 == "other").unwrap().1,
                    language,
                    of,
                    o,
                );
                o.push_str("}}");
            }
        }
    }
}

fn main() {
    println!("cargo::rerun-if-changed=words");
    let mut all: Vec<Vec<(String, String)>> = vec![Vec::new(); LANGUAGES.len()];
    let mut files: Vec<_> = fs::read_dir("words")
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect();
    files.sort();
    for f in files {
        let stem = f.file_stem().unwrap().to_str().unwrap().to_string();
        let (_, language) = stem.rsplit_once('_').expect("a name like app_en.json");
        let i = LANGUAGES
            .iter()
            .position(|l| *l == language)
            .expect("a known language");
        let text = fs::read_to_string(&f).unwrap();
        let v: serde_json::Map<String, serde_json::Value> =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("{stem}: {e}"));
        for (k, v) in v {
            assert!(
                !all[i].iter().any(|(o, _)| *o == k),
                "{stem}: {k} is there twice"
            );
            all[i].push((k, v.as_str().expect("text").to_string()));
        }
    }
    let mut out = String::from("impl Language {\n");
    for (key, english) in &all[0] {
        let texts: Vec<&str> = (0..LANGUAGES.len())
            .map(|i| {
                let found = all[i].iter().find(|(k, _)| k == key);
                &found
                    .unwrap_or_else(|| panic!("{key} is not in {}", LANGUAGES[i]))
                    .1[..]
            })
            .collect();
        let parsed: Vec<Vec<Part>> = texts
            .iter()
            .map(|t| {
                let mut s = t.chars().peekable();
                let parts = parse(&mut s, key);
                assert!(s.next().is_none(), "{key}: a brace too many");
                parts
            })
            .collect();
        let needs: Vec<BTreeMap<String, bool>> = parsed
            .iter()
            .map(|p| {
                let mut n = BTreeMap::new();
                names(p, &mut n);
                n
            })
            .collect();
        for (i, n) in needs.iter().enumerate() {
            let same = n.keys().eq(needs[0].keys());
            assert!(
                same,
                "{key}: {} names {:?}, English {:?}",
                LANGUAGES[i],
                n.keys(),
                needs[0].keys()
            );
        }
        // A number in any language is a number in all.
        let number = |n: &str| needs.iter().any(|m| m[n]);
        writeln!(out, "/// {}", english.replace('\n', " ")).unwrap();
        let name = snake(key);
        if needs[0].is_empty() {
            writeln!(out, "pub fn {name}(self) -> &'static str {{ match self {{").unwrap();
            for (i, t) in texts.iter().enumerate() {
                writeln!(out, "Language::{} => {t:?},", variant(i)).unwrap();
            }
            out.push_str("} }\n");
            continue;
        }
        let args: Vec<String> = needs[0]
            .keys()
            .map(|n| match number(n) {
                true => format!("{}: impl Into<i64> + Copy + Display", snake(n)),
                false => format!("{}: impl Display", snake(n)),
            })
            .collect();
        writeln!(
            out,
            "pub fn {name}(self, {}) -> String {{ let mut o = String::new(); match self {{",
            args.join(", ")
        )
        .unwrap();
        for (i, p) in parsed.iter().enumerate() {
            write!(out, "Language::{} => {{", variant(i)).unwrap();
            let mut c = String::new();
            code(p, i, key, &mut c);
            // Into<i64> reads better at the call than i64::from does here.
            for n in needs[0].keys().filter(|n| number(n)) {
                let n = snake(n);
                c = c.replace(
                    &format!("i64::from({n})"),
                    &format!("Into::<i64>::into({n})"),
                );
            }
            out.push_str(&c);
            out.push_str("}\n");
        }
        out.push_str("} o }\n");
    }
    out.push_str("}\n");
    for (i, a) in all.iter().enumerate() {
        for (k, _) in a {
            assert!(
                all[0].iter().any(|(e, _)| e == k),
                "{k} is only in {}",
                LANGUAGES[i]
            );
        }
    }
    let to = Path::new(&env::var("OUT_DIR").unwrap()).join("words.rs");
    fs::write(to, out).unwrap();
}

fn variant(i: usize) -> String {
    let l = LANGUAGES[i];
    l[..1].to_uppercase() + &l[1..]
}
