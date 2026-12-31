//! Which file of a project is a screen that people look at, told by its name alone.

/// The one list of the endings of files that draw a screen. One drawn in plain code (Rust, C++, Swift) is not told so.
const SCREENS: &[&str] = &[
    "html", "htm", "css", "scss", "sass", "less", "vue", "svelte", "jsx", "tsx", "astro", "qml", "slint", "xaml", "axaml", "storyboard", "xib", "ui", "blp", "tscn", "fxml", "razor",
    "cshtml", "erb", "heex", "hbs", "handlebars", "twig", "jinja", "ejs",
];

/// Folders whose files are no screen of the project: documentation, what runs the tests, reports and what a program made.
const ELSEWHERE: &[&str] = &[
    "docs", "doc", "report", "reports", "coverage", "htmlcov", "dist", "build", "out", "target", "node_modules", "vendor", "generated", "__generated__", "__snapshots__", "snapshots",
    "stubs", "mocks", "__mocks__", ".github",
];

pub fn test(file: &str) -> bool {
    let mut parts: Vec<&str> = file.split('/').collect();
    let name = parts.pop().unwrap_or("");
    let stem = name.split('.').next().unwrap_or("");
    parts.iter().any(|part| matches!(*part, "tests" | "test" | "__tests__" | "testdata" | "fixtures" | "benches" | "examples") || part.ends_with("_tests"))
        || stem.starts_with("test_")
        || stem.starts_with("tests_")
        || stem.ends_with("_test")
        || stem.ends_with("_tests")
        || matches!(stem, "tests" | "conftest")
        || name.contains(".test.")
        || name.contains(".spec.")
}

/// Whether a file of this name, from the top of the project, is a screen. A new one makes its task a screen.
pub fn screen(file: &str) -> bool {
    let file = file.to_ascii_lowercase();
    let mut parts: Vec<&str> = file.split('/').collect();
    let name = parts.pop().unwrap_or("");
    let Some((stem, end)) = name.rsplit_once('.') else { return false };
    let report = ["report", "results", "coverage"].iter().any(|word| stem == *word || stem.ends_with(&format!("-{word}")) || stem.ends_with(&format!("_{word}")));
    SCREENS.contains(&end)
        && !report
        && ![".min", ".generated", "_generated", ".stories"].iter().any(|mark| stem.ends_with(mark))
        && !parts.iter().any(|part| ELSEWHERE.contains(part))
        && !test(&file)
}
