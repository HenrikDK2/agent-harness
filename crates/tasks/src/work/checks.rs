//! The project's check and the proofs.


macro_rules! pattern {
    ($vis:vis $name:ident, $text:expr) => {
        $vis static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).expect("a pattern of our own"));
    };
}

#[path = "checks/run.rs"]
mod run;
#[path = "checks/failures.rs"]
mod failures;
#[path = "checks/check.rs"]
mod check;
#[path = "checks/proofs.rs"]
mod proofs;

pub use run::*;
pub use failures::*;
pub use check::*;
pub use proofs::*;
