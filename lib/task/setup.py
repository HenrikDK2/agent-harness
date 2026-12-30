"""Setting up a repository: its settings, and the hook that keeps agents from changing main directly."""

import json
import re

from copies import unfinished
from repo import CONFIG, DEFAULTS, Stop, git, git_file

CHECKS = (("Cargo.toml", "cargo test --quiet --no-fail-fast"), ("go.mod", "go test ./..."), ("pyproject.toml", "python3 -m pytest -q"),
          ("pom.xml", "mvn -q -fae test"), ("mix.exs", "mix test"), ("build.gradle", "./gradlew test --continue"),
          ("build.gradle.kts", "./gradlew test --continue"), ("spec/spec_helper.rb", "bundle exec rspec"), ("test/test_helper.rb", "bundle exec rake test"))
# A new copy has no packages yet. Later ones get them again only when the list has changed.
PACKAGES = (("package-lock.json", "{ [ node_modules/.package-lock.json -nt package-lock.json ] || npm ci; } && npm test"),
            ("pnpm-lock.yaml", "pnpm install --frozen-lockfile && pnpm test"), ("yarn.lock", "yarn install --frozen-lockfile && yarn test"))
HOOK = """#!/bin/sh
# agent task: agents change MAIN only through `agent task done`. People are never stopped.
[ "$1" = prepared ] && [ -z "${AGENT_TASK:-}" ] && [ -n "${T3CODE_THREAD_ID:-}${CLAUDECODE:-}" ] || exit 0
while read -r old new ref; do
    [ "$ref" = "refs/heads/MAIN" ] || continue
    case $new in *[!0]*) ;; *) continue ;; esac
    was=$(git rev-parse -q --verify "$ref")
    [ "$new" = "$was" ] && continue
    # Work that a server already has may be pulled. Going back to it would drop what is only here.
    git merge-base --is-ancestor "${was:-$new}" "$new" && [ -n "$(git branch -r --contains "$new" 2>/dev/null)" ] && continue
    echo 'Not allowed: agents change MAIN with `agent task done`. Run `agent task` to see how.' >&2
    echo 'Leave all files as they are, also if this changed some, and report it. They may hold work of the user.' >&2
    exit 1
done
"""


def guess_check(root):
    package = root / "package.json"
    if package.is_file():
        try:
            if "no test specified" not in (json.loads(package.read_text()).get("scripts", {}).get("test") or "no test specified"):
                return next((command for name, command in PACKAGES if (root / name).is_file()), "npm test")
        except (ValueError, AttributeError):
            pass
    if found := next((command for name, command in CHECKS if (root / name).is_file()), ""):
        return found
    text = (root / "Makefile").read_text(errors="replace") if (root / "Makefile").is_file() else ""
    return next((f"make {name}" for name in ("check", "test") if re.search(rf"^{name}:", text, re.M)), "")


