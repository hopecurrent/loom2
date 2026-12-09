# 0012 — A host calls two things

Date: 2026-12-08. Decided by the owner. Builds on decisions 0001, 0002 and
0009. Supersedes part of decision 0001 (the tick). Superseded in part by
decisions 0013 (the two calls), 0014 and 0017 (point 4).

## Decision

How a loom moves and what keeps it alive are not the engine's business. The
engine offers two calls, and a **host** is anything that can make them.

| the engine offers | a host provides |
|---|---|
| `deliver(record)`: gate it and store it | a store that survives |
| `pass(now)`: move what can move, and answer when it next needs to run | a way to call `pass` at that time, or sooner when told something arrived |
| | one writer per record (decision 0009) |

The two calls are replaced by decision 0013, point 1: one call, `step`.

1. **No fixed tick.** `pass` answers its next wake time (`step` returns it since
   decision 0013): the earliest timeout
   among its records, or the next time an upstream is due a poll. A loom with
   nothing to do asks for nothing.
2. **A notification may be lost.** "Something arrived" only asks for a pass sooner. A
   pass looks at how things are, not at what it was told, so a missed notification is
   caught by the next pass.
3. **Crash-only.** Everything a loom knows is in its store. Stopping one at
   any moment is safe, and starting it again is the only recovery.
4. **No loom logic in a host.** A host that needs to know a table, a state or
   a record type is wrong.
   Narrowed by decisions 0014, point 8 (the host binds sources and record types
   to entry states, by name) and 0017, point 3 (the host reads a command's
   result against the run's list).
5. **The first hosts:** a timer in a process (the binary); an alarm in a
   Durable Object (the Worker); a test that calls `pass` by hand with its own
   clock. Each calls `step` since decision 0013.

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
