# Handoff, 2026-12-09

For the session that picks this up. Read `AGENTS.md` first, then this.

## Where loom stands

Two decisions were made today and are not yet built:

- **0018, one start, three verbs.** A state has at most one command, run
  with `run`, `take` or `query`. The ways out after it are `passed` and
  `failed`. A record whose command ends a way nobody wrote is gone.
- **0019, loomcode.** Loom is a program that reads JSON; the Rust beneath
  is internal. The language has four parts: contact, movement, commands,
  fields. A record stands alone: none names another or is its input. The
  engine assumes only a record's `state`. No record types, no `consumes`,
  no `gate`, no `produces`. Side channels are declared from outside.

The code is still as decisions 0014 and 0016 made it, apart from what is
listed under "Built today".

## The plan

`roadmap/loom.md`, section 22, redone against 0019. It wins over any brief.
Every item that is not done has a draft brief in `design/work/22.*`.

- **Done:** 22.2 to 22.6 (the new model beside the old, used by nothing
  yet), 22.27 (`dev`, `ci`, `runner` are examples).
- **Next, waiting on nothing:** 22.28 (the spec), then 22.7 (a command is
  known by a number), then 22.10, 22.8, 22.11, 22.15, 22.16.
- **Waiting on the owner:** 22.9, 22.13, 22.14, 22.17 (the syntax), 22.18
  (side channels), 22.35 (how the engine is split), 22.39 (which of the
  repository's own rules relax now the Rust is internal: a proposal).
- **From 22.21 on** each item only removes.

Held until after section 22: 20.8, 20.9, 20.10. The plan says which of their
tasks still apply. Section 21 and section 18 have one line each there too.

## What the owner still has to decide

Three things, all in plan item 22.1:

1. The syntax. See `design/syntax-todo.md`. Start there.
2. How a side channel is declared and named. In the same file.
3. How the engine is split from the parts around it, as internal modules.
   The owner's aim: the engine near 500 lines of code. It was about 950 on
   2026-12-09.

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
- 22.2 to 22.6, and 22.27.
- Decisions 0018 and 0019.
- `./check` passed on main after 22.27, at 98.29% of lines.

## In flight when this was written

- A lane on 22.28 was told to open its pull request and stop. Look for a
  branch `work/22.28-*` and a pull request before starting it again.
- 22.7 was not started.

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
- **An old working copy has unsaved changes:**
  `.claude/worktrees/agent-aae3c6d76d70b1a5b`, branch
  `work/14.4-loop-reads-triggers`, five files. Nobody has claimed it. There
  are also seventeen old local branches with no pull request.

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
