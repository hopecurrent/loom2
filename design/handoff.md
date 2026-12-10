# Handoff, 2026-12-10, evening

Written because the owner is moving to another machine. Read
`AGENTS.md`, then this, then decisions 0022 to 0027, then the plan's
sections 23 and 24.

## The names changed today

The project is **Stoelzl**, **Stoe** for short (decisions 0022, 0023).
The loom is the binary, to be typed `sto`. What is written is a weave, a
file of it a draft, the language weavecode. The deployment is the
threading. **The code and most documents still say the old words**:
crates `loom-*`, the binary `loom`, `passed`, the threading key `loom`,
"definition". Three sweeps change them (23.15 to 23.17) and none has
run. The repository is still `hopecurrent/loom2`; the owner renames it to
`stoelzl`.

## Where Stoe stands

`main` is green. Nothing is deployed. What a host does now, on a laptop
and on a Worker alike unless said:

- `POST /records` takes the record itself as the body, any JSON object.
  The post's own ID is the `Idempotency-Key` header, a quoted string; the
  same key again gets the same reply and places nothing (23.19).
- `GET /held` serves `{"id","state","since","record"}`. State and since
  sit beside the record, not in it, and a command is handed the record
  without its state (23.5, 23.6).
- Every record keeps its log beside it in both stores: the post, then
  every move with its time, from, to and reason (23.7a). **Not yet
  served, and a command's exit status and stderr are not yet in it**:
  that is 23.7b.
- One shared token guards every request but `GET /health`, sent as
  `Authorization: Bearer`. A threading names the variable that holds it;
  the Worker reads the secret `STOE_TOKEN` (23.2).
- `GET /health` says running, the build, the weavecode version, and the
  draft's name and SHA-256 (23.3).
- Six events, as CloudEvents, go to the adapters a threading lists: a
  command or an address on a laptop, an address on a Worker. An adapter
  that fails stops nothing, and no event is kept (23.1a, 23.1b, 23.14).
- `adapters/` holds a file adapter and the ClickHouse table and
  threading lines (23.11).
- A laptop loom refuses to start when a command its draft names cannot
  be found (23.8). An unknown word in a threading is refused (23.9).
- A step is one journal line on the laptop and one transaction on the
  Worker, so a post is never placed twice (23.10, finding 72).
- A draft may say `"weavecode": 1`. It is not required yet (23.4).
- `examples/issues/` is the easy example: a posted issue is checked with
  `jq` and is held in `accepted` or `rejected` (23.12b).

## The plan

Section 23, before the first deploy:

| item | state |
|---|---|
| 23.1 to 23.6, 23.8 to 23.12, 23.14, 23.19, finding 72 | done |
| 23.7b, the log on the hosts: `log_keep`, exit status and stderr in each entry, `GET /records/{id}` | a worker was building it; see "In flight" |
| 23.13b, the Worker run on a laptop with the issues example and a small container | a worker was building it; see "In flight" |
| 23.18, the deploy script | not started. It is `scripts/deploy <directory>` only: the button is not in this repository (decision 0027) |
| 23.15, `completed` and `"weavecode": 1` required | not started. Alone, when no other worker runs |
| 23.16, the binary `sto`, the crates `stoe-*`, the threading key `draft` | not started. Alone. The owner allowed the edit to `./check` |
| 23.17, the documents say the new words | not started. Alone, last |

Section 24, "Stoe says what it does" (decision 0026): `check`, `graph`,
a dashboard, a language server, a VS Code extension. Another session
wrote it. Its workers and the sweeps of 23.15 to 23.17 change the same
files: run the sweeps when no section 24 worker runs.

