# Handoff, 2026-12-11, evening: the first release

Written on 2026-12-10, evening, because the owner was moving to another
machine. Read `AGENTS.md`, then this, then `design/release.md`, then the
decisions from 0022 on, then the plan's sections 23 to 29.

Brought up to date twice on 2026-12-11. In the morning, after the sweeps
23.15 to 23.17 and sections 24 and 25 landed, "The names" and "The plan"
were written; they stand as of then. In the evening, for the first
release, the date line and "Where stol stands" were rewritten against
`main` at `d8fcfbd`, and late that night again at `1de258b`, for the
first release candidate: they say what is true now. Every other section is
as written on 2026-12-10, with the notes of the morning of 2026-12-11
inside it, and is history. On 2026-12-11, late, item 23.27 (decision 0041)
wrote `stoe` for "sto" and "Stoe" down to "Choices workers made"; the
sweeps listed under "The names" keep the names of their day. On
2026-12-12 item 23.28 (decision 0043) wrote `stol` for `stoe` the same way.

For the first release candidate, `v0.1.0-rc.1` (decision 0040), what
is settled, what is left and the steps: `design/release.md`. Its notes:
`design/releases/v0.1.0-rc.1.md`. The draft notes of the release itself:
`design/releases/v0.1.0.md`.

## Section 28, 2026-12-11, late: the host is one

