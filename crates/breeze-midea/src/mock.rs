//! A pretend cloud that refuses what the real one refuses: a wrong signature,
//! missing headers, a wrong hash, no ticket, a unit's number left out
//! (`3004`) or somebody else's (`3201`). Codes come as texts, a unit's name is
//! only right with its bytes the other way round, and there is another unit in
//! the list. It cannot show that the real one is still like this; only that
//! what is sent is what the real one was seen to want.

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use super::*;

const ACCOUNT: &str = "owner@example.com";
const SECRET: &str = "correct horse";
const LOGIN_ID: &str = "0123456789abcdef";
const MINE: u64 = 151_732_605_161_920;
const THEIRS: u64 = 151_732_605_000_001;

type Asked = Arc<Mutex<Vec<String>>>;

async fn cloud(app: &'static App) -> (String, Asked) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/mas/v5/app/proxy?alias=", l.local_addr().unwrap());
    let asked = Asked::default();
    let seen = asked.clone();
    tokio::spawn(async move {
        loop {
            let (mut c, _) = l.accept().await.unwrap();
            let mut b = Vec::new();
            let (head, body) = loop {
                let mut part = [0; 4096];
                let n = c.read(&mut part).await.unwrap();
                b.extend_from_slice(&part[..n]);
                let text = String::from_utf8_lossy(&b).to_string();
                let Some((h, r)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let want = h.lines().find_map(|l| {
                    l.to_lowercase()
                        .strip_prefix("content-length: ")?
                        .parse()
                        .ok()
                });
                if r.len() >= want.unwrap_or(0) {
                    break (h.to_string(), r.to_string());
                }
            };
            let what = head
                .split("alias=")
                .nth(1)
                .unwrap()
                .split(' ')
                .next()
                .unwrap()
                .to_string();
            let answer = say(app, &what, &head, &body).to_string();
            seen.lock().unwrap().push(what);
            let _ = c
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{answer}",
                        answer.len()
                    )
                    .as_bytes(),
                )
                .await;
        }
    });
    (base, asked)
}

fn no(code: i64, msg: &str) -> Value {
    json!({"code": code.to_string(), "msg": msg})
}

fn yes(data: Value) -> Value {
    json!({"code": 0, "msg": "ok", "data": data})
}

fn say(app: &App, what: &str, head: &str, body: &str) -> Value {
    let header = |k: &str| {
        let mut all = head.lines().filter_map(|l| l.split_once(": "));
        all.find(|(n, _)| n.eq_ignore_ascii_case(k))
            .map(|(_, v)| v.to_string())
    };
    let smart = app.cloud == Cloud::SmartHome;
    if header("sign") != Some(sign(app, body, &header("random").unwrap_or_default())) {
        return no(1001, "sign error");
    }
    if smart
        && (header("x-recipe-app").as_deref() != Some("1010")
            || header("authorization") != Some(format!("Basic {}", basic(app))))
    {
        return no(1002, "headers");
    }
    let v: Value = serde_json::from_str(body).unwrap();
    let inside = header("accesstoken").as_deref() == Some("t0k");
    let unit = |k: &str| json!({k: MINE.to_string(), "name": "Bedroom", "type": "0xAC"});
    match what {
        "/v1/multicloud/platform/user/route" if smart => match v["userName"] == ACCOUNT {
            true => yes(json!({"masUrl": ""})),
            false => no(10004, "no route"),
        },
        "/v1/user/login/id/get" => match v["loginAccount"] == ACCOUNT {
            true => yes(json!({"loginId": LOGIN_ID})),
            false => no(if smart { 3102 } else { 1006 }, "no such account"),
        },
        "/mj/user/login" => {
            let me = &v["iotData"];
            match me["password"] == password(app, LOGIN_ID, SECRET)
                && me["iampwd"] == iam_password(app, LOGIN_ID, SECRET)
            {
                true => yes(json!({"uid": "u1", "mdata": {"accessToken": "t0k"}})),
                false => no(3101, "wrong password"),
            }
        }
        _ if !inside => no(40002, "no ticket"),
        "/v1/appliance/user/list/get" if smart => yes(json!({"list": [unit("id")]})),
        "/v1/homegroup/list/get" => yes(json!({"homeList": [{"homegroupId": 77}]})),
        "/v1/appliance/home/list/get" => {
            yes(json!({"homeList": [{"roomList": [{"applianceList": [unit("applianceCode")]}]}]}))
        }
        "/v1/iot/secure/getToken" if smart => tokens(&v, &v["applianceCodes"]),
        "/v2/iot/secure/getToken" if v["homegroupId"] == "77" => {
            tokens(&v, &v["applianceCodes"][0])
        }
        _ => no(40404, "nothing here"),
    }
}

