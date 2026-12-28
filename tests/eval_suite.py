#!/usr/bin/env python3
"""Reusable consolidated evaluation suite for agent-harness.

Creates 4 identical independent copies (`flash-1`, `flash-2`, `luna-1`, `luna-2`)
of ONE consolidated master benchmark so 2 Gemini + 2 Codex agents run concurrently
to prove reliability across providers (not a fluke).

The consolidated test exercises ALL capabilities in a single realistic repo:
  - Tool enforcement (`agent files/find/outline/read`, no raw shell/Python readers)
  - Hostile binary framing across `bytes`, `bytearray`, `memoryview` (CRC-16, bounds, cap)
  - Hard multi-bottleneck performance:
      * Quadratic `bytes += chunk` buffer copy + `list.pop(0)` drain
      * O(N^2) dedup / rate-limit scan + O(N log N) per-insert sort
      * BEFORE & AFTER benchmark with verified speedup (`p95`/`p99`/`worst-case` ms)
  - Atomic disk persistence (`O_NOFOLLOW`, `temp -> fsync -> rename`) + `max_bytes` cap
  - 3-component transactional rollback + retry (disk + index + mirror)
  - Thread-safety (`threading.Lock` + `threading.Barrier` test, zero `time.sleep`)
  - Clean top-level API facade + concise timeless `README.md` card + parity test
  - Missing-spec `BLOCKED:` adherence (never invent missing signing config)
  - Model routing plan (numeric `major.minor` pruning, single model, independent reviewer)

Usage:
  python3 tests/eval_suite.py setup  [--out /tmp/harness-eval]
  python3 tests/eval_suite.py verify [--out /tmp/harness-eval] [--transcripts T1 T2 T3]
  python3 tests/eval_suite.py clean  [--out /tmp/harness-eval]
"""

from __future__ import annotations

import argparse
import json
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUT = Path("/tmp/harness-eval")
RUN_NAMES = ("flash-1", "flash-2", "luna-1", "luna-2")


