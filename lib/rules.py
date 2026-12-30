"""What an app refuses or asks about by itself. It only sees the room that the guard puts around a command, so the guard asks the same
of the agent's own command first. Codex: its `is_dangerous_command.rs` and `.rules` files. Claude and Antigravity: the user's rules."""

import glob
import json
import os
import re
import subprocess

_PART = re.compile(r"""(?P<comment>(?<![^\s;&|()])\#[^\n]*) | (?P<quoted>'[^']*'|"(?:\\.|[^"\\])*") | (?P<joined>\\\n)
    | (?P<open>\$\(|[<>]\(|\() | (?P<close>\)) | (?P<tick>`) | (?P<redirect>\d*(?:&>>?|<<<|<<-?|>>|>&|<&|<>|>\||[<>]))
    | (?P<op>&&|\|\||;;&?|;&|\|&|[;&|\n]) | (?P<space>[ \t]+) | (?P<other>\\.|\$\{[^}]*\}|[^\s'"\\`$;&|()<>]+|.)""", re.X | re.S)
_INSIDE = re.compile(r"\$\(((?:[^()]|\([^()]*\))*)\)|`([^`]*)`")  # A command within quotes or a here-document.
_KEYWORDS = ("if", "then", "elif", "else", "do", "while", "until", "!", "{")
_ASSIGNS = re.compile(r"\w+(\[[^]]*\])?\+?=")


def commands(script):
    """Every command in a shell script, also the nested ones, as words `(as written, what it surely says or None)`. And whether
    the script is nothing but plain words joined by `&&`, `||`, `;`, `|`."""
    found, outer, words, word = [], [], [], []
    plain, redirected, ends, at = True, "", [], 0
    pattern = False  # A pattern of `case` comes next, whose brackets open and close nothing.

    def end_word():
        nonlocal redirected, pattern
        if not word:
            return
        raw, said = "".join(each for each, _ in word), [each for _, each in word]
        said = None if None in said else "".join(said)
        word.clear()
        if redirected:
            if redirected.lstrip("0123456789") in ("<<", "<<-"):
                ends.append((said if said is not None else raw.strip("\\'\""), raw == said))
            redirected = ""
        else:
            words.append((raw, said))
            if raw == "esac":
                pattern = False
            elif raw == "in" and len(words) > 2 and words[-3][0] == "case":
                pattern = True

    def end_command():
        end_word()
        if words:
            found.append(list(words))
            words.clear()

    while at < len(script):
        part = _PART.match(script, at)
        kind, text, at = part.lastgroup, part[0], part.end()
        if kind == "quoted":
            inside = text[1:-1]
            literal = text[0] == "'" or not re.search(r"""[$`]|\\[$`"\\\n]""", inside)
            if not literal and text[0] == '"':
                for sub in _INSIDE.finditer(inside):
                    found += commands(sub[1] or sub[2] or "")[0]
            word.append((text, inside if literal else None))
        elif kind == "other":
            word.append((text, None if re.search(r"[$\\*?\[\]{}~^#]|^=", text) and text not in ("{", "!") else text))
        elif kind == "space" or kind == "joined":
            end_word()
        elif kind == "comment":
            plain = False
        elif kind == "redirect":
            if word and "".join(each for each, _ in word).isdigit():
                word.clear()
            end_word()
            redirected, plain = text, False
        elif pattern and text == "(" and not word and (not words or words[-1][0] == "in"):
            plain = False
        elif kind == "open" or kind == "tick" and not (outer and outer[-1][2]):
            word.append((text, None))
            outer.append((list(words), list(word), kind == "tick"))
            words.clear()
            word.clear()
            plain = False
        elif kind == "close" and (end_word() or pattern):
            end_command()
            pattern = False
        elif (kind == "close" or kind == "tick") and outer:
            end_command()
            before, started, _ = outer.pop()
            words[:], word[:] = before, started
        else:  # What joins or ends commands.
            end_command()
            pattern = pattern or text in (";;", ";&", ";;&")
            plain = plain and text in ("&&", "||", ";", "|", "\n")
            if text == "\n" and ends:
                for end, expands in ends:
                    close = re.compile(rf"^\t*{re.escape(end)}$", re.M).search(script, at)
                    body = script[at:close.start() if close else len(script)]
                    for sub in _INSIDE.finditer(body if expands else ""):
                        found += commands(sub[1] or sub[2] or "")[0]
                    at = close.end() if close else len(script)
                ends.clear()
    end_command()
    plain = plain and all(said is not None and each[0][1] not in _KEYWORDS and not _ASSIGNS.match(each[0][0]) for each in found for _, said in each)
    return found, plain


def _bare(words):
    """The command without the keywords and assignments before it."""
    at = 0
    while at < len(words) and (words[at][0] in _KEYWORDS or _ASSIGNS.match(words[at][0])):
        at += 1
    return words[at:]


