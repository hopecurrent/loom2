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

The binary gates nothing. `walk()` is reached from unit tests and one e2e test,
never from the server. `POST /records` stores the envelope and answers 201 no
matter what. `main.rs` serves an empty manifest with `gate: "none wired"`.

Two things are already done:

- [x] `WalkResult::Error` — the gate's negative answer has one name (`ea39622`)
- [x] `./check` — fmt, clippy, 62 tests, 93.5% line coverage, green (`b6da38c`)

## 1. A loom that gates (W1, four items)

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 1.1 | split `run()` from `main()` so the binary is testable — `main` parses then calls `run`, nothing more. A test can call `run(Cli{...})` without a process | XXS | `design/work/1.1-split-run-from-main.md` | - [ ] | — |
| 1.2 | add `--table <dev | ci>` to `Cli`. `run()` passes it through. No table is wired yet; the flag exists and is testable | `design/work/1.2-table-flag.md` | XXS | - [ ] | — |
| 1.3 | wire the table. `run()` calls `weave::start_dev()` or `start_ci()` and serves *its* manifest on the port. The assembly exists; this connects it. `cargo run --bin loom -- --table dev --port 3000` serves a manifest whose `consumes`, `produces` and `gate` are true | XS | `design/work/1.3-wire-table.md` | - [ ] | 1.1, 1.2 |
| 1.4 | test: `GET /.well-known/loom.json` returns the dev loom's manifest, not `"none wired"`. One integration test, one check | XS | `design/work/1.4-test-manifest.md` | - [ ] | 1.3 |

**1.1–1.4 are sequential.** 1.1 and 1.2 touch different functions in the same file and could be one commit if the worker is fast; they are separate boxes so a failure does not roll back both.

## 2. The gate answers (W2, eight items)

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 2.1 | `Records::submit` returns `Result<(), SubmitError>`. The trait changes; `Store`'s impl stays idempotent and always `Ok(())`. One caller in `http.rs` adjusts | XXS | `design/work/2.1-submit-returns-result.md` | - [ ] | 1.3 |
| 2.2 | `SubmitError` with two variants: `Gate { message: String }` and `Shape { field: String }`. It answers `status_code() -> StatusCode` (400 / 422) and `Display` | XXS | `design/work/2.2-submit-error.md` | - [ ] | 2.1 |
| 2.3 | `Store::submit` walks the table. Before storing, the first matching row's guard runs; `Error` stores nothing and returns `SubmitError::Gate`. `Allowed` stores and returns `Ok`. If no row matches, a default guard errors with a descriptive message | XS | `design/work/2.3-store-walks-table.md` | - [ ] | 2.2 |
| 2.4 | the HTTP handler reads `SubmitError` and answers with its status code and body. 400 for `Shape`, 422 for `Gate`. The body is JSON: `{"error": "<the gate's message>"}` | XS | `design/work/2.4-http-answers.md` | - [ ] | 2.3 |
| 2.5 | shape validation: `submit()` rejects an envelope with an empty `id`, empty `envelope_type`, or `produced_at` of 0. Each is a `SubmitError::Shape` naming the field. The check: POST each → 400 with the field name | XS | `design/work/2.5-shape-validation.md` | - [ ] | 2.2 |
| 2.6 | test: POST a record the gate errors on → 422, body carries the message, nothing stored, poll returns empty | XS | `design/work/2.6-test-gate-error.md` | - [ ] | 2.4 |
| 2.7 | test: POST a record that passes → 201, then `GET /records/{type}` returns it. The whole submit→poll loop in one test | XS | `design/work/2.7-test-submit-poll.md` | - [ ] | 2.4 |
| 2.8 | `Records::submit` takes the table. Today the trait is table-blind; `Store` gets it at construction so the impl can walk. `router()` already takes a manifest; it now also takes the table | XS | `design/work/2.8-records-takes-table.md` | - [ ] | 2.3 |

**Parallel:** 2.5 can run alongside 2.1–2.4 (same file, different function: shape is `submit()` body, gate is `Store::submit`). 2.6 and 2.7 run after 2.4. 2.5 and 2.6/2.7 touch the same test file and must not race.

## 3. The error vocabulary (E2, five items)

