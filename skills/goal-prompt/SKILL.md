---
name: goal-prompt
description: Write a prompt that lets an agent work on a goal for a long time by itself. Use for "give me a goal prompt", "/goal", or a hand-over to a new session.
---

# Goal prompt

For someone who has only this text and the project. At most 2,000 characters, unless the user says otherwise. Put it in one code block, ready to copy.

First read what the project already says. Link it, do not repeat it. Unsure what the user really wants? Ask one question before you write.

Write these parts, in this order:

1. **Goal**: one sentence about what the user will see or be able to do. Not how.
2. **Done when**: three to six points anyone can check. A number, a command and its result, or a picture beside a reference.
3. **Now**: what works, what is broken, what was tried and why it failed. Exact paths and commits.
4. **Order**: what comes first, and why.
5. **Limits**: what must not change, what costs money, what needs a yes from the user.
6. **When stuck**: two failed tries means a new approach. What to decide alone, and what to ask.
7. **Report**: when, and what. Results with proof, what is not tested, what is next.

In a project with `.agent.toml`, the prompt is a task: once the user agrees, save all of it with `agent task add -`. The hand-over is then only: "Run `agent task` and do what it prints."

Check it: could a stranger start in five minutes? Could they claim it is done while the user disagrees? Then "Done when" is too weak. Cut every sentence that changes nothing.
