//! The server as its clients meet it: over real sockets, with a pretend unit
//! behind it that speaks the real protocol.

use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use breeze_login::keys::{Identity, Public};
use breeze_login::pair;
use breeze_login::session::{Login, Speaker};
use breeze_proto::{frame, lan, packet, security};
use breeze_server::api::App;
use breeze_server::door::Legacy;
use breeze_server::start::{Settings, prepare};
use breeze_server::testing::Folder;
use http_body_util::{BodyExt as _, Full};
use hyper::body::Incoming;
use hyper::client::conn::http2::SendRequest;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

const KEY: [u8; 32] = [7; 32];
const API_KEY: &str = "the-household-key";

// ---- a pretend unit -------------------------------------------------------------

/// Answers like a real one, only quicker. What it was last told is in `told`.
async fn unit(listener: TcpListener, told: Arc<Mutex<Vec<u8>>>) {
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

// ---- a client ----------------------------------------------------------------------

/// Takes any certificate, and remembers it: what an app does the first time.
#[derive(Debug)]
struct Any(Arc<rustls::crypto::CryptoProvider>, Mutex<Vec<u8>>);

impl rustls::client::danger::ServerCertVerifier for Any {
    fn verify_server_cert(
        &self,
        c: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        *self.1.lock().unwrap() = c.to_vec();
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        unreachable!("TLS 1.2 is not spoken here")
    }
    fn verify_tls13_signature(
        &self,
        m: &[u8],
        c: &CertificateDer<'_>,
        d: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        assert_eq!(d.scheme, rustls::SignatureScheme::ECDSA_NISTP384_SHA384);
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

fn tls_client(
    groups: Vec<&'static dyn rustls::crypto::SupportedKxGroup>,
) -> (tokio_rustls::TlsConnector, Arc<Any>) {
    let provider = Arc::new(rustls::crypto::CryptoProvider {
        kx_groups: groups,
        ..rustls::crypto::aws_lc_rs::default_provider()
    });
    let any = Arc::new(Any(provider.clone(), Mutex::default()));
    let mut c = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(any.clone())
        .with_no_client_auth();
    c.alpn_protocols = vec![b"h2".to_vec()];
    (tokio_rustls::TlsConnector::from(Arc::new(c)), any)
}

struct Client {
    http: SendRequest<Full<bytes::Bytes>>,
    port: u16,
    speaker: Option<Speaker>,
}

impl Client {
    async fn new(port: u16) -> Client {
        let (tls, _) = tls_client(vec![rustls::crypto::aws_lc_rs::kx_group::X25519MLKEM768]);
        let s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let s = tls
            .connect("localhost".try_into().unwrap(), s)
            .await
            .unwrap();
        assert_eq!(
            s.get_ref()
                .1
                .negotiated_key_exchange_group()
                .unwrap()
                .name(),
            rustls::NamedGroup::X25519MLKEM768
        );
        let (http, conn) =
            hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(s))
                .await
                .unwrap();
        tokio::spawn(conn);
        Client {
            http,
            port,
            speaker: None,
        }
    }

    fn request(&self, method: &str, path: &str, body: &Value) -> http::request::Builder {
        let _ = body;
        http::Request::builder()
            .method(method)
            .uri(format!("https://localhost:{}{path}", self.port))
    }

    fn bytes(body: &Value) -> Vec<u8> {
        if body.is_null() {
            Vec::new()
        } else {
            serde_json::to_vec(body).unwrap()
        }
    }

    async fn send(&mut self, r: http::Request<Full<bytes::Bytes>>) -> http::Response<Incoming> {
        self.http.send_request(r).await.unwrap()
    }

    /// With the household's key, as before there is a login.
    async fn key(&mut self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let r = self
            .request(method, path, &body)
            .header("x-api-key", API_KEY)
            .body(Full::new(Self::bytes(&body).into()))
            .unwrap();
        read(self.send(r).await).await
    }

    /// As the device that is logged in, and nothing but its word for it.
    fn signed(
        &mut self,
        method: &str,
        path: &str,
        body: &Value,
    ) -> http::Request<Full<bytes::Bytes>> {
        let b = Self::bytes(body);
        let h = self.speaker.as_mut().unwrap().header(method, path, &b);
        self.request(method, path, body)
            .header("authorization", h)
            .body(Full::new(b.into()))
            .unwrap()
    }

    async fn ask(&mut self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let r = self.signed(method, path, &body);
        read(self.send(r).await).await
    }

    async fn pair(&mut self, me: &Identity) -> (Public, String) {
        let (d, offer) = pair::Device::offer(me);
        let (status, v) = self
            .key(
                "POST",
                "/api/v3/pair",
                json!({"offer": STANDARD.encode(offer), "label": "Test phone"}),
            )
            .await;
        assert_eq!(status, 200, "{v}");
        let p = v["pairing"].as_str().unwrap().to_string();
        let (number, code, server) = d
            .answered(&STANDARD.decode(v["answer"].as_str().unwrap()).unwrap())
            .unwrap();
        assert_eq!(
            self.key(
                "POST",
                &format!("/api/v3/pair/{p}/reveal"),
                json!({"number": STANDARD.encode(number)})
            )
            .await
            .0,
            204
        );
        assert_eq!(
            self.key("GET", &format!("/api/v3/pair/{p}"), Value::Null)
                .await
                .1["status"],
            "pending"
        );
        let (status, v) = self
            .key("POST", "/api/auth/enroll/approve", json!({"code": code}))
            .await;
        assert_eq!((status, &v["label"]), (200, &json!("Test phone")));
        let v = self
            .key("GET", &format!("/api/v3/pair/{p}"), Value::Null)
            .await
            .1;
        assert_eq!(
            (&v["status"], v["id"].as_str().unwrap()),
            (
                &json!("approved"),
                &breeze_login::hex(&me.public().id())[..]
            )
        );
        (server, p)
    }

    async fn login(&mut self, me: &Identity, server: &Public) -> u16 {
        let (l, hello) = Login::new(me);
        let (status, v) = self
            .key(
                "POST",
                "/api/v3/hello",
                json!({"hello": STANDARD.encode(hello)}),
            )
            .await;
        if status != 200 {
            return status;
        }
        let (speaker, finish) = l
            .reply(
                me,
                server,
                &STANDARD.decode(v["reply"].as_str().unwrap()).unwrap(),
            )
            .unwrap();
        self.speaker = Some(speaker);
        self.key(
            "POST",
            "/api/v3/finish",
            json!({"finish": STANDARD.encode(finish)}),
        )
        .await
        .0
    }
}

async fn read(r: http::Response<Incoming>) -> (u16, Value) {
    let status = r.status().as_u16();
    let b = r.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

// ---- a household ---------------------------------------------------------------------

struct Home {
    dir: Folder,
    port: u16,
    unit_port: u16,
    app: Rc<App>,
    told: Arc<Mutex<Vec<u8>>>,
}

fn settings(dir: &Path, legacy: Legacy) -> Settings {
    Settings {
        at: "127.0.0.1:0".parse().unwrap(),
        home: dir.join("v5"),
        from: dir.join("v4"),
        legacy,
        names: "ac.example.org".into(),
        cert: None,
        state_log: None,
        log_every: 300,
    }
}

/// 4.x's folder, a pretend unit, and v5 started on them.
async fn home(legacy: Legacy) -> Home {
    let dir = Folder::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let told = Arc::new(Mutex::new(vec![
        0xC0,
        1,
        2 << 5 | 8,
        60,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        92,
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
    ]));
    tokio::spawn(unit(listener, told.clone()));
    let four = dir.join("v4");
    std::fs::create_dir(&four).unwrap();
    let hex = |b: &[u8]| breeze_login::hex(b);
    let old = ed25519_dalek::SigningKey::from_bytes(&[5; 32]);
    let write = |name: &str, v: Value| std::fs::write(four.join(name), v.to_string()).unwrap();
    write(
        "config.json",
        json!({"api_key": API_KEY, "units": [
        {"name": "Bedroom", "ip": "127.0.0.1", "port": port, "id": 153931628470980u64, "token": hex(&[9; 64]), "key": hex(&KEY)},
        {"name": "Attic", "ip": "127.0.0.2", "port": 6444, "id": 7, "token": null, "key": null}]}),
    );
    write(
        "devices.json",
        json!({"devices": [
        {"token_id": "old-token", "label": "Old phone", "token_hash": hex(&Sha256::digest("secret")), "created_at": 1.5, "expires_at": null, "last_used": null},
        {"token_id": "old-key", "label": "Newer phone", "auth_version": 2, "token_hash": null, "public_key": STANDARD.encode(old.verifying_key().as_bytes()), "created_at": 2.5}]}),
    );
    write("programs.json", json!({"programs": []}));
    let (unit_port, (port, app)) = (port, start(&dir, legacy).await);
    Home {
        dir,
        port,
        unit_port,
        app,
        told,
    }
}

async fn start(dir: &Path, legacy: Legacy) -> (u16, Rc<App>) {
    let (listener, tls, app) = prepare(&settings(dir, legacy)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let running = app.clone();
    tokio::task::spawn_local(
        async move { breeze_server::serve::run(listener, tls, running).await },
    );
    (port, app)
}

fn local<F: Future<Output = ()>>(f: F) {
    let r = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tokio::task::LocalSet::new().block_on(&r, async {
        tokio::time::timeout(Duration::from_secs(30), f)
            .await
            .expect("in time")
    });
}

#[test]
fn a_phone_pairs_logs_in_and_controls() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = Client::new(h.port).await;
        let me = Identity::new();
        let (server, _) = c.pair(&me).await;
        assert_eq!(c.login(&me, &server).await, 204);

        let (status, v) = c.ask("GET", "/api/units", Value::Null).await;
        assert_eq!(
            (status, &v[0]["id"], &v[1]["name"]),
            (200, &json!("153931628470980"), &json!("Attic"))
        );
        let (_, v) = c.ask("GET", "/api/units/state", Value::Null).await;
        assert_eq!(
            v["states"][0],
            json!({"id": "153931628470980", "name": "Bedroom", "ip": "127.0.0.1", "online": true, "power_state": true, "operational_mode": "COOL",
            "target_temperature": 24.0, "indoor_temperature": 21.0, "outdoor_temperature": null, "fan_speed": 60, "swing_mode": "OFF", "eco": false, "turbo": false})
        );
        assert_eq!(
            (&v["errors"][0]["online"], &v["errors"][0]["error"]),
            (
                &json!(false),
                &json!("unit has no V3 token and key configured")
            )
        );

        let path = "/api/units/153931628470980/control";
        let (status, v) = c
            .ask(
                "POST",
                path,
                json!({"target_temperature": 21.5, "operational_mode": "heat", "eco": true}),
            )
            .await;
        assert_eq!(
            (
                status,
                &v["target_temperature"],
                &v["operational_mode"],
                &v["power_state"]
            ),
            (200, &json!(21.5), &json!("HEAT"), &json!(true))
        );
        assert_eq!(
            v["not_applied"],
            json!(["eco"]),
            "the unit's refusal is said, not hidden"
        );
        assert_eq!(h.told.lock().unwrap()[2], 4 << 5 | 0x10 | 5);
        for (body, status, text) in [
            (
                json!({"target_temperature": 31}),
                422,
                "target_temperature must be between 16 and 30",
            ),
            (
                json!({"target_temperature": 21.3}),
                422,
                "target_temperature must be in 0.5 degree steps",
            ),
            (
                json!({"fan_speed": 55}),
                422,
                "fan_speed 55 is not one of [20, 40, 60, 80, 100, 102]",
            ),
            (
                json!({"operational_mode": "FREEZE"}),
                400,
                "Unknown mode: FREEZE",
            ),
        ] {
            assert_eq!(
                c.ask("POST", path, body).await,
                (status, json!({"detail": text}))
            );
        }
        assert_eq!(
            c.ask("GET", "/api/units/999/state", Value::Null).await,
            (404, json!({"detail": "Unknown unit '999'"}))
        );
        let (_, v) = c
            .ask(
                "GET",
                "/api/units/153931628470980/capabilities",
                Value::Null,
            )
            .await;
        assert_eq!(
            (&v["operational_modes"], &v["swing_modes"]),
            (
                &json!(["FAN_ONLY", "DRY", "COOL", "HEAT", "AUTO"]),
                &json!(["OFF", "HORIZONTAL", "VERTICAL", "BOTH"])
            )
        );
        assert_eq!(
            c.ask("GET", "/api/auth/whoami", Value::Null).await.1["label"],
            "Test phone"
        );
    });
}

#[test]
fn the_stream_tells_everybody_at_once() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = Client::new(h.port).await;
        let me = Identity::new();
        let (server, _) = c.pair(&me).await;
        c.login(&me, &server).await;
        let r = c.signed("GET", "/api/units/stream", &Value::Null);
        let mut events = c.send(r).await.into_body();
        let mut text = String::new();
        // Both units first: one with its state, one that has no key.
        while !(text.contains("\"Bedroom\"") && text.contains("\"Attic\"")) {
            text +=
                std::str::from_utf8(&events.frame().await.unwrap().unwrap().into_data().unwrap())
                    .unwrap();
        }
        assert!(
            text.contains("event: state\ndata: {\"id\":\"153931628470980\""),
            "{text}"
        );
        // A change by anybody, on the same connection, reaches the listener.
        assert_eq!(
            c.ask(
                "POST",
                "/api/units/153931628470980/control",
                json!({"target_temperature": 18})
            )
            .await
            .0,
            200
        );
        let next = events.frame().await.unwrap().unwrap().into_data().unwrap();
        assert!(
            std::str::from_utf8(&next)
                .unwrap()
                .contains("\"target_temperature\":18.0")
        );
        // And one made at the unit itself, soon after.
        h.told.lock().unwrap()[1] = 0;
        let next = events.frame().await.unwrap().unwrap().into_data().unwrap();
        assert!(
            std::str::from_utf8(&next)
                .unwrap()
                .contains("\"power_state\":false")
        );
    });
}

