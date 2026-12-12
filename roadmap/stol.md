# stol — the one plan

2026-12-12: this file was `roadmap/loom.md` until item 23.26,
`roadmap/sto.md` until item 23.27 and `roadmap/stoe.md` until item
23.28, and the program that runs is a **stol**, as the project is: `stol`
is the ASCII shorthand of Stölzl (decision 0043). Sections 1 to 22 and the
rows of items already built are as written, in the words of their day:
"loom", "loomcode", "definition", "host document", "sto", "Stoe" and
"stoe" there are not rewritten. "Where we are" was rewritten on 2026-12-11 in today's words, and again
that night for the first release candidate.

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

As of 2026-12-11, late, read against `main` at `1de258b`. Rewritten that
day in today's words; what it said before is in the history of this file.

A **stol** reads one **weave**, holds records and moves them as the weave
says. A weave is one file of weavecode, `"weavecode": 0.1` at its top: a
`start`, and under `state` each state with at most one command (`run`,
`take` or `query`) and its ways out under `move` (`completed`, `failed`,
`when`, `after`, `otherwise`), tried in the order written. A record is any
JSON object, posted to `POST /records`; a post may name the state it is
placed in. A **threading** says how one weave is deployed on one host:
its port, its journal, its commands, its token, its adapters, its image.
No stol polls or notifies another: decision 0019 took that away (22.36,
22.37).

The host is written once, in `stol-host` (decision 0035): the laptop's
`stol` binary runs it (28.5) and so does the Worker, one Durable Object
(28.4). On Fly.io the laptop host runs inside the weave's image (23.22).
Each record keeps its log; six events go to adapters, a file or
ClickHouse, and a weave may name fields of the record they carry (31.1);
one token guards every request but `GET /health`. The binary
also says what a weave does: `stol check`, `stol graph`, `stol lsp`,
`stol dash` (section 24). `scripts/deploy` deploys a weave's directory to
Fly.io or Cloudflare (23.18).

**Nothing is deployed.** Every proof is on a laptop: `./check`, Docker,
`wrangler dev`. `scripts/deploy` has made dry runs only. 13.8, the first
deployed stol, is open.

Sections 26 to 28 are done but 28.10, which waits for after the first
release (decision 0038); sections 30 and 31 are done. Open now: section
29 (a leaf that is a request, the health weave, a deploy that checks
itself; none of it built, left for the design loop to build, decision
0040), 28.10, 24.10 and 24.11 (the VS Code extension), 22.35, 22.25 and
22.26, and the older rows below that no commit settles.

**The first release candidate**, `v0.1.0-rc.1`, is next (decision 0040;
the name is the writer's proposal): the owner, 2026-12-11, "ok. after
that it's release candidate time". It is a tag and notes, to deploy from
and to find what must be brought back into `main`; the deploys come
after the tag. Its notes are `design/releases/v0.1.0-rc.1.md`, its steps
`design/release.md`.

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

**§18 after decision 0019.** One line each.

- **18.1** still applies in part: what checks a piece of work is now a
  state's `run` command in `dev` (R14), and the owner designs that command,
  not a ci loom.
- **18.2** still applies, as the host's: who sent a record is checked
  before `step`, and `step` is not told (22.31); with polling and
  notifying gone (22.36, 22.37), only a posted record is left to check.
- **18.3** is overtaken: a command that fails takes its state's `failed`
  way out at once.
- **18.4** still applies.
- **18.5** still applies.
- **18.6** is done.
- **18.7** still applies, for the examples that stay (R14): `dev`, not
  three looms.
- **18.8** still applies; the finish line is a piece of work posted to a
  deployed `dev` loom coming back as a merged commit.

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

**20.8, 20.9 and 20.10 after decision 0019.** Read against the redone §22
on 2026-12-09. Their briefs are not changed. One line each on what still
applies; the note after 0018, below it, is kept for its detail, and where
the two differ this one stands.

- **20.8.** Only 20.8.a's two README sentences ("replied to differently",
  "docker replies") still apply, and may land with 22.26; the docs of
  `tests/stepped.rs` it names go in 22.30, with the posted record that
  names another.
- **20.9.** The rule stands, and it runs after 22.35, which moves the files
  it edits; its table loses `LOOM-failed`, `LOOM-result-input`,
  `LOOM-input` and the loom-to-loom ids (22.25), and 20.9.f still waits on
  the owner. The syntax, Q1, is decided (decision 0020).
- **20.10.** 20.10.a still applies and waits on the owner; 20.10.b is
  overtaken by 22.30 and 22.34, which rewrite those lines; 20.10.c goes
  with 22.38 (nothing produced is kept); 20.10.d goes with 22.32
  (`envelope_of` goes); 20.10.e still applies, after 22.14; 20.10.f still
  applies, with the list as it stands after 22.38.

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
| 21.7 | records saved before 2026-12-09 that wait on a result rely on their timeout; say so where a host is upgraded | XS | overtaken by 22.24 | — |

**§21 after decision 0018.** 21.1, 21.4 and 21.6 still apply. 21.2 is
question 13 of 22.1 and is built in 22.7. 21.3 is overtaken by 22.17: a
record sent to no name goes to the start. 21.5 is overtaken in part: "a
result is for the stay that ran its effect", "a command is given its input"
and "two runs of one effect agree" go with results; `/held` still needs
writing down. 21.7 is overtaken by 22.24. 18.3 (a result that fails is
tried again at once) is overtaken: after §22 a command that fails takes its
state's `.failed` way out at once.

**§21 after decision 0019.** One line each; where this and the note above
differ, this one stands.

- **21.1** is gone: no record names another (0019 point 2; 22.30).
- **21.2** is overtaken by 0019 point 4: a command is known by a number
  (22.7).
- **21.3** is overtaken: a record sent to no side channel goes to the start
  (22.17).
- **21.4** goes with notifying a downstream (22.36).
- **21.5** still applies for `/held` only, which R13 reads and 22.25 writes
  down; the rest went with results.
- **21.6** still applies.
- **21.7** is overtaken by 22.24.

## 22. Loomcode (thirty-eight items)

[Decision 0018](../design/decisions/0018-one-start-three-verbs.md) and
[decision 0019](../design/decisions/0019-loomcode.md). Ends when:

- the language is loomcode's four parts and nothing else: `define`,
  `start`; `state`, `go`, `when`, `otherwise`, `after`; `run`, `take`,
  `query`, `passed`, `failed`; a field, a value, a comparison, `all`,
  `any`, `not`; it is written as JSON, the one form a host reads, and the
  Rust calls tests use mirror it exactly, as a part outside the engine;
- a record stands alone: it moves only by its own table and its own
  commands, and no record names another or is its input;
- a state has at most one command, run with `run`, `take` or `query`, and
  known by a number the loom hands out; the ways out after it are `passed`
  and `failed`;
- the engine assumes only a record's `state` and reads nothing from an
  envelope;
- nothing is produced, and the hosts' serving of produced records, polling
  of an upstream and notifying of a downstream are gone;
- the engine's lines are counted against the owner's aim of near 500, and
  the language, the build checks, serving and the host document are
  internal modules apart from it;
- the repository's own rules say what follows from loom being a program,
  not a library, as far as the owner agrees (22.39);
- nothing of decision 0016's results is left in the tree.

**Redone on 2026-12-09 against decision 0019.** This section was first
written for decision 0018 alone. Items 22.2 to 22.6 and 22.27 were built
then. They stay done, with their numbers. Two things they built are changed
by 0019, in 22.7: a command's stay is named by the record's ID and the time
it entered its state, and `Started` and `Ended` carry the record's ID. A
command is known by a number instead (0019, point 4). Every other item is
rewritten, dropped or new:

- **Dropped: 22.12** (what a state with a command may have). It asked
  whether a way out beside a command may wait for an arrival. Decision 0019
  removes arrivals that name a record, so one rule is left: only `after`
  stands beside a command's `passed` and `failed`. 22.10 builds it, with the
  other build checks on a state with a command. Its brief is deleted.
- **Replaced: 22.1's eighteen questions.** Decision 0019 and the owner's
  word of 2026-12-09 settle most of them or take away what they were about.
  22.1 below says which, asks three, and lists what the plan reads without
  asking.
- **Rewritten for 0019:** 22.7, 22.13 (the Rust calls are for tests now,
  and mirror the JSON form; they get the new words after the JSON form
  has them), 22.17, 22.18, 22.19, 22.20, 22.22, 22.24.
- **Brought up to date:** 22.8 to 22.11, 22.14 to 22.16, 22.21, 22.23,
  22.25, 22.26.
- **Redone against decision 0020** (the syntax, 2026-12-09): 22.9, 22.13,
  22.14, 22.17 and 22.18 no longer wait on the owner. 22.18 is "a sender
  names a state": nothing is declared. New: 22.40, the JSON form's shape,
  built before 22.14.
- **New:** 22.39 (what "internal" means for the repository's own rules,
  a proposal for the owner); 22.28 (the spec says what 0019 settles); 22.29 to 22.34 (what
  0019 removes); 22.35 (the engine is measured, and the parts around it are
  split from it); 22.36 to 22.38 (the loom-to-loom parts go, now that
  `produce` is gone).

