//! Which provider, model and effort works next. Try 1: the coder, medium. Try 2: the same, as high as it goes. Try 3:
//! the best coder, high. Nothing is above that.

use agent_base::models::latest;
use agent_base::provider::{Provider, ALL};
use serde_json::{json, Value};

use super::book::called;
use crate::repo::{now, Fields};
use crate::{slim, usage, who, Caller};

pub(super) struct Pick {
    pub app: Provider,
    model: String,
    effort: &'static str,
}

/// What each provider has left. It asks them only when nothing is known.
fn numbers(caller: &Caller) -> Value {
    let known = usage::known(caller);
    if known.as_object().is_some_and(|known| known.values().any(|each| !each.is("off"))) { known } else { usage::left(caller) }
}

/// Whether the pick needs no provider to be asked first, which takes seconds.
pub(super) fn knows(caller: &Caller) -> bool {
    usage::known(caller).as_object().is_some_and(|known| known.values().any(|each| !each.is("off")))
}

fn has_room(caller: &Caller, known: &Value, app: Provider) -> bool {
    let others: Vec<&str> = ALL.into_iter().filter(|each| *each != app).map(Provider::name).collect();
    !usage::best(caller, known, &others).is_empty()
}

fn pick(caller: &Caller, app: Provider, family: &str, effort: &'static str) -> Pick {
    let model = latest(&caller.home(), &usage::codex_home(caller), family, "").unwrap_or_else(|| family.into());
    Pick { app, model, effort }
}

pub(super) fn worker(caller: &Caller, task: &Value) -> Pick {
    let known = numbers(caller);
    let fails = task.int("fails");
    let same = Provider::named(task.str("app")).filter(|app| fails == 1 && has_room(caller, &known, *app));
    let app = same.or_else(|| Provider::named(&usage::best(caller, &known, &[]))).unwrap_or_else(|| who::mine(caller));
    let (middle, _, best) = app.sizes();
    match fails {
        0 => pick(caller, app, middle, "medium"),
        1 => pick(caller, app, middle, "xhigh"),
        _ => pick(caller, app, best, "high"),
    }
}

/// The best one of another provider, where one has room.
pub(super) fn reviewer(caller: &Caller, task: &Value) -> Option<Pick> {
    let app = Provider::named(&usage::best(caller, &numbers(caller), &[task.str("app")]))?;
    Some(pick(caller, app, app.sizes().2, "medium"))
}

impl Pick {
    /// How to start it. In T3 Code that is the whole call, so that nothing has to be looked up or made up for it.
    pub fn start(&self, caller: &Caller, task: &Value, role: &str, message: &str) -> String {
        let who = format!("{}, model {}, effort {}", self.app.name(), self.model, self.effort);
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
