# Where a stol runs

A weave, and a threading when there is one, are the same in every
place below that runs it, and so is the host: written once, in `stol-host`, it calls
`step` and decides everything a host decides (decision 0035). What differs
is the place: what keeps the records, has the clock, and runs a leaf's
command (decisions 0012, 0013, 0015). On a machine a stol
with no upstreams needs no threading: `stol <weave.json>` starts it,
and a posted record enters the weave's entry state when it names one
(decision 0017, point 2). With several entry states, a threading says
which.

A Worker is like a web page: it makes requests and runs no command
(decision 0045). It runs a weave only when the leaf of every state's
command (`run`, `take`, `query`) is a request; a weave with a state that runs a command is
deployed to a place that runs commands, a container or a laptop. The
Worker refuses it when it starts, `scripts/deploy <directory> cloudflare`
refuses it before anything is deployed, and `stol check --host` says it
for a threading with a `wrangler.jsonc` beside it, each in the same words,
naming every such state (`stol_host::threading::commands_refused`). No
leaf is a request until plan item 29.1, so today a Worker runs a weave
with no command.

| | the binary on a machine | stol inside a container | a Worker on Cloudflare |
|---|---|---|---|
| you write | a weave, your commands, a threading when needed | the same, and a Dockerfile | a weave with no command, a threading, deployment config |
| you start it with | `stol dev.json`, or `stol --host runner.json` | `docker run my-image dev.json` | `wrangler deploy --var WEAVE:…`, once, handed the weave as data |
| the place is | the `stol` binary | the same binary, inside the container (so on Fly.io) | a Durable Object |
| records are kept in | a journal file (`--data`, or `data` in the threading); else memory | a journal file inside the container: lost when it stops unless a folder is mounted | the Durable Object's storage |
| work arrives by | `POST /records`, or a poll of an upstream: now when it notifies, else the fallback poll | the same, while the container is up | the same; a notification wakes the object |
| it serves | `GET /records/{type}?since=`, what it produced, which a downstream polls; `GET /held/{type}`, what it holds, each record in its state | the same | the same |
| a command runs in | the machine's shell, or a container the command starts | the container's own shell | nowhere: a weave with one does not start (decision 0045) |
| secrets are | in the machine's environment | inside the container | in the Worker |
| when idle | the process waits | the container waits | nothing exists |

## The host, and the places it runs in

Decision 0035. The host is `stol_host::host::Host`, in
`crates/host/src/host.rs`, with no IO and no clock. It is handed one of
three things, with the time: a request (`fetch`), a timer that fired
(`alarm`), or how a command ended (`command_ended`). It says what to carry
out: the reply, the commands to start (`commands`), the events to deliver
and the adapters that take each (`deliveries`), the lines to log (`log`),
and when to wake it next. It checks the token, reads the request
(`stol_host::request`), looks a post's key up, calls `step`, builds an
ending from an exit, says the events and numbers them. A place does none
of that.

A place is an adapter. It does five things and decides nothing:

| | the laptop, and Fly.io (`crates/server`) | a Worker (`crates/worker`) |
|---|---|---|
| the adapter | `stol.rs`: the host behind one lock | `host.rs`: the host over SQLite, its results said as a Worker's; `object.rs` carries them out |
| **listen**: hand each request to the host, send its reply | axum, one fallback for every path (`http.rs`), reading a body no further than the host's `request::BODY_LIMIT` | the Durable Object's `fetch` (`object.rs`) |
| **keep**: the store, behind `stol_host::keep::Keep`, a post's key and its step as one write | the journal (`journal.rs`), else the engine's store in memory | SQLite (`store.rs`), each step one transaction |
| **run**: start a command it is handed, and say how it ended | a process with `sh -c`, or `docker run` of the threading's image (`command.rs`) | none: a weave with a command does not start (`host.rs`, decision 0045) |
| **deliver**: hand an event to an adapter of the threading | a bounded queue for each adapter, a command or an address (`events.rs`) | a post to each address, through `ctx.waitUntil` (`object.rs`); an adapter that names a command stops the start |
| **wake**: call the host at the time it asked for | one tokio task | the Durable Object's alarm |

Read once, for both: the request (`crates/host/src/request.rs`), an
adapter of the threading with its address and headers
(`threading::Settled`), a state's command (`Leaves::found`), an ending
(`host::Ran`), and the limit on a body (`request::BODY_LIMIT`, 413 past
it). An ending the store could not keep the host says again itself, at
the wake it asks for a second on, until it is kept: a place hands each
ending in once. The host remembers it in memory only, so a place that may
stop before that wake, as a Durable Object may be evicted, loses it
(finding 136).

What a place cannot do, it says when it starts (decision 0035, point 3):
a Worker runs no command, so a weave with a state that runs a command, and
an adapter that names a command, each stop its start (decision 0045).

