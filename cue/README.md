# cue — the shape of a weave and a threading, in CUE

Schemas, written in [CUE](https://cuelang.org), for the two files a person
writes for stoe: a **weave** (`weavecode.cue`, `#Weave`) and a **threading**
(`threading.cue`, `#Threading`). They say what is wrong with a file without
starting a stoe: in an editor, in CI, or for an agent that just wrote one.

They mirror the stoe's own reader and are not a second authority. The stoe
needs no CUE to run, and the Worker never sees it. Where a schema and the
stoe disagree, the schema is the bug.

## Use

```sh
cue/check examples/intake/intake.stoe.json   # a weave
cue/check examples/dev.json                 # a threading
cue/check --strict examples/dev.json        # and the typos the stoe accepts
cue/check --test                            # the fixtures and the examples
```

`cue/check` needs `cue` on the PATH, or `CUE=<path to cue>`. It may be run
from any folder: `../cue/check ../examples/dev.json` from `crates/` is the
same check. Plain `cue` works too, from stoe's root:
`cue vet -d '#Weave' cue/ my-weave.json`; from another folder, name the
schema files in place of the folder:
`cue vet -d '#Weave' path/to/cue/weavecode.cue path/to/cue/threading.cue my-weave.json`.

## What is checked

`#Weave` holds a weave to what the reader in
`crates/engine/src/define/document.rs` reads, and to the checks a stoe makes
before it is built (`STOE-construct`), worded as the stoe words them:

- `"weavecode": 0.1`, which a weave must say, and `"$schema"`, which it may,
  a string;
- the keys of the weave, a state and a way out, each refusing a key it does
  not know, and `passed`, written `completed` since decision 0023;
- `go`, `otherwise`, `completed`, `failed`, and at most one condition beside;
- conditions: one key each, comparisons of a field's name and a value;
- lengths of time, as in `"10m"`; a command as a string or a non-empty list;
- no rows; two commands in a state; a way out written after one with no
  condition; `completed` or `failed` in a state with no command; a way out of a
  state with a command that is not `completed`, `failed` or `after`; a start
  the stoe does not have.

`#Threading` holds a threading to `Threading` in
`crates/engine/src/host.rs`: its keys, `"$schema"` among them, leaves,
the token, `log_keep`'s size, adapters and the six event types. It refuses
`null` under an optional key, which the stoe reads as no key.

`--strict` adds two checks the stoe does not make, for what is most likely
a typo:

- a way out to a state not written under `state` (`#StrictWeave`). The stoe
  makes such a state, with no way out, and a record that reaches it stays;
- a leaf in the threading that no state's command names
  (`#WeaveAndThreading`).

## How the schemas are kept true

`testdata/weave` and `testdata/threading` each hold `ok/` and `bad/` files.
`cue/check --test` holds the schemas to them, and
`crates/server/tests/cue-fixtures.rs` holds the stoe to the same files.
`./check` runs both, so it fails if the schemas or the stoe stop agreeing
with them. A change to what the
stoe reads adds a fixture here, and the schema follows.

The two agree on whether a file is read, not on the words: a refusal by the
stoe and one by CUE may be worded differently, and CUE's own errors for an
object that fits none of its shapes ("empty disjunction") are less plain
than the stoe's.

## The JSON Schemas, for an editor

`schema/weavecode.schema.json` (from `#Weave`) and
`schema/threading.schema.json` (from `#Threading`) are JSON Schema, draft
2020-12, made from these files by `schema/make`, which runs `cue def --out
jsonschema` with the cue `scripts/setup` pins. Never edit them by hand:
change the CUE and run `schema/make`. `./check` runs `schema/make --check`
and fails when either is not what cue makes of `cue/` now, and
`crates/engine/tests/schema.rs` holds them, with another validator, to the
fixtures and the examples.

They give an editor completion, a description of each key on hover, and
the faults of shape: a key not known, a value of the wrong type, a way out
with no `go`, `otherwise`, `completed` or `failed`, no `start`. They are
not the whole check. These bad fixtures pass them, and `cue/check` and
`stoe check` refuse each:

- what needs the whole weave, which the CUE says with comprehensions that
  `cue def --out jsonschema` leaves out: `no-rows`, `two-commands`,
  `unknown-start`, `dead-way-out`, `no-command`, `dead-after-command`,
  `beside-command`;
- `when` and `after` on one way out (`two-conditions`): an `error()`
  beside two optional keys, also left out;
- on the right of a comparison, an object whose one key is `value`, or is
  `field` or `query` with a value not a string (`expr-value-key`,
  `expr-field-number`): CUE says such a key may not be there, and the
  generator writes that it may hold anything.

`--strict`'s two checks are not in them either. Run `stoe check` (or
`cue/check`) before a weave is deployed.

### Picking the schema up

A weave or a threading may say where its schema is, with `"$schema"` at
the top (decision 0032). An editor that reads JSON Schema, as VS Code,
a JetBrains editor and `vscode-json-languageserver` do, then finds it with
nothing set up:

```json
{
  "$schema": "https://raw.githubusercontent.com/hopecurrent/stoe/main/schema/weavecode.schema.json",
  "weavecode": 0.1,
  "start": "queued",
  "state": { … }
}
```

and in a threading, `"$schema":
"https://raw.githubusercontent.com/hopecurrent/stoe/main/schema/threading.schema.json"`.
`stoe check`, a stoe, `cue/check` and the schemas read the key and set it
aside; a `$schema` that is not a string is a fault, and anywhere but the
top it is a key not known there. The weave's SHA-256 in `/health` is of
its bytes, so the line changes it.

Or map the schema to the file's name in the editor, and add nothing to
the file. In VS Code, in `.vscode/settings.json`:

```json
"json.schemas": [
  { "fileMatch": ["*.stoe.json"],
    "url": "https://raw.githubusercontent.com/hopecurrent/stoe/main/schema/weavecode.schema.json" },
  { "fileMatch": ["threading*.json"],
    "url": "https://raw.githubusercontent.com/hopecurrent/stoe/main/schema/threading.schema.json" }
]
```

`url` may be a path in the workspace instead, as `./schema/weavecode.schema.json`
in stoe itself. A JetBrains editor maps a schema to a file pattern under
Settings, Languages & Frameworks, Schemas and DTDs, JSON Schema Mappings;
an editor that runs `vscode-json-languageserver`, as Neovim and Helix can,
takes the same `json.schemas` setting. A weave's file is named
`<name>.stoe.json` (decision 0026, point 8), as every weave under
`examples/` is, and the stoe started from it is called `<name>`. A weave
named otherwise is still read everywhere: list its name in `fileMatch`.
A threading's name has no rule: list yours.
