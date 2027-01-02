//! Which provider, model and effort works next. Try 1: the coder, medium. Try 2: the same, as high as it goes. Try 3:
//! the best coder, high. Nothing is above that.

use agent_base::models::latest;
use agent_base::provider::{Provider, ALL};
use serde_json::Value;

use crate::repo::Fields;
use crate::{climb, slim, usage, Caller};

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
    let app = same.or_else(|| Provider::named(&usage::best(caller, &known, &[]))).unwrap_or_else(|| climb::mine(caller));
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
    pub fn said(&self, caller: &Caller) -> String {
        let effort = if self.effort == "xhigh" { "xhigh (or its highest)" } else { self.effort };
        let entry = slim::on(caller, self.app).filter(|_| !caller.var("T3CODE_THREAD_ID").is_empty());
        let entry = entry.map(|entry| format!(", delegate_task on {entry}")).unwrap_or_default();
        format!("{}, model {}, effort {effort}{entry}", self.app.name(), self.model)
    }
}
