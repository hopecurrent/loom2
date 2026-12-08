---
date: 2026-12-07
plan: roadmap/construction-and-errors.md, item 2a, plan dated 2026-12-07
state: ready
touches: [crates/core/src, crates/server/src, design/seams, README.md,
          ../spec/loom.md, design/glossary.md]
resolves: [LOOM-walk, LOOM-guard]
---

# Task: the gate's negative answer is an `Error`

Epic: loom2 construction and failure. Item 2a.

**The plan wins.** `roadmap/construction-and-errors.md`, item 2a. If this brief
and the plan disagree, the plan is right; fix this brief.

## Seam

`crates/core/src/types.rs` — `WalkResult`. Today:

```rust
pub enum WalkResult {
    Allowed { new_state: String, effects: Vec<String> },
    Refused { reason: String },
}
```

`Refused` becomes `Error { reason: String }`. Nothing else changes shape.

## What to build

1. Rename the variant everywhere it is named: `walk()`, the guard combinators and
   their docs, `engine.rs`, `domains/{dev,ci}.rs`, the two `tests/*.rs`, and the
   seam contracts in `design/seams/`.
2. The prose follows the variant: "refused" as a noun becomes "error" or "the
   gate's error". Keep the verb "refuse" where it reads as ordinary English for a
   machine declining — the glossary retires the noun, not the verb.
3. Four sentences in `../spec/loom.md` say "refusal"; rewrite them to say the
   guard returns an error message and the walk yields an error. The requirement
   ids do not change: `LOOM-walk`, `LOOM-guard` and the rest keep their names.
4. `README.md`: if its prose says "refused" of a gate's answer, it now says error.

## Invariants

1. No behaviour changes — **tier 2**: the compiler finds every site that names the
   variant, and no signature or logic moves.
2. The test count and the test bodies are unchanged — **tier 6**: `cargo test
   --workspace` reports the same 62 passing tests as before the commit. A rename
   that changes a test's expectation is a behaviour change in disguise.

## Done when

- `grep -ri refus` is empty across the repository and `../spec/loom.md`, except
  `design/glossary.md`, which must keep the retired word in its table.
- `cargo test --workspace` green with the same count as the base commit;
  `cargo clippy --workspace --all-targets -- -D warnings` clean.
- One commit, named as a rename. It does not carry the four kinds, a new type, or
  any change to what a run prints.

## Not in this task

- The four kinds of failure, `DefaultPolicy`, or any `Result` on a boundary —
  item 2.
- Construction validation — item 1, parked.
- Renaming any requirement id. An id is stable once written
  (`doc-requirement-has-stable-id`), whatever its words.