#[test]
fn nobody_else_gets_in() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = Client::new(h.port).await;
        let me = Identity::new();
        let (server, _) = c.pair(&me).await;
        c.login(&me, &server).await;
        // The API key alone opens nothing.
        assert_eq!(c.key("GET", "/api/units/state", Value::Null).await.0, 401);
        // A stranger cannot log in, however well they know the protocol.
        assert_eq!(
            Client::new(h.port)
                .await
                .login(&Identity::new(), &server)
                .await,
            401
        );
        // A recorded request does nothing the second time.
        let r = c.signed(
            "POST",
            "/api/units/153931628470980/control",
            &json!({"power_state": false}),
        );
        let h1 = r.headers()["authorization"].clone();
        assert_eq!(c.send(r).await.status(), 200);
        let again = c
            .request("POST", "/api/units/153931628470980/control", &Value::Null)
            .header("authorization", h1.clone());
        let (status, v) = read(
            c.send(
                again
                    .body(Full::new(
                        Client::bytes(&json!({"power_state": false})).into(),
                    ))
                    .unwrap(),
            )
            .await,
        )
        .await;
        assert_eq!((status, &v["detail"]["error"]), (401, &json!("replay")));
        // Somebody who saw a request cannot send another like it.
        let other = c
            .request("POST", "/api/units/153931628470980/control", &Value::Null)
            .header("authorization", h1);
        assert_eq!(
            c.send(
                other
                    .body(Full::new(
                        Client::bytes(&json!({"power_state": true})).into()
                    ))
                    .unwrap()
            )
            .await
            .status(),
            401
        );
        // Revoked, and out at once, with its session.
        let id = breeze_login::hex(&me.public().id());
        assert_eq!(
            c.key("DELETE", &format!("/api/auth/devices/{id}"), Value::Null)
                .await
                .0,
            204
        );
        assert_eq!(c.ask("GET", "/api/units", Value::Null).await.0, 401);
        assert_eq!(c.login(&me, &server).await, 401);
        // Too much is refused before it is read.
        let big = c
            .request("POST", "/api/v3/pair", &Value::Null)
            .header("x-api-key", API_KEY)
            .body(Full::new(vec![b'x'; 100_000].into()))
            .unwrap();
        assert_eq!(c.send(big).await.status(), 413);
    });
}

