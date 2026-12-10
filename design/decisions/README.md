# Decisions

Append-only. A decision that changes gets a new file that supersedes the old one.
The old one keeps what it said, and says at the point that changed which later
decision replaced it.

| # | decision | date |
|---|---|---|
| [0001](0001-records-move-in-loop-passes.md) | Records move in loop passes, on a tick, not inside the request that delivers them. Superseded in part by 0012 and 0013 | 2026-12-08 |
| [0002](0002-a-loom-on-a-worker-is-one-durable-object.md) | A loom on a Worker is one Durable Object: fetch is the surface, SQLite the store, the alarm the pass. Superseded in part by 0013 | 2026-12-08 |
| [0003](0003-a-loom-is-its-definition.md) | A loom is its definition: triggers on rows, no strategy, guards as expressions, definitions as data outside the engine. Superseded in part by 0006 and 0014; superseded in part by 0019 | 2026-12-08 |
| [0004](0004-what-does-the-work-is-another-loom.md) | What does the work is another loom: record triggers, private upstreams, the runner as an inner loom. Superseded in part by 0006 | 2026-12-08 |
| [0005](0005-a-weave-may-have-a-cycle.md) | A weave may have a cycle: looms may consume each other's records | 2026-12-08 |
| [0006](0006-guards-move-records.md) | Guards move records and an arriving record is placed in a state: no trigger. Supersedes parts of 0003 and 0004; superseded in part by 0007, 0008, 0013 and 0014 | 2026-12-08 |
| [0007](0007-order-does-not-decide.md) | The order of rows does not decide which edge is taken; a condition reads as `when`, `unless` or `otherwise`. Supersedes part of 0006; superseded in part by 0008, 0013 and 0014; superseded in part by 0019 | 2026-12-08 |
| [0008](0008-ways-out-of-a-state-are-a-ladder.md) | The ways out of one state are a ladder, first open wins; two open conditions are never a runtime error. Supersedes part of 0007 and 0006 | 2026-12-08 |
| [0009](0009-one-writer-per-record.md) | One writer per record, not per loom; a loom may run in many places; three properties kept so several writers stay possible. Superseded in part by 0010, 0013 and 0014 | 2026-12-08 |
| [0010](0010-a-record-sent-out-is-a-claim.md) | A record sent out is a claim: downstream verifies, truths add up, nothing is taken back. Supersedes part of 0009 | 2026-12-08 |
| [0011](0011-a-timeout-is-one-more-way-out.md) | A timeout is one more way out of a state: optional, advice only, and the engine knows no state by name. Superseded in part by 0014 | 2026-12-08 |
| [0012](0012-a-host-calls-two-things.md) | A host calls two things, `deliver` and `pass`; `pass` returns its next wake time; no fixed tick. Supersedes part of 0001; superseded in part by 0013, 0014 and 0017 | 2026-12-08 |
| [0013](0013-a-host-calls-step.md) | A host calls one thing, `step`: arrivals and the time in; what was produced, an outcome for each arrival and the next wake out. No input or output in the engine. Supersedes the two calls of 0012 and part of 0001, 0002, 0006, 0007 and 0009 | 2026-12-08 |
| [0014](0014-an-arrival-is-a-record.md) | An arrival is a record of its own and may be the input to the one record it names; nothing is copied or replaced; the host binds sources to entry states. Supersedes parts of 0003, 0006, 0007, 0009, 0011 and 0012; superseded in part by 0016 and 0018; superseded in part by 0019 | 2026-12-08 |
| [0015](0015-a-leaf-is-a-command.md) | An adapter is a loom; a leaf is a command, one record in and one out; nothing in the syntax says where it runs, each host runs it where it can. Superseded in part by 0016, 0017 and 0018 | 2026-12-08 |
| [0016](0016-a-run-declares-its-results.md) | A way out that runs an effect names the results its command may give; a broken command is `failed(effect)`; building refuses a loom that does not listen for them. Supersedes part of 0014 and 0015. Superseded by 0018 | 2026-12-08 |
| [0017](0017-where-a-command-comes-from.md) | An effect's command comes from the host document, the definition (`.sh`), or `leaves/<effect>`; exit status picks the result; a definition is data either way, so do not run a loom you do not trust. Supersedes part of 0012 and 0015; superseded in part by 0018 | 2026-12-08 |
| [0018](0018-one-start-three-verbs.md) | Records in and records out; the engine knows one state apart, the start, and nothing of a finish or a rejected state; other entry states are side channels, routed to by name; a command is contained and never a record; three verbs, `run`, `take` and `query`; one command per state; the ways out after a command are `.passed` and `.failed`; a record whose way out is not written is gone. Supersedes 0016 and part of 0014, 0015 and 0017 Superseded in part by 0019 | 2026-12-09 |
| [0019](0019-loomcode.md) | Loom is a program that reads JSON; the Rust beneath is internal. Loomcode has four parts: contact, movement, commands, fields. A record stands alone: none names another or is its input. The engine assumes only a record's `state` and reads nothing from an envelope; a command is known by a number. No record types; `gate` and `produces` are gone, `consumes` for now; side channels are declared from outside. `dev`, `ci` and `runner` are examples. Supersedes part of 0003, 0007, 0014 and 0018 | 2026-12-09 |
