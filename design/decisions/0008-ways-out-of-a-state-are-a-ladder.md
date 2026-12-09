# 0008 — The ways out of a state are a ladder

Date: 2026-12-08. Decided by the owner. Supersedes point 3 of decision 0007,
and with it part of point 3 of decision 0006.

## Decision

1. **Records flow.** Two conditions that both hold for one record are never a
   runtime error. A loom does not stop on its own data.
2. **A ladder.** The ways out of one state are tried in the order they are
   written, and the first that is open is taken. A person reads a state top to
   bottom, as they read `if … else if … else`.
3. **Only inside a state.** The order in which states are written still means
   nothing.
4. **`otherwise` is the last rung:** a way out with no condition, written last.
5. **What can be seen is refused when the loom is built,** not when it runs: a
   way out written after an unconditioned one can never be taken, and that is
   a `ConstructionError`.
6. **Conditions that do not overlap are still the better table.** A check that
   warns when two conditions in one state can both hold is worth exploring
   (plan item 14.11); it would be advice at build time, never a failure at run
   time.

## Why

Decision 0007 made two open edges an error that depends on the data in a
record. That is a loom that can jam in production on a table that built
cleanly, which is the opposite of what the project is for. A ladder inside one
state is a shape people already read without simulating anything.

## Consequences

- `Step::Ambiguous` and its handling in the loop go. Plan item 14.12.
- The spec's `LOOM-loop` says the above.
- The rest of decision 0007 stands: a guard is the where on an edge, it reads
  as `when`, `unless` or `otherwise`, and a definition is written by state.