These run in parallel with §2 — different files, no overlap.

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 3.1 | `FailureKind` enum — `Input`, `Upstream`, `Local`, `Construction` — in `crates/server/src/failure.rs`. Exported from `lib.rs` | XXS | `design/work/3.1-failure-kind.md` | - [ ] | — |
| 3.2 | `Action` enum — `Retry`, `AbortPass`, `Exit`, `Answer` — same file | XXS | `design/work/3.2-action-enum.md` | - [ ] | — |
| 3.3 | `FailurePolicy` trait with `fn on(&mut self, kind: FailureKind, message: &str) -> Action`. `DefaultPolicy` implements it | XS | `design/work/3.3-default-policy.md` | - [ ] | 3.1, 3.2 |
| 3.4 | four error types, one per boundary: `InputError`, `UpstreamError`, `StoreError`, `EffectError`. Each has the variants the brief names and answers `kind() -> FailureKind` | XS | `design/work/3.4-error-types.md` | - [ ] | 3.1 |
| 3.5 | test each type's `kind()`, test `DefaultPolicy` per kind, cite `LOOM-failure-kinds`. `README.md` paragraph + spec id | XS | `design/work/3.5-test-kinds-and-readme.md` | - [ ] | 3.3, 3.4 |

**Parallel:** 3.1–3.5 have zero overlap with 2.1–2.8. Two workers can run the two phases at once. 3.1 and 3.2 are different enums in the same new file and can be one commit.

## 4. Wires out (E3, five items)

Blocked by §3. Carries the correctness bug (`engine.rs` sets state then applies
effects — a failed effect leaves the record advanced).

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 4.1 | `EffectAdapter::apply` returns `Result<(), EffectError>`. The test adapter returns `Ok(())`; no behaviour change | XXS | — | - [ ] | 3.4 |
| 4.2 | `Upstream::poll` returns `Result<Vec<_>, UpstreamError>`. Test adapter returns `Ok(vec![])`; no behaviour change | XXS | — | - [ ] | 3.4 |
| 4.3 | `Records::poll` returns `Result<Vec<_>, StoreError>`. `Store` returns `Ok(...)`; a poisoned mutex now returns `Err(StoreError::Poisoned)` instead of an empty `Vec` | XS | — | - [ ] | 3.4, 2.1 |
| 4.4 | the ordering fix: `run_once` applies all effects, and only commits `new_state` when every one returns `Ok`. A failed effect → `AbortPass`, record unchanged. The old ordering is a test that now fails | XS | — | - [ ] | 4.1 |
| 4.5 | `DefaultPolicy` is wired into `run_once`: it receives each failure and returns the action. Today the loop hardcodes retry/abort; after this it asks the policy | XS | — | - [ ] | 4.4, 3.3 |

**Sequential within §4.** 4.1 and 4.2 are different traits in the same file — two commits or one.

## 5. Construction (E1, five items)

Blocked by §3 (uses `FailureKind::Construction`). The parked brief is
`design/work/loom-construction-validation.md`.

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 5.1 | `ConstructionError` — variants for empty table, empty `from`/`event`/`to`, dead rows, effect with no adapter. In `construct.rs` | XS | — | - [ ] | 3.4 |
| 5.2 | `Loom` struct — every field private. `LoomParts` holds the inputs. `Loom::new(parts) -> Result<Loom, Vec<ConstructionError>>`. Validates the table | XS | — | - [ ] | 5.1 |
| 5.3 | manifest checks: name, endpoint, upstreams. `register_upstreams` moves in from `main.rs`. The manifest stays an input; construction checks it against the table | XS | — | - [ ] | 5.2 |
| 5.4 | test: one per variant, plus a fixture with three faults asserting all are reported. Cite `LOOM-construct` | XS | — | - [ ] | 5.3 |
| 5.5 | `main.rs` calls `Loom::new`. On `Err`, prints every reason to stderr and exits 1. On `Ok`, serves | XS | — | - [ ] | 5.4 |

## 6. Looms as crates (E5, four items)

Blocked by §5 (`Loom` must exist before it is the only thing allowed to
construct one).

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 6.1 | `crates/looms/dev` — `DEV_TABLE`, `decide_dev`, dev adapters. Depends on `loom-core`, `loom-server` | XS | — | - [ ] | 5.5 |
| 6.2 | `crates/looms/ci` — `CI_TABLE`, `decide_ci`, ci adapters. Same deps | XS | — | - [ ] | 5.5 |
| 6.3 | `crates/loom-bin` — `main.rs` moves in. Depends on `loom-core`, `loom-server`, `loom-looms` | XS | — | - [ ] | 6.1, 6.2 |
| 6.4 | `tests/boundary.rs` — reads every `Cargo.toml`, fails if `loom-core` or `loom-server` depends on a loom crate, or if one loom depends on another | XS | — | - [ ] | 6.3 |

**6.1 and 6.2 parallel.** 6.3 waits for both. 6.4 is the last item in this phase.

## 7. A loom that handles failure (E4, two items)

