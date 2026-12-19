# Token and quality rules

Save tokens and cut review rounds via smart routing, early design checks, quantized masking, and deterministic verification.

## 1. Three-band cascade routing
- **Band 1 (`runner`, `scout`, `reviewer-docs`):** mechanical low-risk fixes (e.g. one-line bounds/terminators/`EINTR` guards), post-ACCEPT rebases, clean merges, gate reruns, and docs-only work (escalate to `worker` on non-trivial conflicts or failures).
- **Band 2 (`worker`, `worker-big`, `researcher`, `reviewer-light`):** standard bugs, performance fixes, well-scoped cap/validation security fixes (paired with Band 3 `reviewer` on security-sensitive diffs), small reviews, and non-security delta re-reviews (`reviewer-light`). Keep middle-model fallback effort step-down rule.
- **Band 3 (`worker-top`, `reviewer`, `lead`):** complex security boundaries (`unsafe`/memory safety, auth/lock/firewall/privilege), concurrency/crafted-input/flaky-timing, security `reviewer` passes, and escalated takeovers after heavy findings or a 2nd reject (after two top-tier rejects, rethink with `researcher`).

## 2. Two-step design gate & JSON ledger
For `worker-big`, `worker-top`, or multi-module/stateful branches, record a <=15-line contract via `bin/branch contract`. Code only after `lead` approves. Reserve stop-and-wait design gate for ambiguous or architectural changes; embed pre-approved contracts directly in briefs for well-scoped fixes with verified root causes. Keep branch state in `target/agent/branch.json` (`bin/branch`).

## 3. Cache, masking & telemetry
- Keep static prompts (`shared.md`, `shared-shell.md`, role prompt) first; never inject dates or hashes into system prompts.
- `.opencode/compact/` masks old bulky tool outputs in 5-turn cache-safe chunks (full text in `target/agent-records/`), breaks 3x failing loops, and logs metrics (`bin/branch metrics`).

## 4. Cheap verifiers & Rule of Two
- Pass `<project-gate>` (fast lint/format/targeted tests plus timing check) and mutation checks before calling `reviewer`. Full suites run in CI.
- **Multi-branch hygiene:** Warm one base build or share a compiler cache (`sccache` or reflink-seeded `target/`) across parallel worktrees to avoid redundant cold dependency compiles. Verify base branch gate once before dispatching a batch, list known environment-only baseline skips in worker briefs, and rebase branches onto `main` via `git merge main` or `git rebase --onto main <base>`.
- **Rule of Two:** 1st reject of a bug class -> log in [rejects](../checklists/rejects.md); 2nd reject -> enforce via lint, newtype, or test macro (`<quality-gates>`) and delete text rule.
