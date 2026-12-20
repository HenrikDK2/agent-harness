# Self-auditing docs

Run `bin/check-harness` in the harness repo (or `<project-gate>` in consuming repos) first; use `runner` + Band 1 `reviewer` only for judgment calls (duplicates, wording, compression) after workflow changes, at 340 words, or at milestones.

## Standards
- **Single source of truth:** give each rule, threshold, rate, or checklist item one home; link instead of repeating.
- **Structured layout (no flat `docs/`):** organize by topic: `docs/README.md` (index), `docs/architecture/` (design, boundaries, ADRs), `docs/development/` (setup, workflows, quality gates), `docs/reference/<sdk>/` (SDK Overview + domain cards), `docs/guides/` (user docs), and `docs/agents/` (`rules/`, `roles/`, `checklists/`, `workflows/`, `providers/`). Follow an existing repo's clean layout; never dump unrelated files flat into `docs/`.
- **Human-readable & token-lean:** lead with a 1-line summary; use clear headings, tight bullets, compact tables, and copy-pasteable code blocks. Cut filler prose, repetition, and prose walls; link instead of restating.
- **Word budget:** gate warns at 340 words (`lead.md`: 400) and fails above 400 (target <=250). Compress or split a focused sibling at 340; never cram or invent abbreviations.
- **Lossless compression:** token-optimization edits **must not weaken, soften, or remove** existing rules, thresholds, or gates (cut filler/duplication only; rule changes need explicit approval).
- **Reject cap:** keep [rejects](../checklists/rejects.md) <=15 cross-cutting items; graduate repeated domain items to their domain checklist or `<quality-gates>`.
- **Rules only:** keep agent docs timeless — forbid stakeholder labels, approval notes, verification dates, or attribution.

## Five-point audit
1. **Word caps:** flag any `.md` >=340 words (except reference docs).
2. **Duplicates:** grep `docs/agents/roles/` and `providers/` for repeated rules; move shared rules to `rules/`.
3. **Number parity:** confirm 200k compact, 400-line / 8,000-byte tool caps, and effort defaults match `.opencode/`.
4. **Config parity:** confirm every role in [agent guide](../README.md) matches `.opencode/opencode.jsonc` and all three provider tables (`anthropic.md`, `openai.md`, `google.md`), and every `{file:...}` resolves.
5. **Reachability, structure, rule-parity & style:** confirm 0 broken links, 100% reachability from `<docs-index>`, structured `docs/` subfolders (no flat dumps), no weakened/removed rules on compression diffs, scannable/token-lean formatting, and no labels, approval notes, dates, or attribution.
