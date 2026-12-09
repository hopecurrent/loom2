# 0006 — Guards move records; an arriving record is placed in a state

Date: 2026-12-08. Decided by the owner. Supersedes points 2 and 3 of decision
0003 and the "three rows fired by records" of decision 0004, point 5.
Superseded in part by decisions 0007, 0008, 0013 and 0014.

## Decision

1. **No trigger.** A transition is `from`, `event`, `guard`, `to`, `effects`,
   and nothing else. The trigger added by plan item 14.2 is removed.
2. **The event is the edge's name.** It adds meaning for a reader and appears
   in results. Nothing outside the table has to name an event for a record to
   move.
3. **Guards move records.** Each pass, a loom tries the transitions from a
   record's state in table order and takes the first whose guard passes. No
   passing transition means the record stays, and that is not an error. One
   transition per record per pass.
   Replaced by decision 0007, point 3, then decision 0008: the ways out of one
   state are tried in written order. A pass is a `step` since decision 0013.
4. **A condition is a guard.** "The lease has run out" is the guard on
   `leased → lost`. Guards are handed the time.
5. **An arriving record is placed in a state.** A loom has a default entry
   state. It may map an upstream, or an upstream and a record type, to another.
   Waiting for a record is a state with no way out except being placed
   elsewhere.
   Replaced by decision 0014, points 6 and 8: no default entry state; the host
   binds sources; a waiting record listens for the input.
6. **A record that comes back replaces the one held.** Same identity, new
   state, so nothing is worked twice.
   Replaced by decision 0014, points 3 and 4: the same identity again changes
   nothing, and nothing is replaced.
7. **No strategy.** This part of decision 0003 stands: `decide` goes.

## Why

The trigger answered "who raises this event?" with a third kind of thing beside
states and guards. The owner's model needs no third kind: a condition is
already a guard, and a record arriving is already a state the record is in.
The diagram is then the whole loom, which is decision 0003's own measure.

## The code loom under this decision

| from | event | to | guard |
|---|---|---|---|
| queued | claim | leased | — |
| leased | timeout | lost | the lease has run out |
| leased | start | running | — |
| running | timeout | lost | the lease has run out |
| lost | reclaim | queued | — |
| returned | finish | candidate | every red test green, every changed file inside allowed paths |
| admitted | accept | done | — |
| rejected | reject | queued | — |

Entry states: `queued` by default; `returned` for what the runner sends;
`admitted` and `rejected` for the ci loom's `admission` and `rejection`.
The default is replaced by decision 0014, point 8: the host binds each.

## Consequences

- Order in the table matters more: `timeout` is listed before `start`.
- A state with an unguarded way out is left on the next pass. A state meant to
  wait has no way out.
  The next pass is the next `step` since decision 0013.
- A loop with no guard in it spins. The ci loom's `rejected → queued` retry is
  removed; a retry is a record sent again.
- The spec: `LOOM-trigger` is replaced by `LOOM-entry`, and `LOOM-loop` says
  the above.
- Plan items 14.2 (retired), 14.4, 14.5, 15.3, 15.8 and 15.12 change.
