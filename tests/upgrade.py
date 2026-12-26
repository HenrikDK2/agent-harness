"""Exercise the published update command against the actual pre-rename installer."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import re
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


def snapshot(upstream: Path) -> None:
    """Commit this working tree there, so the tests also run before commit."""
    run(upstream,"git","rm","-qr",".")
    for name in run(ROOT, "git", "ls-files", "-z", "--cached", "--others", "--exclude-standard").decode().split("\0"):
        if name and os.path.lexists(ROOT/name):
            dest = upstream/name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT/name, dest, follow_symlinks=False)
    run(upstream, "git", "add", "-A")
    run(upstream, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "--allow-empty", "-m", "new")


def each(work, items) -> None:
    """Independent repositories, so their installs run at once."""
    with ThreadPoolExecutor() as pool:
        list(pool.map(work, items))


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
        assert (repo/"bin/peek").is_file() and (repo/"bin/branch").is_file() and not (repo/"bin/agent").exists()
        run(repo, "git", "add", "-A")
        run(repo, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-m", "old")
    managed, custom, intermediate = consumers
    (intermediate/config).write_bytes(run(ROOT,"git","show","34a16f7:.opencode/opencode.jsonc").replace(
        b"{file:../docs/", b"{file:../.agent-harness/docs/"))
    stock = (managed/hook).read_bytes()
    (intermediate/hook).unlink()  # installed before the hook existed
    edits = {custom/hook: b'{"mine": 1}\n', custom/config: b"// custom\n"+(custom/config).read_bytes(),
             custom/"bin/peek": b"#!/bin/sh\nexit 42\n", custom/"bin/branch": b"#!/bin/sh\nexit 43\n",
             custom/"AGENTS.md": b"mine\n"}
    for path, data in edits.items():
        path.write_bytes(data)
    snapshot(upstream)
    def update(repo: Path) -> None:
        output = run(repo, "sh", "-s", "--", "--update", script=(upstream/"install.sh").read_bytes(),fail=repo==custom)
        doctor = run(repo,".agent-harness/bin/agent","harness","doctor",fail=repo==custom)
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
            assert not (repo/"bin/branch").exists()
            assert b"removed: obsolete bin/branch shim" in output
            assert (b"migrated" if repo==managed else b"created")+b": .claude/settings.json" in output
            assert (repo/config).read_bytes() == (upstream/config).read_bytes().replace(
                b"{file:../docs/", b"{file:../.agent-harness/docs/")

    each(update, consumers)
    # An owner's settings keep what they had and gain the lookup hook alone.
    merged = json.loads((custom/hook).read_text())
    assert merged.pop("hooks").keys() == {"PreToolUse"} and merged == json.loads(edits[custom/hook])
    assert all(p.read_bytes() == data for p, data in edits.items() if p != custom/hook)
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
    def from_release(release: str) -> None:
        managed = base/f"release-{release}"
        shutil.copytree(base/"managed", managed, symlinks=True)
        installer = run(ROOT, "git", "show", f"{release}:install.sh")
        previous = installer.split(b"""cat > "$cfg" <<'EOF'\n""")[1].split(b"\nEOF\n")[0] + b"\n"
        (managed/hook).write_bytes(previous)
        if release == "3b7e281":
            assert run(managed, "git", "hash-object", "--no-filters", str(hook)).strip() == b"b43d8cf961e8b9c7eacfc741cb0511f155149846"
        assert b"migrated: .claude/settings.json" in run(managed, "sh", ".agent-harness/install.sh", "--update")
        assert (managed/hook).read_bytes() == current != previous

    each(from_release, ("5a2e003", "ca60f2e", "bb8a5b2", "439adca", "3b7e281"))
    again = run(managed, "sh", ".agent-harness/install.sh", "--update")
    assert b"skip: .claude/settings.json exists" in again and b"note: custom" not in again
    assert (managed/hook).read_bytes() == current
    # Sub-agents with few tools are added once; an owner's file is kept.
    mine = managed/".claude/agents/scout.md"
    mine.write_bytes(b"mine\n")
    (managed/".claude/agents/runner.md").unlink()
    run(managed, "sh", ".agent-harness/install.sh", "--update")
    assert mine.read_bytes() == b"mine\n"
    for name in ("reviewer", "runner"):
        text = (managed/f".claude/agents/{name}.md").read_text()
        assert f"name: {name}\n" in text and "tools: Read, Bash, Grep, Glob\n" in text
        read = re.findall(r"`(\.agent-harness/[^`]+)`", text)
        assert read and all((managed/f).is_file() for f in read), read
    partial = edits[custom/config].replace(b'"permissions": [',b'"permissions": [\n'
        b'    {"action":"shell","resource":"*bin/agent run *","effect":"deny"},',1)
    (custom/config).write_bytes(partial)
    warning = run(custom,"python3",".agent-harness/lib/permissions.py",str(config),fail=True)
    assert b"agents.runner.permissions" in warning and b"bin/agent run *" not in warning
    (custom/config).write_bytes(b"// custom\n"+(managed/config).read_bytes())
    run(custom,"sh",".agent-harness/install.sh","--update")
    assert (custom/config).read_bytes().startswith(b"// custom")
    backup = (custom/config).read_bytes()
    (custom/config).write_bytes(backup.replace(b'"resource": "*bin/agent run *", "effect": "deny" },',
        b'"resource": "*bin/agent run *", "effect": "deny" }, {"action":"shell","resource":"*","effect":"allow"},'))
    assert b"overlapping" in run(custom,".agent-harness/bin/agent","harness","doctor",fail=True)
    (custom/config).write_bytes(backup.replace(b'"resource": "*bin/agent run --format check *", "effect": "ask" },',
        b'"resource": "*bin/agent run --format check *", "effect": "ask" }, {"action":"shell","resource":"*bin/agent run *cargo clippy*", "effect":"allow"},'))
    assert b"overlapping" in run(custom,".agent-harness/bin/agent","harness","doctor",fail=True)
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
    assert sorted(p.name for p in (plain/"bin").iterdir()) == ["agent"]
    assert b"skip (not installed)" in run(plain,".agent-harness/bin/agent","harness","doctor")
    test_settings(plain, hook, current)
    test_hook(plain, json.loads(current)["hooks"]["PreToolUse"][0]["hooks"][0]["command"])
    # An update fills the empty submodule folder of a fresh clone, then moves on from the recorded commit.
    run(base, "git", "clone", str(managed), "unfetched")
    unfetched = base/"unfetched"
    assert not list((unfetched/".agent-harness").iterdir())
    with (upstream/".opencode/compact/logic.ts").open("a") as f:
        f.write("// newer\n")
    run(upstream, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-qam", "newer")
    run(unfetched, "sh", "-s", "--", "--update", script=(upstream/"install.sh").read_bytes())
    assert (unfetched/".opencode/compact/logic.ts").read_bytes().endswith(b"// newer\n")
    assert run(upstream,"git","rev-parse","HEAD") == run(unfetched/".agent-harness","git","rev-parse","HEAD")


def test_hook(repo: Path, command: str) -> None:
    """A lookup is refused with the command to send, which passes. All else runs as written."""
    (repo/"notes.txt").write_text("alpha\nbeta\n")

    def claude(sent: str, tool: str = "Bash", env: tuple[str, ...] = ()) -> tuple[int, str]:
        data = json.dumps(dict(tool_name=tool, tool_input=dict(command=sent), cwd=str(repo)))
        p = subprocess.run(["sh", "-c", command], cwd=repo, input=data, capture_output=True, text=True,
                           env=dict(os.environ, CLAUDE_PROJECT_DIR=str(repo)) | dict(e.split("=", 1) for e in env))
        return p.returncode, p.stderr

    (repo/"src").mkdir()
    (repo/"src/a.txt").write_text("x\n")

    def refused(sent: str) -> str:
        code, said = claude(sent)
        assert code == 2 and "Send this instead:\n" in said, (sent, code, said)
        resent = said.split("Send this instead:\n", 1)[1].rstrip("\n")
        assert claude(resent) == (0, ""), resent
        return resent

    for sent, want, out in (
        ("cat notes.txt", "bin/agent read --as=cat notes.txt", b"beta"),
        ("grep -rn x src", "bin/agent find --as=grep -rn x src", b"x"),
        ("sed -n 1,20p notes.txt", "bin/agent read --as=sed -n 1,20p notes.txt", b"beta"),
    ):
        assert refused(sent) == want and out in run(repo, "sh", "-c", want), sent
    for sent, out in (("grep -n beta notes.txt", b"beta"), ("cat notes.txt | head -1", b"alpha"),
                      ("cd . && sed -n 2p notes.txt", b"beta"), ("grep -r beta .", b"beta")):
        assert out in run(repo, "sh", "-c", refused(sent)), sent
    # With Git the command can be the one that the OpenCode guard suggests.
    run(repo, "git", "init", "-q")
    for sent in ("grep -r beta .", "tail -f notes.txt"):
        assert b"beta" in run(repo, "sh", "-c", refused(sent)), sent
    for sent in ("git status", "echo grep", "ps | grep x", "git log | head -1", "cat > new.txt <<'E'\nx\nE",
                 "sed -i s/a/b/ notes.txt", "grep beta notes.txt > out.txt", "git show HEAD:notes.txt",
                 "cat /etc/hostname", "tail -f /var/log/x",
                 "bin/agent read notes.txt 1-2", "bin/agent find beta notes.txt", "cat", ""):
        assert claude(sent) == (0, ""), sent
    assert claude("grep beta notes.txt", tool="Read") == (0, "")
    assert claude("grep beta notes.txt", env=("CLAUDE_PROJECT_DIR=/nonexistent",)) == (0, "")
    broken = subprocess.run(["sh", "-c", command], cwd=repo, input="not json", capture_output=True, text=True,
                            env=dict(os.environ, CLAUDE_PROJECT_DIR=str(repo)))
    assert (broken.returncode, broken.stderr) == (0, "")


def test_local_compaction(base: Path) -> None:
    """A local session gets its own size once; a cloud session and an owner's size stay as they are."""
    repo = base/"local-compaction"
    run(base, "git", "init", "-q", str(repo))
    (repo/".claude").mkdir()
    (repo/".claude/settings.json").write_text("{}")
    file = repo/".claude/settings.local.json"
    haiku = {"claude-haiku-5-5": {"autoCompactWindow": 90000}}

    def start(**extra: str) -> None:
        env = {k: v for k, v in os.environ.items() if k not in ("CLAUDE_CODE_REMOTE", "HARNESS_CLOUD")}
        env.update(CLAUDE_PROJECT_DIR=str(repo), AGENT_HARNESS_NO_SYNC="1", **extra)
        subprocess.run([str(ROOT/"bin/agent"),"harness","sync"], cwd=repo, env=env, check=True, capture_output=True)

    start(CLAUDE_CODE_REMOTE="true")
    assert not file.exists()
    start()
    assert json.loads(file.read_text()) == {"autoCompactWindow": 300000, "modelSettings": haiku}
    assert b"settings.local" not in run(repo, "git", "status", "--porcelain", "-uall")

    file.write_text('{"model": "opus", "modelSettings": {"claude-haiku-5-5": {"effortLevel": "low"}}}')
    start()
    merged = json.loads(file.read_text())
    assert merged == {"model": "opus", "autoCompactWindow": 300000, "modelSettings": {
        "claude-haiku-5-5": {"autoCompactWindow": 90000, "effortLevel": "low"}}}, merged
    for kept in ('{"autoCompactWindow": 500000}', "{not json", "[]"):
        file.write_text(kept)
        start()
        assert file.read_text() == kept, kept