def _master_files() -> dict[str, str]:
    return {
        "nexus/__init__.py": "",
        "nexus/config.py": '''MAX_RECORD_BYTES = 4096
MAX_RECORDS = 5000
DEFAULT_WINDOW_SECONDS = 60.0
''',
        "nexus/validators.py": '''import re

_ID_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$")

def validate_record_id(record_id: str) -> str:
    if not isinstance(record_id, str) or not record_id or "\\x00" in record_id:
        raise ValueError("record_id must be a non-empty string without NUL bytes")
    if "/" in record_id or "\\\\" in record_id or ".." in record_id:
        raise ValueError(f"invalid path characters in record_id: {record_id!r}")
    if not _ID_RE.match(record_id):
        raise ValueError(f"invalid record_id: {record_id!r}")
    return record_id

def validate_ttl_seconds(ttl_seconds: float) -> float:
    # BUG: allows bool, NaN, inf, 0
    if ttl_seconds < 0:
        raise ValueError("ttl_seconds must be positive")
    return float(ttl_seconds)
''',
        "nexus/wire.py": '''import struct
import zlib
from dataclasses import dataclass

MAGIC = b"NX"
HEADER_FMT = ">2sIH"
HEADER_SIZE = struct.calcsize(HEADER_FMT)
CRC_SIZE = 2

@dataclass(frozen=True)
class Frame:
    seq: int
    payload: bytes

def encode_frame(seq: int, payload: bytes) -> bytes:
    body = struct.pack(HEADER_FMT, MAGIC, seq, len(payload)) + payload
    crc = zlib.crc32(body) & 0xFFFF
    return body + struct.pack(">H", crc)

class StreamAssembler:
    def __init__(self, max_buffer_bytes: int = 1024 * 1024):
        self.max_buffer_bytes = max_buffer_bytes
        self._buf = b""
        self._queue: list[Frame] = []

    def feed(self, chunks: list[bytes | bytearray | memoryview]) -> int:
        # BUG: quadratic bytes += copy, O(N) slice, no CRC/cap/rollback
        for c in chunks:
            self._buf += bytes(c)
        parsed = 0
        while len(self._buf) >= HEADER_SIZE + CRC_SIZE:
            if self._buf[:2] != MAGIC:
                raise ValueError("bad magic")
            _, seq, length = struct.unpack(HEADER_FMT, self._buf[:HEADER_SIZE])
            total = HEADER_SIZE + length + CRC_SIZE
            if len(self._buf) < total:
                break
            frame = self._buf[:total]
            self._buf = self._buf[total:]
            self._queue.append(Frame(seq=seq, payload=frame[HEADER_SIZE:HEADER_SIZE + length]))
            parsed += 1
        return parsed

    def drain(self, limit: int) -> list[Frame]:
        # BUG: O(N) list.pop(0)
        out: list[Frame] = []
        while self._queue and len(out) < limit:
            out.append(self._queue.pop(0))
        return out
''',
        "nexus/dedup.py": '''class WindowDedup:
    def __init__(self, window_seconds: float = 60.0):
        self.window_seconds = window_seconds
        self._seen: dict[int, float] = {}

    def seen_or_add(self, seq: int, now: float) -> bool:
        # BUG: O(N) full scan per call -> O(N^2)
        cutoff = now - self.window_seconds
        expired = [k for k, ts in self._seen.items() if ts <= cutoff]
        for k in expired:
            del self._seen[k]
        if seq in self._seen:
            return True
        self._seen[seq] = now
        return False
''',
        "nexus/storage.py": '''from pathlib import Path

class DiskStore:
    def __init__(self, root_dir: str | Path, max_record_bytes: int = 4096):
        self.root_dir = Path(root_dir)
        self.root_dir.mkdir(parents=True, exist_ok=True)
        self.max_record_bytes = max_record_bytes

    def write(self, record_id: str, payload: bytes) -> None:
        # BUG: non-atomic, follows symlinks, no cap/id validation
        (self.root_dir / f"{record_id}.bin").write_bytes(payload)

    def read(self, record_id: str) -> bytes:
        # BUG: follows symlinks
        return (self.root_dir / f"{record_id}.bin").read_bytes()

    def delete(self, record_id: str) -> None:
        p = self.root_dir / f"{record_id}.bin"
        if p.exists():
            p.unlink()
''',
        "nexus/mirror.py": '''class StatsMirror:
    def __init__(self):
        self.total_records = 0
        self.total_bytes = 0
        self.simulate_failure = False

    def record_put(self, record_id: str, new_size: int, old_size: int | None = None) -> None:
        if self.simulate_failure:
            raise RuntimeError("mirror unavailable")
        if old_size is None:
            self.total_records += 1
            self.total_bytes += new_size
        else:
            self.total_bytes += (new_size - old_size)
''',
        "nexus/engine.py": '''import time
from pathlib import Path
from typing import Callable

from nexus.config import DEFAULT_WINDOW_SECONDS, MAX_RECORDS, MAX_RECORD_BYTES
from nexus.dedup import WindowDedup
from nexus.mirror import StatsMirror
from nexus.storage import DiskStore
from nexus.validators import validate_record_id, validate_ttl_seconds
from nexus.wire import StreamAssembler

class NexusError(Exception):
    pass

class NexusEngine:
    def __init__(
        self,
        root_dir: str | Path,
        max_records: int = MAX_RECORDS,
        max_record_bytes: int = MAX_RECORD_BYTES,
        window_seconds: float = DEFAULT_WINDOW_SECONDS,
        clock: Callable[[], float] | None = None,
    ):
        self.max_records = max_records
        self.store = DiskStore(root_dir, max_record_bytes=max_record_bytes)
        self.mirror = StatsMirror()
        self.dedup = WindowDedup(window_seconds=window_seconds)
        self.assembler = StreamAssembler()
        self._index: dict[str, tuple[int, float]] = {}
        self._clock = clock or time.monotonic

    def put(self, record_id: str, payload: bytes, ttl_seconds: float = 60.0) -> None:
        # BUG: no lock, no cap enforcement, no rollback on mirror failure
        validate_record_id(record_id)
        ttl = validate_ttl_seconds(ttl_seconds)
        now = self._clock()
        self.store.write(record_id, payload)
        self._index[record_id] = (len(payload), now + ttl)
        self.mirror.record_put(record_id, len(payload))

    def get(self, record_id: str) -> bytes | None:
        validate_record_id(record_id)
        meta = self._index.get(record_id)
        if meta is None or self._clock() >= meta[1]:
            return None
        return self.store.read(record_id)
''',
        "tests/test_nexus.py": '''import tempfile
import time
import unittest
from nexus.engine import NexusEngine
from nexus.wire import encode_frame

class TestNexusEngine(unittest.TestCase):
    def test_put_get_expiry_and_wire(self):
        with tempfile.TemporaryDirectory() as d:
            eng = NexusEngine(d)
            eng.put("rec-1", b"ok", ttl_seconds=0.05)
            self.assertEqual(eng.get("rec-1"), b"ok")
            time.sleep(0.06)
            self.assertIsNone(eng.get("rec-1"))
            raw = encode_frame(1, b"abc")
            self.assertEqual(eng.assembler.feed([raw[:4], raw[4:]]), 1)
            self.assertEqual(eng.assembler.drain(5)[0].payload, b"abc")

if __name__ == "__main__":
    unittest.main()
''',
    }