def _forced_rm(argv, depth):
    """Codex's `dangerous_command_match`."""
    if depth > 8:
        return True
    name, rest = argv[0].rsplit("/", 1)[-1] if argv else "", argv[1:]
    if name == "rm":
        options = rest[:rest.index("--")] if "--" in rest else rest
        return any(each == "--force" or re.match(r"-(?!-).*f", each) for each in options)
    if name == "sudo":
        return _forced_rm(rest, depth + 1)
    if name == "env":
        while rest and (rest[0] in ("-i", "--ignore-environment") or re.match(r"[^-=][^=]*=", rest[0])):
            rest = rest[1:]
        return _forced_rm(rest[1:] if rest[:1] == ["--"] else rest, depth + 1)
    if name == "trap":
        rest = rest[1:] if rest[:1] == ["--"] else rest
        return bool(rest) and not rest[0].startswith("-") and _forced_rm(["sh", "-c", rest[0]], depth + 1)
    if name in ("bash", "zsh", "sh") and len(rest) == 2 and rest[0] in ("-c", "-lc"):
        return _script_removes(rest[1], depth + 1)
    return False


def _script_removes(script, depth):
    # A command whose name is not surely known is skipped, as are single words like that in its arguments.
    return any(_forced_rm([said for _, said in each if said is not None], depth)
               for each in map(_bare, commands(script)[0]) if each and each[0][1] is not None)


def codex(script, project):
    """Why Codex would refuse this command or ask the user about it, or nothing."""
    if _script_removes(script, 1):
        return ("Not run: rm -f style commands are not permitted. Use a safer approach (Codex's own rule: without the harness it would refuse "
                "this or ask the user, and it cannot see it behind this project's walls).")
    home = os.environ.get("CODEX_HOME") or os.path.expanduser("~/.codex")
    files = [each for folder in (home, project + "/.codex") for each in sorted(glob.glob(glob.escape(folder) + "/rules/*.rules"))]
    found, plain = commands(script)
    if files and plain:  # Codex holds its rules only against the single commands of such a script.
        for each in found:
            asked = ["codex", "execpolicy", "check", *[part for file in files for part in ("--rules", file)], "--", *[said for _, said in each]]
            answer = json.loads(subprocess.run(asked, capture_output=True, text=True, timeout=5, check=True).stdout)
            if answer.get("decision") in ("prompt", "forbidden"):
                return f"Not run: your Codex rules say `{answer['decision']}` for this command, and Codex cannot see it behind this project's walls."
    return ""


def _without_wrappers(words):
    """What Claude strips before it matches a rule."""
    words = _bare(words)
    while words:
        name, rest = words[0][0], words[1:]
        if name in ("timeout", "time", "nice", "nohup", "stdbuf", "command", "builtin", "noglob"):
            if name == "command" and rest[:1] and rest[0][0] == "-v":
                break
            while rest and rest[0][0].startswith("-"):
                rest = rest[2 if rest[0][0] in ("-n", "-s", "-k") else 1:]
            words = rest[1 if name == "timeout" else 0:]
        elif name == "xargs" and rest and not rest[0][0].startswith("-"):
            words = rest
        else:
            break
    return words


def _claude_matches(rule, text):
    if rule in ("*", "Bash", "Bash(*)"):
        return True
    if not (found := re.fullmatch(r"Bash\((.*)\)", rule, re.S)):
        return False
    wanted = found[1][:-2] + " *" if found[1].endswith(":*") else found[1]
    pattern = re.escape(wanted).replace(r"\*", ".*")
    if wanted.endswith(" *") and wanted.count("*") == 1:
        pattern = re.escape(wanted[:-2]) + "( .*)?"
    return bool(re.fullmatch(pattern, text, re.S))


def _antigravity_matches(rule, words):
    if not (found := re.fullmatch(r"command\((.*)\)", rule, re.S)):
        return False
    wanted = found[1]
    if wanted == "*":
        return True
    parts = wanted.removeprefix("regex:").split()
    if len(parts) > len(words):
        return False
    if wanted.startswith("regex:"):
        return all(re.fullmatch(part, word) for part, word in zip(parts, words))
    return parts == words[:len(parts)]


def users(app, script, project):
    """The user's own rule that stops this command in Claude or Antigravity (`agy`): ("deny" or "ask", the rule), or nothing."""
    if app == "agy":
        files = [os.path.expanduser("~/.gemini/antigravity-cli/settings.json")]
    else:
        home = os.environ.get("CLAUDE_CONFIG_DIR") or os.path.expanduser("~/.claude")
        files = [f"{home}/settings.json", f"{project}/.claude/settings.json", f"{project}/.claude/settings.local.json", "/etc/claude-code/managed-settings.json"]
    rules = {"deny": [], "ask": []}
    for file in files:
        try:
            with open(file) as settings:
                said = json.load(settings)["permissions"]
        except (OSError, ValueError, KeyError, TypeError):  # The app passes over such a file too.
            continue
        for kind, list_ in rules.items():
            list_ += said.get(kind, [])
    if not any(rules.values()):
        return None
    found = commands(script)[0]
    for kind, list_ in rules.items():  # Deny comes first.
        for words in found:
            if app == "agy":
                bare = _without_wrappers(words)
                if bare[:1] and bare[0][0] == "env":
                    bare = _bare(bare[1:])
                forms = [[said if said is not None else raw for raw, said in each] for each in (words, bare)]
                matching = (rule for rule in list_ if any(_antigravity_matches(rule, form) for form in forms))
            else:
                forms = [" ".join(raw for raw, _ in each) for each in (words, _bare(words), _without_wrappers(words))]
                matching = (rule for rule in list_ if any(_claude_matches(rule, form) for form in forms))
            if rule := next(matching, ""):
                return kind, rule
    return None
