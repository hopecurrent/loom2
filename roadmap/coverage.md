# Coverage

Replaced by [`loom.md`](loom.md) on 2026-12-08: its boxes are there now. Kept
because older briefs name it.

Draft, 2026-12-07. The instruction: every commit runs coverage, and everything
checked in has tests. This plan is how that becomes true rather than hoped for.

**This file wins** over any brief written from it.

## Where it stands

`./check` runs fmt, clippy with the denied lints, every test inside the coverage
measurement, and fails under **93% of lines**. Measured today:

| file | lines | covered | why not more |
|---|---|---|---|
| `core/src/guard.rs` | 109 | 100% | — |
| `core/src/types.rs` | 76 | 95% | `Debug`/`Display` arms |
| `core/src/walk.rs` | 235 | 98.7% | three lines in the refusal path |
| `server/src/wiring.rs` | 91 | 98.9% | one line |
| `server/src/domains/dev.rs` | 241 | 98.8% | three lines |
| `server/src/domains/ci.rs` | 146 | 96.6% | five lines |
| `server/src/engine.rs` | 232 | 96.6% | eight lines: the `no record` arm, effect ordering |
| `server/src/http.rs` | 196 | 97.5% | five lines |
| `server/src/weave.rs` | 264 | **86.4%** | 36 lines: upstream discovery, refusal paths |
| `server/src/main.rs` | 45 | **0.0%** | no test at all |
| total | 1635 | 93.5% | |

The total hides both ends of that table. That is the problem this plan fixes.

## The four items

### C1 — `main.rs` has no test

99 lines, 45 instrumented, 0% covered. Split the command line from the serving,
so `Cli::parse` and `run(cli)` are testable without a process: a test asserts
that `--table dev` chooses the dev table and that no `--table` is a construction
error; a second binds port 0 and fetches the manifest. **S.**

### C2 — `weave.rs`, 36 uncovered lines of 264

The uncovered half is the part that matters: upstream discovery by manifest,
`start_ci` with and without an upstream, and the paths where a submitted record
is refused. The e2e file already starts both looms in process — this extends it
and adds the refusal cases it does not cover. **M.**

### C3 — where the tests live, before more of them are written

`roadmap/construction-and-errors.md` §9c. Behaviour to
`crates/<crate>/tests/`; a private-access test inline with its body in a sibling
file (`walk/tests.rs`). Do it *with* C1 and C2 so the new tests land in the right
home the first time. **S/M.**

### C4 — the gate that keeps it

Two mechanisms in `./check`, both deterministic:

- **per-file floor** — every file at 90% or above, read from
  `cargo llvm-cov --json` (`files[].summary.lines`). A file that cannot reach it
  carries a reason in a comment beside the code, and appears in a list in this
  file; the list is the exemption, not a lowered floor.
- **diff coverage** — every line changed since the merge base is covered. The
  JSON carries per-line hit counts in `files[].segments`, so this is the changed
  ranges from `git diff --unified=0` intersected with lines with zero hits. This
  is the one that makes "all the code we check in has tests" a property of each
  commit rather than of the average.

The total floor stays at 93 as a coarse ratchet; C4 is what enforces the rule.
**S.**

## Order

C1 and C2 wait for `main.rs` and `weave.rs` to stop moving (W1, then W2 in
`roadmap/a-working-loom.md`); tests written against code that is about to change
are written twice. C3 rides with them. C4 lands last, when there is something for
it to pass.

## Not in this plan

Mutation testing, coverage of generated code, a badge, or 100%. The floor is a
floor: it says the tests exist and touch the lines, not that they are good.
