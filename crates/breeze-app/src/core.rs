//! The one that owns everything.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use breeze_api::{Abilities, Control, Household, Program, Unit, Wish};
use breeze_client::{Card, Client, Error, Event};
use breeze_words::unit::refusal;
use breeze_words::{Language, program, when};
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;

use crate::action::{Action, Choice};
use crate::asks::{self, Answer, Asked, Checks, Report, Scan};
use crate::keep::{self, Last, Likes, Login, Secrets, Server, Servers};
use crate::link::{self, Heard, Tell};
use crate::names::suggest;
use crate::screen::{self, Code, Note, ProgramRow, Screen, ServerRow, Stage, Welcome};

/// The phone.
pub trait Shell: Send + Sync + 'static {
    /// This is what there is to show now.
    fn show(&self, screen: &Screen);
    /// Encrypt this, and give it back at the next start.
    fn keep(&self, secrets: &[u8]);
}

/// A running app. Dropping it ends it.
pub struct App {
    tell: UnboundedSender<Msg>,
    _runtime: tokio::runtime::Runtime,
}

pub(crate) enum Msg {
    Unlocked(Secrets),
    Act(Action),
    /// What came of a change. It counts for as long as it is about the same
    /// server: the app may have been away in between.
    Answered {
        server: String,
        unit: String,
        answer: Result<Unit, String>,
    },
    /// Something else was done, or was not; and whether it has to be asked
    /// what there is now.
    Did {
        server: String,
        said: Result<Option<String>, String>,
        look: bool,
    },
    Saved(String),
    Took(String, u64),
    /// Something a page asked for, if it is still the same page.
    Learnt(u64, Box<dyn FnOnce(&mut Asked) + Send>),
    Household(String, Household),
}

impl App {
    /// Begin, with what was there last time: the first screen is there when
    /// this returns, before the phone has unlocked anything.
    ///
    /// `wanted` are the languages the phone asks for, best first.
    pub fn start(dir: PathBuf, wanted: &[String], shell: Arc<dyn Shell>) -> (App, Screen) {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("breeze")
            .enable_all()
            .build()
            .expect("a thread");
        let (tell, hear) = unbounded_channel();
        let (say, news) = unbounded_channel();
        let mut core = Core::new(dir, wanted.to_vec(), shell, tell.clone(), say);
        let first = core.screen();
        core.shown = first.clone();
        runtime.spawn(core.run(hear, news));
        let app = App {
            tell,
            _runtime: runtime,
        };
        (app, first)
    }

    /// The logins, once the phone has decrypted them. Until then nothing is
    /// asked of any server.
    pub fn unlocked(&self, s: Secrets) {
        let _ = self.tell.send(Msg::Unlocked(s));
    }

    pub fn act(&self, a: Action) {
        let _ = self.tell.send(Msg::Act(a));
    }
}

fn words(wanted: &[String]) -> Language {
    Language::preferred(wanted.iter().map(|w| &w[..]))
}

fn unix() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| d.as_secs() as i64)
}

struct Core {
    dir: PathBuf,
    shell: Arc<dyn Shell>,
    tell: UnboundedSender<Msg>,
    news: Tell,
    shown: Screen,

    words: Language,
    /// What the phone speaks, best first.
    wanted: Vec<String>,
    likes: Likes,
    servers: Servers,
    stage: Stage,
    welcome: Welcome,
    /// What was typed there last: for another code.
    typed: Option<(String, String, String)>,
    code: Option<Code>,
    note: Option<Note>,
    notes: u64,
    saved: u64,
    /// What a page asked for, and how many have been.
    asked: Asked,
    page: u64,

    unlocked: bool,
    /// Whether the app is in front.
    looking: bool,
    /// Counts up with every new connection, and every end of one.
    visit: u64,
    task: Option<JoinHandle<()>>,
    client: Option<Arc<Client>>,
    /// Asked for before there was a client to ask.
    waiting: Vec<(String, Control)>,

