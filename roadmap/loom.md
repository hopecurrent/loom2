# Loom — the one plan

Draft, 2026-12-08. This file replaces `a-working-loom.md`,
`construction-and-errors.md`, and `coverage.md`. None of them is wrong; this one
is ordered and cut to the size a worker can finish in one session without a
human mid-flight.

**The plan wins** over any brief written from it. A brief is dated, names its
item here, and is stale the moment the two disagree.

**Sizing.** XXS — rename, one function, one test, 5 min. XS — one file, one
concept, one commit, 10–15 min. S — 2–3 files, needs a test file, one worker
session. M — 2–3 sessions, or two workers on adjacent items. L — needs a design
decision first.

**A box is ticked** only when the commit is on `main` and `./check` green.
Zero other state is recorded here.

## Where we are

As of 2026-12-09. A loom is a definition written as data. A way out that runs
an effect names the results its command may give, and building refuses a loom
that does not listen for them or for the effect's failure (decision 0016). An
effect's command is found in the host document, in the run (`sh`), or in
`leaves/<effect>` beside the definition, and a command that prints nothing
gives its result by its exit status (decision 0017). A loom with no upstreams
starts from its definition alone, `loom <definition.json>`; a host document
says where records come from when there is more to say. Decision 0018, of
2026-12-09, supersedes 0016 and parts of 0014, 0015 and 0017; it is decided
and not built, and the tree still does what 0016 and 0017 say. §22 is the
plan to build it, and its first item is the owner's.

The engine is one call, `step`, with no input or output inside it. Three hosts
call it: the binary, the same binary inside a container, and a Cloudflare
Worker ([`design/hosts.md`](../design/hosts.md)). A loom serves what it
produced at `GET /records/{type}?since=`, which is what a downstream polls, and
what it holds, each record in its state, at `GET /held/{type}`.

On one machine, three looms take a piece of work from posted to `done`: dev
leases it, the runner has an agent do it in a container, and ci admits it.
They are examples, each a definition file in `examples/definitions/`: no
host knows a definition by name.
The same runs with the runner on a Worker under `wrangler dev`, each command
in a container of its own. `examples/intake` is a fourth loom written from a
definition, a host document and a folder of commands alone. Nothing is
deployed.

What stands between here and a deployed weave doing real work is §18.

Each open item's detail is its brief in `design/work/`, linked from its number.

## 1. A loom that gates (W1, four items)

| # | item | size | state | blocks |
|---|---|---|---|---|
| [1.1](../design/work/1.1-split-run-from-main.md) | split `run()` from `main()` so the binary is testable — `main` parses then calls `run`, nothing more. A test can call `run(Cli{...})` without a process | XXS | done | — |
| 1.2 | add `--table` (dev or ci) to `Cli`. `run()` passes it through. No table is wired yet; the flag exists and is testable | XXS | done | 1.1 |
| 1.3 | wire the table. `run()` calls `start_dev()` or `start_ci()` and serves the loom's manifest on the port. The assembly exists; this connects it | XS | done | 1.1, 1.2 |
| 1.4 | test: GET the manifest, assert it names the loom and its gate is not "none wired". One integration test | XS | done | 1.3 |

**1.1–1.4 are sequential.** 1.1 and 1.2 touch different functions in the same file and could be one commit if the worker is fast; they are separate boxes so a failure does not roll back both.

## 2. The gate replies (W2, eight items)

| # | item | size | state | blocks |
|---|---|---|---|---|
| 2.1 | `Records::submit` returns `Result<(), SubmitError>`. The trait changes; `Store`'s impl stays idempotent and always `Ok(())`. One caller in `http.rs` adjusts | XXS | done | 1.3 |
| [2.2](../design/work/2.2-submit-error.md) | `SubmitError` with two variants: `Gate { message: String }` and `Shape { field: String }`. It returns `status_code() -> StatusCode` (400 / 422) and `Display` | XXS | done | 2.1 |
| [2.3](../design/work/2.3-store-walks-table.md) | `Store::submit` walks the table. Before storing, the first matching row's guard runs; `Error` stores nothing and returns `SubmitError::Gate`. `Allowed` stores and returns `Ok`. If no row matches, a default guard errors with a descriptive message | XS | done | 2.2 |
| [2.4](../design/work/2.4-http-replies.md) | the HTTP handler reads `SubmitError` and replies with its status code and body: 400 for Shape, 422 for Gate. The body is JSON carrying the gate's message | XS | done | 2.3 |
| [2.5](../design/work/2.5-shape-validation.md) | shape validation: `submit()` rejects an envelope with an empty `id`, empty `envelope_type`, or `produced_at` of 0. Each is a `SubmitError::Shape` naming the field. The check: POST each → 400 with the field name | XS | done | 2.2 |
| 2.6 | test: POST a record the gate errors on → 422, body carries the message, nothing stored, poll returns empty | XS | done | 2.4 |
| 2.7 | test: POST a record that passes gets 201, then poll returns it. The submit/poll loop in one test | XS | done | 2.4 |
| 2.8 | `Records::submit` takes the table. Today the trait is table-blind; `Store` gets it at construction so the impl can walk. `router()` already takes a manifest; it now also takes the table | XS | done | 2.3 |

**Parallel:** 2.5 can run alongside 2.1–2.4 (same file, different function: shape is `submit()` body, gate is `Store::submit`). 2.6 and 2.7 run after 2.4. 2.5 and 2.6/2.7 touch the same test file and must not race.

## 3. The error vocabulary (E2, five items)

These run in parallel with §2 — different files, no overlap.

| # | item | size | state | blocks |
|---|---|---|---|---|
| [3.1](../design/work/3.1-failure-kind.md) | `FailureKind` enum — `Input`, `Upstream`, `Local`, `Construction` — in `crates/server/src/failure.rs`. Exported from `lib.rs` | XXS | done | — |
| [3.2](../design/work/3.2-action-enum.md) | `Action` enum — `Retry`, `AbortPass`, `Exit`, `Reply` — same file | XXS | done | — |
| [3.3](../design/work/3.3-default-policy.md) | `FailurePolicy` trait with `fn on(&mut self, kind: FailureKind, message: &str) -> Action`. `DefaultPolicy` implements it | XS | done | 3.1, 3.2 |
| [3.4](../design/work/3.4-error-types.md) | four error types, one per boundary: `InputError`, `UpstreamError`, `StoreError`, `EffectError`. Each has the variants the brief names and returns `kind() -> FailureKind` | XS | done | 3.1 |
| [3.5](../design/work/3.5-test-kinds-and-readme.md) | test each type's `kind()`, test `DefaultPolicy` per kind, cite `LOOM-failure-kinds`. `README.md` paragraph + spec id | XS | done | 3.3, 3.4 |

**Parallel:** 3.1–3.5 have zero overlap with 2.1–2.8. Two workers can run the two phases at once. 3.1 and 3.2 are different enums in the same new file and can be one commit.

## 4. Wires out (E3, five items)

Blocked by §3. Carries the correctness bug (`engine.rs` sets state then applies
effects — a failed effect leaves the record advanced).