#[test]
fn a_restart_forgets_sessions_but_nobody_else() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = Client::new(h.port).await;
        let me = Identity::new();
        let (server, _) = c.pair(&me).await;
        let mut c = Client::new(start(&h.dir, Legacy::Upgrade).await.0).await;
        assert_eq!(
            c.login(&me, &server).await,
            204,
            "the same server, and it knows the phone"
        );
        assert_eq!(c.ask("GET", "/api/units", Value::Null).await.0, 200);
    });
}

#[test]
fn only_post_quantum_tls_is_spoken() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        use rustls::crypto::aws_lc_rs::kx_group;
        for g in [kx_group::X25519, kx_group::SECP256R1, kx_group::SECP384R1] {
            let (tls, _) = tls_client(vec![g]);
            let s = TcpStream::connect(("127.0.0.1", h.port)).await.unwrap();
            assert!(
                tls.connect("localhost".try_into().unwrap(), s)
                    .await
                    .is_err(),
                "{:?}",
                g.name()
            );
        }
    });
}

/// One request over plain HTTP, as 4.x's clients send them.
async fn plain(port: u16, head: &str, body: &str) -> (u16, Value) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    s.write_all(format!("{head}\r\nHost: x\r\nX-API-Key: {API_KEY}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let status = out.split(' ').nth(1).unwrap().parse().unwrap();
    (
        status,
        serde_json::from_str(out.split_once("\r\n\r\n").unwrap().1).unwrap_or(Value::Null),
    )
}

fn v2_headers(path: &str, body: &str, nonce: &str) -> String {
    use ed25519_dalek::Signer as _;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let method = if body.is_empty() { "GET" } else { "POST" };
    let text = format!(
        "breeze-auth-v2\n{method}\n{path}\n{now}\n{nonce}\n{}",
        breeze_login::hex(&<sha3::Sha3_512 as sha3::Digest>::digest(body))
    );
    let signature = STANDARD.encode(
        ed25519_dalek::SigningKey::from_bytes(&[5; 32])
            .sign(text.as_bytes())
            .to_bytes(),
    );
    format!(
        "{method} {path} HTTP/1.1\r\nX-Breeze-Auth-Version: 2\r\nX-Breeze-Key-Id: old-key\r\nX-Breeze-Timestamp: {now}\r\nX-Breeze-Nonce: {nonce}\r\nX-Breeze-Signature: {signature}"
    )
}

#[test]
fn old_logins_by_default_may_only_become_new_ones() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        for (i, head) in [
            v2_headers("/api/units", "", "n1"),
            "GET /api/units HTTP/1.1\r\nAuthorization: Bearer secret".into(),
        ]
        .iter()
        .enumerate()
        {
            let (status, v) = plain(h.port, head, "").await;
            assert_eq!(
                (
                    status,
                    &v["detail"]["error"],
                    &v["detail"]["min_auth_version"]
                ),
                (426, &json!("auth_upgrade_required"), &json!(3)),
                "{i}"
            );
        }
        // Both can upgrade, once each; then the old one is gone.
        for (n, head) in [
            ("n2", None),
            (
                "",
                Some("POST /api/v3/upgrade HTTP/1.1\r\nAuthorization: Bearer secret"),
            ),
        ] {
            let me = Identity::new();
            let body = json!({"public": STANDARD.encode(me.public().as_bytes())}).to_string();
            let head = head.map_or_else(|| v2_headers("/api/v3/upgrade", &body, n), str::to_string);
            let (status, v) = plain(h.port, &head, &body).await;
            assert_eq!(status, 200, "{v}");
            let server =
                Public::from_bytes(&STANDARD.decode(v["server"].as_str().unwrap()).unwrap())
                    .unwrap();
            let mut c = Client::new(h.port).await;
            assert_eq!(c.login(&me, &server).await, 204);
            assert_eq!(c.ask("GET", "/api/units", Value::Null).await.0, 200);
            let head = if n.is_empty() {
                head
            } else {
                v2_headers("/api/v3/upgrade", &body, "n3")
            };
            assert_eq!(plain(h.port, &head, &body).await.0, 401, "not twice");
        }
        let mut c = Client::new(h.port).await;
        let (_, v) = c.key("GET", "/api/auth/devices", Value::Null).await;
        let was: Vec<_> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|d| {
                (
                    d["label"].clone(),
                    d["auth_version"].clone(),
                    d["upgraded_from"].clone(),
                )
            })
            .collect();
        assert_eq!(
            was,
            [
                (json!("Newer phone"), json!(3), json!(2)),
                (json!("Old phone"), json!(3), json!(1))
            ]
        );
    });
}