    fresh: bool,
    lost: Option<String>,
    took: Option<u64>,
    cards: Vec<Card>,
    can: HashMap<String, Abilities>,
    programs: Vec<Program>,
    /// And when they were asked for: they count down from there.
    timers: (i64, Vec<breeze_api::Timer>),
    seen: Option<String>,
    /// When it was last written down what there is.
    noted: i64,
}

impl Core {
    fn new(
        dir: PathBuf,
        wanted: Vec<String>,
        shell: Arc<dyn Shell>,
        tell: UnboundedSender<Msg>,
        news: Tell,
    ) -> Core {
        let last: Last = keep::read(&dir, "last.json");
        let mut c = Core {
            likes: keep::read(&dir, "likes.json"),
            dir,
            shell,
            tell,
            news,
            shown: Screen::default(),
            words: Language::default(),
            wanted,
            servers: Servers::default(),
            stage: Stage::Starting,
            welcome: Welcome {
                label: suggest(),
                ..Welcome::default()
            },
            typed: None,
            code: None,
            note: None,
            notes: 0,
            saved: 0,
            asked: Asked::default(),
            page: 0,
            unlocked: false,
            looking: true,
            visit: 0,
            task: None,
            client: None,
            waiting: Vec::new(),
            fresh: false,
            lost: None,
            took: None,
            cards: Vec::new(),
            can: HashMap::new(),
            programs: Vec::new(),
            timers: (0, Vec::new()),
            seen: last.seen,
            noted: 0,
        };
        c.speak();
        if !last.server.is_empty() {
            // Enough of the server to show; its login follows.
            c.servers.active = Some(last.server.clone());
            c.servers.all.push(Server {
                id: last.server,
                name: last.name,
                label: String::new(),
                login: Login::Old {
                    urls: vec![],
                    api_key: String::new(),
                    token: None,
                    key: None,
                },
            });
            c.stage = Stage::Home;
            c.take(last.at, last.household);
        }
        c
    }

    async fn run(
        mut self,
        mut hear: UnboundedReceiver<Msg>,
        mut news: UnboundedReceiver<(u64, Heard)>,
    ) {
        let mut round = tokio::time::interval(Duration::from_secs(15));
        loop {
            // A countdown moves by itself; nothing else does.
            let counting = self.looking && !self.timers.1.is_empty();
            let tick = async {
                match counting {
                    true => tokio::time::sleep(Duration::from_secs(10)).await,
                    false => std::future::pending().await,
                }
            };
            tokio::select! {
                m = hear.recv() => match m {
                    Some(m) => self.hear(m),
                    None => return self.end(),
                },
                Some((visit, h)) = news.recv() => if visit == self.visit { self.heard(h) },
                () = tick => {}
                _ = round.tick(), if self.looking && self.likes.latency => self.measure(),
            }
            // Several at once are one new screen.
            while let Ok(m) = hear.try_recv() {
                self.hear(m);
            }
            let now = self.screen();
            if now != self.shown {
                self.shell.show(&now);
                self.shown = now;
            }
        }
    }

    // ---- what there is to show -----------------------------------------------------

    fn screen(&self) -> Screen {
        let passed = (unix() - self.timers.0).max(0);
        let active = self.servers.active();
        let row = |s: &Server| ServerRow {
            id: s.id.clone(),
            name: s.name.clone(),
            url: s.login.urls().first().cloned().unwrap_or_default(),
            urls: s.login.urls().to_vec(),
            label: s.label.clone(),
            login: s.login.version(),
            active: active.is_some_and(|a| a.id == s.id),
        };
        let card = |c| {
            let id = |c: &Card| self.can.get(&c.unit.id);
            screen::Card::new(c, id(c), &self.timers.1, passed, self.words)
        };
        let name = |id: &str| {
            let c = self.cards.iter().find(|c| c.unit.id == id)?;
            Some(&c.unit.name[..])
        };
        let program = |p: &Program| ProgramRow {
            what: program::summary(self.words, self.likes.fahrenheit, p),
            units: program::units(self.words, p, name),
            program: p.clone(),
        };
        Screen {
            stage: self.stage,
            welcome: self.welcome.clone(),
            code: self.code.clone(),
            server: active.map(|s| s.name.clone()).unwrap_or_default(),
            stale: !self.fresh,
            lost: self.lost.clone(),
            took: self.took.filter(|_| self.likes.latency),
            units: self.cards.iter().map(card).collect(),
            seen: self.seen.clone(),
            note: self.note.clone(),
            programs: self.programs.iter().map(program).collect(),
            saved: self.saved,
            servers: self.servers.all.iter().map(row).collect(),
            asked: self.asked.clone(),
            likes: self.likes.clone(),
        }
    }

