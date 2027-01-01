# speed
For: making something faster, smaller or cheaper, with a result nobody can tell apart
Look: first
Outline: waits
Path: each step of the way that really runs, from what causes the work (load, make, store, send) to what people get: `STEP in FILE, COST -> STEP in FILE, COST -> ...`, four or more, COST a number or `unknown`. Then what is there but not on it. One slow place, surely the cause? `only PLACE, because NUMBERS`. Ask for variants only of a small, separate calculation
Work:
- Look at the whole `Path` before one step. Ask of each large one, in this order: must it be done, and all of it? Can only what changed be made, kept and sent? Would other data do, or data kept elsewhere? How do the best do it wholly differently (findings first, then a scout for primary sources)? Today's way made faster comes last.
- One run, log or profile gives the list: where all the time goes, the largest first, with cause, for each case people meet (from nothing, one part changed, nothing changed).
- Repair the largest first. Hand in as soon as one gain is proven: it lands, and this task goes on with the rest. The same cause in ten places is one repair.
- Remove work before you make work faster: keep each part's result under all it depends on (inputs, settings, code version) and redo only what changed. A kept result equals a full run, a test shows each changed input makes it anew, and the store has a size limit.
- Your proof prints `measure: NAME NUMBER UNIT` lines, lower is better, one per case. After `done` the program runs it on main and on yours in turns: never compare them yourself. Main gets only your files under tests/ or benches/, or named in the command.
- Only for a small calculation with clear input and output: today's and 4 to 8 real alternatives, one wholly different, in one test program outside the shipped code, on small, usual and worst input. The winner counts only measured in the real program. No loser stays.
- End `done`'s words with `Left: ENTRY, COST; ...` (worth 5 % of the whole) or `Left: nothing`, `Tried: ...`, and `Wish: reached`, `not reached: NOW, WISHED` or `none`.
Judge:
- Compare results and measurements in normal use. Check that saved results stay correct.
