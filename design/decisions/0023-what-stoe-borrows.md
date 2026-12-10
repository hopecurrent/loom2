# 0023 — What Stoe borrows: `completed`, retry, events, health, a version

Date: 2026-12-10. Decided by the owner. Supersedes part of decision 0021:
the word `passed`. Adds to decisions 0020 and 0022.

The owner had Stoelzl set beside Kubernetes and AWS Step Functions, to
see what is worth making the same. This file holds what the owner took.
How each is spelled in weavecode and in a threading is not decided here:
each is asked on its own.

## Decision

1. **The project's short name is Stoe.** The owner: "call it stoe now
   please".

2. **`passed` becomes `completed`.** The owner: "'passed' now becoming
   'completed', like kubernetes." `failed` and `otherwise` stand.

3. **Stoe says what happens, as events, and adapters take them.** The
   owner: "stoe knows when they move … so, naturally, when that happens,
   people wanna know … events first, I agree. but - no list. adapters.
   possibly adapters can 'subscribe' to event types? easiest of that being
   a script that appends to a file. not stoe's problem though,
   ultimately." An event carries a reason and a message. Stoe keeps no
   list of events and serves none.

4. **An event may be lost.** The owner: "they can be lost. you lose events
   if telemetry is down. if you care, wire a backup in your adapter".

5. **The first adapter writes to ClickHouse.** The owner: "reason/message
   -> db. i'm using clickhouse. that's the first adapter."

6. **A loom says it is running, and what it is.** The owner: "i want
   health too - minimal though. process is running. possibly version,
   capabilities? … probably that I just deployed what I thought I did".

7. **What Stoe itself knows of a record sits apart from the record; a
   command may still change the record.** The owner: "with automated stoe
   things, yes, separate. but.... i think changing a record is ok as a
   feature."

8. **Weavecode gets a retry.** The owner: "let's borrow Retry."

9. **A draft may carry a comment, and says its version.** The owner, of a
   version: "obviously, lets start that too"; of a comment: "comment
   sure."

10. **The threading stays outside the draft.** The owner wondered whether
    a draft might hold its threading or name it. It was not taken: the
    threading names the draft, as the host document does today.

## Put off

- Watching: a client told of changes as they happen. Events come first.
- Labels and selectors on `GET /held`. The owner: "yeah yeah, later."

## Not decided

- How `retry`, the comment and the version are written in weavecode.
- How a threading names an adapter, and how an adapter says which events
  it takes.
- The events: their names, and what each carries.
- What the health reply holds, and its path.
- Which of a record's facts are Stoe's: its ID, its state, when it
  arrived, the last reason and message, how many times its command was
  tried.

## Consequences

- None of this is built. The code still reads `passed`.
- Decision 0022's sweep of the names and this decision's `completed` are
  best done as one change.