Blocked by §4 (the wires carry errors) and §6 (the looms are in their own
crates).

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 7.1 | the dev loom overrides one `FailureKind` — e.g. upstream → park with a dead-letter envelope instead of retry. Shows what an override looks like | XS | — | - [ ] | 4.5, 6.1 |
| 7.2 | README says the default is the floor; the dev loom's override is where a reader looks to learn the pattern | XXS | — | - [ ] | 7.1 |

## 8. Durable store (W3, three items)

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 8.1 | `FileStore` — a `Records` impl that appends one envelope per line, replays on open. Behind `crates/server/src/store.rs` | XS | — | - [ ] | 4.3 |
| 8.2 | `--data-dir` flag in `main.rs`. `FileStore` opens there; default is an in-memory store so the quick start still works with no flag | XS | — | - [ ] | 8.1, 1.2 |
| 8.3 | integration test: start, post three, kill, start, poll → the three are there | XS | — | - [ ] | 8.2 |

## 9. Re-verify (W4, three items)

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 9.1 | when an upstream sends a candidate of a type this loom also gates, walk the local table before accepting. Not a wiring check — actually enforced at ingest | S | — | - [ ] | 4.2 |
| 9.2 | record a disagreement when the local gate errors and the upstream passed. The disagreement is an envelope so downstream looms can see it | XS | — | - [ ] | 9.1 |
| 9.3 | test: an upstream that passes a candidate the local gate errors on → refused, disagreement recorded, not ingested | XS | — | - [ ] | 9.2 |

## 10. Tests (C1–C4, six items)

Items 10.1–10.3 wait for §2 (the surface stops moving). 10.4 can run anytime
but is last for the same reason: it enforces a bar nothing today reaches.

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 10.1 | tests for `main.rs` (0% of 45 instrumented lines). Split into: `--table dev` → manifest is true, no `--table` → construction error, `--port 0` → binds and serves | XS | — | - [ ] | 2.7 |
| 10.2 | `weave.rs` coverage (36 uncovered of 264). Tests for upstream discovery, `start_ci` without an upstream, and refusal paths the e2e does not cover | S | — | - [ ] | 2.7 |
| 10.3 | refactor where tests live: behaviour to `crates/<crate>/tests/`, private-access internals to sibling files (`walk/tests.rs`). Zero assertion changes | S | — | - [ ] | 3.5 |
| 10.4 | `cargo xtask check` or a CI workflow — `./check` runs without a human. The lowest-cost form: a single `.github/workflows/check.yml` | XXS | — | - [ ] | — |
| 10.5 | per-file coverage floor in `./check` — every file ≥ 90% of lines, read from `cargo llvm-cov --json`. A file below it carries a reason in a comment and appears in an exemption list in this file | XS | — | - [ ] | 10.3 |
| 10.6 | diff coverage in `./check` — every line changed since the merge base is covered. Intersects `git diff --unified=0` with the JSON's per-line hit counts. Fails naming the uncovered lines the commit introduced | XS | — | - [ ] | 10.5 |

**10.5 and 10.6 are the gate that makes "every commit has tests" a property, not a hope.**

## 11. Ship (three items)

| # | item | size | brief | box | blocks |
|---|---|---|---|---|
| 11.1 | `docker build -t loom .` — the image has never been built. One command, verify it starts and answers `/.well-known/loom.json` | XS | — | - [ ] | 1.3 |
| 11.2 | health endpoint `GET /health` → 200. The server answers while the socket is open. Graceful shutdown: on SIGTERM, stop accepting, finish in-flight requests, exit | S | — | - [ ] | 1.3 |
| 11.3 | CI workflow — a push to any branch runs `./check`. The lowest-cost form: `.github/workflows/check.yml` with `cargo llvm-cov` | XXS | — | - [ ] | — |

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
```

**Parallel lanes.** §2 and §3 share no files: two workers can run them at once.
§6.1 and §6.2 are independent crates. 11.1, 11.2, and 10.4 have no deps on
anything but 1.3 and can run anytime after it.

## Not here

Auth, multi-tenancy, metrics, tracing, retry backoff, a database adapter, a
plugin ABI. Each is real; none is on the path from "gates nothing" to "gates
what it is given, and remembers, and a commit cannot land untested". Adding one
means a line here saying which box it unblocks.

## Retired

`a-working-loom.md`, `construction-and-errors.md`, `coverage.md` — their boxes
are here now, cut smaller and ordered. The design briefs
(`design/work/loom-four-kinds.md`, `-construction-validation.md`,
`-word-error.md`) stay as the detail a worker reads.
