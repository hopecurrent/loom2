# Getting ready for Stoe's first release

Written 2026-12-11, for the session that cuts it. The owner asked for it:
"get ready to cut a release. write a report on what needs to be done and
the steps." Brought up to date the same evening, after the owner's word
below, against `main` at `352a12d` and the pull requests open then.
Nothing here is decided but where it says so. Read `AGENTS.md` and
`design/handoff.md` first. The draft notes are
`design/releases/v0.1.0.md`.

## What the owner has decided

The owner, 2026-12-11:

- "get ready to cut a release"
- "I think we're ready for a release cut now. the release will start doing deployments, etc off main and see what needs to be brought back in"

Read as:

- **What a release is, this time.** A point on `main` that real
  deployments are made from. Its purpose is to deploy, and to find what
  must be brought back into `main`.
- **It does not wait for every open finding.** The notes list what is
  known not to work, and the deploys made from the release find the rest.
- **A real deploy comes after the tag, not before** (the old question 5).
  The deploys are what the release is for.
- The writer reads "ready for a release cut now" as: the cut does not
  wait for 28.6, 28.7 or section 29. That is a reading of the owner's
  words, not a word of the owner's, and the owner may correct it.

None of this is yet a decision in `design/decisions/`. Step 1 below
writes it as one.

## What is still open for the owner

The five questions of the first writing are three now. The owner's word
above settles what is in and what waits (4) and whether a real deploy
comes first (5).

1. **The number and the name.** `0.1.0` is what the workspace
   `Cargo.toml` says, and the notes use it. Proposed, not decided.
2. **What is shipped.** A tag and notes only; or also the `sto` binary
   (which platforms); or also the images (`containers/host`,
   `containers/command`) in a registry. Not decided. The writer's view
   for a first release: a tag and notes, and nothing built, since each
   weave builds Stoe from source and pins it by commit.
3. **The moment of the cut**: which commit, and whether `main` is held
   still while it is cut. Not decided.

And one that the first writing asked and the owner's word does not
answer:

4. **What the release promises.** Whether weavecode version 0.1, the threading's
   keys, the six events and the `stoe_events` table are held steady from
   here, or may still change without a new number. With a release whose
   purpose is to find what must change, the writer's view is that they
   may change, and the notes should say so.

## Where Stoe stands, read on 2026-12-11

- **Stoe has never been released.** No tag, no GitHub release, no
  published image or binary. `Cargo.toml` says `0.1.0` and
  `publish = false`.
- **The repository is public.**
- **The pipeline has one job**, `check` (`.github/workflows/check.yml`).
  Nothing builds a binary or an image for anyone else, and nothing runs
  on a tag.
- **Nothing is deployed.** Every proof so far is on a laptop: `./check`,
  `wrangler dev`, Docker. Plan item 13.8 (the first deployed sto) is
  open. No ClickHouse Cloud service and no clickhouse-loom server exist
  yet.
- **Main moves fast, and unread.** 172 commits since 2026-12-09. None of
  the 241 merged pull requests carries a review on GitHub; most were
  merged by their builder on a green check.
- **The weaves pin Stoe by commit** (`versions` in each weave
  repository), not by a release.
- **68 findings are `open`** in `quality/findings.md`.

**The owner's answers, 2026-12-11** (given in the weaves' session; to be
written as one decision in `design/decisions/` by the session that cuts
the release, with the next free number):

1. What is shipped: "Tag and notes only". Nothing is built.
2. The number: `v0.1.0`, as `Cargo.toml` says. The owner did not object;
   confirm it in the decision.
3. What the release promises: not decided yet. "we will see what it
   promises after release candidate is done."
4. What it waits for: "wait for both", sections 28 and 29.
5. A real deploy first: yes, on both. "let's deploy on cloudflare and
   fly.io and run/test with endpoints, models, etc. full suite. not that
   we've got a suite". And the order: "don't do it yet we'll first cut a
   release candidate, then do that stuff".

So the order is: sections 28 and 29 land; the documents are made true; a
release candidate is tagged (`v0.1.0-rc.1`); on the candidate, a deploy to
Fly.io and to Cloudflare and real runs against endpoints and models, by a
suite that does not exist yet and is part of this work; the owner says
what the release promises; then `v0.1.0`. No deploy and no real run is to
be started before the candidate is tagged.

## What must be settled before the tag

**Open pull requests**, read 2026-12-11 with `gh pr list --state open`:

| | what | note |
|---|---|---|
| #247 | a proposed rule on security choices, a draft | not to be merged until the owner decides it. **Its number, 0033, is taken on `main`**; the next free one is 0038 |

