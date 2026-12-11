# Getting ready for Stoe's first release

Written 2026-12-11, for the session that cuts it. The owner asked for it:
"get ready to cut a release. write a report on what needs to be done and
the steps." Nothing here is decided but where it says so. Read `AGENTS.md`
and `design/handoff.md` first.

## Where Stoe stands, read on 2026-12-11

- **Stoe has never been released.** No tag, no GitHub release, no published
  image or binary. `Cargo.toml` says `0.1.0` and `publish = false`.
- **The repository is public.**
- **The pipeline has one job**, `check` (`.github/workflows/check.yml`).
  Nothing builds a binary or an image for anyone else, and nothing runs on
  a tag.
- **No one has said what a release of Stoe is.** No decision names what is
  shipped, how it is numbered, or what must be true first.
- **Nothing is deployed.** Every proof so far is on a laptop: `./check`,
  `wrangler dev`, Docker. Plan item 13.8 (the first deployed sto) is open.
  No ClickHouse Cloud service and no clickhouse-loom server exist yet.
- **Main moves fast, and mostly unread.** 166 commits since 2026-12-09,
  nearly all merged by their builder on a green check with no second
  reader.
- **The weave pins Stoe by commit** (`versions` in
  `hopecurrent/weave-design-loop`), not by a release.

## What the owner has to decide first

1. **What is shipped.** A tag and notes only; or also the `sto` binary
   (which platforms); or also the images (`containers/host`,
   `containers/command`) in a registry. Recommended for a first release: a
   tag, notes, and nothing built, since the one user pins by commit.
2. **The number.** `v0.1.0` matches `Cargo.toml`.
3. **What the release promises.** Whether weavecode 1, the threading's
   keys, the six events and the `stoe_events` table are held steady from
   here, or may still change without a new number.
4. **What is in and what waits.** Sections 27 and 28 of the plan, and the
   proposed section 29 (#270), are open. Say which the release waits for.
5. **Whether a release needs a real deploy first** (13.8), or a laptop
   proof is enough for `0.1.0`.

## What must be settled before the tag

**Open pull requests** (as of writing):

| | what | note |
|---|---|---|
| #263 | the ClickHouse table as dbmate migrations | waits for the owner's yes |
| for #269 | the ClickHouse adapter's own setup script | being built; stacks on #263; not to be merged by its builder |
| #270 | decision 0036, briefs 29.1 to 29.9 | another session's; the decision is marked decided since this was written, its points 8 to 15 chosen by the writer on the owner's word |
| #247 | a proposed rule on security choices, a draft | **its number, 0033, is taken on main**: give it the next free one before it merges |

**Security, before anything public is called a release:**

- Issue #246: four open points on a Worker's `WAYS_OUT` (any path goes on
  with the key; plain `http://` is taken; a redirect shows the address; a
  path prefix may not hold). Fix, or say in the notes that they stand.
- The changes at a boundary that merged unread. At least these want a
  second reader: `crates/worker/src/out.rs`, `crates/worker/src/git.rs`,
  `crates/worker/runner/index.js`, where a token or key is read
  (`crates/host`, `crates/server/src/command.rs`), `scripts/deploy`.
- A search of the whole tree for an address of one of the owner's servers
  or a secret (decision 0031). The repository is public.

**The documents say what is true:**

- `roadmap/sto.md`, "Where we are", is dated 2026-12-09 and speaks of
  looms and definitions. Rows of items that are merged still read as not
  done (seen: 23.18, 23.23a to 23.23e, 23.24, 24.7); check each against
  `git log`.
- `design/handoff.md` is from 2026-12-10.
- `README.md` has no word on how someone outside installs or runs a
  released Stoe.
- `quality/findings.md`: 69 rows are `open`. Go through them: each is
  fixed, waits with a plan item named, or is listed in the notes as known.
  Findings 118 and 128 are each a test that fails on timing, 128 about
  one run in three; a release's check should not be a coin toss.
- The repository's description on GitHub still reads "A loom checks one
  thing. Several looms together move work from start to finish." "Loom"
  is retired (decision 0033), and the description is the first thing a
  visitor to a public repository reads.

**The host is still being moved.** Section 28 writes the host once.
On main, read 2026-12-11 after #276: 28.1 to 28.5 are merged, so the
Worker and the laptop both run the one host. 28.6 (an ending and an
address read once) and 28.7 (every place passes one contract) are open.
Until 28.7 nothing holds the two places to the same behaviour but their
own tests. Cut after 28.7.

**What the org's spec says of a release.** `spec/` is pinned at
`e5c4b11`. These of its rules name a release or a repository that ships,
read from `spec/WORKING.md` and `spec/README.md` on 2026-12-11 and held
against main. Whether each binds Stoe, which is installed on no device,
is the owner's to say; none is made up here. The part added below by
the weaves' session lists five of these; this table adds three more and
what main holds for each.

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
(decision 1 above). The first three are small and hold whatever is
shipped.

