---
name: fix-from-screenshot
description: Find and fix what is wrong in a screenshot or a short complaint such as "this looks broken", "it is not aligned" or "still not working".
---

# Fix from a screenshot

1. **Look at the whole picture, then enlarge the part in question.** Write one line: what is seen, and what it should be. Something else wrong nearby? Note it, do not fix it.
2. **See it yourself.** Get the same view, size, state and data in the running program and take your own picture. No fix before you see the fault. Cannot reproduce it? Compare version, settings, window size and data with the user's. Still nothing? Ask one exact question.
3. **Find the cause, not the place where it shows.** Did it work before? Search the history for the change. Explain in one sentence why the picture looks like that. If the explanation does not cover everything in it, keep looking.
4. **Search for the same fault elsewhere.** One wrong label often means a wrong shared rule. Fix it there.
5. **Fix it, and take the same picture again.** Compare with the user's. Check the states around it as well: empty, long text, small window, hover, zoomed.
6. **Add a test** that fails without the fix, if the project can test it.

The user said "still"? Then the last fix was wrong or never reached them. First check that they run the new version. Then drop the old explanation and begin at step 2.

Report with the two pictures, the cause in one sentence, and other places you fixed. Never report "fixed" from reading code.
