//! A V3 unit answers nothing without a token and a key. They cannot be
//! derived, the unit does not tell them, and only Midea hands them out: to
//! the account the unit is paired with, and to no other. As of December 2026
//! MSmartHome and Meiju still do. NetHome Plus logs in and then refuses
//! everybody, owners included, since August 2026, so here it is only asked
//! whether it knows an account, to be able to say what to do about it.
//!
//! The password goes to a cloud that has the account and to no other: which
//! one that is, is asked first, and takes none. It is used for one login,
//! never written down, never shown.
//!
//! The keys below are the vendor's apps' own; every client of this API uses
//! them. They say which app is asking, and nothing about a person.
//! midea-local and msmart-ng, both MIT, wrote the protocol down first.

use std::fmt;

use base64::Engine as _;
use hmac::{Hmac, KeyInit as _, Mac as _};
use md5::Md5;
use serde_json::{Map, Value, json};
use sha2::{Digest as _, Sha256};
use zeroize::Zeroizing;

#[cfg(test)]
mod mock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// No answer, or none that makes sense.
    Unreachable(String),
    /// It said no. Its codes are the only way to tell why.
    Refused { code: i64, text: String },
    /// The unit is not one of this account's.
    NotYours,
    /// Nobody knows this account.
    Unknown,
    /// Only NetHome Plus knows it, and that gives nothing to anybody.
    NetHomeOnly,
}

impl fmt::Display for Error {
    /// What to tell a person.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Unreachable(e) => write!(f, "Midea could not be asked: {e}"),
            Error::Refused {
                code: 3101 | 3102 | 10004,
                ..
            } => write!(
                f,
                "Midea did not accept that account or password. It has to be the account of the app the unit is paired with"
            ),
            Error::Refused { code: 3201, .. } | Error::NotYours => write!(
                f,
                "this unit is not paired with that account, and Midea gives its key to no other"
            ),
            Error::Refused { code, text } => write!(f, "Midea refused ({code}): {text}"),
            Error::Unknown => write!(
                f,
                "neither MSmartHome nor Meiju nor NetHome Plus knows this account"
            ),
            Error::NetHomeOnly => write!(
                f,
                "this is a NetHome Plus account, and NetHome Plus has given no keys to anybody since August 2026. Pair the unit in the MSmartHome app, with an account made there, and use that one"
            ),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cloud {
    SmartHome,
    Meiju,
    NetHome,
}

/// What a unit wants to hear before it says anything, both in hex.
#[derive(Clone, PartialEq, Eq)]
pub struct Token {
    pub token: String,
    pub key: String,
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token { .. }")
    }
}

/// A unit, as its owner's account lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub id: u64,
    pub name: String,
}

/// An account that is logged in, for as long as this lives.
pub struct Session {
    app: &'static App,
    base: String,
    device: String,
    uid: Option<String>,
    access: String,
}

/// Which app is asking.
struct App {
    cloud: Cloud,
    id: &'static str,
    key: &'static str,
    /// Goes into the hashes of a password.
    login_key: &'static str,
    iot_key: &'static str,
    base: &'static str,
}

/// Midea's app outside China.
static SMARTHOME: App = App {
    cloud: Cloud::SmartHome,
    id: "1010",
    key: "ac21b9f9cbfe4ca5a88562ef25e2b768",
    login_key: "ac21b9f9cbfe4ca5a88562ef25e2b768",
    iot_key: "meicloud",
    base: "https://mp-prod.appsmb.com/mas/v5/app/proxy?alias=",
};

/// 美的美居, in mainland China.
static MEIJU: App = App {
    cloud: Cloud::Meiju,
    id: "900",
    key: "46579c15",
    login_key: "ad0ee21d48a64bf49f4fb583ab76e799",
    iot_key: "prod_secret123@muc",
    base: "https://mp-prod.smartmidea.net/mas/v5/app/proxy?alias=",
};

const HMAC_KEY: &[u8] = b"PROD_VnoClJI9aikS8dyy";

impl Cloud {
    pub const ALL: [Cloud; 3] = [Cloud::SmartHome, Cloud::Meiju, Cloud::NetHome];

