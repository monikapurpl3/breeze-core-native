//! What a person waits for, on a real unit: `tap CONFIG.json "Unit name"`.
//!
//! Moves the setpoint of a unit that is off by a degree and back, and leaves
//! it as it was. Prints no token, key or address.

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
    let start = Instant::now();
    let unit = Unit::start(
        Config {
            id: u["id"].as_u64().unwrap(),
            at: format!("{}:{}", text("ip"), u["port"]).parse().unwrap(),
            token: hex(text("token")),
            key: hex(text("key")).try_into().unwrap(),
        },
        Timing::default(),
    );
    let ms = |t: Instant| format!("{:>6.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let mut news = unit.follow();
    let was = news
        .wait_for(|s| s.state.is_some())
        .await
        .unwrap()
        .state
        .unwrap()
        .setting;
    println!("from nothing to its state:       {}", ms(start));
    let t = Instant::now();
    let now = unit.now();
    println!(
        "its state, asked again:       {:>6} ns",
        t.elapsed().as_nanos()
    );
    assert_eq!(now.state.unwrap().setting, was);
    if was.power {
        return println!("it is on: not touching it");
    }
    let to = |half| Change {
        target_half: Some(half),
        ..Change::default()
    };
    let other = if was.target_half > 40 {
        was.target_half - 2
    } else {
        was.target_half + 2
    };
    for (what, idle) in [
        ("a change, at once:", 0),
        ("a change after 12 s of nothing:", 12),
        ("a change after 40 s of nothing:", 40),
    ] {
        tokio::time::sleep(Duration::from_secs(idle)).await;
        let t = Instant::now();
        let got = unit.change(to(other)).await.unwrap();
        println!("{what:<32} {}", ms(t));
        assert_eq!(got.state.setting.target_half, other);
        assert_eq!(
            unit.change(to(was.target_half))
                .await
                .unwrap()
                .state
                .setting,
            was
        );
    }
    let t = Instant::now();
    let all = (0..10).map(|i| {
        let unit = unit.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60 * i)).await;
            unit.change(to(if i == 9 { other } else { other - i as u8 }))
                .await
                .unwrap()
        })
    });
    let mut last = None;
    for t in all.collect::<Vec<_>>() {
        last = Some(t.await.unwrap());
    }
    println!("a slider, ten steps in 0.54 s:   {}", ms(t));
    assert_eq!(last.unwrap().state.setting.target_half, other);
    assert_eq!(
        unit.change(to(was.target_half))
            .await
            .unwrap()
            .state
            .setting,
        was
    );
    println!("left exactly as it was");
}
