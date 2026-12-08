---
date: 2026-12-07
plan: roadmap/construction-and-errors.md, item 1, plan dated 2026-12-07
state: parked — too long for one worker session as written; re-cut before it is
       leased
touches: [crates/server/src/construct.rs, crates/server/src/lib.rs,
          crates/server/src/main.rs, crates/server/src/engine.rs,
          crates/server/tests/construction.rs, roadmap/, README.md,
          ../spec/loom.md]
resolves: [LOOM-construct]
---

# Task: do not construct a loom that cannot be one

Epic: loom2 construction and failure. Item 1 of 5.

Parked here as design material. It covers nine ways construction must fail, a new type, a
moved function, a flag, and a test file: that is two sessions pretending to be one.
When item 1 is taken up, it is cut into (a) `Loom`, `LoomParts` and the table
errors, (b) the manifest and upstream checks with `register_upstreams` moved
in, (c) `--table` and the exit path. The text below is the agreement; the cut is
the queue's business.

**The plan wins.** `loom2/roadmap/construction-and-errors.md`, item 1, is the
authority; this brief is dated 2026-12-07 and is the detail. If they disagree,
the plan is right: fix this brief or change the plan on purpose, never both
silently.

## Seam

A new file, `crates/server/src/construct.rs`. It holds `Loom`, whose every field
is private, and the only way to obtain one:

    Loom::new(parts: LoomParts) -> Result<Loom, Vec<ConstructionError>>

`LoomParts` carries the parts as they are today: `manifest`, `table`, `records`,
`upstreams`, `effects`. Nothing else in the workspace may build a `Loom`, and
nothing may build one that has not been through `new`.

The manifest stays an input, hand-written as now. Do not derive it.

## What to build

`ConstructionError`, one variant per wrong part, each carrying what made it
invalid — row index, effect name, url, or field name:

1. the table is empty
2. a row has an empty `from`, `event`, or `to`
3. two rows match the same `(from, event)`, neither is `"*"`, and neither has a
   guard — `walk()` returns the first match, so the rest are dead rows
4. a row names an effect no adapter declares. This adds one method to the
   effect boundary: `EffectAdapter::effects(&self) -> Vec<&str>`
5. `name` is empty, or is not `[a-z0-9-]+`
6. `endpoint` is not `http(s)`, or ends in `/`
7. the same upstream is registered twice
8. ~~`consumes` is non-empty and no upstream is registered~~ — withdrawn
   2026-12-08: the first loom in a weave consumes an external input, which
   arrives by `POST /records`, and has no upstream
9. `consumes` is empty and one is

Faults 1–9 are collected, not short-circuited: a run reports all of them, in
this order, on their own lines. `main.rs` prints them to stderr and exits 1.

Two moves inside this task:

- `register_upstreams` comes out of `main.rs` into `construct.rs`. It is the
  only validation the workspace has today and it is untestable where it sits.
- `main.rs` gains `--table <dev|ci>` and passes the named table and its manifest
  into `Loom::new`. With no `--table`, construction fails with "no loom
  selected". Temporary: it disappears in item 5, when the instances become
  crates.

## Invariants

1. An invalid loom cannot be reached — **tier 2**: private fields, one
   fallible constructor. An agent cannot bypass it by building the struct.
2. Every reason is a distinct variant — **tier 2**, then **tier 6**: one
   test per variant, asserting the variant, not the message.
3. Every fault is reported, not just the first — **tier 6**: a fixture with
   three faults asserts three errors, in document order.
4. No IO during construction — **tier 6**: construction takes no clock, no
   socket, no fetch. Reading an upstream's manifest is not construction's job.

## Steps

1. Add `LOOM-construct` to `../spec/loom.md`, beside `LOOM-walk`:

   > **`LOOM-construct`.** A loom MUST NOT start when its table, manifest, or
   > effect set is internally inconsistent. It MUST report every inconsistency
   > with the run's exit status non-zero. A loom that starts has stated what it
   > consumes, what it produces, and what gates each transition.

2. `construct.rs`: `Loom`, `LoomParts`, `ConstructionError`, `Loom::new`.
3. Add `EffectAdapter::effects`; implement it in `engine.rs`'s test adapter and
   wherever else one exists.
4. Move `register_upstreams` in; have it return `ConstructionError`.
5. `main.rs`: `--table`, call `Loom::new`, print all reasons, exit 1.
6. `tests/construction.rs`: one test per variant plus the three-fault fixture;
   each test name carries `LOOM-construct`.

## Done when

- `tests/construction.rs` exists, one test per variant, and a three-fault case.
- `cargo test --workspace` green; `cargo clippy --workspace --all-targets --
  -D warnings` clean.
- **It fails on the base tree**: `Loom::new` does not exist there, so the test
  file cannot compile. Record that before landing.
- README quick start runs: `cargo run --bin loom -- --port 3000 --table dev`.

## Not in this task

- The four error classes and `Result` on the wire boundaries — item 2.
- Validating a submitted envelope — item 3's input class.
- Fetching an upstream's manifest to check `consumes`/`produces` agree; that is
  IO, and it belongs to the upstream class.
- Moving `domains/` and `start_dev`/`start_ci` out of `loom-server` — item 5.
- Retry, park, or dead-letter policy for any failure.
