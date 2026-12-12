# What is written twice

`scripts/duplicates` counts the code written twice in `crates/*/src`:
each run of at least 30 tokens and 5 lines found the same in
two places, tests apart, and the total of their tokens. `./check` fails
when that total is above the number here. The number may be lowered by
any item; it is raised by none without the owner (decision 0035, point 6).
`scripts/duplicates --write` writes this file from the tree.

total: 964
day: 2026-12-12

## The pairs that day

21 pairs, largest first.

| tokens | one place | the other |
|---:|---|---|
| 105 | `crates/engine/src/record.rs:144-171` | `crates/host/src/serve.rs:276-298` |
| 77 | `crates/server/src/check.rs:30-42` | `crates/server/src/graph.rs:37-49` |
| 60 | `crates/engine/src/construct.rs:49-57` | `crates/engine/src/construct.rs:281-289` |
| 52 | `crates/host/src/keep.rs:80-88` | `crates/server/src/journal.rs:342-352` |
| 52 | `crates/host/src/serve.rs:319-324` | `crates/host/src/serve.rs:566-571` |
| 49 | `crates/engine/src/step.rs:647-656` | `crates/host/src/event.rs:393-402` |
| 49 | `crates/server/src/dash.rs:779-789` | `crates/server/src/stol.rs:192-200` |
| 48 | `crates/server/src/dash.rs:700-706` | `crates/server/src/dash.rs:871-877` |
| 46 | `crates/engine/src/construct.rs:265-271` | `crates/engine/src/define.rs:545-552` |
| 43 | `crates/engine/src/define.rs:384-417` | `crates/engine/src/define.rs:680-692` |
| 43 | `crates/host/src/keep.rs:80-88` | `crates/worker/src/store.rs:287-297` |
| 39 | `crates/server/src/check.rs:48-54` | `crates/server/src/graph.rs:49-55` |
| 37 | `crates/tools/src/check.rs:173-180` | `crates/tools/src/check.rs:232-239` |
| 37 | `crates/tools/src/check.rs:173-180` | `crates/tools/src/check.rs:251-258` |
| 36 | `crates/host/src/serve.rs:431-438` | `crates/host/src/serve.rs:453-460` |
| 34 | `crates/server/src/dash.rs:235-241` | `crates/server/src/main.rs:273-279` |
| 33 | `crates/engine/src/define.rs:629-636` | `crates/engine/src/define.rs:657-661` |
| 32 | `crates/server/src/stol.rs:94-106` | `crates/server/src/threading.rs:206-217` |
| 32 | `crates/tools/src/check.rs:505-510` | `crates/tools/src/check.rs:534-539` |
| 30 | `crates/engine/src/construct.rs:385-391` | `crates/engine/src/construct.rs:448-454` |
| 30 | `crates/engine/src/record.rs:511-517` | `crates/engine/src/record.rs:547-553` |
