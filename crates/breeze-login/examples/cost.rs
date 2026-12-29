//! What a login and a request cost each side.

use breeze_login::{
    keys::Identity,
    session::{Gate, Login},
};
use std::time::Instant;

fn main() {
    let (device, server) = (Identity::new(), Identity::new());
    let mut gate = Gate::default();
    let us = |t: Instant, n: u32| t.elapsed().as_secs_f64() * 1e6 / f64::from(n);
    let (mut c, mut s, n) = (0.0, 0.0, 200);
    let mut speaker = None;
    for _ in 0..n {
        let t = Instant::now();
        let (login, hello) = Login::new(&device);
        c += us(t, n);
        let t = Instant::now();
        let reply = gate.hello(&server, &hello, 0).unwrap();
        s += us(t, n);
        let t = Instant::now();
        let (sp, finish) = login.reply(&device, server.public(), &reply).unwrap();
        c += us(t, n);
        let t = Instant::now();
        gate.finish(device.public(), &finish, 0).unwrap();
        s += us(t, n);
        speaker = Some(sp);
    }
    println!("a login:   device {c:.0} us, server {s:.0} us");
    let mut speaker = speaker.unwrap();
    let t = Instant::now();
    let all: Vec<_> = (0..20_000)
        .map(|_| speaker.header("GET", "/api/units/state", b""))
        .collect();
    print!("a request: device {:.1} us, ", us(t, 20_000));
    let t = Instant::now();
    for h in &all {
        gate.check(h, "GET", "/api/units/state", b"", 0).unwrap();
    }
    println!("server {:.1} us", us(t, 20_000));
    let t = Instant::now();
    let signed: Vec<_> = (0..200).map(|_| device.sign("x", &[1; 64])).collect();
    print!("signing it instead: device {:.0} us, ", us(t, 200));
    let t = Instant::now();
    signed
        .iter()
        .for_each(|s| assert!(device.public().verify("x", &[1; 64], &s[..])));
    println!("server {:.0} us, and {} bytes", us(t, 200), signed[0].len());
}
