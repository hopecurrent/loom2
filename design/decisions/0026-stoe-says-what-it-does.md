# 0026 — Stoe says what it does: check, graph, a dashboard, editors

Date: 2026-12-10. Decided by the owner. Supersedes the part of decision
0025 that put `loom check` after the first deploy. Adds to decisions 0023
and 0025. Superseded in part by decision 0028 (point 3,
its second sentence).

A loom today says almost nothing to a person. From outside there is the
manifest, `GET /held`, and `curl` with a token. The owner: "communication
is key. it does things and we need tools that ship with it to communicate
what it does. and possibly what it is doing while running." And: "it's
got no UX really."

## Decision

1. **Stoe ships the tools that say what it does.** They are part of the
   project, not left to whoever deploys it.

2. **`sto check` checks a draft.** It reports every fault, not the first,
   each with its line and column, as text or, with `--json`, as data an
   editor or a pipeline reads. Given a threading, it also checks that each
   command is found, and says where it looked. It is the checks a host
   already makes before it starts: one checker, not two.

3. **`sto graph` draws a draft.** The owner: "no, i don't want a wsiwyg.
   but the visualizer and validator is important." A draft is still
   written as text; the drawing is read from it and never written back.
   A state where a record waits (`take`) is drawn apart from one where a
   command runs (`run`), and the start and the states with no way out are
   marked.

4. **`sto check` and `sto graph` come before the first deploy.** Both read
   a file and print; they touch no clock and no network.

5. **`sto dash` is a dashboard, and a command of its own.** The owner:
   "at the very least it should come with a basic dashboard … current
   state, recent events, links to more details, etc." It is not served by
   a loom: one page shows several looms. It reads and changes nothing.

6. **The dashboard's history comes from an adapter, not from a loom.**
   Decision 0023, point 3, stands: a loom keeps no list of events. What a
   loom holds now, and each held record's log, it reads from the loom.
   What happened before, the records that are gone included, it reads
   from where an adapter wrote the events.

7. **Editors get a schema, a language server and a VS Code extension.**
   The owner: "needs some kind of editor plugin - I think. not everyone
   uses an llm all day right? anyway, even if they do, should have some
   integrations." The schema gives any editor completion and the plain
   faults. `sto lsp` gives every fault `sto check` finds, going to the
   state a way out names, and renaming a state everywhere. The extension
   is the language server and a drawing of the draft that changes as it
   is typed.

8. **A draft's file ends in `.sto.json`.** The owner: ".sto.json or just
   .sto". `.sto.json` is taken: every editor already reads it as JSON,
   and the schema is matched by the file's name, with nothing added to
   the draft.

## Read without asking, by the standing rule of decision 0025

- The drawing is Mermaid's `stateDiagram-v2` unless asked otherwise;
  `--format dot` and `--format svg` are the others.
- The schema is JSON Schema, draft 2020-12, and is offered to SchemaStore
  for `*.sto.json`.
- The language server speaks the Language Server Protocol over stdio.
- `sto dash` is given threadings, as a host is: from each it learns the
  loom's address, its token's environment variable, and its adapters, and
  so where its events are. It reads the file adapter's file and
  ClickHouse, the two adapters of item 23.11.
- `sto dash` listens on `127.0.0.1`, as a host does, and asks each loom
  again every few seconds. Watching is still put off (decision 0023).
- A record on the page links to its log, `GET /records/{id}`.

## Consequences

- `loom check` leaves the list in section 23 of the plan of things not
  before the first deploy.
- The drafts under `examples/` are renamed to `*.sto.json`, best in the
  sweep of names (23.16).
- A draft with faults is now refused three times over: by the editor, by
  `sto check` in a pipeline, and by the host at its start. All three are
  the same checks.
