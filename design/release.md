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
| #270 | decision 0036 proposed, briefs 29.1 to 29.9 | another session's |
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
  Finding 125 is a test that fails on timing; a release's check should not
  be a coin toss.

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
  tagged build.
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
