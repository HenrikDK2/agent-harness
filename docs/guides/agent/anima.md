# Local evidence replay

Baseline `34a16f73a9a71d95f500768188f277b90a1597f4` → `7c2d6ffbc7019fc5b0d3ed46e61abe524c469a65`. Smaller responses cost more local time. No paired model runs, live compaction, independent acceptance, token counts or reviewer rework measurements.

## Retrieval

Current replay compares direct `bin/agent find` and `read` (Git diff for review) against indexed queries from the same checkout. The table below records the historical baseline and candidate above, not current timings.

`python3 tests/anima.py ../Anima` with [Rust pins](../../../bin/retrieval/requirements.txt). Temporary clone of `a5aa15f0bf35f3070350fb05d1fdbf642601631d`; review `ff1d60433002d2940baccb1256afe8a874543528` → `0603b300f6fe541e85cee461c250c0a75ea7e3d8`.

Calls / output bytes / first milliseconds (repeat). Empty index per task, uncontrolled OS caches, setup excluded. Both paths passed scripted string checks using known scopes.

| Evidence | Baseline | Index | Agent query |
|---|---|---|---|
| Smoke projection sites | 1/513/12.2 (14.1) | 1/137/203.5 | 1/482/109.8 (108.4) |
| Three overlay helpers | 1/4862/2.8 (2.4) | 2/218/218.9 | 1/919/108.3 (106.7) |
| Draw ordering | 1/312/12.7 (13.0) | 1/109/100.3 | 1/218/104.7 (96.3) |
| Supplied resume fact and stride | 2/1092/7.4 (7.6) | 1/137/183.4 | 3/796/294.2 (291.8) |

## Failure

`python3 tests/cargo_replay.py`, Cargo 1.100.1, fixture `3ce760765ae697a976fe23c533efa53ad309db00`. Direct plus archive search: 2/6603/146.6 (29.5); captured: 1/441/197.7 (101.6). Both found the test and panic reason, exit 101. First adapter missed the line following the panic location; fixed and retested.

## Tool exposure

`python3 tests/surface.py`, OpenCode v2.5.1, loopback OpenAI-compatible scripted provider. Each installed role temporarily primary. Serialized tool array / system text UTF-8 bytes:

| Role | Baseline | Candidate |
|---|---|---|
| lead | 10208/16470 | 8421/16229 |
| runner | 25454/10300 | 8396/9858 |
| worker, worker-big | 25454/11079 | 8396/10637 |
| reviewer | 22790/11588 | 6281/11146 |
| scout | 22457/8749 | 5948/8751 |

Static removal verified on this transport only. No inference or native deferred discovery tested.