| # | item | size | state | blocks |
|---|---|---|---|---|
| 4.1 | `EffectAdapter::apply` returns `Result<(), EffectError>`. The test adapter returns `Ok(())`; no behaviour change | XXS | done | 3.4 |
| 4.2 | `Upstream::poll` returns `Result<Vec<_>, UpstreamError>`. Test adapter returns `Ok(vec![])`; no behaviour change | XXS | done | 3.4 |
| 4.3 | `Records::poll` returns `Result<Vec<_>, StoreError>`. `Store` returns `Ok(...)`; a poisoned mutex now returns `Err(StoreError::Poisoned)` instead of an empty `Vec` | XS | done | 3.4, 2.1 |
| 4.4 | the ordering fix: `run_once` applies all effects, and only commits `new_state` when every one returns `Ok`. A failed effect → `AbortPass`, record unchanged. The old ordering is a test that now fails | XS | done | 4.1 |
| 4.5 | `DefaultPolicy` is wired into `run_once`: it receives each failure and returns the action. Today the loop hardcodes retry/abort; after this it asks the policy | XS | done | 4.4, 3.3 |

**Sequential within §4.** 4.1 and 4.2 are different traits in the same file — two commits or one.

## 5. Construction (E1, five items)

Blocked by §3 (uses `FailureKind::Construction`). The parked brief is
`design/work/loom-construction-validation.md`.

| # | item | size | state | blocks |
|---|---|---|---|---|
| [5.1](../design/work/5.1-construction-error.md) | `ConstructionError` — variants for empty table, empty `from`/`event`/`to`, dead rows, effect with no adapter. In `construct.rs` | XS | done | 3.4 |
| [5.2](../design/work/5.2-loom-new.md) | `Loom` struct — every field private. `LoomParts` holds the inputs. `Loom::new(parts) -> Result<Loom, Vec<ConstructionError>>`. Validates the table | XS | done | 5.1 |
| [5.3](../design/work/5.3-manifest-and-upstream-checks.md) | manifest checks: name, endpoint, upstreams. `register_upstreams` moves in from `main.rs`. The manifest stays an input; construction checks it against the table | XS | done | 5.2 |
| [5.4](../design/work/5.4-test-construction.md) | test: one per variant, plus a fixture with three faults asserting all are reported. Cite `LOOM-construct` | XS | done | 5.3 |
| [5.5](../design/work/5.5-main-calls-loom-new.md) | `main.rs` calls `Loom::new`. On `Err`, prints every reason to stderr and exits 1. On `Ok`, serves | XS | — | 5.4 |

## 6. Looms as crates (E5, four items)

Blocked by §5 (`Loom` must exist before it is the only thing allowed to
construct one).

| # | item | size | state | blocks |
|---|---|---|---|---|
| 6.1 | retired: a definition is a data file now (14.7), not a crate | XS | retired | — |
| 6.2 | retired with 6.1 | XS | retired | — |
| 6.3 | retired with 6.1 | XS | retired | — |
| 6.4 | retired with 6.1 | XS | retired | — |

**6.1 and 6.2 parallel.** 6.3 waits for both. 6.4 is the last item in this phase.

## 7. A loom that handles failure (E4, two items)

Blocked by §4 (the wires carry errors) and §6 (the looms are in their own
crates).

| # | item | size | state | blocks |
|---|---|---|---|---|
| 7.1 | retired: a failure is a record that arrives in its own entry state ([decision 0014](../design/decisions/0014-an-arrival-is-a-record.md)); there is nothing to override | XS | retired | — |
| 7.2 | retired with 7.1 | XXS | retired | — |

## 8. Durable store (W3, three items)

| # | item | size | state | blocks |
|---|---|---|---|---|
| 8.1 | `FileStore` — a `Records` impl that appends one envelope per line, replays on open. Behind `crates/server/src/store.rs` | XS | done | 4.3 |
| 8.2 | `--data-dir` flag in `main.rs`. `FileStore` opens there; default is an in-memory store so the quick start still works with no flag | XS | done | 8.1, 1.2 |
| 8.3 | integration test: start, post three, kill, start, poll → the three are there | XS | done | 8.2 |

## 9. Re-verify (W4, three items)

| # | item | size | state | blocks |
|---|---|---|---|---|
| 9.1 | retired: nothing is copied onto a held record any more ([decision 0014](../design/decisions/0014-an-arrival-is-a-record.md)); every arriving record walks its own way through the gate | S | retired | — |
| 9.2 | retired with 9.1 | XS | retired | — |
| 9.3 | retired with 9.1 | XS | retired | — |

## 10. Tests (C1–C4, six items)

Items 10.1–10.3 wait for §2 (the surface stops moving). 10.4 can run anytime
but is last for the same reason: it enforces a bar nothing today reaches.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 10.1 | retired: written against files that have since been rewritten; the workspace floor holds at 98% | XS | retired | — |
| 10.2 | retired with 10.1 | S | retired | — |
| [10.3](../design/work/10.3-tests-live-by-need.md) | refactor where tests live: behaviour to `crates/<crate>/tests/`, private-access internals to sibling files (`walk/tests.rs`). Zero assertion changes | S | — | 3.5 |
| 10.4 | `cargo xtask check` or a CI workflow — `./check` runs without a human. The lowest-cost form: a single `.github/workflows/check.yml` | XXS | done | — |
| [10.5](../design/work/10.5-per-file-floor.md) | per-file coverage floor in `./check` — every file ≥ 90% of lines, read from `cargo llvm-cov --json`. A file below it carries a reason in a comment and appears in an exemption list in this file | XS | — | 10.3 |
| [10.6](../design/work/10.6-diff-coverage.md) | diff coverage in `./check` — every line changed since the merge base is covered. Intersects `git diff --unified=0` with the JSON's per-line hit counts. Fails naming the uncovered lines the commit introduced | XS | — | 10.5 |

**10.5 and 10.6 are the gate that makes "every commit has tests" a property, not a hope.**

## 11. Ship (three items)

| # | item | size | state | blocks |
|---|---|---|---|---|
| [11.1](../design/work/11.1-docker-image.md) | loom inside a container: a Dockerfile that starts `loom --host`, built once and seen to reply to its manifest ([`design/hosts.md`](../design/hosts.md)) | XS | — | 1.3 |
| [11.2](../design/work/11.2-health-and-graceful-stop.md) | health endpoint `GET /health` → 200. The server replies while the socket is open. Graceful shutdown: on SIGTERM, stop accepting, finish in-flight requests, exit | S | — | 1.3 |
| 11.3 | CI workflow — a push to any branch runs `./check`. The lowest-cost form: `.github/workflows/check.yml` with `cargo llvm-cov` | XXS | done | — |

## 12. The loop serves (nine items)

