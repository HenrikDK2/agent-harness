"""The harness serves every provider alike. Only crates/base/src/provider.rs knows them by name."""
import ast
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PLACE = ROOT / "crates/base/src/provider.rs"
NAMES = re.compile(r"claude|codex|agy|google|claudeAgent|claudeWorker|codexWorker|antigravity|opus|sonnet|haiku|fable|astra|sol|terra|luna|neon|helium|carbon|"
                   r"(\.claude|\.codex|\.gemini)(/.*)?|CLAUDE_CONFIG_DIR|CODEX_HOME|GEMINI_HOME|CLAUDE_CODE_SESSION_ID|CODEX_THREAD_ID|ANTIGRAVITY_CONVERSATION_ID", re.I)
# Where a name stands outside that one place, and why it stays.
EXCEPTIONS = {}
LITERAL = re.compile(r"'(?:\\.|[^'\\])'|//[^\n]*|r(#*)\"(.*?)\"\1|\"((?:\\.|[^\"\\])*)\"", re.S)


def named():
    """Each string in the program's own source that is nothing but a provider's name, folder or variable."""
    for file in sorted(ROOT.glob("crates/*/src/**/*.rs")):
        if file == PLACE:
            continue
        source = file.read_text().split("\n#[cfg(test)]")[0]
        for found in LITERAL.finditer(source):
            text = found[2] if found[2] is not None else found[3]
            if text is not None and NAMES.fullmatch(text):
                yield str(file.relative_to(ROOT)), text


class Providers(unittest.TestCase):
    def test_only_one_place_names_them(self):
        found = set(named())
        allowed = {(file, text) for file, (texts, _) in EXCEPTIONS.items() for text in texts}
        self.assertEqual(sorted(found - allowed), [], "name them through `Provider` in crates/base/src/provider.rs")
        self.assertEqual(sorted(allowed - found), [], "an exception that nothing needs any more")


if __name__ == "__main__":
    unittest.main()
