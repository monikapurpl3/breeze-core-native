//! The household, as this page knows it, kept up to date by the server.

use std::collections::HashMap;
use std::rc::Rc;

use breeze_api::{Abilities, Control, Program, State, Timer};
use breeze_client::{Card, Client, Event};
use breeze_words::Language;
use dioxus::core::spawn_forever;
use dioxus::prelude::*;

use crate::browser::{self, Likes};

/// Whether this browser may come in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Door {
    Looking,
    /// Not paired; and whether it was, until the server said no.
    Outside {
        thrown_out: bool,
    },
    Inside,
}

/// Everything there is to show. Copies are the same household.
#[derive(Clone, Copy)]
pub struct House {
    pub door: Signal<Door>,
    /// Why the server cannot be reached, while it cannot.
    pub lost: Signal<Option<String>>,
    pub cards: Signal<Vec<Card>>,
    /// What each unit can do, once it is known.
    pub can: Signal<HashMap<String, Abilities>>,
    pub programs: Signal<Vec<Program>>,
    /// And when they were asked for: they count down from there.
    pub timers: Signal<(i64, Vec<Timer>)>,
    /// Counts up when the server's list of devices changes.
    pub devices: Signal<u32>,
    /// Something to tell, once, and its number.
    pub note: Signal<(u32, Option<String>)>,
    pub likes: Signal<Likes>,
    client: Signal<Option<Rc<Client>>>,
    /// Which visit this is: what an earlier one began must stop.
    visit: Signal<u32>,
}

impl House {
    /// To be called once, by the page itself.
    pub fn new() -> House {
        House {
            door: Signal::new(Door::Looking),
            lost: Signal::new(None),
            cards: Signal::new(Vec::new()),
            can: Signal::new(HashMap::new()),
            programs: Signal::new(Vec::new()),
            timers: Signal::new((0, Vec::new())),
            devices: Signal::new(0),
            note: Signal::new((0, None)),
            likes: Signal::new(Likes::load()),
            client: Signal::new(None),
            visit: Signal::new(0),
        }
    }

    pub fn words(self) -> Language {
        self.likes.read().language()
    }

    pub fn degrees(self, celsius: f64) -> String {
        self.likes.read().degrees(celsius)
    }

    /// Say something at the bottom of the page, for a while.
    pub fn say(mut self, text: impl Into<String>) {
        let n = self.note.peek().0 + 1;
        self.note.set((n, Some(text.into())));
        spawn_forever(async move {
            breeze_client::sleep(6_000).await;
            if self.note.peek().0 == n {
                self.note.set((n, None));
            }
        });
    }

    pub fn client(self) -> Option<Rc<Client>> {
        self.client.peek().clone()
    }

