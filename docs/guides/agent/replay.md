# Local evidence replay

## Audit candidate replay

`python3 tests/audit_replay.py /tmp/opencode/agent-baseline .` compared `9acdc931b0c9dd3aa066306f988652e8614c8b84` with this revision on the same machine, Cargo 1.100.1 offline. Calls and output bytes were identical. Warm lookups and direct reads use five-run medians; other times are single observations with uncontrolled OS caches. Cold failure capture took 24.2 ms longer. These samples do not establish a general speedup.

| Fixture | Calls / bytes | Candidate → revised ms |
|---|---|---|
| 8 files cold | 2 / 144 | 151.5 → 146.8 |
| 8 warm | 1 / 45 | 72.6 → 68.1 |
| 8 direct | 1 / 12 | 5.9 → 6.0 |
| 512 cold | 2 / 152 | 229.1 → 214.2 |
| 512 warm | 1 / 47 | 79.0 → 74.5 |
| 512 direct | 1 / 12 | 5.8 → 6.1 |
| Panic cold / warm | 1 / 454 each | 191.3 → 215.5 / 100.0 → 95.6 |
| Noisy pass | 1 / 409 | 92.8 → 97.3 |
| Simulated masked recovery, 85-byte stub | 1 / 1213 | 67.8 → 68.3 |

`python3 tests/surface.py` on installed OpenCode v2.5.1 measured initial schema bytes with the plugin: lead 8421, runner and both workers 5147, reviewer 3032, scout 5948. Runner previously used 8396. `--tasks --batch` measured requests / serialized input bytes against a loopback scripted provider:

| Task | Requests / bytes |
|---|---|
| Lookup / batched lookup | 5 / 63722; 4 / 47934 |
| Passing / failing check | 3 / 32444; 3 / 32563 |
| Resume | 3 / 32475 |
| Host compaction clean / edited | 4 / 45501; 4 / 45497 |
| Discovery including rejected requests | 8 / 114054 |

The host compacted after synthetic usage and a scripted summary. Only the clean next request recovered verification. Scripted assertions cover evidence and wire shape. Model token usage, retry rates, accepted answers and reviewer effort remain unmeasured.

## Astra Medium

`python3 tests/surface.py --cache --paired --manifest NEW.jsonl` compares `e9dca46` with working code. Prefix bytes sum matching serialized items. Summaries reset history. `parts` separates summary traffic, policy, schemas, history, additions and framing/settings. `--cache host-limit` isolates OpenCode’s output cap without plugins.

`bin/branch metrics`: reads / (ordinary input + reads + writes); incomplete or zero totals show `n/a`.

See the [historical comparison](anima.md) for earlier baselines.
