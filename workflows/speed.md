# speed
For: making something faster, smaller or cheaper, with the same result
Look: first
Work:
- One run gives the whole list. Is there a log or a profile already? Then not even that one. It says where all the time goes, the largest first: every slow test, step, file or call, with its time and its cause, for each case that people meet: from nothing, after a small change, nothing changed. Your proof prints that list.
- Then repair EVERYTHING on it that counts. That list, and why a cache missed, finds the largest savings; trying variants does not.
- A large cost that is a small part with clear input and output: many variants per build. Put today's version and 4 to 8 real alternatives, one of them wholly different, side by side in one small test program outside the shipped code, all such parts in the same one.
- Give them real inputs: small, usual and worst. A variant with another result than today's is out. Run them in mixed order, then the best two again in fresh runs, as the best of many can win by luck.
- What reaches across the program (what is kept, who does the work): one at a time.
- A variant counts only once it is measured in the real program. Put the winners in together: one build, old and new taking turns, and the tests once, which `done` runs. Not faster, or red? Take out half of them, and half again, until you find the cause.
- No losing variant or test program stays.
- The same cause in ten places is one repair. Remove work before you make work faster. The result stays the same: compare it.
Judge:
- Hold the list from before against the one from after. Was every case measured? Is a large entry left that was neither repaired nor explained? Then it is a no: one repair of many is not done. Is the result the same, and did nothing else get slower? Was a winner measured only in the test program, or is a losing variant still there? Then it is a no.