A seam document, since removed, named these gaps; the plan had no boxes for them. Until 12.7 and
12.8 land, §4 fixes a loop that no running loom calls.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 12.1 | `--upstream` reaches the loom. `main.rs` parses it, prints it, and passes `None` | XS | done | — |
| 12.2 | retired by [decision 0003](../design/decisions/0003-a-loom-is-its-definition.md): the strategy goes (14.4) | XS | retired | — |
| 12.3 | retired with 12.2 | XS | retired | — |
| [12.4](../design/work/12.4-http-upstream.md) | `HttpUpstream` — an `Upstream` that finds a loom by its manifest and polls it. The logic is in `weave.rs` `poll_upstream` today, behind no trait | S | done | 4.2 |
| 12.5 | **decided:** records move in loop passes, not inside the request that delivers them. [Decision 0001](../design/decisions/0001-records-move-in-loop-passes.md) | L | done | — |
| 12.6 | an `EffectAdapter` that writes envelopes: `write_item` and `write_candidate` are named by the tables and implemented by nothing | S | done | 4.1 |
| 12.7 | the dev loom moves records in loop passes. `POST /records` gates and stores; a tick runs `run_once`; `drive_dev` goes | S | done | 14.10, 12.6 |
| 12.8 | the ci loom likewise, polling through `HttpUpstream`; `drive_ci` and `poll_upstream` go | S | done | 14.4, 12.4, 12.6 |
| 12.9 | a loom keeps its records in the store it is given, so `FileStore` makes a running loom durable | S | done | 8.1, 12.7, 12.8 |

**12.1 and 12.4 are independent** of each other and of §5. 12.6 needs only 4.1.
12.7 and 12.8 touch the same file and must not race.

## 13. A loom on a Worker, gating this repository (eight items)

The direction is settled: a loom runs on a Cloudflare Worker or similar. This
section ends when this repository's required status is a loom's reply, and
`.github/workflows/check.yml` is only how the tests get run.

| # | item | size | state | blocks |
|---|---|---|---|---|
| [13.1](../design/work/13.1-core-builds-for-wasm.md) | `loom-core` builds for `wasm32-unknown-unknown` (it does today), and `./check` proves it on every commit | XS | done | — |
| 13.2 | the engine builds for WebAssembly: `run_once`, `RecordSet`, the two traits, the error types and `FailurePolicy` move to a crate with no tokio, axum, clap or reqwest. `loom-server` re-exports them | S | done | 4.5 |
| 13.3 | **decided:** a loom on a Worker is one Durable Object. [Decision 0002](../design/decisions/0002-a-loom-on-a-worker-is-one-durable-object.md) | L | done | — |
| 13.4 | **decided:** what does the work is another loom. [Decision 0004](../design/decisions/0004-what-does-the-work-is-another-loom.md) | L | done | — |
| [13.5](../design/work/13.5-worker-host.md) | `crates/worker`: a loom's HTTP surface in a Durable Object, built with `workers-rs` | S | done | 13.2 |
| [13.6](../design/work/13.6-store-on-durable-object-sqlite.md) | a store over Durable Object SQLite | S | done | 13.5, 12.9 |
| 13.7 | the loop pass runs on the object's alarm; a POST sets it; an idle loom sets none | S | done | 13.5, 16.6 |
| [13.8](../design/work/13.8-first-deployed-loom.md) | the first deployed loom: post a work item to it, poll it, see it move | XS | — | 13.6, 13.7 |

## 14. A loom is its definition (twelve items)

Decisions 0003 and 0006. The measure: a new loom is one definition and no edit to the
engine. Item 14.8 has the test that proves it.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 14.1 | **decided:** a loom is its definition. [Decision 0003](../design/decisions/0003-a-loom-is-its-definition.md) | L | done | — |
| 14.2 | retired by [decision 0006](../design/decisions/0006-guards-move-records.md): the trigger was added, then removed by 14.4 | XS | retired | — |
| 14.3 | the spec: the loop tries edges and calls no `decide()`; `LOOM-entry`; a weave may have a cycle; the pin moves | XS | done | — |
| 14.4 | guards are handed the time; the trigger is removed; `run_once` takes the one transition whose guard passes; two open is an error, and row order decides nothing. `decide` is deleted and both tables reshaped | S | done | — |
| 14.10 | an effect is handed the record, the state it is entering and the time, so the lease is stamped on `claim` and an envelope is written inside the pass | S | done | 14.4 |
| [14.12](../design/work/14.12-ladder.md) | the ways out of a state are a ladder: first open wins, `Ambiguous` goes, a way out after an unconditioned one is refused at build ([decision 0008](../design/decisions/0008-ways-out-of-a-state-are-a-ladder.md)) | S | done | 12.8 |
| [14.11](../design/work/14.11-overlap-advice.md) | explore: advice at build time when two conditions in one state can both hold | S | — | 14.12 |
| [14.5](../design/work/14.5-loom-builder.md) | the builder: a definition is written by state, each way out `when`, `unless` or `otherwise` ([decision 0007](../design/decisions/0007-order-does-not-decide.md)), and yields the parts `Loom::new` validates. Manifest derived | S | done | 14.4 |
| [14.6](../design/work/14.6-guard-expressions.md) | guards and conditions are expression trees over blocks the engine ships (field, literal, now, compare, subset, prefix, `all`/`any`/`not`). `finish_guard` rewritten | S | done | 14.2 |
| [14.7](../design/work/14.7-definition-serialises.md) | a definition round-trips through JSON and is validated the same way read or built | S | done | 14.5, 14.6 |
| [14.8](../design/work/14.8-engine-serves-any-definition.md) | one generic start for any definition; `start_dev_at`, `start_ci_at` and `--table dev\|ci` go. A test serves a third loom with no engine edit | S | done | 12.7, 12.8, 14.5, 6.3 |
| [14.9](../design/work/14.9-definitions-in-the-store.md) | later: a loom reads its definition, one JSON document, from its own store; a change is a new version | S | — | 14.7, 12.9 |

**14.4 is the next step.** 14.5 follows it. 14.9 is
last by the owner's choice.

## 15. Looms that wait on looms (twelve items)

Decision 0004. Ends when a work item posted to a loom comes back as a candidate
naming a commit, first from one machine (15.9), then with that machine off
(15.11, once it is deployed).

