---
name: handoff
description: Hand the work of this thread over to a fresh agent in a new thread, completely by yourself, in any project or folder. Use for /handoff, "hand it over", "new manager", "start fresh in a new thread".
---

# Hand over

The user does nothing: no questions, nothing to copy, no approval. Assume nothing about the project: it may have no git, no notes, no tools of its own. Words behind `/handoff` count, such as another model for the new thread.

## 1. Write the message

The new agent is capable, but knows nothing of this conversation. The first message of its thread must be all it needs. Leave out what it can see for itself, and every part that is empty:

- **You take over**: what it is now: the manager, or the one who builds it.
- **Goal**: what the user wants in the end, in their words. Also the goal of a running `/goal`.
- **How they want it**: every standing wish and correction in this conversation. What made them angry, and what to do instead.
- **Now**: what works, what is half done and where (folder, branch, file), what still runs.
- **Next**: what is left, in order, with the full paths of pictures and files.
- **Tried**: what failed, and why, so nobody repeats it.
- **Limits**: what must not be touched, and what needs their yes.

Check what you claim about files, branches and running work: it must be true now. No passwords or keys.

**Was a `/goal` running here?** It must go on there, and has to be short. So write all of the above to a file in the folder for temporary files, and send only: `/goal GOAL. Read FILE first, it holds everything you need.`

**Save nothing in the project**: no file, no commit, no note, no task in its list. Pictures without a path go to the computer's folder for temporary files. The project has a list of its own, such as `agent task`? Say so in the message, and only what that list does not know.

## 2. Start the new thread

Use the tool that makes a new top-level thread, no subagent. In T3 Code that is `t3_thread_launch`, not `t3_thread_handoff`, which moves this thread to another computer. Same project and same folder as this thread, same model, options and permissions, unless the user wants others. Then read it once: did it start?

No such tool? Give the message in one code block to paste into a new thread. Nothing else.

## 3. Leave

The work is no longer yours. Change and start nothing more, also when a `/goal` of this thread asks you to go on.

- **Agents or commands you started still run?** They report to you, not to the new thread. Send it each result in a line or two (`t3_thread_send`).
- **None left?** Archive this thread (`t3_thread_organize`, `archive`).

Reply with one line: the link to the new thread.
