# Token and quality rules

Save tokens and cut review rounds via routing, early design checks, masking, and deterministic verification.

## 1. Three-band cascade routing
- **Band 1 (`runner`, `scout`, `reviewer-docs`):** mechanical low-risk fixes (bounds/terminators/`EINTR`), post-ACCEPT rebases, clean merges, gate reruns, docs-only work (escalate to `worker` on non-trivial conflicts or failures).
- **Band 2 (`worker`, `worker-big`, `researcher`, `reviewer-light`):** standard bugs, performance, scoped cap/validation security fixes (paired with Band 3 `reviewer`), small reviews, non-security delta re-reviews (`reviewer-light`). Keep middle-model effort step-down rule.
- **Band 3 (`worker-top`, `reviewer`, `lead`):** complex security boundaries (`unsafe`/memory, auth/lock/firewall/privilege), concurrency/crafted-input/flaky-timing, security `reviewer` passes, takeovers after heavy findings or 2nd reject (after two top-tier rejects, rethink with `researcher`).

## 2. Two-step design gate & JSON ledger
For `worker-big`, `worker-top`, or multi-module/stateful branches, record a <=15-line contract via `bin/branch contract`. Code only after `lead` approves (or immediately if the brief embeds a pre-approved contract). Track per-branch state via `bin/branch` (`target/agent/branches/<branch>.json`).

## 3. Cache, masking & telemetry
- Keep static prompts (`shared.md`, `shared-shell.md`, role) first; never inject dates or hashes into system prompts.
- `.opencode/compact/` masks old bulky outputs in 5-turn cache-safe chunks, breaks 3x failing loops, routes subagents by Band profile with quota failover, and logs metrics (`bin/branch metrics`).

## 4. Cheap verifiers & batch hygiene
- Pass `<project-gate>` (lint/format/targeted tests + timing) and mutation checks before `reviewer`. Full suites run in CI.
- **Multi-branch hygiene:** warm one base build or share `sccache`/reflink-seeded `target/` across parallel worktrees. Verify the base gate once per batch, list known env skips in briefs, and rebase onto `<base-branch>` via `git merge <base-branch>` or `git rebase --onto <base-branch> <base>`.
- Escalate repeat rejects via the Rule of Two ([rejects](../checklists/rejects.md)).
