# speed
For: making something faster, smaller or cheaper, with a result nobody can tell apart
Look: first
Outline: waits
Work:
- One run gives the whole list, or a log or profile that is there already. It says where all the time goes, the largest first: every slow test, step, file or call, with time and cause, for each case people meet: from nothing, one part changed, nothing changed, and how much was reused. Your proof prints that list.
- Repair EVERYTHING on it that counts. That list, and why a cache missed, finds more than variants do. The same cause in ten places is one repair.
- Remove work before you make work faster: what of a costly step is the same as last time? Cut it into parts, keep each part's result under everything it depends on (inputs, settings, version of the code), and do again only what changed. What varies most comes last, so that the least hangs on it.
- A kept result counts only if it equals a full run, a test shows that each changed input makes its part anew, and the store has a size limit. Work that is cheaper than looking it up is not kept.
- A large cost that is a small part with clear input and output: many variants per build. Put today's version and 4 to 8 real alternatives, one wholly different, side by side in one test program for all such parts, outside the shipped code.
- Give them real inputs: small, usual and worst. A variant whose result people could tell from today's is out. Run them in mixed order, then the best two again in fresh runs, as the best of many can win by luck.
- What reaches across the program (what is kept, who does the work) goes in one at a time.
- A variant counts only once measured in the real program. Put the winners in together: one build, old and new taking turns, and the tests once, which `done` runs. Not faster, or red? Take out half, and half again, until you find the cause.
- No losing variant or test program stays. Compare the result: nobody can tell it from the old one.
Judge:
- Compare the lists from before and after. Was every case measured? Is a large entry left that was neither repaired nor explained? Then it is a no: one repair of many is not done. Can nobody tell the result from the old one, and is nothing else slower? Was a winner measured only in the test program, or is a losing one still there? Does a costly step do unchanged work again without a reason given, or can a kept result be out of date? Then it is a no.