def init(repo, args):
    if getattr(args, "shared", False):
        with repo.book() as book:
            book["shared"] = True
        print("Noted: all agents here have the same ID. Never let a worker judge its own work. Now run: agent task")
        return
    if branch := getattr(args, "main", None):
        if git("rev-parse", "-q", "--verify", f"refs/heads/{branch}", fine=True).returncode:
            raise Stop(f"There is no branch {branch}.")
        with repo.book() as book:
            begun = [str(task["id"]) for task in book["tasks"] if task["tries"] and (task.get("see") or task["state"] not in ("judging", "accepted", "dropped"))]
        if begun and branch != repo.main:
            raise Stop(f"Work on {', '.join(begun)} began on {repo.main}, and would take all of {repo.main} along to {branch}. Finish or drop that first.")
        (repo.home / "main").write_text(branch)
        repo = type(repo)()
        if repo.main != branch:
            raise Stop(f'{CONFIG} says main = "{repo.main}", and that counts. Change it there.')
        with repo.book() as book:
            if "init --main" in book["paused"]:
                book["paused"] = ""
        print(f"Finished work now goes to {branch}.")
    root = repo.checkout or repo.here
    file = root / CONFIG
    repo.home.mkdir(parents=True, exist_ok=True)
    (repo.home / "main").write_text(repo.main)
    if not repo.known:
        guess = guess_check(root)
        file.write_text(f"""# How agents work here. They start with: agent task
# Must pass before work reaches {repo.main}. Any command. {{files}} becomes the changed files, deleted ones too.
check = {json.dumps(guess)}
# A larger check of everything. It runs once a day in the background, without an agent. What it finds becomes a task.
daily = ""
# Workers at the same time.
workers = {DEFAULTS['workers']}
# A check or proof that takes longer is stopped.
timeout_minutes = {DEFAULTS['timeout_minutes']}
# Folders edited straight in the main checkout, for content you watch live.
direct = []
# Folders and files that people see, such as models, pictures and styles. A change there needs pictures and the yes of two judges before it lands, whatever kind of task it is.
seen = []
# true: `done` only hands work in, and one builder in the background checks all that waits together. For checks that take minutes.
queue = false
# Builds and test output that may stay in each copy of the code, in GB. There is one for each worker and up to three more.
cache_gb = {DEFAULTS['cache_gb']}
""")
        (repo.home / "settings.toml").write_text(file.read_text())
        print(f"Wrote {file}. " + (f"Its check is `{guess}`." if guess else "It has no check yet. A worker gets the task to find one, or in a new project the first code brings it."))
        if (branch := git("branch", "--show-current", cwd=repo.here)) in ("", repo.main):
            save(repo, root)
        else:  # The answer saves them.
            with repo.book() as book:
                book["paused"] = (f"Finished work would go to {repo.main}, but {branch} is open. Ask the user which one it should be, then run "
                                  f"agent task init --main {branch}   or   agent task init --main {repo.main}")
            print(f"Paused: {book['paused']}")
    elif branch and file.is_file() and git("cat-file", "-e", f"{repo.main}:{CONFIG}", fine=True).returncode:
        save(repo, root)
    install_hook(repo, root)
    print("Does the check build something? Then it uses the quick build, and the optimized one is for a release only.")
    print("Ready. Now run: agent task")


def save(repo, root):
    """Commit the new settings. Nothing else is touched."""
    try:
        if repo.checkout and not unfinished(root):
            git("add", "--", CONFIG, cwd=root)
            git("commit", "-q", "--no-verify", "-m", "Settings for agent task", "--only", "--", CONFIG, cwd=root)
            return
    except Stop as why:
        print(why)
    print(f"Ask the user to commit {CONFIG} on {repo.main}. It already counts here.")


def protect(repo):
    """The hook is not part of a clone, so put it there on first use, and replace an older one."""
    root, hook = repo.checkout or repo.here, repo.home.parent / "hooks" / "reference-transaction"
    if not repo.known or hook.exists() and hook.read_text(errors="replace") == HOOK.replace("MAIN", repo.main):
        return
    if (not hook.exists() or "agent task" in hook.read_text(errors="replace")) and git_file(root, "hooks/reference-transaction").resolve() == hook.resolve():
        install_hook(repo, root)


def install_hook(repo, root):
    hook = repo.home.parent / "hooks" / "reference-transaction"
    if git_file(root, "hooks/reference-transaction").resolve() != hook.resolve():
        print(f"Git's hooks are set to another folder (core.hooksPath), so nothing stops agents from changing {repo.main} directly.")
    elif hook.exists() and "agent task" not in hook.read_text(errors="replace"):
        print(f"{hook} already exists, so nothing stops agents from changing {repo.main} directly.")
    else:
        hook.parent.mkdir(parents=True, exist_ok=True)
        hook.write_text(HOOK.replace("MAIN", repo.main))
        hook.chmod(0o755)
        print(f"Agents in T3 Code and Claude Code can now change {repo.main} only with `agent task done`. Others are only told so.")
