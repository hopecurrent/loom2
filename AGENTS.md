# Read this before touching anything

Three documents, three jobs, and they do not overlap:

| file | what it is |
|---|---|
| `README.md` | the product statement. A claim here that the code does not keep is a bug in the code |
| `roadmap/sto.md` | the plan: the items, their order, and their state. **It wins over any brief** |
| `design/glossary.md` | the words, one meaning each, and what is retired |

`specs/sto.md` holds the requirement ids every test cites. `spec/` is a
submodule: the org's spec, which says how every repository here is built.
`design/seams/` says what each part owns: only `core.md` is written so far.
`design/work/` holds the briefs.

## The parts

Each crate holds one thing (decision 0034).

- `crates/core` (`stoe-core`) — types, `way_out()` (the table's reader), guards, expressions. No IO, no clock.
- `crates/engine` (`stoe-engine`) — the sto and nothing else: a weave read (`define`), a sto built from it (`construct`), one record stepped (`record`), `step`, the store as the engine sees it (`store`), the kinds of failure (`failure`). No IO, no clock.
- `crates/host` (`stoe-host`) — what every host is told and says: the threading as it is read, the leaves, the token and the adapters (`threading`), what a host replies (`serve`), the six events and what both hosts do alike in saying them (`event`). No IO. It is not a host; both hosts depend on it.
- `crates/tools` (`stoe-tools`) — the tools over a weave: `check` finds its faults, `graph` draws it. No IO. Only `stoe-server` depends on it.
- `crates/server` (`stoe-server`) — the laptop's host and the `sto` binary. The host is `sto.rs`; beside it are its HTTP surface (`http.rs`), its journal (`journal.rs`), the commands that carry out effects (`command.rs`) and the events said to adapters (`events.rs`). `threading.rs` reads a threading and starts a sto. `check.rs` and `graph.rs` are `sto check` and `sto graph`; `lsp.rs` and `dash.rs` are modules of the binary; `main.rs` reads the command line. It knows no weave by name: a sto is started from a weave file.
- `crates/worker` (`stoe-worker`) — the host on Cloudflare: one Durable Object, its SQLite the store, its alarm the timer. The host is `host.rs`.
- `examples/` — the dev, ci and runner stos, each a weave file under `examples/weaves/` with a threading beside. They are examples, not part of a host.

## Build and check

- **`scripts/setup`** — run once on a new machine: it installs what `./check`,
  `cue/check`, the images and `wrangler dev` need (`--check` only says what is here).
- **`./check`** — fmt, clippy with the workspace's denied lints, every test, and
  the coverage floor. This is what a commit passes before it is pushed. Nothing
  else is a gate.
- Inner loop, seconds: `cargo check -p <crate>`, `cargo nextest run -p <crate>`.
  Never `--workspace` for a one-crate edit.
- `cargo llvm-cov --workspace --summary-only` — the per-file table.
- `cargo run --bin sto -- --weave examples/weaves/dev.sto.json --port 3000` — one sto, on the wire.
  `--host <file>` names a threading, which binds each source and record
  type to an entry state; `--poll-ms` says how often upstreams are polled, and
  `--data <file>` keeps the records across a restart.

## Rules of this repo

- **Everything checked in has tests, and coverage runs on every commit.** The
  floor is 93% of lines today (`./check`). A file far under it is not done, even
  when the total holds: a total alone never shows one, so read the per-file
  table. `main.rs` was at 95% of lines on 2026-12-09. A line that cannot be
  covered says why, in a comment beside it.
- **A test cites the requirement id it checks**, in its name or its doc comment
  — `STOE-ladder`, `STOE-construct`, whatever the spec says. An id no test names is
  a claim nothing holds.
- **The Rust is internal.** What Stoe offers outside itself is the JSON
  weave, HTTP for records, and commands handed a record (decision 0019).
  Nothing in the crates is offered as a library.
- **A test lives by what it needs.** Behaviour is tested through what Stoe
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
