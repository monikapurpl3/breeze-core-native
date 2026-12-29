//! The words as Android resources: `android OUT_DIR` writes
//! `values[-xx]/words.xml` there. Placeholders are numbered in the
//! alphabetical order of their names, as the functions of this crate take
//! them.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

type Words = serde_json::Map<String, serde_json::Value>;

/// A message with `%1$s` in the places of its names; with a plural in it, one
/// such message for every form.
fn convert(text: &str) -> Vec<(Option<String>, String)> {
    let mut names = BTreeSet::new();
    let forms = expand(text, &mut names);
    let number = |s: &str| {
        let mut s = escape(s);
        for (i, n) in names.iter().enumerate() {
            s = s.replace(&format!("{{{n}}}"), &format!("%{}$s", i + 1));
        }
        s
    };
    forms.into_iter().map(|(f, t)| (f, number(&t))).collect()
}

fn escape(s: &str) -> String {
    // At the start these two would be a reference to something else.
    let start = if s.starts_with(['?', '@']) { "\\" } else { "" };
    let s = s
        .replace('\\', "\\\\")
        .replace('%', "%%")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('\'', "\\'")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!("{start}{s}")
}

/// The end of what begins with the brace at `open`.
fn close(s: &str, open: usize) -> usize {
    let mut depth = 0;
    for (i, c) in s[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 1 => return open + i,
            '}' => depth -= 1,
            _ => {}
        }
    }
    panic!("a brace that does not close: {s}")
}

fn expand(text: &str, names: &mut BTreeSet<String>) -> Vec<(Option<String>, String)> {
    let mut at = 0;
    while let Some(open) = text[at..].find('{').map(|i| at + i) {
        let end = close(text, open);
        let inside = &text[open + 1..end];
        let Some((name, rest)) = inside.split_once(',') else {
            names.insert(inside.trim().into());
            at = end + 1;
            continue;
        };
        names.insert(name.trim().into());
        let rest = rest.trim().strip_prefix("plural").expect("only plurals");
        let mut rest = rest.trim_start_matches([',', ' ']);
        let mut all = Vec::new();
        while let Some(b) = rest.find('{') {
            let e = close(rest, b);
            let form = rest[..b].trim().to_string();
            let whole = format!("{}{}{}", &text[..open], &rest[b + 1..e], &text[end + 1..]);
            let mut inner = expand(&whole, names);
            assert!(inner.len() == 1, "two plurals in one message: {text}");
            all.push((Some(form), inner.remove(0).1));
            rest = &rest[e + 1..];
        }
        return all;
    }
    vec![(None, text.to_string())]
}

fn snake(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn main() {
    let out = std::env::args().nth(1).expect("where to");
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("words");
    for l in ["en", "fr", "hr", "it", "sl", "sr", "zh"] {
        let mut xml = String::from(
            "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
             <!-- Made by breeze-words/examples/android.rs, from the words there. -->\n\
             <resources>\n",
        );
        // The web UI has some of its own, which are not wanted here.
        for part in ["app", "phone"] {
            let text = std::fs::read_to_string(from.join(format!("{part}_{l}.json"))).unwrap();
            let words: Words = serde_json::from_str(&text).unwrap();
            for (k, v) in &words {
                let name = snake(k);
                let forms = convert(v.as_str().expect("text"));
                if let [(None, t)] = &forms[..] {
                    writeln!(xml, "    <string name=\"{name}\">{t}</string>").unwrap();
                    continue;
                }
                writeln!(xml, "    <plurals name=\"{name}\">").unwrap();
                for (f, t) in forms {
                    let f = f.expect("a form");
                    writeln!(xml, "        <item quantity=\"{f}\">{t}</item>").unwrap();
                }
                xml.push_str("    </plurals>\n");
            }
        }
        xml.push_str("</resources>\n");
        let folder = match l {
            "en" => "values".to_string(),
            l => format!("values-{l}"),
        };
        let dir = Path::new(&out).join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("words.xml"), xml).unwrap();
    }
}
