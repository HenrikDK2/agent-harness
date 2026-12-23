# Reference parity gate

Applies to any user-provided reference (visual/3D/UI, audio/motion, CLI/API/doc).

## No loopholes
- `"Block regressions, not taste"` does **not** apply.
- **Static/deterministic** (UI layouts, golden outputs, CLI/API): exact structural/pixel/contract parity.
- **Dynamic/procedural** (water, particles, animation, live outputs): relax only frame/phase/seed — **never** fidelity/craft.

## Brief
- Name the reference, this page, the research pages, methods already rejected, and what may change (code, budgets, formats).
- Pass condition: the blind review below. Stand-in numbers and the `lead`'s own look never pass a candidate.

## Pillars (all must pass)
| Domain | Pillars |
| --- | --- |
| Visual/3D | geometry/silhouette; lighting/contrast/specular; detail/micro-relief; color/atmosphere; artifact-free |
| UI/layout | hierarchy/alignment; typography/spacing; states/contrast; polish |
| Audio/motion | timing/easing; responsiveness; spectral/energy; artifact-free |
| Behavioral/API/doc | contract/edge cases; ergonomics; structure/completeness |

## Exact-SHA evidence
- Capture at **exact candidate SHA**, reference-matched framing/inputs (+≥1 close-up/alt angle/case for 3D or multi-state).
- Missing, stale, or mismatched evidence = **auto `REJECT`**. Never `ACCEPT` from code alone.

## Blind, defect-first review
1. Inspect reference + candidate **before** worker summary or diff.
2. Fill from observed output only (never code intent):

| Pillar | Ref | Candidate | Verdict | Gap |
| --- | --- | --- | --- | --- |

3. Any `Fail` = immediate fast-`REJECT` (skip full diff review to save tokens).

## Gap tags
- `tuning`: right technique; adjust params/polish → same-owner fix.
- `structural`: technique cannot match ref → immediate escalation, no tuning loop.

## Superseding references
- When a new design, mockup, or reference is accepted, **replace or delete the old reference in the same commit/branch** and update every mention pointing to it.
