---
name: goal-prompt
description: Write a prompt that lets an agent work on a goal for a long time by itself. Use for "give me a goal prompt" or "write a prompt for the next agent". Handing over this thread is the skill handoff.
---

# Goal prompt

Write for a capable stranger who has this text, the files, and nobody to ask.

**Before writing:** read what exists already, and link to it instead of repeating it. Check that every path, command and claim you put in is true today. If two readings of the goal would lead to different work, ask the user one question.

## Parts, in this order

1. **Goal**: one sentence about what the user will have, see or be able to do. Not how.
2. **Done when**: three to six points that a stranger can check with yes or no.
3. **Now**: what works, what does not, what was tried and why it failed.
4. **Order**: what comes first, and why.
5. **Limits**: what must stay as it is, and what needs a yes from the user first: spending, publishing, deleting.
6. **When stuck**: after two failed tries, find out why and take another way. What to decide alone, and what to ask.
7. **Report**: when, and what. Results with proof, what was not tested, what is next.

| Weak | Strong |
| --- | --- |
| Improve the search | Someone who misspells a name still finds it |
| Make sure it works well | All 40 sample searches show the right result in the first three |
| Be careful with the data | Never change the originals. Work on a copy |
| Try to fix the import | The import fails on empty rows. Skipping them lost orders, so keep them and mark them |

## Check before you hand it over

- Could someone meet every "Done when" while the user is still unhappy? Then add what is missing.
- Could they start in five minutes, without asking?
- Does any sentence change nothing about what they do? Cut it.

Give it in one code block, ready to copy, at most 2,000 characters unless the user says otherwise. Has the project a task list of its own? Offer to save it there.
