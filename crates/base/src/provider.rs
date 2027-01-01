//! The apps that the harness serves, and every name by which they differ. This is the only place that knows them: a match
//! on `Provider` names all three, with no `_ =>`, so whoever adds one is shown each place that has to say something.
//! `tests/test_providers.py` holds the table of features and refuses these names in strings anywhere else.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use Provider::{Claude, Codex, Google};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Provider {
    Claude,
    Codex,
    Google,
}

pub const ALL: [Provider; 3] = [Claude, Codex, Google];

/// What the harness sets up and calls the helper that only looks things up.
pub const SCOUT: &str = "scout";
/// What stands in each file of the scout's that the harness wrote. One without it is the user's.
pub const WRITTEN: &str = "Written by agent-harness";
/// The rounds of looking up after which a scout is told to answer. Set from one day's scouts: the median took 33.
pub const SCOUT_ROUNDS: u32 = 40;
/// Each kind of agent that the harness has at work.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Scout,
    Worker,
    Judge,
    Lead,
    /// A helper that a worker or judge starts, other than a scout.
    Helper,
}

pub const ROLES: [Role; 5] = [Role::Scout, Role::Worker, Role::Judge, Role::Lead, Role::Helper];

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Scout => SCOUT,
            Role::Worker => "worker",
            Role::Judge => "judge",
            Role::Lead => "lead",
            Role::Helper => "helper",
        }
    }
}

/// What an agent of one role needs, and what it may cost. The slim entries in T3 Code and the scout are made from it,
/// and `agent usage` holds the sessions against it.
pub struct Profile {
    /// The tools the role needs.
    pub tools: &'static [&'static str],
    /// What the harness takes away where it makes the agent: tools of Claude's, features of Codex's.
    pub drops: &'static [&'static str],
    /// Tokens at the start, and rounds.
    pub start: u32,
    pub rounds: u32,
    /// Why a release may make its start larger. Written for one release, and removed after it.
    pub grown: Option<&'static str>,
}

/// `request_secret`: none of 211 sessions of workers and judges asked for one; a worker reports to its lead.
const DROPPED_CLAUDE: &[&str] = &["AskUserQuestion", "ScheduleWakeup", "ReportFindings", "ListAgents", "Skill", "mcp__t3-code__request_secret"];
const DROPPED_CODEX: &[&str] = &["apps", "plugins", "image_generation", "browser_use", "browser_use_external", "in_app_browser", "computer_use", "goals", "tool_suggest", "skill_mcp_dependency_install", "workspace_dependencies"];
/// A scout starts no helper either.
const SCOUT_CODEX: &[&str] = &["apps", "plugins", "image_generation", "browser_use", "browser_use_external", "in_app_browser", "computer_use", "goals", "tool_suggest", "skill_mcp_dependency_install", "workspace_dependencies", "multi_agent"];
const ABOUT: &str = "Looks code and the web up and answers FILE:LINE. Changes nothing. Give it all questions at once.";
const BRIEF: &str = "You are a scout: find what you are asked, change nothing. Send all look-ups that do not depend on each other in ONE round. Find with `agent find REGEX [PATH]` and `agent outline FILE`, then read ranges (`agent read FILE:A-B`), not whole files. Stop as soon as it is answered. Answer each question in its order: FILE:LINE and the fact; mark a guess as a guess. Write no notes between calls.";

