//! How each kind of work is done and judged. Each kind is one file in `workflows/`, built into the program.

use serde_json::Value;

/// When the judge looks: before it is built and on main, after that, or never.
pub const LOOKS: [&str; 3] = ["first", "after", "none"];
/// Characters. Less than this says nothing.
pub const PART: usize = 40;

#[derive(Debug, Default)]
pub struct Flow {
    pub name: String,
    /// (name, what is judged), in order.
    pub stages: Vec<(String, String)>,
    pub work: Vec<String>,
    pub judge: Vec<String>,
    pub needs: String,
    pub result: String,
    pub look: String,
    /// `For:`
    pub purpose: String,
}

pub fn read(text: &str) -> Flow {
    todo!()
}

/// (kind, flow), sorted by name.
pub fn kinds() -> &'static [(String, Flow)] {
    todo!()
}

/// The `deeper` text of Python's `DEEPER`.
pub fn deeper() -> String {
    todo!()
}

/// The parts of a brief that are missing, too short, or not looked up. `there` says whether a name is a file of the project.
pub fn lacking(words: &str, there: &dyn Fn(&str) -> bool) -> Vec<String> {
    todo!()
}

pub fn kind(task: &Value) -> String {
    todo!()
}

pub fn flow(task: &Value) -> &'static Flow {
    todo!()
}

/// Whether nobody went deeper into it yet.
pub fn thin(task: &Value) -> bool {
    todo!()
}

pub fn menu() -> String {
    todo!()
}