    fn say(&mut self, text: impl Into<String>, bad: bool) {
        self.notes += 1;
        self.note = Some(Note {
            n: self.notes,
            text: text.into(),
            bad,
        });
    }

    // ---- coming and going ----------------------------------------------------------

    /// Be at the active server, from now on; or nowhere, if the app is not in
    /// front.
    fn connect(&mut self) {
        self.leave();
        if !self.unlocked || !self.looking || self.stage != Stage::Home {
            return;
        }
        let Some(s) = self.servers.active().cloned() else {
            return;
        };
        self.client = link::ready(&s.login).map(Arc::new);
        let ready = self.client.clone();
        let task = link::stay(s, ready, self.visit, self.news.clone());
        self.task = Some(tokio::spawn(task));
        self.send_waiting();
    }

    fn leave(&mut self) {
        self.visit += 1;
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.client = None;
        self.fresh = false;
    }

    /// Another server, or none: what was here is not there.
    fn go_to(&mut self, id: Option<String>) {
        self.remember(true);
        self.leave();
        self.servers.active = id;
        self.take(0, Household::default());
        self.lost = None;
        self.waiting.clear();
        self.stage = match self.servers.active() {
            Some(_) => Stage::Home,
            None => Stage::Welcome,
        };
        self.keep();
        self.connect();
    }

    /// The logins, to the phone.
    fn keep(&self) {
        let b = serde_json::to_vec(&self.servers).expect("our own types");
        self.shell.keep(&b);
    }

    fn end(&mut self) {
        self.remember(true);
        self.leave();
    }

    fn take(&mut self, at: i64, h: Household) {
        let old = std::mem::take(&mut self.cards);
        let card = |u: Unit| match old.iter().find(|c| c.unit.id == u.id) {
            // What somebody just asked for is still on its way.
            Some(o) => {
                let mut o = o.clone();
                o.heard(u);
                o
            }
            None => Card::new(u),
        };
        self.cards = h.units.into_iter().map(card).collect();
        self.can = h.abilities;
        self.programs = h.programs;
        self.timers = (at, h.timers);
    }

    /// Write down what there is, for the next start; not for every change.
    fn remember(&mut self, now: bool) {
        let t = unix();
        let Some(s) = self.servers.active() else {
            return;
        };
        if self.cards.is_empty() || self.stage != Stage::Home || (!now && t - self.noted < 5) {
            return;
        }
        let last = Last {
            server: s.id.clone(),
            name: s.name.clone(),
            at: self.timers.0,
            household: Household {
                units: self.cards.iter().map(|c| c.unit.clone()).collect(),
                abilities: self.can.clone(),
                programs: self.programs.clone(),
                timers: self.timers.1.clone(),
                addresses: vec![],
            },
            seen: self.seen.clone(),
        };
        self.noted = t;
        keep::write(&self.dir, "last.json", &last);
    }

    // ---- what the connection says --------------------------------------------------

