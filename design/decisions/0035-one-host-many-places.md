# 0035 — One host, written once; a place to run is an adapter

Date: 2026-12-11. Decided by the owner: asked whether both proposals
below stand and whether to mark this decided, commit it and start 28.1 to
28.3, "Yes, go ahead". Adds to decisions 0012, 0013, 0029 and
0034.

## Context

The owner, 2026-12-11: "we deploy to many places like cloudflare and
fly.io, ssh would be another shape, etc. duplication must be minimized as
much as possible for q/a to pass. adapter/core type of code orginazation
needed? not sure how the workers got away with this one."

Stoe has two hosts. `crates/server/src/sto.rs` runs under tokio, on a
laptop and on Fly.io. `crates/worker/src/host.rs` runs in a Cloudflare
Durable Object. Each one, for itself:

- checks the token, reads a request, and picks the reply's status;
- looks a post's `Idempotency-Key` up, calls `step`, and keeps the key
  with what the step wrote, as one write;
- says the events of a post, numbers them, and picks the adapters that
  take each;
- remembers each command started, builds its ending from an exit, a
  stderr and a limit, and calls `step` with it;
- works out when it next needs waking, and tries again in a second when
  the store fails.

That is one host written twice, about 700 lines each. They differ only in
what carries a thing out: a tokio task or an alarm, a process or a
container, a journal file or SQLite, axum or the Worker's `fetch`.

How it passed: `./check` runs the formatter, clippy, the tests and the
coverage floor. Nothing in it counts what is written twice. Each host was
built item by item, each item with its tests, and a twin was found only
when a person read both (plan section 20.2, item 27.6, findings 120 to
122).

The Worker's host is already most of the answer. `Host` there is plain
Rust with no Worker type: it is handed a request and the time and returns
a reply, the commands to start, the events to post, the lines to log and
the time to wake. The laptop's host does the same things with tokio mixed
through them.

## Decision

1. **The host is written once, in `stoe-host`, with no IO and no clock.**
   It is handed one of three things, with the time: a request, a timer
   that fired, or how a command ended. It returns what to do: the reply,
   the commands to start, the events to hand to adapters, the lines to
   log, and when to wake it next. Every choice a host makes is made
   there.

2. **A place to run is an adapter, and only carries things out.** It
   does five things, and decides nothing:
   - **listen**: hand each request to the host, send the reply back;
   - **keep**: the store, behind one trait, with a post's key and what
     its step wrote kept as one write;
   - **run**: start a command it is handed, and say how it ended;
   - **deliver**: hand an event to an adapter of the threading;
   - **wake**: call the host at the time it asked for.

   The laptop's binary is one adapter (tokio, axum, processes or `docker
   run`, the journal). The Worker is another (a Durable Object, its
   alarm, containers, SQLite). A third place, a machine reached over SSH
   for one, is a third adapter and none of the host.

3. **What a place cannot do, it says when it starts.** A Worker has no
   shell, so a threading whose adapter names a command stops a Worker's
   start, as today. The host does not ask which place it is in.

4. **A request is read once.** The path, the method, the content type
   and the status of each refusal (404, 405, 415, 400, 401) are decided
   in `stoe-host`. The laptop's HTTP library only carries bytes.

5. **Every place passes one contract.** One set of tests says what a
   host does, request by request and event by event, and it is run
   against each adapter. A place that does not pass is not a host.

6. **`./check` counts what is written twice** between the crates, and
   fails when the count rises. It starts at what is there on the day it
   is built and is lowered as the items of section 28 land.

## Where the two hosts differ today, and what the one host does

Settled by the owner, 2026-12-11.

- **An ending the store could not keep.** The laptop lost it, and the
  state's `after` was the record's way out. The Worker replies 503 and
  the container says it again. The host says it was not kept, and every
  adapter says it again after a second.
- **A post refused when the write also fails.** The Worker says the
  event `refused`; the laptop said nothing. It is said.
- **When `started` is said.** Settled by 27.6: with the step's other
  events, before any command starts.

## Not decided here

- What a machine reached over SSH is: the `sto` binary started there by
  a script, or a place commands are run from elsewhere. Either is an
  adapter or less; neither changes the host.
- A crate for each adapter beyond the two there are.
- `crates/worker/src/git.rs` and `out.rs`: what a Worker's container may
  reach. They are a Worker's own, and finding 117 stands.

## Consequences

- Plan section 28.
- `crates/worker/src/host.rs` becomes the Worker's adapter and its
  `Config`; `crates/server/src/sto.rs` becomes the laptop's adapter.
- Findings 120 to 122 are settled by item 28.6.