#[test]
fn old_logins_work_or_do_not_as_the_setting_says() {
    local(async {
        let h = home(Legacy::Allow).await;
        assert_eq!(
            plain(h.port, &v2_headers("/api/units/state", "", "a"), "")
                .await
                .0,
            200
        );
        assert_eq!(
            plain(h.port, &v2_headers("/api/units/state", "", "a"), "")
                .await
                .1["detail"]["error"],
            "replay"
        );
        assert_eq!(
            plain(
                h.port,
                "GET /api/units HTTP/1.1\r\nAuthorization: Bearer secret",
                ""
            )
            .await
            .0,
            200
        );
        assert_eq!(
            plain(
                h.port,
                "GET /api/units HTTP/1.1\r\nAuthorization: Bearer wrong",
                ""
            )
            .await
            .0,
            401
        );
        let port = start(&h.dir, Legacy::Refuse).await.0;
        assert_eq!(
            plain(
                port,
                "GET /api/units HTTP/1.1\r\nAuthorization: Bearer secret",
                ""
            )
            .await
            .0,
            426
        );
        let body =
            json!({"public": STANDARD.encode(Identity::new().public().as_bytes())}).to_string();
        assert_eq!(
            plain(
                port,
                "POST /api/v3/upgrade HTTP/1.1\r\nAuthorization: Bearer secret",
                &body
            )
            .await
            .0,
            426
        );
    });
}

