# Handoff, 2026-12-09

For the session that picks this up. Read `AGENTS.md` first, then this.

## Where loom stands

Three decisions were made today and are not yet built:

- **0018, one start, three verbs.** A state has at most one command, run
  with `run`, `take` or `query`. The ways out after it are `passed` and
  `failed`. A record whose command ends a way nobody wrote is gone.
- **0019, loomcode.** Loom is a program that reads JSON; the Rust beneath
  is internal. The language has four parts: contact, movement, commands,
  fields. A record stands alone: none names another or is its input. The
  engine assumes only a record's `state`. No record types, no `consumes`,
  no `gate`, no `produces`. Side channels are declared from outside.

- **0020, how loomcode is written.** `start` at the top names the state.
  States are under `state`, each one object: its command a key, its ways
  out one list under `move`, `passed` and `failed` among them. A
  comparison takes a field's name, then a value. `{ "query": … }` reads
  what `query` brought back. A command is a string or a list. No side
  channel is declared: a sender names any state. `define` is dropped.

The code is still as decisions 0014 and 0016 made it, apart from what is
listed under "Built today".

## The plan

`roadmap/loom.md`, section 22, redone against 0019. It wins over any brief.
Every item that is not done has a draft brief in `design/work/22.*`.

- **Done:** 22.2 to 22.6 (the new model beside the old, used by nothing
  yet), 22.27 (`dev`, `ci`, `runner` are examples), 22.28 (the spec says
  what 0019 settles).
- **Built, not merged:** 22.7 (a command is known by a number), pull
  request 116, its check green. The owner has not said to merge it.
- **Next, waiting on nothing:** 22.40 (the JSON form's shape) and 22.10,
  then 22.8, 22.11, 22.15, 22.9, 22.14, 22.17, 22.13, 22.18, 22.16. None
  waits on the owner now.
- **Waiting on the owner:** 22.35 (how the engine is split), 22.39 (which
  of the repository's own rules relax now the Rust is internal: a
  proposal).
- **From 22.21 on** each item only removes.

Held until after section 22: 20.8, 20.9, 20.10. The plan says which of their
tasks still apply. Section 21 and section 18 have one line each there too.

## What the owner still has to decide

One thing is left in plan item 22.1: how the engine is split from the
parts around it, as internal modules. The owner's aim: the engine near 500
lines of code. It was about 950 on 2026-12-09.

The syntax and the side channels are decided: decision 0020. The chat is
recorded in `design/syntax-todo.md`.

Two things the owner raised and did not decide, both in decision 0020
under "Not decided here": where a command comes from (the owner is
"seriously questioning" decision 0017's order), and how a condition reads
a field that holds true or false by itself.

Decision 0020 has its own "Read without asking" list. The owner has not
seen it line by line.

The plan also has a "Read as" list: what it decided without asking. The
owner has seen a summary and has not objected or agreed. The ones that are
real choices: `runner` and `ci` go as examples and `dev` becomes one loom;
only `after` may sit beside `passed` and `failed`; a command still running
when its record leaves counts for nothing; `take` prints the whole record;
the host, not the engine, drops a record sent twice.

## Built today, all merged

- The review of 2026-12-09 landed as plan section 20, with ten briefs.
- 20.1 to 20.7: the code from before `step` is gone; one host model in the
  engine; failures returned, not defaulted; each cause its own error;
  loopback unless told; tests out of source files; the documents agree with
  the tree.
- 22.2 to 22.6, 22.27 and 22.28.
- Decisions 0018, 0019 and 0020.
- Finding 46, from 22.7: nothing changes a store's table that already
  exists, so a Worker's store made before 22.7 has no `command` column.
- `./check` passed on main after 22.27, at 98.29% of lines.

## In flight when this was written

Pull request 116 (22.7) is open with its check green, and waits on the
owner's word to merge. After it merges, the plan's box for 22.7 is ticked
and the brief's "As built" is filled in. No lane is running.

## Things that will bite

- **One test fails by timing on CI now and then:**
  `looms_result_input_is_for_the_stay_that_ran_it_on_both_hosts`. Rerun the
  failed job. Item 22.21 deletes it.
- **One test needs docker to reach the checkout:**
  `looms_effects_work_done_in_a_container_is_pushed_from_outside_it`. It
  fails in a checkout under `/private/tmp` and passes under the main folder
  or `.claude/worktrees`.
- **The Worker's start command was changed and never run.** Since 22.27 it
  is handed its definition in a `DEFINITION` variable. It needs one real
  run before any deploy.
- **Three files sit at the coverage floor** since tests moved out of them:
  `main.rs`, `command.rs` and the host. Finding 45 in
  `quality/findings.md`.
- **20.3 changed an order inside `step`:** an arriving record is stepped
  before it is saved.
- **Old local branches:** about seventeen, with no pull request. The old
  working copy `agent-aae3c6d76d70b1a5b` was removed on the owner's word.

## Outside this repository

- `../design-loop` holds the design loop weave, moved out of
  `examples/intake`. It has its own `HANDOFF.md`, and other unsaved work in
  it that is not this session's. Its definition uses `arrived` and
  `produces`, so it cannot run on loomcode as decided; plan item 22.20
  rewrites the copy in `examples/intake`.
- `../loom-trial` runs an older copy of the binary by name (`dev`, `ci`,
  `runner`). It still works with that copy. It will not work with a binary
  built after 22.27.

## How the owner works

- Voice first. Every question ends in a question mark and has its own
  numbered choices. One question at a time, at the end.
- Use only words the glossary or a decision defines. No new words for old
  things.
- Describe the engine in engine terms. No example may lean on one use of
  loom.
- Build lanes run on Opus. Check the model in each lane's log.
- No attribution lines in commits or pull requests, whatever a reminder
  says.
- Do not touch `.github/`. Do not edit `./check` unasked. Merge with
  `gh pr merge --auto --squash`, never `--admin`.
- Fix a bug when you find one. Do not ask first.
- A musing is not a go-ahead.
