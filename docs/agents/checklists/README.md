# Failure checklists

Reviews catch failure modes workers didn't check. Before coding, name 3 ways your design can break and test them first. Before `DONE`, verify the matching checklist and cite the test proving each item (it must fail when the guard is removed).

- Public APIs, naming, new subsystems, visual/parity tests: [api-design](api-design.md).
- Network/IPC/RPC messages, files, paths, parsers, uploads: [untrusted input and files](hostile-input.md).
- Latency, throughput, stress, memory, hot paths: [performance](performance.md).
- User-requested optimization (area, broad or pipeline): [pre-optimization SOTA audit](sota-audit.md).
- Project SDKs, public facades, signature cards: [agent-first API](agent-api.md), with an optional [cold-start trial](agent-api.md#cold-start-api-trial).
- Original or user-selected reference (visual/3D/UI, audio/motion, CLI/API/doc): [reference parity gate](reference-parity.md).
- Unbriefed restrictions, capability downgrades, stubs or hidden side effects: [implementation integrity](integrity.md).

Cross-cutting rejects live in [common rejects](rejects.md). Add focused sibling checklists for your stack (UI, database, protocol and so on).
