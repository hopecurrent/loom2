# 0040 — The first release candidate

Date: 2026-12-11. Decided by the owner, in part. What is under "The
owner's words" is the owner's; what is under "Proposed by the writer" is
not, and the owner may change any of it. Adds to decision 0025, which
stands.

## Context

Stoe has never been released: no tag, no GitHub release, no published
binary or image (`git tag` and `gh release list --repo hopecurrent/stoe`
show none, read against `main` at `1de258b`). The workspace `Cargo.toml`
says `version = "0.1.0"` and `publish = false`. The repository is public.
Nothing is deployed: every proof is on a laptop.

`design/release.md` was written for the session that cuts the release,
and records answers the owner gave in another session the same day
(#283). The words below came after them.

On `main` since then: section 28 but 28.10 (one host, written once,
#264 to #268, #276, #277, #279 to #281); 26.4, a Worker's way out takes
only `https`, hides a redirect's address and holds its path (#289);
30.1 and 30.2, the ClickHouse adapter's setup script and `sto dash`
reading as a reader (#273, #287); 31.1 and 31.2, an event carries fields
of its record and the weavecode version is 0.1 (#288, #290, decision
0039). The design loop weave was moved onto Stoe's `main` at `0da0923`,
in weavecode 0.1 (`hopecurrent/weave-design-loop` #67). Section 29 is
written (decision 0036) and none of it is built.

## The owner's words

The owner, 2026-12-11, in this order:

1. "get ready to cut a release"
2. "I think we're ready for a release cut now. the release will start
   doing deployments, etc off main and see what needs to be brought back
   in"
3. then: "no just get all doc etc ready that you can"
4. after the weave was brought onto Stoe's main: "ok. after that it's
   release candidate time"
5. offered builders for a leaf that is a request (section 29) before the
   candidate: "no, i'll try and get that working inside weavecode. that's
   the whole point after all, to replace claude"
6. of what a running sto needs: "the weaves and sto don't use github at
   all while running. least not the first i'll test"
7. of publishing a weave's image through GitHub's registry: "not even
   sold on doing this through github, but it might be nice."

Read plainly:

- **A release candidate is cut now**, once the documents are ready (3,
  4). Its purpose is the one the owner gave the release (2): deployments
  are made from it, and what they find must be brought back into `main`.
- **Section 29 is not built for the candidate.** The owner turned down
  builders for a leaf that is a request and will try to build it with
  the design loop, in weavecode (5). So 29.1 to 29.4 are left to the
  design loop weave to build; the rest of section 29 (29.5 to 29.9) is
  not built before the candidate either, as nothing builds it now. This
  replaces, for section 29, the earlier answer in `design/release.md`
  that the release waits for sections 28 and 29.
- **A real deploy comes after the tag, not before.** The deploys are
  what the candidate is for (2), and the owner's earlier answer in
  `design/release.md` says the same order.
- **A running sto does not need GitHub**, at least for the first one the
  owner tests (6). What GitHub holds for a running sto is not on the
  candidate's path.
- **Publishing a weave's image through GitHub's registry is not
  decided** (7). Decision 0029 says a weave's pipeline publishes its
  image; where is left open, and the candidate does not wait for it.

## Proposed by the writer

None of these is the owner's word. Each is the writer's, for the owner to
change.

1. **The name is `v0.1.0-rc.1`**: the version `Cargo.toml` already says,
   with a pre-release part, as SemVer writes one. `Cargo.toml` is not
   changed for it.
2. **The candidate is a tag and notes only, and nothing is built.** An
   annotated tag on a commit of `main` with a green check, and a GitHub
   pre-release whose notes are `design/releases/v0.1.0-rc.1.md`. No
   binary, image or crate is published: each weave builds Stoe from
   source at a pinned commit, as it does today.
3. **Nothing is promised to hold steady from it.** Weavecode version
   0.1, the threading's keys, the six events, what `data` holds and the
   `stoe_events` table may all change before `v0.1.0`, with no new
   number. What the release promises is the owner's to say after the
   candidate.

## Not decided here

- What `v0.1.0` promises, and when it is cut.
- Whether anything is built for a release (a binary, an image, where an
  image is published).
- Whether 28.10 (decision 0038) lands before `v0.1.0`; the owner put it
  after the first release.

## Consequences

- `design/releases/v0.1.0-rc.1.md`: the candidate's notes, read against
  `main`. `design/releases/v0.1.0.md` stays the draft of the release
  itself.
- `design/release.md` says the candidate's steps as they now stand: the
  tag and the GitHub pre-release are what is left, and the repository is
  public, so the pre-release is public.
- Plan section 29 is marked as left to the design loop; 28.10 waits for
  after the first release, as before.
- A real deploy, to Fly.io and to Cloudflare, is made from the candidate
  after it is tagged, and what it finds comes back to `main` as findings
  and plan items.
