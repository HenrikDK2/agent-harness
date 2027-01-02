//! No agent picks a strongest model: a start on one, by name or taken over from its parent, is put on the middle one.
//! It stays where the user named it in their last message, for a review of another provider's work, and where
//! `agent task` printed the start after failures. One the user wants never used stays nowhere. The session's file is read only when one of the strongest is asked for.

use super::home;
use crate::json::{self, Value};
use agent_base::models::{dearest, dearest_family, latest, never};
use agent_base::provider::{Provider, SCOUT};
use memchr::memmem;
use std::path::{Path, PathBuf};

pub(super) const TOOLS: [&str; 4] = ["delegate_task", "t3_thread_launch", "create_threads", "t3_thread_configure"];

pub(super) enum Verdict {
    /// The input as it is to run.
    Swap(Value),
    Deny(String),
}

fn text<'a>(from: &'a Value, name: &str) -> Option<&'a str> {
    from.get(name).and_then(Value::str).and_then(|text| std::str::from_utf8(text).ok()).filter(|text| !text.is_empty())
}

struct Call<'a> {
    given: &'a Value,
    app: Provider,
    session: std::cell::OnceCell<Vec<u8>>,
}

impl Call<'_> {
    /// The lines of this session's file, the last one first. A subagent of Claude has a file of its own.
    fn lines(&self, own: bool) -> Vec<u8> {
        let Some(file) = text(self.given, "transcript_path") else { return Vec::new() };
        let agent = text(self.given, "agent_id").filter(|id| own && self.app == Provider::Claude && !id.contains('/'));
        match (agent, file.strip_suffix(".jsonl")) {
            (Some(id), Some(base)) => std::fs::read(format!("{base}/subagents/agent-{id}.jsonl")).unwrap_or_default(),
            _ => std::fs::read(file).unwrap_or_default(),
        }
    }

    fn session(&self) -> &[u8] {
        self.session.get_or_init(|| self.lines(false))
    }

    /// The model this agent runs on, "" where nobody can know.
    fn parent(&self) -> String {
        if let Some(model) = text(self.given, "model_name") {
            return model.into();
        }
        let (mark, at) = match self.app {
            Provider::Codex => (r#""type":"turn_context""#, "payload"),
            Provider::Claude => (r#""type":"assistant""#, "message"),
            // Its hook is told the model, and nothing known of its files names one.
            Provider::Google => return String::new(),
        };
        let own = (self.app == Provider::Claude && self.given.get("agent_id").is_some()).then(|| self.lines(true));
        let lines = own.as_deref().unwrap_or_else(|| self.session());
        for line in lines.rsplit(|&c| c == b'\n').filter(|line| memmem::find(line, mark.as_bytes()).is_some()) {
            let Some(said) = json::parse(line) else { continue };
            if own.is_none() && said.get("isSidechain").is_some_and(Value::truthy) {
                continue;
            }
            if let Some(model) = said.get(at).and_then(|held| text(held, "model")).filter(|model| !model.starts_with('<')) {
                return model.into();
            }
        }
        String::new()
    }

    /// Whether the last message that is the user's own words names this model. What a tool, another agent or the app
    /// itself says is not the user's, and a later turn of those ends the user's yes.
    fn named(&self, model: &str) -> bool {
        dearest_family(model).is_some_and(|family| self.named_as(family))
    }

    /// The same for the word that people use for a model.
    fn named_as(&self, family: &str) -> bool {
        if never(family) {
            return false;
        }
        // Google's app hands the hook the user's last words themselves.
        if self.app == Provider::Google {
            return text(self.given, "last_words").is_some_and(|words| !relayed(words) && yes(&unpasted(&words.to_lowercase()), family));
        }
        let lines = self.session();
        let head = &lines[..memchr::memchr(b'\n', lines).unwrap_or(lines.len())];
        // Codex's helpers and runs from a script hear only agents.
        if self.app == Provider::Codex && [r#""thread_source":"subagent""#, r#""originator":"codex_exec""#].iter().any(|mark| memmem::find(head, mark.as_bytes()).is_some()) {
            return false;
        }
        for line in lines.rsplit(|&c| c == b'\n') {
            if memmem::find(line, br#""role":"user""#).is_none() && memmem::find(line, b"\"queued_command\"").is_none() {
                continue;
            }
            let Some(said) = json::parse(line) else { continue };
            let turn = match self.app {
                Provider::Codex => codex_turn(&said),
                Provider::Claude => claude_turn(&said),
                Provider::Google => return false,
            };
            if let Some(words) = turn {
                return words.is_some_and(|words| yes(&unpasted(&words.to_lowercase()), family));
            }
        }
        false
    }

    /// Whether this message is a start that `agent task` printed for a task that has earned the strongest, or for a review,
    /// which is always the strongest's.
    fn printed(&self, message: &str) -> bool {
        // Codex can seal the message, one long word: then any such task of the project will do.
        let sealed = message.len() >= 100 && !message.contains(char::is_whitespace);
        let found = |word: &str| message.find(word).filter(|&at| message[..at].ends_with("agent ") || message[..at].ends_with("agent' "));
        let (start, review) = (found("task start "), found("task review "));
        let at = start.or(review);
        let key: Option<i64> = at.and_then(|at| message[at + if start.is_some() { 11 } else { 12 }..].split(|c: char| !c.is_ascii_digit()).next()?.parse().ok());
        if key.is_none() && !sealed {
            return false;
        }
        let folder = at
            .and_then(|at| message[..at].rsplit_once("cd ")?.1.split_once(" && "))
            .map(|(folder, _)| PathBuf::from(folder.trim_matches(['\'', '"'])))
            .or_else(|| text(self.given, "cwd").map(PathBuf::from));
        let Some(list) = folder.as_deref().and_then(|folder| folder.ancestors().find_map(|each| std::fs::read(each.join(".git/agent/tasks.json")).ok())) else { return false };
        let Some(Value::Arr(tasks)) = json::parse(&list).and_then(|book| book.get("tasks").cloned()) else { return false };
        tasks.iter().any(|task| {
            let this = key.is_none_or(|key| task.get("id").is_some_and(|id| id.same(&Value::Int(key.to_string().into()))));
            let state = text(task, "state");
            let begins = start.is_some() || sealed;
            this && (begins && task.get("dearest").is_some_and(Value::truthy) && !matches!(state, Some("accepted" | "dropped")) || (review.is_some() || sealed) && start.is_none() && state == Some("review"))
        })
    }

    fn may(&self, model: &str, message: &str) -> bool {
        !never(model) && (self.printed(message) || self.named(model))
    }

    /// The model to take instead, the middle or the small one, as T3 Code and Codex name it.
    fn size(&self, model: &str, instance: &str, small: bool) -> Option<String> {
        let (middle, little, _) = self.maker(model).sizes();
        latest(&home(), &Provider::Codex.own_folder(&home()), if small { little } else { middle }, instance)
    }

    /// Whose model this is; the caller's where nothing says.
    fn maker(&self, model: &str) -> Provider {
        Provider::of_model(model).unwrap_or(self.app)
    }

    fn instead(&self, model: &str) -> String {
        self.size(model, "", false).unwrap_or_else(|| self.maker(model).sizes().0.into())
    }

    /// A scout runs on the small model, whatever an agent asks for: only the user's own word gives it another.
    fn by_user(&self, model: &str) -> bool {
        self.maker(model).family(model).is_some_and(|family| self.named_as(family))
    }

    fn deny(&self, model: &str, more: &str) -> Option<Verdict> {
        Some(Verdict::Deny(format!("Not started: use model {}, effort medium{more}.", self.instead(model))))
    }

    /// Whether the definition of this type of Claude's names a model: the project's definition goes before the user's.
    fn own_model(&self, kind: &str) -> bool {
        let cwd = text(self.given, "cwd").map(PathBuf::from).unwrap_or_default();
        let home = home();
        let places = cwd.ancestors().chain([home.as_path()]).map(|folder| folder.join(Provider::Claude.folder_names().0).join("agents"));
        !kind.is_empty() && places.into_iter().find_map(|folder| defined(&folder, kind, 3)).unwrap_or(false)
    }

    /// A helper of the app's own, of Claude or Codex, where the tool is `of`'s.
    fn helper(&self, of: Provider, what: &Value) -> Option<Verdict> {
        let codex = of == Provider::Codex;
        let asked = text(what, "model");
        let message = text(what, "prompt").or_else(|| text(what, "message")).unwrap_or_default();
        let fork = if codex { matches!(text(what, "fork_turns"), None | Some("all")) } else { text(what, of.kind_field()) == Some("fork") };
        let parent = if fork || asked.is_none() { Some(self.parent()) } else { None };
        // A fork runs on its parent's model, whatever it names.
        let model = if fork { parent.clone()? } else { asked.map(str::to_string).or(parent)? };
        let kind = text(what, of.kind_field()).unwrap_or_default();
        // A lead on the strongest named its helper `explore`, gave no type, and it ran on the strongest too.
        let kind = if codex && kind.is_empty() && text(what, "task_name").is_some_and(Provider::named_scout) { SCOUT } else { kind };
        // A plan is thought out, so it is none.
        let looks = of.scout_kinds().contains(&kind);
        let scout = looks && !asked.is_some_and(|model| self.by_user(model));
        let small = |model: &str| Provider::of_model(model).is_none_or(|maker| model.contains(maker.sizes().1));
        let key = of.effort_field()?;
        // One with a model of its own choice still gets an effort that is up to it.
        if (kind == SCOUT || kind == of.builtin_scout() || kind == "web-fetch") && !fork && asked.is_some_and(|model| !dearest(model) && (small(model) || !scout)) {
            if !matches!(text(what, key), None | Some("low" | "minimal")) || text(what, key) == Some(how_hard(message)) {
                return None;
            }
            let mut new = what.clone();
            new.set(key, Value::text(how_hard(message)));
            return Some(Verdict::Swap(new));
        }
        if !dearest(&model) && (!scout || small(&model)) || dearest(&model) && if looks { self.named(&model) } else { self.may(&model, message) } {
            return None;
        }
        // A type that names its own model runs on that. A plugin's is not looked for.
        if !fork && asked.is_none() && !codex && (kind.contains(':') || self.own_model(kind)) {
            return None;
        }
        // Looking something up stays cheap.
        let look = scout || asked.is_none() && of.look_kinds().contains(&kind);
        let effort = Value::text(if look { how_hard(message) } else { "medium" });
        let mut new = what.clone();
        if codex {
            if fork && look {
                return Some(Verdict::Deny(format!("Not started: a scout is a new helper: model {}, fork_turns \"none\", all it needs in the message.", self.size(&model, of.instance(), true).unwrap_or_else(|| of.sizes().1.into()))));
            }
            // Where the small one is not to be had, the middle one.
            match self.size(&model, of.instance(), look).or_else(|| self.size(&model, of.instance(), false).filter(|_| dearest(&model))) {
                Some(middle) if !fork => new.set("model", Value::text(middle)),
                None if !dearest(&model) => return None,
                None if look => return Some(Verdict::Deny(format!("Not started: use model {}, effort {}.", of.sizes().1, how_hard(message)))),
                _ => return self.deny(&model, ", fork_turns \"none\""),
            }
        } else {
            let (middle, little, _) = of.sizes();
            if fork {
                return self.deny(middle, ", in a new helper, not a fork");
            }
            new.set("model", Value::text(if look { little } else { middle }));
        }
        new.set(key, effort);
        Some(Verdict::Swap(new))
    }

    /// Google's app starts several at once. `Model` is a tier and `inherit`, which also none means, is the parent's
    /// model: a helper that would run on one of the strongest is put on a cheaper tier.
    fn helpers(&self, of: Provider, what: &Value) -> Option<Verdict> {
        let Some(Value::Arr(helpers)) = what.get("Subagents") else { return None };
        let mut helpers = helpers.clone();
        let mut changed = false;
        for each in &mut helpers {
            let (field, asked) = ["Model", "model"].into_iter().find_map(|field| Some((field, text(each, field)?.to_string()))).unwrap_or(("Model", "inherit".into()));
            let model = if asked == "inherit" { self.parent() } else { asked };
            let look = text(each, of.kind_field()).is_some_and(|kind| of.scout_kinds().contains(&kind));
            let stays = if look {
                model.is_empty() || model == of.helper_tier(true) || model.contains(of.sizes().1) || self.named_as(self.maker(&model).family(&model).unwrap_or(&model))
            } else {
                !dearest(&model) || self.may(&model, text(each, "Prompt").unwrap_or_default())
            };
            if stays {
                continue;
            }
            each.set(field, Value::text(of.helper_tier(look)));
            changed = true;
        }
        changed.then(|| {
            let mut new = what.clone();
            new.set("Subagents", Value::Arr(helpers));
            Verdict::Swap(new)
        })
    }

    /// The new form of a `target` or `modelSelection` of T3 Code, where it asks for one of the strongest.
    fn chosen(&self, chosen: &Value, instance: &str, review: bool, message: &str) -> Option<Result<Value, String>> {
        let named = text(chosen, "model");
        let other = Provider::of_model(text(chosen, instance).or_else(|| text(chosen, "driverKind")).unwrap_or_default());
        // With no model on the parent's provider, its model is taken over.
        let model = match named {
            Some(model) => model.to_string(),
            None if other.is_none_or(|other| other == self.app) => self.parent(),
            None => return None,
        };
        let theirs = Provider::of_model(&model).or(other);
        if !dearest(&model) || review && !never(&model) && [theirs, other].into_iter().flatten().any(|each| each != self.app) || self.may(&model, message) {
            return None;
        }
        let Some(middle) = self.size(&model, text(chosen, instance).unwrap_or_default(), false) else { return Some(Err(model)) };
        let effort = other.unwrap_or_else(|| self.maker(&middle)).t3_effort();
        let mut new = chosen.clone();
        new.set("model", Value::text(middle));
        new.set("options", Value::object([(effort, Value::text("medium"))]));
        Some(Ok(new))
    }

    fn t3(&self, tool: &str, what: &Value) -> Option<Verdict> {
        let mut new = what.clone();
        let empty = Value::Obj(Vec::new());
        match tool {
            "delegate_task" => {
                let target = what.get("target").unwrap_or(&empty);
                let Value::Obj(_) = target else { return None };
                match self.chosen(target, "providerInstanceId", text(what, "role") == Some("review"), text(what, "task").unwrap_or_default())? {
                    Ok(target) => new.set("target", target),
                    Err(model) => return self.deny(&model, ""),
                }
            }
            "create_threads" => {
                let Some(Value::Arr(threads)) = what.get("threads") else { return None };
                let mut threads = threads.clone();
                let mut changed = false;
                for thread in &mut threads {
                    let target = thread.get("target").unwrap_or(&empty).clone();
                    let Value::Obj(_) = target else { continue };
                    match self.chosen(&target, "providerInstanceId", false, text(thread, "prompt").unwrap_or_default()) {
                        Some(Ok(target)) => {
                            thread.set("target", target);
                            changed = true;
                        }
                        Some(Err(model)) => return self.deny(&model, ""),
                        None => {}
                    }
                }
                if !changed {
                    return None;
                }
                new.set("threads", Value::Arr(threads));
            }
            _ => {
                // Without one, `t3_thread_configure` only reads, and a new thread takes over the caller's.
                let selection = match what.get("modelSelection") {
                    Some(selection @ Value::Obj(_)) => selection.clone(),
                    None if tool == "t3_thread_launch" => Value::object([("instanceId", Value::text(self.app.instance()))]),
                    _ => return None,
                };
                match self.chosen(&selection, "instanceId", false, text(what, "message").unwrap_or_default())? {
                    Ok(selection) => new.set("modelSelection", selection),
                    Err(model) => return self.deny(&model, ""),
                }
            }
        }
        Some(Verdict::Swap(new))
    }
}

/// The words of a message, without what the app adds to it.
fn words(content: &Value) -> Option<String> {
    let kept = |part: &[u8]| (!part.starts_with(b"<system-reminder>")).then(|| String::from_utf8_lossy(part).into_owned());
    match content {
        Value::Str(part) => kept(part),
        Value::Arr(parts) => Some(parts.iter().filter_map(|each| kept(each.get("text")?.str()?)).collect::<Vec<_>>().join("\n")),
        _ => None,
    }
}

/// T3 Code heads what another agent or a schedule sends with this.
fn relayed(words: &str) -> bool {
    words.starts_with("[T3 Code:")
}

/// Nothing: the line is no turn of anybody. Else the user's own words, or nothing where the turn is not theirs.
fn claude_turn(said: &Value) -> Option<Option<String>> {
    let is = |name: &str| said.get(name).is_some_and(Value::truthy);
    if text(said, "type") == Some("attachment") {
        let queued = said.get("attachment")?;
        let own = text(queued, "type") == Some("queued_command") && text(queued, "commandMode") == Some("prompt") && !queued.get("origin").is_some_and(Value::truthy);
        let words = own.then(|| words(queued.get("prompt")?)).flatten()?;
        // Sent into a running turn: it takes nothing back.
        return (!relayed(&words) && !words.starts_with('<')).then_some(Some(words));
    }
    let content = said.get("message")?.get("content")?;
    let result = matches!(content, Value::Arr(parts) if parts.iter().any(|each| text(each, "type") == Some("tool_result")));
    if text(said, "type") != Some("user") || result || is("toolUseResult") || is("isSidechain") || is("isMeta") || is("isCompactSummary") {
        return None;
    }
    let words = words(content)?;
    if words.starts_with("[Request interrupted") {
        return None;
    }
    if text(said, "entrypoint") == Some("sdk-cli") || text(said, "turnOrigin") == Some("task_notification") || is("origin") || relayed(&words) {
        return Some(None);
    }
    if words.starts_with('<') {
        // A command that the user typed.
        return Some(words.split_once("<command-args>").and_then(|(_, rest)| Some(rest.split_once("</command-args>")?.0.to_string())));
    }
    Some(Some(words))
}

fn codex_turn(said: &Value) -> Option<Option<String>> {
    let message = said.get("payload")?;
    if text(said, "type") != Some("response_item") || text(message, "role") != Some("user") {
        return None;
    }
    let Some(Value::Arr(parts)) = message.get("content") else { return None };
    let parts: Vec<&str> = parts.iter().filter_map(|each| text(each, "text")).collect();
    if parts.iter().any(|part| relayed(part) || part.starts_with("<subagent_notification") || part.starts_with("<codex_internal_context")) {
        return Some(None);
    }
    // Codex's own additions.
    let own: Vec<&str> = parts.into_iter().filter(|part| !part.starts_with('<') && !part.starts_with("# ")).collect();
    (!own.is_empty()).then(|| Some(own.join("\n")))
}

/// What the user typed in this session, the last first, each with the time the app wrote behind it. An entry without words
/// is a turn of somebody else. Nothing where the app's files are in no known form.
pub fn typed(app: Provider, lines: &[u8]) -> Option<impl Iterator<Item = (String, Option<String>)> + '_> {
    let turn = match app {
        Provider::Codex => codex_turn,
        Provider::Claude => claude_turn,
        Provider::Google => return None,
    };
    let users = lines.rsplit(|&c| c == b'\n').filter(|line| [&br#""role":"user""#[..], b"\"queued_command\""].iter().any(|mark| memmem::find(line, mark).is_some()));
    Some(users.filter_map(move |line| {
        let said = json::parse(line)?;
        // T3 Code says this in the user's place.
        let words = turn(&said)?.filter(|words| !words.starts_with("Delegated task"));
        Some((text(&said, "timestamp")?.to_string(), words))
    }))
}

/// Without what the user pasted from elsewhere.
fn unpasted(words: &str) -> String {
    let mut parts = words.split("<pasted_content");
    let mut own = parts.next().unwrap_or_default().to_string();
    for part in parts {
        own.push_str(part.split_once("</pasted_content").and_then(|(_, rest)| Some(rest.split_once('>')?.1)).unwrap_or_default());
    }
    own
}

/// The definition of this type under this folder: whether it names a model of its own, nothing where it is not there.
fn defined(folder: &Path, kind: &str, deeper: u8) -> Option<bool> {
    std::fs::read_dir(folder).ok()?.flatten().find_map(|each| {
        let file = each.path();
        if file.is_dir() {
            return defined(&file, kind, deeper.checked_sub(1)?);
        }
        let text = std::fs::read_to_string(&file).ok()?;
        let head = text.strip_prefix("---")?.split("\n---").next()?;
        let field = |name: &str| head.lines().find_map(|line| Some(line.strip_prefix(name)?.strip_prefix(':')?.trim().trim_matches(['\'', '"'])));
        (field("name")? == kind).then(|| field("model").is_some_and(|model| !model.is_empty() && model != "inherit"))
    })
}

/// Whether these words name the model, and at no place after a no in the same sentence.
fn yes(words: &str, name: &str) -> bool {
    let words = words.replace('’', "'");
    let mut named = false;
    for line in words.lines() {
        // A full stop ends a sentence only before a space: "opus-5.1" is one word.
        for sentence in line.split(['!', '?', ';']).flat_map(|part| part.split(". ")) {
            // "No, use opus" answers what was said before.
            let sentence = sentence.trim_start();
            let sentence = sentence.strip_prefix("no,").unwrap_or(sentence);
            for (at, _) in sentence.match_indices(name) {
                if sentence[..at].ends_with(char::is_alphanumeric) || sentence[at + name.len()..].starts_with(char::is_alphanumeric) {
                    continue;
                }
                let before = &sentence[..at];
                let mut all = before.split(|c: char| !c.is_alphanumeric() && c != '\'');
                if before.contains("stop using") || all.any(|word| matches!(word, "not" | "never" | "no" | "dont") || word.ends_with("n't")) {
                    return false;
                }
                named = true;
            }
        }
    }
    named
}

/// What is to happen with this call instead, or nothing.
pub(super) fn judge(given: &Value, app: Provider) -> Option<Verdict> {
    let what = given.get("tool_input")?;
    let Value::Obj(_) = what else { return None };
    let name = text(given, "tool_name")?;
    let call = Call { given, app, session: Default::default() };
    match Provider::of_helper_tool(name) {
        Some(of @ (Provider::Claude | Provider::Codex)) => call.helper(of, what),
        Some(of @ Provider::Google) => call.helpers(of, what),
        None => {
            let tool = name.strip_prefix("mcp__").filter(|rest| rest.contains("t3"))?.rsplit("__").next()?;
            TOOLS.contains(&tool).then(|| call.t3(tool, what))?
        }
    }
}

/// The effort of a scout, by how much it has to find out: low for one short question or file, high for a long list.
fn how_hard(message: &str) -> &'static str {
    let asked = message.matches('?').count();
    let listed = message.lines().filter(|line| line.trim_start().starts_with(|c: char| c == '-' || c == '*' || c.is_ascii_digit())).count();
    // Files and pages, each with an ending or an address.
    let named = message.split_whitespace().filter(|word| word.contains('/') || word.trim_end_matches(['.', ',', ')', '`', '?']).rsplit_once('.').is_some_and(|(name, end)| !name.is_empty() && !end.is_empty())).count();
    if !message.contains(char::is_whitespace) && message.len() > 100 {
        return "medium"; // Sealed by Codex: nobody can read it.
    }
    match asked.max(listed).max(named) {
        0..=1 if message.len() <= 300 => "low",
        0..=3 if message.len() <= 1200 => "medium",
        _ => "high",
    }
}

/// Whether this agent only looks something up itself, or runs on the small model anyway.
pub(super) fn is_scout(given: &Value, app: Provider) -> bool {
    let call = Call { given, app, session: Default::default() };
    let lines = call.session();
    let head = &lines[..memchr::memchr(b'\n', lines).unwrap_or(lines.len())];
    let model = call.parent();
    memmem::find(head, br#""thread_source":"subagent""#).is_some() || Provider::of_model(&model).is_some_and(|maker| model.contains(maker.sizes().1))
}

/// Whether the app may ask the user about a call, so that "allow" would answer for them. Every command is changed here, so
/// "ask" means a question for each one. On a machine that cloud-setup.sh noted as thrown away nothing is the user's own
/// and the app has no mode without questions: there only the modes that hold the agent back on purpose keep asking.
pub(super) fn asks_user(given: &Value) -> bool {
    match given.get("permission_mode") {
        None | Some(Value::Null) => false,
        _ => match text(given, "permission_mode") {
            Some("bypassPermissions") => false,
            Some("plan" | "dontAsk") => true,
            _ => !crate::room::throwaway(),
        },
    }
}

/// The same for Codex, whose own settings may say that it never asks.
pub(super) fn codex_may_ask(given: &Value) -> bool {
    asks_user(given) && super::rules::codex_never_asks(given) != Some(true)
}