    fn heard(&mut self, h: Heard) {
        match h {
            Heard::In(c, login) => {
                self.client = Some(c);
                if let Some(new) = login {
                    let id = self.servers.active.clone();
                    let all = &mut self.servers.all;
                    if let Some(s) = all.iter_mut().find(|s| Some(&s.id) == id.as_ref()) {
                        s.login = new;
                    }
                    self.keep();
                }
                self.send_waiting();
            }
            Heard::Event(Event::Household(h)) => {
                self.learn(&h.addresses);
                self.take(unix(), *h);
                (self.fresh, self.lost) = (true, None);
                self.remember(false);
            }
            Heard::Event(Event::Unit(u)) => {
                if let Some(c) = self.cards.iter_mut().find(|c| c.unit.id == u.id) {
                    c.heard(u);
                }
                self.remember(false);
            }
            Heard::Event(Event::Devices) => {}
            Heard::Broke(e, times) => {
                self.fresh = false;
                match e {
                    // A break of a moment is nobody's concern.
                    Error::Unreachable(_) if times < 2 => {}
                    Error::Unreachable(_) => {
                        self.lost = Some(self.words.home_offline_banner().into());
                    }
                    e => self.lost = Some(e.to_string()),
                }
            }
            Heard::Stranger => self.thrown_out(),
            Heard::Code { code, seconds, old } => {
                self.welcome.busy = false;
                self.stage = Stage::Pairing;
                self.code = Some(Code { code, seconds, old });
            }
            Heard::Paired(login) => self.paired(login),
            Heard::NotPaired(e) => self.not_paired(e),
        }
    }

    /// The server is also there without its name, at home.
    fn learn(&mut self, addresses: &[String]) {
        let id = self.servers.active.clone();
        let mut new = false;
        for s in &mut self.servers.all {
            let Login::V3 { profile, .. } = &mut s.login else {
                continue;
            };
            for a in addresses.iter().filter(|_| Some(&s.id) == id.as_ref()) {
                if !profile.urls.contains(a) {
                    // The last few are enough: home does not move often.
                    profile.urls.truncate(4);
                    profile.urls.push(a.clone());
                    new = true;
                }
            }
        }
        if new {
            self.keep();
        }
    }

    // ---- pairing -------------------------------------------------------------------

    fn pair(&mut self, url: String, key: String, label: String) {
        self.leave();
        let label = match label.trim() {
            "" => suggest(),
            l => l.to_string(),
        };
        self.welcome = Welcome {
            url: url.clone(),
            label: label.clone(),
            busy: true,
            error: None,
            ..self.welcome.clone()
        };
        self.typed = Some((url.clone(), key.trim().to_string(), label.clone()));
        let task = link::pairing(url, key.trim().into(), label, self.visit, self.news.clone());
        self.task = Some(tokio::spawn(task));
    }

    fn paired(&mut self, login: Login) {
        let Some((_, _, label)) = self.typed.take() else {
            return;
        };
        let name = keep::host(&login.urls()[0]).to_string();
        // The same server again is the same one, with another login.
        let same = |s: &Server| s.login.urls().first() == login.urls().first();
        let old = self.servers.all.iter().find(|s| same(s));
        let (id, name) = match old {
            Some(o) => (o.id.clone(), o.name.clone()),
            None => (keep::new_id(), name),
        };
        self.servers.all.retain(|s| s.id != id);
        self.servers.all.push(Server {
            id: id.clone(),
            name,
            label,
            login,
        });
        self.code = None;
        self.welcome = Welcome {
            label: suggest(),
            ..Welcome::default()
        };
        self.go_to(Some(id));
    }

    fn not_paired(&mut self, e: Error) {
        self.welcome.busy = false;
        match (&e, &mut self.code) {
            // The code ran out: that is not an error, only over.
            (Error::Refused { code, .. }, Some(c)) if code == "expired" => c.code.clear(),
            _ => {
                let text = match &e {
                    Error::Refused { status: 401, .. } => {
                        self.words.onboarding_key_rejected().to_string()
                    }
                    e => self.words.onboarding_connect_failed(e),
                };
                self.code = None;
                self.stage = Stage::Welcome;
                self.welcome.error = Some(text);
            }
        }
    }

