"""Exercise the published update command against the actual pre-rename installer."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
OLD = "ce10b204c8f8c25d93914979543fd7566bcdde2e"


def run(cwd: Path, *args: str, script: bytes | None = None) -> bytes:
    p = subprocess.run(args, cwd=cwd, input=script, capture_output=True,
                       env=dict(os.environ, GIT_ALLOW_PROTOCOL="file"))
    assert not p.returncode, (args, p.stdout, p.stderr)
    return p.stdout + p.stderr


def test_update(base: Path) -> None:
    upstream = base/"origin"
    run(base, "git", "clone", "--no-hardlinks", str(ROOT), "origin")
    run(upstream, "git", "checkout", "-B", "main", OLD)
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
    edits = {custom/config: b"// custom\n"+(custom/config).read_bytes(),
             custom/"bin/peek": b"#!/bin/sh\nexit 42\n", custom/"AGENTS.md": b"mine\n"}
    for path, data in edits.items():
        path.write_bytes(data)
    # Include the working tree so this also runs before commit.
    run(upstream,"git","rm","-qr",".")
    for name in run(ROOT, "git", "ls-files", "-z").decode().split("\0"):
        if name:
            dest = upstream/name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT/name, dest)
    run(upstream, "git", "add", "-A")
    run(upstream, "git", "-c", "user.name=T", "-c", "user.email=t@example.org", "commit", "-m", "new")
    for repo in consumers:
        output = run(repo, "sh", "-s", "--", "--update", script=(upstream/"install.sh").read_bytes())
        assert not (repo/".agent-harness/bin/peek").exists()
        assert b"index" in run(repo, "bin/agent", "help")
        assert b"1: " in run(repo, "bin/agent", "read", "AGENTS.md", "1-1")
        if repo == custom:
            assert b"bin/agent run *" in output and b"runner" in output and b"cargo-test" in output
        else:
            assert not (repo/"bin/peek").exists()
            assert (repo/config).read_bytes() == (upstream/config).read_bytes().replace(
                b"{file:../docs/", b"{file:../.agent-harness/docs/")
    assert all(p.read_bytes() == data for p, data in edits.items())
    partial = edits[custom/config].replace(b'"permissions": [',b'"permissions": [\n'
        b'    {"action":"shell","resource":"*bin/agent run *","effect":"deny"},',1)
    (custom/config).write_bytes(partial)
    warning = run(custom,"python3",".agent-harness/bin/check-permissions.py",str(config))
    assert b"agents.runner.permissions" in warning and b"bin/agent run *" not in warning


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        test_update(Path(tmp))
