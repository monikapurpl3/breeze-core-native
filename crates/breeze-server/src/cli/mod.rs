//! The command line. On the machine the server runs on it needs nothing but
//! to be allowed to read the server's folder: then it lets itself in.

pub mod admin;
pub mod backup;
pub mod control;
pub mod diag;
pub mod own;
pub mod proxy;
pub mod setup;

use std::io::{BufRead as _, IsTerminal as _, Write as _};

use zeroize::Zeroizing;

/// What a command says when it cannot go on.
pub type Said<T> = Result<T, String>;

/// Words and flags, in whatever order they were typed.
#[derive(Debug, Default)]
pub struct Args {
    pub words: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

/// These are followed by a value; `--nerd` may be.
const WITH_VALUE: [&str; 11] = [
    "host", "port", "config", "base-url", "ip", "name", "cloud", "account", "out", "server",
    "domain",
];
const ALONE: [&str; 9] = [
    "behind-proxy",
    "no-prompt",
    "password-stdin",
    "passphrase-stdin",
    "yes",
    "force",
    "dry-run",
    "undo",
    "help",
];

impl Args {
    pub fn read(all: impl IntoIterator<Item = String>) -> Said<Args> {
        let mut out = Args::default();
        let mut all = all.into_iter().peekable();
        while let Some(a) = all.next() {
            let Some(f) = a.strip_prefix("--").filter(|f| !f.is_empty()) else {
                match &a[..] {
                    "-h" => out.flags.push(("help".into(), None)),
                    "-y" => out.flags.push(("yes".into(), None)),
                    _ => out.words.push(a),
                }
                continue;
            };
            let (name, mut value) = match f.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (f.to_string(), None),
            };
            if WITH_VALUE.contains(&&name[..]) {
                value = value.or_else(|| all.next());
                if value.is_none() {
                    return Err(format!("--{name} needs a value"));
                }
            } else if name == "nerd" {
                value = value.or_else(|| all.next_if(|v| !v.starts_with('-')));
            } else if !ALONE.contains(&&name[..]) {
                return Err(format!("there is no --{name}; see breeze-core help"));
            }
            out.flags.push((name, value));
        }
        Ok(out)
    }

    pub fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|(f, _)| f == flag)
    }

    pub fn value(&self, flag: &str) -> Option<&str> {
        let mut all = self.flags.iter().rev();
        all.find(|(f, _)| f == flag)?.1.as_deref()
    }

    /// The one word a command needs.
    pub fn word(&self, usage: &str) -> Said<&str> {
        let w = self.words.get(1).map(|w| &w[..]);
        w.ok_or(format!("say which: breeze-core {usage}"))
    }
}

/// Ask a person. `None` if there is nobody to ask.
pub fn ask(question: &str) -> Option<String> {
    if !std::io::stdin().is_terminal() {
        return None;
    }
    print!("{question}");
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    let n = std::io::stdin().lock().read_line(&mut line).ok()?;
    (n > 0).then(|| line.trim().to_string())
}

pub fn sure(question: &str) -> bool {
    let said = ask(&format!("{question} [y/N] ")).unwrap_or_default();
    matches!(&said.to_lowercase()[..], "y" | "yes")
}

/// A secret, typed without being shown; or a line of the input, for scripts.
pub fn secret(question: &str, from_input: bool) -> Said<Zeroizing<String>> {
    if from_input {
        let mut line = Zeroizing::new(String::new());
        let read = std::io::stdin().lock().read_line(&mut line);
        read.map_err(|e| format!("nothing to read: {e}"))?;
        return Ok(Zeroizing::new(line.trim_end_matches(['\r', '\n']).into()));
    }
    rpassword::prompt_password(question)
        .map(Zeroizing::new)
        .map_err(|e| format!("nobody to ask for it: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(s: &str) -> Said<Args> {
        Args::read(s.split(' ').map(String::from))
    }

    #[test]
    fn what_was_typed_in_any_order() {
        // As 4.x's own documentation has it.
        let a = read("approve --config /etc/breeze-core/config.json AB12-CD34").unwrap();
        assert_eq!(a.words, ["approve", "AB12-CD34"]);
        assert_eq!(a.value("config"), Some("/etc/breeze-core/config.json"));
        let a = read("serve --host 0.0.0.0 --port=9000 --behind-proxy").unwrap();
        assert_eq!(
            (a.value("host"), a.value("port")),
            (Some("0.0.0.0"), Some("9000"))
        );
        assert!(a.has("behind-proxy") && !a.has("yes"));
        assert_eq!(read("diag --nerd").unwrap().value("nerd"), None);
        assert_eq!(
            read("diag --nerd x.json").unwrap().value("nerd"),
            Some("x.json")
        );
        assert_eq!(read("control kitchen - 24").unwrap().words.len(), 4);
        assert!(read("serve --prot 9000").is_err() && read("serve --port").is_err());
    }
}