**Section 29 and the release** (decision 0036, #270; the design loop's
brief 42). The owner, 2026-12-11: "immediately needs are deployment
scripts and health checks". None of it is built. What bears on a
release:

- `scripts/deploy` has never been run against a real account (item
  23.18, "Only a real account proves"). If the release waits for a real
  deploy (decision 5 above), that deploy is its first use.
- Items 29.5 to 29.7 make that deploy check itself: it refuses a weave
  that strands a held record, posts records after and sees where each
  ends, and puts back what ran before when a check fails. They wait on
  nothing in section 28 and can be built now. With them, `scripts/deploy`
  needs the sto's token in its environment; today it only checks the
  place has one.
- Items 29.1 to 29.4, a leaf that is a request and the health weave,
  wait on 28.4 and 28.5. They are not needed to tag.
- The design loop has no record that ends with no model called and
  nothing sent, so its deploy can ask only whether the right weave is
  served and answers, until its brief 42 is built.
- Whether the release waits for any of section 29 is decision 4 above.
  The writer's view: 29.5 to 29.7 before the first real deploy, the rest
  after the tag.

**The check is green on the commit that is tagged**, on main, in the
pipeline, with `cue/check --test` in it.

## The steps, once the above is settled

1. The owner's decisions go in one decision in `design/decisions/`.
2. Land or close each open pull request. Stop new merges to main while the
   release is cut.
3. Bring the plan, the handoff and the README up to date in one documents
   pull request.
4. Write the notes: `CHANGELOG.md`, or `design/releases/v0.1.0.md`. Say
   what Stoe is, what a weave and a threading are at this version, where
   it runs (a laptop, Fly.io, a Cloudflare Worker) and how far each was
   proved, the adapters (a file, ClickHouse), what is known not to work,
   and the open findings.
5. If the number changes, change `version` in the workspace `Cargo.toml`
   and let `Cargo.lock` follow; one pull request.
6. On the merged commit, with a green check: an annotated tag,
   `git tag -a v0.1.0 -m "Stoe 0.1.0"`, pushed.
7. `gh release create v0.1.0 --notes-file <the notes>`. The repository is
   public, so this is public: the owner says yes before it is run.
8. Only if the owner chose to ship a binary or images: that needs a
   release job in the pipeline first, since nothing is built by hand and
   amd64 is built only there. It is its own plan item, not a step here.
9. After: the weave's `versions` names the tag in place of a commit, and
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
  another repository. Read, not run. If so, every build between two
  releases also says `0.1.0`, and only the wrong commit tells them
  apart.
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
nothing.

**The org spec has rules for a release** (`hopecurrent/spec`, README), and
none is met yet. Decide with the first decision which hold for `0.1.0`:

| rule | what it asks |
|---|---|
| `git-protected-branches` | the server protects `main` and `release` |
| `test-end-to-end-marked-release-only` | the slow, whole-program tests carry a mark and run at release |
| `git-install-from-build-artifact` | an install is a build's output, never a checkout |
| `git-code-signed-release` | the build machine signs each release |
| `git-sbom` | a build writes its list of dependencies, SPDX or CycloneDX |

**Never proven, by the reports of the workers that built them:**

- The Durable Object rename: `wrangler.jsonc` renames `LoomObject` to
  `StoObject` in a migration `v2` (#250). Wrangler and Cloudflare have
  never read it; the Worker-only code was compiled, not run.
- Wrangler builds for amd64 only (finding 111), which the owner's Mac
  does not run: no emulated containers.
- `scripts/deploy` has made dry runs only. `scripts/test-fly-image`
  passed on arm64; the host image has not been run on amd64.
- Mermaid and DOT from `sto graph` have never been rendered by their own
  tools. The SVG of the design loop's weave is 2,797 px wide with its
  main path in the middle (finding 116).
- Nothing in `./check` fails on a retired word in prose, so "loom" or
  "draft" can come back unseen.

**Findings a first reader would hit:** 15 (the sto listens on `0.0.0.0`);
46 and 69 (a Worker's tables are never altered once made, so a second
release cannot move the first's data); 57, 64, 65, 68, 73, 78 and 109
(the README says things no longer so); 105 (CI installs its own tools and
does not call `scripts/setup`); 118 and 128 (tests that fail on timing).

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
part above this one. The session that wrote decision 0036 added: "The host is still being moved", "What the org's spec says of
a release", the line on the repository's description, what `release_id`
reads, "Section 29 and the release", and the numbers of the two findings that fail on timing (118 and
128; 125 is a stale sentence in `AGENTS.md`).