def test_settings(repo: Path, hook: Path, stock: bytes) -> None:
    """A new file has the settings; any other file is kept and told what it lacks."""
    deny = ["mcp__claude-artifacts", "mcp__plugin_claude-platform_docs", "mcp__easel", "NotebookEdit", "WrapUp"] + [
        "mcp__claude-code-remote__" + n for n in (
            "create_trigger", "update_trigger", "delete_trigger", "fire_trigger", "get_trigger", "list_triggers",
            "list_computer_folders", "request_computer_folder")]
    keys = {"skillListingMaxDescChars": 120, "disableClaudeAiConnectors": True, "enableArtifact": False,
            "enableWorkflows": False, "autoCompactWindow": 400000,
            "modelSettings": {"claude-haiku-5-5": {"autoCompactWindow": 90000}}}
    data = json.loads(stock)
    assert keys.items() <= data.items() and data["permissions"] == {"deny": deny}
    assert data["env"] == {"CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH": "2"}  # lets a worker start its scout
    assert [entry.get("matcher") for entry in data["hooks"]["SessionStart"]] == ["startup|clear|compact"]
    assert (repo/hook).read_bytes() == stock
    names = [*keys, *data["env"], *(f"permissions.deny {rule}" for rule in deny)]
    hooks = ["SessionStart hook", "SubagentStart hook"]
    ours = json.loads(stock)["hooks"]["PreToolUse"]

    def install(content: bytes) -> list[str]:
        (repo/hook).write_bytes(content)
        output = run(repo, "sh", ".agent-harness/install.sh")
        assert (repo/hook).read_bytes() == content and b"skip: .claude/settings.json exists" in output
        note = [line for line in output.decode().splitlines() if line.startswith("note: custom")]
        return note[0].split("missing: ")[1].split(";")[0].split(", ") if note else []

    # What is no JSON object, or has hooks of another shape, is left as it is.
    for odd in (b"", b"{not json", b"[]", b'{"hooks": []}', b'{"hooks": {"PreToolUse": {}}}', b'{"a": 1} // mine'):
        assert install(odd) == hooks+["PreToolUse hook"]+names, odd
    assert install(stock.replace(b"\n", b"\r\n")) == []
    assert install(stock+b" ") == []  # one byte more
    assert install(stock.replace(b"120", b"121")) == []  # a changed value is the owner's
    assert install(stock.replace(b'"NotebookEdit"', b'"Notebook"')) == ["permissions.deny NotebookEdit"]
    own = {"permissions": {"allow": ["mcp__easel", "NotebookEdit"], "deny": ["Read(./a[1])", "mcp__easel__chart",
           "mcp__claude-artifacts"]}}
    theirs = {"matcher": "Bash", "hooks": [{"type": "command", "command": "true"}]}
    for layout, extra in ((None, {}), (4, {"hooks": {"PreToolUse": [theirs], "Stop": []}})):
        (repo/hook).write_text(json.dumps(dict(own, **extra), indent=layout))
        (repo/hook).chmod(0o640)
        output = run(repo, "sh", ".agent-harness/install.sh")
        assert b"merged: PreToolUse lookup hook" in output
        merged = json.loads((repo/hook).read_text())
        assert merged.pop("hooks") == dict(extra.get("hooks", {}), PreToolUse=[*([theirs] if extra else []), *ours])
        assert merged == own and (repo/hook).stat().st_mode & 0o777 == 0o640
        assert sorted(p.name for p in (repo/".claude").iterdir()) == ["agents", "settings.json"]
        note = output.decode().split("missing: ")[1].split(";")[0].split(", ")
        assert note == hooks+[n for n in names if n != "permissions.deny mcp__claude-artifacts"]
        again = (repo/hook).read_bytes()
        assert b"merged" not in run(repo, "sh", ".agent-harness/install.sh") and (repo/hook).read_bytes() == again
    # An entry that names the hook is the owner's, also one that does nothing.
    assert "PreToolUse hook" not in install(b'{"hooks": {"PreToolUse": [{"command": ": claude-lookups"}]}}')
    shutil.rmtree(repo/".claude")
    assert b"created: .claude/settings.json" in run(repo, "sh", ".agent-harness/install.sh")
    assert (repo/hook).read_bytes() == stock
    target = repo/"mine.json"
    target.write_bytes(b"{}")
    (repo/hook).unlink()
    (repo/hook).symlink_to(target)
    assert b"skip: linked" in run(repo, "sh", ".agent-harness/install.sh")
    assert target.read_bytes() == b"{}"
    shutil.rmtree(repo/".claude")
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
    origin = base/"grill-source"
    run(base, "git", "clone", "--no-hardlinks", str(ROOT), "grill-source")
    run(origin, "git", "checkout", "-B", "main")
    snapshot(origin)
    upstream = base/"grill-origin"
    run(base, "git", "clone", str(origin), "grill-origin")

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
    def reinstall(repo: Path) -> None:
        assert (repo/command).read_bytes() == stock and (repo/skill/"SKILL.md").read_bytes() == text
        assert os.readlink(repo/skill) == "../../.agent-harness/skills/grill-me"
        save(repo)
        for flag in ("--update", "--update", "--opencode"):
            output = install(repo, flag)
            assert b"grill-me.md" not in output and b"skills/grill-me" not in output
            assert run(repo, "git", "status", "--porcelain") == b""

    each(reinstall, (fresh, before))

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