fn tokens(v: &Value, code: &Value) -> Value {
    match code.as_str() {
        None => return no(3004, "value is illegal"),
        Some(c) if c != MINE.to_string() => return no(3201, "no permissions"),
        _ => {}
    }
    let mut list = vec![
        json!({"udpId": udpid(THEIRS, true), "token": "EE".repeat(64), "key": "FF".repeat(32)}),
    ];
    if v["udpid"] == udpid(MINE, true) {
        list.push(json!({"udpId": udpid(MINE, true).to_uppercase(), "token": "AB".repeat(64), "key": "CD".repeat(32)}));
    }
    yes(json!({"tokenlist": list}))
}

#[tokio::test]
async fn from_an_account_to_a_key() {
    for app in [&SMARTHOME, &MEIJU] {
        let (base, asked) = cloud(app).await;
        assert!(knows(app, &base, ACCOUNT).await.unwrap());
        assert!(!knows(app, &base, "somebody@example.com").await.unwrap());
        assert!(
            !asked.lock().unwrap().iter().any(|a| a.contains("/mj/")),
            "no password to find out"
        );
        let e = login(app, &base, ACCOUNT, "wrong").await.err().unwrap();
        assert!(matches!(e, Error::Refused { code: 3101, .. }));

        let s = login(app, &base, ACCOUNT, SECRET).await.unwrap();
        let units = s.units().await.unwrap();
        assert_eq!(
            (units[0].id, &units[0].name[..], units.len()),
            (MINE, "Bedroom", 1)
        );
        let t = s.token(MINE).await.unwrap();
        assert_eq!((t.token, t.key), ("ab".repeat(64), "cd".repeat(32)));
        assert!(matches!(
            s.token(THEIRS).await,
            Err(Error::Refused { code: 3201, .. })
        ));
    }
}

/// Every value here was counted by Python, not by us.
#[test]
fn hashes() {
    assert_eq!(
        udpid(123_456_789_012_345, false),
        "61391e7323c9f95dd74148642a6fc77d"
    );
    assert_eq!(
        udpid(123_456_789_012_345, true),
        "0e5ec163f380a0cb698e172e42f91214"
    );
    assert_eq!(udpid(1, true), "13e129a6fd15446b720b556eb61c0c8b");
    let body = r#"{"src":"1010","stamp":"20261001120000"}"#;
    assert_eq!(
        sign(&SMARTHOME, body, "1790000000"),
        "372cc269a5ccdd685c7d59b42df49e76999b3d009156ab997e7f3d8401e6d319"
    );
    assert_eq!(
        password(&SMARTHOME, LOGIN_ID, SECRET),
        "533207b76a4df182d33b8c74d0e138157d7d5ec5d499f7f20fef155eadd29835"
    );
    assert_eq!(
        iam_password(&SMARTHOME, LOGIN_ID, SECRET),
        "f5a045a15bd14610119bcaa71a6cb7e2a6c52c194a45b085d8fb45ea3358266c"
    );
    assert_eq!(
        password(&MEIJU, LOGIN_ID, SECRET),
        "b1deddd6f6b752476efefb86bb054b6a75eed5aa8ba75587238541a5f046d843"
    );
    assert_eq!(
        iam_password(&MEIJU, LOGIN_ID, SECRET),
        "8e076cc271a46d554a161e4579dfe5e8"
    );
    assert_eq!(device("someone@example.com"), "50a76af52ac76251");
    assert_eq!(
        basic(&SMARTHOME),
        "YWMyMWI5ZjljYmZlNGNhNWE4ODU2MmVmMjVlMmI3Njg6bWVpY2xvdWQ="
    );
    let fields = [("a", "1".to_string()), ("b", "2".into())];
    assert_eq!(
        nethome_sign("/v1/user/login/id/get", &fields),
        "4db1f51885d6d7605c3f2ee7ccc218fb07ffff26408a97c2350195af0ce759f9"
    );
    assert_eq!(stamp(1_798_529_400), "20261229073000");
    assert_eq!(quote("a+b@x.org"), "a%2Bb%40x.org");
}

#[test]
fn nothing_secret_is_shown() {
    let t = Token {
        token: "aa".into(),
        key: "bb".into(),
    };
    assert_eq!(format!("{t:?}"), "Token { .. }");
}

/// The real ones, about somebody who does not exist: `--run-ignored only`.
#[tokio::test]
#[ignore = "asks Midea"]
async fn the_real_ones_still_talk_like_this() {
    for c in Cloud::ALL {
        assert_eq!(
            c.knows("nobody.at.all@example.com").await,
            Ok(false),
            "{c:?}"
        );
    }
}
