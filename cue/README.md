# cue — the shape of a draft and a threading, in CUE

Schemas, written in [CUE](https://cuelang.org), for the two files a person
writes for Stoe: a **draft** (`weavecode.cue`, `#Draft`) and a **threading**
(`threading.cue`, `#Threading`). They say what is wrong with a file without
starting a loom: in an editor, in CI, or for an agent that just wrote one.

They mirror the loom's own reader and are not a second authority. The loom
needs no CUE to run, and the Worker never sees it. Where a schema and the
loom disagree, the schema is the bug.

## Use

```sh
cue/check examples/intake/intake.json      # a draft
cue/check examples/dev.json                # a threading
cue/check --strict examples/dev.json       # and the typos the loom accepts
cue/check --test                           # the fixtures and the examples
```

`cue/check` needs `cue` on the PATH, or `CUE=<path to cue>`. It may be run
from any folder: `../cue/check ../examples/dev.json` from `crates/` is the
same check. Plain `cue` works too, from Stoe's root:
`cue vet -d '#Draft' cue/ my-draft.json`; from another folder, name the
schema files in place of the folder:
`cue vet -d '#Draft' path/to/cue/weavecode.cue path/to/cue/threading.cue my-draft.json`.

## What is checked

`#Draft` holds a draft to what the reader in
`crates/engine/src/define/document.rs` reads, and to the checks a loom makes
before it is built (`LOOM-construct`), worded as the loom words them:

- `"weavecode": 1`, which a draft must say;
- the keys of the draft, a state and a way out, each refusing a key it does
  not know, and `passed`, written `completed` since decision 0023;
- `go`, `otherwise`, `completed`, `failed`, and at most one condition beside;
- conditions: one key each, comparisons of a field's name and a value;
- lengths of time, as in `"10m"`; a command as a string or a non-empty list;
- no rows; two commands in a state; a way out written after one with no
  condition; `completed` or `failed` in a state with no command; a way out of a
  state with a command that is not `completed`, `failed` or `after`; a start
  the loom does not have.

`#Threading` holds a host document to `HostDocument` in
`crates/engine/src/host.rs`: its keys, leaves, the token, adapters and the
six event types. It refuses `null` under an optional key, which the loom
reads as no key.

`--strict` adds two checks the loom does not make, for what is most likely
a typo:

- a way out to a state not written under `state` (`#StrictDraft`). The loom
  makes such a state, with no way out, and a record that reaches it stays;
- a leaf in the threading that no state's command names
  (`#DraftAndThreading`).

## How the schemas are kept true

`testdata/draft` and `testdata/threading` each hold `ok/` and `bad/` files.
`cue/check --test` holds the schemas to them, and
`crates/server/tests/cue-fixtures.rs` holds the loom to the same files, so
`./check` fails if the loom stops agreeing with them. A change to what the
loom reads adds a fixture here, and the schema follows.

The two agree on whether a file is read, not on the words: a refusal by the
loom and one by CUE may be worded differently, and CUE's own errors for an
object that fits none of its shapes ("empty disjunction") are less plain
than the loom's.
