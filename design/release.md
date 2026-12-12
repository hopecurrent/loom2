# Getting ready for stol's first release

Written 2026-12-11, for the session that cuts it. The owner asked for it:
"get ready to cut a release. write a report on what needs to be done and
the steps." Rewritten late the same day for the first release candidate,
`v0.1.0-rc.1`, against `main` at `1de258b` and the pull requests then
(none open). Read `AGENTS.md` and `design/handoff.md` first.

- The candidate's decision: `design/decisions/0040-the-first-release-candidate.md`.
- The candidate's notes: `design/releases/v0.1.0-rc.1.md`.
- The draft notes of the release itself: `design/releases/v0.1.0.md`.

## What the owner has said

The owner, 2026-12-11, in this order (decision 0040 reads them):

- "get ready to cut a release"
- "I think we're ready for a release cut now. the release will start doing deployments, etc off main and see what needs to be brought back in"
- "no just get all doc etc ready that you can"
- after the design loop weave was brought onto stol's `main`: "ok. after that it's release candidate time"
- offered builders for a leaf that is a request (section 29) before the candidate: "no, i'll try and get that working inside weavecode. that's the whole point after all, to replace claude"
- "the weaves and stol don't use github at all while running. least not the first i'll test"
- of publishing a weave's image through GitHub's registry: "not even sold on doing this through github, but it might be nice."

Earlier the same day, in the weaves' session (#283), the owner answered
the first writing's questions:

1. What is shipped: "Tag and notes only". Nothing is built.
2. The number: `v0.1.0`, as `Cargo.toml` says; the owner did not object.
3. What the release promises: "we will see what it promises after release candidate is done."
4. What it waits for: "wait for both", sections 28 and 29. For section
   29, the owner's later word above replaces this: the candidate does
   not wait for it, and the design loop is to build it (decision 0040).
5. A real deploy first: "let's deploy on cloudflare and fly.io and
   run/test with endpoints, models, etc. full suite. not that we've got
   a suite", and the order: "don't do it yet we'll first cut a release
   candidate, then do that stuff".

## The order

1. The documents are made true, and the candidate's decision written
   (decision 0040; the pull request
   `docs: the documents for the first release candidate`).
2. **The candidate is tagged, `v0.1.0-rc.1`, and published as a GitHub
   pre-release with its notes.** Left; the steps are below.
3. From the candidate: a deploy to Fly.io and to Cloudflare, and real
   runs against endpoints and models, by a suite that does not exist yet.
   No deploy and no real run is started before the tag.
4. What the deploys find comes back to `main` as findings and plan items.
5. The owner says what the release promises; then `v0.1.0`, its notes
   made from `design/releases/v0.1.0.md` read again.

## What is settled for the candidate

- **The words.** Decision 0040 holds the owner's words and the writer's
  three proposals: the name `v0.1.0-rc.1`, a tag and notes only with
  nothing built, and nothing promised to hold steady. The tag and the
  pre-release are public, as the repository is; the owner says yes to
  that.
- **Open pull requests: none**, read 2026-12-11 with
  `gh pr list --repo hopecurrent/stol --state open`.