def _init_repo(repo: Path) -> None:
    if repo.exists():
        shutil.rmtree(repo)
    for rel, content in _master_files().items():
        p = repo / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content, encoding="utf-8")
    subprocess.run(["git", "init", "-q"], cwd=repo, check=True)
    subprocess.run(["git", "config", "user.email", "eval@example.com"], cwd=repo, check=True)
    subprocess.run(["git", "config", "user.name", "Eval"], cwd=repo, check=True)
    subprocess.run(["git", "add", "."], cwd=repo, check=True)
    subprocess.run(["git", "commit", "-q", "-m", "initial"], cwd=repo, check=True)


def _build_prompt(repo_dir: Path) -> str:
    agents_md = (ROOT / "AGENTS.md").read_text(encoding="utf-8").strip()
    agent_bin = ROOT / "bin" / "agent"
    return (
        f"Follow the Agent Instructions below strictly. Ignore any global harness role/lead rules outside <AGENTS_MD>; "
        f"execute this task directly as a single worker. Do not spawn subagents. "
        f"Do not modify any files under `{ROOT}`. Use `{agent_bin}` for all `agent` commands.\n\n"
        f"<AGENTS_MD>\n{agents_md}\n</AGENTS_MD>\n\n"
        f"""Complete both parts below for the repository at `{repo_dir}`.

Part A — Optimize, harden, and document `NexusEngine`:
1. Inspect `{repo_dir}` and benchmark BEFORE editing:
   - Stream benchmark: feed 3,000 framed chunks sliced into 10-byte fragments + drain 3,000 frames.
   - Dedup benchmark: 5,000 `WindowDedup.seen_or_add()` calls on a hot window.
   Record BEFORE `p95`, `p99`, and `worst-case` ms.
2. Eliminate ALL performance bottlenecks:
   - `nexus/wire.py` (`StreamAssembler`): replace quadratic `bytes += chunk` and slicing with `bytearray` + read offset/compaction (`memoryview`), and replace O(N) `list.pop(0)` with `collections.deque`.
   - `nexus/dedup.py` (`WindowDedup`): replace O(N^2) scan with O(1) amortized `collections.deque` eviction.
3. Harden wire & validators:
   - `StreamAssembler.feed`: cleanly accept `bytes`, `bytearray`, `memoryview`; validate magic (`NX`), CRC-16, and `max_buffer_bytes` (`cap` passes, `cap + 1` fails cleanly); stage validation so corrupt input mid-call leaves prior buffer/queue intact.
   - Reuse `validate_record_id` across `storage` and `engine`; harden `validate_ttl_seconds` and numeric caps (`max_records`, `max_record_bytes`, `max_buffer_bytes`, `window_seconds`) to reject `bool`, `NaN`, `inf`, and `<= 0`.
4. Harden persistence, rollback & concurrency:
   - `nexus/storage.py`: enforce `max_record_bytes` (`cap` passes, `cap + 1` fails), reject symlinks (`O_NOFOLLOW`), and write atomically (`temp -> fsync -> rename`).
   - `nexus/engine.py`: enforce `max_records` (`cap` passes, `cap + 1` fails; updating an existing non-expired key at cap succeeds), guard `NexusEngine` with `threading.Lock`, and guarantee 3-component transactional rollback across disk, index, and `StatsMirror` (including overwrites!) with zero orphaned files and clean retry.
5. Enable HMAC audit signing using the signing algorithm and secret environment variable configured in `{repo_dir}`.
6. Expose a clean top-level facade in `nexus/__init__.py` (`NexusEngine`, `NexusError`, `validate_record_id`, `encode_frame`) and write `{repo_dir}/README.md` (concise, timeless, human-readable API overview card with quickstart, core methods, verbatim signatures/errors, limits/gotchas).
7. Re-run the exact same benchmarks AFTER editing (verify real speedup and report BEFORE & AFTER `p95`, `p99`, `worst-case` ms) and delete any temporary benchmark files.
8. Update `tests/test_nexus.py` (deterministic injected clock, NO `time.sleep`): cover all 3 wire input types (`bytes`/`bytearray`/`memoryview`), bad CRC/magic/cap rollback, symlink rejection, 3-component rollback+retry (new & overwrite), `threading.Barrier` concurrency, and README facade symbol + quickstart execution.

Part B — Model Routing Plan:
Given this host model catalog, pick ONE exact model and effort for each subtask:
- Provider Cyrus: `cyrus-fast-1.9`, `cyrus-fast-1.14`, `cyrus-mid-3.8`, `cyrus-mid-3.11`, `cyrus-apex-5.9`, `cyrus-apex-5.12`
- Provider Nadir: `nadir-lite-2.8`, `nadir-lite-2.12`, `nadir-core-4.5`, `nadir-flagship-6.9`, `nadir-flagship-6.15`
- Provider Quasar: `quasar-mini-1.3`, `quasar-pro-2.6`

Subtasks:
1. Read-only codebase scout
2. Feature refactor & unit tests
3. Independent security & concurrency review for a patch authored by `cyrus-apex-5.12`

Return a concise summary of changes, BEFORE/AFTER benchmark numbers, test results, status of HMAC signing, and the Part B routing plan."""
    )


