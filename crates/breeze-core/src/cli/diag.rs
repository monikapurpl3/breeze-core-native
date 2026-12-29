//! `diag`: whether all is well. The same questions as the app's check-up.

use breeze_client::check::{Check, Level, check};
use breeze_words::Language;
use serde_json::{Value, json};

use super::own::{ours, text};
use super::{Args, Said};
use crate::start::Settings;

/// Whether nothing failed.
pub async fn diag(s: &Settings, a: &Args) -> Said<bool> {
    let c = ours(s).await?;
    let mut all: Vec<Check> = Vec::new();
    let who = concat!("breeze-core ", env!("CARGO_PKG_VERSION"));
    check(&c, Language::En, 3, who, |one| {
        let mark = match one.level {
            Level::Heading => {
                println!("\n{}", one.what);
                all.push(one);
                return;
            }
            Level::Passed => "ok  ",
            Level::Note => "    ",
            Level::Warning => "?   ",
            Level::Failed => "BAD ",
        };
        match one.how.is_empty() {
            true => println!("  {mark}{}", one.what),
            false => println!("  {mark}{}: {}", one.what, one.how),
        }
        all.push(one);
    })
    .await;
    if a.has("nerd") {
        let system = c.get::<Value>("/api/system").await.map_err(text)?;
        let all = json!({"checks": all, "system": system});
        let text = serde_json::to_vec_pretty(&all).map_err(text)?;
        let name = a.value("nerd").unwrap_or("breeze-core-diag.json");
        crate::keep::write_private(name.as_ref(), &text)
            .map_err(|e| format!("cannot write {name}: {e}"))?;
        println!("\nAll of it is in {name}. There is no key in it, but names and addresses are.");
    }
    Ok(!all.iter().any(|c| c.level == Level::Failed))
}