| item | state |
|---|---|
| 24.1 `loom check`: every fault, `file:line:column` | built, `./check` green (97.98%). On `work/24.1-check-says-every-fault` @ `2c3076a`. **No pull request** |
| 24.4 `loom graph`: Mermaid | built, `./check` green (98.00%). On `work/24.4-graph-as-mermaid` @ `eb5c08f`. **No pull request** |
| 24.2, 24.3, 24.5, 24.12 | ready once 24.1 and 24.4 are on `main` |
| 24.13 (a record's log in the dashboard) | ready once 24.12 is; 23.7b, which it waited on, is merged |
| 24.6, 24.8, 24.14, then 24.9 | after those |
| 24.7, 24.10, 24.11 (schema, VS Code) | wait on 23.15 |

To land 24.1 and 24.4: both branches are cut from the briefs commit
before it was squashed (#180); rebase each on `main` and that commit
drops out. Land one, then rebase the other. They meet in three places,
all small:

- `crates/server/src/main.rs`: each adds a subcommand; each worker left
  room for the other as one more enum variant and match arm.
- `crates/engine/src/lib.rs`: one `pub mod` line each.
- `quality/findings.md`: both wrote a **row 80** of the same gap. Keep
  one; 24.1's row 81 follows it.

To settle when they land:

- **Finding 80.** `Definition::parts` returns its faults before
  `Loom::new` looks, so a draft with both kinds shows only the first:
  "names no start" hides a way out of a state with no command. The host
  does the same at its start. Until it is fixed, `check` cannot claim
  "every fault".
- **Finding 81.** Faults raised in `TryFrom<Document>` reach serde with
  no place, and `check` puts them at 1:1.
- 24.1 went outside its `touches`: four `ConstructionError` variants
  carry `row` (`construct.rs`, `define.rs`, five test files). The brief
  allowed the field.
- `check` prints faults to stdout and `graph` to stderr. Pick one.
- The Mermaid `graph` prints has not been read by a real renderer.

Still waiting from before: 22.35 (the split of the engine; the count is
dropped), 22.25 (the spec), 22.26 (the docs).

## What the owner still has to do or say

- Rename the repository to `stoelzl` on GitHub, when no worker runs.
- A Cloudflare API token, as a GitHub secret of the weave repository.
- In Cloudflare, beside the Worker: `STOE_TOKEN`, and the ClickHouse
  Cloud address and key.
- Say what the first real weave does. The issues example is a toy.
- How the engine is split (22.35).
- From decision 0020, still open: where a command comes from (the owner
  doubts decision 0017), and how a condition reads a bare true or false
  field.

## Choices workers made that the owner has not seen

- A started command tells the host which record it is for, for events.
  Decision 0019 had the host know a command only by its number.
- A bare command name found in neither the threading nor the `leaves`
  folder is now missing; it used to fall through to the machine's own
  command path. So `examples/definitions/dev.json` alone, with no
  threading, no longer starts.
- A token variable that is named but empty stops the laptop host.
- In the health reply `version` is the text `"1"`, as the health format
  writes versions.
- An unquoted `Idempotency-Key` is refused 400. The same key with a
  different body is treated as the same post.
- The ClickHouse table keeps `data` as one JSON column with typed paths;
  it needs ClickHouse 25.3 or later.
- On the Worker, events to one address may arrive out of order, and an
  `ended` event is not said for a command whose object was dropped from
  memory while it ran.
- On the laptop, each step copies the in-memory store so it can be put
  back when the write fails.
- The validator's wording, and that a title of only spaces passes.

## Things that will bite

- **The documents are far behind.** `README.md`, `AGENTS.md`'s "The
  parts", `specs/loom.md` and `design/seams/core.md` describe an older
  loom. Findings 68, 70, 71, 73, 76, 77, 78 name the lines.
- **A store saved before today is not read.** Three changes today each
  broke the stored form (since, state, log). Remove the journal file, or
  the Worker's storage, before running a new build.
- **The Worker has run only once, under `wrangler dev`, in an older
  form.** Posting, listing, a restart and an `after` worked. The token,
  the event posts, the one-transaction save and the container path have
  only been compiled. 23.13b is the first real run.
- **The ClickHouse adapter is proven against ClickHouse in Docker**, not
  against ClickHouse Cloud.
- **Two merges that land close together can break `main`.** It happened
  again today (#171 and #172; fixed in #173). A worker merges `main` and
  runs `./check` again before it sets the merge, and still they can
  cross.
- **The tests pin every key of a threading.** A new key goes in the
  const `KEYS` in `crates/engine/tests/host.rs`,
  `crates/server/tests/host-document.rs` and
  `crates/worker/tests/leaf.rs`.
- **Another session works in this repository.** The main checkout was on
  its branch `docs/24-briefs` with uncommitted `cue/` files. Do documents
  from a separate working copy.
- **GitHub issues are disabled.** The briefs stand in for them.
- **A worker runs out of room on a big item.** Keep each to S, and give
  a second item to a second worker.
- `cargo` inside the sandbox needs `RUSTC_WRAPPER=` (sccache is denied).

## In flight when this was written

Two workers were building, each in its own working copy on the old
machine. Each was told to push its branch at once. Look for these
branches on GitHub; if a pull request is open or merged, the work is
there:

- `work/23.7b-the-log-on-the-hosts`
- `work/23.13b-the-worker-runs-the-issues-example`

If a branch holds a work-in-progress commit and no pull request, a new
worker starts from that branch and its brief. `design/work/` has the
brief of every item; items split or added today with no brief file of
their own (23.1a, 23.6a, 23.6b, 23.7a, 23.7b, 23.12b, 23.13b, 23.19) are
described in the "As built" of their parent brief and in the pull
requests. `design/work/rules-for-a-worker.md` is what every worker is
told to read first.

Local to the old machine and not on GitHub: the images `loom-command:local`
and `loom-runner:local` (rebuild with `scripts/build-command-image`), and
the unpushed branch `work/23.13-the-worker-is-run`, which 23.13b
replaces.

## The weave repository

`hopecurrent/weave-template` (private) is one weave and what deploys it.
It holds a README only. It gets the issues example, its container file
and Worker config (from 23.13b) and a deploy button that calls Stoe's
`scripts/deploy` (23.18). One repository for each weave; a weave
deployed twice uses GitHub environments (decision 0027). Stoe's
repository is public, so a weave repository can fetch it with no token.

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
- Do not confuse the owner's own workflow with what Stoe does. Stoe holds
  records, runs commands and moves records; someone outside only posts.
  Do not design an example that pretends to be the owner's workflow.
- The owner may edit `./check` where a rename needs it ("yes change
  whatever neeeded", 2026-12-10).
