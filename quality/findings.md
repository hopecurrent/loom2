# Findings

Every problem found in this repository that is not yet fixed, and every one
that was. One row each. A session that finds something while doing other work
appends a row here and goes on with its own task.

## How to add one

- Append a row at the bottom of the table. Take the next number.
- Change no other row, except to fill in `goes to` or `state` for a finding
  your own commit settles.
- **where** is a path and the item's name, not a line number.
- **how known** is one of: `read` (you opened the file and read it), `ran`
  (a command showed it; say which), `suspected` (you did not confirm it).
- **goes to** is the plan item or task that fixes it, or `—` when none does
  yet. A finding with `—` is what the next plan section is written from.
- **state** is `open`, `fixed` with the commit, or `dismissed` with the
  reason in one clause.
- Before adding, search this file for the path: a finding already here gets
  no second row.

The smells named in **kind** are the ones in the org spec's
`tools/REVIEW-BRIEF.md`.

## The findings

| # | found | kind | where | what is wrong | how known | goes to | state |
|---|---|---|---|---|---|---|---|
| 1 | 2026-12-09, review | survivor | `crates/core/src/walk.rs` `walk()`, `crates/core/src/types.rs` `WalkResult` | The gate from before `step` still compiles; outside tests only the envelope gate in `http.rs` and `FileStore` call it | read | 20.1.m | fixed, #95 |
| 2 | 2026-12-09, review | survivor | `crates/server/src/http.rs` `EnvelopeView`, `ALLOW_ALL`, `ungated`, `store`, `store_with`, `Store`, `router` | An in-memory store gated by `walk()`; the real host implements `Records` over the engine and passes a table that allows everything | read | 20.1.b, 20.1.f | fixed, #95 |
| 3 | 2026-12-09, review | survivor | `crates/server/src/store.rs` `FileStore` | Nothing outside its own tests uses it; `journal.rs` is the store that is used | read | 20.1.a | fixed, #95 |
| 4 | 2026-12-09, review | survivor | `crates/server/src/weave.rs`, `Records::submit` | Takes a `_table` parameter it does not read | read | 20.1.c | fixed, #95 |
| 5 | 2026-12-09, review | survivor | `crates/engine/src/failure.rs` `FailurePolicy`, `DefaultPolicy`, `Action`, `InputError` | Public and tested, called by nothing else | ran: `grep -rw` for each name over `crates/` | 20.1.g | fixed, #95 |
| 6 | 2026-12-09, review | survivor | `crates/server/src/wiring.rs` `check_wiring`, `WiringManifest` | Public and tested, called by nothing else | ran: `grep -rw` over `crates/` | 20.1.h | fixed, #95 |
| 7 | 2026-12-09, review | survivor | `crates/server/src/lib.rs` | Re-exports the engine's `construct`, `define` and `failure` "as they were before the engine was its own crate" | read | 20.1.l | fixed, #95 |
| 8 | 2026-12-09, review | sentinel | `crates/core/src/types.rs` `Transition` | `"*"` is a wildcard and `to: None` means "this row is an error"; both exist for `walk()` | read | 20.1.n | fixed, #95 |
| 9 | 2026-12-09, review | twin | `crates/server/src/command.rs` and `crates/worker/src/leaf.rs`: `Leaf`, `Leaves`, `DEFAULT_LIMIT` | Each host defines its own; one keeps a `Vec`, the other a `BTreeMap` | read | 20.2 | fixed, #96 |
| 10 | 2026-12-09, review | twin | `crates/server/src/host.rs` `HostDocument`, `crates/worker/src/host.rs` `Document` | The host document is parsed twice; the Worker's copy keeps `_port` and `_data` only so the keys parse | read | 20.2.e, 20.2.f | fixed, #96 |
| 11 | 2026-12-09, review | silent-default | `crates/server/src/domains/dev.rs` `DEV_TABLE` | A definition that does not build gives an empty table | read | 20.3, 20.1.k | fixed, #95 |
| 12 | 2026-12-09, review | silent-default | `crates/engine/src/record.rs` `envelope_of` | A record that cannot be written as JSON is produced as `null` | read | 20.3 | fixed, #97 |
| 13 | 2026-12-09, review | wrong-message | `crates/engine/src/step.rs` `Engine::step` | A type the loom does not consume is refused with "no transition from X on event X" | read | 20.4.a | fixed, #93 |
| 14 | 2026-12-09, review | wrong-message | `crates/engine/src/serve.rs` `verdict` | A store that cannot write is returned as `SubmitError::Gate` with a `record store:` prefix; there is no variant for it | read | 20.4.b | fixed, #93 |
| 15 | 2026-12-09, review | open-door | `crates/server/src/main.rs` `run` | The host listens on `0.0.0.0`; `POST /records` and `POST /notify` check no caller, and a host runs the commands a definition names | read; no check on the caller found by `grep -riE "authoriz\|bearer\|token"` over `crates/server/src` | 20.5; who may send is 18.2 | fixed, #92: loopback unless told; who may send is still 18.2 |
| 16 | 2026-12-09, review | house-rule | twelve files under `crates/*/src` (listed in the 20.6 brief) | Inline `#[cfg(test)] mod tests { … }` bodies, against `AGENTS.md`; `main.rs` is 222 lines of code and 546 of tests | ran: `grep -rn "cfg(test)" crates/*/src` | 20.6 | fixed, #98 |
| 17 | 2026-12-09, review | stale-claim | `AGENTS.md` | Names `tools/start-worker.sh`, `tools/worker-status.sh` and `walk/tests.rs`, none of which exist; says the decisions README "says None yet" when it lists seventeen; says `main.rs` is at 0% coverage; lists crates that were planned and not made | ran: `ls`, read | 20.7.a, after 20.1.a and 20.6.h: `walk/tests.rs` is what is left | fixed, #98 |
| 18 | 2026-12-09, review | stale-claim | `README.md`, Quick start | "91 tests, all passing"; there are about 440 | ran: count of `#[test]` and `#[tokio::test]` | 20.7 | fixed, #94 |
| 19 | 2026-12-09, review | stale-claim | `roadmap/a-working-loom.md`, `construction-and-errors.md`, `coverage.md` | `roadmap/loom.md` says it replaces them; they are still there and do not say so | read | 20.7 | fixed, #94 |
| 20 | 2026-12-09, review | stale-claim | `design/seams/` | Holds `core.md` only; `AGENTS.md` says it says what each part owns | ran: `ls` | 20.7 | fixed, #94 |
| 21 | 2026-12-09, review | rename-scar | `README.md`, `crates/core/src/walk.rs`, `crates/engine/src/construct.rs`, `crates/worker/src/leaf.rs` | Sentences broken by the rename of "answer": "An reply with no entry state", "each is replied to differently", "when docker replies", "which may result", "An result bound to none" | read | 20.8 | open |
| 22 | 2026-12-09, review | essay | `crates/engine/src/step.rs` `Engine::step`, and the docs of `record.rs`, `store.rs`, `types.rs` | One rule (`LOOM-input` and others) is explained in many places; `Engine::step` carries seventy lines | read | 20.9 | open |
| 23 | 2026-12-09, review | essay | `crates/engine/src/define.rs`, module header | A 112-line reference for the definition format sits in a doc comment | read (by the subagent) | 20.9.f, waits on the owner | open |
| 24 | 2026-12-09, review | vague-name | private helpers in fourteen files under `crates/*/src` | Functions named `kept`, `sent`, `found`, `polls`, `same`, `one` and the like | read | renamed 2026-12-09, not yet committed | open |
| 25 | 2026-12-09, review | vague-name | public API: `Arrival::handed`, `serve::news`, `serve::as_it_stands`, `weave::refused`, `Leaves::of`, `HostDocument::over`, the Worker host's `ended`, `finished`, `starts`, `polls` | The same naming, in public items the tests use; left for the owner to decide | read | — | open |
| 26 | 2026-12-09, review | sentinel | `crates/core/src/types.rs` `Guard` | Returns `Option<String>` where `Some` is the failure; the specification requires that shape (`LOOM-guard`) | read | 20.10.a, waits on the owner | open |
| 27 | 2026-12-09, review | confession | `crates/engine/src/step.rs` `Engine::step` | `place()` is called twice for each arrival, "once to be saved and once to be stepped" | read | 20.10 | open |
| 28 | 2026-12-09, review | efficiency | `crates/engine/src/store.rs` `MemoryStore::append` | Scans every produced envelope for each one appended | read; not measured | 20.10 | open |
| 29 | 2026-12-09, review | sentinel | `crates/engine/src/record.rs` `envelope_of` | Tuple parameters `(since, now)` and `(input, names)` group unrelated arguments | read | 20.10 | open |
| 30 | 2026-12-09, review | duplication | `crates/engine/src/define/document.rs` `laid_out`, `read_node`, `write_node` | A hand-written JSON reader and printer | read | 20.10 | open |
| 31 | 2026-12-09, review | sentinel | host code in `crates/server/src` and `crates/worker/src` | Many errors are `Result<_, String>` | read | 20.10 lists them; no item changes them | open |
| 32 | 2026-12-09, subagent | silent-default | `crates/engine/src/serve.rs` `as_it_stands` | A held record that cannot be written as JSON is served as `null` | read | 20.3.d | open |
| 33 | 2026-12-09, subagent | silent-default | `crates/worker/src/host.rs` `Host::polls` | `cursor(endpoint).unwrap_or(0)` hides a store error, and the upstream is then asked from 0 | read | 20.3.g | fixed, #140 |
| 34 | 2026-12-09, subagent | silent-default | `crates/server/src/weave.rs`, the function that serves the router | `let _ = axum::serve(…)` drops a listener error; the loom would go on stepping and serve nothing | suspected; depends on what this axum version returns | — | open |
| 35 | 2026-12-09, subagent | silent-default | `crates/worker/src/upstream.rs` | A failed manifest fetch or poll becomes an empty poll with no trace, against the README's "Nothing fails quietly" | read that the error is dropped; suspected that nothing else reports it | 22.37 | fixed, #140 |
| 36 | 2026-12-09, subagent | silent-default | `crates/server/src/command.rs` `run` | `serde_json::to_vec(effect).unwrap_or_default()` would hand a command empty stdin; it cannot fail for an `Envelope` | read | 20.3 | open |
| 37 | 2026-12-09, subagent | design | `crates/engine/src/step.rs`, after 20.3.b | A record that cannot be written stays due and fails every later step; it may want setting aside instead | suspected | — | open |
| 38 | 2026-12-09, subagent | twin | `crates/worker/src/host.rs` `Document` | It denies unknown fields, so a host document with 20.5's new `listen` key is refused by the Worker | read | 20.5.b | fixed, #92 |
| 39 | 2026-12-09, subagent | stale-claim | `AGENTS.md`, "The parts" | Says `crates/server` holds "wiring" and "the domain tables"; both go in 20.1 | read | 20.7.a | fixed, #98 |
| 40 | 2026-12-09, subagent | stale-claim | `design/seams/core.md` | Names tests as `walk::tests::…` and quotes `walk()`'s message | read | 20.1.m, 20.6.c | fixed, #95 |
| 41 | 2026-12-09, subagent | rename-scar | `design/glossary.md`, **names** and **failure kind** | Uses "reply", a word the same glossary retires for a result | read | — | open |
| 42 | 2026-12-09, review | stale-claim | `specs/loom.md`, the concept table | A transition is "a row in a DFA table: from, event, guard, to, effects"; after 20.1.n a row always has a target and `"*"` means nothing | read | — | open |
| 43 | 2026-12-09, 20.1 | stale-claim | `AGENTS.md`, "The parts" | Says `crates/core` holds `walk()`, which 20.1.m deleted; `way_out()` is the table's reader | read | 20.6 | fixed, #98 |
| 44 | 2026-12-09, 20.1 | stale-claim | `crates/core/src/guard.rs` `all`, `any`, `not` | Each doc comment says "Stub — panics. A worker will implement this." above a body that returns a value | read | 20.6 | fixed, #98 |
| 45 | 2026-12-09, 20.6 | stale-claim | `AGENTS.md`, "Rules of this repo"; `crates/server/src/main.rs`, `command.rs`, `domains/dev.rs` | The line coverage of a file counted its inline tests. With them moved out, `main.rs` is at 92.94% of lines, not the 95% `AGENTS.md` gives, and `command.rs` (93.06%) and `domains/dev.rs` (93.48%) sit at the 93% floor | ran: `./check`, the per-file table | — | open |
| 46 | 2026-12-09, 22.7 | gap | `crates/worker/src/store.rs` `SCHEMA` | Each table is made with `CREATE TABLE IF NOT EXISTS` and nothing alters one that is there: a Durable Object whose `records` table was made before 22.7 has no `command` column, and its first save after the upgrade fails. Nothing migrates a store's tables | read | — | open |
| 47 | 2026-12-09, 22.10 | gap | `crates/engine/src/construct.rs` `Timeout`, `check_beside_commands`; `crates/core/src/types.rs` `Transition` | An `after` is a row with a guard and no ending, as a `when` is, and a `Timeout` names only its state, not its row. So `Loom::new` cannot tell which row beside a command is the timeout: it reads as many guarded rows as the state has timeouts as the timeouts, the last ones written. A `when` written where an `after` is would build, and the refusal of one too many may name the `after` and not the `when`. Brief 22.10 says a timeout is not a row; in the tree it is both | read | — | open |
| 48 | 2026-12-09, 22.15 | gap | `crates/engine/src/host.rs` `Leaves::completed`; `crates/server/src/weave.rs` `start` | `start` completes every leaf the host document gives as if it were an effect's: a leaf that writes only a `limit` for a state's command line, with no `leaves/<line>` file, has no command, and the host refuses to start, though `Leaves::for_line` would run the line with that limit (R8) | read | 22.21 | fixed, 22.21.a |
| 49 | 2026-12-09, 22.40 | gap | `crates/worker/src/object.rs`, the table of variables; `crates/worker/wrangler.jsonc`, `wrangler.runner.jsonc` | A definition has no name now (decision 0020), and a Worker names its loom after the first label of `ENDPOINT` (`loom_worker::host::name_of`), as no variable says the name. The table of variables does not say so, and there is no variable to name the loom otherwise: on a custom domain, or at an address such as `127.0.0.1`, the name is that label | read | — | open |
| 50 | 2026-12-09, 22.40 | gap | `crates/engine/src/define.rs` `Definition::to_json`; `crates/core/src/expr.rs` `Expr::Literal` | Since a value is written only on the right of a comparison (decision 0020), an expression built in Rust with a value standing alone, `.when(Expr::literal(true))`, or a value on the left, cannot be written. `to_json` then writes an empty string and says nothing, where its comment says the document is always written | read | — | open |
| 51 | 2026-12-10, 22.11 | gap | `crates/worker/src/host.rs` `Host`; `crates/worker/src/object.rs` | The Worker's host never tells `step` how a command ended, so `Stepped.gone` is always empty there and it writes no line for a record that is gone. `host.rs` is plain Rust with no `console_log!` (only `object.rs` has the `worker` crate), so the line belongs with the Worker's endings, in `object.rs` | read | 22.16 | fixed, #129 |

