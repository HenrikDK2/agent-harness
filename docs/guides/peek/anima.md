# Anima retrieval replay

The indexed commands returned fewer bytes overall and took longer on every task. End-to-end token savings and faster acceptance remain unproved.

Run `python3 tests/anima.py /path/to/Anima`. [Replay](../../../tests/anima.py) uses a temporary local clone. Harness `2844066e074f0d7cf6accaed8e016950b7101ebb`; Anima `a5aa15f0bf35f3070350fb05d1fdbf642601631d`; refactor `ff1d60433002d2940baccb1256afe8a874543528` → `0603b300f6fe541e85cee461c250c0a75ea7e3d8`.

## One local run

Each cell: CLI calls / output bytes / first milliseconds (repeat milliseconds). Index includes separate cold setup per task. Cold means empty peek cache; OS caches uncontrolled. No timings for clone or fixture preparation.

| Evidence | Original commands | Index | Indexed queries | Cache bytes |
|---|---|---|---|---:|
| Smoke projection trace | 1 / 513 / 12.4 (12.2) | 1 / 120 / 121.8 | 1 / 458 / 80.8 (80.7) | 327680 |
| Overlay refactor | 1 / 4862 / 2.6 (2.4) | 2 / 232 / 156.2 | 1 / 944 / 81.9 (83.6) | 40960 |
| Draw ordering | 1 / 312 / 12.0 (11.6) | 1 / 91 / 78.8 | 1 / 218 / 71.7 (71.7) | 28672 |
| Simulated resume | 2 / 1092 / 7.0 (7.5) | 1 / 120 / 109.7 | 3 / 753 / 218.0 (218.2) | 327680 |

Both paths passed the string checks: two `scan_line` sites and `prefixes` invocation; three extracted overlay helpers; renaming changes draws, reordering does not; accumulator initialization and stride. Resume uses a supplied fact and snapshot versus two reads.

Rework: the first docs preview missed the answer (377 bytes, 68.1 ms); centered snippets fixed it. Final replay required no retries. Queries were scripted with known scopes. No blind feature discovery, full review, real host compaction or accepted edits. Model tokens, prompt/schema overhead and reviewer rework are unknown. No new registered tools.
