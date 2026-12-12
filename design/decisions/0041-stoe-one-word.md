# 0041 — stoe, one word

Date: 2026-12-11. Decided by the owner. Supersedes part of decision 0033:
the word "sto", for the program that runs and for its binary. Supersedes
the spelling in decision 0023, point 1 ("Stoe"), the binary's name in
decision 0025, point 13 (`sto`), and the suffix in decision 0026, point 8
(`.sto.json`).

## The owner's words

"call it stoe now not sto or Stoe. one four letter word everywhere
please."

## Decision

1. **The program that runs is a stoe.** A stoe reads one weave, holds
   records and moves them as the weave says: the meaning decision 0033
   gave "sto", point 2; only the word changes. One is "a stoe", several
   are "stoes", and the one at hand is "the stoe".
2. **`stoe` is the binary's name.** `stoe check`, `stoe graph`,
   `stoe lsp` and `stoe dash` are its tools, and a line it prints begins
   `stoe: `, on a laptop as on a Worker.
3. **The project is stoe too**, lowercase, at the start of a sentence as
   anywhere else. "Stoelzl" is still its name in full, and "Gunta Stölzl"
   whom it is named for (decision 0022).
4. **A weave's file ends in `.stoe.json`.** A stoe's name drops that
   suffix, as it dropped `.sto.json` (item 23.24). A file that ends in
   `.sto.json` is still read as a weave when it is named; only its name
   is not shortened.
5. **"sto" and "Stoe" are retired.** One word names the program, its
   binary and the project. The glossary holds one row for it and says
   so: the owner chose one word for two things, and that is meant.

## Consequences

- Item 23.27 renames, in one commit with no change of behaviour: the
  binary and everything that calls it; `Sto`, `StoParts`, `StoManifest`
  and `RunningSto` to `Stoe`, `StoeParts`, `StoeManifest` and
  `RunningStoe`; `crates/server/src/sto.rs` to `stoe.rs`; the Worker's
  `StoObject` and its binding `STO_OBJECT` to `StoeObject` and
  `STOE_OBJECT`, with a migration `v3` after `v2` so that a Worker
  deployed at either keeps its object's storage (none is deployed); the
  Worker's variable `STO` to `STOE`; the dash's `/stos` to `/stoes`; the
  example weaves and the fixture to `.stoe.json`; `specs/sto.md`,
  `roadmap/sto.md` and `guides/running-a-sto.md` to `specs/stol.md`,
  `roadmap/stol.md` and `guides/running-a-stol.md`.
- The one object a Worker's requests go to was named `sto` and is named
  `stoe`. A Worker deployed before this would find its records under the
  old name; none is deployed.
- What already said `stoe` stands: the crates `stoe-*`, the variables
  `STOE_*`, the images `stoe-*:local`, the manifest at
  `/.well-known/stoe.json`, the requirement ids `STOE-*`. The events'
  types still begin `stoelzl.`.
- History stays as written: the decisions before this one, the briefs
  already under `design/work/` and their file names, the findings' rows,
  the plan's sections 1 to 22 and the rows of items built, and each dated
  note. Only a path to one of the three renamed documents changes there,
  so that nothing points at a file the tree does not hold.
- Not stoe's to rename: the shared ClickHouse service `clickhouse-loom`,
  and what other repositories call their files and the binary. A weave's
  repository that pins stoe renames its `.sto.json` files and its calls
  of `sto` when it moves its pin, and adds "sto" and "Stoe" to the
  retired words it lists.
- Decision 0040 names the first release candidate; this decision takes
  0041. A local branch, `docs/0040-a-debugger`, wrote another decision
  under 0040 and is not merged: it takes a later number if it lands.