#[test]
fn being_at_home_is_judged_by_who_is_really_asking() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let devices = "GET /api/auth/devices HTTP/1.1";
        assert_eq!(plain(h.port, devices, "").await.0, 200, "this machine");
        assert_eq!(
            plain(
                h.port,
                &format!("{devices}\r\nX-Forwarded-For: 192.168.1.9"),
                ""
            )
            .await
            .0,
            200
        );
        // The proxy adds the last one; anything before it is the caller's own
        // invention.
        assert_eq!(
            plain(
                h.port,
                &format!("{devices}\r\nX-Forwarded-For: 192.168.1.9, 203.0.113.5"),
                ""
            )
            .await
            .0,
            403
        );
        // A v1 token upgraded from outside: whoever has it, has only read it.
        let body =
            json!({"public": STANDARD.encode(Identity::new().public().as_bytes())}).to_string();
        let up = "POST /api/v3/upgrade HTTP/1.1\r\nAuthorization: Bearer secret\r\nX-Forwarded-For: 203.0.113.5";
        assert_eq!(plain(h.port, up, &body).await.0, 403);
    });
}

#[test]
fn taking_over_from_4x_leaves_its_files_alone() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let all = |d: &Path| -> Vec<(String, Vec<u8>)> {
            let mut v: Vec<_> = std::fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap())
                .map(|e| {
                    (
                        e.file_name().into_string().unwrap(),
                        std::fs::read(e.path()).unwrap(),
                    )
                })
                .collect();
            v.sort();
            v
        };
        let before = all(&h.dir.join("v4"));
        let mut c = Client::new(h.port).await;
        c.pair(&Identity::new()).await;
        c.key("DELETE", "/api/auth/devices/old-key", Value::Null)
            .await;
        assert_eq!(all(&h.dir.join("v4")), before);
        // And what 4.x does afterwards is not taken over again.
        std::fs::write(h.dir.join("v4/config.json"), "{\"api_key\": \"another\"}").unwrap();
        let mut c = Client::new(start(&h.dir, Legacy::Upgrade).await.0).await;
        assert_eq!(
            c.key("GET", "/api/auth/devices", Value::Null)
                .await
                .1
                .as_array()
                .unwrap()
                .len(),
            2
        );
    });
}

