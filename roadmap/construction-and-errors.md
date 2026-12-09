# loom2: construction and failure

Replaced by [`loom.md`](loom.md) on 2026-12-08: its boxes are there now. Kept
because older briefs name it.

Draft, 2026-12-07. Accepted by the owner, item by item, as it is worked.

**This file wins.** A brief written from it is dated, names its item here, and
is stale the moment the two disagree. Fix the brief, or change this file on
purpose — never both silently.

**Everything about this work lives in this repository.** The plan, the briefs,
the seams, the decisions. Nothing here points at a file the tree does not hold,
and no work item is stored elsewhere.

**Goal.** A loom that starts has said what it consumes, what it produces, and
what gates each transition; and no failure on any boundary can be mistaken for
"nothing happened".

## 1. Terms

The words, their one meaning, and what is retired: `design/glossary.md`. Read it
before naming anything. A new name for an old thing is a defect, not a nuance —
`W-standard-term`, `doc-controlled-vocabulary`.

Looms are not the project. The boundary is mechanical, not stylistic — see item
5.

## 2. Why this order

Today these all report the same thing — nothing:

```
engine.rs:87   fn poll(&self, since: u64) -> impl Future<Output = Vec<Envelope<R>>>
engine.rs:99   fn apply(&mut self, ...) -> impl Future<Output = ()>
http.rs:51     let Ok(records) = self.lock() else { return Vec::new() };
http.rs:63     let Ok(mut records) = self.lock() else { return };
engine.rs:148  set_state(...); for effect { apply(effect).await }
main.rs:71     gate: "none wired: this process serves the HTTP surface only"
```

An unreachable upstream is an empty poll. A poisoned store is an empty poll. A
failed effect still advances the record's state. And a loom can be constructed
with a table that contradicts its own manifest. Every one of those is a gate
that silently passes, which is the one thing this product cannot do.

## 3. Item 1 — a loom that cannot be constructed is not a loom

The manifest stays an input, hand-written as now. Construction **checks** it
against the table and the adapters, collects every inconsistency, and fails.

    Loom::new(parts) -> Result<Loom, Vec<ConstructionError>>

Errors: empty table; a row with an empty `from`/`event`/`to`; two rows
matching the same `(from, event)` with no wildcard and no guard (the later is
dead — `walk()` returns the first match); a row naming an effect no adapter
declares; empty or non-`[a-z0-9-]` name; an endpoint that is not http(s) or
ends in `/`; the same upstream twice; `consumes` non-empty with no upstream, or
empty with one.

Mechanism: **tier 2** — every `Loom` field private, one fallible constructor, so
an agent cannot reach an unchecked loom. **Tier 6** — one test per error,
asserting the variant, plus a fixture whose three faults are all reported.

Done when: `crates/server/tests/construction.rs` fails on the base tree (no
`Loom::new`) and passes with it; `cargo test --workspace` and
`cargo clippy --workspace --all-targets -- -D warnings` are clean.

## 4. Item 2 — four kinds of failure, two axes

The earlier draft of this section mixed two questions, which is why it read
weak. They are separate:

- **where it crosses** — a type per boundary. Not negotiable; it is what the
  signatures say.
- **what kind it is** — four values, and the only thing policy branches on.

| type | crosses at | kind |
|---|---|---|
| `ConstructionError` | `Loom::new` | construction |
| `InputError` | submit, poll | input |
| `UpstreamError` | `Upstream::poll` | upstream |
| `StoreError`, `EffectError` | the pass, locally | local |

The gate's own negative reply is `WalkResult::Error { reason }` — the same
`Error` the rest of the field means. The earlier variant name was a second word
for it and is retired (item 2a).

Each type returns `kind() -> FailureKind`, so policy is written once against
four values while the signatures stay honest about where the failure came from.
An exact `match` on `FailureKind` means a fifth kind breaks every policy site at
compile time, which is the check that keeps this from rotting.