def test_hardening(base: Path) -> None:
    """Installer --global guards/escaping, harness sync no-EOL workflows, and doctor nested symlinks."""
    # 1. --global cannot be combined with --update or --opencode
    for combo in (("--global", "--update"), ("--global", "--opencode")):
        p = subprocess.run(["sh", str(ROOT/"install.sh"), *combo], cwd=base, capture_output=True, text=True)
        assert p.returncode == 2, (combo, p.returncode, p.stderr)

    upstream = base / "hardening-origin"
    run(base, "git", "clone", "--no-hardlinks", str(ROOT), "hardening-origin")
    snapshot(upstream)

    # 2. --global escapes newlines and quotes in HOME when writing ~/.gemini/config/hooks.json
    home = base / "home'with\nnewline"
    home.mkdir()
    p = subprocess.run(["sh", str(ROOT/"install.sh"), "--global"], cwd=base,
                       env=dict(os.environ, HOME=str(home), HARNESS_REPO=str(upstream), GIT_ALLOW_PROTOCOL="file"),
                       capture_output=True, text=True)
    assert p.returncode == 0, (p.stdout, p.stderr)
    hooks = json.loads((home/".gemini/config/hooks.json").read_text(encoding="utf-8"))
    assert "agent-harness-sync" in hooks and hooks["agent-harness-sync"]["SessionStart"]
    cmd = hooks["agent-harness-sync"]["SessionStart"][0]["command"]
    assert cmd.endswith("/bin/agent' harness sync --json"), cmd

    # 3. harness sync preserves heading from a workflow file without a trailing newline
    wf_repo = base / "no-eol-wf"
    wf_repo.mkdir()
    run(wf_repo, "git", "init", "-q")
    (wf_repo/".agent/workflows").mkdir(parents=True)
    (wf_repo/".agent/workflows/sample.md").write_bytes(b"# No Newline Title")
    subprocess.run([str(ROOT/"bin/agent"), "harness", "sync"], cwd=wf_repo,
                   env=dict(os.environ, AGENT_HARNESS_NO_SYNC="1"), check=True, capture_output=True)
    assert "No Newline Title" in (wf_repo/".agent/workflows/sample.md").read_text(encoding="utf-8")

    # 4. harness doctor flags nested symlinks inside .opencode/compact/ even when diff -qr matches bytes
    doc_repo = base / "doctor-link"
    doc_repo.mkdir()
    run(doc_repo, "git", "init", "-q", "-b", "main")
    run(doc_repo, "env", f"HARNESS_REPO={upstream}", "sh", "-s", "--", "--opencode",
        script=(ROOT/"install.sh").read_bytes())
    src_sub = doc_repo / ".agent-harness/.opencode/compact/sub"
    dst_sub = doc_repo / ".opencode/compact/sub"
    src_sub.mkdir()
    dst_sub.mkdir()
    (src_sub/"same.ts").write_text("export const x = 1\n")
    (dst_sub/"same.ts").symlink_to(src_sub/"same.ts")
    p_doc = subprocess.run([str(ROOT/"bin/agent"), "harness", "doctor"], cwd=doc_repo,
                           capture_output=True, text=True)
    assert p_doc.returncode != 0 and "link:sub" in p_doc.stdout, (p_doc.returncode, p_doc.stdout, p_doc.stderr)

    # 5. claude-lookups.mjs caches stripped .mjs under XDG_CACHE_HOME, re-checks launcher dependencies, and safely falls back on symlinked cache dir
    cache_ok = base / "hook-cache-ok"
    payload = json.dumps({"tool_name": "Bash", "tool_input": {"command": "rg foo README.md"}, "cwd": str(ROOT)})
    for _ in range(2):
        p_hook = subprocess.run(["node", str(ROOT/"lib/claude-lookups.mjs")], cwd=ROOT, input=payload,
                                env=dict(os.environ, CLAUDE_PROJECT_DIR=str(ROOT), XDG_CACHE_HOME=str(cache_ok)),
                                capture_output=True, text=True)
        assert p_hook.returncode == 2 and "bin/agent" in p_hook.stderr, (p_hook.returncode, p_hook.stderr)
    cached_files = list((cache_ok / "agent-peek/claude-lookups").rglob("lookups.mjs"))
    assert len(cached_files) == 1, cached_files
    # Backslash-escaped newlines in JSON payload must not be skipped by raw prefilter.
    esc_payload = json.dumps({"tool_name": "Bash", "tool_input": {"command": "echo ok\ncat README.md"}, "cwd": str(ROOT)})
    p_esc = subprocess.run(["node", str(ROOT/"lib/claude-lookups.mjs")], cwd=ROOT, input=esc_payload,
                           env=dict(os.environ, CLAUDE_PROJECT_DIR=str(ROOT), XDG_CACHE_HOME=str(cache_ok)),
                           capture_output=True, text=True)
    assert p_esc.returncode == 2 and "bin/agent" in p_esc.stderr, (p_esc.returncode, p_esc.stderr)
    # Changing a launcher dependency without touching bin/agent must never serve a stale refusal.
    dep_repo = base / "hook-dep-change"
    (dep_repo / "bin").mkdir(parents=True)
    (dep_repo / "README.md").write_text("foo\n", encoding="utf-8")
    dep_flag = dep_repo / "dep.ok"
    dep_flag.write_text("1\n", encoding="utf-8")
    launcher = dep_repo / "bin/agent"
    launcher.write_text(f"#!/bin/sh\n[ -f '{dep_flag}' ] && echo '--as='\n", encoding="utf-8")
    launcher.chmod(0o755)
    dep_payload = json.dumps({"tool_name": "Bash", "tool_input": {"command": "cat README.md"}, "cwd": str(dep_repo)})
    p_dep1 = subprocess.run(["node", str(ROOT/"lib/claude-lookups.mjs")], cwd=dep_repo, input=dep_payload,
                            env=dict(os.environ, CLAUDE_PROJECT_DIR=str(dep_repo), XDG_CACHE_HOME=str(cache_ok)),
                            capture_output=True, text=True)
    assert p_dep1.returncode == 2, (p_dep1.returncode, p_dep1.stderr)
    dep_flag.unlink()
    p_dep2 = subprocess.run(["node", str(ROOT/"lib/claude-lookups.mjs")], cwd=dep_repo, input=dep_payload,
                            env=dict(os.environ, CLAUDE_PROJECT_DIR=str(dep_repo), XDG_CACHE_HOME=str(cache_ok)),
                            capture_output=True, text=True)
    assert p_dep2.returncode == 0 and p_dep2.stderr == "", (p_dep2.returncode, p_dep2.stderr)
    cache_sym = base / "hook-cache-sym"
    cache_sym.mkdir()
    target_dir = base / "hook-sym-target"
    target_dir.mkdir()
    (cache_sym / "agent-peek").symlink_to(target_dir)
    p_sym = subprocess.run(["node", str(ROOT/"lib/claude-lookups.mjs")], cwd=ROOT, input=payload,
                           env=dict(os.environ, CLAUDE_PROJECT_DIR=str(ROOT), XDG_CACHE_HOME=str(cache_sym)),
                           capture_output=True, text=True)
    assert p_sym.returncode == 2 and "bin/agent" in p_sym.stderr and list(target_dir.iterdir()) == []
    cache_ww = base / "hook-cache-ww"
    (cache_ww / "agent-peek").mkdir(parents=True)
    os.chmod(cache_ww / "agent-peek", 0o777)
    p_ww = subprocess.run(["node", str(ROOT/"lib/claude-lookups.mjs")], cwd=ROOT, input=payload,
                          env=dict(os.environ, CLAUDE_PROJECT_DIR=str(ROOT), XDG_CACHE_HOME=str(cache_ww)),
                          capture_output=True, text=True)
    assert p_ww.returncode == 2 and not (cache_ww / "agent-peek/claude-lookups").exists()

    # 6. claude-lookups.mjs --merge does not skip when unrelated field mentions "claude-lookups"
    cfg_sub = base / "settings-sub.json"
    cfg_sub.write_text('{"description": "do not use claude-lookups", "hooks": {}}\n', encoding="utf-8")
    p_merge = subprocess.run(["node", str(ROOT/"lib/claude-lookups.mjs"), "--merge", str(cfg_sub)],
                             cwd=ROOT, capture_output=True, text=True)
    assert p_merge.returncode == 0, p_merge.stderr
    merged_sub = json.loads(cfg_sub.read_text(encoding="utf-8"))
    assert merged_sub["hooks"]["PreToolUse"], merged_sub

    # 7. harness doctor flags broken symlink .opencode/compact as DRIFT (not skip) and refuses FIFO opencode.jsonc without hanging
    broken_repo = base / "doctor-broken-link"
    broken_repo.mkdir()
    run(broken_repo, "git", "init", "-q", "-b", "main")
    run(broken_repo, "env", f"HARNESS_REPO={upstream}", "sh", "-s", "--", script=(ROOT/"install.sh").read_bytes())
    (broken_repo / ".opencode").mkdir()
    (broken_repo / ".opencode/compact").symlink_to(broken_repo / "nonexistent")
    p_bl = subprocess.run([str(ROOT/"bin/agent"), "harness", "doctor"], cwd=broken_repo, capture_output=True, text=True, timeout=5)
    assert p_bl.returncode != 0 and "DRIFT" in p_bl.stdout, (p_bl.returncode, p_bl.stdout, p_bl.stderr)
    (broken_repo / ".opencode/compact").unlink()
    (broken_repo / ".opencode/compact").mkdir()
    os.mkfifo(broken_repo / ".opencode/opencode.jsonc")
    p_fifo = subprocess.run([str(ROOT/"bin/agent"), "harness", "doctor"], cwd=broken_repo, capture_output=True, text=True, timeout=5)
    assert p_fifo.returncode != 0 and "non-regular" in p_fifo.stdout, (p_fifo.returncode, p_fifo.stdout, p_fifo.stderr)