/// A phone that is paired and logged in.
async fn phone(h: &Home) -> Client {
    let mut c = Client::new(h.port).await;
    let me = Identity::new();
    let (server, _) = c.pair(&me).await;
    assert_eq!(c.login(&me, &server).await, 204);
    c
}

const BEDROOM: &str = "153931628470980";

#[test]
fn programs_are_kept_and_applied() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = phone(&h).await;
        let warm = json!({"name": "Warm", "unit_ids": [BEDROOM], "favourite": {"operational_mode": "HEAT", "target_temperature": 23.5}});
        let (status, v) = c.ask("POST", "/api/programs", warm.clone()).await;
        assert_eq!(
            (
                status,
                &v["kind"],
                &v["enabled"],
                &v["favourite"]["fan_speed"]
            ),
            (201, &json!("favourite"), &json!(true), &Value::Null)
        );
        let one = format!("/api/programs/{}", v["id"].as_str().unwrap());
        assert_eq!(c.ask("GET", &one, Value::Null).await, (200, v));
        let (status, v) = c.ask("POST", &format!("{one}/apply"), Value::Null).await;
        assert_eq!(
            (
                status,
                &v[0]["operational_mode"],
                &v[0]["target_temperature"]
            ),
            (200, &json!("HEAT"), &json!(23.5))
        );
        // For every unit, and one has no key: said, with its name.
        let mut all = warm;
        all["unit_ids"] = json!([]);
        assert_eq!(c.ask("PUT", &one, all).await.0, 200);
        let (status, v) = c.ask("POST", &format!("{one}/apply"), Value::Null).await;
        assert_eq!(
            (status, &v["detail"]),
            (
                503,
                &json!("Attic: unit has no V3 token and key configured")
            )
        );
        let night = json!({"name": "Night", "kind": "schedule", "schedule": []});
        let id = c.ask("POST", "/api/programs", night).await.1["id"].clone();
        let (status, _) = c
            .ask(
                "POST",
                &format!("/api/programs/{}/apply", id.as_str().unwrap()),
                Value::Null,
            )
            .await;
        assert_eq!(status, 400);
        assert_eq!(c.ask("DELETE", &one, Value::Null).await.0, 204);
        assert_eq!(c.ask("DELETE", &one, Value::Null).await.0, 404);
        // The rest is there after a restart.
        let kept = std::fs::read_to_string(h.dir.join("v5/programs.json")).unwrap();
        assert!(kept.contains("Night") && !kept.contains("Warm"));
        assert_eq!(
            c.ask("GET", "/api/programs/status", Value::Null).await.1["running"],
            true
        );
    });
}

/// `HH:MM` and the weekday, some minutes from now, on the server's clock.
fn soon(minutes: i64) -> (String, u8) {
    use breeze_server::clock::{Minute, Now, spelled};
    let m = Now::read().wall.div_euclid(60) + minutes;
    (spelled(m * 60, "%H:%M"), Minute(m).weekday())
}

