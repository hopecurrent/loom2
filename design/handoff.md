# Handoff, 2026-12-10

For the session that picks this up. Read `AGENTS.md` first, then this.

## Where loom stands

Loomcode is built. The tree is what decisions 0018 to 0021 say, on both
hosts, and everything those decisions remove is removed.

- **0018, one start, three verbs.** A state has at most one command, run
  with `run`, `take` or `query`. The ways out after it are `passed` and
  `failed`. A record whose command ends a way nobody wrote is gone.
- **0019, loomcode.** Loom is a program that reads JSON; the Rust beneath
  is internal. A record stands alone. The engine assumes only a record's
  `state`.
- **0020, how loomcode is written.** `start` at the top names the state.
  States are under `state`, each one object: its command a key, its ways
  out one list under `move`. A comparison takes a field's name, then a
  value. `{ "query": … }` reads what `query` brought back. A command is a
  string or a list. A sender names any state:
  `POST /records?state=<state>`.
- **0021.** `passed`, `failed` and `otherwise` hold the state the way out
  goes to. `go` is written beside `when` and `after`.

The two examples are the whole language in use:
`examples/definitions/dev.json` and `examples/intake/intake.json`.
`crates/engine/tests/language.rs` holds the words: the keys the reader
reads and the writer writes are those of 0020 and 0021 and no others.

What a host does now: `POST /records` places a record at the start, or in
the state the sender names, and replies 201 with `{"id": "1"}`, an ID the
store hands out. The same post sent again gets the same reply and is
not placed twice. `GET /held` serves every record, each as
`{"id": …, "record": …}`. Nothing else is served. No upstream is polled,
no downstream is notified, nothing is produced.

## The plan

`roadmap/loom.md`, section 22. It wins over any brief. Every brief that is
done has an "As built" that says where it differs from what was asked.

- **Done:** everything in section 22 up to and including 22.24, all on
  2026-12-10 (pull requests 116 to 151). That is the new model (22.7 to
  22.18, 22.40), the two examples (22.19, 22.20), the twelve removals
  (22.21 to 22.23, 22.29 to 22.34, 22.36 to 22.38) and the note on a store
  saved before (22.24).
- **Waiting on the owner:** 22.35 (how the engine is split and counted),
  then 22.39 (which of the repository's own rules relax now the Rust is
  internal: a proposal).
- **Behind those two, waiting on nothing else:** 22.25 (the spec says the
  rest) and 22.26 (the docs say what was built).

Held until after section 22: 20.8, 20.9, 20.10. The plan says which of
their tasks still apply.

## What the owner still has to decide

1. **How the engine is split** (plan item 22.1, Q3; 22.35 waits on it).
   The owner's aim: the engine near 500 lines of code. Count it again
   before asking: the removals took about 16,000 lines of Rust out of the
   workspace and the old count of 950 no longer holds.
2. **Where a command comes from.** The owner is "seriously questioning"
   decision 0017's order. Decision 0020, "Not decided here".
3. **How a condition reads a field that holds true or false by itself.**
   The same place.

Decision 0020 has its own "Read without asking" list, and the plan has a
"Read as" list. The owner has seen a summary of each and has not objected
or agreed line by line. One was confirmed on 2026-12-10: how a list
command is looked up ("lgtm", recorded in 22.14's brief).

Choices workers made today that the owner has not seen, each in its
brief's "As built":

- A post is answered with the store's ID, not the ID the post carried (22.34).
- A post's ID is kept only once its record is held, so a refused
  record can be sent again (22.34).
- A post with a `type` nothing knows is placed at the start, where it was
  refused before (22.31).
- A way out's `run`, `consumes`, `posted`, `upstreams`, `poll`, `notify`
  and the other removed keys are read errors that list the keys there
  are; none is skipped quietly.
- `scripts/work` exits 1, before it pushes, when a red test is still red
  (22.19).

## Things that will bite

- **The docs are far behind the code.** `README.md`, `design/glossary.md`,
  `design/hosts.md`, `guides/` and `AGENTS.md` "The parts" still describe
  three looms, record types, polling and notifying. `specs/loom.md` still
  has ids for removed things. That is 22.25 and 22.26, which sit behind
  the owner's two items. Findings 54, 57, 60, 62, 64, 65, 68 and 70 list
  the places. Until then, trust the decisions, the examples and the tests.
- **The Worker has never run.** `crates/worker/src/object.rs`,
  `crates/worker/runner/index.js` and the images under `containers/` were
  compiled or syntax-checked, never run, through every change since
  22.16. The runner image was edited today and not built. One real run
  under `wrangler dev` is owed before any deploy. Nothing is deployed.
- **A store saved before 2026-12-10 does not open** (22.24; the README
  says to remove it). No code changes a Worker's tables that already
  exist: findings 46 and 69.
- **The native host has a crash window** (22.34): killed between a step's
  saves and the line that keeps the post's ID, it holds the record
  and will place the same post a second time.
- **Open findings that are real gaps,** in `quality/findings.md`: 47 (a
  `when` where only `after` may stand beside a command would build), 49
  (a Worker takes its name from the first label of `ENDPOINT`, said
  nowhere), 50 (`Definition::to_json` can return an empty string
  quietly), 45 (files near the coverage floor), 55 (three rows of the
  findings table sit below it).
- **GitHub issues are turned off on the repository.** The owner asked for
  issues for today's tasks; none could be filed, and the setting was left
  alone. The briefs' task lists stood in.
- **One test needs docker to reach the checkout:**
  `looms_effects_work_done_in_a_container_is_pushed_from_outside_it`. It
  fails in a checkout under `/private/tmp` and passes under the main
  folder or `.claude/worktrees`.
- **Two pull requests that each pass alone can break `main`** when they
  touch the same tests; it happened once today. A lane fetches right
  before it sets the merge, and merges `main` in and runs `./check` again
  if `main` moved.
- **A lane runs out of room on an item that reaches thirty files.** Give
  such an item a lane of its own, and one pull request for each task.
- **Old local branches:** about seventeen from before today, with no pull
  request.

## In flight when this was written

Nothing. No pull request is open and no lane is running. `./check` was
green on `main` after each merge; the last full run was 98.06% of lines.

## Outside this repository

- `../design-loop` holds the design loop weave, moved out of
  `examples/intake`. It has its own `HANDOFF.md`, and other unsaved work in
  it that is not this session's. Its definition is in the old form and
  cannot run on a binary built from `main`. `examples/intake` is the same
  loom in loomcode.
- `../loom-trial` runs an older copy of the binary by name (`dev`, `ci`,
  `runner`). It still works with that copy, and with nothing built from
  `main`.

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
  `gh pr merge --auto --squash`, never `--admin`. Merge when the check is green; do not ask the owner first (2026-12-10).
- Fix a bug when you find one. Do not ask first.
- Where the field has a standard, use it and do not ask (decision 0025).
- Do not leave a thing open: ask at once, everything a piece of work
  needs, before it starts (the owner, 2026-12-10).
- A musing is not a go-ahead.