**Every place passes one contract.** The cases are
`crates/host/tests/support/contract.rs`, 16 of them: a post held, refused,
sent twice, without its token; each refusal a request is given; a post
over 2 MiB; a command that completes, fails, runs past its limit or never
starts; a record let go; a wait that ends; a wake, an ending and a refused
post the store could not keep. Each place's test includes that file and
runs every case: `crates/host/tests/contract.rs` (the host alone, with a
clock that moves only when a case says), `crates/server/tests/contract.rs`
(the laptop, over real HTTP, time and processes) and
`crates/worker/tests/contract.rs` (the Worker's host over SQLite in
memory). The host alone and the laptop pass all 16 since 28.9 (#281),
which settled the two the contract first found: a post over 2 MiB, which
the laptop alone answered 413 (finding 129), and a never-started ending
the store could not keep, which a Worker did not say again (finding 130).
A Worker runs no command (decision 0045): the seven cases that run one
(`Case::needs_command`) are not its own. It is refused the contract's
weave, every command named, and runs the other nine over the same weave
without its states that have a command (`contract::without_commands`).

`./check` counts the code in `crates/*/src` written twice, and fails when
the count is above `quality/duplicates.md`. It does not see the same logic
written in other shapes (finding 127), so the contract, not the count, is
what shows two places agree.

## Adding a place

A machine reached over SSH, say. Decision 0035 leaves open what that is.
If it is the `stol` binary started there by a script, it is the laptop's
place and nothing below is needed. If it is new, it is an adapter and
none of the host:

1. Its own crate, depending on `stol-host` and `stol-engine`. It builds
   the host with `Host::new(host::placed(parts, endpoint)?, store, Told {
   .. })`, `Told` holding the weave's ID, the token, the threading's
   adapters as it writes them and `log_keep`. Each adapter's address and
   headers are read once, with `Adapter::settle`.
2. **keep.** A store that implements `stol_host::keep::Keep`: `sent`, and
   `one_write`, which runs the step and keeps the post's key in the same
   write, or nothing. Or one that is there: the journal, the engine's
   store in memory. A new store is added to
   `crates/worker/tests/store-contract.rs`.
3. **listen.** Read each request into `stol_host::request::Request`,
   reading the body only when `Host::reads_body` says and no further
   than `request::BODY_LIMIT` (past it, send `Response::too_large`, the
   host's reply), hand it to
   `Host::fetch` with the time, and send the `Response` back as it is.
   Match on no path and pick no status.
4. **run.** For each `Started` of `Host::commands`, find its command with
   `Leaves::found`, run it with the record on its standard input, and
   hand how it ended to `Host::command_ended` as a `host::Ran`, once: one
   the store could not keep the host says again itself. A place that may
   stop before the host's next wake says it again too.
5. **deliver.** Hand the `body` of each `Delivery` to each adapter its
   `to` names. Never wait for one; an adapter that fails stops nothing.
6. **wake.** Call `Host::alarm` at the time `fetch`, `command_ended` or
   `alarm` last gave, and at the time `Host::sooner` gives when it starts.
   Write each line of `Host::log`.
7. **What it cannot do**, refuse at its start, in words.
8. **The contract.** Add `tests/contract.rs` to the crate: include
   `crates/host/tests/support/contract.rs` by `#[path]`, implement its
   `Place` (`send`, `pass`, `end`, `store_fails`, `events`, `started`),
   and write one test for each case, by its name (`contract::case`, then
   `contract::run`), and one that the names it runs are
   `contract::names()`, whole, as the other two do. A place that does not
   pass is not a host. A case it cannot pass yet runs ignored, naming a
   finding.
9. `./check` green, the count of what is written twice no higher. A line
   it shares with another place belongs in `stol-host`.

## What the host does when a step produces an effect

The binary, on a machine or inside a container:

1. Finds the effect's command, the first of: the threading's leaf for the
   effect; the run's `sh` in the weave; the file `leaves/<effect>` beside
   the weave (decision 0017). A host with none for an effect does not
   start.
2. Starts it and writes the effect's record to its standard input.
3. Goes on serving; it does not wait.
4. When the command ends, reads its standard output and exit status. One
   printed object is the result it names with `"result"`, or the first the
   run declares; nothing printed, the status picks the result, 0 the first;
   anything else is `<effect>-failed`.
5. Makes that the result's record and calls `step` with it. Where the
   threading binds the result to an entry state it is held there; where it
   binds none, it is only the input to the record that ran the effect, and is
   not kept (decision 0016).
6. If the time limit passes first, kills the command and everything it
   started, and calls `step` with `<effect>-failed`.

A Worker runs none (decision 0045): a weave with a state that runs a
command does not start there.

## Choosing

- **stol inside a container** is the least to set up. It has to stay up to be
  given work, it forgets its records when it stops, and its secrets are
  inside.
- **A Worker** costs nothing when idle, and is like a web page: it runs
  a weave with no command, and refuses one with a command, which is
  deployed to a container or a laptop instead (decision 0045).
- **The binary** is what runs on your own machine, and is the same code as
  stol inside a container.
