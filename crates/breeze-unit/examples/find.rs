//! What is on this network: `find [NETWORK]`.
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let t = std::time::Instant::now();
    for f in breeze_unit::find::find(std::env::args().nth(1).as_deref())
        .await
        .unwrap()
    {
        println!(
            "a unit of kind {:#x}, {}",
            f.kind,
            if f.locked { "V3" } else { "V2" }
        );
    }
    println!("{:.1} s", t.elapsed().as_secs_f64());
}
