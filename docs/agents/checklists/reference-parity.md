# Reference parity gate

Find the user-selected reference or, by default, the original. Apply the user's latest explicit changes and exclusions before judging parity. Ignored elements may differ or be absent. Check everything else.

## No loopholes
- `"Block regressions, not taste"` does **not** apply.
- **Static/deterministic** (UI, golden outputs, CLI/API): exact structural/pixel/contract parity.
- **Dynamic/procedural** (water, particles, animation, live outputs): relax only frame/phase/seed — never fidelity or craft.

## Brief
- Name the reference, user exceptions, this page, research pages, rejected methods, and allowed changes (code, budgets, formats).
- Pass condition: blind review below. Stand-in metrics and `lead`'s own look never pass a candidate.

## Pillars (all must pass)
- **Visual/3D:** geometry/silhouette, lighting/contrast/specular, detail/micro-relief, color/atmosphere, artifact-free.
- **UI/layout:** hierarchy/alignment, typography/spacing, states/contrast, polish.
- **Audio/motion:** timing/easing, responsiveness, spectral/energy, artifact-free.
- **Behavioral/API/doc:** contract/edge cases, ergonomics, structure/completeness.

## Exact-SHA evidence
- Capture at **exact candidate SHA**, reference-matched framing/inputs (+≥1 close-up/alt angle/case for 3D or multi-state).
- Missing, stale, or mismatched evidence = **auto `REJECT`**. Never `ACCEPT` from code alone.

## Blind, defect-first review
1. Inspect reference + candidate **before** worker summary or diff.
2. Judge from observed output only:

| Pillar | Ref | Candidate | Verdict | Gap |
| --- | --- | --- | --- | --- |

3. Any `Fail` = immediate fast-`REJECT` (skip full diff review).

## Gap tags & superseding
- `tuning`: right technique; adjust params/polish → same-owner fix.
- `structural`: technique cannot match ref → immediate escalation, no tuning loop.
- When a new reference is accepted, **replace or delete the old reference in the same commit** and update all mentions.