## Not yet looked at

The review of 2026-12-09 read `crates/core` and `crates/engine` closely and
`crates/server` and `crates/worker` in outline. Nobody has reviewed these, so
the table says nothing about them:

- the test suites under `crates/*/tests/`
- `scripts/work`, `scripts/work-inside` and `containers/`
- `crates/worker/runner/index.js`
- what the journal and the SQL store do when the host stops mid-write
- the tasks in `crates/server/src/weave.rs` running at once
- the dependencies in `Cargo.lock`
| 52 | 2026-12-10, 22.17 | break | `crates/engine/tests/document.rs`, `crates/engine/tests/command.rs` | `main` is red after #125 (22.14) and #126 (22.9) merged one after the other: each test was written against `main` without the other, so a guard is called with four arguments where 22.9 made it five, and a `Started.line` is a `String` where 22.14 made it a `Line`. Neither pull request's check saw the other | ran: `cargo nextest run -p loom-engine`, and the `check` run on `main` for #126 | 22.17 | fixed, 22.17 |
| 53 | 2026-12-10, 22.17 | stale-claim | `crates/worker/src/object.rs`, the table of variables, `SOURCES` | Its "when it is left out" column says every record is refused; since 22.17 a posted or polled record bound to no state is placed at the start, on the Worker as on the native host. Not changed here because 22.16 is editing that file | read | 22.37 | fixed, #140 |
| 54 | 2026-12-10, 22.17 | stale-claim | `design/glossary.md`, **entry state** and **loom** and **definition** | They say a definition names its entry states and a host given no host document binds a posted record to the only one. After 22.17 a definition names one start (decisions 0018 point 2, 0020 points 2 and 8), a binding may name any state the loom has, and a record bound to none is placed at the start; the glossary has no row for **start** | read | — | open |
| 55 | 2026-12-10, 22.16 | gap | `quality/findings.md`, rows 52 to 54 | They were appended at the end of the file, below "Not yet looked at", and not at the bottom of the table, so the table ends at 51 and the three rows render as a table of their own under the list. This row follows them so that the next number is plain | read | — | open |
| 56 | 2026-12-10, 22.18 | stale-claim | `crates/worker/src/host.rs` `Config::read`, its doc comment on `sources` | It says an empty `SOURCES` "binds nothing: every record is refused"; since 22.17 a posted or polled record bound to no state is placed at the start, and since 22.18 a sender may name any state. The same claim as row 53, in the other file | read | 22.37 | fixed, #140 |
| 57 | 2026-12-10, 22.19 | stale-claim | `README.md`, "Run it yourself" and the sections on the runner; `design/hosts.md`, the table's "you start it with" row | They start three looms with `examples/ci.json` and `examples/runner.json` and describe leases, `worked` and the runner's host; 22.19 deleted those files, and `dev` is one loom that takes `work` and runs `check`. Not in 22.19's `touches` | read | 22.26 | open |
| 58 | 2026-12-10, 22.19 | break | `containers/runner/Dockerfile` | `crates/worker/wrangler.jsonc` now binds `check` to `scripts/check` and runs it in this image, which copies only `scripts/work` and `scripts/work-inside`: `check` would fail in a container on a Worker. Its comment also names `crates/worker/wrangler.runner.jsonc`, which 22.19 deleted, and the runner's `work` effect. Not in 22.19's `touches` | read | — | open |
| 59 | 2026-12-10, 22.19 | stale-claim | `scripts/work-inside`, its header | It says it is handed "the lease"; since 22.19 `scripts/work` hands it the record, the piece of work. `scripts/work` still writes `runner` as the commit author when git knows none | read | 22.26 | open |
| 60 | 2026-12-10, 22.19 | stale-claim | `AGENTS.md`, "The parts", `examples/` | It says `examples/` holds the dev, ci and runner looms; since 22.19 it holds `dev` and `intake` | read | 22.26 | open |
| 61 | 2026-12-10, 22.19 | gap | `crates/engine/src/define/document.rs`, `Definition::to_json` | A definition that produces nothing is written with `"produces": []`, so a definition in the form of decisions 0020 and 0021 cannot be checked in as the JSON form writes it to the letter; `crates/server/tests/definition-json.rs` checks `examples/definitions/dev.json` by its round trip alone | ran: `Definition::from_json(dev).to_json()` | 22.32 | open |
| 62 | 2026-12-10, 22.21 | stale-claim | `containers/command/Dockerfile`, its header; `containers/command/loom-command`, its header | They say a container is started for "one effect", is handed "the effect's record", and that "an effect's command" is handed the effect envelope; since 22.21 a container runs only a state's command, by its number, and is handed the record. Not in 22.21's `touches` | read | 22.26 | open |
| 63 | 2026-12-10, 22.23 | stale-claim | `crates/engine/src/host.rs` `Leaves::effects`, `Leaves::with`, `Leaves::bound`, `Leaves::of` | The leaves are named by "effect", and `Leaves::effects()` iterates their names; since 22.23 nothing runs an effect, and a leaf is found for a state's command by its name. `effects()` is also what 22.23's "Done when" grep for `\.effects\b` still finds, in `crates/server/src/main.rs` and four tests. Not in 22.23's `touches` | ran: the "Done when" grep | — | open |
| 64 | 2026-12-10, 22.36 | stale-claim | `README.md`, the host document example and the paragraph on notifying | The README writes `"notify"` in a host document and says a loom notifies its downstreams with `POST /notify`; since 22.36 `notify` is a key a host document does not know, and neither host serves `/notify`. Not in 22.36's `touches` | read | 22.26 | open |
| 65 | 2026-12-10, 22.37 | stale-claim | `README.md`, the host document example, the paragraphs on sources and on an upstream that is retried, and the flags; `AGENTS.md`, "Build and check" and "The parts" | They write `"upstreams"` and `"poll"` in a host document, say a loom polls its upstreams, and name `--poll-ms`; since 22.37 neither key is one a host document knows, no host polls, and `--poll-ms` is not a flag. Not in 22.37's `touches` | read | 22.26 | open |
| 66 | 2026-12-10, 22.29 | survivor | `crates/server/Cargo.toml`, `reqwest` under `[dependencies]` | Since 22.37 took out the native poller, only the binary's tests (`src/main/tests.rs`) and the integration tests use `reqwest`; `cargo clippy --workspace --lib --bins` warns that it is an unused dependency. It belongs under `[dev-dependencies]`. Not in 22.29's `touches` | ran: `cargo clippy --workspace --lib --bins -- -D warnings` | — | open |