    /// The server put this phone out, or has forgotten it. Its name and
    /// address stay, for pairing again.
    fn thrown_out(&mut self) {
        let Some(s) = self.servers.active().cloned() else {
            return;
        };
        self.servers.all.retain(|o| o.id != s.id);
        self.welcome.url = s.login.urls().first().cloned().unwrap_or_default();
        self.welcome.label = s.label;
        self.welcome.error = Some(self.words.app_stranger().into());
        self.go_to(None);
    }

    // ---- what somebody does ----------------------------------------------------------

    fn hear(&mut self, m: Msg) {
        match m {
            Msg::Unlocked(s) => self.unlock(s),
            Msg::Act(a) => self.act(a),
            Msg::Answered {
                server,
                unit,
                answer,
            } if self.is_at(&server) => self.answered(&unit, answer),
            Msg::Did { server, said, look } if self.is_at(&server) => {
                match said {
                    Ok(Some(t)) => self.say(t, false),
                    Ok(None) => {}
                    Err(t) => self.say(t, true),
                }
                if look {
                    self.look_again();
                }
            }
            Msg::Learnt(n, f) if n == self.page => f(&mut self.asked),
            Msg::Took(server, ms) if self.is_at(&server) => self.took = Some(ms),
            Msg::Saved(server) if self.is_at(&server) => self.saved += 1,
            Msg::Household(server, h) if self.is_at(&server) => self.take(unix(), h),
            _ => {}
        }
    }

    fn here(&self) -> String {
        self.servers.active.clone().unwrap_or_default()
    }

    fn is_at(&self, server: &str) -> bool {
        self.servers.active.as_deref() == Some(server)
    }