| # | item | size | state | blocks |
|---|---|---|---|---|
| 15.1 | **decided:** what does the work is another loom. [Decision 0004](../design/decisions/0004-what-does-the-work-is-another-loom.md). Settles 13.4 | L | done | — |
| 15.2 | **decided:** a weave may have a cycle. [Decision 0005](../design/decisions/0005-a-weave-may-have-a-cycle.md) | L | done | — |
| 15.3 | an arriving record is placed in its entry state, chosen by upstream and type, and replaces the record held under the same identity | S | done | 14.4 |
| [15.4](../design/work/15.4-several-upstreams.md) | one cursor per upstream; identity is id plus `producedBy`; one upstream failing does not stop the rest | S | — | 15.3 |
| [15.5](../design/work/15.5-private-upstreams.md) | a type may be private: absent from the manifest and from the public surface | XS | — | 15.4, 14.5 |
| [15.6](../design/work/15.6-running-times-out.md) | `running --timeout--> lost`: a worker that dies mid-run no longer strands its work item | XXS | done | 14.2 |
| [15.7](../design/work/15.7-produce-on-entering-a-state.md) | `produces(type).on_entering(state)`; the dev loom produces a `lease` on entering `leased`. `WorkItem` gains repository, base, brief path | XS | done | 12.6, 14.5 |
| 15.8 | retired: the dev definition was rewritten by 17.2 and 17.3 | XS | retired | — |
| 15.9 | the first runner is the queue on one machine: it polls for a `lease` and posts a `work-result` | S | done | 15.8 |
| 15.10 | the runner as a private loom: consumes `lease`, produces `work-result`; effects named, not implemented | XS | done | 14.5, 15.5 |
| [15.11](../design/work/15.11-runner-on-cloudflare.md) | the runner on a Worker: a leaf's command runs in a container that exists only while it runs, with the internet off and the model key and repository token added outside it. Proven under `wrangler dev`; the deploy is the owner's | M | done | 15.10, 13.8 |
| 15.12 | retired: folded into 18.1 | S | retired | — |

15.9 is the first point the owner sees a
loom do work.

## 16. Time, and what keeps a loom alive (seven items)

Decisions 0011 and 0012. Ends when the binary is one small host among others,
with no tick and no lease in the engine. The Worker host is 13.5 to 13.8 and
sits on 16.6.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 16.1 | **decided:** a timeout is one more way out. [Decision 0011](../design/decisions/0011-a-timeout-is-one-more-way-out.md) | L | done | — |
| [16.2](../design/work/16.2-entered-at.md) | a pass stamps when each record entered its state; a condition can read how long it has been there | XS | done | 15.3 |
| [16.3](../design/work/16.3-after.md) | `.after(duration).go(state)` in the builder; the dev loom's lease is written with it and `stamp_lease` and `fence` go | S | done | 16.2 |
| [16.4](../design/work/16.4-waiting-advice.md) | building a loom lists, as advice, each waiting state with no time limit and each timeout nobody consumes | XS | — | 16.3, 14.11 |
| 16.5 | **decided:** a host calls two things. [Decision 0012](../design/decisions/0012-a-host-calls-two-things.md) | L | done | — |
| [16.6](../design/work/16.6-step.md) | the engine is one call, `step(arrivals, now)`, returning what was produced and the next wake time; no input or output inside, and a pure function for one record underneath ([decision 0013](../design/decisions/0013-a-host-calls-step.md)) | S | done | 16.3, 13.2 |
| [16.7](../design/work/16.7-binary-host.md) | the binary calls `step` on a POST, on an upstream poll and on a timer set from what `step` returns; the fixed tick and `--tick-ms` go | S | done | 16.6 |

## 17. An arrival is a record (four items)

[Decision 0014](../design/decisions/0014-an-arrival-is-a-record.md). Ends when
no record is ever copied onto another and a reply is an input.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 17.1 | **decided:** an arrival is a record, and may be the input to the one it names. [Decision 0014](../design/decisions/0014-an-arrival-is-a-record.md) | L | done | — |
| [17.2](../design/work/17.2-input.md) | an arrival is held as its own record and steps the one it names with itself as the input; a condition can ask what arrived; merging and the list of arrivals go; dev, ci and runner are rewritten | M | done | 16.6 |
| [17.3](../design/work/17.3-host-binds-entry-states.md) | the definition names its entry states and the host document binds each source and type to one; no default; an unbound record is refused | S | done | 17.2 |
| [17.4](../design/work/17.4-notify.md) | a host notifies each listed downstream that it has something new, and the downstream polls then; the regular poll becomes a slow fallback. A lost notification repairs itself | S | done | 17.3 |

## 18. Out in the open (eight items)

Ends when a work item posted to a deployed dev loom comes back as a merged
commit on a real repository, with the owner's machine off. That is the finish
line for this plan.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 18.1 | the ci loom, designed by the owner: its checks are run, by a leaf's command, on the candidate's commit. Replaces 15.12 | L | — | — |
| 18.2 | a loom checks who sent a record: a posted record, a polled one, a notification. Needs a decision first | L | — | — |
| 18.3 | a result that fails is tried again at once, not when the lease runs out | S | — | — |
| 18.4 | a Worker lets a container reach the hosts a build downloads from, named in the deployment | S | — | — |
| 18.5 | the Worker's JavaScript has tests, and `./check` runs them | S | — | — |
| 18.6 | the spec says what decisions 0012 (notification) and 0015 (a leaf is a command) say | XS | done | — |
| 18.7 | dev, ci and the runner deployed to Cloudflare, with 13.8. The owner's account | S | — | 18.1, 18.2 |
| 18.8 | a piece of work on a real repository, end to end, the owner's machine off | S | — | 18.7 |

## 19. A run declares its results (twelve items)

[Decision 0016](../design/decisions/0016-a-run-declares-its-results.md). Ends
when no definition names a result it did not declare.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 19.1 | **decided:** a run declares its results. [Decision 0016](../design/decisions/0016-a-run-declares-its-results.md) | L | done | — |
| 19.2 | `failed("effect")` as a condition, in the builder and in JSON | XS | done | — |
| 19.3 | `.run(effect, [results])` on a way out, in the builder and in JSON; `.effects([...])` goes | S | done | 19.2 |
| 19.4 | building refuses a loom that does not listen for a run's results or its failure, or that waits for an arrival nothing can cause | S | done | 19.3 |
| 19.5 | a command says which result it gives, and the arrival has that type, on both hosts; with one result it need not say | S | done | — |
| 19.6 | a leaf in a host document binds results to entry states only where a result has a way of its own; `done` and `failed` go | S | done | 19.5 |
| 19.7 | dev and runner written with `run`, and their example files | S | done | 19.4, 19.6 |
| 19.8 | the spec, README and glossary say it | XS | done | 19.7 |
| 19.9 | a command that prints nothing names its result by its exit status: 0 the first result in the list, 1 the second; any other is `failed` ([decision 0017](../design/decisions/0017-where-a-command-comes-from.md)) | S | done | 19.5 |
| 19.10 | an effect with no command named runs `leaves/<effect>` beside the definition, on both hosts; a loom with no upstreams starts with no host document | S | done | 19.6 |
| 19.11 | a run may carry its command, `.sh("...")`, in the builder and in JSON; the host document still stands over it | S | done | 19.3, 19.10 |
| 19.12 | a command is given the result that opened its way out, with the record | S | done | 19.5 |

## 20. What the review found (ten items)

