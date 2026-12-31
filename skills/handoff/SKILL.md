---
name: handoff
description: Open this file before you act on /handoff, "hand it over", "new manager", "fresh context" or "start fresh in a new thread". This thread goes on with an empty context and keeps its running agents, in any project or folder.
---

# Hand over

The user does nothing: no questions, no approval. Assume nothing about the project: it may have no git or notes. Words behind `/handoff` count.

## 1. Write the message

After this you know nothing of this conversation: the message must be all you need. Leave out what you can see for yourself, and every empty part:

- **You are**: the manager, or the one who builds it.
- **Goal**: what the user wants in the end, in their words. Also the goal of a running `/goal`.
- **How they want it**: every standing wish and correction. What made them angry, and what to do instead.
- **Now**: what works, what is half done and where (folder, branch, file), which agents still work, on what, with their thread IDs, and that their results come to this thread by themselves.
- **Next**: what is left, in order, with full paths of pictures and files.
- **Tried**: what failed, and why.
- **Limits**: what must not be touched, and what needs their yes.

Check that all of it is true now. No passwords or keys. The project has a list, such as `agent task`? Say to run that first, and add only what it does not know.

Save nothing in the project. Pictures without a path go to `~/.local/state/agent-harness/handoffs` (make it if missing). Was a `/goal` running? Put the message in a file there, and send only: `/goal GOAL. Read FILE first, it holds everything you need.`

## 2. Start fresh

In T3 Code:

1. Stop all that only waits or watches (`agent task wait`, logs). T3's agents (`delegate_task`) just keep working, however long. Agents and commands inside the app itself that still make something end with this context: let them end first.
2. `t3_thread_send` to this thread (`$T3CODE_THREAD_ID`) with `mode: "queue"` and `freshContext: true`.
3. End your turn at once with one line. Start and change nothing more. No new thread, no archive, same model and effort.

No such tool? Give the message in one code block, to paste after clearing the conversation or into a new thread.

The user asks for a separate thread or another project? `t3_thread_launch`, and say that running agents stay with this one.
