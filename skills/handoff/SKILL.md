---
name: handoff
description: Hand this project over to a new manager in a new thread, completely by yourself. Use for /handoff, "hand it over", "new manager", "start fresh in a new thread".
---

# Hand over

The user does nothing: no questions, nothing to copy, no approval. Words behind `/handoff` count as wishes, such as another model for the new manager.

## 1. Save what only this conversation knows

The new manager sees the project and `agent task`, never this conversation. Run `agent task`, but do none of its steps and start nobody. Then save, in the user's words:

- **The goal**, also that of a running `/goal`: `agent task goal "..."`
- **How they always want it**: models, limits, what never to do: `agent task always "..."`, one for each.
- **Wishes, answers and corrections** that are not on the list yet: `agent task add "..." --as KIND`, or `agent task tell ID "..."`. Pictures by their full path.
- **Your own unfinished work**: a task that names the folder or branch, what is done and what is left.

Run `agent task` and `agent task show` once more. Would a stranger with only that miss anything? Save it too.

## 2. Start the new manager

Make a new top-level thread, with the tool that does that (in T3 Code `t3_thread_launch`. Not `t3_thread_handoff`, which moves this thread to another computer, and no subagent):

- the same project, in its main folder (`workspaceStrategy` `root`), titled `PROJECT manager`
- the same model, options and permissions as this thread, unless the user or an `always` wish names others
- this message, and nothing else: `You are the manager. Run agent task and do what it prints.`

Did it start? Read the thread once. No tool for it? Then say only: open a new thread in this project and write "You are the manager".

## 3. Leave

You are no longer the manager. Start and judge nothing more, also when a `/goal` of this thread asks you to go on: it is the new manager's now.

- **Workers you started still run?** They report to you, not to the new one. Each time one does, send the new thread `Run agent task` (`t3_thread_send`), and nothing else.
- **None left?** Archive this thread (`t3_thread_organize`, `archive`).

Reply with one line: the link to the new thread.
