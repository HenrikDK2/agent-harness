# Failure checklists

Reviews catch failure modes workers didn't check. Before coding, name 3 ways your design can break and test them first. Before `DONE`, verify the matching checklist below and cite the test proving each item (must fail when the guard is removed).

| Work | Checklist |
| --- | --- |
| Network/IPC/RPC messages, files, paths, parsers, user uploads | [Untrusted input and files](hostile-input.md) |
| Latency, throughput, stress, memory, hot paths | [Performance](performance.md) |
| User-requested optimization (area, broad, or pipeline) | [Pre-optimization SOTA audit](sota-audit.md) |
| Project SDKs, public facades, reference signature cards | [Agent-first API & signature cards](agent-api.md) ([trial](api-trial.md)) |
| User-provided reference (visual/3D/UI, audio/motion, CLI/API/doc) | [Reference parity gate](reference-parity.md) |

Cross-cutting rejects live in [common rejects](rejects.md). Add focused sibling checklists here for your stack (UI, database, protocol, etc.).
