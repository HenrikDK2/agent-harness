# Self-auditing docs

Run `bin/check-harness` first inside the harness repo (or `<project-gate>` in consuming repos); use `runner` + Band 1 `reviewer` only for judgment calls (duplicates, wording, compression) after workflow changes, at 340 words, or at milestones.

## Standards
- **Single source of truth:** each rule, threshold, rate, or checklist item has one home; link instead of repeating.
- **Structured layout (no flat `docs/`):** organize project docs by topic: `docs/README.md` (index), `docs/architecture/` (design, boundaries, ADRs), `docs/development/` (setup, workflows, quality gates), `docs/reference/<sdk>/` (SDK Overview + domain cards), `docs/guides/` (user docs), and `docs/agents/` (`rules/`, `roles/`, `checklists/`, `providers/`). Follow an existing repo's clean layout when present, but never dump unrelated files flat into `docs/`.
- **Human-readable & token-lean:** make every doc easy to scan and minimal in tokens by default—lead with a 1-line summary, use clear headings, tight bullets, compact tables, and copy-pasteable code blocks. Cut filler prose, repetition, and walls of text; link instead of restating.
- **Word budget:** gate warns at 340 words and fails above 400 (target <=250). Compress or extract a focused sibling page at 340; never cram or invent abbreviations.
- **Reject cap:** keep [rejects](../checklists/rejects.md) <=15 cross-cutting items; graduate repeated domain items into their domain checklist or `<quality-gates>`.
- **Rules only:** agent docs contain timeless rules and mappings only — forbid stakeholder labels, approval notes, verification dates, or references to who requested or made changes.

## Five-point audit
1. **Word caps:** flag any `.md` >=340 words (except reference docs).
2. **Duplicates:** grep `docs/agents/roles/` and `providers/` for repeated rules; move shared rules to `rules/`.
3. **Number parity:** confirm 200k compact, 400-line / 8,000-byte tool caps, and effort defaults match `.opencode/`.
4. **Config parity:** confirm every role in [agent guide](../README.md) matches `.opencode/opencode.jsonc` and all three provider tables (`anthropic.md`, `openai.md`, `google.md`), and every `{file:...}` path resolves.
5. **Reachability, structure & style:** confirm 0 broken links, 100% reachability from `<docs-index>`, structured `docs/` subfolders (no flat dumps), scannable/token-lean formatting (no prose walls), and no stakeholder labels, approval notes, dates, or attribution.
