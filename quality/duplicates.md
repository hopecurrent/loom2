# What is written twice

`scripts/duplicates` counts the code written twice in `crates/*/src`:
each run of at least 30 tokens and 5 lines found the same in
two places, tests apart, and the total of their tokens. `./check` fails
when that total is above the number here. The number may be lowered by
any item; it is raised by none without the owner (decision 0035, point 6).
`scripts/duplicates --write` writes this file from the tree.

total: 1235
day: 2026-12-11

## The pairs that day

28 pairs, largest first.

| tokens | one place | the other |
|---:|---|---|
| 105 | `crates/engine/src/record.rs:143-170` | `crates/host/src/serve.rs:275-297` |
| 77 | `crates/server/src/check.rs:30-42` | `crates/server/src/graph.rs:37-49` |
| 53 | `crates/server/src/sto.rs:566-573` | `crates/server/src/sto.rs:636-643` |
| 52 | `crates/engine/src/construct.rs:46-53` | `crates/engine/src/construct.rs:267-274` |
| 52 | `crates/host/src/keep.rs:80-88` | `crates/server/src/journal.rs:342-352` |
| 52 | `crates/host/src/serve.rs:318-323` | `crates/host/src/serve.rs:565-570` |
| 49 | `crates/engine/src/step.rs:605-614` | `crates/host/src/event.rs:340-349` |
| 48 | `crates/server/src/dash.rs:648-654` | `crates/server/src/dash.rs:819-825` |
| 48 | `crates/server/src/dash.rs:727-733` | `crates/server/src/http.rs:39-45` |
| 46 | `crates/engine/src/construct.rs:258-264` | `crates/engine/src/define.rs:499-506` |
| 45 | `crates/engine/src/record.rs:493-500` | `crates/engine/src/record.rs:531-538` |
| 43 | `crates/engine/src/define.rs:342-375` | `crates/engine/src/define.rs:634-646` |
| 43 | `crates/host/src/keep.rs:80-88` | `crates/worker/src/store.rs:287-297` |
| 42 | `crates/worker/src/git.rs:38-45` | `crates/worker/src/object.rs:209-216` |
| 39 | `crates/server/src/check.rs:48-54` | `crates/server/src/graph.rs:49-55` |
| 37 | `crates/tools/src/check.rs:173-180` | `crates/tools/src/check.rs:232-239` |
| 37 | `crates/tools/src/check.rs:173-180` | `crates/tools/src/check.rs:251-258` |
| 36 | `crates/host/src/serve.rs:430-437` | `crates/host/src/serve.rs:452-459` |
| 36 | `crates/server/src/events.rs:84-89` | `crates/worker/src/host.rs:734-739` |
| 36 | `crates/server/src/http.rs:64-76` | `crates/server/src/sto.rs:457-479` |
| 35 | `crates/server/src/sto.rs:107-119` | `crates/server/src/threading.rs:206-217` |
| 34 | `crates/server/src/dash.rs:208-214` | `crates/server/src/main.rs:249-255` |
| 34 | `crates/server/src/sto.rs:350-355` | `crates/worker/src/leaf.rs:124-128` |
| 33 | `crates/engine/src/define.rs:583-590` | `crates/engine/src/define.rs:611-615` |
| 32 | `crates/tools/src/check.rs:505-510` | `crates/tools/src/check.rs:534-539` |
| 31 | `crates/server/src/events.rs:69-76` | `crates/worker/src/host.rs:702-709` |
| 30 | `crates/engine/src/construct.rs:370-376` | `crates/engine/src/construct.rs:433-439` |
| 30 | `crates/server/src/events.rs:143-148` | `crates/worker/src/host.rs:608-613` |
