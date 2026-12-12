# A working loom

Replaced by [`stoe.md`](stoe.md) on 2026-12-08: its boxes are there now. Kept
because older briefs name it.

Draft, 2026-12-07. The product path. Where it says S, one worker session; M, one
or two; L, three or more. **This file wins** over any brief written from it.

**The goal in one line:** a loom that starts, gates what it is given, replies
with the gate's own words, and does not lose its records when it restarts.

## What is broken now

The binary gates nothing, and the wire says `201` for everything:

```
main.rs:54      http::router(manifest(...), store())     no table at all
main.rs:71      gate: "none wired: this process serves the HTTP surface only"
http.rs:132     submit stores the envelope, returns 201   the table is never walked
weave.rs        DevState::submit returns silently on wrong type, duplicate,
                bad JSON, or a refused transition — the caller still gets 201
```

`walk()` is reached from three places: the loop (which the binary never starts),
`weave.rs` (whose `start_dev`/`start_ci` are called **only by its own e2e test**),
and the unit tests. That is why the tree is green and the product does nothing.

## The four that block "working"

| # | item | size | done |
|---|---|---|---|
| W1 | `main.rs` serves a real loom: `--table dev\|ci`, a manifest that is true, a real port | S | - [ ] |
| W2 | `submit` walks the table, and a refusal is a reply — 400 for a shape failure, 422 for a gate's error, the gate's message in the body | M | - [ ] |
| W3 | a durable `Records` implementation — the store survives a restart | M | - [ ] |
| W4 | re-verify: a loom re-checks every record it consumes instead of trusting the upstream's verdict | L | - [ ] |

**W1, seam.** `main.rs` stops building an empty manifest by hand. It names a
table (`--table dev` → `DEV_TABLE`, `--table ci` → `CI_TABLE`), takes the
manifest from the same place the table does, and serves on `--port`. The
assembly already exists in `weave.rs`; W1 makes it reachable from the binary with
a port instead of a random one. **Check:** `cargo run --bin loom -- --table dev
--port 3000`, then `GET /.well-known/loom.json` names `dev-loom` and the types it
takes and produces — and a test asserts the binary's manifest matches the table.

**W2, seam.** Two changes, one commit each if they argue: the router takes the
table and walks on submit; and `Records::submit` returns its outcome instead of
`()`. The status mapping lives in `http.rs` (400 shape / 422 gate error), per the
construction plan's D8. **Check:** posting a record the gate errors on is replied to
with 422 and the gate's message, and nothing is stored; a well-formed one that passes
is replied to with 201 and is pollable.

**W3, seam.** `Records` gains one implementation backed by a file — one envelope
per line, appended, replayed on start. No database. **Check:** start a loom, post
three records, kill it, start it, poll: the three are there. This is the
difference between a demo and a thing that runs.

**W4, seam.** The rule is stated (`wiring.rs:146`) and tested at the wiring
level; nothing enforces it when a candidate arrives from an upstream. A loom that
consumes a type it also gates must walk its own table on the incoming record and
ignore the upstream's verdict, recording a disagreement when they differ.
**Check:** an upstream that sends a candidate its own table would error on is
refused, and the refusal is recorded rather than believed.

## The error work, already planned

| item | size | where |
|---|---|---|
| 2 — four kinds, `DefaultPolicy` | S | `design/work/loom-four-kinds.md`, ready |
| 3 — the wires out; effects before the state commits | M | `roadmap/construction-and-errors.md` §5 |
| 1 — construction validation | M, three sessions | parked brief |
| 4 — a loom handles all four | S | §6 |
| 5 — looms as crates, boundary test | S/M | §7 |

Item 3 carries a correctness bug, not just a contract: `engine.rs` sets the
record's state and *then* applies the effects, so a failed effect leaves the
record advanced.

## Tests

| item | size | where |
|---|---|---|
| C1 — tests for `main.rs` (0% of 99 lines) | S | `roadmap/coverage.md` |
| C2 — tests for `weave.rs` (86% of 421 lines) | M | same |
| C3 — the refactor: internals to a sibling file, externals to `tests/` | S/M | same |
| C4 — the gate: per-file floor and diff coverage | S | same |

## Ship

| # | item | size | done |
|---|---|---|---|
| S1 | the image has never been built; nothing has run `docker build` | S | - [ ] |
| S2 | a health endpoint and graceful shutdown — an orchestrator cannot tell a live loom from a dead one, and a restart drops in-flight work | S | - [ ] |
| S3 | nothing runs `./check` but a human: no CI workflow | S | - [ ] |

## Not planned, deliberately

Auth, multi-tenancy, metrics, tracing, retry backoff, a database adapter, a
plugin ABI. Each is real; none is on the path from "gates nothing" to "gates
what it is given, and remembers".

## Order

1. **W1** — a loom that serves something true. Half a session.
2. **C1, C2, C3** — tests, once `main.rs` and `weave.rs` have stopped moving;
   writing them first means rewriting them.
3. **W2** — the gate replies. This is what makes the README honest.
4. **W3** — it survives a restart.
5. Error work 2 → 3 → 1 → 4 → 5, then W4, then S1–S3.
