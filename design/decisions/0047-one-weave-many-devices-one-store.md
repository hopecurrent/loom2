# 0047 — One weave on many devices, one store

Date: 2026-12-12. Decided by the owner: points 1 and 2. Points 3 to 10
are the writer's choice, from the owner's words, and the owner may change
any of them. Adds to decisions 0009 and 0035, and to `STOL-writer`.

## The owner's words

- "It's not a very useful system if weaves can't be deployed at whim."
- "if database supports atomic transactions, where would race conditions
  come from?"
- "same weave - two different devices. that's the workflow"
- Asked whether the devices share one live database or each keep a copy
  and sync: "A they would share one live database".

## Context

Every place today keeps its own records: a journal file on the laptop and
on Fly.io, a Durable Object's SQLite on a Worker. A stol has one writer
because one place holds its store, not because the spec asks for it:
`STOL-writer` asks only that at most one step writes a given record at a
time, and says a stol may run in more than one place provided that holds.

A Durable Object is single-threaded, so nothing in `Keep`
(`crates/host/src/keep.rs`) guards against two hosts. It has two calls,
`sent` and `one_write`. With two hosts on one store, a transaction alone
does not stop these:

1. **Read, decide, write.** Both hosts read a record in state A, both
   step it, and both writes commit: it moved twice.
2. **Timers.** Both hosts ask for the records due and both step each one.
3. **What a database cannot roll back.** Both hosts start the same
   command, or say the same event.
4. **The same post twice at once.** Two hosts given one `Idempotency-Key`
   each make a record.

## Decision

1. **One weave runs on many devices at once**, each a host with its own
   threading, all over one shared store. A device may join or leave at
   any time, and none is the main one.
2. **The store is one live database with atomic transactions.** Each
   device reaches it while it runs. A device that cannot reach it serves
   nothing; there is no copy kept offline and nothing to sync.
3. **A record is written only as it was read.** Each record has a
   version. A step's write is kept only when the record's version is the
   one the step read, and the write increases it. A write that loses is
   kept by nothing: the host reads the record again and steps it again.
4. **A due record is claimed.** A host asking for the records due is
   given each with a lease that ends after a short time (the store's
   own, of the order of the commands' limits for a command, of seconds
   for a move). Another host is not given it until the lease ends or is
   given up. A host that stops loses its leases, and the records go to
   another.
5. **A command is claimed in the same write as the move that starts
   it.** The write records the command's number and the host that will
   run it. The host starts the command only once that write is kept, so a
   command is started by one host. A host that dies between the write
   and the start leaves the command to be run again when its lease ends,
   which `STOL-leaf` allows ("a command MAY run more than once").
6. **An ending is matched by the command's number** in the store, as it
   is now, so it may come back to a host that did not start it.
7. **A host claims only what it can run.** Each host says, when it
   claims, the commands its threading can run. A record whose state's
   command a host cannot run is not given to it. A record no host can
   run waits, and `GET /health` of each host says how many such records
   it saw.
8. **The key of a post is unique in the store.** Two posts with one
   `Idempotency-Key` at once make one record, and both are answered with
   its ID.
9. **An event is said by the host whose write was kept.** A write that
   loses says nothing, so each event is said once, as with one host.
10. **The host decides as it does now.** All of this is in `Keep` and in
    the stores that implement it. The host gains no rule, a place gains
    no decision, and one store in memory or a Durable Object still runs
    a single host as before.

## Proof

The contract (`crates/host/tests/support/contract.rs`) gains a place of
two hosts over one store. The same requests and wakes go to both, in
turns and at once, and every case must end as it does with one host:
each record where it should be, each command started once, each event
said once.

## Not decided here

- **Which database.** Anything with transactions and row locks will do.
  Postgres is the obvious one: reachable from a laptop, from Fly.io and,
  through Hyperdrive, from a Worker. A Worker that serves its Durable
  Object as the store over HTTP keeps all of it on Cloudflare. The owner
  names the first.
- **Two weaves, or two versions of one, over one store.** Out of scope:
  every device runs the same weave. A deploy that changes the weave still
  stops the old before the new starts.
- **Devices that go offline and sync.** Not built: each device reaches
  the one store while it runs (point 2).
- **The length of a lease**, and whether a command's lease is renewed
  while it runs.

## Consequences

- `Keep` gains a version on each record, a claim of due records with a
  lease, and a command claimed in the move's write; the journal, the
  store in memory and the Durable Object's store implement them for one
  host.
- A store over the chosen database implements `Keep` for many.
- The contract gains the place of two hosts over one store.
- A plan section, with its briefs, follows once the owner names the
  database.
