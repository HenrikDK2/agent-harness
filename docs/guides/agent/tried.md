# Tried without gain

[Request cost](request-cost.md) lists what was kept.

- Rewriting `grep` to `find`: 100–200 bytes per search.
- A larger `read` limit: the host cuts at 8,000 bytes.
- Listing `-F` in the help: models added it to regexes.
- Shortening `edit`: saves $0.001 per worker; a failed edit costs more.
- Pruning old results: raised cost in outside studies.
- Naming the class around a `read` range (2 of 679 trial steps); smarter re-reads (0).
- A terse `[inside: ...]` note after search results: 12 Haiku runs, cost unchanged. The same facts in a plain sentence worked.
- Better indexed answers alone: 8 Haiku runs per version, cost within noise, because agents searched with `grep` instead.
- **A rule to think briefly and not re-check** (16 vs 16 Haiku runs): cost +1%, p = 0.84.
- **[Test A](paid-test.md)**, an earlier set of changes: median cost 0% on Sonnet, +6% on Haiku.
- Printing each path once in `grep` results: 2.4% of tool text, about 0.4% of cost.
- RTK's documented output rules, replayed over all recorded results: at most 0.55% of a Sonnet run and 0.91% of a Haiku run.
- Showing every cut result whole up to 16,000 bytes: +1.5% for 25 Sonnet reviews. For diffs alone it costs nothing, so those come whole.
- Giving a reviewer more than the message and the diff at the start, replayed on 16 Sonnet reviews: whole short functions +2.2%, 10 lines of context +3.1%, uses of changed functions +0.6%. Message and diff alone: −0.9%.
- Pointing to earlier text instead of repeating 10 or more equal lines: 2.1% of a Sonnet review, 0.4% of other runs, and a reviewer would have to look back.
- Repeated text in what agents write: about 10%, so little is left to save there.
- Upper bounds from 60 Sonnet and 56 Haiku runs, so not built: edits by line number 1.6% and 1.8%, merging look-only steps 1.0% and 1.7%, result text that no later step uses 3.9% and 2.1%.

**Slower, but kept:** sorted `find` in 2,000 files, 14 → 28 ms.

**Works, not applied:** Sonnet at `medium` effort instead of `high`. Four hard edits and one review with 14 planted bugs, 12 runs each: mean cost −25% (p = 0.006), and all checks passed on both sides. The tasks never showed a quality gap, so harder work is untested.
