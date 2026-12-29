//! How long a change takes on a real unit, many times over:
//! `changes CONFIG.json "Unit name" SECONDS`. A unit that is off, a degree
//! and back; left as it was.

use std::time::{Duration, Instant};

use breeze_unit::link::Timing;
use breeze_unit::run::{Config, Unit};
use breeze_unit::state::Change;

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let config: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&args[1]).expect("config")).expect("json");
    let u = config["units"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == args[2].as_str())
        .expect("no such unit");
    let text = |k: &str| u[k].as_str().unwrap();
    let at = format!("{}:{}", text("ip"), u["port"]).parse().unwrap();
    let config = Config {
        id: u["id"].as_u64().unwrap(),
        at,
        token: hex(text("token")),
        key: hex(text("key")).try_into().unwrap(),
    };
    let unit = Unit::start(config, Timing::default());
    let was = unit
        .follow()
        .wait_for(|s| s.state.is_some())
        .await
        .unwrap()
        .state
        .unwrap()
        .setting;
    assert!(!was.power, "it is on: not touching it");
    let other = if was.target_half > 40 {
        was.target_half - 2
    } else {
        was.target_half + 2
    };
    let (start, mut took, mut i) = (Instant::now(), vec![], 0u64);
    while start.elapsed() < Duration::from_secs(args[3].parse().unwrap()) || i % 2 == 1 {
        // Pauses of 0 to 3 s, so that routine reads get in the way as in life.
        tokio::time::sleep(Duration::from_millis(i * 733 % 3_000)).await;
        let half = if i % 2 == 0 { other } else { was.target_half };
        let t = Instant::now();
        assert_eq!(
            unit.change(Change {
                target_half: Some(half),
                ..Change::default()
            })
            .await
            .unwrap()
            .state
            .setting
            .target_half,
            half
        );
        took.push(t.elapsed().as_millis());
        i += 1;
    }
    took.sort_unstable();
    println!(
        "{} changes: median {} ms, 90 % within {} ms, slowest {} ms",
        took.len(),
        took[took.len() / 2],
        took[took.len() * 9 / 10],
        took[took.len() - 1]
    );
    println!(
        "{took:?}\nleft as it was: {}",
        unit.now().state.unwrap().setting == was
    );
}
