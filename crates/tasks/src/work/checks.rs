//! Running the project's check, and reading what it says.

macro_rules! pattern {
    ($vis:vis $name:ident, $text:expr) => {
        $vis static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).expect("a pattern of our own"));
    };
}

#[path = "checks/failures.rs"]
mod failures;
#[path = "checks/run.rs"]
mod run;

pub use failures::*;
pub use run::*;
