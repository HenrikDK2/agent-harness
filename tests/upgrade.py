"""Exercise the published update command against the actual pre-rename installer."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OLD = "ce10b204c8f8c25d93914979543fd7566bcdde2e"
BEFORE_GRILL_ME = "2845b34"


def run(cwd: Path, *args: str, script: bytes | None = None, fail: bool = False) -> bytes:
    p = subprocess.run(args, cwd=cwd, input=script, capture_output=True,
                       env=dict(os.environ, GIT_ALLOW_PROTOCOL="file"))
    assert bool(p.returncode)==fail, (args, p.stdout, p.stderr)
    return p.stdout + p.stderr


def test_update(base: Path) -> None:
    upstream = base/"origin"
    run(base, "git", "clone", "--no-hardlinks", str(ROOT), "origin")
    run(upstream, "git", "checkout", "-B", "main", OLD)
    hook = Path(".claude/settings.json")
    consumers = [base/name for name in ("managed", "custom", "intermediate")]
    config = Path(".opencode/opencode.jsonc")
    for repo in consumers:
        repo.mkdir()
        run(repo, "git", "init", "-b", "main")
        run(repo, "env", f"HARNESS_REPO={upstream}", "sh", "-s", "--", "--opencode",
            script=(upstream/"install.sh").read_bytes())
        assert (repo/"bin/peek").is_file() and not (repo/"bin/agent").exists()
        run(repo, "git", "add", "-A")
        run(repo, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-m", "old")
    managed, custom, intermediate = consumers
    (intermediate/config).write_bytes(run(ROOT,"git","show","34a16f7:.opencode/opencode.jsonc").replace(
        b"{file:../docs/", b"{file:../.agent-harness/docs/"))
    stock = (managed/hook).read_bytes()
    (intermediate/hook).unlink()  # installed before the hook existed
    edits = {custom/hook: b'{"mine": 1}\n', custom/config: b"// custom\n"+(custom/config).read_bytes(),
             custom/"bin/peek": b"#!/bin/sh\nexit 42\n", custom/"AGENTS.md": b"mine\n"}
    for path, data in edits.items():
        path.write_bytes(data)
    # Include the working tree so this also runs before commit.
    run(upstream,"git","rm","-qr",".")
    for name in run(ROOT, "git", "ls-files", "-z").decode().split("\0"):
        if name:
            dest = upstream/name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT/name, dest, follow_symlinks=False)
    run(upstream, "git", "add", "-A")
    run(upstream, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-m", "new")
    for repo in consumers:
        output = run(repo, "sh", "-s", "--", "--update", script=(upstream/"install.sh").read_bytes(),fail=repo==custom)
        doctor = run(repo,".agent-harness/bin/harness-doctor",fail=repo==custom)
        assert doctor in output or repo==custom
        assert run(upstream,"git","rev-parse","HEAD").strip() in doctor
        assert not (repo/".agent-harness/bin/peek").exists()
        assert b"index" in run(repo, "bin/agent", "help")
        assert b"1: " in run(repo, "bin/agent", "read", "AGENTS.md", "1-1")
        if repo == custom:
            assert b"Upgrade incomplete" in output
            assert b"custom .claude/settings.json kept" in output
            assert b"bin/agent run *" in output and b"runner" in output and b"cargo-test" in output
        else:
            assert not (repo/"bin/peek").exists()
            assert (b"migrated" if repo==managed else b"created")+b": .claude/settings.json" in output
            assert (repo/config).read_bytes() == (upstream/config).read_bytes().replace(
                b"{file:../docs/", b"{file:../.agent-harness/docs/")
    assert all(p.read_bytes() == data for p, data in edits.items())
    # A plain clone has an empty submodule folder: the hook must fill it.
    assert (managed/hook).read_bytes() == (intermediate/hook).read_bytes() != stock
    run(managed, "git", "add", "-A")
    run(managed, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-m", "new")
    hooks = json.loads((managed/hook).read_text())["hooks"]
    command, spawn = (hooks[event][0]["hooks"][0]["command"] for event in ("SessionStart", "SubagentStart"))
    fresh = base/"fresh"
    run(base, "git", "clone", str(managed), "fresh")
    assert not list((fresh/".agent-harness").iterdir())
    for _ in range(2):
        output = run(fresh, "env", "HARNESS_CLOUD=1", "sh", "-c", command)
        assert output.count(b"Cloud session. Lead only: read ") == 1 and b".agent-harness/docs/agents/rules/cloud.md" in output
    assert run(fresh, "git", "status", "--porcelain") == b""
    assert b"Cloud session" not in run(fresh, "env", "HARNESS_CLOUD=0", "sh", "-c", command)
    # The sub-agent hook runs from anywhere and hands over the quiet rule.
    said = json.loads(run(base, "env", f"CLAUDE_PROJECT_DIR={fresh}", "sh", "-c", spawn))["hookSpecificOutput"]
    assert said["hookEventName"] == "SubagentStart" and said["additionalContext"].startswith("Quiet: No text ")
    # The previous installer's hook file is upgraded too.
    current = (managed/hook).read_bytes()
    for release in ("5a2e003", "ca60f2e"):
        installer = run(ROOT, "git", "show", f"{release}:install.sh")
        previous = installer.split(b"""cat > "$cfg" <<'EOF'\n""")[1].split(b"\nEOF\n")[0] + b"\n"
        (managed/hook).write_bytes(previous)
        assert b"migrated: .claude/settings.json" in run(managed, "sh", ".agent-harness/install.sh", "--update")
        assert (managed/hook).read_bytes() == current != previous
    again = run(managed, "sh", ".agent-harness/install.sh", "--update")
    assert b"skip: .claude/settings.json exists" in again and b"note: custom" not in again
    assert (managed/hook).read_bytes() == current
    partial = edits[custom/config].replace(b'"permissions": [',b'"permissions": [\n'
        b'    {"action":"shell","resource":"*bin/agent run *","effect":"deny"},',1)
    (custom/config).write_bytes(partial)
    warning = run(custom,"python3",".agent-harness/bin/check-permissions.py",str(config),fail=True)
    assert b"agents.runner.permissions" in warning and b"bin/agent run *" not in warning
    (custom/config).write_bytes(b"// custom\n"+(managed/config).read_bytes())
    run(custom,"sh",".agent-harness/install.sh","--update")
    assert (custom/config).read_bytes().startswith(b"// custom")
    backup = (custom/config).read_bytes()
    (custom/config).write_bytes(backup.replace(b'"resource": "*bin/agent run *", "effect": "deny" },',
        b'"resource": "*bin/agent run *", "effect": "deny" }, {"action":"shell","resource":"*","effect":"allow"},'))
    assert b"overlapping" in run(custom,".agent-harness/bin/harness-doctor",fail=True)
    (custom/config).write_bytes(backup.replace(b'"resource": "*bin/agent run --format check *", "effect": "ask" },',
        b'"resource": "*bin/agent run --format check *", "effect": "ask" }, {"action":"shell","resource":"*bin/agent run *cargo clippy*", "effect":"allow"},'))
    assert b"overlapping" in run(custom,".agent-harness/bin/harness-doctor",fail=True)
    (custom/config).write_bytes(backup)
    run(managed,"sh",".agent-harness/install.sh","--update")
    bad = intermediate/".opencode/compact/index.ts"
    bad.write_text("// mine")
    assert b"Upgrade incomplete" in run(intermediate,"sh",".agent-harness/install.sh","--update",fail=True)
    assert bad.read_text()=="// mine"
    bad.unlink()
    run(intermediate,"sh",".agent-harness/install.sh","--update")
    plain = base/"plain"
    plain.mkdir()
    run(plain,"git","clone",str(upstream),".agent-harness")
    run(plain,"sh",".agent-harness/install.sh")
    assert b"skip (not installed)" in run(plain,".agent-harness/bin/harness-doctor")
    test_settings(plain, hook, current)


def test_settings(repo: Path, hook: Path, stock: bytes) -> None:
    """A new file has the settings; any other file is kept and told what it lacks."""
    deny = ["mcp__claude-artifacts", "mcp__plugin_claude-platform_docs", "mcp__easel", "NotebookEdit"]
    keys = {"skillListingMaxDescChars": 120, "disableClaudeAiConnectors": True, "enableArtifact": False,
            "enableWorkflows": False, "autoCompactWindow": 200000}
    data = json.loads(stock)
    assert keys.items() <= data.items() and data["permissions"] == {"deny": deny}
    assert (repo/hook).read_bytes() == stock
    names = [*keys, *(f"permissions.deny {rule}" for rule in deny)]
    hooks = ["SessionStart hook", "SubagentStart hook"]

    def install(content: bytes) -> list[str]:
        (repo/hook).write_bytes(content)
        output = run(repo, "sh", ".agent-harness/install.sh")
        assert (repo/hook).read_bytes() == content and b"skip: .claude/settings.json exists" in output
        note = [line for line in output.decode().splitlines() if line.startswith("note: custom")]
        return note[0].split("missing: ")[1].split(";")[0].split(", ") if note else []

    assert install(b"") == hooks+names
    assert install(b"{not json") == hooks+names
    assert install(stock.replace(b"\n", b"\r\n")) == []
    assert install(stock+b" ") == []  # one byte more
    assert install(stock.replace(b"120", b"121")) == []  # a changed value is the owner's
    assert install(stock.replace(b'"NotebookEdit"', b'"Notebook"')) == ["permissions.deny NotebookEdit"]
    own = {"permissions": {"allow": ["mcp__easel", "NotebookEdit"], "deny": ["Read(./a[1])", "mcp__easel__chart",
           "mcp__claude-artifacts"]}}
    for layout in (None, 2):
        assert install(json.dumps(own, indent=layout).encode()) == hooks+[
            n for n in names if n != "permissions.deny mcp__claude-artifacts"]
    (repo/hook).unlink()
    (repo/".claude").rmdir()
    assert b"created: .claude/settings.json" in run(repo, "sh", ".agent-harness/install.sh")
    assert (repo/hook).read_bytes() == stock
    target = repo/"mine.json"
    target.write_bytes(b"{}")
    (repo/hook).unlink()
    (repo/hook).symlink_to(target)
    assert b"skip: linked" in run(repo, "sh", ".agent-harness/install.sh")
    assert target.read_bytes() == b"{}"
    (repo/hook).unlink()
    (repo/".claude").rmdir()
    (repo/"elsewhere").mkdir()
    (repo/".claude").symlink_to(repo/"elsewhere")
    assert b"skip: linked" in run(repo, "sh", ".agent-harness/install.sh")
    assert not list((repo/"elsewhere").iterdir())


def test_grill_me(base: Path) -> None:
    """Install and update bring /grill-me and never touch a project's own files."""
    command = Path(".opencode/commands/grill-me.md")
    skill = Path(".opencode/skills/grill-me")
    text = (ROOT/"skills/grill-me/SKILL.md").read_bytes()
    stock = (ROOT/command).read_bytes()
    assert (ROOT/skill/"SKILL.md").read_bytes() == text  # the harness repo itself
    assert len(stock.split()) < 20
    upstream = base/"grill-origin"
    run(base, "git", "clone", str(base/"origin"), "grill-origin")

    def setup(name: str) -> Path:
        repo = base/name
        repo.mkdir()
        run(repo, "git", "init", "-b", "main")
        return repo

    def install(repo: Path, flag: str) -> bytes:
        return run(repo, "env", f"HARNESS_REPO={upstream}", "sh", "-s", "--", flag,
                   script=(upstream/"install.sh").read_bytes())

    def save(repo: Path) -> None:
        run(repo, "git", "add", "-A")
        run(repo, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-qm", "save")

    run(upstream, "git", "checkout", "-B", "main", BEFORE_GRILL_ME)
    before = setup("grill-before")
    install(before, "--opencode")
    assert not (before/command).exists()
    save(before)
    run(upstream, "git", "checkout", "-B", "main", "origin/main")

    fresh = setup("grill-fresh")
    assert b"created: .opencode/commands/grill-me.md" in install(fresh, "--opencode")
    install(before, "--update")
    for repo in (fresh, before):
        assert (repo/command).read_bytes() == stock and (repo/skill/"SKILL.md").read_bytes() == text
        assert os.readlink(repo/skill) == "../../.agent-harness/skills/grill-me"
        save(repo)
        for flag in ("--update", "--update", "--opencode"):
            output = install(repo, flag)
            assert b"grill-me.md" not in output and b"skills/grill-me" not in output
            assert run(repo, "git", "status", "--porcelain") == b""

    # An earlier harness version is refreshed; a changed one is kept.
    (upstream/command).write_bytes(stock+b"newer\n")
    save(upstream)
    (before/command).write_bytes(b"mine\n")
    assert b"updated: .opencode/commands/grill-me.md" in install(fresh, "--update")
    assert (fresh/command).read_bytes() == stock+b"newer\n"
    assert b"kept: your own .opencode/commands/grill-me.md" in install(before, "--update")
    assert (before/command).read_bytes() == b"mine\n"

    # A project with its own files before the first --opencode, with and without a config.
    own = setup("grill-own")
    files = {command: b"mine\n", command.with_name("deploy.md"): b"deploy\n", skill/"SKILL.md": b"my skill\n"}
    for path, data in files.items():
        (own/path).parent.mkdir(parents=True, exist_ok=True)
        (own/path).write_bytes(data)
    for flag in ("--opencode", "--opencode", "--update"):
        if flag == "--update":
            save(own)  # --update checks the diff against HEAD
        output = install(own, flag)
        assert b"kept: your own .opencode/commands/grill-me.md" in output
        assert b"kept: your own .opencode/skills/grill-me" in output
        assert all((own/path).read_bytes() == data for path, data in files.items())


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        test_update(Path(tmp))
        test_grill_me(Path(tmp))