#270 (decision 0036, briefs 29.1 to 29.9) merged after the first
writing; #263 and #273 (the ClickHouse table as dbmate migrations, and
its setup script), #278 (this file's last rewrite) and #281 (28.9) later
the same evening.

**Security, before anything public is called a release:**

- Issue #246: four open points on a Worker's `WAYS_OUT` (any path goes on
  with the key; plain `http://` is taken; a redirect shows the address; a
  path prefix may not hold). Fix, or say in the notes that they stand.
  The draft notes say they stand.
- The changes at a boundary that merged unread. At least these want a
  second reader: `crates/worker/src/out.rs`, `crates/worker/src/git.rs`,
  `crates/worker/runner/index.js`, where a token or key is read
  (`crates/host`, `crates/server/src/command.rs`), `scripts/deploy`.
- A search of the whole tree for an address of one of the owner's servers
  or a secret (decision 0031). The repository is public. Done on
  2026-12-11 against `main`, over the tree and the history, for IPv4
  addresses, hostnames on `fly.dev`, `workers.dev`, `clickhouse.cloud`,
  `pages.dev`, `ts.net` and `.internal`, and the usual shapes of a token
  or private key. It found only test fixtures (`clickhouse.example`,
  `abc.clickhouse.cloud`, `a.internal`).

**The documents say what is true.** The documents pull request of
2026-12-11 (`docs: the documents for the first release`) brings
`roadmap/sto.md` ("Where we are", and the rows of items merged since),
`design/handoff.md`, `README.md` and this file up to date, and writes the
draft notes. What it leaves:

- `quality/findings.md`: 68 rows are `open`. Go through them: each is
  fixed, waits with a plan item named, or is listed in the notes as
  known. Some name an item that has since merged (69, 71, 80, 83, 88,
  103) and may be settled; some name README sentences the rewrite
  removed (57, 64, 65, 68, 73, 78, 109). The notes name those a deployer
  would meet.
