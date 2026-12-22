# Tried without gain

[Request cost](request-cost.md) lists what was kept.

- A larger `read` limit: the host cuts at 8,000 bytes.
- Shortening `edit`: saves $0.001 per worker; a failed edit costs more.
- Pruning old results: raised cost in outside studies.
- **A rule to think briefly and not re-check** (16 vs 16 Haiku runs): cost +1%, p = 0.84.

**Unproven.** No transcripts of these trials were kept, or their agents saw a message of the user, so they do not count:

- naming the class around a `read` range, and smarter re-reads
- a terse `[inside: ...]` note after search results
- better indexed answers alone
- leaving `-F` out of the help
- [Test A](paid-test.md)

**Replayed on clean runs.** Shares of the cost of a run:

| Idea | Sonnet | Haiku |
|---|---|---|
| Each path once in `grep` results (91 and 59 runs) | −0.3% | −0.2% |
| RTK's documented output rules (53 and 37 runs) | −0.5% | −0.3% |
| Every cut result whole up to 16,000 bytes (50 and 30 reviews) | +0.7% | 0% |
| Function names in C search results (37 and 30 reviews) | +0.2% | +0.1% |
| First look at a small change (21 and 20 reviews), with 10 lines of context | +3.3% | +0.1% |
| the same, with whole short functions | +2.4% | +0.7% |
| the same, with uses of the changed functions | +1.7% | +0.5% |

Upper bounds, so not built:

| Idea | Sonnet | Haiku |
|---|---|---|
| Pointing to earlier text instead of repeating 10 or more equal lines, in reviews | 0.7% | 0.8% |
| Text that agents write twice (54 and 28 runs, also below) | 3.1% | 1.2% |
| Edits by line number | 1.6% | 1.4% |
| Merging look-only steps | 1.0% | 0.6% |
| Result text that no later step uses | 3.9% | 1.6% |

**Slower, but kept:** sorted `find` in 2,000 files, 14 → 28 ms.

**Works, applied as band 3:** Sonnet at `medium` effort instead of `high`. Four hard edits and one review with 14 planted bugs, 12 runs each: mean cost −25% (p = 0.005), and all checks passed on both sides. Harder reviews since then: [measured levels](../../agents/providers/anthropic.md).