The architecture review of 2026-12-09, read against the tree that day. Each
item has a brief in `design/work/`, and each brief lists its tasks, none
larger than S. Every finding, with the task that fixes it, is a row in
`quality/findings.md`; a session that finds another appends it there. Ends
when the code from before `step` is gone and no document says what the tree
does not hold.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 20.1 | the code from before `step` goes: `walk()`, the envelope gate in `http.rs`, `FileStore`, the failure policy, `check_wiring`, the table statics | M | done | 20.2, 20.6, 20.9, 20.10 |
| 20.2 | what both hosts are told is written once, in the engine: `Leaf`, `Leaves`, the host document, the default limit | M | done | — |
| 20.3 | a failure is returned, never defaulted: no `unwrap_or_default()` over an error that means something | S | done | — |
| 20.4 | each cause has its own error: a type not consumed says so, and a store that cannot write is not a gate error | S | done | — |
| 20.5 | a host listens on loopback unless it is told. Who may send a record is 18.2 | XS | done | — |
| 20.6 | a source file is the code: the twelve inline test modules move out | M | done | — |
| 20.7 | `AGENTS.md`, `README.md`, `roadmap/` and `design/seams/` say what the tree holds | S | done | — |
| 20.8 | the sentences the rename to "result" broke read again | XS | — | — |
| 20.9 | a rule is explained in one place, and no doc comment retells the design | S | — | — |
| 20.10 | smaller things in the Rust: a guard returns a `Result`, an arrival is read once, appending does not scan, named arguments, the JSON printer | M | — | — |

**20.8, 20.9 and 20.10 after decision 0018.** Read against §22 on
2026-12-09. Their briefs are not changed; this note says which of their
tasks still apply.

