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

**Slower, but kept:** sorted `find` in 2,000 files, 14 → 28 ms.
