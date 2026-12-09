# 0004 — What does the work is another loom

Date: 2026-12-08. Decided by the owner. Settles plan item 13.4. Superseded in
part by decision 0006.

## Decision

A state that waits for work is a state whose way out is a record arriving. What
sends that record is not in the table: a person, a queue on one machine, a
container, or a whole weave. So:

1. **A loom may use looms.** An effect hands a record to an inner loom; a
   transition waits for what the inner loom produces. From outside, the outer
   loom is its manifest and nothing more.
2. **Inner looms are private.** A private upstream is polled like any other,
   and neither it nor its record types appear in the outer manifest.
3. **Looms are not only chains.** A loom has any number of upstreams, each
   polled at its own cursor. It never knows who polls it. A join (two records
   must both have arrived) is two states, or one guard; it is not a feature.
4. **An arriving record names the record it is about**, and a record's
   identity carries where it came from, so two upstreams cannot collide.
5. **The code loom.** Consumes `work-item`, produces `candidate`. Its table is
   the dev table with three rows fired by records: `finish` by `work-result`,
   `accept` by `admission`, `reject` by `rejection`. Entering `leased`
   produces a `lease`. `running` also times out to `lost`.
   The three rows fired by records are replaced by decision 0006, point 5. The
   code loom is `dev` (`examples/definitions/dev.json`), rewritten under 0014.
6. **The runner is a private loom of the code loom.** It consumes `lease` and
   produces `work-result`. The first runner is the queue on the owner's
   machine. The second runs in a Cloudflare sandbox.
7. **The agent and its model are the runner's configuration.** No table names
   them. Cost decides: the default is the cheapest model that passes the gate.
8. **The weave has a cycle.** The code loom consumes the ci loom's `admission`
   and `rejection`; the ci loom consumes the code loom's `candidate`.

## Why

The dev table already had `running --finish--> candidate` with nothing to fire
it. Naming the sender in the table would tie the gate to one way of working.
Leaving it out lets the local queue and a cloud container be the same thing to
the gate, so moving from one to the other changes no row.

## Consequences

- The three options in the 13.4 brief collapse: whoever does the work polls
  for a `lease` and posts a `work-result`. The brief is removed.
- The ci loom's checks must come from a result, not a hardcoded `true`.
- A weave with a cycle is allowed: decision 0005.
- Plan section 15.
