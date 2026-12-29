---
name: trim
description: Make docs, rules or code shorter and clearer without losing anything. Use for "clean up", "simplify", "remove duplicates", "token friendly" or "human readable".
---

# Trim

Less to read, same meaning. "Scrap it" means delete and start over: do not save parts of it.

1. **List what is there** and what each piece is for. Who reads or calls it? Search before you call anything unused, also for names built from text, settings and scripts.
2. **Remove in this order:** what nobody uses, what is said or done twice (keep the best place, link to it), what is out of date, what the reader can see anyway.
3. **Then shorten what is left.** Docs: one idea in a sentence, plain words, an example instead of an explanation, no history. Code: fewer special cases, clear names instead of comments, one way to do each thing.
4. **Keep every rule and behavior.** Make a list of the rules before, and tick each one off after. A rule that became vaguer is a lost rule. Two rules disagree? Ask which one counts.
5. **Prove it.** Docs: links work, and someone who only has the new text can still do the job. Code: same tests pass, same output on real input, nothing slower.
6. Do not mix it with new features or fixes. Found a fault? Note it.

Report size before and after, what you removed and why, and anything you were unsure about and left.
