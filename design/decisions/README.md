# Decisions

Append-only. A decision that changes gets a new file that supersedes the old one.

| # | decision | date |
|---|---|---|
| [0001](0001-records-move-in-loop-passes.md) | Records move in loop passes, on a tick, not inside the request that delivers them | 2026-12-08 |
| [0002](0002-a-loom-on-a-worker-is-one-durable-object.md) | A loom on a Worker is one Durable Object: fetch is the surface, SQLite the store, the alarm the pass | 2026-12-08 |
| [0003](0003-a-loom-is-its-definition.md) | A loom is its definition: triggers on rows, no strategy, guards as expressions, definitions as data outside the engine | 2026-12-08 |
| [0004](0004-what-does-the-work-is-another-loom.md) | What does the work is another loom: record triggers, private upstreams, the runner as an inner loom | 2026-12-08 |
| [0005](0005-a-weave-may-have-a-cycle.md) | A weave may have a cycle: looms may consume each other's records | 2026-12-08 |
| [0006](0006-guards-move-records.md) | Guards move records and an arriving record is placed in a state: no trigger. Supersedes parts of 0003 and 0004 | 2026-12-08 |
| [0007](0007-order-does-not-decide.md) | The order of rows does not decide which edge is taken; a condition reads as `when`, `unless` or `otherwise` | 2026-12-08 |
| [0008](0008-ways-out-of-a-state-are-a-ladder.md) | The ways out of one state are a ladder, first open wins; two open conditions are never a runtime error | 2026-12-08 |
| [0009](0009-one-writer-per-record.md) | One writer per record, not per loom; a loom may run in many places; three properties kept so several writers stay possible | 2026-12-08 |
| [0010](0010-a-record-sent-out-is-a-claim.md) | A record sent out is a claim: downstream verifies, truths add up, nothing is taken back | 2026-12-08 |
| [0011](0011-a-timeout-is-one-more-way-out.md) | A timeout is one more way out of a state: optional, advice only, and the engine knows no state by name | 2026-12-08 |
| [0012](0012-a-host-calls-two-things.md) | A host calls two things, `deliver` and `pass`; `pass` answers its next wake time; no fixed tick | 2026-12-08 |
| [0013](0013-a-host-calls-step.md) | A host calls one thing, `step`: arrivals and the time in; what was produced, answers and the next wake out. No input or output in the engine | 2026-12-08 |
| [0014](0014-an-arrival-is-a-record.md) | An arrival is a record of its own and may be the input to the one record it names; nothing is copied or replaced; the host binds sources to entry states. Supersedes parts of 0006 | 2026-12-08 |
| [0015](0015-a-leaf-is-a-command.md) | An adapter is a loom; a leaf is a command, one record in and one out; nothing in the syntax says where it runs, each host runs it where it can | 2026-12-08 |
| [0016](0016-a-run-declares-its-answers.md) | A way out that runs an effect names the answers its command may give; a broken command is `failed(effect)`; building refuses a loom that does not listen for them | 2026-12-08 |
| [0017](0017-where-a-command-comes-from.md) | An effect's command comes from the host document, the definition (`.sh`), or `leaves/<effect>`; exit status picks the answer; a definition is data either way, so do not run a loom you do not trust | 2026-12-08 |