    pub fn name(self) -> &'static str {
        match self {
            Cloud::SmartHome => "MSmartHome",
            Cloud::Meiju => "Meiju",
            Cloud::NetHome => "NetHome Plus",
        }
    }

    /// Whether it has this account. It is told the name and nothing else.
    pub async fn knows(self, account: &str) -> Result<bool> {
        match self {
            Cloud::SmartHome => knows(&SMARTHOME, SMARTHOME.base, account).await,
            Cloud::Meiju => knows(&MEIJU, MEIJU.base, account).await,
            Cloud::NetHome => nethome_knows(account).await,
        }
    }

    pub async fn login(self, account: &str, password: &str) -> Result<Session> {
        match self {
            Cloud::SmartHome => login(&SMARTHOME, SMARTHOME.base, account, password).await,
            Cloud::Meiju => login(&MEIJU, MEIJU.base, account, password).await,
            Cloud::NetHome => Err(Error::NetHomeOnly),
        }
    }
}

/// The cloud that knows an account and gives keys. One that cannot be asked
/// is only a reason if no other says yes.
pub async fn whose(account: &str) -> Result<Cloud> {
    let mut wrong = None;
    for c in [Cloud::SmartHome, Cloud::Meiju] {
        match c.knows(account).await {
            Ok(true) => return Ok(c),
            Ok(false) => {}
            Err(e) => wrong = Some(e),
        }
    }
    match (Cloud::NetHome.knows(account).await, wrong) {
        (Ok(true), _) => Err(Error::NetHomeOnly),
        (_, Some(e)) => Err(e),
        _ => Err(Error::Unknown),
    }
}

// ---- what all requests have in common ------------------------------------------

fn hex(b: &[u8]) -> String {
    use fmt::Write as _;
    b.iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

fn sha(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

fn md5_twice(s: &str) -> String {
    let once = Zeroizing::new(hex(&Md5::digest(s.as_bytes())));
    hex(&Md5::digest(once.as_bytes()))
}

fn random() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the system's random source");
    hex(&b)
}

fn unix() -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs())
}

/// `20261229073000`, in UTC.
fn stamp(unix: u64) -> String {
    let (day, s) = ((unix / 86_400) as i64, unix % 86_400);
    // Counting years from March, so that the leap day is the last one.
    let z = day + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let d = doy - (153 * mp + 2) / 5 + 1;
    format!(
        "{y}{m:02}{d:02}{:02}{:02}{:02}",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// The apps' name for a phone. From the account, as they do it, so that
/// asking twice is one phone and not two.
fn device(account: &str) -> String {
    sha(&format!("Hello, {account}!"))[..16].to_string()
}

fn sign(app: &App, body: &str, random: &str) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(HMAC_KEY).expect("any length");
    for part in [app.iot_key, body, random] {
        mac.update(part.as_bytes());
    }
    hex(&mac.finalize().into_bytes())
}

fn basic(app: &App) -> String {
    let both = format!("{}:{}", app.key, app.iot_key);
    base64::engine::general_purpose::STANDARD.encode(both)
}

/// What a password looks like on the way. Their format, not ours: their
/// server counts the same and compares.
fn password(app: &App, login_id: &str, password: &str) -> String {
    let once = Zeroizing::new(sha(password));
    sha(&format!("{login_id}{}{}", *once, app.login_key))
}

/// The same for the other half of their servers.
fn iam_password(app: &App, login_id: &str, password: &str) -> String {
    let twice = md5_twice(password);
    match app.cloud {
        Cloud::Meiju => twice,
        _ => sha(&format!("{login_id}{twice}{}", app.login_key)),
    }
}

/// Some codes come as numbers and some as texts.
fn number(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_str()?.trim().parse().ok())
}

/// The good part of an answer: `{"code": 0, "msg": …, "data": …}`.
fn open(text: &[u8], code: &str, good: &str) -> Result<Value> {
    let strange =
        || Error::Unreachable("its answer makes no sense; its API may have changed".into());
    let mut v: Value = serde_json::from_slice(text).map_err(|_| strange())?;
    match number(&v[code]).ok_or_else(strange)? {
        0 => Ok(v[good].take()),
        code => Err(Error::Refused {
            code,
            text: v["msg"].as_str().unwrap_or("no reason given").into(),
        }),
    }
}