- **Open issues: none.** Issue #246, the four points on a Worker's
  `WAYS_OUT`, is closed: 26.4 (#289) settled three, and the fourth,
  limiting methods and paths, is the key's issuer's (plan item 26.4).
  The notes say what stands (finding 141).
- **Section 28 is on `main`, but 28.10**, which waits for after the
  first release (decision 0038). Sections 30 and 31 are on `main`
  (#273, #287, #288, #290).
- **Section 29 is not built**, and is left for the design loop to build
  (decision 0040). The notes say so under "Decided and not built".
- **The documents say what is true**: `README.md` (#292), `guides/`,
  `roadmap/stol.md`, `design/handoff.md` and the candidate's notes.
- **No address and no secret in the tree.** A search of the whole tree
  and its history, done 2026-12-11 against `main` before #283, for IPv4
  addresses, hostnames on `fly.dev`, `workers.dev`, `clickhouse.cloud`,
  `pages.dev`, `ts.net` and `.internal`, and the usual shapes of a token
  or private key, found only test fixtures (`clickhouse.example`,
  `abc.clickhouse.cloud`, `a.internal`). Run again over the tree at
  `1de258b` (not its history) for IPv4 addresses, those hostnames and
  the shapes of a GitHub, OpenAI or AWS key or a private key: only
  placeholders (`*.example.workers.dev`, `an-app.fly.dev`,
  `my-issues.fly.dev`, `abc123.eu-west-1.aws.clickhouse.cloud`) and
  loopback.
- **`Cargo.toml` is not changed.** It says `0.1.0`; a build of the
  candidate says `0.1.0` in `releaseId`.

## What is left: the tag and the pre-release

On the commit of `main` that merges the documents pull request, or a
later one, once the check is green on it in the pipeline. Not run by the
session that wrote this. The session that cuts the candidate runs them,
from a checkout of `main` at that commit with nothing changed:

```sh
git tag -a v0.1.0-rc.1 -m "stol 0.1.0-rc.1" && git push origin v0.1.0-rc.1
gh release create v0.1.0-rc.1 --repo hopecurrent/stol --verify-tag --prerelease --title "stol 0.1.0-rc.1" --notes-file design/releases/v0.1.0-rc.1.md
```

Before them: `git log origin/main` names the commit, and
`gh run list --repo hopecurrent/stol --branch main --limit 1` shows its
check green. After them: the notes say in their first lines that the
candidate is tagged, at which commit, in a documents pull request.

The owner asked that steps be one script, not commands typed by the
owner: "please NEVER tell me a bunch of commands to run. put it in a
script in the place it makes sense." `scripts/release` is not written. It
would refuse unless the checkout is `main` with nothing changed, the
check is green, the tag does not exist and the notes are there; ask
before it pushes the tag and makes the release; and change nothing with
`--dry-run`. For the candidate the two commands above are run by the
session that cuts it, not by the owner. Whether `scripts/release` is
written before `v0.1.0` is its own plan item, not yet in the plan.

## After the tag

- The deploys to Fly.io and Cloudflare (step 3 of the order).
  `scripts/deploy` has made dry runs only (23.18), and checks only that
  the place serves the weave: section 29 is not built.
- Each weave's `versions` may name the tag's commit. The design loop
  weave pins `5d887e5` (`0da0923` on `main` since history was rewritten on
  2026-12-12), a commit before the documents pull request;
  `weave-template`, `weave-code` and `weave-breakdown` pin `cd56549` (`c7c0c98` on `main` now),
  before weavecode 0.1, and their weaves say `"weavecode": 1`, which the
  candidate refuses.
- `hopecurrent/infra` reads stol's adapter files at the tag, not at
  `main`.

## What the org's spec says of a release

`spec/` is pinned at `e5c4b11`. These of its rules name a release or a
repository that ships, read from `spec/WORKING.md` and `spec/README.md`
on 2026-12-11 and held against `main` at `1de258b`. Whether each binds
stol, which is installed on no device, is the owner's to say; none is
made up here.

| rule | what it asks | main today |
|---|---|---|
| `git-license-and-conduct-files` | `LICENSE` and `CODE_OF_CONDUCT.md` at the root | `LICENSE` is there; `CODE_OF_CONDUCT.md` is not |
| `git-security-policy-file` | a `SECURITY.md` at the root of a repository that ships a program | not there |
| `git-spdx-license-identifier` | `SPDX-License-Identifier:` near the top of every code file | 0 of 139 `.rs`, `.js` and `.ts` files have it |
| `git-protected-branches` | the server protects `main` and `release` | `main` is protected, with `check` required; there is no `release` branch |
| `test-end-to-end-marked-release-only` | a test that runs the whole program as a person does is marked, and runs at release, not at merge | no mark and no release run: every test runs in `./check` |
| `git-code-signed-release` | a build machine signs each release it builds | nothing builds or signs; the spec says "Not yet checked" |
| `git-sbom` | a build writes what it contains, in SPDX or CycloneDX, beside the release | nothing writes one; "Not yet checked" |
| `git-install-from-build-artifact` | an install is a copy of a build, never a checkout | a weave's pipeline checks stol out at a commit and builds it; "Not yet checked", and the spec says the owner has not confirmed the reading |

The last three matter only if something is built for a release; the
candidate builds nothing. The first three are small and hold whatever is
shipped; the candidate does not wait for them.

## Where stol stands, read on 2026-12-11 at `1de258b`

- **Never released.** No tag, no GitHub release, no published image or
  binary. `Cargo.toml` says `0.1.0` and `publish = false`.
- **The repository is public.** Its description on GitHub: "A stol
  checks one thing. Several stols together move work from start to
  finish."
- **The pipeline has one job**, `check` (`.github/workflows/check.yml`),
  on pull requests, pushes and the merge queue. Nothing builds a binary
  or an image for anyone else, and nothing runs on a tag.
- **Nothing is deployed.** Every proof is on a laptop: `./check`,
  `wrangler dev`, Docker. 13.8 (the first deployed stol) is open.
- **Merged unread.** None of the 259 merged pull requests carries a
  review on GitHub. The changes at a boundary that want a second reader:
  `crates/worker/src/out.rs`, `crates/worker/src/git.rs`,
  `crates/worker/runner/index.js`, where a token or key is read
  (`crates/host`, `crates/server/src/command.rs`), `scripts/deploy`.
- **67 findings are `open`** in `quality/findings.md`; the candidate's
  notes name those a deployer would meet.

## Never proven, by the reports of the workers that built them

- The Durable Object rename: `wrangler.jsonc` renames `LoomObject` to
  `StoObject` in a migration `v2` (#250) and that to `StolObject` in `v3`
  (decision 0041). Wrangler and Cloudflare have
  never read it.
- Wrangler builds for amd64 only (finding 111), which the owner's Mac
  does not run: no emulated containers.
- `scripts/deploy` has made dry runs only. `scripts/test-fly-image`
  passed on arm64; the host image has not been run on amd64.
- Mermaid and DOT from `stol graph` have never been rendered by their own
  tools. The SVG of the design loop's weave is far wider than it is tall
  (finding 116).
- Nothing in `./check` fails on a retired word in prose, so "loom" or
  "draft" can come back unseen.
- No weave has met a real model, a real GitHub issue or a real memory
  server. The design loop's `scripts/first-run` and
  `scripts/compare --free` are the first contact and have not been run.

There are four weave repositories, each pinning stol by commit in
`versions` and in a `$schema` URL, and each building stol from source in
its pipeline: `weave-template`, `weave-design-loop`, `weave-code` and
`weave-breakdown`. All four are private on GitHub's free plan, which
refuses branch protection there, so nothing but the builder's care holds
their `main`.

## Not known

- Whether the owner wants crates published; `publish = false` says no.
- What `releaseId` (decision 0025, the health reply) should say for a
  tagged build. Read from `crates/host/src/serve.rs`, `release_id`: the
  workspace's version, then `+` and twelve characters of `GITHUB_SHA` or
  `WORKERS_CI_COMMIT_SHA` as the build saw it. In a weave's pipeline
  `GITHUB_SHA` is the weave's commit, not stol's. Every build between two
  releases says `0.1.0`, the candidate's included.
- How far Fly.io and Cloudflare deploys work for real: no deploy has been
  made.

## Who wrote what

The report is one session's, written 2026-12-11. Two more sessions were
asked the same thing the same day and added to it: the session that
built the weaves (the steps as a script, what was never proven, the four
weave repositories) and the session that wrote decision 0036 (the spec's
rules, `release_id`, section 29). The documents session of that evening
added the owner's word; the session that built 28.8 wrote what section
28 changed for a host, now in the candidate's notes. The session that
wrote decision 0040 rewrote it for the candidate: the owner's later
words, the order, what is settled and what is left, the two commands,
and the counts read again at `1de258b`. What it held before is in the
history of this file.