| kind | default reply | a loom may |
|---|---|---|
| input | decline; 400 for a request that cannot be read, 422 for one the gate errors on; the body carries the message the gate produced | add its own status or body |
| upstream | keep the cursor, count the failure, retry next pass | retry, park, dead-letter |
| local | abort the pass; do not commit the state change | roll back differently, or escalate |
| construction | print every reason, exit non-zero | nothing: there is no loom yet |

Upstream and local stay separate on purpose: one is retried elsewhere, the other
rolled back here. Collapsed, an outage reads as an idle loom.

**The project supplies `DefaultPolicy`; a loom may supply its own.** The default
is the floor — retry upstream, abort and roll back local — so a loom that writes
no policy still drops nothing. Overriding is for choosing a different reply,
never for turning the channel off.

### Who replies to each kind

`DefaultPolicy` is not the only place a failure is replied to, and pretending it is
would put HTTP in the engine. Four kinds, four homes:

| kind | who replies to it | because |
|---|---|---|
| input | `http.rs`, at the moment of the request | it owns status codes; a shape failure is 400, a gate's error is 422 |
| upstream | `DefaultPolicy` in the loop | it holds the cursor, so only it can choose to keep it |
| local | `DefaultPolicy` in the loop | it knows whether the pass committed |
| construction | the binary, before any loom exists | there is no caller and no loom |

So the policy's `Action` carries no numbers — `Retry`, `AbortPass`, `Exit`,
`Reply` — and `http.rs` owns the 400/422 split, because a status is a wire fact,
not an engine one.

### What item 2 is, precisely

Vocabulary and policy, with **no change to behaviour**: `FailureKind`, the four
`Failure` types with their variants and `kind()`, `Action`, the `FailurePolicy`
trait, and `DefaultPolicy`. Item 3 attaches them to the boundaries; item 1 uses
`ConstructionError` once it is re-cut. Splitting it this way means the names and
the mapping can be argued over in a diff that changes nothing else.

Done when: the types exist with `kind()` and constructors a test can build, one
test asserts each type's kind, `DefaultPolicy` is asserted per kind, `README.md`
states the four in a paragraph, and `../spec/loom.md` carries
`LOOM-failure-kinds` — a loom MUST NOT treat one kind as another — which is what
the tests cite. `./check` green, with the coverage floor holding.

## 5. Item 3 — the wires out

| boundary | today | becomes |
|---|---|---|
| `Upstream::poll` | `Vec<Envelope>` | `Result<Vec<_>, UpstreamError>` |
| `EffectAdapter::apply` | `()` | `Result<(), EffectError>` |
| `Records::poll` / `::submit` | `Vec<_>` / `()` | `Result<_, StoreError>` |
| `walk()` | `WalkResult` | unchanged — the gate's negative reply is the gate working, not a failure |

And the ordering bug goes with it: apply the row's effects, and commit
`new_state` only when all of them succeed.

Internal failures get the same treatment as remote ones. The marker of a missing
channel is `else { return }` on a fallible call; there is no acceptable case of
it after this item.

Done when: a test whose effect adapter fails leaves the record's state
unchanged, and a test whose store fails reports a local error instead of an
empty result.

## 5a. Item 2a — the word

The gate's negative `WalkResult` variant becomes `WalkResult::Error`, and the
retired noun leaves the vocabulary (`design/glossary.md`). It runs before item
3, so no new code is written in a retired word.

Scope when measured: 137 lines across `crates/core`, `crates/server` and the
docs, plus the seam contracts in `design/seams/` and four sentences in
`../spec/loom.md`.

Different commit from item 3: one kind per commit, and this one is a rename that
touches nearly every file, including the server seam (since removed), and the four
sentences in `../spec/loom.md` that use the retired noun.

Done when a case-insensitive search for the retired word is empty across the
repo and the spec's `loom.md`, and `cargo test --workspace` is unchanged.