- Finding 118, a test that failed on timing, is fixed by #285: the fake
  `docker` it uses waits on the condition, not on a time. Finding 128 was
  fixed by 28.5 (#276) for two of its requests, and #285 fixes the third,
  the post of JSON over the limit (finding 139): it now sends one byte
  past the limit and no more, so no reset follows.
- `AGENTS.md` gives `cargo run --bin sto -- --host examples/dev.json`
  since 28.8, which starts (the `AGENTS.md` half of finding 73).
  `design/hosts.md` says the host and the places as they are since 28.8;
  `guides/`, `specs/sto.md` and `design/seams/core.md` still describe an
  older sto (findings 57, 68, 76, 77; plan item 22.26).
- The repository's description on GitHub said "loom"; read late on
  2026-12-11 it says "A sto checks one thing. Several stos together move
  work from start to finish."
- `RUSTDOCFLAGS='-D warnings' cargo doc --no-deps --workspace` passes,
  and `./check` runs it after clippy (finding 137, fixed by #285).

**The host is written once** (section 28, decision 0035). Read on `main`
late on 2026-12-11: section 28 is done, 28.1 to 28.9 (#264 to #268,
#276, #277, #279, #280, #281). The laptop and the Worker each run
`stoe_host::host::Host`, and every place passes all 16 cases of one
contract (`crates/host/tests/support/contract.rs`). The two places
differed in two of them until 28.9 settled both: a post over 2 MiB, which
the laptop alone answered 413 (finding 129), and a never-started
command's ending the store could not keep, which a Worker did not say
again (finding 130).

What stands: the host remembers an ending it could not keep in memory, to
say again at a wake a second on. A Durable Object evicted before that
wake loses it, unless its container says it again (finding 136).

`./check` also fails, since 28.1, when more code in `crates/*/src` is
written twice than `quality/duplicates.md` allows. It does not see the
same logic written in other shapes (finding 127), so the contract, not the
count, shows the places agree.

**What changed in section 28**, for the notes. A host now, on every
place:

- A record ID that is not UTF-8 once its escapes are read
  (`GET /records/%E2%82`) is 400; a Worker said 404 (28.2).
- A post refused (a state the sto has not, a record it cannot read) still
  moves the records that were due, and says their `moved` after its
  `refused`; a Worker moved them at its next alarm (finding 126, 28.4).
- A step that fails keeps nothing it wrote; the laptop kept what it saved
  before the error, a Worker what its statements wrote before the one that
  failed (28.3).
- An ending the store could not keep is said again by the host a second
  later, until it is kept; the laptop lost it, and a Worker relied on its
  container to say it again (28.5, 28.9, decision 0035).
- A post with a body over 2 MiB is 413 on every place, in the host's
  words; a Worker read it as any other post (28.9).
- `refused` is said even when the write of the post's step fails; the
  laptop said nothing (28.5).
- An event's ID is `<ms>-<n>`, the time of the first event said and a
  count; the laptop's was `<ms>-<pid>-<n>` (28.5). A command's
  `duration_ms` is the host's time, not a clock around the process.
- The laptop's words for some refusals are `stoe-host`'s: the ID that is
  not UTF-8, JSON that does not parse (no JSON path after the colon), a
  `?state=` that is not UTF-8 (read as sent, not with U+FFFD); the
  manifest's keys come in another order (28.2). No status changed.
- A Worker whose adapter's variable is not set says `HOST: adapter
  <label>: …`, was `HOST: the adapter <label>: …` (28.6).

**What the org's spec says of a release.** `spec/` is pinned at
`e5c4b11`. These of its rules name a release or a repository that ships,
read from `spec/WORKING.md` and `spec/README.md` on 2026-12-11 and held
against main. Whether each binds Stoe, which is installed on no device,
is the owner's to say; none is made up here.

| rule | what it asks | main today |
|---|---|---|
| `git-license-and-conduct-files` | `LICENSE` and `CODE_OF_CONDUCT.md` at the root | `LICENSE` is there; `CODE_OF_CONDUCT.md` is not |
| `git-security-policy-file` | a `SECURITY.md` at the root of a repository that ships a program | not there |
| `git-spdx-license-identifier` | `SPDX-License-Identifier:` near the top of every code file | 0 of 131 `.rs`, `.js` and `.ts` files have it |
| `git-protected-branches` | the server protects `main` and `release` | `main` is protected, with `check` required; there is no `release` branch |
| `test-end-to-end-marked-release-only` | a test that runs the whole program as a person does is marked, and runs at release, not at merge | no mark and no release run: every test runs in `./check` |
| `git-code-signed-release` | a build machine signs each release it builds | nothing builds or signs; the spec says "Not yet checked" |
| `git-sbom` | a build writes what it contains, in SPDX or CycloneDX, beside the release | nothing writes one; "Not yet checked" |
| `git-install-from-build-artifact` | an install is a copy of a build, never a checkout | a weave's pipeline checks Stoe out at a commit and builds it; "Not yet checked", and the spec says the owner has not confirmed the reading |

The last three matter only if something is built for the release
(question 2 above). The first three are small and hold whatever is
shipped.

**Section 29 and the release** (decision 0036; the design loop's brief
42). The owner, 2026-12-11: "immediately needs are deployment scripts and
health checks". None of it is built. What bears on a release:

- `scripts/deploy` has never been run against a real account (item
  23.18, "Only a real account proves"). The first deploy made from the
  release is its first use.
- Items 29.5 to 29.7 make that deploy check itself: it refuses a weave
  that strands a held record, posts records after and sees where each
  ends, and puts back what ran before when a check fails. They wait on
  nothing in section 28 and can be built now. With them, `scripts/deploy`
  needs the sto's token in its environment; today it only checks the
  place has one.
- Items 29.1 to 29.4, a leaf that is a request and the health weave, are
  not needed to tag. 29.2 waited on 28.4 and 29.3 on 28.5; both are
  merged.
- The design loop has no record that ends with no model called and
  nothing sent, so its deploy can ask only whether the right weave is
  served and answers, until its brief 42 is built.
- The writer's view, from the first writing: 29.5 to 29.7 before the
  first real deploy, the rest after the tag. Read against the owner's
  word, the tag does not wait for them; the first deploy may.

**The check is green on the commit that is tagged**, on main, in the
pipeline, with `cue/check --test` in it.

## The steps, once the above is settled

1. The owner's decisions go in one decision in `design/decisions/`: the
   words above, and the answers to the open questions.
2. Land or close each open pull request. Stop new merges to main while the
   release is cut.
3. Bring the plan, the handoff and the README up to date in one documents
   pull request. Done in the documents pull request of 2026-12-11, once it
   merges; do it again for whatever merges after it.
4. Write the notes: `design/releases/v0.1.0.md`, a draft as of
   2026-12-11. Say what Stoe is, what a weave and a threading are at this
   version, where it runs and how far each was proved, the adapters, what
   is known not to work, and the open findings. Read it again against
   `main` on the day of the cut, and take "a draft" out of its top.
5. If the number changes, change `version` in the workspace `Cargo.toml`
   and let `Cargo.lock` follow; one pull request.
6. On the merged commit, with a green check: an annotated tag,
   `git tag -a v0.1.0 -m "Stoe 0.1.0"`, pushed.
7. `gh release create v0.1.0 --notes-file <the notes>`. The repository is
   public, so this is public: the owner says yes before it is run.
8. Only if the owner chose to ship a binary or images: that needs a
   release job in the pipeline first, since nothing is built by hand and
   amd64 is built only there. It is its own plan item, not a step here.
9. After: each weave's `versions` names the tag in place of a commit, and
   `hopecurrent/infra` reads Stoe's adapter files at the tag, not at
   `main`.

## Not known

- Whether the owner wants crates published; `publish = false` says no.
- What `releaseId` (decision 0025, the health reply) should say for a
  tagged build. Read from `crates/host/src/serve.rs`, `release_id`: it
  is the workspace's version, then `+` and twelve characters of
  `GITHUB_SHA` or `WORKERS_CI_COMMIT_SHA` as the build saw it. A weave's
  pipeline builds Stoe itself, so there `GITHUB_SHA` is the weave's
  commit, not Stoe's: a deployed sto would say `0.1.0+` and a commit of
  another repository. A laptop build says `0.1.0` alone (seen
  2026-12-11). Every build between two releases also says `0.1.0`, and
  only the wrong commit tells them apart.
- How far Fly.io and Cloudflare deploys work for real: no deploy has been
  made.

## Added the same day, from the session that built the weaves

A second session was asked for the same report and found this one already
merged. What it knew that is not said above:

**The steps are scripts, not commands typed by the owner.** The owner,
2026-12-11: "please NEVER tell me a bunch of commands to run. put it in a
script in the place it makes sense." So steps 6 and 7 above are one
script, `scripts/release`, written first as its own plan item: it refuses
unless the checkout is `main` with nothing changed, the check is green,
the version has no tag yet and the notes have that version's entry; it
asks before it pushes the tag and makes the release; `--dry-run` changes
nothing. It is not written yet.

**Never proven, by the reports of the workers that built them:**

- The Durable Object rename: `wrangler.jsonc` renames `LoomObject` to
  `StoObject` in a migration `v2` (#250). Wrangler and Cloudflare have
  never read it; the Worker-only code was compiled, not run.
- Wrangler builds for amd64 only (finding 111), which the owner's Mac
  does not run: no emulated containers.
- `scripts/deploy` has made dry runs only. `scripts/test-fly-image`
  passed on arm64; the host image has not been run on amd64.
- Mermaid and DOT from `sto graph` have never been rendered by their own
  tools. The SVG of the design loop's weave is far wider than it is tall
  (finding 116).
- Nothing in `./check` fails on a retired word in prose, so "loom" or
  "draft" can come back unseen.

**Findings a first reader would hit:** 46 and 69 (a Worker's tables are
never altered once made, so a second release cannot move the first's
data); 57, 64, 65, 68, 73, 78 and 109 (the README said things no longer
so; rewritten by the documents pull request of 2026-12-11); 105 (CI
installs its own tools and does not call `scripts/setup`); 118 and 139
(tests that failed on timing, fixed by #285). Finding 15 (the sto listened on `0.0.0.0`) was
fixed by #92: a sto listens on loopback unless told.

**There are four weave repositories, not one**, each pinning Stoe by
commit in `versions` and in a `$schema` URL, and each building Stoe from
source in its pipeline: `weave-template`, `weave-design-loop`,
`weave-code` and `weave-breakdown` (the last two made on 2026-12-11).
Step 9 above is four pull requests. All four are private on GitHub's free
plan, which refuses branch protection there, so nothing but the builder's
care holds their `main`.

**No weave has met a real model, a real GitHub issue or a real memory
server.** The design loop's `scripts/first-run` and
`scripts/compare --free` are the first contact and have not been run. If
a release should mean "one weave ran for real on it", a release candidate
(`v0.1.0-rc.1`) and one `scripts/first-run` against it is the proof.

## Who wrote what

The report is one session's, written 2026-12-11. Two more sessions were
asked the same thing the same day, found it here and added to it in
place of writing another. The session that built the weaves wrote the
part headed "Added the same day". The session that wrote decision 0036
added: "The host is still being moved", "What the org's spec says of a
release", the line on the repository's description, what `release_id`
reads, "Section 29 and the release", and the numbers of the findings
that fail on timing. The documents session of the evening of 2026-12-11
added the owner's word and "What the owner has decided", cut the five
questions to what is open, read the pull requests and the plan again,
and merged the two tables of the spec's rules into one. The session that
built 28.8 rewrote "The host is still being moved" as "The host is
written once", with what section 28 changed and the two differences
28.9 settled, and added the pull requests merged after, finding 139,
`cargo doc`, and the repository's description as it now reads.
