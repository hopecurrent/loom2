# 0003 — A loom is its definition

Date: 2026-12-08. Decided by the owner. Superseded in part by decisions 0006,
0014 and 0019 (what a definition declares).

## Decision

The project's value is that a state diagram becomes a running, connected loom
with nothing else to write. The test of that: **a new loom is one definition,
and no edit to the engine.**

1. **One definition per loom.** It holds the table, what the loom consumes and
   produces, and the state a new record starts in. It reads as a transcription
   of the diagram. The manifest is derived from it.
   Its start state is replaced by decision 0014, point 8: it names its entry states.
2. **Every transition says what fires it.** One of: every loop pass; a
   condition that holds; a record of a named type arriving. This is the row's
   **trigger**.
   Replaced by decision 0006, point 1: there is no trigger.
3. **`decide` goes.** The loop reads the triggers. No loom writes a strategy.
   "The loop reads the triggers" is replaced by decision 0006, points 1 and 3;
   `decide` still goes (0006, point 7).
4. **Guards and conditions are expressions.** The engine ships the building
   blocks (a field, a literal, a comparison, set membership, a path prefix, the
   time now, `all`, `any`, `not`). A guard is a tree of them and answers pass
   or an error message, as a guard does today.
5. **A definition is data.** Because triggers, guards and effects are names
   and expressions, a definition serialises. The builder in Rust and the
   serialised form are two spellings of one thing. The serialised form is one
   JSON document, and that document is what a loom's store holds.
6. **Definitions live outside the engine's crate.** The engine serves any
   definition; it names none.
7. **Wiring is addresses.** A loom is given the addresses of its upstreams and
   nothing else. Two looms connect because one produces what the other
   consumes.
   Narrowed by decision 0014, point 8: the host also binds each source's record
   types to entry states.

## Why

Today a third loom costs a record struct, a table, a guard, a strategy, about a
hundred lines in `weave.rs` and an arm in `main.rs`. The table already says
everything the strategy says, except who fires `finish`, `accept` and `reject`,
and it has no place to say that.

A definition that is data can be written without a compiler, which is what a
community agreeing its own rules from a phone will need.

## Consequences

- The spec changes: `LOOM-loop` no longer calls `decide()`, and a trigger gets
  a requirement id. Plan item 14.3.
  The trigger's id is replaced by decision 0006: `LOOM-entry`.
- Plan items 12.2 and 12.3 (the strategy in the loop's shape) are retired.
- §6 moves definitions out with no strategy to carry.
- What stays for a person to think about: the diagram, the record's shape, and
  the guards. Those are the rules themselves.
- Plan section 14.
