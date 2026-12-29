//! How much a server can take: `load URL API_KEY [v1-token]`. It pairs a
//! device (from the server's own machine), asks for every unit's state over
//! and over, one at a time and many at once, and takes itself off the list.

use std::sync::Arc;
use std::time::{Duration, Instant};

use breeze_client::{Client, Old, pair};
use breeze_login::keys::Identity;
use serde_json::{Value, json};

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (url, key) = (&a[0], &a[1]);
    let me = Identity::new();
    let seconds = Duration::from_secs(5);
    let c = match a.get(2) {
        Some(t) => Client::old(std::slice::from_ref(url), key, Old::Token(t.clone())).unwrap(),
        None => {
            let p = pair(url, key, "load test", &me).await.unwrap();
            // Whoever started this approves it.
            println!("CODE {}", p.code);
            while !p.approved().await.unwrap() {
                breeze_client::sleep(20).await;
            }
            Client::new(&p.finish().await.unwrap(), Identity::from_seed(me.seed())).unwrap()
        }
    };
    let c = Arc::new(c);
    let path = "/api/units/state";
    c.get::<Value>(path).await.unwrap();
    for many in [1, 32] {
        let end = Instant::now() + seconds;
        let tasks: Vec<_> = (0..many)
            .map(|_| {
                let c = c.clone();
                tokio::spawn(async move {
                    let mut took = Vec::new();
                    while Instant::now() < end {
                        let t = Instant::now();
                        c.get::<Value>(path).await.unwrap();
                        took.push(t.elapsed().as_secs_f64() * 1e6);
                    }
                    took
                })
            })
            .collect();
        let mut all = Vec::new();
        for t in tasks {
            all.extend(t.await.unwrap());
        }
        all.sort_by(f64::total_cmp);
        let at = |q: f64| all[((all.len() - 1) as f64 * q) as usize].round();
        println!(
            "{}",
            json!({"at_once": many, "per_second": all.len() as f64 / seconds.as_secs_f64(), "median_us": at(0.5), "p99_us": at(0.99)})
        );
    }
}
