# 0047 — One weave on many hosts, its records kept in one place

Date: 2026-12-12. Decided by the owner: points 1 to 3. Points 4 to 10
are the writer's choice, from the owner's words, and the owner may change
any of them. Adds to decisions 0009 and 0035, and to `STOL-writer`.

## The owner's words

- "It's not a very useful system if weaves can't be deployed at whim."
- "if database supports atomic transactions, where would race conditions
  come from?"
- "same weave - two different devices. that's the workflow"
- Asked whether the hosts share one live database or each keep a copy
  and sync: "A they would share one live database".
- "obviously the database is up to the deployment, etc, not part of
  stol"

## Context

Each host today keeps its own records: a journal file on the laptop and
on Fly.io, a Durable Object's SQLite on a Worker. A stol has one writer
because one host holds its records, not because the spec asks for it:
`STOL-writer` asks only that at most one step writes a given record at a
time, and says a stol may run in more than one place provided that holds.

A Durable Object runs one request at a time, so nothing in `Keep`
(`crates/host/src/keep.rs`) guards against two hosts. With two hosts
keeping records in one database, a transaction alone does not stop these:

1. **Read, step, write.** Both hosts read a record in state A, both step
   it, and both writes are kept: it moved twice.
2. **Timers.** Both hosts ask for the records due, and both step each one.
3. **What a database cannot undo.** Both hosts start the same call, or
   say the same event.
4. **The same post twice at once.** Two hosts given one `Idempotency-Key`
   each hold a record.

## Decision

1. **One weave runs on many hosts at once**, each with its own threading,
   all keeping its records in one place. A host may start or stop at any
   time, and none is the main one.
2. **Where the records are kept is the threading's**, as it is now: one
   live database with atomic transactions, which every host reaches while
   it runs. Which database it is belongs to the deployment, not to stol.
   stol says what it asks of one (`Keep`), and nothing more.
3. **There is no copy kept apart and nothing to sync.** A host that
   cannot reach where its records are kept serves nothing.
4. **A record is written only as it was read.** A step's write is kept
   only when the record is still as the step read it. A write that is not
   kept changes nothing: the host reads the record again and steps it
   again.
5. **A record that is due is stepped by one host.** A host asking for the
   records due is given each for a short time, and no other host is given
   it in that time. A host that stops gives them up when that time ends.
6. **A call is started by one host.** The write of the move that starts a
   call says which host runs it, and that host starts it only once the
   write is kept. A host that stops between the write and the start leaves
   the call to run again, which `STOL-leaf` allows ("MAY run more than
   once").
7. **An ending is matched by the call's number**, as it is now, so it may
   come back to a host that did not start the call.
8. **A host is given only records whose call it can run**: its threading
   says which it can. A record no host can run waits.
9. **The key of a post is held once.** Two posts with one
   `Idempotency-Key` at once hold one record, and both are answered with
   its ID.
10. **An event is said by the host whose write was kept**, so each event
    is said once, as with one host.

All of points 4 to 10 is what `Keep` asks of where records are kept. The
host decides as it does now, and a host that keeps its records alone (the
journal, memory, a Durable Object) keeps them as before.

## Proof

The contract (`crates/host/tests/support/contract.rs`) gains a place of
two hosts keeping their records in one place. The same requests and
timers go to both, in turns and at once, and every case must end as it
does with one host: each record where it should be, each call started
once, each event said once.

## Not decided here

- **Two weaves, or two weavecode versions of one, keeping records in one
  place.** Every host runs the same weave. A deploy that changes the weave
  still stops the old before the new starts.
- **Hosts that work apart and sync later** (point 3).
- **How long a host is given a due record**, and whether that time is
  given again while its call runs.

## Consequences

- `Keep` gains what points 4 to 9 ask, and the journal, memory and the
  Durable Object's store do it for one host.
- What keeps a stol's records in a database a deployment names is written
  against `Keep`, outside the host.
- The contract gains the place of two hosts.
- A plan section follows.