    /// Do something with the client, and say so if it does not work.
    pub fn go<F: Future<Output = breeze_client::Result<()>> + 'static>(
        self,
        f: impl FnOnce(Rc<Client>) -> F,
    ) {
        let Some(c) = self.client() else { return };
        let doing = f(c);
        spawn_forever(async move {
            if let Err(e) = doing.await {
                self.say(e.to_string());
            }
        });
    }

    // ---- coming and going ----------------------------------------------------------

    pub async fn look(mut self) {
        match browser::login().await {
            Some((c, moved)) => {
                if moved {
                    self.say(self.words().web_moved_over());
                }
                self.enter(c);
            }
            None => self.door.set(Door::Outside { thrown_out: false }),
        }
    }

    pub fn enter(mut self, c: Client) {
        let n = *self.visit.peek() + 1;
        self.visit.set(n);
        let c = Rc::new(c);
        self.client.set(Some(c.clone()));
        self.door.set(Door::Inside);
        spawn_forever(async move { self.stay(c, n).await });
    }

    pub fn leave(mut self, thrown_out: bool) {
        *self.visit.write() += 1;
        browser::forget_login();
        self.client.set(None);
        self.cards.set(Vec::new());
        self.door.set(Door::Outside { thrown_out });
    }

    /// Listen for as long as this visit lasts, again after every break.
    async fn stay(mut self, c: Rc<Client>, visit: u32) {
        let mut wait = 500;
        while *self.visit.peek() == visit {
            let why = match self.listen(&c, visit, &mut wait).await {
                Ok(()) => return,
                Err(e) if e.is_stranger() => return self.leave(true),
                Err(e) => e,
            };
            // A break of a moment is nobody's concern.
            if wait > 500 {
                self.lost.set(Some(why.to_string()));
            }
            breeze_client::sleep(wait).await;
            wait = (wait * 2).min(8_000);
        }
    }

    async fn listen(
        mut self,
        c: &Rc<Client>,
        visit: u32,
        wait: &mut u64,
    ) -> breeze_client::Result<()> {
        let units = c.units().await?;
        let old = std::mem::take(&mut *self.cards.write());
        let card = |u: breeze_api::Unit| match old.iter().find(|c| c.unit.id == u.id) {
            // What somebody just asked for is still on its way.
            Some(o) => {
                let mut o = o.clone();
                o.heard(u);
                o
            }
            None => Card::new(u),
        };
        self.cards.set(units.into_iter().map(card).collect());
        self.programs.set(c.programs().await?);
        self.ask_timers(c).await?;
        let mut live = c.listen().await?;
        self.lost.set(None);
        *wait = 500;
        for id in self.cards.peek().iter().map(|c| c.unit.id.clone()) {
            self.ask_abilities(c.clone(), id);
        }
        loop {
            let event = live.next().await?;
            if *self.visit.peek() != visit {
                return Ok(());
            }
            match event {
                Event::Unit(u) => {
                    let mut cards = self.cards.write();
                    if let Some(c) = cards.iter_mut().find(|c| c.unit.id == u.id) {
                        c.heard(u);
                    }
                }
                Event::Changed(what) => match &what[..] {
                    "programs" => self.programs.set(c.programs().await?),
                    "timers" => self.ask_timers(c).await?,
                    "devices" => *self.devices.write() += 1,
                    // Another one, another name: begin again.
                    _ => return Box::pin(self.listen(c, visit, wait)).await,
                },
            }
        }
    }

    async fn ask_timers(mut self, c: &Client) -> breeze_client::Result<()> {
        let t = c.timers().await?;
        self.timers.set((browser::now(), t));
        Ok(())
    }

    fn ask_abilities(mut self, c: Rc<Client>, id: String) {
        if self.can.peek().contains_key(&id) {
            return;
        }
        spawn_forever(async move {
            // One that is gone cannot say. It is asked again next time.
            if let Ok(a) = c.abilities(&id).await {
                self.can.write().insert(id, a);
            }
        });
    }

    // ---- units ----------------------------------------------------------------------

    fn with<T>(mut self, id: &str, f: impl FnOnce(&mut Card) -> T) -> Option<T> {
        self.cards
            .write()
            .iter_mut()
            .find(|c| c.unit.id == id)
            .map(f)
    }

    pub fn control(self, id: &str, mut wish: Control) {
        let Some(c) = self.client() else { return };
        if self.likes.peek().beep {
            wish.beep = Some(true);
        }
        let id = id.to_string();
        let mut next = self.with(&id, |card| card.ask(&wish)).flatten();
        spawn_forever(async move {
            while let Some(wish) = next {
                let r = c.control(&id, &wish).await.map_err(|e| e.to_string());
                next = self.with(&id, |card| card.answered(r)).flatten();
            }
        });
    }
}

/// Why a unit did not do what it was asked, as far as that is known.
pub fn refusal(l: Language, s: &State, fields: &[String]) -> String {
    let names: Vec<&str> = fields
        .iter()
        .map(|f| match &f[..] {
            "swing_mode" => l.control_name_swing(),
            "eco" => l.control_name_eco(),
            "turbo" => l.control_name_turbo(),
            "fan_speed" => l.control_name_fan_speed(),
            "target_temperature" => l.control_name_temperature(),
            "operational_mode" => l.control_name_mode(),
            "power_state" => l.control_name_power(),
            _ => l.control_name_change(),
        })
        .collect();
    let what = match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => {
            let mut list = rest[0].to_string();
            for r in &rest[1..] {
                list = l.control_names_list(r, list);
            }
            l.control_names_and(last, list)
        }
        _ => names.first().copied().unwrap_or_default().to_string(),
    };
    let heating = s.operational_mode == breeze_api::Mode::Heat;
    let mut reasons: Vec<&str> = Vec::new();
    for f in fields {
        let r = match (&f[..], heating) {
            ("swing_mode", _) if !s.power_state => l.control_reason_swing_off(),
            ("swing_mode", true) => l.control_reason_swing_heating(),
            ("swing_mode", false) => l.control_reason_swing_wait(),
            ("eco", true) => l.control_reason_eco_heating(),
            ("eco", false) => l.control_reason_eco_modes(),
            ("turbo", _) => l.control_reason_turbo_modes(),
            _ => l.control_reason_other(),
        };
        if !reasons.contains(&r) {
            reasons.push(r);
        }
    }
    l.control_not_applied(reasons.join(" "), what)
}
