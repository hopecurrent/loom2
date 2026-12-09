---
date: 2026-12-07
plan: roadmap/construction-and-errors.md, item 2, plan of the same date
state: ready
touches: [crates/server/src/failure.rs, crates/server/src/lib.rs,
          crates/server/src/engine.rs, crates/server/src/http.rs,
          README.md, ../spec/loom.md]
resolves: [LOOM-failure-kinds]
---

# Task: four kinds of failure, and a default reply for each

Epic: loom2 construction and failure. Item 2.

**The plan wins.** `roadmap/construction-and-errors.md`, item 2. If this brief
and the plan disagree, the plan is right; fix the brief.

**This task changes no behaviour.** It adds vocabulary and a default policy.
Nothing calls them yet — item 3 attaches them to the boundaries. If a test that
exists today changes its expectation, the task has gone wrong.

## Seam

A new `crates/server/src/failure.rs`:

```rust
pub enum FailureKind { Input, Upstream, Local, Construction }

pub struct Failure<'a> {
    pub kind: FailureKind,
    pub record: Option<&'a str>,
    pub message: Cow<'a, str>,
}

pub enum Action { Retry, AbortPass, Exit, Reply }

pub trait FailurePolicy { fn on(&mut self, failure: Failure<'_>) -> Action; }

pub struct DefaultPolicy;   // impl FailurePolicy
```

Each error type lives beside the boundary that raises it and returns `kind()`:

| type | file | variants to define |
|---|---|---|
| `InputError` | `http.rs` | `Shape { field: String }` — 400; `Gate { message: String }` — 422 |
| `UpstreamError` | `engine.rs` | `Unreachable { endpoint: String, cause: String }`; `Timeout { endpoint: String }` |
| `StoreError` | `http.rs` | `Poisoned` |
| `EffectError` | `engine.rs` | `Failed { effect: String, record: String, cause: String }` |

`ConstructionError` is **not** in this task: its variants are item 1's, and that
brief is parked. `FailureKind::Construction` exists now so the enum is complete.

## What to build

1. `failure.rs` as above, exported from `lib.rs`.
2. The four error types above, each `#[derive(Debug)]` and implementing
   `Display` and `std::error::Error` — they are going to cross boundaries in
   item 3, and a `String` cannot be matched on later.
3. `DefaultPolicy::on`:

   | kind | reply | because |
   |---|---|---|
   | upstream | `Retry` | the cursor has not moved; the next pass tries again |
   | local | `AbortPass` | the pass must not commit a state change it could not finish |
   | construction | `Exit` | there is no loom to carry on with |
   | input | `Reply` | it goes back to the caller |

4. `README.md`: a section, in its own voice, no code blocks:

   > ### When a loom fails
   >
   > Four things can fail, and each is replied to differently. **Input** goes back
   > to the caller: the record is not accepted, and the response carries the
   > gate's own message. An **upstream** is retried — the cursor stays where it
   > was, so nothing is skipped and nothing is invented. A **local** failure —
   > the store, an effect — aborts the pass, and the transition is not
   > committed. A **construction** failure stops the process: a loom either
   > starts valid, or does not start.
   >
   > Nothing fails quietly. There is no fifth result that means "nothing
   > happened".

5. `../spec/loom.md`: add the requirement the tests cite.

   > **`LOOM-failure-kinds`.** A loom MUST NOT report a failure of one kind as
   > another. A gate's error is input; an unreachable upstream is upstream; a
   > failed store or effect is local; a loom that cannot start is construction.
   > A failure MUST reach exactly one kind, and that kind MUST determine the
   > reply.

## Invariants

1. The kinds are exhaustive and closed — **tier 2**: a `match` on `FailureKind`
   with no arm is a compile error, so a fifth kind breaks every policy site.
2. Each type maps to exactly one kind — **tier 6**: one test per type, asserting
   the kind, named for `LOOM-failure-kinds`.
3. `DefaultPolicy` replies to each kind as the table says — **tier 6**: four
   assertions, one test.
4. Nothing that exists today changes behaviour — **tier 6**: `./check` green and
   the test count rises by exactly the tests added here.

## Done when

- `./check` green: fmt, clippy with the denied lints, every test, coverage floor
  of 93% of lines.
- The new code is covered — the floor is what enforces it, so a type with no test
  will show up as a drop.
- `grep -rn 'LOOM-failure-kinds' crates/` finds the tests that cite it.
- `README.md` carries the section; `../spec/loom.md` carries the id.

## Not in this task

- Attaching any error to a boundary — item 3: `Upstream::poll`,
  `EffectAdapter::apply`, `Records::{poll,submit}` return `Result`, and the loop
  applies effects **before** committing `new_state`.
- Validating a submitted envelope, the 400/422 split in practice, or a response
  body — item 3's input half.
- `ConstructionError`'s variants, `Loom::new` — item 1, parked.
- Retry counts, backoff, or a threshold after which a stuck upstream is an error.