Decision 0035, plan section 28 (#264 to #268, #276, #277, #279 to #281).
Before it, the laptop (`crates/server/src/stol.rs`) and the
Worker (`crates/worker/src/host.rs`) were each a host of about 700 lines:
one host written twice. Now:

- **The host is written once**: `stol_host::host::Host`, in
  `crates/host/src/host.rs`, no IO, no clock. It is handed a request
  (`fetch`), a timer (`alarm`) or a command's ending (`command_ended`),
  with the time, and says the reply, the commands to start, the
  deliveries, the log lines and when to wake. Any change to what a host
  does is made there, and nowhere else.
- **A place is an adapter** that listens, keeps, runs, delivers and
  wakes, and decides nothing: the laptop and Fly.io are `stol.rs` with
  `http.rs`, `events.rs`, `command.rs`, `journal.rs`; Cloudflare is the
  Worker's `host.rs` with `object.rs`, `store.rs`, `leaf.rs`.
  `design/hosts.md` has the table, and the steps to add a third place.
- **Read once**: a request (`crates/host/src/request.rs`), what a host
  asks of a store (`stol_host::keep::Keep`), an adapter of the threading
  (`threading::Settled`), a state's command (`Leaves::found`).
- **One contract**: 16 cases in `crates/host/tests/support/contract.rs`,
  run against the host, the laptop and the Worker, and every place passes
  all of them. The two differences it found, findings 129 (a post over
  2 MiB was 413 on the laptop only) and 130 (a Worker did not say again a
  never-started ending the store could not keep), were settled by 28.9:
  the limit is the host's, and the host says an unkept ending again itself.
- **`./check` counts what is written twice** (`scripts/duplicates`,
  jscpd pinned by `scripts/setup`) and fails above `quality/duplicates.md`.
  It does not see the same logic in another shape (finding 127): the
  contract is the proof.

What a host does that changed is in `design/releases/v0.1.0-rc.1.md`,
"What changed when the host was written once".

## The names

The project is **Stölzl**, **stol** for short, its ASCII shorthand
(decisions 0022, 0043). The repository is `hopecurrent/stol`, renamed
from `loom2` and then from `hopecurrent/stoe`; the clone is still the
folder `loom2`. A **stol** is the program that runs (decision 0033,
2026-12-11: "loom" is retired; decision 0041: "sto" is retired; decision
0043, 2026-12-12: "stoe" is retired, and the program, its binary, the
project and every name in the code are the one word `stol`). What it follows is a **weave**: one
file of weavecode, and what it says (decision 0030, 2026-12-11: "draft" is
retired, as "definition" was). The deployment of one weave, and its
file, is the **threading**.

Seven sweeps have run, each alone. Each bullet says the names of its day;
the last says what they are now:

- **23.15 (#222).** A way out after a command is `completed`, not
  `passed` (a read error that says so). A weave must say `"weavecode": 1`
  at the top, or it is refused. (Since 31.2, #290, it is
  `"weavecode": 0.1`, and `1` is refused.)
- **23.16 (#223).** The binary is `sto`, the crates `stoe-core`,
  `stoe-engine`, `stoe-server`, `stoe-worker`. The laptop host's stderr
  begins `sto: `. A threading names its weave with the key `draft`; `loom`
  there is a read error.
- **23.17 (#224).** The documents, comments, messages and help say
  weave, threading and Stoe.

- **23.23 (#226, #227, #231, #232, #234, and 23.23e).** The last sweep,
  in five parts (`design/work/23.23-the-last-sweep.md` holds the whole
  table): the threading's key is `weave` (`draft` is refused), the flag
  `--weave`, the `--json` codes `not-a-weave` and `no-weave`, CUE's
  `#Weave`; the Rust says `Weave` and `Threading`; the requirement ids are
  `STOE-*`; the images `stoe-*:local` and the variables `STOE_*`, built
  for the machine's own platform; the Worker's variable `WEAVE`
  (`DEFINITION` is refused) and the manifest `/.well-known/stoe.json`.
  The names that kept "loom" then, and why, are in that brief. A weave
  repository that pins stoe by commit moves with the list in that brief.
- **23.26.** The program that runs is a sto (decision 0033), in two
  parts (`design/work/23.26-a-sto-not-a-loom.md`): the documents say
  sto, with `specs/sto.md` and `roadmap/sto.md` the files; and the names
  23.23 kept are renamed: `Sto`, `StoParts`, `StoManifest`, the Worker's
  `StoObject` and its binding `STO_OBJECT`, the binding `STO`, the dash's
  `/stos`, and `sto: ` at the start of what a Worker logs.
- **23.27.** One word, `stoe`, for the program that runs, its binary and
  the project (decision 0041; `design/work/23.27-stoe-one-word.md`): the
  binary is `stoe` and its lines begin `stoe: `; a weave's file ends in
  `.stoe.json`; the names are `Stoe`, `StoeParts`, `StoeManifest`, the
  Worker's `StoeObject` and its binding `STOE_OBJECT`, the binding `STOE`,
  the dash's `/stoes`; the files are `specs/stol.md`, `roadmap/stol.md`
  and `guides/running-a-stol.md`. A weave repository that pins stoe by
  commit renames its `.sto.json` files and its calls of `sto` when it
  moves its pin.
- **23.28.** One word, `stol`, the ASCII shorthand of Stölzl, for the
  program, its binary, the project and every name in the code (decision
  0043; `design/work/23.28-stol.md`): the repository `hopecurrent/stol`;
  the binary `stol`, its lines `stol: `; `.stol.json`; the crates
  `stol-*`; `STOL_*`; the images `stol-*:local`; `/.well-known/stol.json`;
  the ids `STOL-*`; the events `stol.record.moved` and the rest; the
  Worker's `StolObject` (a migration `v4`); the ClickHouse table
  `stol_events` and its users `stol_writer_a` and the rest. The full name
  is written Stölzl. A weave repository that pins stol by commit renames
  what it calls of stoe when it moves its pin.

## Where stol stands

Read on 2026-12-11, late, against `main` at `1de258b`.

**Nothing is deployed.** Every proof is on a laptop: `./check`, Docker,
`wrangler dev`. No tag, no release, no published image or binary. The
owner, 2026-12-11: "I think we're ready for a release cut now. the
release will start doing deployments, etc off main and see what needs to
be brought back in", and later "ok. after that it's release candidate
time". The candidate, its tag and its pre-release are what is left
(`design/release.md`, decision 0040); the deploys come after the tag.

The parts (decision 0034, section 27): `stol-core`, `stol-engine` (the
stol and nothing else), `stol-host` (what every host is told and says,
and since 28.4 the host itself), `stol-tools` (`check` and `graph`),
`stol-server` (the laptop and the `stol` binary) and `stol-worker` (the
Worker). `AGENTS.md`, "The parts", says each.

What a host does, on a laptop and on a Worker alike unless said:

- **One host, written once** (decision 0035). The Worker runs the host
  in `stol-host` (28.4, #268), and so does the laptop (28.5, #276). 28.6
  to 28.9 merged after (#277, #279, #280, #281): see "Section 28" above.
  28.10, a deadline the stol keeps on a command (decision 0038), waits
  for after the first release.
- `POST /records` takes the record itself, any JSON object. The post's
  own ID is the `Idempotency-Key` header, a quoted string; the same key
  again gets the same reply and places nothing (23.19).
  `?state=<state>` places it in that state (22.18).
- `GET /records` serves `{"id","state","since","record"}` (it was
  `GET /held` until decision 0044); `GET
  /records/{id}` serves one record with its log: the post, each move, and
  each command's exit status and the kept end of its stderr, as much as
  the threading's `log_keep` says, 8 KB when it says nothing (23.5 to
  23.7).
- One shared token guards every request but `GET /health` (23.2).
  `GET /health` says running, the build, the weavecode version
  (`"version": 0.1`, a number, since 31.2), and the weave's name and
  SHA-256 (23.3). The manifest is at
  `/.well-known/stol.json` (23.23e).
- Six events, as CloudEvents, go to the adapters a threading lists: a
  command or an address on a laptop, an address on a Worker. An
  adapter's address may be a variable, `{ "env": "NAME" }`, and a host
  never says it (26.1). `adapters/` holds a file adapter and the
  ClickHouse adapter: the table as dbmate migrations (#263), and
  `adapters/clickhouse/setup`, which makes a ClickHouse ready (#273,
  decision 0037). An event's `data` holds what decision 0025 says, and
  since 31.1 (#288, decision 0039) `record`, the fields of the record
  the weave's `event` names, and on a way out's move `event`, its name;
  past 16 KiB, `record_cut`.
- A weave says `"weavecode": 0.1`, the weavecode version (31.2); a way
  out after a command is `completed` or `failed` (23.15). A threading names its weave with
  `weave`, found from the threading's folder (23.23a, 25.5a). A weave's
  file ends in `.stol.json` (23.24). Either may say `"$schema"` (24.15);
  `schema/` holds a JSON Schema for each, made from `cue/` (24.7).
- A laptop stol refuses to start when a command its weave names cannot be
  found (23.8); an unknown word in a threading is refused (23.9). A step
  is one write on both hosts (23.10).
- On a laptop, a threading's `image` runs each command in a new
  container of the weave's image (23.21), handed the variables the
  threading's `variables` names (26.2). On a Worker, a command's
  container reaches what the deployment's `WAYS_OUT` names, through the
  Worker, which adds the address and the key (26.3). Since 26.4 (#289)
  it takes only `https://`, withholds a redirect's `Location` and refuses
  a path with `..`; issue #246 is closed. Any method and path still goes
  on with the key, and an answer's body may still show the address
  (finding 141).
- Fly.io: one image, the laptop host inside the weave's image
  (`containers/host/Dockerfile`, `examples/issues/fly.toml`,
  `threading.fly.json`), run locally the way Fly.io would by
  `scripts/test-fly-image` on arm64 (23.22). No `fly deploy` has run.
- `scripts/deploy <directory> fly|cloudflare` deploys a weave's
  directory and asks its `GET /health` (23.18); `scripts/setup`
  installs what it runs (23.25). It has made dry runs only. Section 29
  (decision 0036), a leaf that is a request, a deploy that checks itself
  and a stol that watches, is written and not built; it is left for the
  design loop to build (decision 0040).
- The binary says what a weave does (section 24): `stol check`
  (`--json`, `--host`), `stol graph` (Mermaid, DOT, SVG; every state and
  every way out, 24.18), `stol lsp`, `stol dash <threading>…`, which reads
  history from the file adapter or from ClickHouse as a reader,
  `CLICKHOUSE_READER_USER` and `CLICKHOUSE_READER_KEY` (30.2, #287). `./check`
  checks and draws every example weave, runs `cue/check --test` (24.16),
  and fails when what is written twice across the crates rises (28.1).
- `examples/issues/` is the easy example; `examples/weaves/dev.stol.json`
  with `examples/dev.json` the other. `examples/intake/` is the older
  example, written with `query`.

Not yet: a VS Code extension (24.10, 24.11); who may send a record
beyond the one token (18.2); 13.8, the first deployed stol. 67 rows of
`quality/findings.md` are `open`. None of the 259 merged pull requests
carries a review on GitHub.

## The plan

As written on 2026-12-11, in the morning. The plan's own rows are
current: since this was written 23.18, 23.23, 23.24, 23.26 and 24.7
merged, and sections 26 to 29 were added.

Section 23, before the first deploy:

| item | state |
|---|---|
| 23.1 to 23.17, 23.19 to 23.22, finding 72 | done |
| 23.18, the deploy script | not started. It is `scripts/deploy <directory>` only: the button is not in this repository (decision 0027). With decision 0029 it deploys to Fly.io too |
| 23.23, the last sweep of names, in five parts | being built, alone, one part after another |
| 23.24, a weave's file ends in `.stol.json` | brief written; after 23.23 |

Decision 0029 (2026-12-10): a weave's tools live in its container image,
built and published by the weave repository's own pipeline; every place
its commands run uses that image; stol runs on Cloudflare and on Fly.io.
The pipeline, `Dockerfile` and `fly.toml` of each weave are built in the
weave's repository, not here.

Section 24, "stol says what it does" (decision 0026): `check`, `graph`,
a dashboard, a language server, a VS Code extension. The session "stol
UX and dashboard" wrote it and ran its first two workers; this part is
its. Its workers and the sweeps of 23.15 to 23.17 change the same
files: run the sweeps when no section 24 worker runs.

| item | state |
|---|---|
| 24.1 to 24.6, 24.8, 24.9, 24.12 to 24.14 | done (see the plan for each pull request) |
| 24.7, 24.10, 24.11 (schema, VS Code) | not started; 23.15, which they waited on, is done. 24.7 is matched to `*.stol.json` (23.24) |

Section 25, "What the first runs found": every item is done, 25.1 to
25.8 (25.2 after the owner said "it should report as many as it can").

24.1 landed first, then 24.4, whose `Graph` became one more variant of
24.1's `Tool`. Their two findings are numbered 81 and 82; 25.2 and 25.3
fixed them. What follows, to the end of this section, is as written on
2026-12-10.

To settle when they land:

- **Finding 81 (the branches' 80).** `Definition::parts` returns its faults before
  `Stol::new` looks, so a draft with both kinds shows only the first:
  "names no start" hides a way out of a state with no command. The host
  does the same at its start. Until it is fixed, `check` cannot claim
  "every fault".
- **Finding 82 (24.1's 81).** Faults raised in `TryFrom<Document>` reach serde with
  no place, and `check` puts them at 1:1.
- 24.1 went outside its `touches`: four `ConstructionError` variants
  carry `row` (`construct.rs`, `define.rs`, five test files). The brief
  allowed the field.
- `check` prints faults to stdout and `graph` to stderr. The owner was
  asked on 2026-12-10 and it stands as built, so `graph x > x.mmd` writes
  no fault into the drawing.
- The Mermaid `graph` prints was read by Mermaid 11 on 2026-12-11 and
  the owner read the drawing. It then made no sense to them, and decision
  0028 has each state say its command; the waiting and running colours
  are gone.

Before the next wave:

- **24.5 and 24.12 both reshape `graph.rs`.** All of the drawing is in
  one function that returns a finished string. 24.5 needs DOT from the
  same edges, and 24.12 a count in each state. Give one of them a first
  step that splits out a shared model of states and edges, or run them
  one after the other.
- **The CUE schemas (#181) overlap 24.7 and `check`.** `cue/weavecode.cue`
  says what is wrong with a draft, mirroring the stol's reader, and
  `cue/check --strict` adds two checks the stol does not make. Decision
  0026 says one checker. Ask the owner before 24.7 starts (see "What the
  owner still has to do or say").
- Tell each worker to read `design/work/rules-for-a-worker.md` first.
  24.1's and 24.4's workers were briefed by hand and did not.

Still waiting from before: 22.35 (the split of the engine; the count is
dropped), 22.25 (the spec), 22.26 (the docs).

Section 25, "What the first runs found" (findings 80 to 88 and the
spec's change of 2026-12-10), each brief S or smaller: `check` warns of a
way out to a state not written (25.1) and of a state only a post reaches
(25.7); every fault at once (25.2, **waits on the owner**: question 2
below); document faults placed (25.3); `graph` says faults as `check`
does (25.4); a threading's draft found beside it (25.5a, 25.5b);
`cue/check` from any folder (25.6); the spec pin moved (25.8). 25.3,
25.5a, 25.6 and 25.8 can start now; 25.1 after 24.3 and 24.8.

## The CUE schemas (#181, on `main`)

Another session, asked by the owner, wrote schemas in CUE
(cuelang.org) for a draft and a threading. Not a plan item; it touches
24.1 and 24.7. `cue/README.md` says it all; in short (as written on
2026-12-10: 23.15 and 23.16 carried `cue/` with them, and 23.23a renames
`#Draft` to `#Weave` and `testdata/draft` to `testdata/weave`):

- `cue/weavecode.cue`: `#Draft`, what the reader reads and the checks
  `Definition::parts` and `Stol::new` make, worded as the stol words
  them. `#StrictDraft` adds a way out to a state not written under
  `state` (finding 80, below).
- `cue/threading.cue`: `#Threading`, the host document's keys, leaves,
  token, adapters and the six event types. `#DraftAndThreading` adds a
  leaf no state's command names.
- `cue/check FILE...`, `--strict`, `--test`. Needs `cue` on the PATH or
  `CUE=<path>`; nothing in `./check` needs it.
- `cue/testdata/{draft,threading}/{ok,bad}`: 36 drafts, 12 threadings.
  `crates/server/tests/cue-fixtures.rs` reads the same files through the
  stol, so `./check` goes red when the stol stops agreeing with them.
  The two agree on whether a file is read, not on the words.

What it means for the plan:

- **The sweeps must carry `cue/` with them.** 23.15 (`completed`, a
  required `"weavecode": 1`): `#Passed` in `weavecode.cue`, every fixture
  that says `passed`, and the fixture that leaves `weavecode` out, which
  becomes a bad one. 23.16 (the threading key `draft`): `loom?` in
  `threading.cue`, `testdata/threading/ok/full.json`, and `cue/check`,
  which reads the key `loom` to find a threading's draft. The fixture
  test fails until they do, which is the point.
- **A new threading key goes in `threading.cue` too**, beside the three
  `KEYS` lists under "Things that will bite".
- **24.7 (a JSON Schema for weavecode).** `cue export ./cue/ -e '#Draft'
  --out jsonschema` runs on cue v0.18.0, but loses the shape of `state`:
  it writes `additionalProperties: true` there. Not enough for 24.7 as it
  is; whether 24.7 starts from CUE or by hand is the owner's to say.
- **24.1 (`stol check`)** is the same idea in Rust and is the authority.
  `cue/check` is for an editor or CI without a build of stol.
- **Finding 80**, on `main`: a way out to a state the draft never writes
  under `state` is read without a word; the stol makes it a state with no
  way out and a record that takes it stays there. Only `--strict` says
  so. It is the "a typo is accepted and does nothing" row of
  `design/what-stol-learns.md`. Not the finding 24.1 and 24.4 call 80.

## What the owner still has to do or say

- A Cloudflare API token, as a GitHub secret of the weave repository.
- A Fly.io API token (`FLY_API_TOKEN`), as a GitHub secret of the weave
  repository, and `STOL_TOKEN` as a Fly.io secret of the app
  (`fly secrets set`), for a real `fly deploy` (23.22, decision 0029).
- In Cloudflare, beside the Worker: `STOL_TOKEN`, and the ClickHouse
  Cloud address and key.
- The first real weave is the design loop, in its own repository
  `hopecurrent/weave-design-loop` (private), with its briefs in `work/`
  there. Its weave passes `cue/check --strict`; its commands are being
  written.
- How the engine is split (22.35).
- From decision 0020, still open: where a command comes from (the owner
  doubts decision 0017), and how a condition reads a bare true or false
  field.

- For section 24, three questions, each before its item starts:
  1. Is 24.7's JSON Schema generated from `cue/weavecode.cue`, or written
     by hand beside it? And do `cue/check --strict`'s two checks become
     the stol's own, so `check` has them?
  2. Finding 81: should the host report every fault of a weave at
     once? Answered 2026-12-10, "it should report as many as it can";
     built in 25.2.
  3. Do `check` and `graph` print faults to stdout or to stderr? Asked
     on 2026-12-10: it stands as built, `check` to stdout and `graph` to
     stderr, so `graph x > x.mmd` writes no fault into the drawing.
- Proposed in the section 24 talk and not decided: a pipeline step
  that posts the drawing before and after on a pull request that
  changes a weave; `stol held`, `stol show` and `stol post`, so no one
  writes `curl` with a token; and an MCP server over the same three.
  None is in the plan.

## Choices workers made that the owner has not seen

- A started command tells the host which record it is for, for events.
  Decision 0019 had the host know a command only by its number.
- A bare command name found in neither the threading nor the `leaves`
  folder is now missing; it used to fall through to the machine's own
  command path. So `examples/definitions/dev.json` alone, with no
  threading, no longer starts.
- A token variable that is named but empty stops the laptop host.
- In the health reply `version` is the text `"1"`, as the health format
  writes versions. (Since 31.2, #290, it is the number `0.1`.)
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
- #181 (the CUE schemas) carries attribution lines in its commit and
  pull request, against the rule under "How the owner works". It was
  squashed onto `main` as `9da6567` with `gh pr merge --squash`, not
  `--auto`. `main` was not rewritten.
- 24.1, `check`: faults go to stdout, a file that cannot be read to
  stderr with exit 2. Columns count bytes from 1, as serde does. A draft
  read from stdin is named `-`. The draft is built under the name
  `draft` and the address `http://127.0.0.1`, so a file name that is no
  good as a loom's name is not a fault. Each fault carries a JSON
  Pointer, which 24.2 can print as it is. `check.rs` has a second
  hand-written JSON reader, to place faults, beside the one finding 30
  names.
- 24.4, `graph`: faults go to stderr, so `graph x > x.mmd` writes no
  fault into the drawing. A state name Mermaid would misread is drawn as
  `state "<name>" as _<n>`, and `: ; # " % < > &` become entity codes.
  `Definition` does not keep whether a way out with no condition was
  written `go` or `otherwise`: the first is drawn unlabelled and any
  later one `otherwise`. A time is written back in its largest whole
  unit (`60m` is drawn `after 1h`). With 24.4's CLI, a definition file
  named `graph` or `help` cannot be started without `--loom`.

## Things that will bite

- **The documents are far behind.** `README.md`, `AGENTS.md`'s "The
  parts", `specs/stol.md` and `design/seams/core.md` describe an older
  loom. Findings 68, 70, 71, 73, 76, 77, 78 name the lines.
- **A store saved before today is not read.** Three changes today each
  broke the stored form (since, state, log). Remove the journal file, or
  the Worker's storage, before running a new build.
- **The Worker has run under `wrangler dev` and never on Cloudflare.**
  With the issues example and its container (23.13b): the token, a
  command in a container, the idempotency key, a restart and the event
  posts all worked. `GET /records/{id}` was not yet there to try.
  Wrangler builds a container for linux/amd64 even in `dev`, so on an
  Apple chip each command runs emulated, about two seconds.
- **The ClickHouse adapter is proven against ClickHouse in Docker**, not
  against ClickHouse Cloud.
- **Two merges that land close together can break `main`.** It happened
  again today (#171 and #172; fixed in #173). A worker merges `main` and
  runs `./check` again before it sets the merge, and still they can
  cross.
- **The tests pin every key of a threading.** A new key goes in the
  const `KEYS` in `crates/host/tests/threading.rs`,
  `crates/server/tests/threading.rs` and
  `crates/worker/tests/leaf.rs`.
- **Another session works in this repository.** The main checkout was on
  its branch `docs/24-briefs`. The `cue/` files that sat there
  uncommitted are on `main` now (#181) and gone from it. Do documents
  from a separate working copy.
- **GitHub issues are disabled.** The briefs stand in for them.
- **A worker runs out of room on a big item.** Keep each to S, and give
  a second item to a second worker.
- `cargo` inside the sandbox needs `RUSTC_WRAPPER=` (sccache is denied).
- Inside the sandbox, `./check` fails: the binary's tests cannot bind a
  local port ("Operation not permitted"). Run it outside the sandbox.
- Inside the sandbox, `gh` fails to verify GitHub's certificate (it
  cannot read the keychain), and git cannot write `.git/config`. So
  `git push -u`, `git switch -c … origin/main` and `git worktree add -b`
  print an error about the upstream, yet do their work. Check with
  `git branch --show-current`. Once, a `git switch -c` stopped after
  changing the files and before moving HEAD: compare the index to the
  branch before you commit.

## In flight when this was written

Nothing of this session's. Both workers that were building finished and
merged: 23.7b (the log on the hosts, #184) and 23.13b (the Worker run
with the issues example, #183). Section 24's two workers finished too:
24.1 and 24.4 are on `main` (#189, #190; see "The plan").

Items split or added today with no brief file of their own (23.1a,
23.6a, 23.6b, 23.7a, 23.7b, 23.12b, 23.13b, 23.19) are described in the
"As built" of their parent brief and in the pull requests.
`design/work/rules-for-a-worker.md` is what every worker is told to read
first.

Local to the old machine and not on GitHub: the images
`loom-command:local` and `loom-runner:local` (rebuild with
`scripts/build-command-image`). Also the worktree
`../loom2-cue-schemas` and the branch `cue-schemas` (local and on
GitHub), both merged and safe to remove; and the `cue` binary, which was
in a session's scratch folder. On a new machine: `brew install cue`, or
the release from github.com/cue-lang/cue (v0.18.0 was used). Also there,
all of it pushed, so safe to delete: the worktrees of 24.1's and 24.4's
workers under `.claude/worktrees/agent-a7b3dd2a61c3ad241` and
`agent-a8bbb337184717f54`. The main checkout was left on the merged
branch `docs/24-briefs`.

On the new machine the clone is `/Users/spark/hopecurrent/loom2`, with
`origin` at `hopecurrent/stoe`, and `cargo` is under
`/opt/homebrew/opt/rustup/bin`.

## The weave repository

`hopecurrent/weave-template` (private) is one weave and what deploys it.
It holds a README only. It gets the issues example, its container file
and Worker config (from 23.13b) and a deploy button that calls Stoe's
`scripts/deploy` (23.18). One repository for each weave; a weave
deployed twice uses GitHub environments (decision 0027). Stoe's
repository is public, so a weave repository can fetch it with no token.

## Outside this repository

- `../design-loop` held the design loop weave, moved out of
  `examples/intake`. It is now in its own repository,
  `hopecurrent/weave-design-loop` (private), with its briefs in `work/`
  there: its draft passes `cue/check --strict`, and its commands are being
  written. `examples/intake` is the same loom in loomcode.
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
