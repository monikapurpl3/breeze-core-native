//! A pretend unit that speaks the real protocol.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use breeze_proto::{frame, lan, packet, security};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

pub const KEY: [u8; 32] = [7; 32];

/// Cooling to 24 degrees, the fan at 60, in a room of 21.
pub fn first() -> Vec<u8> {
    let mut s = vec![0xC0, 1, 2 << 5 | 8, 60, 0, 0, 0, 0, 0, 0, 0, 92, 0xFF];
    s.extend([0, 0, 0, 0, 0, 0, 40, 0, 0]);
    s
}

/// Answers like a real one, only quicker. What it was last told is in `told`.
pub async fn unit(listener: TcpListener, told: Arc<Mutex<Vec<u8>>>) {
    loop {
        let (mut s, _) = listener.accept().await.unwrap();
        let told = told.clone();
        tokio::spawn(async move {
            let mut session = None;
            loop {
                let mut head = [0u8; 6];
                if s.read_exact(&mut head).await.is_err() {
                    return;
                }
                let mut p = head.to_vec();
                p.resize(lan::packet_len(&head).unwrap(), 0);
                s.read_exact(&mut p[6..]).await.unwrap();
                if p[5] & 0xF == 0 {
                    let mut out = vec![0x83, 0x70, 0, 64, 0x20, 1, 0, 0];
                    out.extend(security::encrypt_aes_cbc(&KEY, &[3; 32]).unwrap());
                    out.extend_from_slice(&Sha256::digest([3u8; 32]));
                    session = Some(lan::derive_session_key(&KEY, &out[8..]).unwrap());
                    s.write_all(&out).await.unwrap();
                    continue;
                }
                let key = session.unwrap();
                let (_, v2) = lan::decode_encrypted(&p, &key).unwrap();
                let f = packet::decode(&v2).unwrap();
                let c = frame::parse(&f, frame::DeviceType::AirConditioner).unwrap();
                let payload = {
                    let mut now = told.lock().unwrap();
                    if c[0] == 0x40 {
                        // Eco is for cooling only, as on many real ones.
                        let eco = if c[2] >> 5 == 2 {
                            (c[9] & 0x80) >> 3
                        } else {
                            0
                        };
                        *now = vec![
                            0xC0,
                            c[1] & 1,
                            c[2],
                            c[3],
                            0,
                            0,
                            0,
                            c[7] & 0xF,
                            0,
                            eco,
                            0,
                            93,
                            0xFF,
                            0,
                            0,
                            0,
                            0,
                            0,
                            0,
                            40,
                            0,
                            0,
                        ];
                    }
                    if c[0] == 0xB5 {
                        vec![0xB5, 2, 0x14, 0x02, 1, 1, 0x15, 0x02, 1, 1, 0, 0]
                    } else {
                        now.clone()
                    }
                };
                let f = frame::build(
                    frame::DeviceType::AirConditioner,
                    frame::FrameType::Query,
                    &payload,
                );
                let out = lan::encode_encrypted(
                    &key,
                    1,
                    &packet::encode_at(7, &f, [0; 8]),
                    0,
                    lan::PacketType::EncryptedResponse,
                )
                .unwrap();
                tokio::time::sleep(Duration::from_millis(40)).await;
                s.write_all(&out).await.unwrap();
            }
        });
    }
}
