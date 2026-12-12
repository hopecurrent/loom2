# 0033 — A sto, not a loom

Date: 2026-12-11. Decided by the owner. Supersedes part of decision 0022:
the word "loom".

## Decision

1. **The program that runs is a sto.** Item 23.23 had kept "loom" where
   it names the running program: "\"Loom\" stays where it names the
   running program: the Loom type, the Worker's LoomObject, the dash's
   /looms, and the Worker's `loom: ` log prefix. Renaming LoomObject would
   also need a Cloudflare migration." The owner: "change it these places
   too". Asked "What replaces \"loom\" as the word for the running
   program?", the owner: "sto".
2. **A sto reads one weave, holds records and moves them as the weave
   says.** That is the meaning decision 0022 gave "loom", point 2; only
   the word changes. One is "a sto", several are "stos", and the one at
   hand is "the sto".
3. **`sto` is also the binary's name** (decision 0025), and that is
   meant: the binary is the sto, on a laptop as in a container. A Worker
   is a sto too, with no binary.
4. **"Loom" is retired**, for the program that runs as it already was for
   the project (decision 0022, point 1), the JSON file and one running
   gate. "Weave", "weavecode", "threading" and "dressing" stand.

## Consequences

- The documents say "sto" from item 23.26: the README, AGENTS.md, the
  guide, the glossary, the seams, the handoff, the plan's living parts and
  the specification. `specs/loom.md` is `specs/stoe.md` and
  `roadmap/loom.md` is `roadmap/stoe.md`; 23.23 had kept both files.
- The names 23.23 kept are renamed by the same item: `Loom`, `LoomParts`
  and `LoomManifest` are `Sto`, `StoParts` and `StoManifest`;
  `crates/server/src/loom.rs` is `sto.rs`; the Worker's `LoomObject` and
  its binding `LOOM_OBJECT` are `StoObject` and `STO_OBJECT` (a Worker
  already deployed would need a `renamed_classes` migration; none is
  deployed); the Worker's binding
  `LOOM` is `STO`; the dash's `/looms` is `/stos`; and a Worker's log
  begins `sto: `, as a laptop host's does. Finding 107, dismissed by
  23.23's rule, is settled the other way.
- History stays as written: the decisions before this one, the briefs
  already under `design/work/`, the findings' rows, the plan's sections 1
  to 22, and each dated note. Only a path to one of the two renamed files
  changes there, so that nothing points at a file the tree does not hold.
- Not Stoe's to rename, and kept: the shared ClickHouse service
  `clickhouse-loom` and the variables named for it
  (`CLICKHOUSE_LOOM_URL`, `CLICKHOUSE_LOOM_TOKEN`), which live in another
  repository; the clone's folder `loom2` and the older folders beside it.
- A weave's repository that pins Stoe and lists its retired words (the
  design loop's `DesignLoop.Retired`) adds "loom" when it moves its pin.
