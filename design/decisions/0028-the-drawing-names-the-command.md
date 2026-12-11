# 0028 — The drawing names each state's command

Date: 2026-12-11. Decided by the owner. Supersedes part of decision 0026:
the second sentence of point 3.

## Decision

1. **A state with a command says its verb and its command in the
   drawing.** `sto graph` writes `take work` under `queued` and `run
   check` under `checking`, so a `passed` or `failed` out of a state reads
   as how that state's command ended. A command written as a string is
   drawn as it is; one written as a list, as JSON.

2. **No state is drawn as waiting.** Decision 0026 said "a state where a
   record waits (`take`) is drawn apart from one where a command runs
   (`run`)". Decision 0027 had already said that `take` is a command the
   loom runs and not a record waiting to be picked up. The verb under the
   state's name is what sets `take`, `run` and `query` apart; the drawing
   has no colours of its own.

## Why

The owner, reading the dev example drawn as 0026 had it: "diagram doesn't
make sense. I go to queued. then wait? what passes? what fails?
nonsensical." The drawing showed `passed` and `failed` with nothing to say
what had passed, and called a state that runs a command a place to wait.
Shown the drawing with each command under its state: "seems fine".

The colours 0026 asked for were also unreadable in a dark theme: they set
a fill and no colour for the text.

## Consequences

- Plan item 24.4 is built to this, not to the sentence of 0026 it
  replaces.
- 24.11 and 24.12, which draw the same drawing in an editor and a
  dashboard, inherit it. A count in each state (24.12) goes beside the
  command, not in place of it.
