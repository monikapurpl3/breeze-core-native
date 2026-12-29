//! One request built and one report read, 4.x's code against this.

use breeze_proto::{ac, frame, lan, packet, security};
use breeze_unit::{state::State, wire};
use sha2::{Digest, Sha256};
use std::hint::black_box;
use std::time::Instant;

fn time(what: &str, mut f: impl FnMut()) -> f64 {
    let best = (0..7)
        .map(|_| {
            let t = Instant::now();
            (0..20_000).for_each(|_| f());
            t.elapsed().as_nanos() as f64 / 20_000.0
        })
        .fold(f64::MAX, f64::min);
    println!("{what:<14} {best:>7.0} ns");
    best
}

fn main() {
    let (key, secret) = ([7u8; 32], [3u8; 32]);
    let mut shake = vec![0x83, 0x70, 0, 64, 0x20, 1, 0, 0];
    shake.extend(security::encrypt_aes_cbc(&key, &secret).unwrap());
    shake.extend_from_slice(&Sha256::digest(secret));
    let old = lan::derive_session_key(&key, &shake[8..]).unwrap();
    let (new, vendor) = (
        wire::Session::open(&key, &shake).unwrap(),
        wire::Vendor::default(),
    );
    let mut report = [0u8; 24];
    report[0] = 0xC0;
    let f = frame::build(
        frame::DeviceType::AirConditioner,
        frame::FrameType::Query,
        &report,
    );
    let reply = lan::encode_encrypted(
        &old,
        1,
        &packet::encode_at(5, &f, [0; 8]),
        0,
        lan::PacketType::EncryptedResponse,
    )
    .unwrap();
    let a = time("4.x  request", || {
        let f = ac::command::get_state(1, ac::types::TemperatureType::Indoor);
        black_box(
            lan::encode_request(
                &old,
                1,
                &packet::encode_at(5, &f, packet::timestamp_from_unix(1_700_000_000, 0)),
                0,
            )
            .unwrap(),
        );
    });
    let b = time("v5   request", || {
        black_box(new.seal(
            &vendor,
            5,
            1,
            wire::timestamp(1_700_000_000_000),
            &wire::Ask::Read,
        ));
    });
    let c = time("4.x  report", || {
        let lan::Decoded::Response(v2) = lan::decode(&reply, Some(&old)).unwrap() else {
            unreachable!()
        };
        let f = packet::decode(&v2).unwrap();
        black_box(
            ac::response::State::parse(
                frame::parse(&f, frame::DeviceType::AirConditioner).unwrap(),
            )
            .unwrap(),
        );
    });
    let mut buf = [0u8; 256];
    let d = time("v5   report", || {
        let p = &mut buf[..reply.len()];
        p.copy_from_slice(&reply);
        black_box(State::parse(new.unseal(&vendor, p).unwrap()));
    });
    println!("requests {:.1}x, reports {:.1}x faster", a / b, c / d);
}