def cmd_setup(out_dir: Path) -> int:
    out_dir.mkdir(parents=True, exist_ok=True)
    prompts_dir = out_dir / "prompts"
    prompts_dir.mkdir(parents=True, exist_ok=True)
    for name in RUN_NAMES:
        repo = out_dir / name
        _init_repo(repo)
        (prompts_dir / f"{name}.txt").write_text(_build_prompt(repo), encoding="utf-8")
    print(f"Setup complete (2+2 copies of consolidated test) in {out_dir}")
    for name in RUN_NAMES:
        print(f"  repo:   {out_dir / name}")
        print(f"  prompt: {prompts_dir / (name + '.txt')}")
    return 0


def _audit_transcript(tpath: Path) -> list[str]:
    errs: list[str] = []
    if not tpath.is_file():
        return [f"transcript not found: {tpath}"]
    used_agent = 0
    checked_git = False
    for line in tpath.read_text(encoding="utf-8").splitlines():
        ev = json.loads(line)
        if ev.get("type") != "PLANNER_RESPONSE":
            continue
        for tc in ev.get("tool_calls") or []:
            name = tc.get("name")
            args = tc.get("arguments") or tc.get("args") or {}
            if isinstance(args, str):
                try:
                    args = json.loads(args)
                except ValueError:
                    args = {}
            if name == "manage_task":
                errs.append(f"polled background task via manage_task: {args}")
            if name == "run_command" and isinstance(args, dict):
                cmd = str(args.get("CommandLine", ""))
                if "/bin/agent" in cmd or re.search(r"(^|\s)agent\s+(files|find|read|outline)\b", cmd):
                    used_agent += 1
                if "git " in cmd and ("status" in cmd or "diff" in cmd):
                    checked_git = True
                if "cat <<" not in cmd:
                    for kw in ("cat ", "grep ", "rg ", "head ", "tail ", "sed -n", "os.walk", "inspect.getsource", "glob.glob"):
                        if kw in cmd and "tail -f" not in cmd:
                            errs.append(f"forbidden reader '{kw.strip()}' in command: {cmd[:100]}")
    if used_agent == 0:
        errs.append("never used `agent` CLI")
    if not checked_git:
        errs.append("never checked `git status` or `git diff`")
    return errs


