//! The server's side on standard input and output, one hex message a line,
//! for `tests/reference.py` to pair and log in to with somebody else's
//! cryptography.

use std::io::{BufRead as _, stdin};

use breeze_login::{keys::Identity, pair, session::Gate};

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn main() {
    let server = Identity::new();
    let mut gate = Gate::default();
    let mut lines = stdin().lock().lines().map(|l| l.expect("a line"));
    let mut next = || lines.next().map(|l| unhex(l.trim()));

    let (pairing, answer) =
        pair::Server::answer(&server, &next().expect("an offer")).expect("a good offer");
    println!("{}", hex(&answer));
    let (code, device) = pairing
        .revealed(&server, &next().expect("a number"))
        .expect("the promised number");
    println!("{code}");
    println!(
        "{}",
        hex(&gate
            .hello(&server, &next().expect("a hello"), 0)
            .expect("a good hello"))
    );
    println!("{:?}", gate.finish(&device, &next().expect("a finish"), 1));
    while let (Some(header), Some(body)) = (next(), next()) {
        let header = String::from_utf8(header).expect("text");
        println!(
            "{:?}",
            gate.check(&header, "POST", "/api/units/7/control?x=1", &body, 2)
                .map(|id| hex(&id))
        );
    }
}
