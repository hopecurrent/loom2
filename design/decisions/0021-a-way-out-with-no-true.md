# 0021 — `passed`, `failed` and `otherwise` hold the state

Date: 2026-12-09. Decided by the owner. Supersedes part of decision 0020:
how `passed`, `failed` and `otherwise` are written in points 3 and 4, and
the first line of "Read without asking".

Decision 0020 read, without asking, that `passed`, `failed` and
`otherwise` are written `true`, with the state under `go`. The owner: "can
it just be a key no true?" JSON has no key without a value, so the key
holds the one thing the way out still has to say.

## Decision

1. **`passed`, `failed` and `otherwise` hold the state the way out goes
   to.** The owner: "Go with 1". `go` is not written beside them.

   ```json
   "move": [
     { "passed": "building", "when": { "ge": ["size", 3] } },
     { "passed": "queued" },
     { "failed": "refused" },
     { "after": "30m", "go": "stale" }
   ]
   ```

   ```json
   "move": [
     { "when": { "eq": ["kind", "draft"] }, "go": "parked" },
     { "otherwise": "building" }
   ]
   ```

2. **`go` is written beside `when` and `after`**, which hold a condition
   and a length of time. It stays a word of the language.

3. **A condition beside `passed` or `failed` is still `when`.**

## Read without asking

- `"passed": true`, and `go` beside `passed`, `failed` or `otherwise`, are
  read errors that say what is written in their place.

## What stands

- Decision 0020, apart from what is named above: its words, the shape of
  a definition, and its other readings.
- Which ways out a state may have. `passed` and `failed` follow any of the
  three commands, `run`, `take` or `query`, and are refused in a state
  with none. Beside a command only `after` may stand with them.

## Considered and not taken

The owner asked what else there was. Keeping `true`; a new word, `on`
(`{ "go": "queued", "on": "passed" }`); `move` as an object keyed by what
opens the way out; a way out as a short list read by position; `passed`
and `failed` as keys of the state; and a way out as one string with an
arrow.

## Consequences

- 22.40 writes `otherwise` so, and 22.14 writes `passed` and `failed` so.
  The Rust calls (22.13) mirror it.