#[test]
fn what_falls_due_is_done_on_time() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = phone(&h).await;
        let told = |i: usize| h.told.lock().unwrap()[i];
        // A curve applies as soon as it is there, and does not insist when
        // somebody has another idea.
        let curve = json!({"name": "Day", "kind": "curve", "unit_ids": [BEDROOM],
            "curve": {"operational_mode": "COOL", "fan_speed": 40, "points": [{"time": "12:00", "temperature": 19.0}]}});
        let (_, v) = c.ask("POST", "/api/programs", curve).await;
        until(|| told(2) == 2 << 5 | 3 && told(3) == 40).await;
        let path = format!("/api/units/{BEDROOM}/control");
        c.ask("POST", &path, json!({"target_temperature": 25}))
            .await;
        let off = json!({"unit_ids": [BEDROOM], "minutes": 60});
        assert_eq!(c.ask("POST", "/api/timers", off).await.0, 201);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(told(2), 2 << 5 | 9, "25 degrees still");
        c.ask(
            "DELETE",
            &format!("/api/programs/{}", v["id"].as_str().unwrap()),
            Value::Null,
        )
        .await;

        // A timer goes off at its second, once, and is gone.
        let short = breeze_server::timers::Timer {
            id: "short".into(),
            kind: breeze_server::timers::Kind::Sleep,
            unit_ids: vec![BEDROOM.into()],
            label: String::new(),
            created: 0,
            at: breeze_server::clock::unix() + 2,
            settings: serde_json::from_value(json!({"power_state": false})).unwrap(),
        };
        let at = short.at;
        h.app.timers.borrow_mut().change(|t| t.push(short)).unwrap();
        h.app.tell(breeze_server::api::Topic::Timers);
        assert_eq!(
            c.ask("GET", "/api/timers", Value::Null)
                .await
                .1
                .as_array()
                .unwrap()
                .len(),
            2
        );
        until(|| told(1) == 0).await;
        assert!((0..=1).contains(&(breeze_server::clock::unix() - at)));
        let (_, v) = c.ask("GET", "/api/timers", Value::Null).await;
        assert_eq!(
            (v.as_array().unwrap().len(), &v[0]["minutes"]),
            (1, &json!(60))
        );
    });
}

/// Waits for the turn of a real minute: up to a minute long.
#[test]
fn a_schedule_goes_off_at_the_turn_of_its_minute() {
    let r = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let turn = async {
        // Not so close to the turn that it passes while we write.
        let into = breeze_server::clock::unix().rem_euclid(60);
        let minutes = if into > 55 { 2 } else { 1 };
        let h = home(Legacy::Upgrade).await;
        let mut c = phone(&h).await;
        let ((time, day), (never, _)) = (soon(minutes), soon(minutes));
        let wrong = (day + 1) % 7;
        let p = json!({"name": "Up", "kind": "schedule", "unit_ids": [BEDROOM], "schedule": [
            {"days": [day], "time": time, "settings": {"target_temperature": 17}},
            {"days": [wrong], "time": never, "settings": {"power_state": false}}]});
        assert_eq!(c.ask("POST", "/api/programs", p).await.0, 201);
        until(|| h.told.lock().unwrap()[2] & 0xF == 1).await;
        let late = breeze_server::clock::unix().rem_euclid(60);
        assert!(late <= 1, "{late} s into the minute");
        assert_eq!(h.told.lock().unwrap()[1], 1, "not on the wrong day");
    };
    tokio::task::LocalSet::new().block_on(&r, async {
        tokio::time::timeout(Duration::from_secs(130), turn)
            .await
            .expect("in time")
    });
}

/// The household's clients, while others change it.
async fn until(f: impl Fn() -> bool) {
    while !f() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[test]
fn timers_over_the_api() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = phone(&h).await;
        let (status, v) = c
            .ask(
                "POST",
                "/api/timers",
                json!({"unit_ids": [BEDROOM], "minutes": 30}),
            )
            .await;
        assert_eq!(
            (status, &v["kind"], &v["settings"]),
            (201, &json!("sleep"), &json!({"power_state": false}))
        );
        let start = json!({"unit_ids": [BEDROOM], "days": 2, "at": "07:30"});
        assert_eq!(c.ask("POST", "/api/timers", start).await.0, 201);
        // Another one of a kind takes the place of the first; the other kind
        // is not shown to who does not ask.
        assert_eq!(
            c.ask(
                "POST",
                "/api/timers",
                json!({"unit_ids": [BEDROOM], "minutes": 45})
            )
            .await
            .0,
            201
        );
        let (_, v) = c.ask("GET", "/api/timers", Value::Null).await;
        assert_eq!(
            (v.as_array().unwrap().len(), &v[0]["minutes"]),
            (1, &json!(45))
        );
        let (_, v) = c.ask("GET", "/api/timers?kind=all", Value::Null).await;
        assert_eq!(v.as_array().unwrap().len(), 2);
        assert_eq!(c.ask("GET", "/api/timers?kind=x", Value::Null).await.0, 422);
        let (status, v) = c
            .ask(
                "POST",
                "/api/timers",
                json!({"unit_ids": ["1", BEDROOM], "minutes": 45}),
            )
            .await;
        assert_eq!((status, &v["detail"]), (404, &json!("unknown unit(s): 1")));
        let (_, s) = c.ask("GET", "/api/timers/status", Value::Null).await;
        assert_eq!(s["pending"], 2);
        let (_, v) = c.ask("GET", "/api/timers?kind=start", Value::Null).await;
        let one = format!("/api/timers/{}", v[0]["id"].as_str().unwrap());
        assert_eq!(c.ask("DELETE", &one, Value::Null).await.0, 204);
        assert_eq!(c.ask("DELETE", &one, Value::Null).await.0, 404);
    });
}