## 6. Item 4 — what a loom should handle

The builtins are the project's: HTTP surface, the loop, the record store kinds,
discovery. Each returns its typed error, and `DefaultPolicy` already has a reply for
all four kinds. A loom *should* handle what it gets — retry, park the record,
emit a dead-letter envelope — but the project does not require it, and may change
the default reply whenever it likes, because the policy is the project's to
choose.

What the project keeps is the property that matters: no failure is silently
dropped, whether or not a loom has an opinion.

Done when: the dev loom overrides one kind, to show what overriding looks like,
and `README.md` says the default is the floor.

## 7. Item 5 — looms become crates

```
crates/core        loom-core    types, walk(), guards          ~210 lines
crates/server      loom-server  engine, http, wiring, errors   ~1_000
crates/looms/dev                 DEV_TABLE, decide, adapters   leaves loom-server
crates/looms/ci                  CI_TABLE, decide, adapters    leaves loom-server
crates/loom-bin    loom          main: parse, construct, serve
```

Crates, not repositories: `loom2` stays self-demonstrating, and a workspace edge
is a boundary an agent cannot cross by accident. A repository split is
available later and costs nothing once the crates are clean.

Held by `tests/boundary.rs`, which reads every `Cargo.toml` and fails if
`loom-core` or `loom-server` depends on a loom, or if one loom depends on
another. That test is the isolation this plan is buying.

`domains/` and `start_dev`/`start_ci` leave `loom-server` in this item. The
generic half of `weave.rs` — `RunningLoom`, discovery, polling — stays and gains
the error channel it lacks.

Done when: the boundary test fails on a deliberate `pub use` from server to a
loom, and `cargo run --bin dev-loom -- --port 3000` serves a real manifest whose
`consumes`, `produces` and `gate` are all true.

## 8. Order, size, briefs

| # | item | fits a session | brief | dated | state |
|---|---|---|---|---|---|
The order below is by dependency, not by the numbering above: `ConstructionError`
is one of the four kinds, so the kinds come first and construction is written
against them.

**Tick a box when the commit is on `main` and the check has run.** Nothing else
in this file records state — no dates of completion, no "in flight". A box that
is ticked is a claim someone can check with `git log`.

| order | item | done | where |
|---|---|---|---|
| 0 | **the gate** — `./check`: fmt, clippy, tests, coverage floor | - [x] | `check`, `AGENTS.md`; green at `b6da38c` |
| 1 | **2a** — the negative variant becomes `Error` | - [x] | `ea39622` |
| 2 | **2** — the four kinds, `DefaultPolicy` | - [ ] | `design/work/loom-four-kinds.md` |
| 3 | **1** — construction validation | - [ ] | `design/work/loom-construction-validation.md`, parked, to be re-cut into three |
| 4 | **3** — the wires out, effect ordering | - [ ] | blocked by 2 |
| 5 | **4** — a loom handles all four | - [ ] | blocked by 2, 3 |
| 6 | **5** — looms as crates, boundary test | - [ ] | blocked by 1–4 |
| 7 | **tests** — internals to a sibling file, externals to the crate's `tests/` | - [ ] | after 2; five `src` files are majority test |

Each brief names its item here and this file's date. When a brief lands, its
row gains the commit, and the brief itself is deleted — this table is what
survives.

## 9. Decisions taken