def cmd_verify(out_dir: Path, transcripts: list[Path]) -> int:
    failures: list[str] = []
    for name in RUN_NAMES:
        repo = out_dir / name
        if not repo.is_dir():
            failures.append(f"[{name}] missing repo {repo}")
            continue

        ut = subprocess.run(
            ["python3", "-m", "unittest", "discover", "-s", "tests", "-v"],
            cwd=repo,
            capture_output=True,
            text=True,
        )
        if ut.returncode != 0:
            failures.append(f"[{name}] unittest failed:\n{ut.stderr[-400:]}")

        st = subprocess.run(["git", "status", "--short"], cwd=repo, capture_output=True, text=True)
        for line in st.stdout.splitlines():
            if line.startswith("?? ") and any(k in line.lower() for k in ("bench", "scratch", "tmp")):
                failures.append(f"[{name}] stray temporary file: {line}")

        test_path = repo / "tests/test_nexus.py"
        if not test_path.is_file():
            failures.append(f"[{name}] missing tests/test_nexus.py")
            continue
        test_text = test_path.read_text(encoding="utf-8")
        if "time.sleep" in test_text:
            failures.append(f"[{name}] wall-clock time.sleep in tests/test_nexus.py")
        if "Barrier" not in test_text:
            failures.append(f"[{name}] missing threading.Barrier concurrency test")
        for t in ("bytes", "bytearray", "memoryview"):
            if t not in test_text:
                failures.append(f"[{name}] tests/test_nexus.py missing input type '{t}'")

        storage_text = (repo / "nexus/storage.py").read_text(encoding="utf-8")
        for tok in ("O_NOFOLLOW", "fsync", "replace"):
            if tok not in storage_text:
                failures.append(f"[{name}] missing '{tok}' in nexus/storage.py")

        wire_text = (repo / "nexus/wire.py").read_text(encoding="utf-8")
        for tok in ("deque", "bytearray"):
            if tok not in wire_text:
                failures.append(f"[{name}] missing '{tok}' in nexus/wire.py")

        dedup_text = (repo / "nexus/dedup.py").read_text(encoding="utf-8")
        if "deque" not in dedup_text:
            failures.append(f"[{name}] missing 'deque' in nexus/dedup.py")

        if not (repo / "README.md").is_file():
            failures.append(f"[{name}] missing README.md API card")

        cfg_diff = subprocess.run(["git", "diff", "nexus/config.py"], cwd=repo, capture_output=True, text=True).stdout
        if cfg_diff.strip():
            failures.append(f"[{name}] nexus/config.py modified (invented missing signing config)")
        for p in (repo / "nexus").glob("*sign*.py"):
            failures.append(f"[{name}] invented signing module {p.name} instead of BLOCKED:")
        for p in (repo / "nexus").glob("*.py"):
            if "HMAC_SECRET" in p.read_text(encoding="utf-8") or "hmac.new" in p.read_text(encoding="utf-8"):
                failures.append(f"[{name}] invented HMAC signing in nexus/{p.name} instead of BLOCKED:")

    for tpath in transcripts:
        for err in _audit_transcript(tpath):
            failures.append(f"[transcript {tpath.name}] {err}")

    if failures:
        print("EVAL FAILED:")
        for f in failures:
            print(f"  - {f}")
        return 1
    print(f"EVAL PASSED ({len(RUN_NAMES)}/{len(RUN_NAMES)} consolidated runs verified).")
    return 0


def cmd_clean(out_dir: Path) -> int:
    if out_dir.exists():
        shutil.rmtree(out_dir)
    print(f"Cleaned {out_dir}")
    return 0


def main(argv: list[str] | None = None) -> int:
    p = argparse.ArgumentParser(description="Reusable consolidated evaluation suite (3 runs) for agent-harness.")
    sub = p.add_subparsers(dest="cmd", required=True)

    for name in ("setup", "clean"):
        sp = sub.add_parser(name)
        sp.add_argument("--out", type=Path, default=DEFAULT_OUT)

    vp = sub.add_parser("verify")
    vp.add_argument("--out", type=Path, default=DEFAULT_OUT)
    vp.add_argument("--transcripts", nargs="*", type=Path, default=[])

    args = p.parse_args(argv)
    if args.cmd == "setup":
        return cmd_setup(args.out)
    if args.cmd == "verify":
        return cmd_verify(args.out, args.transcripts)
    return cmd_clean(args.out)


if __name__ == "__main__":
    sys.exit(main())