#[test]
fn units_are_renamed_and_forgotten_and_everybody_hears_of_it() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = phone(&h).await;
        let r = c.signed("GET", "/api/units/stream", &Value::Null);
        let mut events = c.send(r).await.into_body();
        let one = format!("/api/units/{BEDROOM}");
        let (status, v) = c.ask("PATCH", &one, json!({"name": "  Blue room "})).await;
        assert_eq!(
            (status, v),
            (
                200,
                json!({"id": BEDROOM, "name": "Blue room", "ip": "127.0.0.1", "port": h.unit_port, "has_v3_credentials": true})
            )
        );
        hear(
            &mut events,
            &["event: changed\ndata: \"units\"", "\"Blue room\""],
        )
        .await;
        assert_eq!(
            c.ask("PATCH", &one, json!({"name": " "})).await.1["detail"],
            "name must not be empty"
        );
        assert_eq!(c.ask("DELETE", "/api/units/7", Value::Null).await.0, 204);
        assert_eq!(
            c.ask("GET", "/api/config", Value::Null).await.1["units"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        // The history went on through the new name.
        let (_, v) = c.ask("GET", &format!("{one}/history"), Value::Null).await;
        assert_eq!(
            (&v["id"], &v["samples"][0]["operational_mode"]),
            (&json!(BEDROOM), &json!("COOL"))
        );
        // Nobody answers at an address without a unit, and nothing is added.
        let (status, v) = c.ask("POST", "/api/units", json!({"ip": "10.0.0"})).await;
        assert_eq!(
            (status, &v["detail"]),
            (422, &json!("'10.0.0' is not an IPv4 address"))
        );
        let half = json!({"ip": "10.255.255.1", "token": "ab"});
        assert_eq!(c.ask("POST", "/api/units", half).await.0, 422);
        assert_eq!(
            c.ask("GET", "/api/units/scan?subnet=8.8.8.0%2F24", Value::Null)
                .await
                .0,
            400
        );
    });
}

async fn hear(events: &mut Incoming, all: &[&str]) {
    let mut text = String::new();
    while !all.iter().all(|a| text.contains(a)) {
        let f = events.frame().await.expect("the stream goes on").unwrap();
        text += std::str::from_utf8(&f.into_data().unwrap()).unwrap();
    }
}

#[test]
fn a_revoked_phone_stops_hearing() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let (mut lost, mut admin) = (Client::new(h.port).await, phone(&h).await);
        let me = Identity::new();
        let (server, _) = lost.pair(&me).await;
        lost.login(&me, &server).await;
        let mut streams = Vec::new();
        for c in [&mut lost, &mut admin] {
            let r = c.signed("GET", "/api/units/stream", &Value::Null);
            let mut events = c.send(r).await.into_body();
            hear(&mut events, &["Bedroom"]).await;
            streams.push(events);
        }
        let id = breeze_login::hex(&me.public().id());
        admin
            .key("DELETE", &format!("/api/auth/devices/{id}"), Value::Null)
            .await;
        while let Some(f) = streams[0].frame().await {
            let f = f.unwrap().into_data().unwrap();
            assert!(!std::str::from_utf8(&f).unwrap().contains("changed"));
        }
        hear(&mut streams[1], &["data: \"devices\""]).await;
    });
}

#[test]
fn the_server_says_how_it_is_and_no_secrets() {
    local(async {
        let h = home(Legacy::Upgrade).await;
        let mut c = phone(&h).await;
        c.ask("GET", "/api/units/state", Value::Null).await;
        let (status, v) = c.ask("GET", "/api/system", Value::Null).await;
        assert_eq!(
            (
                status,
                &v["units"][0]["online"],
                &v["connection"]["scheme"],
                &v["settings"]["legacy_logins"]
            ),
            (200, &json!(true), &json!("https"), &json!("upgrade"))
        );
        let r = c
            .request("GET", "/metrics", &Value::Null)
            .header("x-api-key", API_KEY);
        let r = c.send(r.body(Full::default()).unwrap()).await;
        let b = r.into_body().collect().await.unwrap().to_bytes();
        let m = std::str::from_utf8(&b).unwrap();
        assert!(m.contains("breeze_unit_indoor_temperature_celsius{unit=\"153931628470980\",name=\"Bedroom\"} 21.0\n"), "{m}");
        assert!(!m.contains("Attic"), "nothing is known of it");
        let config = c.ask("GET", "/api/config", Value::Null).await.1;
        for text in [v.to_string(), config.to_string(), m.to_string()] {
            for secret in [
                API_KEY,
                &breeze_login::hex(&KEY),
                &breeze_login::hex(&[9; 64]),
            ] {
                assert!(!text.contains(secret));
            }
        }
    });
}
