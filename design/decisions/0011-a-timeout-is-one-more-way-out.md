# 0011 — A timeout is one more way out

Date: 2026-12-08. Decided by the owner. Superseded in part by decision 0014.

## Decision

1. **A timeout is a way out of a state, like any other.** It reads
   `.after(days(7)).go("counting")`: a record that has been in the state that
   long takes it. It is a rung on the state's ladder (decision 0008).
2. **It is never required.** No state must have one. A record may be parked
   in a state until something outside places it elsewhere, for as long as the
   diagram says.
3. **The engine knows no state by name.** It sees structure only. Nothing is
   special about a state called `done`, or any other.
4. **The engine provides one thing:** when each record entered the state it is
   in. Conditions may use it.
   Narrowed by decision 0014, point 7: a condition may also read the input.
5. **A lease is not an engine idea.** It is what the dev loom does with a
   timeout, as a book club's "voting closes after a week" is what that loom
   does with one.
6. **Good use is advice.** Building a loom may mention a waiting state with no
   time limit, or a timeout whose record nobody consumes. It never refuses.
   The recommended shape: a timeout leads out, back to the upstream or to a
   loom that collects them, carrying where the record was and why it waited.

## Why

A record that waits for ever, silently, is the failure a gate must not have.
The owner's answer is a practice, not a rule: give waiting a limit and send
what times out somewhere. Making it a rule would forbid parking, which every
real process needs, and would make the engine care what states mean.

## Consequences

- The dev loom's `stamp_lease` effect and `fence` field go; the lease becomes
  `.after(..)` on `leased` and `running`. Plan item 16.3.
- A loop that a timeout feeds needs a guard that counts, or a record goes
  round on a timer for ever.
- Plan section 16.