async fn post(url: &str, headers: &[(&'static str, String)], body: String) -> Result<Vec<u8>> {
    let r = breeze_client::web(
        breeze_client::Trust::Old,
        "POST",
        url,
        headers,
        body.into_bytes(),
    )
    .await;
    // Also a 500 has a body, and that is where the reason is.
    r.map(|(_, b)| b)
        .map_err(|e| Error::Unreachable(e.to_string()))
}

impl Session {
    fn nobody(app: &'static App, base: &str, account: &str) -> Session {
        Session {
            app,
            base: base.into(),
            device: device(account),
            uid: None,
            access: String::new(),
        }
    }

    /// What every request says.
    fn about(&self) -> Map<String, Value> {
        let v = json!({
            "src": self.app.id, "format": "2", "stamp": stamp(unix()), "platformId": "1",
            "deviceId": self.device, "reqId": random(), "uid": self.uid, "clientType": "1",
            "appId": self.app.id, "language": "en_US",
        });
        match v {
            Value::Object(m) => m,
            _ => unreachable!("an object"),
        }
    }

    async fn ask(&self, what: &str, more: Value) -> Result<Value> {
        let mut m = self.about();
        if let Value::Object(more) = more {
            m.extend(more);
        }
        self.send(what, Value::Object(m)).await
    }

    async fn send(&self, what: &str, body: Value) -> Result<Value> {
        // Signed as it is sent, to the byte.
        let body = body.to_string();
        let random = unix().to_string();
        let mut headers = vec![
            ("secretversion", "1".to_string()),
            ("sign", sign(self.app, &body, &random)),
            ("random", random),
        ];
        headers.extend(self.uid.clone().map(|u| ("uid", u)));
        if !self.access.is_empty() {
            headers.push(("accesstoken", self.access.clone()));
        }
        if self.app.cloud == Cloud::SmartHome {
            headers.push(("x-recipe-app", self.app.id.into()));
            headers.push(("authorization", format!("Basic {}", basic(self.app))));
        }
        let text = post(&format!("{}{what}", self.base), &headers, body).await?;
        open(&text, "code", "data")
    }

    async fn login_id(&self, account: &str) -> Result<String> {
        let v = self
            .ask("/v1/user/login/id/get", json!({"loginAccount": account}))
            .await?;
        let id = v["loginId"].as_str().map(str::to_string);
        id.ok_or_else(|| Error::Unreachable("it did not say how to log in".into()))
    }

    /// The units of this account.
    pub async fn units(&self) -> Result<Vec<Listed>> {
        let mut out = Vec::new();
        if self.app.cloud == Cloud::SmartHome {
            let v = self.ask("/v1/appliance/user/list/get", json!({})).await?;
            out.extend(array(&v["list"]).filter_map(listed));
            return Ok(out);
        }
        for home in self.homes().await? {
            let v = self
                .ask("/v1/appliance/home/list/get", json!({"homegroupId": home}))
                .await?;
            for room in array(&v["homeList"]).flat_map(|h| array(&h["roomList"])) {
                out.extend(array(&room["applianceList"]).filter_map(listed));
            }
        }
        Ok(out)
    }

    async fn homes(&self) -> Result<Vec<String>> {
        let v = self.ask("/v1/homegroup/list/get", json!({})).await?;
        let id = |h: &Value| number(&h["homegroupId"]).map(|n| n.to_string());
        Ok(array(&v["homeList"]).filter_map(id).collect())
    }

    /// A unit's token and key.
    pub async fn token(&self, unit: u64) -> Result<Token> {
        let code = unit.to_string();
        if self.app.cloud == Cloud::SmartHome {
            // Without its number as well, everything is "value is illegal".
            let more = json!({"applianceCodes": code});
            return self.either("/v1/iot/secure/getToken", more, unit).await;
        }
        let mut last = Error::NotYours;
        for home in self.homes().await? {
            let more = json!({"homegroupId": home, "applianceCodes": [code]});
            match self.either("/v2/iot/secure/getToken", more, unit).await {
                Ok(t) => return Ok(t),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// A unit's number is hashed with its bytes in one order or the other;
    /// the wrong one finds nothing. A refusal is about something else.
    async fn either(&self, what: &str, mut more: Value, unit: u64) -> Result<Token> {
        for big in [false, true] {
            let name = udpid(unit, big);
            more["udpid"] = json!(name);
            let v = self.ask(what, more.clone()).await?;
            // The list may have other units in it.
            let mut mine = array(&v["tokenlist"]).filter(|t| {
                t["udpId"]
                    .as_str()
                    .is_some_and(|u| u.eq_ignore_ascii_case(&name))
            });
            let found = mine.find_map(|t| {
                Some(Token {
                    token: t["token"].as_str()?.to_ascii_lowercase(),
                    key: t["key"].as_str()?.to_ascii_lowercase(),
                })
            });
            if let Some(t) = found {
                return Ok(t);
            }
        }
        Err(Error::NotYours)
    }
}

fn array(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn listed(v: &Value) -> Option<Listed> {
    let id = number(&v["id"]).or_else(|| number(&v["applianceCode"]))?;
    Some(Listed {
        id: id.try_into().ok()?,
        name: v["name"].as_str().unwrap_or("?").into(),
    })
}

/// What Midea calls a unit when it is about its key.
fn udpid(unit: u64, big: bool) -> String {
    let mut six: [u8; 6] = unit.to_be_bytes()[2..].try_into().expect("six of eight");
    if !big {
        six.reverse();
    }
    let d = Sha256::digest(six);
    let folded: Vec<u8> = d[..16].iter().zip(&d[16..]).map(|(a, b)| a ^ b).collect();
    hex(&folded)
}

// ---- coming in ---------------------------------------------------------------------

/// At the server that has the account: MSmartHome has one for each region.
async fn at(app: &'static App, base: &str, account: &str) -> Result<Session> {
    let mut s = Session::nobody(app, base, account);
    if app.cloud == Cloud::SmartHome {
        let who = json!({"userType": "0", "userName": account});
        match s.ask("/v1/multicloud/platform/user/route", who).await {
            Ok(v) => {
                if let Some(u) = v["masUrl"].as_str().filter(|u| !u.is_empty()) {
                    s.base = u.into();
                }
            }
            Err(e @ Error::Refused { code: 10004, .. }) => return Err(e),
            // Most accounts are at the usual one.
            Err(_) => {}
        }
    }
    Ok(s)
}

async fn knows(app: &'static App, base: &str, account: &str) -> Result<bool> {
    let known = async { at(app, base, account).await?.login_id(account).await };
    match known.await {
        Ok(_) => Ok(true),
        // Meiju says 1006 to what is no Chinese telephone number.
        Err(Error::Refused {
            code: 10004 | 3102 | 1006,
            ..
        }) => Ok(false),
        Err(e) => Err(e),
    }
}

async fn login(app: &'static App, base: &str, account: &str, secret: &str) -> Result<Session> {
    let mut s = at(app, base, account).await?;
    let id = s.login_id(account).await?;
    let now = stamp(unix());
    let mut me = match app.cloud {
        Cloud::Meiju => json!({
            "clientType": 1, "deviceId": s.device, "iotAppId": app.id, "reqId": random(), "stamp": now,
        }),
        _ => {
            let mut m = s.about();
            m.remove("uid");
            Value::Object(m)
        }
    };
    me["loginAccount"] = json!(account);
    me["password"] = json!(password(app, &id, secret));
    me["iampwd"] = json!(iam_password(app, &id, secret));
    let platform = match app.cloud {
        Cloud::Meiju => json!(2),
        _ => json!("2"),
    };
    let body = json!({
        "iotData": me,
        "data": {"appKey": app.key, "deviceId": s.device, "platform": platform},
        "timestamp": now, "stamp": now, "reqId": random(),
    });
    let v = s.send("/mj/user/login", body).await?;
    s.uid = v["uid"].as_str().map(str::to_string);
    let access = v["mdata"]["accessToken"].as_str();
    s.access = access
        .ok_or_else(|| Error::Unreachable("it let us in without a ticket".into()))?
        .into();
    Ok(s)
}

/// The old app's cloud speaks another way: a form, signed with a hash.
async fn nethome_knows(account: &str) -> Result<bool> {
    const PATH: &str = "/v1/user/login/id/get";
    let mut fields = vec![
        ("appId", "1017".to_string()),
        ("clientType", "1".into()),
        ("deviceId", random()[..16].into()),
        ("format", "2".into()),
        ("language", "en_US".into()),
        ("loginAccount", account.into()),
        ("sessionId", String::new()),
        ("src", "1017".into()),
        ("stamp", stamp(unix())),
    ];
    fields.push(("sign", nethome_sign(PATH, &fields)));
    let form: Vec<_> = fields
        .iter()
        .map(|(k, v)| format!("{k}={}", quote(v)))
        .collect();
    let kind = [(
        "content-type",
        "application/x-www-form-urlencoded".to_string(),
    )];
    let url = format!("https://mapp.appsmb.com{PATH}");
    let text = post(&url, &kind, form.join("&")).await?;
    match open(&text, "errorCode", "result") {
        Ok(_) => Ok(true),
        Err(Error::Refused { code: 3102, .. }) => Ok(false),
        Err(e) => Err(e),
    }
}

/// `fields` in the order of their names.
fn nethome_sign(path: &str, fields: &[(&str, String)]) -> String {
    let all: Vec<_> = fields.iter().map(|(k, v)| format!("{k}={v}")).collect();
    sha(&format!(
        "{path}{}3742e9e5842d4ad59c2db887e12449f9",
        all.join("&")
    ))
}

/// For a form.
fn quote(s: &str) -> String {
    s.bytes().fold(String::new(), |mut out, b| {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
            b => out.push_str(&format!("%{b:02X}")),
        }
        out
    })
}