    fn unlock(&mut self, s: Secrets) {
        let old = matches!(s, Secrets::From2x(_));
        // Once: from then on they are ours.
        if let Secrets::From2x(m) = &s
            && !self.dir.join("likes.json").exists()
        {
            self.likes = Likes::from_2x(m);
            keep::write(&self.dir, "likes.json", &self.likes);
            self.seen = keep::seen_in_2x(m);
            self.speak();
        }
        let was = self.servers.active.clone();
        self.servers = Servers::read(s);
        self.unlocked = true;
        if self.servers.active != was {
            // The remembered household is another server's, or nobody's.
            self.take(0, Household::default());
        }
        self.stage = match self.servers.active() {
            Some(_) => Stage::Home,
            None => Stage::Welcome,
        };
        if old && !self.servers.all.is_empty() {
            self.keep();
        }
        self.connect();
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Look { on } => {
                if on != self.looking {
                    self.looking = on;
                    self.remember(true);
                    if self.stage == Stage::Home {
                        self.connect();
                    }
                }
            }
            Action::Again => {
                if self.stage == Stage::Home {
                    self.connect();
                }
            }
            Action::Language { wanted } => {
                self.wanted = wanted;
                self.speak();
            }
            Action::Pair { url, key, label } => self.pair(url, key, label),
            Action::PairAgain => {
                if let Some((url, key, label)) = self.typed.clone() {
                    self.pair(url, key, label);
                }
            }
            Action::RePair => {
                let Some(s) = self.servers.active() else {
                    return;
                };
                let (urls, key) = match &s.login {
                    Login::V3 { profile, .. } => (&profile.urls, &profile.api_key),
                    Login::Old { urls, api_key, .. } => (urls, api_key),
                };
                let (url, key, label) = (urls[0].clone(), key.clone(), s.label.clone());
                self.remember(true);
                self.welcome.adding = true;
                self.pair(url, key, label);
            }
            Action::Leave => {
                (self.code, self.typed) = (None, None);
                self.welcome.busy = false;
                self.welcome.adding = false;
                self.leave();
                let home = self.servers.active().is_some();
                self.stage = if home { Stage::Home } else { Stage::Welcome };
                self.connect();
            }
            Action::AddServer => {
                self.remember(true);
                self.leave();
                self.stage = Stage::Welcome;
                self.welcome = Welcome {
                    label: suggest(),
                    adding: self.servers.active().is_some(),
                    ..Welcome::default()
                };
            }
            Action::ToServer { id } => {
                let known = self.servers.all.iter().any(|s| s.id == id);
                if known && self.servers.active.as_ref() != Some(&id) {
                    self.go_to(Some(id));
                }
            }
            Action::RenameServer { id, name } => {
                let name = name.trim();
                let all = &mut self.servers.all;
                if let Some(s) = all.iter_mut().find(|s| s.id == id && !name.is_empty()) {
                    s.name = name.into();
                    self.keep();
                }
            }
            Action::ServerAt { id, urls } => {
                let s = self.servers.all.iter_mut().find(|s| s.id == id);
                let Some(s) = s else { return };
                let old = matches!(s.login, Login::Old { .. });
                let mut good: Vec<String> = Vec::new();
                for u in urls.iter().filter(|u| !u.trim().is_empty()) {
                    // To a v5 server only ever encrypted: that comes first. A
                    // 4.x one at home may not be able to.
                    let u = match u.trim().trim_end_matches('/') {
                        u if old && u.starts_with("http://") => u.to_string(),
                        u => link::addresses(u).swap_remove(0),
                    };
                    if !good.contains(&u) {
                        good.push(u);
                    }
                }
                if !good.is_empty() {
                    match &mut s.login {
                        Login::V3 { profile, .. } => profile.urls = good,
                        Login::Old { urls, .. } => *urls = good,
                    }
                    self.keep();
                    self.connect();
                }
            }
            Action::ForgetServer { id } => {
                self.servers.all.retain(|s| s.id != id);
                if self.servers.active().is_none() {
                    let _ = std::fs::remove_file(self.dir.join("last.json"));
                    let next = self.servers.all.first().map(|s| s.id.clone());
                    self.go_to(next);
                } else {
                    self.keep();
                }
            }
            Action::Control { unit, control } => self.control(unit, control),
            Action::Seen { unit } => {
                self.seen = Some(unit);
                self.remember(true);
            }
            Action::Rename { unit, name } => {
                let body = json!({"name": name.trim()});
                self.go(true, move |c, _| async move {
                    let path = format!("/api/units/{unit}");
                    c.ask::<Value>("PATCH", &path, &body).await?;
                    Ok(None)
                });
            }
            Action::Remove { unit } => self.go(true, move |c, _| async move {
                let path = format!("/api/units/{unit}");
                c.ask::<()>("DELETE", &path, &()).await?;
                Ok(None)
            }),
            Action::Timer { unit, choice } => {
                let mut w = Wish {
                    unit_ids: vec![unit],
                    ..Wish::default()
                };
                match choice {
                    Choice::Off(m) => w.minutes = Some(m),
                    Choice::On { days, at } => (w.days, w.at) = (Some(days), Some(at)),
                }
                self.go(true, move |c, l| async move {
                    let t = c.set_timer(&w).await?;
                    Ok(Some(match t.kind {
                        breeze_api::TimerKind::Sleep => {
                            l.home_switching_off_at(when::clock(&t.fires_at))
                        }
                        breeze_api::TimerKind::Start => l.home_switching_on(when::moment(l, &t)),
                    }))
                });
            }
            Action::CancelTimer { id } => {
                let starts =
                    |t: &&breeze_api::Timer| t.id == id && t.kind == breeze_api::TimerKind::Start;
                let start = self.timers.1.iter().any(|t| starts(&t));
                self.go(true, move |c, l| async move {
                    c.cancel_timer(&id).await?;
                    let said = match start {
                        true => l.home_start_cancelled(),
                        false => l.home_timer_cancelled(),
                    };
                    Ok(Some(said.into()))
                });
            }
            Action::SaveProgram { program } => {
                let (tell, server) = (self.tell.clone(), self.here());
                self.go(true, move |c, _| async move {
                    c.save(&program).await?;
                    let _ = tell.send(Msg::Saved(server));
                    Ok(None)
                });
            }
            Action::ApplyProgram { id } => {
                let p = self.programs.iter().find(|p| p.id == id);
                let name = p.map(|p| p.name.clone()).unwrap_or_default();
                self.go(true, move |c, l| async move {
                    c.apply(&id).await?;
                    Ok(Some(l.programs_applied(name)))
                });
            }
            Action::RunProgram { id, on } => {
                // It is shown at once, and if it did not work, as it was.
                let Some(p) = self.programs.iter_mut().find(|p| p.id == id) else {
                    return;
                };
                p.enabled = on;
                let p = p.clone();
                let (tell, server) = (self.tell.clone(), self.here());
                self.go(true, move |c, _| async move {
                    let done = c.save(&p).await;
                    if done.is_err()
                        && let Ok(h) = c.household().await
                    {
                        let _ = tell.send(Msg::Household(server, h));
                    }
                    done.map(|_| None)
                });
            }
            Action::DeleteProgram { id } => self.go(true, move |c, _| async move {
                c.delete_program(&id).await?;
                Ok(None)
            }),
            Action::Scan => {
                self.asked.scan = Some(Scan {
                    busy: true,
                    ..Scan::default()
                });
                self.ask(|c, _, a| asks::scan(c, a));
            }
            Action::AddUnit {
                ip,
                name,
                token,
                key,
                account,
                password,
            } => {
                self.asked.scan.get_or_insert_default().adding = true;
                let some = |s: String| Some(s.trim().to_string()).filter(|s| !s.is_empty());
                let mut body = json!({"ip": ip.trim(), "name": some(name), "token": some(token), "key": some(key)});
                // An older server need not hear of what it does not know.
                if let Some(account) = some(account) {
                    body["midea_account"] = json!(account);
                    body["midea_password"] = json!(password);
                }
                let (tell, server) = (self.tell.clone(), self.here());
                let a = self.answer();
                self.go(true, move |c, l| async move {
                    let r = c.ask::<Value>("POST", "/api/units", &body).await;
                    a.set(|x| x.scan.get_or_insert_default().adding = false);
                    let v = r?;
                    let _ = tell.send(Msg::Saved(server));
                    Ok(Some(l.home_added(v["name"].as_str().unwrap_or_default())))
                });
            }
            Action::Devices => {
                self.asked.devices.get_or_insert_default().busy = true;
                self.ask(asks::devices);
            }
            Action::LetIn { code } => {
                let (tell, server, a) = (self.tell.clone(), self.here(), self.answer());
                self.go(false, move |c, l| async move {
                    let body = json!({"code": code.trim().to_uppercase()});
                    let path = "/api/auth/enroll/approve";
                    let r = c.with_key(c.api_key(), "POST", path, body).await;
                    asks::devices(c, l, a).await;
                    match r {
                        Ok(v) => {
                            let _ = tell.send(Msg::Saved(server));
                            let name = v["label"].as_str().unwrap_or_default();
                            Ok(Some(l.app_let_in_done(name)))
                        }
                        Err(Error::Refused {
                            status: 404, code, ..
                        }) => Err(Error::Refused {
                            status: 404,
                            code,
                            text: l.app_let_in_wrong().into(),
                        }),
                        Err(e) => Err(e),
                    }
                });
            }
            Action::PutOut { id } => {
                let a = self.answer();
                self.go(false, move |c, l| async move {
                    let path = format!("/api/auth/devices/{id}");
                    let r = c.with_key(c.api_key(), "DELETE", &path, Value::Null).await;
                    asks::devices(c, l, a).await;
                    r.map(|_| None)
                });
            }
            Action::Report => {
                self.asked.report = Some(Report {
                    busy: true,
                    ..self.asked.report.take().unwrap_or_default()
                });
                self.ask(asks::report);
            }
            Action::Check => {
                self.asked.checks = Some(Checks {
                    busy: true,
                    all: vec![],
                });
                let login = self.servers.active().map_or(0, |s| s.login.version());
                self.ask(move |c, l, a| asks::checks(c, l, login, a));
            }
            Action::Done => {
                self.asked = Asked::default();
                self.page += 1;
            }
            Action::Likes { likes } => {
                self.likes = likes;
                keep::write(&self.dir, "likes.json", &self.likes);
                self.speak();
            }
        }
    }

    /// The language chosen for the app, or else the phone's.
    fn speak(&mut self) {
        let own = self.likes.language.iter();
        let all: Vec<String> = own.chain(&self.wanted).cloned().collect();
        self.words = words(&all);
    }

    fn measure(&mut self) {
        let Some(c) = self.client.clone().filter(|_| self.fresh) else {
            self.took = None;
            return;
        };
        let (tell, server) = (self.tell.clone(), self.here());
        tokio::spawn(async move {
            let t = std::time::Instant::now();
            if c.get::<Value>("/api/version").await.is_ok() {
                let _ = tell.send(Msg::Took(server, t.elapsed().as_millis() as u64));
            }
        });
    }

    fn answer(&self) -> Answer {
        Answer {
            tell: self.tell.clone(),
            n: self.page,
        }
    }

    /// Something a page wants to know.
    fn ask<F>(&mut self, f: impl FnOnce(Arc<Client>, Language, Answer) -> F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        match self.client.clone() {
            Some(c) => {
                tokio::spawn(f(c, self.words, self.answer()));
            }
            None => {
                let text = self.words.home_offline_banner();
                self.asked = Asked::default();
                self.say(text, true);
            }
        }
    }

    /// Ask the server for something, and say what came of it.
    fn go<F>(&mut self, look: bool, f: impl FnOnce(Arc<Client>, Language) -> F)
    where
        F: Future<Output = breeze_client::Result<Option<String>>> + Send + 'static,
    {
        let Some(c) = self.client.clone() else {
            let text = self.words.home_offline_banner();
            return self.say(text, true);
        };
        // A v5 server says by itself what there is then.
        let look = look && c.is_old();
        let (doing, tell, server) = (f(c, self.words), self.tell.clone(), self.here());
        tokio::spawn(async move {
            let said = doing.await.map_err(|e| e.to_string());
            let _ = tell.send(Msg::Did { server, said, look });
        });
    }

    fn look_again(&mut self) {
        let Some(c) = self.client.clone() else { return };
        let (tell, server) = (self.tell.clone(), self.here());
        tokio::spawn(async move {
            if let Ok(h) = c.household().await {
                let _ = tell.send(Msg::Household(server, h));
            }
        });
    }

    fn control(&mut self, unit: String, mut wish: Control) {
        if self.likes.beep {
            wish.beep = Some(true);
        }
        // Whoever goes on has read what was said, and may need the place.
        self.note = None;
        let card = self.cards.iter_mut().find(|c| c.unit.id == unit);
        if let Some(next) = card.and_then(|c| c.ask(&wish)) {
            self.send(unit, next);
        }
    }

    fn send(&mut self, unit: String, wish: Control) {
        let Some(c) = self.client.clone() else {
            // The app has only just been opened. It will be sent.
            self.waiting.push((unit, wish));
            return;
        };
        let (tell, server) = (self.tell.clone(), self.here());
        tokio::spawn(async move {
            let answer = c.control(&unit, &wish).await.map_err(|e| e.to_string());
            let _ = tell.send(Msg::Answered {
                server,
                unit,
                answer,
            });
        });
    }

    fn send_waiting(&mut self) {
        if self.client.is_some() {
            for (unit, wish) in std::mem::take(&mut self.waiting) {
                self.send(unit, wish);
            }
        }
    }

    fn answered(&mut self, unit: &str, answer: Result<Unit, String>) {
        let Some(c) = self.cards.iter_mut().find(|c| c.unit.id == unit) else {
            return;
        };
        let next = c.answered(answer);
        let refused = match (&c.failed, c.state()) {
            (Some(f), _) => Some(f.clone()),
            (None, Some(s)) if !c.refused.is_empty() => Some(refusal(self.words, &s, &c.refused)),
            _ => None,
        };
        if let Some(text) = refused {
            self.say(text, true);
        }
        if let Some(next) = next {
            self.send(unit.to_string(), next);
        }
    }
}
