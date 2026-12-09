# 0013 — A host calls one thing: `step`

Date: 2026-12-08. Decided by the owner. Supersedes the two calls of decision
0012 (`deliver` and `pass`); the rest of 0012 stands. Supersedes part of
decisions 0001, 0002, 0006, 0007 and 0009 (the loop pass, and what a step
reads).

## Decision

1. **One call.** The engine offers `step`:

   ```
   (what arrived, the time now)
       →  (what was produced, an outcome for each arrival, when to wake next)
   ```

   "What arrived" may be empty: that is a timer. A delivery is `step` with
   something in its hand. This is a loom eating and producing, as one
   signature.
2. **The engine does no input or output.** No network, no clock, no timer. The
   host fetches from upstreams and hands the results in as arrivals; the host
   sends on what was produced. The engine reads and writes records only
   through the store the host gives it.
3. **Strictly pure for one record:**

   ```
   (a record, when it entered its state, what arrived for it, the time now)
       →  (the record after, what it produced, when it next needs looking at)
   ```

   Stepping a loom is that function applied to each record that has something
   arriving or whose time has come. Records do not interact (decision 0009),
   so nothing else is needed.
4. **The engine asks the store for two things:** the record an arrival is
   about, and the records whose wake time has passed. It never needs every
   record, so a loom with a great many parked records costs nothing to step.
5. **When to call is the host's choice.** "Accept now, move later" (decision
   0001) is a host calling `step` to answer a delivery and again on its timer.
   It is not two doors into the engine.
6. **The word is `step`**, the field's term for state and input in, state and
   output out. The small function in `loom-core` that chooses a record's way
   out, which has that name today, is renamed.

## Why

Two calls copied the shape of the HTTP surface. Under it there is one thing a
loom does. One signature with no input or output inside it is what can run in
a process, in a Durable Object, in a test, or on a phone, unchanged.

## Consequences

- An effect that reaches outside (starting a sandbox, sending a message) is
  not performed by the engine. `step` returns it as something produced, and
  the host or another loom performs it.
- Plan items 16.6 and 16.7 are rewritten for one call.
