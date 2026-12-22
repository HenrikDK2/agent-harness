# Self-auditing docs

Run `bin/check-harness` in the harness repo (or `<project-gate>` in consuming repos) first; use `runner` + band 2 `reviewer` only for judgment calls (duplicates, wording, compression) after workflow changes, at 340 words, or at milestones.

## Standards
- **Single source of truth:** give each rule, threshold, rate, or checklist item one home; link instead of repeating.
- **Structured layout (no flat dumps anywhere):** organize by topic and **nest subfolders at every level**: `docs/README.md` (index), `docs/architecture/`, `docs/development/`, `docs/reference/<sdk>/` (Overview + domain cards), `docs/guides/`, and `docs/agents/` (`rules/`, `roles/`, `checklists/`, `workflows/`, `providers/`). Group related docs (2+) into a topic subfolder (e.g., `docs/development/audio/`, never 100 `audio-*.md` files flat in `docs/development/`); add a folder `README.md` when large.
- **Human-readable & token-lean:** lead with a 1-line summary; use clear headings, tight bullets, compact tables, and copy-pasteable code blocks. Cut filler prose, repetition, and prose walls; link instead of restating.
- **Word budget:** enforced by `bin/check-harness` (warn ≥340, fail >400); split/compress instead of cramming or abbreviating.
- **Lossless compression:** token-optimization edits **must not weaken, soften, or remove** existing rules, thresholds, or gates (cut filler/duplication only; rule changes need explicit approval).
- **Reject cap:** keep [rejects](../checklists/rejects.md) <=15 cross-cutting items; graduate repeated domain items to their domain checklist or `<quality-gates>`.
- **Instructions only:** keep docs timeless. No benchmark results (only gains locked in `performance-invariants.md`), model comparisons, stakeholder labels, approval notes, verification dates or attribution.

## Five-point audit
1. **Word caps:** resolve any `bin/check-harness` warnings/failures.
2. **Duplicates:** search `docs/agents/roles/` and `providers/` for repeated rules; move shared rules to `rules/`.
3. **Number parity:** confirm 200k compact, 400-line / 8,000-byte tool caps, and effort defaults match `.opencode/`.
4. **Config parity:** confirm every role in the [agent guide](../README.md) matches `.opencode/opencode.jsonc`, every band is in all three provider tables (`anthropic.md`, `openai.md`, `google.md`) and matches `router.ts`, and every `{file:...}` resolves.
5. **Reachability, structure, rule-parity & style:** confirm 0 broken links, 100% reachability from `<docs-index>`, nested topic subfolders (no flat prefix dumps like `audio-*.md` in `docs/<area>/`), no weakened/removed rules on compression diffs, scannable/token-lean formatting, and instructions only.
