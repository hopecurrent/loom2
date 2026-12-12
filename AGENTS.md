# Read this before touching anything

Three documents, three jobs, and they do not overlap:

| file | what it is |
|---|---|
| `README.md` | the product statement: what stol is, how to install it and run it. `guides/` says the rest: weavecode, a threading, the examples. A claim in either that the code does not keep is a bug in the code |
| `roadmap/stol.md` | the plan: the items, their order, and their state. **It wins over any brief** |
| `design/glossary.md` | the words, one meaning each, and what is retired |

`specs/stol.md` holds the requirement ids every test cites. `spec/` is a
submodule: the org's spec, which says how every repository here is built.
`design/seams/` says what each part owns: only `core.md` is written so far.
`design/work/` holds the briefs.

## The parts

Each crate holds one thing (decision 0034).

- `crates/core` (`stol-core`) — types, `way_out()` (the table's reader), guards, expressions. No IO, no clock.
- `crates/engine` (`stol-engine`) — the stol and nothing else: a weave read (`define`), a stol built from it (`construct`), one record stepped (`record`), `step`, the store as the engine sees it (`store`), the kinds of failure (`failure`). No IO, no clock.
- `crates/host` (`stol-host`) — the host, written once (decision 0035): `Host` (`host`) is handed a request, a timer that fired or how a command ended, with the time, and says the reply, the commands to start, the events to deliver, the lines to log and when to wake it. Beside it: a request read once (`request`), what a host asks of a store (`keep`, the trait `Keep`), the threading as it is read, the leaves, the token and the adapters (`threading`), what a host replies (`serve`), the six events (`event`). No IO, no clock. Both places run it.
- `crates/tools` (`stol-tools`) — the tools over a weave: `check` finds its faults, `graph` draws it. No IO. Only `stol-server` depends on it.
- `crates/server` (`stol-server`) — the laptop's place, also run on Fly.io, and the `stol` binary. `stol.rs` is the adapter: it carries out what the host says, with axum (`http.rs`), processes or `docker run` (`command.rs`), a queue for each adapter of the threading (`events.rs`), the journal (`journal.rs`) and a tokio task that wakes the host. `threading.rs` reads a threading and starts a stol. `check.rs` and `graph.rs` are `stol check` and `stol graph`, `test.rs` is `stol test`; `lsp.rs` and `dash.rs` are modules of the binary; `main.rs` reads the command line. It knows no weave by name: a stol is started from a weave file.
- `crates/worker` (`stol-worker`) — the place on Cloudflare: one Durable Object (`object.rs`), its SQLite the store (`store.rs`), its alarm the timer. `host.rs` is the adapter: it runs the host of `stol-host` and turns what it says into a Worker's. A Worker runs no command: a weave with a state that runs a command does not start there (decision 0045).
- `examples/` — example weaves, each with a threading: `dev.json` (its weave in `weaves/`), `intake/` and `issues/`. They are examples, not part of a host.

## Build and check

- **`scripts/setup`** — run once on a new machine: it installs what `./check`,
  `cue/check`, the images and `wrangler dev` need (`--check` only says what is here).
- **`./check`** — fmt, clippy with the workspace's denied lints, the crates'
  documents with every link resolved, every test, and the coverage floor;
  and it fails when more code in `crates/*/src` is written
  twice than `quality/duplicates.md` allows (`scripts/duplicates`, with jscpd at
  the version `scripts/setup` pins). This is what a commit passes before it is
  pushed. Nothing else is a gate.
- Inner loop, seconds: `cargo check -p <crate>`, `cargo nextest run -p <crate>`.
  Never `--workspace` for a one-crate edit.
- `cargo llvm-cov --workspace --summary-only` — the per-file table.
- `cargo run --bin stol -- --host examples/dev.json` — one stol, on the wire, on
  port 3000. `--host <file>` names a threading: its port, where its records
  are kept, what each command is; `--data <file>` keeps the records
  across a restart. A weave alone, `stol <weave.json>`, starts only when each
  of its commands is found: `examples/weaves/dev.stol.json` alone does not, as
  its commands are named in `examples/dev.json`.

## Rules of this repo

- **Everything checked in has tests, and coverage runs on every commit.** The
  floor is 93% of lines today (`./check`). A file far under it is not done, even
  when the total holds: a total alone never shows one, so read the per-file
  table. `main.rs` was at 95% of lines on 2026-12-09. A line that cannot be
  covered says why, in a comment beside it.
- **A test cites the requirement id it checks**, in its name or its doc comment
  — `STOL-ladder`, `STOL-construct`, whatever the spec says. An id no test names is
  a claim nothing holds.
- **The Rust is internal.** What stol offers outside itself is the JSON
  weave, HTTP for records, and commands handed a record (decision 0019).
  Nothing in the crates is offered as a library.
- **A test lives by what it needs.** Behaviour is tested through what stol
  offers outside, where it can be: a JSON weave, HTTP, commands. A test of
  an internal part may reach a `pub(crate)` item, inline with its body in a
  sibling file (`journal/tests.rs`). A source file is the code, not the code
  plus its tests.
- **An item is `pub` only when another crate uses it.** One that no other crate
  uses may become `pub(crate)` when its file is next touched, its tests moving
  beside it. No sweep. An item that is `pub` still has a doc comment.
- **`#[must_use]` and `# Errors` sections are not asked of new code.** Those
  already written stay until their file is touched for another reason.
- **One commit, one kind.** A rename is not a behaviour change; a behaviour
  change is not a rename. Each gets its own commit and its own check.
- **Documents live in this repository.** The plan, the briefs, the seams, the
  decisions. Nothing points at a file the tree does not hold, and a document
  written here is committed in the same session or it does not exist.
- **A brief is dated and names its plan item.** When the brief and the plan
  disagree, the plan is right: fix the brief, or change the plan on purpose,
  never both silently.
- **Decisions are ADRs** — a numbered file in `design/decisions/`, append-only. A
  decision that changes gets a new file that supersedes the old one.
  `design/decisions/README.md` lists every decision, and a new one takes the
  next number.
- **What a host decides is written in `stol-host` and nowhere else.** A place
  (the laptop, a Worker, the next one) is an adapter: it listens, keeps, runs,
  delivers and wakes, and decides nothing (`design/hosts.md`). Every place
  passes the one contract in `crates/host/tests/support/contract.rs`.
  `./check` counts what is written twice; it does not see the same logic
  written in other shapes (finding 127), so the contract is the proof.
- **The words are the glossary's.** A new name for an old thing is a defect, not
  a nuance (`W-standard-term`, `doc-controlled-vocabulary`).

## Working

- A worker runs detached, on its own branch, in its own worktree. Never wait for
  one, never poll one.
- **A worker touches only source.** The brief names the files in `touches`. Do
  not edit design docs, the roadmap, other briefs, or any file outside that
  list. A design change is a separate task with its own brief.
- **What you find, you write down.** A problem you notice that is not your
  task goes in `quality/findings.md` as one new row, in the commit you are
  already making, and you go on with your task. The top of that file says
  how. This is the one file outside `touches` every worker may append to. Do
  not fix the problem, and do not leave it only in your report.
- A change lands when its box in the plan is ticked, and the box is ticked only
  when the commit is on `main` and `./check` has run.
- A red check is the next step, not a reason to stop.
- Report plainly: the claim, the evidence, the price.