**How it is ordered.** In four stretches. The table lists the items in the
order they are built.

1. **The owner** (22.1). An item that waits on one of 22.1's questions says
   which in `waits on`, and is not built before the owner decides it.
2. **The new model beside the old** (22.28, then 22.7 to 22.18). The engine
   grows here, once: a command's number, `take`, `query`, a record that is
   gone. Then the JSON form's shape (22.40), its verbs and its `start`, the
   Rust calls for tests mirroring it, a sender naming a state, and both
   hosts running a state's command. The old way out's `run` keeps
   working beside it.
3. **The examples** (22.19, 22.20) are written in loomcode, or go, so
   nothing in the tree uses a word or a part that is about to be removed.
4. **Removal, from the outside in** (22.21 to 22.34). Each item only
   removes, from the JSON form and the Rust calls together: the hosts' path
   for results, then what the engine keeps for
   results, then the loom-to-loom parts, then each thing 0019 removes. The
   engine crate is smaller after each, and never larger. Then the stores
   saved before (22.24), the count and the split (22.35), the spec (22.25)
   and the docs (22.26).

`./check` passes after every item: a word, a field or a route is removed
only when nothing in the tree uses it.

In the table, `blocks` names the items an item waits for, and `waits on`
the questions of 22.1.

The test `looms_result_input_is_for_the_stay_that_ran_it_on_both_hosts`
in `crates/worker/tests/native.rs` failed once on CI on 2026-12-09 by its
timing, and passed when run again. It tests the result path this section
removes; 22.21 deletes it.

| # | item | size | state | blocks | waits on |
|---|---|---|---|---|---|
| [22.1](../design/work/22.1-the-owner-decides.md) | **the owner decides** the three questions below; the decisions are written as a decision, and each brief that waits on one is brought up to date. Q1 and Q2 are decided (decision 0020); Q3 is open | L | in part | — | — |
| [22.2](../design/work/22.2-the-spec-says-what-0018-settles.md) | `specs/stol.md` says what decision 0018 settles in no one's spelling | XS | done | — | — |
| [22.3](../design/work/22.3-a-way-out-after-a-command.md) | core: a way out may open only when a command passed, or only when it failed; `way_out_after` is handed how a command ended | S | done | — | — |
| [22.4](../design/work/22.4-a-state-carries-one-command.md) | engine: a state has at most one command, with its verb and its line; building refuses a second, and a passed or failed way out in a state with none | S | done | 22.3 | — |
| [22.5](../design/work/22.5-entering-a-state-starts-its-command.md) | engine: a record that enters a state with a command, by a move or by being placed, makes `step` return the command for the host to start | S | done | 22.4 | — |
| [22.6](../design/work/22.6-step-is-told-how-a-command-ended.md) | engine: `step` is told how each command it started ended; `run` leaves the record as it was; one reading of an exit for both hosts | S | done | 22.5 | — |
| 22.27 | dev, ci and runner are examples, not built in: no host knows a definition by name (owner, 2026-12-09) | S | done, #105 | — | — |
| [22.28](../design/work/22.28-the-spec-says-what-0019-settles.md) | `specs/stol.md` says what decision 0019 settles in no one's spelling: a record stands alone, the engine assumes only `state`, a command is known by a number the loom hands out, nothing is produced | XS | done | — | — |
| [22.7](../design/work/22.7-a-command-is-known-by-a-number.md) | engine: a command is known by a number the loom hands out. `Started` and `Ended` carry the number and no record ID; the stay named by a record's ID and entry time goes; the store finds a record by its command's number | S | done, #116 | 22.6 | — |
| [22.10](../design/work/22.10-what-stands-beside-a-command.md) | engine: a condition may follow `passed` or `failed`, and the passed ways out are a ladder, as are the failed ones; only `after` stands beside them; building refuses the rest | S | done, #120 | 22.4 | — |
| [22.8](../design/work/22.8-take-replaces-on-exit-zero.md) | engine: `take` replaces the record with what its command printed, on exit 0 only | S | done, #121 | 22.7 | — |
| [22.9](../design/work/22.9-what-query-brings-back.md) | core and engine: what `query` brings back lasts for one decision: the ways out after it may read it, written `{ "query": … }`, then it is gone | S | done, #126 | 22.7, 22.10 | — |
| [22.11](../design/work/22.11-a-record-with-nowhere-to-go-is-gone.md) | engine and stores: when a command ends a way with no way out written, or none open, the record is gone; nothing of it is kept, and the host writes one line | S | done, #124 | 22.7, 22.10 | — |
| [22.40](../design/work/22.40-the-json-form-has-its-shape.md) | the JSON form has the shape decision 0020 gives it: states under `state`, each one object with its ways out under `move`; a comparison takes a field's name, then a value; the definition has no name, and the host names the loom | M | done, #123 | — | — |
| [22.14](../design/work/22.14-the-json-form-writes-the-verbs.md) | the JSON form writes `run`, `take` and `query` as a key of the state, a string or a list, and `passed` and `failed` as entries in `move`, each holding the state it goes to (decision 0021) | S | done, #125 | 22.10, 22.40 | — |
| [22.17](../design/work/22.17-the-start.md) | `start`, at the top of the JSON form, names the start; `"entries"` goes; a record bound to no state is placed at the start | M | done, #128 | 22.14 | — |
| [22.13](../design/work/22.13-the-rust-calls-mirror-the-json-form.md) | the Rust calls tests use get `start`, `run`, `take`, `query`, `passed` and `failed`, written to mirror the JSON form exactly; `.entry` goes | S | done, #131 | 22.14, 22.17 | — |
| [22.15](../design/work/22.15-the-native-host-runs-a-states-command.md) | the native host runs a state's command, hands it the record on standard input, and tells `step` how command N ended | S | done, #122 | 22.7 | — |
| [22.16](../design/work/22.16-the-worker-runs-a-states-command.md) | the Worker does the same in a container | S | done, #129 | 22.14, 22.15 | — |
| [22.18](../design/work/22.18-a-sender-names-a-state.md) | engine and both hosts: a sender names the state a record is placed in, `POST /records?state=<state>`; nothing is declared, and a state the loom does not have is refused | S | done, #130 | 22.17 | — |
| [22.19](../design/work/22.19-the-examples.md) | `dev` is written as one loom with a `take` and a `run`; `runner` and `ci` go, with the tests that stood up three looms (R14) | S | done, #134 | 22.8, 22.11, 22.14, 22.16, 22.17 | — |
| [22.20](../design/work/22.20-the-intake-example.md) | `examples/intake` is written with `query`, `take` and a side channel | S | done, #133 | 22.9, 22.11, 22.14, 22.15, 22.18 | — |
| [22.21](../design/work/22.21-the-hosts-read-no-result.md) | both hosts: the path that carries a command's result into a loom goes, and the host makes no `<effect>-failed` | S | done, #136 | 22.19, 22.20 | — |
| [22.22](../design/work/22.22-step-holds-no-result.md) | engine: a result is no longer a record, kept or not, bound or not: a leaf as a source, `Held::ran`, an envelope's `input`, and effect envelopes produced go | S | done, #137 | 22.21 | — |
| [22.23](../design/work/22.23-a-way-out-runs-nothing.md) | core, the JSON form and the Rust calls: a way out runs nothing: `run(effect, [results])`, `sh`, its build refusals, `failed("effect")` and more than one command started by one move go | S | done, #138 | 22.22 | — |
| [22.36](../design/work/22.36-no-downstream-is-notified.md) | both hosts and serving: no downstream is notified: `POST /notify`, the notifier, `notify` in the host document, `news` go | S | done, #139 | 22.23 | — |
| [22.37](../design/work/22.37-no-upstream-is-polled.md) | both hosts, serving and engine: no upstream is polled: the pollers, cursors, `upstreams` and `poll` in the host document, `--poll-ms`, `Source::Upstream` and the upstream bindings go | S | done, #140 | 22.36 | — |
| [22.29](../design/work/22.29-no-condition-reads-another-record.md) | core and language: no condition reads another record: `arrived(...)` and `input(...)` go, and a guard is handed no input | S | done, #141 | 22.37 | — |
| [22.30](../design/work/22.30-no-record-moves-because-another-arrived.md) | engine and stores: no record moves because another arrived: `Store::named`, a held record's `names`, carrying it on in `dependsOn`, and stepping a named record go | S | done, #143 | 22.29 | — |
| [22.31](../design/work/22.31-no-record-types.md) | engine, language and hosts: no record types, and `step` is not told who sent a record: `consumes`, `Source`, `Binding`, the engine's reading of an envelope's `type`, the host document's `posted`, and `/held/{type}` go; `step` is handed the state a record is placed in | M | done, #144 | 22.30 | — |
| [22.32](../design/work/22.32-a-loom-produces-nothing.md) | engine and language: a loom produces nothing: `produces`, `carrying`, `set` and `entered_at_plus` go, with what makes an envelope from a record and `Stepped.produced` | S | done, #145 | 22.31 | — |
| [22.38](../design/work/22.38-nothing-produced-is-kept-or-served.md) | stores, serving and hosts: nothing produced is kept or served: `Store::append`, each store's list of what was produced, `GET /records/{type}` and `Served::produced_of` go | S | done, #146 | 22.32 | — |
| [22.33](../design/work/22.33-the-language-is-its-four-parts.md) | core and language: `gate`, `unless`, `subset`, `prefixed`, `now`, `since_entered` and a way out's `named` go; `after` is read without `since_entered`; one test names every word of the language, and the JSON form and the Rust calls have no other | S | done, #148 | 22.38 | — |
| [22.34](../design/work/22.34-the-engine-reads-no-envelope.md) | engine, stores and hosts: the engine holds a record, not an envelope; the store hands out the ID; the host keeps the envelope IDs it has handed on, and drops a record sent twice (R16) | M | done, #149, #150 | 22.33 | — |
| [22.24](../design/work/22.24-records-from-before.md) | a store saved before §22 is not read: the README says to remove it before upgrading | XS | done, #151 | 22.34 | — |
| [22.35](../design/work/22.35-the-engine-is-measured-and-split.md) | the language, the build checks, serving and the host document are split from the engine as internal modules, as Q3 says. The count and the size test are dropped (the owner, 2026-12-10) | M | — | 22.24 | Q3 |
| [22.39](../design/work/22.39-what-internal-means-for-the-rules.md) | what follows from the Rust being internal for the repository's own rules (`AGENTS.md`, the workspace lints): the owner kept `missing_docs` and relaxed the other three rules as proposed | S | done, #152 | — | — |
| [22.25](../design/work/22.25-the-spec-says-the-rest.md) | `specs/stol.md`: the ids the decisions settle are written as built, and the ids of results, inputs, record types and the loom-to-loom parts are removed | S | — | 22.39 | — |
| [22.26](../design/work/22.26-the-docs-say-what-was-built.md) | `README.md`, `design/glossary.md`, `design/seams/`, `design/hosts.md`, `guides/` and `AGENTS.md` say what was built | S | — | 22.25 | — |

