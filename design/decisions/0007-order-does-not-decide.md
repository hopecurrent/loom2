# 0007 — The order of rows does not decide; a condition reads either way

Date: 2026-12-08. Decided by the owner. Supersedes "in table order … the first
whose guard passes" in decision 0006, point 3. Superseded in part by decisions
0008, 0013, 0014 and 0019 (`unless` is set aside).

## Decision

1. **A guard is the where on an edge.** "Guard" and "condition" are one
   thing: the expression that says when the edge is open.
2. **It reads either way.** A person may write "when this, go there" or "go
   there unless this". Both become one expression; the engine sees no
   difference. "Otherwise" is allowed too and means: when no other edge out of
   this state is open.
3. **Nobody reasons about order.** The edges out of one state do not compete.
   If exactly one is open, the record takes it. If none is, it stays. If more
   than one is, the table is ambiguous for that record: it does not move, and
   the loom reports an error naming the edges.
   Replaced by decision 0008: the ways out of one state are a ladder.
4. **A definition is written by state**, as the diagram is drawn: a state,
   then each way out of it with its condition. The edge's name is optional.

## Why

"It will try this, then that, then what?" is the thinking the project exists
to remove. A table whose meaning depends on the order of its rows makes a
person simulate it. A table whose edges are open or shut by their own
conditions can be read one edge at a time.

## What it looks like

```rust
Loom::define("code")
    .enters_at("queued")
    .state("queued")
        .go("leased")
    .state("leased")
        .when(lease_has_run_out()).go("lost")
        .otherwise().go("running")
    .state("running")
        .when(lease_has_run_out()).go("lost")
    .state("lost")
        .go("queued")
    .state("returned")
        .when(work_passes()).go("candidate")
    .state("admitted")
        .go("done")
    .state("rejected")
        .go("queued")
    .enters("runner", "returned")
    .enters_as("ci", "admission", "admitted")
    .enters_as("ci", "rejection", "rejected")
```

`enters_at`, `enters` and `enters_as` are replaced by decision 0014, point 8:
the definition names its entry states (`.entry("queued")`) and the host binds
sources to them.

## Consequences

- Construction rejects what it can see: two unconditioned ways out of one
  state, or two `otherwise`. What it cannot see, the pass reports.
  Replaced by decision 0008, points 1 and 5: nothing is reported at run time.
- `LOOM-loop` in the spec says the order of rows must not decide.
- The older `walk()`, which matches a named event by first row, is unchanged;
  it is what a `POST` uses to gate an envelope.
  No longer so since decision 0013, point 1: a `POST` calls `step`.
- Plan item 14.5 builds this form.