- **20.8.** Still to do: in 20.8.a, "replied to differently" and "docker
  replies" in `README.md`; in 20.8.c, the docs of `tests/stepped.rs`
  (`domains/dev.rs` is gone: 22.27), which are about a `work-result` record that is posted
  or polled, not about a command. Overtaken: the rest of 20.8.a (the two
  README sentences about a command's result, which 22.26 rewrites), all of
  20.8.b (the `ResultNotWaitedFor` message and the docs of runs go in
  22.23, the `Store::named` doc about an effect envelope in 22.22; the
  `walk.rs` sentence is already gone), the rest of 20.8.c (`command.rs`
  and the tests of commands are rewritten by 22.15, 22.19 and 22.21;
  `domains/runner.rs` is gone: 22.27) and all of 20.8.d (`Leaf::results` goes in 22.21). Run
  20.8 after 22.21, or only the tasks still to do before it.
- **20.9.** The rule stands: each requirement id is explained in one place.
  Its table loses `LOOM-failed` and `LOOM-result-input`, which 22.25
  removes, and gains the ids 22.2 adds. 20.9.b's row for `Held::ran` and
  20.9.c's `leaf_result` doc are overtaken: both go in 22.22 and 22.21.
  20.9.d and 20.9.e still apply, but most of what `Engine::step`'s doc and
  `Definition::parts`'s doc say is about results, which go; so 20.9 runs
  after 22.23. 20.9.f (the definition format's reference) still applies and
  still waits on the owner; it runs after 22.14, which changes the format.
- **20.10.** 20.10.a (a guard returns a `Result`) still applies and still
  waits on the owner. 20.10.b (an arrival is placed once) still applies;
  22.17 changes the same lines of `Engine::step`, so it runs after 22.17.
  20.10.c (appending does not scan) still applies. 20.10.d is overtaken in
  part: after 22.22 `envelope_of` is handed no input, so its `Origin` has
  `since`, `now` and `names` only. 20.10.e still applies, and 20.10.f still
  applies with a new list: 22.21 removes `Leaf::outcome` and the result
  path, and 22.15 and 22.16 add the code that runs a state's command.

## 21. What checking the decisions found (seven items)

From checking the decisions and the spec against the code on 2026-12-09.
Ends when no row is open.

| # | item | size | state | blocks |
|---|---|---|---|---|
| 21.1 | naming a record that another record produced names the producer, as decision 0014 point 5 says; today, when the producer itself names a record, it names that one | S | — | — |
| 21.2 | an effect run twice out of one state in the same millisecond gets one identity; give each stay its own | S | — | — |
| 21.3 | decide and write down: with no host document, a posted record enters the only entry state (decision 0014 says there is no default) | XS | — | — |
| 21.4 | decide and write down: `"poll": "off"` leaves a lost notification never made up for | XS | — | — |
| 21.5 | write down what is built and in no decision: a result is for the stay that ran its effect; a command is given its input; `/held`; two runs of one effect agree | XS | — | — |
| 21.6 | remove the failure-policy type nothing uses; check 5.5 is already done and mark it | XS | — | — |
| 21.7 | records saved before 2026-12-09 that wait on a result rely on their timeout; say so where a host is upgraded | XS | — | — |

**§21 after decision 0018.** 21.1, 21.4 and 21.6 still apply. 21.2 is
question 13 of 22.1 and is built in 22.7. 21.3 is overtaken by 22.17: a
record sent to no name goes to the start. 21.5 is overtaken in part: "a
result is for the stay that ran its effect", "a command is given its input"
and "two runs of one effect agree" go with results; `/held` still needs
writing down. 21.7 is overtaken by 22.24. 18.3 (a result that fails is
tried again at once) is overtaken: after §22 a command that fails takes its
state's `.failed` way out at once.

## 22. One start, three verbs (twenty-seven items)

[Decision 0018](../design/decisions/0018-one-start-three-verbs.md). Ends
when a loom is records in and records out; a state has at most one command,
run with `run`, `take` or `query`; the ways out after it are `.passed` and
`.failed`; the engine knows one state apart from the rest, the start, and
side channels; and nothing of decision 0016's results is left in the tree.

**How it is ordered.** 22.1 is the owner's: the decision leaves things
open, and a builder must not guess them. Every later item says which of
22.1's questions it waits on. Items 22.2 to 22.6 wait on none, and are
built first. They add the new model beside the old one, and so the engine
grows there, once. They are spelled in no public word: their tests build a
loom's parts by hand. Items 22.7 to 22.20 wait on answers. From 22.21 on,
each item only removes, and the engine is smaller after each. `./check`
passes after every item: the old way out's `run` keeps working until
nothing uses it (22.19, 22.20), and only then goes, from the hosts down to
the core (22.21, 22.22, 22.23).

In the table, `blocks` names the items an item waits for, and `waits on`
the questions of 22.1.

| # | item | size | state | blocks | waits on |
|---|---|---|---|---|---|
| [22.1](../design/work/22.1-the-owner-decides.md) | **the owner decides** the questions below; the answers are written as decision 0019, and each brief that waits on one is brought up to date | L | — | — | — |
| [22.2](../design/work/22.2-the-spec-says-what-0018-settles.md) | `specs/loom.md` says what the decision settles in no one's spelling: three verbs, one command for each state, passed and failed by exit status, a crash or a timeout is a non-zero exit, `take` replaces on exit 0 only, what `query` brings back lasts for one decision | XS | done | — | — |
| [22.3](../design/work/22.3-a-way-out-after-a-command.md) | core: a way out may be one that opens only when a command passed, or only when it failed; `way_out` is handed how a command ended | S | done | — | — |
| [22.4](../design/work/22.4-a-state-carries-one-command.md) | engine: the parts a loom is built from give a state at most one command, with its verb and its line; building refuses a second command on a state, and a passed or failed way out in a state with no command | S | done | 22.3 | — |
| [22.5](../design/work/22.5-entering-a-state-starts-its-command.md) | engine: a record that enters a state with a command, by a move or by being placed, makes `step` return the command for the host to start | S | done | 22.4 | — |
| [22.6](../design/work/22.6-step-is-told-how-a-command-ended.md) | engine: `step` is told how each command it started ended, for the stay that started it; `run` leaves the record as it was; one reading of an exit for both hosts, a crash or a timeout a non-zero exit | S | done | 22.5 | — |
| [22.7](../design/work/22.7-which-stay-an-exit-is-for.md) | engine: each stay has its own identity, so an exit counts only for the stay that started its command | XS | — | 22.6 | Q13 |
| [22.8](../design/work/22.8-take-replaces-on-exit-zero.md) | engine: `take` replaces the record with what its command printed, on exit 0 only | S | — | 22.6 | Q9 |
| [22.9](../design/work/22.9-what-query-brings-back.md) | engine: what `query` brings back lasts for one decision: the ways out of that state may test it, then it is gone | S | — | 22.6 | Q7, Q10 |
| [22.10](../design/work/22.10-a-condition-beside-passed-or-failed.md) | core and engine: a passed or failed way out may also have a condition, and they are a ladder among themselves | XS | — | 22.4 | Q7 |
| [22.11](../design/work/22.11-a-record-with-nowhere-to-go-is-gone.md) | engine and stores: when a command ends a way that has no way out written, the record is gone | M | — | 22.6, 22.10 | Q7, Q11, Q12 |
| [22.12](../design/work/22.12-what-a-command-state-may-have.md) | engine: building refuses what a state with a command cannot mean | XS | — | 22.13 | Q8 |
| [22.13](../design/work/22.13-the-builder-writes-the-verbs.md) | the Rust builder writes the three verbs, `.passed` and `.failed` | S | — | 22.4, 22.10 | Q6, Q7 |
| [22.14](../design/work/22.14-the-json-form-writes-the-verbs.md) | the JSON form of a definition writes them, read and written the same as the builder | S | — | 22.13 | Q6, Q7 |
| [22.15](../design/work/22.15-the-native-host-runs-a-states-command.md) | the native host runs a state's command and tells `step` how it ended | S | — | 22.6 | Q4, Q5, Q8, Q14, Q18 |
| [22.16](../design/work/22.16-the-worker-runs-a-states-command.md) | the Worker runs a state's command in a container and tells `step` how it ended | S | — | 22.6, 22.15 | Q4, Q5, Q8, Q14, Q17, Q18 |
| [22.17](../design/work/22.17-the-engine-knows-only-the-start.md) | engine: the engine knows one state apart from the rest, the start; side channels are the other states a record may be sent to | M | — | 22.14 | Q1, Q3, Q16 |
| [22.18](../design/work/22.18-a-sender-names-a-side-channel.md) | both hosts: a sender names a side channel when it sends a record | S | — | 22.17 | Q2, Q3 |
| [22.19](../design/work/22.19-the-built-in-definitions.md) | the example definitions dev, ci and runner, files in `examples/`, are written with the start and the verbs | S | — | 22.8, 22.11, 22.15, 22.16, 22.18 | Q1, Q3, Q4, Q6, Q9 |
| [22.20](../design/work/22.20-the-intake-example.md) | `examples/intake` is written with the start, a side channel and the verbs | S | — | 22.9, 22.11, 22.15, 22.18 | Q1, Q2, Q3, Q4, Q6, Q7, Q10 |
| [22.21](../design/work/22.21-the-hosts-read-no-result.md) | both hosts: the path that carries a command's result into a loom goes, and the host makes no `<effect>-failed` | S | — | 22.19, 22.20 | — |
| [22.22](../design/work/22.22-step-holds-no-result.md) | engine: a result is no longer a record, kept or not, bound or not: a leaf as a source, `Held::ran`, an envelope's `input`, and effect envelopes produced and kept go | S | — | 22.21 | — |
| [22.23](../design/work/22.23-a-way-out-runs-nothing.md) | core and builder: a way out runs nothing: `run(effect, [results])`, its build refusals, `failed("effect")` and more than one command started by one move go | S | — | 22.22 | — |
| [22.24](../design/work/22.24-records-from-before.md) | what a host does with records a loom saved before §22 | XS | — | 22.22 | Q15 |
| [22.25](../design/work/22.25-the-spec-says-the-rest.md) | `specs/loom.md`: the ids the answers settle are written, and the ids of results are removed | S | — | 22.23, 22.24 | all |
| [22.26](../design/work/22.26-the-docs-say-what-was-built.md) | `README.md`, `design/glossary.md`, `design/seams/core.md`, `design/hosts.md`, `guides/` and `AGENTS.md` say what was built | S | — | 22.25 | all |
| 22.27 | dev, ci and runner are examples, not built in: no host knows a definition by name. `crates/server/src/domains/` and the Worker's bundled definitions go; a loom is started from a definition file, or a Worker is handed one as data (owner, 2026-12-09) | S | done, #105 | — | — |

### 22.1 — The owner decides

Each question has numbered choices and a recommended default. The
recommendation is the planner's, not the owner's: no item builds it until
the owner says. The answers are written as decision 0019 (22.1's brief).
Decision 0018 itself leaves joining several commands in one state with
and/or open, by the owner's word; it is not built here, and nothing below
asks it.

**Q1. How is the start written, and how is a side channel marked?** The
builder and the JSON form both need it. Today a definition lists its entry
states (`.entry("queued")`, `"entries": [...]`), and the host binds each
record type to one.

1. A word of its own for each. The start is `.start("queued")` and
   `"start": "queued"`; each side channel is `.side_channel("ruling")` and
   `"side_channels": ["ruling"]`. The owner names the words.
2. Keep the list of entry states: the first one written is the start, and
   the rest are side channels.
3. A state called `start` is the start; a side channel is marked on its
   own state, as `.state("ruling").accepts()`.

Recommended: 1. Choice 2 makes the order of a list mean something, which
decisions 0007 and 0008 avoid; choice 3 makes a state's name mean
something, which `LOOM-timeout` forbids.

**Q2. How does a sender name a side channel when it sends a record?**

1. A path of its own: `POST /records` is the start, and `POST
   /channels/{name}` is the side channel `name`. The envelope is not
   changed.
2. A key in the envelope, as `"channel": "ruling"`, read only on a post.
3. A query string: `POST /records?channel=ruling`.

Recommended: 1. With 2, what a sender writes inside the envelope would
choose where it goes; with 3, one path means two things. In every choice, a
name that is not a side channel of the loom is refused, and nothing is held
for it.

**Q3. Does a host document still bind a record type to an entry state
(decision 0014), now that a sender may name the state?** A polled record has
no sender to name a side channel: an upstream only serves what it produced.

1. Yes, for posted and polled records, as today, but only to the start or
   a side channel.
2. Not for posted records: one goes where its sender names, or to the start.
   Yes for polled ones: the host document still says, for each upstream,
   which record type goes to the start and which to a side channel.
3. No binding at all: every posted record goes where its sender names, and
   every polled record goes to the start. A definition tells records apart
   with ways out that test what arrived.

Recommended: 2. It keeps today's `upstreams` and drops `posted`, so the
built-in dev loom still puts an `admission` in its own state. With 3, dev's
start would hold work items and admissions side by side.

**Q4. What is a command handed on its standard input?** Today it is the
effect envelope, with the record as `.record` and the arrival that opened
the way out as `.input` (19.12).

1. The plain record: its fields, as JSON, as the loom holds it, its `state`
   field included. Nothing else.
2. The plain record, and the record's identity and state in environment
   variables.
3. The envelope, as today, with no `.input`.

And: **4b.** is the arrival that moved the record into the state still
handed to its command? 1. No: 19.12 is undone. 2. Yes, beside the record.

Recommended: 1, and 4b 1. A command that needs the record's identity reads
it from a field the record has, as the built-in lease's `id`. With 4b 1,
a command that reads `.input` today (intake's `revise` and `remember`)
reads instead what an earlier `take` put in the record, or the record that
arrived runs the command itself, in a state of its own.

**Q5. Does a verb name its command directly, as in `.run("./check")`, or
an effect that is looked up as decision 0017 says?** Decision 0018 writes
`.run("./check")`, and also says that where a command is found stands
(0017, points 1, 2 and 4).

1. The string is a shell command line, run with `sh -c`. The host document
   and the `leaves` folder are not looked in.
2. The string names an effect, and its command is found in the host
   document, then in `leaves/<name>`. A definition carries no command line.
3. Both: the string is looked up as a name, in the host document and then
   as `leaves/<string>`; when neither has it, it is run as a shell command
   line.

And: **5b.** where is a command's time limit written, and **5c.** does the
`--run <name>=<command>` flag stay? Today both are keyed by the effect's
name, and the limit is 30 minutes when none is written.

Recommended: 3, with the host document's `leaves` and `--run` keyed by the
verb's string, and the limit written there, 30 minutes when it is not.
Choice 3 keeps all three places of 0017 and lets `.run("./check")` work
with no host document.

**Q6. How are the three verbs, `.passed` and `.failed` spelled?**

In the builder: 1. as decision 0018 writes them: `.run("…")`,
`.take("…")`, `.query("…")`, `.passed()`, `.failed()`; 2. other words,
which the owner names.

In the JSON form:

1. A state with a command is an object:
   `"checking": { "run": "./check", "ways": [{ "passed": true, "go":
   "landing" }, { "failed": true, "go": "queued" }] }`. A state with no
   command stays a list.
2. Every state stays a list, and the command is its first entry:
   `"checking": [{ "run": "./check" }, { "passed": true, "go": "landing" },
   { "failed": true, "go": "queued" }]`.
3. As 2, and `passed` and `failed` are written as conditions:
   `{ "when": "passed", "go": "landing" }`.

Recommended: builder 1; JSON 2. It keeps every state a list, as today, and
reads in the order the builder writes. Today's expression key `"failed":
"<effect>"` goes in 22.23, so `"failed": true` means one thing.

**Q7. What may a way out after a command test, and how is it written?**
Decision 0018's table says the ways out after `take` may test the new record,
and after `query` the JSON that came back.

- **7a.** May `.passed` or `.failed` also carry a condition, as
  `.passed().when(field("ready")).go("landing")`? 1. Yes: the passed ways
  out are a ladder among themselves, and so are the failed ones. 2. No:
  each is written once, with no condition, and a test is a state of its own
  after it.
- **7b.** How does a condition read what `query` brought back? 1. With the
  blocks that read the input, `input("x")`. 2. With a block of its own,
  which the owner names, as `{"returned": "x"}`.
- **7c.** When a command ended and no way out written for that ending is
  open (each has a condition, and none holds), what happens? 1. The record
  is gone, as for a way out not written. 2. The record stays in its state,
  with its command ended, until another way out moves it.

Recommended: 7a 1, 7b 2, 7c 1. With 7b 1, "input" would have two meanings,
which the glossary does not allow. With 7c 2, a record could wait in a state
whose command will not run again.

**Q8. What else may a state with a command have?**

- **8a.** Decision 0011 stands, so a timeout (`.after`) is allowed. May it
  also have a way out that waits for an arrival (`when(arrived(…))`), or
  one that is open at once (no condition, `otherwise`, a `when` on the
  record's own fields)? 1. Arrivals yes; a way out that may be open at once
  is refused at build, because the command's exit would count for nothing.
  2. Anything; a way out open at once takes the record away before its
  command ends.
- **8b.** A command still running when its record leaves the state, by a
  timeout or an arrival: 1. runs to its end, and its exit counts for
  nothing; 2. the host stops it.

Recommended: 8a 1, 8b 1. 8b 1 needs nothing new from the engine.

**Q9. What does `take` read?**

- **9a.** 1. What the command printed is the whole record: it replaces the
  record's fields. The loom sets the `state` field itself, and the record
  keeps its identity and its record type. 2. What it printed is laid over the
  record: fields it names replace those fields, and the rest stay.
- **9b.** A command that exits 0 and prints nothing a record can be read
  from (nothing, not JSON, or not a record of the loom's type): 1. counts as
  a failed exit, and the record is as it was; 2. counts as passed, and the
  record is as it was.

Recommended: 9a 1, as the decision says "replaced"; 9b 1, as a command that
did not do what `take` says has not passed.

**Q10. What does `query` read?**

- **10a.** On exit 0 the command prints: 1. one JSON object; 2. any JSON
  value.
- **10b.** A command that exits 0 and prints nothing readable: 1. counts as
  a failed exit; 2. counts as passed, with nothing to test.
- **10c.** On a non-zero exit, is what it printed read? 1. No; 2. yes, when
  it can be.

Recommended: 10a 1, 10b 1, 10c 1.

**Q11. When a record is gone, is anything kept of it?**

1. Its identity is kept, and nothing else: the same identity sent again
   changes nothing (`LOOM-arrival`). The host writes one line to its log.
2. Nothing is kept: the same identity sent again is a new record.

Recommended: 1. With 2, a record sent twice, as a sender that retries does,
is held again after it was gone.

**Q12. Which records are gone?** Decision 0018 point 10 says it of a state
with a command.

1. Only a record whose command ended a way that has no way out written.
   A record in a state with no command and no way out (as dev's `done`)
   is held there, as today.
2. Also a record that enters a state with no way out at all.

Recommended: 1, which is what point 10 says. 2 would empty `/held` of every
finished record.

**Q13. Which stay does an exit count for?** Today a stay is named by the
record's identity and the time it entered the state, so two stays begun in
the same millisecond share a name (21.2).

1. As today: identity and time of entry.
2. A count kept on the record, one more at each move: identity and count.

Recommended: 2. It settles 21.2.

**Q14. What of a command still running when its host stops?**

1. As today: it is not run again when the host starts, and the state's
   timeout is the record's way out.
2. The host runs it again when it starts, for each record held in a state
   with a command that has not ended.
3. The host counts it as a failed exit when it starts.

Recommended: 1. It needs nothing new; the README says to write `.after` on
a state with a command. 2 needs the engine to list the records waiting on a
command.

**Q15. What of the records a loom saved before §22?** Records waiting on a
result, `ran` and `input` on held records, and effect envelopes among what
was produced. Nothing is deployed.

1. Say so: the note for an upgrade says to remove the old store (a
   journal file, a Worker's storage) first. No code reads an old store.
2. A host reads an old store and drops what the new tree has no place for.
   A record in a state the new definition does not have stays there.
3. A host refuses to open an old store, and says why.

Recommended: 1. With 2, an effect envelope that was kept would be served
at `GET /records/{effect}` after 22.22, so the host would need to find and
drop them.

**Q16. Does `consumes` still say what a loom takes?** The decision does
not say.

1. It stands: a record of a type the definition does not consume is
   refused, at the start and at a side channel alike.
2. A side channel takes any type.

Recommended: 1.

**Q17. On a Worker, does the container's way back to the loom's object
stand?** The decision removes "the path that carries results into a loom
apart from posted records". A container must still tell its host how its
command ended.

1. It stands, as the host's own path: it carries how a command ended, and
   never a record.
2. It goes, and the owner says what replaces it.

Recommended: 1.

**Q18. What happens to what a command prints that its verb does not read,
and to its standard error?** What a command hands back is not stored. Today
the end of stderr is the `failure_reason` of `<effect>-failed`, which
`/held` can show.

1. The host writes the end of stderr to its own log, with the record's
   identity and state, and drops what `run` printed. Nothing is kept.
2. The end of stderr is kept on the record for its next stay.

Recommended: 1. 2 stores what point 3 says is not stored.

### What lands where

Decision 0018's "What this removes" and "What stands", and each new thing,
land in exactly one item.

| from decision 0018 | item |
|---|---|
| the three verbs, carried on a state | 22.4 |
| `run` | 22.6 |
| `take`, and that it replaces on exit 0 only | 22.8 |
| `query`, and that what it brings back lasts for one decision | 22.9 |
| one command for each state | 22.4 |
| `.passed` and `.failed` | 22.3 |
| a crash or a timeout is a non-zero exit | 22.6 |
| a record with no way out written is gone | 22.11 |
| the engine knows only the start | 22.17 |
| side channels | 22.17 (in the engine), 22.18 (the sender) |
| removes: the list of results on a run, and its build refusals | 22.23 |
| removes: `failed("effect")` and the `<effect>-failed` record type | 22.23 (the condition and the name), after 22.21 stops the hosts making it |
| removes: a result as a record, kept or not kept, bound or unbound | 22.22 |
| removes: the path that carries results into a loom apart from posted records | 22.21 |
| removes: more than one command started by one move | 22.23 |
| stands: a posted record may name a held record and is its input | kept by 22.22, which removes only what results added |
| stands: where a command is found (0017, points 1, 2 and 4) | 22.15, 22.16, as Q5 says |
| stands: a state's own timeout | 22.12 |
| stands: an exit counts only for the stay that started it | 22.6, and 22.7 for the stay's identity |
| the definition's JSON form, beside the Rust builder | 22.13, 22.14 |
| both hosts | 22.15, 22.16, 22.18 |
| the example definitions in `examples/` | 22.19, 22.20 |
| `specs/loom.md` | 22.2, 22.25 |
| README, glossary, `design/seams/` | 22.26 |
| records saved before the change | 22.24 |

## Dependency graph

```
1.1 → 1.2 → 1.3 → 1.4
                    ↓
2.1 → 2.2 → 2.3 → 2.4 → 2.6 → 2.7
  ↓                   ↑       ↑
2.5 ──────────────────┘       │
2.8 ──────────────────────────┘

3.1 → 3.2 → 3.3 → 3.5
  ↓       ↓
3.4 ──────┘

        ┌─ 4.1 → 4.4 → 4.5
3.5 → 4.3
        └─ 4.2

        4.5 → 5.1 → 5.2 → 5.3 → 5.4 → 5.5
                                          ↓
                    ┌─ 6.1 ─┐
              5.5 →          → 6.3 → 6.4
                    └─ 6.2 ─┘

6.1 → 7.1 → 7.2

4.3 → 8.1 → 8.2 → 8.3

4.2 → 9.1 → 9.2 → 9.3

2.7 → 10.1 → 10.2 → 10.3 → 10.5 → 10.6
                               ↑
1.3 → 11.1, 11.2              10.4 (anytime)

12.1 (anytime)    4.2 → 12.4
4.1 → 12.6 → 12.7, 12.8 → 12.9          14.4 → 12.7, 12.8
13.1 (anytime)    4.5 → 13.2 → 13.5 → 13.6, 13.7 → 13.8

14.4 → 14.5 → 14.7 → 14.9      14.5, 12.8, 6.3 → 14.8

14.4 → 15.3 → 15.8 → 15.9           15.6 → 15.8
12.4 → 15.4 → 15.5 → 15.10 → 15.11  12.6 → 15.7 → 15.8
12.8, 15.3 → 15.12

20.1 → 20.2, 20.6, 20.9, 20.10      20.3, 20.4, 20.5, 20.7, 20.8 (anytime)

22.1 (the owner) ─ answers ─→ 22.7 to 22.20, 22.24 to 22.26
22.2 (anytime)
22.3 → 22.4 → 22.5 → 22.6 → 22.7, 22.8, 22.9, 22.15 → 22.16
22.4 → 22.10 → 22.11        22.6 → 22.11
22.4, 22.10 → 22.13 → 22.12        22.13 → 22.14 → 22.17 → 22.18
22.8, 22.11, 22.15, 22.16, 22.18 → 22.19
22.9, 22.11, 22.15, 22.18 → 22.20
22.19, 22.20 → 22.21 → 22.22 → 22.23 → 22.25 → 22.26
22.22 → 22.24 → 22.25
22.23 → 20.9          22.17 → 20.10.b          22.21 → 20.8
```

**Parallel lanes.** §2 and §3 share no files: two workers can run them at once.
§6.1 and §6.2 are independent crates. 11.1, 11.2, and 10.4 have no deps on
anything but 1.3 and can run anytime after it. In §22, 22.2 to 22.6 wait
on no answer and can be built while the owner decides; 22.2 shares no file
with 22.3 to 22.6.

## Not here

Multi-tenancy, metrics, tracing, retry backoff, a database adapter, a plugin
ABI. (Checking who sent a record was here; it is 18.2 now, because a deployed
loom needs it.) Each is real; none is on the path from "gates nothing" to "gates
what it is given, and remembers, and a commit cannot land untested". Adding one
means a line here saying which box it unblocks.

## Retired

`a-working-loom.md`, `construction-and-errors.md`, `coverage.md` — their boxes
are here now, cut smaller and ordered. The design briefs
(`design/work/loom-four-kinds.md`, `design/work/loom-construction-validation.md`)
stay as the detail a worker reads.
