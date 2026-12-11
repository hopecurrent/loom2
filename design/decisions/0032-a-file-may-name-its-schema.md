# 0032 — A weave and a threading may name their JSON Schema

Date: 2026-12-10. Read without asking, by the standing rule of decision
0025: where the field has a standard, Stoe uses it. Adds to decision 0026,
point 8, which stands.

## Context

Plan item 24.7 made a JSON Schema for a weave and one for a threading
(`schema/`). JSON Schema names one key by which a JSON file says where its
schema is: `"$schema"`, at the top. Every editor that reads JSON Schema
reads it, with nothing set up. Stoe refused it: the reader of a weave and
of a threading each refuse a key they do not know, and the CUE and the
schemas made from it did the same (finding 115). An editor could find the
schema only by a mapping of file names.

## Decision

1. **A weave and a threading may say `"$schema"` at the top, a string.**
   Each reader reads it and sets it aside: it changes nothing a loom does,
   and a weave read and written again does not carry it.
2. **It is no word of weavecode**, as `weavecode` is none: `STOE-words`
   is unchanged, and the weavecode version stays 1.
3. **Any other value, `null` too, is a fault at its place**, as a value of
   the wrong type under any key is. Anywhere but the top it is a key not
   known there.
4. **Matching by the file's name stands** (decision 0026, point 8): a
   weave need not say `"$schema"`.

## Consequences

- `/health` and `sto dash` say the SHA-256 of the weave's bytes, as
  before. A weave that gains a `"$schema"` line has other bytes, and so
  another SHA-256, though the loom it makes is the same.
- A loom built before this refuses a weave or a threading that says
  `"$schema"`.