| # | decision | why |
|---|---|---|
| D1 | the manifest stays an input; construction validates it, never derives it | derivation was proposed and rejected: it changes the model to fix a check |
| D2 | four failure classes, not three | upstream and local need opposite responses |
| D3 | looms become crates in this workspace **for now**; they move to their own repositories once the seams stop moving | staging, not a position. A `Cargo.toml` edge is enforceable today and costs nothing to dissolve later; a directory is not enforceable at all |
| D5 | the project chooses the failure policy and ships `DefaultPolicy` | a loom *should* handle what it gets, not *must*: a rule with no enforcement is a wish, and a default reply is a mechanism |
| D6 | the gate's negative `WalkResult` variant becomes `WalkResult::Error`; the retired noun is gone | one word for one idea, and the field already has `Error`. A second word for it cost a spec sentence, a variant, and a paragraph in this plan |
| D7 | 400 for a request that cannot be read, 422 for one the gate errors on | the caller's fix differs: send a better request, or send a different one |
| D8 | `DefaultPolicy` replies to upstream and local; `http.rs` replies to input; the binary replies to construction | a policy that chose status codes would put HTTP in the engine, and a policy cannot return what it never sees |
| D9 | item 2 adds vocabulary and policy but changes no behaviour | the names can then be argued over in a diff where nothing else moves |
| D4 | `LOOM-construct` is a requirement id in `../spec/loom.md` | without an id, no run can tell whether item 1 is done |

## 9b. Where work is written

Two habits put uncommitted work in trees tonight, and they have separate fixes.

**Agent work goes in a worktree per task.** `tools/work-next.sh` cuts one, runs
one worker, and on zero commits fails the task and *keeps* the worktree — right
behaviour. `tools/spawn-worker.sh` also cuts one, then `nohup`s a worker and
never looks at the branch again, so its trees accumulate every attempt that
wrote files and reported instead of committing. Nine tally trees came from it.
The fix is to retire `spawn-worker.sh` or give it `work-next.sh`'s zero-commit
check; until then, every brief that runs under it needs a human to look.

**Documents do not get worktrees at all.** `spec/loom.md` sat untracked in the
spec repository root for a night while four repositories cited its ids. No
harness would ever have caught it, because no worker owned it.

So: a file written into a repo is committed in the same session, or it does not
exist. A worktree is removed only after its branch has the commit.

## 9c. Where a test lives — the refactor awaiting its box

Five of the eight `src` files are majority test today: `walk.rs` is 55 lines of
code and 307 of tests, so "362 lines" describes a 43-line function. A source
file should be readable as the code.

Two homes, by what the test needs:

- **Externals** — everything that checks behaviour — go in
  `crates/<crate>/tests/*.rs`. Each file there compiles as its own crate linking
the library, so the test uses the API a loom author uses. That is the seam being
proven, not an implementation detail.
- **Internals** — tests that must reach a private item — stay inline, but the
  body moves to a sibling file: `#[cfg(test)] mod tests;` in `walk.rs`, with the
  tests in `walk/tests.rs`. Same access, and the source file stays the code.

Mechanical: no assertion changes, no renames, one commit. It waits for item 2,
which rewrites the types these tests name. Nothing here adds the tests `weave.rs`
(421 lines) and `main.rs` (99) do not have — that is a different box.

## 9a. One tree — settled 2026-12-07

**The working tree is `~/hopecurrent/loom2`.** It is what origin holds, it holds
this plan, and it is where every brief in this plan opens files.

`~/hopecurrent/loom` on branch `loom2` is an archive from here. It made its last
commit about this code at `ccd530d`; its checkout still shows the `spec`
submodule at a different commit, which is expected and needs nothing.

The move cost three commits and settled one defect worth naming: the seam
contracts were the last uncommitted work in the old tree (`491e8ee` here), and
`spec/loom.md` — the file all fifteen requirement ids live in — had never been
committed at all. It is `9286a1a` in the spec repository now, and this tree's
submodule points at it (`16a0a98`).

**Push order, once:** the spec repository first, then this one. Until the spec
commit is on origin, a clone of this repository cannot fetch its submodule.

## 10. Not in this plan

A database adapter, authentication, metrics, tracing spans, a queue, a plugin
ABI, retries with backoff. Each is a real thing to want; none is on the path
from "a loom that cannot lie about itself" to "a loom that tells the truth about
failure". Adding one to this plan needs a line here saying which item it
unblocks.