def test_t3code(base: Path) -> None:
    """Default install and --update scaffold t3.json and .agents/skills/grill-me safely."""
    upstream = base / "t3-origin"
    run(base, "git", "clone", "--no-hardlinks", str(ROOT), "t3-origin")
    snapshot(upstream)

    repo = base / "t3-consumer"
    repo.mkdir()
    run(repo, "git", "init", "-q", "-b", "main")
    out = run(repo, "env", f"HARNESS_REPO={upstream}", "sh", "-s", "--", script=(ROOT/"install.sh").read_bytes())
    assert b"created: t3.json" in out, out
    assert b"linked: .agents/skills/grill-me" in out, out
    t3_cfg = repo / "t3.json"
    assert json.loads(t3_cfg.read_text(encoding="utf-8")) == {
        "$schema": "https://t3.codes/schema/t3.json",
        "worktreeSubmodules": "top-level",
    }
    skill = repo / ".agents/skills/grill-me"
    assert os.readlink(skill) == "../../.agent-harness/skills/grill-me"
    assert b"t3_config: ok" in run(repo, ".agent-harness/bin/agent", "harness", "doctor")

    run(repo, "git", "add", "-A")
    run(repo, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-qm", "init")
    out_upd = run(repo, "sh", ".agent-harness/install.sh", "--update")
    assert b"skills/grill-me" not in out_upd, out_upd
    assert b"skip: t3.json exists" in out_upd, out_upd
    assert run(repo, "git", "status", "--porcelain") == b""

    # Custom t3.json without worktreeSubmodules is preserved with an advisory note
    t3_cfg.write_text('{"defaultThreadEnvMode":"worktree"}\n', encoding="utf-8")
    out_custom = run(repo, "sh", ".agent-harness/install.sh")
    assert b"missing: worktreeSubmodules" in out_custom, out_custom
    assert t3_cfg.read_text(encoding="utf-8") == '{"defaultThreadEnvMode":"worktree"}\n'
    doc_note = run(repo, ".agent-harness/bin/agent", "harness", "doctor")
    assert b"t3_config: ok" in doc_note and b"missing worktreeSubmodules" in doc_note, doc_note

    # Malformed, symlinked, and FIFO t3.json fail harness doctor without hanging
    t3_cfg.write_text("{not json", encoding="utf-8")
    p_bad = subprocess.run([str(repo/".agent-harness/bin/agent"), "harness", "doctor"], cwd=repo,
                           capture_output=True, text=True, timeout=5)
    assert p_bad.returncode != 0 and "t3_config: DRIFT" in p_bad.stdout, (p_bad.returncode, p_bad.stdout)
    target = repo / "other.json"
    target.write_text('{"worktreeSubmodules":"top-level"}\n', encoding="utf-8")
    t3_cfg.unlink()
    t3_cfg.symlink_to(target)
    out_sym = run(repo, "sh", ".agent-harness/install.sh", fail=True)
    assert b"skip: linked or non-file t3.json" in out_sym, out_sym
    p_sym = subprocess.run([str(repo/".agent-harness/bin/agent"), "harness", "doctor"], cwd=repo,
                           capture_output=True, text=True, timeout=5)
    assert p_sym.returncode != 0 and "t3_config: DRIFT (linked" in p_sym.stdout, (p_sym.returncode, p_sym.stdout)
    t3_cfg.unlink()
    os.mkfifo(t3_cfg)
    p_fifo = subprocess.run([str(repo/".agent-harness/bin/agent"), "harness", "doctor"], cwd=repo,
                            capture_output=True, text=True, timeout=5)
    assert p_fifo.returncode != 0 and "t3_config: DRIFT" in p_fifo.stdout, (p_fifo.returncode, p_fifo.stdout)
    t3_cfg.unlink()

    # Custom and symlinked .agents/skills are preserved safely
    skill.unlink()
    skill.mkdir(parents=True)
    (skill / "SKILL.md").write_text("custom\n", encoding="utf-8")
    out_own = run(repo, "sh", ".agent-harness/install.sh")
    assert b"kept: your own .agents/skills/grill-me" in out_own, out_own
    assert (skill / "SKILL.md").read_text(encoding="utf-8") == "custom\n"
    shutil.rmtree(repo / ".agents/skills")
    alt = base / "alt-skills"
    alt.mkdir()
    (repo / ".agents/skills").symlink_to(alt)
    out_slink = run(repo, "sh", ".agent-harness/install.sh")
    assert b"skip: .agents/skills/grill-me (linked folder in .agents)" in out_slink, out_slink
    assert list(alt.iterdir()) == []


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor() as pool:
        for done in [pool.submit(test, Path(tmp)) for test in (test_update, test_grill_me, test_local_compaction, test_hardening, test_t3code)]:
            done.result()
