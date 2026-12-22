# Local replays

Run these before claiming a change is faster or smaller. Use one idle machine, compare matched revisions and report both. They make no model calls, so they do not prove model tokens, cost or answer quality.

| Question | Command |
|---|---|
| Same evidence, calls, bytes and time as a base checkout? | `python3 tests/audit_replay.py BASE_CHECKOUT .` |
| Command latency and output against a commit | `python3 tests/command_perf.py --base REF` |
| Retrieval, capture, recovery and resume, cold and warm | `python3 tests/taskperf.py SHA` |
| Failing Cargo test: direct or captured | `python3 tests/cargo_replay.py` |
| Direct reads against indexed queries | `python3 tests/anima.py CHECKOUT` (the repository with its pinned commits; needs the [Rust pins](../../../bin/retrieval/requirements.txt)) |
| Prompt and tool bytes per role in installed OpenCode | `python3 tests/surface.py` |
| Requests and bytes per task | `python3 tests/surface.py --tasks --batch` |
| Prefix stays cacheable between turns | `python3 tests/surface.py --cache --paired --manifest NEW.jsonl` |
| Cost of recorded agent runs | `python3 tests/trial_cost.py AGENT.jsonl...` |

- `--batch` compares separate planned reads; `calls` totals tools per arm and workload, and each row is one request. Summaries reset history.
- OS caches are uncontrolled: repeat runs, use medians, and report cold and warm separately.
- Keep results in the commit or pull request, not in the docs. Gains that must not regress go in [performance invariants](../../architecture/performance-invariants.md).
