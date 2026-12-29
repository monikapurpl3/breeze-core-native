//! Whether all is well: with the server, with this device, with the units.
//! For the app and the command line, which say it in the same words.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use breeze_api::{Abilities, Kind, Unit};
use breeze_words::Language;
use serde::Serialize;
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{Client, Error, Event};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub level: Level,
    pub what: String,
    pub how: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Not a check, but the beginning of some.
    Heading,
    Passed,
    Warning,
    Failed,
    Note,
}

struct Doctor<'a, F> {
    c: &'a Client,
    l: Language,
    say: F,
    warned: usize,
    failed: usize,
}

/// `login` is this device's, 1, 2 or 3; `who` is what is asking, with its
/// version. Each finding is said as it is found.
pub async fn check(c: &Client, l: Language, login: u8, who: &str, say: impl FnMut(Check)) {
    let mut d = Doctor {
        c,
        l,
        say,
        warned: 0,
        failed: 0,
    };
    if let Err(e) = d.all(login, who).await {
        d.say(Level::Failed, l.diag_server_unreachable(), e);
    }
    d.sum_up();
}

fn unix() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs() as i64)
}

fn ms(t: Instant) -> i64 {
    t.elapsed().as_millis() as i64
}

impl<F: FnMut(Check)> Doctor<'_, F> {
    fn say(&mut self, level: Level, what: impl ToString, how: impl ToString) {
        match level {
            Level::Warning => self.warned += 1,
            Level::Failed => self.failed += 1,
            _ => {}
        }
        (self.say)(Check {
            level,
            what: what.to_string(),
            how: how.to_string(),
        });
    }

    fn expect(&mut self, good: bool, what: impl ToString, yes: impl ToString, no: impl ToString) {
        match good {
            true => self.say(Level::Passed, what, yes),
            false => self.say(Level::Warning, what, no),
        }
    }

    /// What the server answers to a key and no login.
    async fn status(&self, key: &str) -> u16 {
        let r = self.c.with_key(key, "GET", "/api/units", Value::Null).await;
        match r {
            Ok(_) => 200,
            Err(Error::Refused { status, .. }) => status,
            Err(_) => 0,
        }
    }

    async fn refusal(&self, method: &str, path: &str, body: Value) -> u16 {
        match self.c.ask::<Value>(method, path, &body).await {
            Ok(_) => 200,
            Err(Error::Refused { status, .. }) => status,
            Err(_) => 0,
        }
    }

    async fn all(&mut self, login: u8, who: &str) -> Result<(), Error> {
        let l = self.l;
        self.say(Level::Heading, l.diag_section_connectivity(), "");
        let t = Instant::now();
        let units = self.c.units().await?;
        let n = units.len() as i64;
        let how = l.diag_server_reachable_detail(n, ms(t));
        self.say(Level::Passed, l.diag_server_reachable(), how);
        self.version(n, who).await;
        self.door().await;
        self.phone(login).await;
        self.manners(&units).await;
        self.listening().await;
        for u in &units {
            self.unit(u).await;
        }
        self.programs().await;
        Ok(())
    }

    async fn version(&mut self, listed: i64, who: &str) {
        let l = self.l;
        match self.c.get::<Value>("/api/version").await {
            Ok(v) => {
                let text = |k: &str| v[k].as_str().unwrap_or("?").to_string();
                let how = l.diag_server_version_detail(text("commit"), text("version"));
                self.say(Level::Passed, l.diag_server_version(), how);
                if let Some(said) = v["units"].as_i64() {
                    self.expect(
                        said == listed,
                        l.diag_unit_parity(),
                        l.diag_unit_parity_agree(said),
                        l.diag_unit_parity_differ(listed, said),
                    );
                }
                let some = v["features"].as_array().cloned().unwrap_or_default();
                let some: Vec<_> = some.iter().filter_map(Value::as_str).collect();
                let how = match some.is_empty() {
                    true => l.diag_features_none().to_string(),
                    false => some.join(", "),
                };
                self.say(Level::Note, l.diag_features(), how);
            }
            Err(e) => {
                let how = l.diag_version_unreadable(e);
                self.say(Level::Warning, l.diag_server_version(), how);
            }
        }
        self.say(Level::Note, l.diag_app_version(), who);
    }

    /// Whoever lacks something must not get in.
    async fn door(&mut self) {
        let l = self.l;
        self.say(Level::Heading, l.diag_section_auth(), "");
        for (key, what) in [
            ("", l.diag_no_key_rejected()),
            ("definitely-not-the-key", l.diag_wrong_key_rejected()),
        ] {
            match self.status(key).await {
                401 => self.say(Level::Passed, what, l.diag_correctly_returns(401)),
                other => self.say(Level::Failed, what, l.diag_returned_expected(401, other)),
            }
        }
        let key = self.c.api_key().to_string();
        match self.status(&key).await {
            200 => {
                let how = l.diag_not_token_gated_detail(200);
                self.say(Level::Warning, l.diag_not_token_gated(), how);
            }
            s if s == 401 || s == 403 => {
                let how = l.diag_token_gated_detail(s);
                self.say(Level::Passed, l.diag_token_gated(), how);
            }
            s => {
                let how = l.diag_token_gating_detail(200, 401, s);
                self.say(Level::Warning, l.diag_token_gating(), how);
            }
        }
    }

    async fn phone(&mut self, login: u8) {
        let l = self.l;
        self.say(Level::Heading, l.diag_section_this_device(), "");
        let before = unix();
        if let Ok(v) = self.c.get::<Value>("/api/system").await
            && let Some(there) = v["server"]["server_time"].as_f64()
        {
            // It was read somewhere on the way there and back.
            let here = (before + unix()) / 2;
            match there as i64 - here {
                -3..=3 => self.say(Level::Passed, l.diag_device_clock(), l.diag_clock_in_sync()),
                by if by > 0 => {
                    self.say(
                        Level::Warning,
                        l.diag_device_clock(),
                        l.diag_clock_behind(by),
                    );
                }
                by => self.say(
                    Level::Warning,
                    l.diag_device_clock(),
                    l.diag_clock_ahead(-by),
                ),
            }
        }
        match login {
            3 => self.say(Level::Passed, l.diag_auth_profile(), l.app_auth_v3()),
            2 => self.say(Level::Passed, l.diag_auth_profile(), l.diag_auth_v2()),
            _ => self.say(Level::Warning, l.diag_auth_profile(), l.diag_auth_v1()),
        }
        match self.c.get::<Value>("/api/auth/whoami").await {
            Ok(v) => {
                let label = v["label"].as_str().unwrap_or("?");
                let version = v["auth_version"].as_i64().unwrap_or(login.into());
                let how = l.diag_recognised_detail(label, version);
                self.say(Level::Passed, l.diag_recognised(), how);
            }
            Err(e) => self.say(Level::Warning, l.diag_recognised(), e),
        }
    }

    /// What makes no sense is refused, before any unit hears of it.
    async fn manners(&mut self, units: &[Unit]) {
        let l = self.l;
        self.say(Level::Heading, l.diag_section_input(), "");
        let path = "/api/units/nonexistent-unit-id/state";
        let s = self.refusal("GET", path, Value::Null).await;
        self.expect(
            s == 404,
            l.diag_unknown_unit(404),
            l.diag_correctly_returns(s),
            l.diag_returned_expected_paren(404, s),
        );
        let Some(u) = units.first() else {
            return self.say(
                Level::Note,
                l.diag_bounds_check(),
                l.diag_no_units_to_test(),
            );
        };
        let path = format!("/api/units/{}/control", u.id);
        let bad = json!({"target_temperature": 99});
        let probe = "target_temperature=99";
        match self.refusal("POST", &path, bad).await {
            s @ (400 | 422) => {
                let how = l.diag_out_of_range_rejected_detail(probe, s);
                self.say(Level::Passed, l.diag_out_of_range_rejected(), how);
            }
            s @ 200..=299 => {
                let how = l.diag_out_of_range_accepted_detail(probe, s);
                self.say(Level::Failed, l.diag_out_of_range_accepted(), how);
            }
            s => {
                let how = l.diag_out_of_range_other(422, s);
                self.say(Level::Warning, l.diag_bounds_check(), how);
            }
        }
    }

    async fn listening(&mut self) {
        let l = self.l;
        self.say(Level::Heading, l.diag_section_live(), "");
        let t = Instant::now();
        let heard = async {
            let mut live = self.c.listen().await?;
            live.next().await
        };
        match timeout(Duration::from_secs(8), heard).await {
            Ok(Ok(Event::Unit(u))) => {
                let how = l.diag_first_update(u.name);
                self.say(Level::Passed, l.diag_stream_connected(), how);
            }
            Ok(Ok(_)) => {
                let how = format!("{} ms", ms(t));
                self.say(Level::Passed, l.diag_stream_connected(), how);
            }
            Ok(Err(e)) => self.say(Level::Warning, l.diag_live_stream(), e),
            Err(_) => {
                let how = l.diag_no_update_within(8);
                self.say(Level::Warning, l.diag_stream_connected(), how);
            }
        }
    }

    async fn unit(&mut self, u: &Unit) {
        let l = self.l;
        self.say(Level::Heading, l.diag_section_unit(&u.name), "");
        let Some(s) = u.state.as_ref().filter(|_| u.online) else {
            return self.say(Level::Failed, l.diag_online(), l.nerd_no());
        };
        self.say(Level::Passed, l.diag_online(), &u.ip);
        let (t, d) = (s.target_temperature, |t: f64| l.decimal(t));
        let how = l.diag_target_detail(d(30.0), d(16.0), d(t));
        self.expect(
            (16.0..=30.0).contains(&t),
            l.diag_target(),
            how.clone(),
            how,
        );
        self.expect(
            s.indoor_temperature.is_some(),
            l.diag_indoor_sensor(),
            s.indoor_temperature.map(d).unwrap_or_default() + "°",
            l.diag_no_reading(),
        );
        match self.c.abilities(&u.id).await {
            Ok(a) => {
                let how = abilities(l, &a);
                self.say(Level::Passed, l.diag_capabilities(), how);
            }
            Err(e) => self.say(Level::Warning, l.diag_capabilities(), e),
        }
        // A 4.x server asks the unit each time, a v5 one knows.
        let path = format!("/api/units/{}/state", u.id);
        let mut took = Vec::new();
        for _ in 0..3 {
            let t = Instant::now();
            if self.c.get::<Value>(&path).await.is_ok() {
                took.push(ms(t));
            }
        }
        let n = took.len() as i64;
        match took.iter().sum::<i64>() / n.max(1) {
            _ if n == 0 => self.say(Level::Failed, l.diag_latency(), l.diag_no_samples()),
            avg => self.expect(
                avg < 2_000,
                l.diag_latency(),
                l.diag_latency_detail(n, avg),
                l.diag_latency_slow(n, avg),
            ),
        }
    }

    async fn programs(&mut self) {
        let l = self.l;
        self.say(Level::Heading, l.diag_section_programs(), "");
        match self.c.programs().await {
            Ok(all) => {
                let of = |k| all.iter().filter(|p| p.kind == k).count() as i64;
                let on = all.iter().filter(|p| p.enabled).count() as i64;
                let how = l.diag_programs_detail(
                    of(Kind::Curve),
                    on,
                    of(Kind::Favourite),
                    of(Kind::Schedule),
                    all.len() as i64,
                );
                self.say(Level::Passed, l.diag_programs(), how);
            }
            Err(e) => self.say(Level::Warning, l.diag_programs(), e),
        }
    }

    fn sum_up(&mut self) {
        let l = self.l;
        let (w, f) = (self.warned as i64, self.failed as i64);
        self.say(Level::Heading, l.diag_section_summary(), "");
        match (f, w) {
            (0, 0) => self.say(Level::Passed, l.diag_all_passed(), l.diag_no_issues()),
            (0, w) => self.say(
                Level::Warning,
                l.diag_passed_with_warnings(),
                l.diag_warning_count(w),
            ),
            (f, w) => {
                let how =
                    l.diag_problems_and_warnings(l.diag_problem_count(f), l.diag_warning_count(w));
                self.say(Level::Failed, l.diag_problems_found(), how);
            }
        }
    }
}

fn abilities(l: Language, a: &Abilities) -> String {
    let d = |t: f64| l.decimal(t);
    let range = format!(
        "{}–{}°",
        d(a.min_target_temperature),
        d(a.max_target_temperature)
    );
    let modes = l.diag_mode_count(a.operational_modes.len() as i64);
    let mut extras = Vec::new();
    extras.extend(a.supports_eco.then(|| l.label_eco()));
    extras.extend(a.supports_turbo.then(|| l.label_turbo()));
    match extras.is_empty() {
        true => l.diag_capabilities_detail(modes, range),
        false => l.diag_capabilities_detail_extras(extras.join("/"), modes, range),
    }
}
