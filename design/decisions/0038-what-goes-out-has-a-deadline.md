# 0038 — What the sto sends out has a deadline the sto keeps

Date: 2026-12-11. Decided by the owner. Adds to decisions 0014, 0025 and
0035.

## Context

When a record enters a state with a command, `step` gives the command a
number, keeps it on the record, and says "start this". From then on the
sto waits to be told how the command ended. Telling it is the host's:
the place runs the command, and the host calls `step` with the ending.

So the sto depends on something outside it to come back. Three ways it
does not, found on 2026-12-11:

- a place handed an ending the store could not keep, and did not say it
  again (finding 130, fixed in 28.9 for the case found);
- a host that stops while a command runs remembers nothing of it when it
  starts again: the record holds a command's number and nothing will
  ever say how it ended;
- an ending owed is remembered in memory only (finding 136).

In each, the record stays where it is unless the weave wrote an `after`.
A command's time limit is kept by the host and by nothing else.

The owner, 2026-12-11, told that the host had failed to tell the sto a
command ended: "let's insulate the core better then. have all things
going out be on timeout."

## Decision

1. **Everything `step` sends out has a deadline, and `step` keeps it.**
   A command started is the one thing a sto sends out and waits on today.
   When `step` starts one, it keeps on the record, in the store, the
   time by which its ending must have been said.
2. **At the deadline, with no ending said, the sto ends the command
   itself.** The record wakes, as it does for an `after`, and `step`
   treats the command as failed, past its limit: the record takes the
   way out the weave wrote for a command that failed, the event `ended`
   is said with those words, and the number is dropped, so an ending
   that comes later is shown to nothing, as any late ending is.
3. **The deadline is the command's limit and a margin.** The limit is
   the leaf's, as the threading writes it, or the default. The host
   still kills the command at its limit and says so; the sto's deadline
   comes a little after, and is met only when the host did not come
   back. The sto is told each command's limit when it is made: it reads
   no clock and no threading.
4. **This holds in every place, and across a stop.** The deadline is in
   the store with the record, so a host started again over the same
   store wakes for it and ends the command, with nothing remembered in
   memory.
5. **What the weave says is unchanged.** Where the record goes is the
   weave's way out after a failure. A weave with no such way out lets
   the record go, as `STOE-gone` says today.
6. **A new thing a sto sends out and waits on takes a deadline the same
   way** (a request a leaf makes, decision 0036, is the next).

## Not decided here

- Whether a host started again should end at once every command a record
  still holds, without waiting for the deadline. The deadline covers it,
  later.
- Events handed to adapters: the sto does not wait on them.

## Consequences

- Plan item 28.10, built after the first release: the owner,
  2026-12-11, "probably too much work for first release. I do want to
  get this out and stood up". Until then a weave that must not leave a
  record waiting writes an `after` on each state with a command.
  Finding 136 is settled by it: an ending owed and
  forgotten is ended at the deadline.
- The contract (28.7) gains a case: a command whose ending is never
  said.
