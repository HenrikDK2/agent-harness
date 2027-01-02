//! Which provider, model and effort works next. Try 1: the coder, medium. Try 2: the same, as high as it goes. Try 3:
//! the best coder, high. Nothing is above that. What one app lends of the others' models goes before all else, as long as
//! anything of it is left.

use agent_base::models::{latest, lent};
use agent_base::provider::{Provider, ALL, LENDER, LENT};
use serde_json::{json, Value};

use super::book::called;
use crate::repo::{now, Fields};
use crate::{slim, usage, who, Caller};

pub(super) struct Pick {
    pub app: Provider,
    pub model: String,
    pub effort: &'static str,
}

/// What each provider has left. It asks them only when by what is known nobody has room.
fn numbers(caller: &Caller) -> Value {
    let known = usage::known(caller);
    if usage::room(caller, &known) { known } else { usage::left(caller) }
}

/// Where no provider has anything left: who has first, and when. Nobody is started then, and nothing skips its review.
pub(super) fn dry(caller: &Caller) -> Option<(String, Option<i64>)> {
    usage::empty(caller, &numbers(caller))
}

/// Whether the pick needs no provider to be asked first, which takes seconds.
pub(super) fn knows(caller: &Caller) -> bool {
    usage::room(caller, &usage::known(caller))
}

fn has_room(caller: &Caller, known: &Value, app: Provider) -> bool {
    let others: Vec<&str> = ALL.into_iter().filter(|each| *each != app).map(Provider::name).collect();
    !usage::best(caller, known, &others).is_empty()
}

fn pick(caller: &Caller, app: Provider, family: &str, effort: &'static str) -> Pick {
    let model = latest(&caller.home(), &usage::codex_home(caller), family, "").unwrap_or_else(|| family.into());
    Pick { app, model, effort }
}

/// A model that one app lends of another maker, but not of this one. `size` says which of the maker's `sizes`.
fn borrow(caller: &Caller, known: &Value, size: fn(Provider) -> &'static str, effort: &'static str, but: Option<Provider>) -> Option<Pick> {
    if !usage::lends(caller, known) {
        return None;
    }
    let model = ALL.into_iter().filter(|maker| *maker != LENDER && Some(*maker) != but).find_map(|maker| lent(&caller.home(), size(maker)))?;
    Some(Pick { app: LENDER, model, effort })
}

pub(super) fn worker(caller: &Caller, task: &Value) -> Pick {
    let known = numbers(caller);
    let fails = task.int("fails");
    // It lends none at more than `high`.
    let lent = match fails {
        0 => borrow(caller, &known, |maker| maker.sizes().0, "medium", None),
        1 => borrow(caller, &known, |maker| maker.sizes().0, "high", None),
        _ => borrow(caller, &known, |maker| maker.sizes().2, "high", None),
    };
    if let Some(lent) = lent {
        return lent;
    }
    let same = Provider::named(task.str("app")).filter(|app| fails == 1 && has_room(caller, &known, *app));
    let app = same.or_else(|| Provider::named(&usage::best(caller, &known, &[]))).or_else(|| usage::unknown(caller, &known, None)).unwrap_or_else(|| who::mine(caller));
    let (middle, _, best) = app.sizes();
    match fails {
        0 => pick(caller, app, middle, "medium"),
        1 => pick(caller, app, middle, "xhigh"),
        _ => pick(caller, app, best, "high"),
    }
}

/// Whose model made the last try.
fn maker(task: &Value) -> Option<Provider> {
    task.list("tries").last().and_then(|one| Provider::of_model(one.str("model"))).or_else(|| Provider::named(task.str("app")))
}

/// The best one of another maker, where one has room. Else a lent one of the same, which is better than nobody.
pub(super) fn reviewer(caller: &Caller, task: &Value) -> Option<Pick> {
    let (known, maker) = (numbers(caller), maker(task));
    let best = |but| borrow(caller, &known, |maker| maker.sizes().2, "medium", but);
    best(maker)
        .or_else(|| {
            let app = Provider::named(&usage::best(caller, &known, &[maker.map_or("", Provider::name)])).or_else(|| usage::unknown(caller, &known, maker))?;
            Some(pick(caller, app, app.sizes().2, "medium"))
        })
        .or_else(|| best(None))
}

/// Whether an app runs a model of another maker.
pub(super) fn is_lent(app: Provider, model: &str) -> bool {
    Provider::of_model(model).is_some_and(|maker| maker != app)
}

impl Pick {
    /// As it is kept with the bundle until its worker or reviewer begins.
    pub fn named(&self, role: &str) -> Value {
        json!({"role": role, "app": self.app.name(), "model": self.model, "effort": self.effort, "at": now()})
    }

    /// How to start it. In T3 Code that is the whole call, so that nothing has to be looked up or made up for it.
    pub fn start(&self, caller: &Caller, task: &Value, role: &str, message: &str) -> String {
        let name = if is_lent(self.app, &self.model) { LENT } else { self.app.name() };
        let who = format!("{name}, model {}, effort {}", self.model, self.effort);
        if !slim::in_t3(caller) {
            let highest = if self.effort == "xhigh" { " (or its highest)" } else { "" };
            return format!("{who}{highest}. Its message, and nothing more:\n     {message}");
        }
        let entry = slim::on(caller, self.app).unwrap_or(self.app.instance());
        let call = json!({
            "task": message,
            "title": format!("Bundle {}", called(task)),
            "role": role,
            "clientRequestId": format!("{}-{}-{role}-{}", task.int("at"), task.id(), now()),
            "target": {"providerInstanceId": entry, "model": self.model, "options": {self.app.t3_effort(): self.effort}},
        });
        format!("{who}, delegate_task on {entry}:\n     {call}")
    }
}