impl Provider {
    /// As the user and the lead are told of it.
    pub fn name(self) -> &'static str {
        match self {
            Claude => "Claude",
            Codex => "Codex",
            Google => "Google",
        }
    }

    /// The one of this name, in any case.
    pub fn named(name: &str) -> Option<Self> {
        ALL.into_iter().find(|each| each.name().eq_ignore_ascii_case(name))
    }

    /// The one whose app is called so.
    pub fn of_app(app: &str) -> Option<Self> {
        ALL.into_iter().find(|each| each.app() == app)
    }

    /// How the names begin of the variables by which the app marks what runs inside it.
    pub fn marks(self) -> &'static [&'static str] {
        match self {
            Claude => &["CLAUDE"],
            Codex => &["CODEX_THREAD"],
            Google => &["AGY_", "ANTIGRAVITY"],
        }
    }

    /// A variable that each command of its agents has, in T3 Code or not.
    pub fn agent_var(self) -> &'static str {
        match self {
            // Set too where no session is named.
            Claude => "CLAUDECODE",
            Codex | Google => self.session_var(),
        }
    }

    /// The variable in which its commands find how hard they think, where there is one.
    pub fn effort_var(self) -> Option<&'static str> {
        match self {
            Claude => Some("CLAUDE_EFFORT"),
            // Codex writes it in the session's file; Google's app hands it to the hook with the model's name.
            Codex | Google => None,
        }
    }

    /// As the guard and its notes call the app; also the program that runs it.
    pub fn app(self) -> &'static str {
        match self {
            Claude => "claude",
            Codex => "codex",
            Google => "agy",
        }
    }

    /// The app by its whole name.
    pub fn title(self) -> &'static str {
        match self {
            Claude => "Claude Code",
            Codex => "Codex",
            Google => "Google's app (agy)",
        }
    }

    /// How the names of its models begin.
    fn families(self) -> &'static [&'static str] {
        match self {
            Claude => &["claude", "opus", "sonnet", "haiku", "fable"],
            Codex => &["gpt", "codex", "astra", "sol", "terra", "luna"],
            Google => &["gemini", "antigravity", "neon", "helium", "carbon", "argon", "hydrogen"],
        }
    }

    /// Whose model this name is, or whose app a name is.
    pub fn of_model(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        ALL.into_iter().find(|each| each.families().iter().any(|family| name.starts_with(family)))
    }

    /// The word people use for this model: `sonnet` of `claude-sonnet-5`. The makers' own names stand first, so last.
    pub fn family(self, model: &str) -> Option<&'static str> {
        self.families().iter().rev().copied().find(|family| model.contains(family))
    }

    /// The middle, the small and the strongest model.
    pub fn sizes(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Claude => ("sonnet", "haiku", "opus"),
            Codex => ("sol", "luna", "astra"),
            // agy's own guide: Neon the flagship, Helium the fast one, Carbon the frontier model.
            Google => ("neon", "helium", "carbon"),
        }
    }

    /// Its models that no agent picks by itself.
    pub fn strongest(self) -> &'static [&'static str] {
        match self {
            Claude => &["opus", "fable"],
            Codex => &["astra"],
            Google => &["carbon"],
        }
    }

    /// Its models that nothing ever starts, not even where a message names one: the user's standing word.
    pub fn never(self) -> &'static [&'static str] {
        match self {
            Claude => &["fable"],
            Codex | Google => &[],
        }
    }

    /// What follows a model below the middle one that failed. Terra lies between Luna and Sol, so a `small` task that was
    /// too hard for Luna goes there.
    pub fn above(self, model: &str, small: bool) -> Option<&'static str> {
        let (middle, little, _) = self.sizes();
        match self {
            Claude | Google => model.contains(little).then_some(middle),
            Codex if model.contains(little) => Some(if small { "terra" } else { middle }),
            Codex => model.contains("terra").then_some(middle),
        }
    }

    /// The entry of T3 Code's settings that the user starts.
    pub fn instance(self) -> &'static str {
        match self {
            Claude => "claudeAgent",
            Codex => "codex",
            Google => "antigravity",
        }
    }

    /// The entry beside it that the harness adds for workers. None where T3 gives an entry nothing to say less with.
    pub fn worker_instance(self) -> Option<&'static str> {
        match self {
            Claude => Some("claudeWorker"),
            Codex => Some("codexWorker"),
            // T3 Code's entry has only `driver`, `enabled` and `usageAccess`, and agy documents no variable for settings.
            Google => None,
        }
    }

    /// Where T3 Code and the app keep the lists of its models.
    pub fn model_lists(self) -> &'static [&'static str] {
        match self {
            Claude => &["claudeAgent", "claudeWorker"],
            Codex => &["codex", "codexWorker", "models_cache"],
            Google => &["antigravity"],
        }
    }

    /// The variable by which a command knows its session.
    pub fn session_var(self) -> &'static str {
        match self {
            Claude => "CLAUDE_CODE_SESSION_ID",
            Codex => "CODEX_THREAD_ID",
            Google => "ANTIGRAVITY_CONVERSATION_ID",
        }
    }

    /// The folder of the app under the home, and the variable that moves it.
    pub fn folder_names(self) -> (&'static str, &'static str) {
        match self {
            Claude => (".claude", "CLAUDE_CONFIG_DIR"),
            Codex => (".codex", "CODEX_HOME"),
            Google => (".gemini", "GEMINI_HOME"),
        }
    }

    /// The folder of the app. `moved` is what its variable says. A folder that T3 Code made for one agent of Google's is
    /// not the user's: what is set up there is lost with the agent.
    pub fn folder(self, home: &Path, moved: Option<OsString>) -> PathBuf {
        let usual = home.join(self.folder_names().0);
        match moved.filter(|folder| !folder.is_empty()).map(PathBuf::from) {
            Some(folder) if !folder.starts_with(t3_antigravity(home)) => folder,
            _ => usual,
        }
    }

    /// The folders in which the app keeps its sessions: `folder`, and for Google also those that T3 Code made for one
    /// agent each.
    pub fn session_folders(self, home: &Path, moved: Option<OsString>) -> Vec<PathBuf> {
        let mut folders = vec![self.folder(home, moved)];
        if self == Google {
            folders.extend(std::fs::read_dir(t3_antigravity(home)).into_iter().flatten().flatten().map(|each| each.path()));
        }
        folders
    }

    /// `folder` as this process is told it.
    pub fn own_folder(self, home: &Path) -> PathBuf {
        self.folder(home, std::env::var_os(self.folder_names().1))
    }

    /// The file in its folder that names the guard.
    pub fn hook_file(self, folder: &Path) -> PathBuf {
        folder.join(match self {
            Claude => "settings.json",
            Codex => "hooks.json",
            Google => "config/hooks.json",
        })
    }

    /// The files in its folder by which the user refuses commands, lets the guard be, or sets the app up.
    pub fn settings_files(self) -> &'static [&'static str] {
        match self {
            Claude => &["settings.json"],
            Codex => &["hooks.json", "config.toml"],
            Google => &["config/hooks.json", "antigravity-cli/settings.json"],
        }
    }

    /// The file in its folder that it reads for all projects.
    pub fn rules_file(self) -> &'static str {
        match self {
            Claude => "CLAUDE.md",
            Codex => "AGENTS.md",
            Google => "GEMINI.md",
        }
    }

    /// Where it looks for the user's skills.
    pub fn skills(self, home: &Path, folder: &Path) -> PathBuf {
        match self {
            Claude => folder.join("skills"),
            Codex => home.join(".agents/skills"),
            Google => folder.join("config/skills"),
        }
    }

    /// What is there once somebody has signed in to the app.
    pub fn sign_in(self, home: &Path, folder: &Path) -> PathBuf {
        match self {
            Claude if folder != home.join(self.folder_names().0) => folder.join(".claude.json"),
            Claude => home.join(".claude.json"),
            Codex => folder.join("auth.json"),
            Google => folder.join("antigravity-cli"),
        }
    }

    /// The files in its folder that hold what a session said and did, as patterns: of the agent itself and its helpers,
    /// or with `agent` of that helper alone.
    pub fn transcripts(self, session: &str, agent: &str) -> Vec<String> {
        match self {
            Claude if agent.is_empty() => vec![format!("projects/*/{session}.jsonl"), format!("projects/*/{session}/subagents/*.jsonl")],
            Claude => vec![format!("projects/*/{session}/subagents/agent-{agent}.jsonl")],
            Codex => vec![format!("sessions/*/*/*/*{session}.jsonl")],
            // T3 Code runs agy as `antigravity-acp`.
            Google => ["antigravity-cli", "antigravity-acp", "antigravity"].map(|home| format!("{home}/brain/{session}/.system_generated/logs/transcript.jsonl")).to_vec(),
        }
    }

    /// The tools with which it starts a helper of its own.
    pub fn helper_tools(self) -> &'static [&'static str] {
        match self {
            Claude => &["Agent", "Task"],
            Codex => &["spawn_agent"],
            Google => &["invoke_subagent"],
        }
    }

    /// The app whose tool for helpers this is.
    pub fn of_helper_tool(tool: &str) -> Option<Self> {
        ALL.into_iter().find(|each| each.helper_tools().contains(&tool))
    }

    /// The field of that tool that names the type of helper.
    pub fn kind_field(self) -> &'static str {
        match self {
            Claude => "subagent_type",
            Codex => "agent_type",
            Google => "TypeName",
        }
    }

    /// What the field `Model` of that tool takes in place of a model's name, for a helper that works or only looks.
    /// Google's takes `inherit`, `flash`, `pro` and `flash_lite`, and no model's name; the others take names.
    pub fn helper_tier(self, look: bool) -> &'static str {
        let (middle, little, _) = self.sizes();
        match self {
            Claude | Codex if look => little,
            Claude | Codex => middle,
            Google if look => "flash_lite",
            Google => "flash",
        }
    }

    /// The field of that tool that says how hard to think, where it has one.
    pub fn effort_field(self) -> Option<&'static str> {
        match self {
            Claude => Some("effort"),
            Codex => Some("reasoning_effort"),
            // agy 1.6.7 offers the model no such argument for `invoke_subagent`.
            Google => None,
        }
    }

    /// What T3 Code calls the effort among a model's options.
    pub fn t3_effort(self) -> &'static str {
        match self {
            Claude => "effort",
            Codex => "reasoningEffort",
            Google => "thought_level",
        }
    }

    /// The scout that the app brings itself.
    pub fn builtin_scout(self) -> &'static str {
        match self {
            Claude => "Explore",
            Codex => "explorer",
            Google => "research",
        }
    }

    /// Its types of helper that look something up: cheap work, and none that a project has to run.
    pub fn look_kinds(self) -> &'static [&'static str] {
        match self {
            Claude => &[SCOUT, "Explore", "Plan", "claude-code-guide", "web-fetch"],
            Codex => &[SCOUT, "explorer"],
            Google => &[SCOUT, "research"],
        }
    }

    /// Those that only find out, so the small model does. A plan is thought out, so it is none.
    pub fn scout_kinds(self) -> &'static [&'static str] {
        match self {
            Claude => &[SCOUT, "Explore", "claude-code-guide", "web-fetch"],
            Codex => &[SCOUT, "explorer"],
            Google => &[SCOUT, "research"],
        }
    }

    /// Whether a helper that was given a name and no type is a scout by its name, as `explore` or `find_callers`.
    pub fn named_scout(name: &str) -> bool {
        let first = name.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or_default().to_ascii_lowercase();
        matches!(first.as_str(), "scout" | "explore" | "explorer" | "research" | "search" | "find" | "look" | "lookup" | "locate")
    }

    pub fn profile(self, role: Role) -> Profile {
        let (tools, drops): (&'static [&'static str], &'static [&'static str]) = match (role, self) {
            (Role::Scout, Claude) => (&["Read", "Bash", "WebSearch", "WebFetch"], &[]),
            (Role::Scout, Codex) => (&["functions"], SCOUT_CODEX),
            (Role::Scout, Google) => (&["read_file", "run_command", "search_web", "read_url_content"], &[]),
            (Role::Worker | Role::Judge, Claude) => (&["Bash", "Read", "Edit", "Write", "Agent", "ToolSearch"], DROPPED_CLAUDE),
            (Role::Worker | Role::Judge, Codex) => (&["functions", "collaboration"], DROPPED_CODEX),
            (Role::Worker | Role::Judge, Google) => (&["read_file", "edit_file", "write_file", "run_command", "invoke_subagent"], &[]),
            // The user's own entry: nothing is taken from it.
            (Role::Lead, Claude) => (&["Bash", "Read", "Agent", "ToolSearch", "AskUserQuestion"], &[]),
            (Role::Lead, Codex) => (&["functions", "collaboration"], &[]),
            (Role::Lead, Google) => (&["read_file", "run_command", "invoke_subagent"], &[]),
            (Role::Helper, Claude) => (&["Bash", "Read", "Edit", "Write"], &[]),
            (Role::Helper, Codex) => (&["functions"], &[]),
            (Role::Helper, Google) => (&["read_file", "edit_file", "write_file", "run_command"], &[]),
        };
        // Set from the sessions of 2026-12-31: scouts started with 10,062 tokens, the others with 17,555 and took 142 rounds.
        let (start, rounds) = match role {
            Role::Scout => (8_000, SCOUT_ROUNDS),
            Role::Worker => (18_000, 140),
            Role::Judge => (18_000, 60),
            Role::Lead => (22_000, 200),
            Role::Helper => (18_000, 60),
        };
        Profile { tools, drops, start, rounds, grown: None }
    }

    /// The bytes that the harness itself puts before an agent of this role at its start: the rules, and its definition.
    pub fn start_text(self, role: Role, rules: &str) -> usize {
        let own = if role == Role::Scout { self.scout_files(Path::new("")).iter().map(|(_, text)| text.len()).sum() } else { 0 };
        rules.len() + own
    }

    /// The patterns of all files of all its sessions, under its settings folder.
    pub fn all_transcripts(self) -> Vec<String> {
        match self {
            Claude | Google => self.transcripts("*", ""),
            Codex => self.transcripts("", ""),
        }
    }

    /// The file that defines the harness's scout for this app, under its settings `folder`.
    pub fn scout_file(self, folder: &Path) -> PathBuf {
        match self {
            Claude => folder.join("agents/scout.md"),
            Codex => folder.join("agents/scout.toml"),
            Google => folder.join("config/plugins/agent-harness/agents/scout.md"),
        }
    }

    /// The files of the scout, the one that defines it first: it has the tools to look, and no others where the app lets
    /// a definition say so. Codex's names the small model too: where its hook is not asked, the scout would run on its parent's.
    pub fn scout_files(self, folder: &Path) -> Vec<(PathBuf, String)> {
        let file = self.scout_file(folder);
        match self {
            // `maxTurns` is the app's own stop, behind the guard's.
            Claude => vec![(file, format!("---\n# {WRITTEN}.\nname: {SCOUT}\ndescription: {ABOUT}\ntools: {}\nmaxTurns: {}\n---\n{BRIEF}\n", self.profile(Role::Scout).tools.join(", "), SCOUT_ROUNDS * 3 / 2))],
            // A role file is a layer of the configuration. Codex has no key that names the tools, only features.
            Codex => {
                let off: String = self.profile(Role::Scout).drops.iter().map(|feature| format!("{feature} = false\n")).collect();
                let model = crate::models::latest(folder, folder, self.sizes().1, "").map_or_else(String::new, |model| format!("model = \"{model}\"\nmodel_reasoning_effort = \"low\"\n"));
                vec![(file, format!("# {WRITTEN}.\nname = \"{SCOUT}\"\ndescription = \"{ABOUT}\"\n{model}developer_instructions = \"{BRIEF}\"\n\n[features]\n{off}"))]
            }
            // agy reads an agent only as part of a plugin.
            Google => {
                let plugin = folder.join("config/plugins/agent-harness/plugin.json");
                let agent = format!("---\n# {WRITTEN}.\nname: {SCOUT}\ndescription: {ABOUT}\nsubagent: true\nmainAgent: false\ntools: [{}]\n---\n{BRIEF}\n", self.profile(Role::Scout).tools.join(", "));
                vec![(file, agent), (plugin, format!("{{\"name\": \"agent-harness\", \"description\": \"{WRITTEN}.\"}}\n"))]
            }
        }
    }

    /// How an agent of this app sends a scout. The app's own takes its place where ours is not there yet.
    pub fn send_a_scout(self) -> String {
        let own = self.builtin_scout();
        match self {
            Claude => format!("Agent, subagent_type `{SCOUT}`, else `{own}`"),
            Codex => format!("spawn_agent, agent_type `{SCOUT}`, else `{own}`, fork_turns \"none\""),
            Google => format!("invoke_subagent, TypeName `{SCOUT}`, else `{own}`"),
        }
    }
}

/// Where T3 Code keeps the settings folders of its Antigravity agents, one each, which `agy` gets as `GEMINI_HOME`.
pub fn t3_antigravity(home: &Path) -> PathBuf {
    home.join(".t3/userdata/providers/antigravity")
}