### 22.1 — The owner decides

Decision 0018 left eighteen questions open here. Decision 0019, and the
owner's word of 2026-12-09 beside it, settle most of them or take away what
they were about. Each is listed below once, with where it went. Three
questions are left. After them, under "Read as", is what the plan reads
without asking, because only one reading is sensible. The owner may object
to any line of it; an objection becomes a question.

The owner's word of 2026-12-09, beside decision 0019 and written into it
the same day (pull request 107): `produce` is gone,
not set aside; the loom hands out a command's number and reads it back, and
the definition never names it and the host only passes it on; a command is
handed the record on its standard input; `start` is written `start`; and
the syntax as a whole is one question, settled in conversation. Then:
loomcode is written as JSON ("json is what we'll use"), and it is the only
form a host reads; the Rust calls stay for tests ("i think we can keep the
rust calls for tests"), written to mirror the JSON form exactly. They are a
part outside the engine, and do not count toward its lines. Then: loom is
a program that reads JSON. What it offers outside itself is three things:
the JSON definition, HTTP for records, and commands that are handed a
record and exit with a status. The Rust beneath is internal, not offered as
a library, with nothing promised outside this repository; both hosts are
inside that line.

#### The eighteen questions of 0018, after 0019

| old | what it asked | now |
|---|---|---|
| Q1 | how the start and side channels are written | settled: `start` marks the start (0019 point 5, and the owner's word). A side channel has no word in the definition; how it is declared outside is Q2 below. Where `start` sits in JSON is part of the syntax, Q1 below |
| Q2 | how a sender names a side channel | still open: Q2 below |
| Q3 | whether the host document binds a record type to an entry state | gone: 0019 point 5 and "What this removes": there are no record types |
| Q4 | what a command is handed on standard input | settled by the owner's word: the record. 4b (the arrival handed with it) is gone: 0019 point 2 |
| Q5 | whether a verb names a command or an effect looked up | settled by 0019 "What stands" (0017 points 1, 2 and 4); 5b and 5c read as R8 |
| Q6 | how the verbs are spelled | loomcode is written as JSON, and the Rust calls for tests mirror it (the owner); the JSON spelling is the syntax, Q1 below |
| Q7 | what a way out after a command may test | 7a read as R1; 7b (how a condition reads what `query` brought back) is part of the syntax, Q1 below; 7c read as R2 |
| Q8 | what else a state with a command may have | 8a read as R3; 8b read as R4 |
| Q9 | what `take` reads | 9a settled by 0018 point 4 ("replaced"); 9b read as R5 |
| Q10 | what `query` reads | read as R6 |
| Q11 | whether anything is kept of a record that is gone | read as R7 and R16 |
| Q12 | which records are gone | settled by 0018 point 10; with R2, read as R7 |
| Q13 | which stay an exit counts for | settled by 0019 point 4 and the owner's word: a command is known by a number the loom hands out |
| Q14 | a command still running when its host stops | read as R9 |
| Q15 | records a loom saved before §22 | read as R12 |
| Q16 | whether `consumes` still says what a loom takes | gone: 0019 point 5 removes `consumes` |
| Q17 | the Worker's way back from a container | read as R10 |
| Q18 | what is done with standard error and with what a verb does not read | settled by 0018 point 3, nothing a command hands back is stored: R11 |

#### The questions still open

Each has numbered choices. The first is the plan's recommendation, not the
owner's: no item builds it until the owner says.

**Q1. What is the syntax?** Decided in decision 0020, points 1 to 7, 9
and 10. The owner took none of the choices below as written: a state is
one object, its ways out are under `move`, and `define` is dropped. What
follows is the question as it was asked. Loomcode is written as JSON. The question is
how each word is spelled in JSON, and how a condition reads what `query`
brought back. The Rust calls for tests mirror whatever it is. The owner
settles it in conversation. 22.9, 22.13, 22.14 and 22.17 wait on it.

1. As the plan sketches it, so the owner has something to strike out. A
   definition is an object: the loom's name under `define`, and its states
   under `states`. A state is a list, in this order: `{ "start": true }`
   on the start, then its command, then each way out:

   ```json
   "checking": [
     { "start": true },
     { "run": "./check" },
     { "passed": true, "go": "landing" },
     { "failed": true, "go": "queued" },
     { "after": "30m", "go": "queued" }
   ]
   ```

   A way out after `passed` or `failed` may also hold `when` or
   `otherwise`. In the ways out after a `query`, a field is a field of what
   came back, not of the record, so no word is added. Recommended: each
   entry is one word, and a state with no command reads as it does today.
2. The owner writes it, in whole or in part, and the plan takes it as
   written.

**Q2. How is a side channel declared from outside, and how does a sender
name it?** Decided in decision 0020, point 8: nothing is declared, and a
sender names any state with `POST /records?state=<state>`. None of the
choices below was taken. What follows is the question as it was asked.
22.18 waited on it.

1. The host document lists the states that take records from outside,
   `"channels": ["ruling"]`, and the binary takes `--channel <state>` for
   each. A sender posts to `POST /channels/{state}`; a post to
   `POST /records` goes to the start. A name not listed is refused, and
   nothing is held. Recommended: the owner said a side channel "just names
   a state", and a path of its own leaves the envelope as it is.
2. As 1, but the sender names the state inside the envelope, under a key
   of its own, on `POST /records`.
3. As 1, but each channel has a name of its own, which the host document
   maps to a state: `"channels": { "<name>": "<state>" }`.

**Q3. How are the engine and the parts around it split?** The engine is
`step`, the record, the store and the reading of ways out, with the types
they need: about 1,000 lines of code on 2026-12-09, counted without blank
lines or comments. The language, the build checks, serving and the host
document are about 2,600 more, in the same two crates. The owner's aim is
near 500 for the engine. The Rust is internal (the owner, above): the split
is of internal modules, and no part makes a promise outside this
repository. 22.35 waits on it.

1. One module for the engine, with the parts around it as modules beside
   it: the language (the JSON form, the fields, and the Rust calls for
   tests), the build checks, serving, and the host document. The engine
   module shows the parts only what they use, and a test counts the engine
   module's lines. A crate's edge is kept only where the build needs one:
   the code the Worker builds for WebAssembly, and the binary.
   Recommended: the owner, "500ish for engine, core quite a bit more. core
   is additive"; the engine is one place to read and to count, and nothing
   is offered outside the repository, so a crate's edge buys nothing more.
2. Two internal crates: the engine in one, the parts around it in the
   other. The edge between them is enforced by the build, but neither is
   offered outside the repository.
3. The files stay where they are, and a test counts the engine's files by
   name.

#### Read as

What the plan reads without asking. Each line names the item that builds
it.

- **R1.** After `passed` or `failed`, a `when` or `otherwise` may come
  before `go`. The passed ways out are tried in the order written and the
  first open one is taken (decision 0008), and so are the failed ones.
  Without it, the ways out after `take` and `query` could test nothing
  (decision 0018 point 4). It is written as decision 0020 says, point 4:
  `when` beside `passed` or `failed`. 22.10, 22.13, 22.14.
- **R2.** When a command ended and none of the ways out written for that
  ending is open, the record is gone, as when none is written (decision
  0018 point 10). 22.11.
- **R3.** Beside a command's `passed` and `failed`, a state may have
  `after` (decision 0011) and nothing else. A way out that does not follow
  `passed` or `failed` and is not `after` is refused when the loom is
  built: it could take the record away before the command ends. 22.10.
- **R4.** A command still running when its record leaves the state, by
  `after`, runs to its end. How it ended counts for nothing: its number is
  no longer the record's. 22.7, 22.15, 22.16.
- **R5.** `take`: what the command printed is the whole record, and the
  loom sets its `state`. Exit 0 with nothing that reads as a JSON object
  counts as failed, and the record is as it was: the command did not do
  what `take` says. 22.8.
- **R6.** `query`: on exit 0 the command prints one JSON object. Exit 0
  with nothing that reads as one counts as failed. On a non-zero exit
  nothing it printed is read. 22.9.
- **R7.** Only a record whose command ended a way with no way out written,
  or none open (R2), is gone. A record in a state with no command and no
  way out is held there. Nothing of a record that is gone is kept by the
  engine or the store; the host writes one line to its log, with the state
  the record left. 22.11.
- **R8.** Where a command is found stands (0017 points 1, 2 and 4): the
  line is looked up as a name in the host document's `leaves`, then as the
  file `leaves/<line>` beside the definition, and is otherwise run as a
  command line with `sh -c`. Its time limit is the host document's leaf's
  `limit` for that name, 30 minutes when none is written. `--run
  <name>=<command>` stays, keyed by the line. 22.15, 22.16.
- **R9.** A command still running when its host stops is not run again
  when the host starts. The state's `after` is the record's way out, and a
  state with a command should write one. 22.15.
- **R10.** On a Worker, the container's way back to the loom's object
  stands as the host's own path. It carries a command's number and how it
  ended, never a record. 22.16.
- **R11.** What a command prints that its verb does not read is dropped.
  The end of its standard error is written to the host's log with the
  command's number. Nothing of either is kept (0018 point 3). 22.15, 22.16.
- **R12.** A store saved before §22 is not read. The note for an upgrade
  says to remove the journal file, or the Worker's storage, first. Nothing
  is deployed. 22.24.
- **R13.** A sender still posts an envelope, the wire form. The host hands
  the engine the envelope's `record` and nothing else. A post no longer
  needs a `type`. `GET /held` serves every record the loom holds, each as
  it stands, with its ID; `GET /held/{type}` goes with record types. The
  manifest keeps `name`, `id` and `endpoint`, the name from where the loom
  is started (decision 0020, point 9; 22.40); `consumes` goes in 22.31,
  `produces` in 22.32, `gate` in 22.33. 22.31, 22.34.
- **R14.** Of the examples, `dev` is rewritten as one loom that takes a
  piece of work through two states with commands: a `take` that does the
  work and a `run` that checks it. `runner` and `ci` go: each would be one
  of those states, and they were looms of their own only so that one could
  wait for another's record, which 0019 removes. `intake` is rewritten with
  `query`, `take` and a side channel, and shows the rest of the language.
  22.19, 22.20.
- **R15.** With `produce` gone, a loom has nothing to serve to another,
  poll from another, or notify another of. Those parts go once the
  examples no longer use them (22.36, 22.37, 22.38).
- **R16.** A record sent twice is dropped by the host (0019 point 3 leaves
  it to the store or the host). The host keeps the envelope ID of each
  record it handed to `step`, a record that is gone included, and drops a
  second one before `step`. The store hands out the ID the record is held
  under. A sender that tries again, as any sender over HTTP may, does not
  make two records. 22.34.
- **R17.** Gone: decision 0020, point 8. No side channel is declared, so
  nothing is read as one. A state a host document binds a record type to
  stays bound until 22.31.

### What lands where

Each word of decision 0019's table, each line of its "What this removes",
and each line of decision 0018's that is not built, lands in exactly one
item.

| from the decisions | item |
|---|---|
| 0019 contact: `define` | gone: decision 0020, point 9. 22.40 takes the name out of the definition |
| 0019 contact: `start` | 22.17 |
| 0019 movement: `state`, `go`, `when`, `otherwise`, `after`; 0020: `move` | 22.40 writes `state` and `move`; 22.33 keeps each, and the test names each. `when` after `passed` or `failed` is built in 22.10 |
| 0019 commands: `run`, `take`, `query`, `passed`, `failed` | 22.14, in the JSON form; 22.13 mirrors them in the Rust calls |
| 0019 fields, as 0020 writes them: `field`, the six comparisons, `all`, `any`, `not` | 22.40 writes a comparison name then value; 22.9 adds `{ "query": … }`; 22.33 keeps each, and the test names each |
| 0019 point 3: the engine assumes `state` only, reads no envelope, and the ID is the store's; a record sent twice | 22.34 |
| 0019 point 4: a command is known by a number, in place of the stay | 22.7 |
| 0020 point 8, in place of 0019 point 5: a sender may name any state | 22.18 |
| 0020 points 1 to 7: how each word is written | 22.40 (the shape), 22.14 (the commands), 22.17 (`start`), 22.9 (`query` read), 22.13 (the Rust calls) |
| 0019 point 5: `produces` gone, with `carrying`, `set`, `entered_at_plus` | 22.32 |
| removes: serving produced records, polling an upstream, notifying a downstream | 22.38, 22.37, 22.36 |
| 0019 point 8: a condition may read what `query` brought back | 22.9 |
| 0019 point 8: `take` is the only thing that writes a record | 22.8 |
| 0019 point 9, and removes: the built-in definitions | 22.27, done; the examples themselves, 22.19 and 22.20 |
| removes: `arrived(...)`, and a condition reading the input's fields | 22.29 |
| removes: a held record's note of the record it names, and carrying it on | 22.30 |
| removes: `Store::named`, and stepping a held record because another arrived | 22.30 |
| removes: who sent a record, as something `step` is told | 22.31 |
| removes: record types: `consumes`, the envelope's `type` as the engine reads it, a host binding a type to an entry state | 22.31 |
| removes: `gate`, `unless`, `subset`, `prefixed`, `now`, `since_entered` | 22.33 |
| 0018: `take` replaces on exit 0 only | 22.8 |
| 0018: what `query` brings back lasts for one decision | 22.9 |
| 0018: a record with no way out written is gone | 22.11 |
| 0018 removes: the path that carries results into a loom | 22.21 |
| 0018 removes: a result as a record, kept or not, bound or not | 22.22 |
| 0018 removes: the list of results on a run, its build refusals, `failed("effect")`, more than one command started by one move | 22.23 |
| no word of loomcode: `"entries"` | 22.17 |
| no word of loomcode: `.entry`, which 22.17 makes set the start until `.start()` replaces it | 22.13 |
| no word of loomcode: `sh` | 22.23 |
| no word of loomcode: a way out's `named` | 22.33 |
| the JSON form, the one form a host reads | 22.14, and 22.17 for `start` |
| the Rust calls for tests, mirroring the JSON form | 22.13 |
| both hosts | 22.15, 22.16, 22.18 |
| the examples | 22.19, 22.20 |
| `specs/stol.md` | 22.2 (done), 22.28, 22.25 |
| README, glossary, seams, `design/hosts.md`, guides, `AGENTS.md` | 22.26 |
| the engine measured, and the parts around it split | 22.35 |
| the Rust is internal: what the repository's own rules relax | 22.39 |
| stores saved before the change | 22.24 |

### The loom-to-loom parts

`produce` is gone (the owner, 2026-12-09), so the hosts' serving of
produced records, polling of an upstream and notifying of a downstream have
nothing to carry. They go in 22.36, 22.37 and 22.38, after the examples no
longer use them (22.19, 22.20). This is what they are. Lines are lines of
code, counted on 2026-12-09 without blank lines or comments.

| part | what it is | where | lines | goes in |
|---|---|---|---|---|
| notifying a downstream | `POST /notify` with `{"from": …}`, sent after a step that produced something, and read by polling that upstream at once | engine `serve.rs` (`notification`, `notified`, `news`, `NOTIFY_PATH`, `NOTIFIED`); native `http.rs` (the route), `weave.rs` (`notified`, `spawn_notifier`); Worker `upstream.rs` (`notify`, `Notifications`), `host.rs` (`notifications`), `object.rs` (`notify`) | about 100 | 22.36 |
| polling an upstream | asking each upstream named in the host document for what it produced since a cursor, and placing what comes back | native `upstream.rs` (all of it), `weave.rs` (`Polled`, `poll_and_step`, `spawn_poller`); Worker `upstream.rs` (`poll`, `fetch_records`, `get`, `Polling`, `Polled`), `host.rs` (`polls`, `alarm`, `moved`), `store.rs` (`cursor`, `set_cursor`), `object.rs` (`WorkerFetch`); engine `serve.rs` (`Poll`), `construct.rs` (`bound_upstreams`, `register_upstreams`) | about 400 | 22.37 |
| keeping produced records | `Store::append` and each store's list of what was produced | engine `store.rs` (`append`, `MemoryStore`'s); native `journal.rs` (the `Produced` line); Worker `store.rs` (`append`, the `produced` table) | about 75 | 22.38 |
| serving produced records | `GET /records/{type}?since=`: what a loom produced after a time, which a downstream polls | engine `serve.rs` (`polled`, `Reply::polled`, `Served::produced_of`, `RECORDS_PATH`); native `http.rs` (the route, its query, its handler), `weave.rs` (`Records::poll`); Worker `http.rs` (`read_since`, the route), `store.rs` (`produced_of`) | about 80 | 22.38 |

About 650 lines of code in all, about 300 of them in the engine crate.
Their own tests are `crates/server/tests/upstream.rs`, `notify.rs` and
`produced.rs`, about 800 lines, and they go with them. The tests that stand
up `dev`, `ci` and `runner` as three looms (`weave-e2e.rs`, `ci-e2e.rs`,
`runner-e2e.rs`, and the weave in the Worker's `native.rs`) go earlier, in
22.19, with those examples.

## 23. Before the first deploy (twenty-eight items)

Decisions 0022 to 0025, and 0029 for where a weave's tools live and where stol runs. The owner, 2026-12-10: "we are close to deploy",
and "make issues - all xs or s. parallelize as much as possible". The
names in the code stay as they are until 23.15 to 23.17, which run last
and alone, so that the items before them can be built side by side. Decision 0030
retired "draft"; 23.23 renames what still says it, and what still says
"loom" for the project, in five parts that run one after another, alone.
Decision 0033 retired "loom" for the program that runs; 23.26 says "sto"
in the documents and in the names 23.23 kept. Decision 0041 made the
program, the binary and the project one word, "stoe"; 23.27 says it
everywhere. Decision 0043 made that word `stol`, the ASCII shorthand of
Stölzl, for every name in the code too; 23.28 says it.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [23.1](../design/work/23.1-events-on-the-laptop.md) | The laptop host says each event to its adapters | S | done, #167, #172 | — | — |
| [23.2](../design/work/23.2-one-token.md) | One shared token guards every request | S | done, #166 | — | — |
| [23.3](../design/work/23.3-health.md) | A loom says it is running and what it is | XS | done, #168 | 23.2 | — |
| [23.4](../design/work/23.4-a-draft-may-say-its-version.md) | A draft may say `"weavecode": 1` | XS | done, #161 | — | — |
| [23.5](../design/work/23.5-since-beside-the-record.md) | Since when a record has been in its state is kept beside it | S | done, #162 | — | — |
| [23.6](../design/work/23.6-state-beside-the-record.md) | A record's state is kept beside it | S | done, #170, #176 | 23.5 | — |
| [23.7](../design/work/23.7-the-log.md) | A record keeps its log | S | done, #177, #184 | 23.6 | — |
| [23.8](../design/work/23.8-a-missing-command.md) | A loom refuses to start when a command is missing | XS | done, #165 | — | — |
| [23.9](../design/work/23.9-an-unknown-word-in-a-threading.md) | An unknown word in a threading is refused | XS | done, #171 | 23.8 | — |
| [23.10](../design/work/23.10-one-write.md) | The laptop host saves a record and its post's ID in one write | XS | done, #163 | — | — |
| [23.11](../design/work/23.11-adapters.md) | Two adapters: a file, and ClickHouse | S | done, #164 | — | — |
| [23.12](../design/work/23.12-the-issues-draft.md) | A draft that holds issues | XS | done, #160, #178 | — | — |
| [23.13](../design/work/23.13-the-worker-is-run.md) | The Worker is run on a laptop with the issues draft | S | done, #183 | 23.12 | — |
| [23.14](../design/work/23.14-the-worker-says-events.md) | The Worker says each event to its addresses | S | done, #175 | 23.1 | — |
| [23.15](../design/work/23.15-the-sweep-of-weavecode.md) | `completed`, and `"weavecode": 1` required | S | done, #222 | 23.1 to 23.14 | — |
| [23.16](../design/work/23.16-the-sweep-of-names.md) | The binary is `sto`, the crates `stoe-*` | S | done, #223 | 23.15 | — |
| [23.17](../design/work/23.17-the-sweep-of-words.md) | The documents say the words of decision 0022 | S | done, #224 | 23.16 | — |
| [23.18](../design/work/23.18-deploy.md) | One script deploys, to Cloudflare or Fly.io (decision 0029). A Fly.io app's name is read from `FLY_APP`, not written (decision 0031). The button is in a weave's own repository (decision 0027) | S | done, #239 | 23.13, 23.16 | — |
| 23.19 | A post's body is the record; its ID is the `Idempotency-Key` header (decision 0027) | S | done, #174 | — | — |
| [23.20](../design/work/23.20-one-script-sets-up-a-machine.md) | One script sets up a machine, and each container installs what runs in it | S | done, #218 | — | — |
| [23.21](../design/work/23.21-a-laptop-runs-a-command-in-the-weaves-image.md) | On a laptop, the loom runs a state's command in the weave's image when the threading says so (decision 0029) | S | done, #210 | — | — |
| [23.22](../design/work/23.22-stoe-runs-on-fly.md) | Stoe runs on Fly.io: one image, a `fly.toml`, a volume, the token, the health check; proven by running that image locally the way Fly.io would (decision 0029) | S | done, #221 | — | — |
| [23.23](../design/work/23.23-the-last-sweep.md) | The last sweep: every name that still says draft, definition, host document, or loom for the project (decision 0030; the owner, 2026-12-11: "sweep for all renames"). Built as the five parts below | M | done, #227, #231, #232, #234, #236 | 23.17 | — |
| [23.23a](../design/work/23.23a-what-a-weaves-author-writes.md) | A threading names its weave with `weave`, the flag is `--weave`, the codes `not-a-weave` and `no-weave`, `/health` and `check --json` say `weave`, CUE `#Weave`, `examples/weaves/`; the old key and flag are read errors | S | done, #227 | 23.17 | — |
| [23.23b](../design/work/23.23b-the-rust-says-weave-and-threading.md) | The Rust says `Weave`, `Threading`, `WeaveId`, `stoe_server::loom`, and `weave` for every `draft` and `definition` | S | done, #231 | 23.23a | — |
| [23.23c](../design/work/23.23c-the-requirement-ids-say-stoe.md) | The requirement ids are `STOE-*`, and the tests that cite them say so | S | done, #232 | 23.23b | — |
| [23.23d](../design/work/23.23d-the-images-and-scripts-say-stoe.md) | The images are `stoe-*:local`, the scripts' variables `STOE_*`, and a local image is built for the machine's own platform (finding 99) | S | done, #234 | 23.23c | — |
| [23.23e](../design/work/23.23e-the-worker-and-the-manifest-say-stoe.md) | The Workers are `stoe-*`, the weave is the variable `WEAVE`, the manifest is at `/.well-known/stoe.json` | XS | done, #236 | 23.23d | — |
| [23.24](../design/work/23.24-a-weaves-file-ends-in-sto-json.md) | A weave's file ends in `.sto.json`, and a sto's name drops it (decision 0026) | S | done, #243 | 23.23e | — |
| [23.25](../design/work/23.25-setup-installs-what-deploy-runs.md) | `scripts/setup` installs every tool `scripts/deploy` runs, each at a pinned version: flyctl from its own release, checked by SHA-256 (finding 112) | XS | done, #242 | 23.18, 23.20 | — |
| [23.26](../design/work/23.26-a-sto-not-a-loom.md) | The program that runs is a sto, not a loom (decision 0033; the owner, 2026-12-11: "change it these places too", and the word: "sto"). Two parts, side by side: the documents, with `specs/stol.md` and `roadmap/stol.md`; and the names 23.23 kept: `Sto`, `StoParts`, `StoManifest`, `StoObject` and `STO_OBJECT`, the binding `STO`, the dash's `/stos`, the Worker's `sto: ` | S and S | done, #249, #250 | 23.23e | — |
| [23.27](../design/work/23.27-stoe-one-word.md) | One word, `stoe`, lowercase, for the program that runs, its binary and the project (decision 0041; the owner, 2026-12-11: "call it stoe now not sto or Stoe. one four letter word everywhere please."). One commit, names and words only: the binary and its `stoe: `, `stoe check`, `stoe graph`, `stoe lsp`, `stoe dash`; a weave's file ends in `.stoe.json`; `Stoe`, `StoeParts`, `StoeManifest`, `RunningStoe`, `StoeObject` and `STOE_OBJECT` (a migration `v3`), the binding `STOE`, the dash's `/stoes`; `specs/stol.md`, `roadmap/stol.md`, `guides/running-a-stol.md`; the documents | S | done, #294 | 23.26 | — |
| [23.28](../design/work/23.28-stol.md) | One word, `stol`, the ASCII shorthand of Stölzl, for the program, its binary, the project and every name in the code (decision 0043; the owner, 2026-12-12: "can you rename to stol", "use stol for the binary, code, etc. like before", "events are stol - stol.record.moved", and the full name: "use Stölzl"). One commit, names and words only: the repository `hopecurrent/stol`; the binary `stol`; `.stol.json`; the crates `stol-*`; `STOL_*`; the images `stol-*:local`; `/.well-known/stol.json`; the ids `STOL-*`; the events `stol.*`; the Worker's `StolObject` (a migration `v4`), `STOL_OBJECT`, `STOL`; the ClickHouse table `stol_events` and its users; `specs/stol.md`, `roadmap/stol.md`, `guides/running-a-stol.md`, `design/what-stol-learns.md` | S | done, #299 | 23.27 | — |

Not before the first deploy: `retry`, a comment in a draft,
written limits, watching, labels (`design/what-stol-learns.md`), and
22.35, 22.25 and 22.26.

## 24. stol says what it does (seventeen items)

Decision 0026. The owner, 2026-12-10: "communication is key". 24.1 to
24.6 come before the first deploy and share no file with section 23 but
the binary's list of commands; the dashboard and the editors wait on what
section 23 serves.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [24.1](../design/work/24.1-check-says-every-fault.md) | `sto check` prints every fault in a draft, each with its line and column, and exits 1 when there is one | S | done, #189 | — | — |
| [24.2](../design/work/24.2-check-as-data.md) | `sto check --json` prints the faults as data | XS | done, #193 | 24.1 | — |
| [24.3](../design/work/24.3-check-finds-commands.md) | `sto check`, given a threading, says each command it cannot find and where it looked | XS | done, #194 | 24.1, 23.8 | — |
| [24.4](../design/work/24.4-graph-as-mermaid.md) | `sto graph` prints a draft as Mermaid: each state's verb and command under its name (decision 0028), the start and the ends marked | S | done, #190 | — | — |
| [24.5](../design/work/24.5-graph-as-dot-and-svg.md) | `sto graph --format dot` and `--format svg` | S | done, #197 | 24.4 | — |
| [24.6](../design/work/24.6-check-runs-check-and-graph.md) | `./check` runs `sto check` and `sto graph` on every draft under `examples/` | XS | done, #200 | 24.2, 24.4 | — |
| [24.7](../design/work/24.7-a-schema-for-weavecode.md) | A JSON Schema for weavecode, matched to `*.sto.json` | S | done, #240 | 23.15 | — |
| [24.8](../design/work/24.8-lsp-says-the-faults.md) | `sto lsp` says every fault `sto check` finds, as the draft is typed | S | done, #201 | 24.2 | — |
| [24.9](../design/work/24.9-lsp-goes-renames-hovers.md) | `sto lsp` goes to the state a way out names, renames a state everywhere, and says on hover what a state does | S | done, #206 | 24.8 | — |
| [24.10](../design/work/24.10-a-vs-code-extension.md) | A VS Code extension: the language server and the schema | S | — | 24.7, 24.8 | — |
| [24.11](../design/work/24.11-the-extension-draws.md) | The extension draws the draft beside it, and the drawing changes as it is typed | S | — | 24.4, 24.10 | — |
| [24.12](../design/work/24.12-dash-health-and-held.md) | `sto dash`, given threadings, shows each loom's health and what it holds, as the drawing with a count in each state | S | done, #205 | 23.3, 23.6, 24.4 | — |
| [24.13](../design/work/24.13-dash-a-records-log.md) | `sto dash` shows a record's log, and the records waiting longest | XS | done, #212 | 23.7, 24.12 | — |
| [24.14](../design/work/24.14-dash-what-happened.md) | `sto dash` shows what happened, from the file adapter's file and from ClickHouse | S | done, #215 | 23.11, 24.12 | — |
| [24.15](../design/work/24.15-a-file-may-name-its-schema.md) | A weave and a threading may say `"$schema"`, read and set aside by every reader, the CUE and the schemas (decision 0032, finding 115) | XS | done, #244 | 24.7 | — |
| [24.16](../design/work/24.16-check-runs-the-cues-tests.md) | `./check` runs `cue/check --test`, so the CUE is held to its fixtures and the examples on every commit (finding 110) | XS | done, #245 | 24.7 | — |
| [24.17](../design/work/24.17-graph-draws-a-weave-a-person-can-read.md) | `sto graph` draws a weave a person can read: short labels, never JSON; the dead ends reached only by `failed` folded into one box (`--all` draws them); top to bottom, the main path first; `dash` follows (the owner, 2026-12-11); the SVG's width is finding 116 | S | done, #241 | 24.4, 24.5, 24.12 | — |
| [24.18](../design/work/24.18-graph-draws-every-state.md) | `sto graph` draws every state and every way out, in every format: nothing is folded and there is no `--all` (the owner, 2026-12-11: "don't leave anything out yet. less not more."); top to bottom, the main path first and, in DOT, weighted; the SVG's width and where it puts the main path are finding 116 | S | done, #248 | 24.17 | — |

## 25. What the first runs found (nine items)

From findings 80 to 88, written by the first runs of `check`, `graph`,
the CUE schemas and the design loop's weave, and from the org spec's
change of 2026-12-10. Each is S or smaller. 25.2 waits on the owner.
`check` says a warning where decision 0026 does not settle that the host
should refuse; whether the host refuses a way out to a state the draft
does not write is the owner's (25.1).

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [25.1](../design/work/25.1-check-says-a-state-the-draft-does-not-write.md) | `check` warns of a way out to a state the draft does not write; the host still starts (finding 80) | S | done, #213 | 24.3, 24.8 | — |
| [25.2](../design/work/25.2-every-fault-at-once.md) | A draft with faults of two kinds says both, at start and in `check` (finding 81) | S | done, #209 | — | the owner: should the host report every fault at once? |
| [25.3](../design/work/25.3-a-document-fault-has-its-place.md) | A fault in a draft's document is placed at its line and column (finding 82) | S | done, #211 | — | — |
| [25.4](../design/work/25.4-graph-says-faults-as-check-does.md) | `graph` says a draft's faults as `check` says them, on stderr (finding 83) | XS | done, #220 | 25.1 | — |
| [25.5a](../design/work/25.5a-the-host-finds-a-threadings-draft-beside-it.md) | The host finds a threading's draft from the threading's folder (finding 85) | S | done, #214 | — | — |
| [25.5b](../design/work/25.5b-the-checks-find-a-threadings-draft-beside-it.md) | `check --host`, `cue/check` and the examples' test find it the same way (finding 85) | XS | done, #219 | 25.5a, 25.6, 24.3 | — |
| [25.6](../design/work/25.6-cue-check-from-any-folder.md) | `cue/check` runs from any folder (finding 86) | XS | done, #207 | — | — |
| [25.7](../design/work/25.7-check-says-a-state-only-a-post-reaches.md) | `check` warns of a state only a post can reach (finding 88) | XS | done, #217 | 25.1 | — |
| [25.8](../design/work/25.8-the-spec-pinned-after-its-change.md) | The spec submodule is pinned after its change of 2026-12-10, and what its new rules ask of Stoe's documents is written as findings | S | done, #208 | — | — |

**Parallel.** 25.3, 25.5a, 25.6 and 25.8 share no file and can run now,
side by side. 25.1 starts when 24.3 and 24.8 are on `main`; then 25.4 and
25.7 run side by side. 25.5b touches `main.rs` as 25.1 and 25.4 do: run
it apart from them. 25.2 touches `define.rs` as 25.1 and 25.7 do.

## 26. No address in the source (four items)

Decision 0031. The owner, 2026-12-11: "no server urls in the source, and
therefore not in the threading", "fix cloudflare we need ch-loom ther
too", and "fix laptop docker". A command of a weave reaches
clickhouse-loom, a memory server many weaves share, wherever stol runs,
and no address of the owner's servers is written in a repository.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [26.1](../design/work/26.1-an-adapters-address-from-a-variable.md) | An adapter's `url` may be `{ "env": "NAME" }`, read as a header's value is; a host never says an address it read that way | S | done, #235 | — | — |
| [26.2](../design/work/26.2-a-laptops-container-is-handed-the-variables-named.md) | On a laptop, a command's container is handed the variables the threading's `variables` names, by `docker run -e NAME` | XS | done, #237 | 26.1 | — |
| [26.3](../design/work/26.3-a-workers-container-reaches-what-the-deployment-names.md) | On a Worker, a command's container reaches the addresses the deployment's `WAYS_OUT` names, through the Worker, which adds the address and the key | S | done, #233 | — | — |
| [26.4](../design/work/26.4-a-way-out-takes-only-https-hides-a-redirect-and-holds-its-path.md) | A way out takes only an `https://` address (`http://` only to this machine), does not hand back a redirect's `Location`, and refuses a path with a `..` part with 403 (issue #246, points 2 to 4). Point 1, limiting methods and paths, is not built: a key's limits are the issuing server's (the owner, 2026-12-11) | XS | done, #289 | 26.3 | — |

**Parallel.** 26.1 and 26.3 share no file and can run now, side by side.
26.2 changes `host.rs`, the schema and the `KEYS` lists as 26.1 does: run
it after.

## 27. Each crate holds one thing (eight items)

Decision 0034. The owner, 2026-12-11: "drawing the graph is
in the engine. feels accessory." No item changes what a stol does or what
the binary prints: each is a move, a rename, or the same thing written
once.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [27.1](../design/work/27.1-the-tools-have-a-crate.md) | `check` and `graph` leave the engine for a crate of their own, `stoe-tools` | S | done, #253 | — | — |
| [27.2](../design/work/27.2-the-drawing-is-read-from-the-weave.md) | The drawing is read from the weave alone: it builds no sto and makes up no name | S | done, #256 | 27.1 | — |
| [27.3](../design/work/27.3-what-a-host-is-told-has-a-crate.md) | What every host is told leaves the engine for a crate of its own, `stoe-host` | S | done, #252 | — | — |
| [27.4](../design/work/27.4-what-a-host-says-moves.md) | What a host replies and the six events move to `stoe-host` | S | done, #254 | 27.3 | — |
| [27.5](../design/work/27.5-one-name-one-file.md) | In `stoe-server`, what reads a threading is `threading.rs`, not `host.rs` | XS | done, #255 | 27.4 | — |
| [27.6](../design/work/27.6-what-both-hosts-do-alike.md) | The events a step makes, and the event a command's ending is said as, are written once | S | done, #257 | 27.4 | — |
| [27.7](../design/work/27.7-one-file-for-each-command.md) | `main.rs` reads the command line; `sto check` and `sto graph` are each a file of their own | S | done, #258 | 27.2 | — |
| [27.8](../design/work/27.8-the-documents-say-the-parts.md) | `AGENTS.md` and the crates' first lines say the parts as they are | XS | done, #260 | 27.1 to 27.7 | — |

**Parallel.** Two lanes: 27.1, 27.2, 27.7, and 27.3 to 27.6. They share
the workspace's `Cargo.toml`, `crates/engine/src/lib.rs` and
`crates/server/Cargo.toml`, and both change `use` lines across
`crates/server`: 27.1 and 27.3 can run side by side, and whichever lands
second rebases. 27.5 and 27.6 both change `crates/server`: run 27.5
first.

## 28. One host, written once (ten items)

Decision 0035. The owner, 2026-12-11: "we deploy to many
places like cloudflare and fly.io, ssh would be another shape, etc.
duplication must be minimized as much as possible for q/a to pass."

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [28.1](../design/work/28.1-check-counts-what-is-written-twice.md) | `./check` counts what is written twice across the crates, and fails when the count rises | S | done, #264 | — | — |
| [28.2](../design/work/28.2-a-request-is-read-once.md) | A request is read once, in `stoe-host`; the laptop's HTTP library only carries bytes | S | done, #265, #267 | — | — |
| [28.3](../design/work/28.3-what-a-host-asks-of-a-store.md) | What a host asks of a store is one trait: a post's key, and a step with its key as one write | S | done, #266 | — | — |
| [28.4](../design/work/28.4-the-host-is-written-once.md) | The host is written once, in `stoe-host`, and the Worker runs it | M | done, #268 | 28.2, 28.3 | — |
| [28.5](../design/work/28.5-the-laptop-runs-the-host.md) | The laptop runs the same host: `sto.rs` only listens, runs, delivers and wakes | M | done, #276 | 28.4 | — |
| [28.6](../design/work/28.6-an-ending-and-an-address-once.md) | An ending and an adapter's address are each read once (findings 120 to 122) | S | done, #277 | 28.4 | — |
| [28.7](../design/work/28.7-every-place-passes-one-contract.md) | Every place passes one contract: one list of cases, run against the host and each adapter | S | done, #279 | 28.5 | — |
| [28.8](../design/work/28.8-the-documents-say-how-a-place-is-added.md) | The documents say what an adapter does and how a place is added | XS | done, #280 | 28.1 to 28.7 | — |
| [28.9](../design/work/28.9-the-places-agree-where-the-contract-found-they-did-not.md) | The two places agree where the contract found they did not (findings 129 and 130) | S | done, #281 | 28.7 | — |
| [28.10](../design/work/28.10-a-command-has-a-deadline-the-sto-keeps.md) | A command has a deadline the stol keeps: with no ending said by its limit and a margin, `step` ends it as failed (decision 0038) | S | — | 28.9 | after the first release: the owner, 2026-12-11, "probably too much work for first release" |

**Parallel.** 28.1, 28.2 and 28.3 can run side by side: 28.1 touches no
source, and 28.2 and 28.3 share only `crates/host/src/lib.rs` and a few
lines of each host. 28.4 and 28.5 run one after the other, alone. 28.6
runs after 28.5 if both are ready, as both change `stol.rs`.

## 29. A deploy that checks, and a stol that watches (nine items)

Decision 0036. None of it is built, and it is left for the design loop to
build (decision 0040). The owner, 2026-12-11, offered builders for a leaf
that is a request before the first release candidate: "no, i'll try and
get that working inside weavecode. that's the whole point after all, to
replace claude". Its points 8 to 15 are the writer's choice, made on the
owner's word ("don't care - pick something good. you're good enough."),
and the owner may change any of them.
The owner, 2026-12-11: "immediately needs are deployment scripts and
health checks", and "i kinda want everything that can be re-used for
each weave inside stol".

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [29.1](../design/work/29.1-a-leaf-may-be-a-request.md) | A threading's leaf may be a request: `url`, `method`, `headers`, `body`, with one address. Read, refused and in the schema; nothing sends one yet | S | — | — | — |
| [29.2](../design/work/29.2-a-worker-makes-the-request.md) | A Worker makes a leaf's request itself and starts no container for it | S | — | 29.1, 28.4 | — |
| [29.3](../design/work/29.3-the-laptop-makes-the-request.md) | The laptop makes a leaf's request itself, also when the threading names an image | S | — | 29.1, 28.5 | — |
| [29.4](../design/work/29.4-the-health-weave.md) | `examples/health`: a weave that asks the one thing it watches every five minutes and tells when it stays down, with a threading for a Worker | S | — | 29.3 | — |
| [29.5](../design/work/29.5-deploy-refuses-a-weave-that-strands-a-record.md) | `scripts/deploy` asks the place's `/held` first, and refuses a weave that has no state a held record is in | S | — | — | — |
| [29.6](../design/work/29.6-deploy-posts-records-and-sees-where-they-end.md) | `scripts/deploy` posts each record under `after-deploy/<state>/` and waits until each is held there | S | — | 29.5 | — |
| [29.7](../design/work/29.7-deploy-goes-back.md) | `scripts/deploy` notes what the place runs, and deploys that again when a check after the deploy fails | S | — | 29.6 | — |
| [29.8](../design/work/29.8-deploy-says-watch-this.md) | `scripts/deploy` posts `{ "watch": "<name>" }` to the health stol when all checks hold | XS | — | 29.7, 29.4 | — |
| [29.9](../design/work/29.9-the-documents-say-a-leaf-may-be-a-request.md) | The glossary, `design/hosts.md`, the README and the guides say a leaf may be a request, and what a deploy checks | XS | — | 29.1 to 29.8 | — |

**Parallel.** Two lanes that share no file: 29.1 to 29.4, and 29.5 to
29.7. 29.2 and 29.3 can run side by side once 28.5 is on `main`. 29.5,
29.6, 29.7 and 29.8 all change `scripts/deploy` and its tests: run them
one after the other.

**Not in this repository.** The design loop weave is the first thing
watched, and gets its `after-deploy` records: its own brief 42, in
`hopecurrent/design-loop`. Deploying the health stol to a Worker is the
owner's, as every deploy is.

## 30. stol's ClickHouse adapter (two items)

Decision 0037. The owner, 2026-12-11: "so that's making the statement,
stol speaks to clickhouse. fine by me. clickhouse-loom too, sure." Then:
follow common practice as far as it can. What stol needs of a ClickHouse
is written once, here; `hopecurrent/infra` keeps ClickHouse Cloud's API,
Fly.io and Cloudflare, and calls it.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [30.1](../design/work/30.1-the-clickhouse-adapter-sets-itself-up.md) | `adapters/clickhouse/setup` makes a ClickHouse ready for Stoe's events: `table`, `users` (two writers and two readers, one grant each), `credentials writer\|reader` (the one of the pair not in use), `address`, `intended`; a test proves it against a ClickHouse in Docker (issue #269) | S | done, #273 | #263 | — |
| [30.2](../design/work/30.2-sto-dash-reads-clickhouse-as-a-reader.md) | `sto dash` reads ClickHouse as a reader, the user and key in `CLICKHOUSE_READER_USER` and `CLICKHOUSE_READER_KEY` (the owner, 2026-12-11), not with the adapter's headers, a writer's; either not set is said by name (finding 134) | XS | done, #287 | 30.1 | — |

## 31. An event carries fields of its record (two items)

Decision 0039. Its points 6 to 17 are the writer's choice, made on the
owner's word ("0039 - idc"), and the owner may change any of them. The
owner, 2026-12-11: "we can't hardcode what this weave wants into stol",
and "I think it's ok to add to it."

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [31.1](../design/work/31.1-an-event-carries-fields-of-its-record.md) | `event` at the top of a weave names fields of the record every event about it carries, as `data.record`; a way out's `event` names its move, `data.event`, and carries more. Read and refused as the rest of a weave; past 16 KiB `data.record_cut`; a weave with none says what it said, byte for byte; the ClickHouse table takes it with no migration | S | done, #288 | — | — |
| [31.2](../design/work/31.2-the-weavecode-version-is-0-1.md) | The weavecode version is 0.1: `"weavecode": 0.1` is the only one read, `1` included refused, and `GET /health` says it as `version`. Every weave in `examples/`, `cue/weavecode.cue`, the reader, the documents | S | done, #290 | 31.1 | — |

**Not in this repository.** The design loop weave's repository follows
31.2 with its own weaves, and decides for itself whether its own table of
what its calls cost goes, once its commands put what a call cost in the
record (decision 0039, "Not in this decision").

## 32. A weave is tested (one item)

Decision 0042. The owner, 2026-12-12: "yes move runner into stol test".
The runner is the shell script `hopecurrent/refine` tested its two weaves
with; nothing in it knew those weaves. Points 2 to 12 of the decision are
the writer's choice, and the owner may change any of them.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [32.1](../design/work/32.1-stoe-test-runs-a-weaves-cases.md) | `stoe test <case file or folder>…` runs a weave's cases in process, on the host over a store in memory: each command ended at once as the case says, time passing by itself; it prints each record's trace, and the ways out no case took; `--json`; exits 0, 1 or 2 | S | done, #297 | — | — |

**Not in this item.** `--real`, which runs the weave's own commands; a
debugger; anything about models. **Not in this repository.**
`hopecurrent/refine` drops its `test/run` and `test/stand-in` for
`stol test test/cases`, in a change of its own.

## 33. A stol serves its records as REST (one item)

Decision 0044. The owner, 2026-12-12: "can we make it rest? what's basic
CRUD? change about everything.", and, of `GET /held`, "I thought 'GET
/held' returned things in the 'held' state". Nothing is deployed, so what
was served may break. Points 6 to 14 of the decision are the writer's
choice, and the owner may change any of them.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [33.1](../design/work/33.1-a-stol-serves-records-as-rest.md) | One noun, `records`: `GET /records` and `?state=` in place of `/held`, which is removed; `PATCH /records/{id}`, a JSON Merge Patch that never sets the state, after which the ways out are tried again; `DELETE /records/{id}`, said `gone` with the reason `Deleted`; `GET /weave`. A patch is refused while the record's command runs; a delete is not, and the laptop kills the command. In the host, carried by the laptop and the Worker, with cases in the contract; `stol dash`, the scripts, the guides and the examples ask `/records` | M | done, #304 | — | — |

**Not in this item.** An event for a patch; ending a container on a
Worker when its record is deleted; lists by anything but the state, or in
pages; `PUT`.

## 35. A weave says; an adapter hears (four items)

Decision 0046. The owner, 2026-12-12: "i think from a language
perspective clearly statement is needed", "event doesn't belong in the
language then", "say is notify, basically. then you gotta GET for the
meat", and of an adapter with no list, "how about it's told nothing".
Points 9 to 17 of the decision are the writer's choice, and the owner may
change any of them. Each item is its own pull request, in this order, and
each leaves `main` working.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [35.1](../design/work/35.1-a-weave-says.md) | `says` at the top of a weave defines each name and its fields, `trace` among them for what the six carry; `say` on a way out names one, and a name not defined is a fault at its way out; `event` is refused in words that name `say`. A say goes out as `stol.record.said` after its `moved`; `stol test` checks `said`. The version stays 0.1 | M | done, #308 | — | — |
| [35.2](../design/work/35.2-an-adapter-hears.md) | `hears` on each adapter, required and not empty: `trace`, one of the six types, or a name a way out of the weave says; `events` is refused. Each event is told only to the adapters that hear it, on the laptop and the Worker. A stol does not start with an adapter that hears nothing or an unknown name; `stol check --host` says both, and warns of a name said that no adapter hears | S | done, #309 | 35.1 | — |
| [35.3](../design/work/35.3-call-in-the-words.md) | The words: **call** for what a state runs, **leaf** retired for it, **event** only on the wire, **trace** widened, **adapter** its own row; the glossary, the spec, the README, the guides | S | done, #310 | 35.2 | — |
| [35.4](../design/work/35.4-leaves-are-calls.md) | The rename: the threading's `leaves` is `calls`, the folder `leaves/` is `calls/`, and the Rust names that say "leaf" say "call" | S | ready | 35.3, 34.1 | — |

**Not in these items.** A `say` anywhere but a way out; one key in the
threading for calls and adapters; a toolbox of calls and adapters with
stand-ins; carrying a whole record. **Not in this repository.** The design
loop weave's repository and `hopecurrent/refine` write `say` for `event`,
give each adapter `hears`, and rename `leaves` once 35.4 is on `main`.

## 34. A Worker runs no command (one item)

Decision 0045. The owner, 2026-12-12: "the worker just plain can't run
that weave. deploy fail." Its points under "Chosen by the writer" are
the writer's, and the owner may change any of them.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [34.1](../design/work/34.1-a-worker-runs-no-command.md) | A Worker runs only a weave whose every state's leaf is a request: one with a command does not start, every such state named, and `scripts/deploy … cloudflare` and `stol check --host` say the same first. The container started for a command is removed from the Worker place | S | done, #306 | — | — |
## 36. The binary's verbs (two items)

The owner, 2026-12-12: "sure, crud commands for the command line, no
problem", and "stol post, stol get, stol patch, stol delete seem fine";
and of how they take their arguments, "find something that clarifies, add
to spec" and "lean toward modern/web not unix". The org spec's rules for a
command line (`spec/PROTOCOLS.md`, section 7) were written that day, in
its version 2026-12-12, which `spec/` is at. Each choice in the briefs
follows the rule it names; none waits for the owner, who may change any.

| item | what | size | state | after | waits on |
|---|---|---|---|---|---|
| [36.1](../design/work/36.1-verbs-for-records.md) | `stol post`, `stol get`, `stol patch` and `stol delete` each send one request to a running stol, `POST`, `GET`, `PATCH` and `DELETE` of `/records` as decision 0044 serves them, and print the body of its reply unchanged. One positional argument, the record's ID; the body from `--input` or standard input; `--state`, `--key`; the stol found at `127.0.0.1:3000`, by `--host <threading>`, or by `--address` or `STOL_ADDRESS`; the token from a variable, never a flag; exits 0, 1 or 2. The guides write the verbs where they wrote `curl` for a record | S | ready | 33.1 | — |
| [36.2](../design/work/36.2-a-verb-that-serves.md) | `stol serve <weave>` and `stol serve --host <threading>` serve a stol, with every flag the bare form takes. The bare form, `stol <weave>` and `stol --host`, still serves, and says on standard error that it is deprecated and names `stol serve`. The guides and the examples write `stol serve`. The spec's `command-line-no-catch-all-subcommand` asks it, and its `compatibility-deprecation-lifecycle` the warning before the removal; finding 149 | S | ready | 36.1 | — |

**Not in these items.** Removing the bare form: a later item, after a
release has carried the warning. Waiting until a record reaches a state
(29.6); `scripts/deploy` calling the verbs; an MCP server over the same
four; a skill for an agent.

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

22.1 (the owner) ─ decides ─→ Q1, Q2: decided, 0020   Q3: 22.35
22.2 to 22.6, 22.27 done        22.28 (anytime)
22.6 → 22.7 → 22.8, 22.9, 22.11, 22.15 → 22.16
22.4 → 22.10 → 22.9, 22.11, 22.14 → 22.17 → 22.13, 22.18
22.40 (anytime) → 22.14
22.14 → 22.16
22.8, 22.11, 22.14, 22.16, 22.17 → 22.19
22.9, 22.11, 22.14, 22.15, 22.18 → 22.20
22.19, 22.20 → 22.21 → 22.22 → 22.23 → 22.36 → 22.37 → 22.29 → 22.30
22.30 → 22.31 → 22.32 → 22.38 → 22.33 → 22.34 → 22.24 → 22.35 → 22.39 → 22.25 → 22.26
22.35 → 20.9          22.14 → 20.10.e          22.26 ← 20.8.a

31.1 → 31.2

33.1 (anytime)

35.1 → 35.2 → 35.3 → 35.4

33.1 → 36.1 → 36.2
```

**Parallel lanes.** §2 and §3 share no files: two workers can run them at once.
§6.1 and §6.2 are independent crates. 11.1, 11.2, and 10.4 have no deps on
anything but 1.3 and can run anytime after it. In §22, 22.28, 22.7,
22.8, 22.10, 22.11 and 22.15 wait on no question and can be built
while the owner decides; 22.28 shares no file with the others.

## Not here

Multi-tenancy, metrics, tracing, retry backoff, a database adapter, a plugin
ABI. (Checking who sent a record was here; it is 18.2 now, because a deployed
stol needs it.) Each is real; none is on the path from "gates nothing" to "gates
what it is given, and remembers, and a commit cannot land untested". Adding one
means a line here saying which box it unblocks.

## Retired

`a-working-loom.md`, `construction-and-errors.md`, `coverage.md` — their boxes
are here now, cut smaller and ordered. The design briefs
(`design/work/loom-four-kinds.md`, `design/work/loom-construction-validation.md`)
stay as the detail a worker reads.
