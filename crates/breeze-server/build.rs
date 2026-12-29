//! Takes the web UI in, as `crates/breeze-web/build.sh` left it: every file
//! compressed already. Without it the server is whole, but has no pages.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, fs};

fn files(dir: &Path, into: &mut Vec<PathBuf>) {
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        match f.path() {
            p if p.is_dir() => files(&p, into),
            p => into.push(p),
        }
    }
}

fn main() {
    let dist = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../breeze-web/dist");
    println!("cargo::rerun-if-changed={}", dist.display());
    println!("cargo::rerun-if-env-changed=BREEZE_COMMIT");
    let mut all = Vec::new();
    files(&dist, &mut all);
    all.sort();
    let mut out = String::from("pub static FILES: &[(&str, &str, &[u8])] = &[\n");
    for f in all {
        let path = f
            .strip_prefix(&dist)
            .unwrap()
            .to_str()
            .unwrap()
            .replace('\\', "/");
        let Some(path) = path.strip_suffix(".br") else {
            continue;
        };
        let kind = match path.rsplit('.').next() {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("svg") => "image/svg+xml",
            Some("wasm") => "application/wasm",
            _ => "application/octet-stream",
        };
        let from = f.canonicalize().unwrap();
        writeln!(
            out,
            "(\"/{path}\", {kind:?}, include_bytes!({:?})),",
            from.to_str().unwrap()
        )
        .unwrap();
    }
    out.push_str("];\n");
    fs::write(
        Path::new(&env::var("OUT_DIR").unwrap()).join("pages.rs"),
        out,
    )
    .unwrap();
}
