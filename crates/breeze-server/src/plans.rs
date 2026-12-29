//! The routes to programs and timers.

use std::rc::Rc;

use breeze_api::{Kind, Program, TimerKind};
use serde_json::Value;

use crate::api::{App, Out, Request, Topic, answer, detail, empty, unwritten};
use crate::clock::{self, Now};
use crate::timers::Timer;
use crate::units;

/// More than a household can keep track of, and an end to a program that
/// keeps adding them.
const MOST: usize = 256;

fn new_id() -> String {
    let mut b = [0u8; 6];
    getrandom::fill(&mut b).expect("the system's random source");
    breeze_login::hex(&b)
}

impl App {
    pub fn program(&self, id: &str) -> Result<Program, crate::api::Reply> {
        let found = self.programs.borrow().iter().find(|p| p.id == id).cloned();
        found.ok_or_else(|| detail(404, format!("no program '{id}'")))
    }

    fn sent(&self, r: &Request, id: String) -> Result<Program, crate::api::Reply> {
        let p: Program = r.json()?;
        Program { id, ..p }.checked().map_err(|e| detail(422, e))
    }

    pub fn new_program(&self, r: &Request) -> Out {
        let p = self.sent(r, new_id())?;
        let mut all = self.programs.borrow_mut();
        if all.len() >= MOST {
            return Err(detail(422, format!("there are {MOST} programs already")));
        }
        all.change(|all| all.push(p.clone())).map_err(unwritten)?;
        drop(all);
        self.tell(Topic::Programs);
        Ok(answer(201, &p))
    }

    pub fn change_program(&self, r: &Request, id: &str) -> Out {
        let p = self.sent(r, self.program(id)?.id)?;
        self.programs
            .borrow_mut()
            .change(|all| {
                all.iter_mut()
                    .filter(|o| o.id == id)
                    .for_each(|o| *o = p.clone())
            })
            .map_err(unwritten)?;
        self.record.borrow_mut().forget(id);
        self.tell(Topic::Programs);
        Ok(answer(200, &p))
    }

    pub fn delete_program(&self, id: &str) -> Out {
        self.program(id)?;
        self.programs
            .borrow_mut()
            .change(|all| all.retain(|p| p.id != id))
            .map_err(unwritten)?;
        self.record.borrow_mut().forget(id);
        self.tell(Topic::Programs);
        Ok(empty())
    }

    /// Do it now: a favourite as it is, a curve where it stands. Somebody
    /// pressed a button, so a unit that did not do it is said, not passed
    /// over.
    pub async fn apply_program(self: &Rc<Self>, id: &str) -> Out {
        let p = self.program(id)?;
        let control = match (p.kind, p.favourite, &p.curve) {
            (Kind::Favourite, Some(f), _) => f,
            (Kind::Favourite, None, _) => return Err(detail(400, "favourite has no settings")),
            (Kind::Curve, _, Some(c)) => {
                c.control(c.at(Now::read().wall.div_euclid(60).rem_euclid(1440)))
            }
            (Kind::Curve, _, None) => return Err(detail(400, "curve has no points")),
            (Kind::Schedule, ..) => {
                return Err(detail(
                    400,
                    "schedule programs fire automatically; nothing to apply",
                ));
            }
        };
        let change = units::change(&control).map_err(|e| detail(422, e))?;
        // All at once: three units take as long as one.
        let units = self.house.borrow().meant(&p.unit_ids);
        let asked: Vec<_> = units
            .into_iter()
            .map(|(unit, live)| {
                let control = control.clone();
                tokio::task::spawn_local(async move {
                    let failed = |why| format!("{}: {why}", unit.name);
                    let live = live.ok_or_else(|| failed(units::NO_KEY))?;
                    let done = live.change(change).await;
                    let done = done.map_err(|t| failed(units::failed(t)))?;
                    let view = units::outcome(&control, &unit, &done);
                    Ok(serde_json::to_value(view).expect("our own types"))
                })
            })
            .collect();
        let mut results: Vec<Result<Value, String>> = Vec::new();
        for a in asked {
            results.push(a.await.unwrap_or_else(|_| Err("the server failed".into())));
        }
        let (good, bad): (Vec<_>, Vec<_>) = results.into_iter().partition(Result::is_ok);
        if !bad.is_empty() {
            let why: Vec<_> = bad.into_iter().filter_map(Result::err).collect();
            return Err(detail(503, why.join("; ")));
        }
        Ok(answer(200, &good.into_iter().flatten().collect::<Vec<_>>()))
    }

    /// Only the ones that switch off, unless the client says it knows the
    /// others: one that does not would show "off in 53 hours" for a start.
    pub fn list_timers(&self, r: &Request) -> Out {
        let query = r.path.split_once('?').map_or("", |(_, q)| q);
        let kind = form_urlencoded::parse(query.as_bytes()).find(|(k, _)| k == "kind");
        let kinds: &[TimerKind] = match kind.as_ref().map(|(_, v)| &**v) {
            None | Some("sleep") => &[TimerKind::Sleep],
            Some("start") => &[TimerKind::Start],
            Some("all") => &[TimerKind::Sleep, TimerKind::Start],
            Some(k) => {
                return Err(detail(
                    422,
                    format!("kind must be sleep, start or all, not {k:?}"),
                ));
            }
        };
        let now = clock::unix();
        let timers = self.timers.borrow();
        let shown = timers.iter().filter(|t| kinds.contains(&t.kind));
        Ok(answer(200, &shown.map(|t| t.view(now)).collect::<Vec<_>>()))
    }

    pub fn new_timer(&self, r: &Request) -> Out {
        let now = Now::read();
        let t = Timer::new(r.json()?, new_id(), now).map_err(|e| detail(422, e))?;
        // One that covers nothing would be worse than an error.
        let house = self.house.borrow();
        let unknown: Vec<&str> = (t.unit_ids.iter().map(|u| &**u))
            .filter(|u| house.find(u).is_none())
            .collect();
        if !unknown.is_empty() {
            return Err(detail(
                404,
                format!("unknown unit(s): {}", unknown.join(", ")),
            ));
        }
        self.timers
            .borrow_mut()
            .change(|all| {
                all.retain(|old| !t.replaces(old));
                all.push(t.clone());
            })
            .map_err(unwritten)?;
        self.tell(Topic::Timers);
        Ok(answer(201, &t.view(now.unix)))
    }

    pub fn cancel_timer(&self, id: &str) -> Out {
        if !self.timers.borrow().iter().any(|t| t.id == id) {
            return Err(detail(404, "no such timer"));
        }
        self.timers
            .borrow_mut()
            .change(|all| all.retain(|t| t.id != id))
            .map_err(unwritten)?;
        self.tell(Topic::Timers);
        Ok(empty())
    }
}
