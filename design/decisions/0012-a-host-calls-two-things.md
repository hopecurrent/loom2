# 0012 — A host calls two things

Date: 2026-12-08. Decided by the owner. Builds on decisions 0001, 0002 and
0009.

## Decision

How a loom moves and what keeps it alive are not the engine's business. The
engine offers two calls, and a **host** is anything that can make them.

| the engine offers | a host provides |
|---|---|
| `deliver(record)`: gate it and store it | a store that survives |
| `pass(now)`: move what can move, and answer when it next needs to run | a way to call `pass` at that time, or sooner when told something arrived |
| | one writer per record (decision 0009) |

1. **No fixed tick.** `pass` answers its next wake time: the earliest timeout
   among its records, or the next time an upstream is due a poll. A loom with
   nothing to do asks for nothing.
2. **A notification may be lost.** "Something arrived" only asks for a pass sooner. A
   pass looks at how things are, not at what it was told, so a missed notification is
   caught by the next pass.
3. **Crash-only.** Everything a loom knows is in its store. Stopping one at
   any moment is safe, and starting it again is the only recovery.
4. **No loom logic in a host.** A host that needs to know a table, a state or
   a record type is wrong.
5. **The first hosts:** a timer in a process (the binary); an alarm in a
   Durable Object (the Worker); a test that calls `pass` by hand with its own
   clock.

## Where this comes from

Two existing designs, taken as the superset and raided, not depended on:

- **The Kubernetes controller**, for how it moves: be woken, look at how
  things are, act, say when to be woken next.
- **The virtual actor** (Orleans, Erlang's processes, the Durable Object), for
  what keeps it alive: nothing does. It exists by name, owns its state, is
  woken for a message or a timer, and is dropped when idle.

From Erlang's state machines, kept for later: postponing what a state cannot
handle until the state changes, restart as the only recovery, and two versions
of a definition running while records are in flight.

## Consequences

- The tick added by plan item 12.7 becomes a timer set from `pass`'s answer.
- Plan item 13.7 (the pass on the alarm) sets the alarm from the same answer.
- Plan section 16.
