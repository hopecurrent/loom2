# 0010 — A record sent out is a claim, and truths add up

Date: 2026-12-08. The owner's guiding premise, written down. Supersedes the
last consequence of decision 0009 ("a record already sent out cannot be taken
back").

## Premise

1. **Each loom produces a truth.** What it sends out is its claim, made by its
   own gate.
2. **Downstream verifies independently.** No loom trusts an upstream's gate
   (`LOOM-weave-reverify`). The coder says "works on my machine"; the ci loom
   runs the commit itself before it produces the merge.
3. **Truths add up.** Two looms, or two copies of one loom, that reach the
   same truth have said one thing. Two different claims are both kept, and
   whoever consumes them checks.
4. **Nothing is taken back.** A record sent out is never retracted. If it was
   wrong, the loom that checks it says so, and that is a new record.

So two copies of a loom deciding before they have met is not, in itself, a
problem to solve.

## Where it is known to strain

Left open on purpose. These are the places to look first when it breaks:

- **Exactly one.** A winner, a holder, a next number. Two copies may each name
  one. Downstream needs a rule that picks the same one from the same claims.
- **Claims about absence.** "Nobody objected before the deadline" can be made
  false by a record that arrives late. Such a claim needs its "as of".
- **Things that run out.** A balance, a seat, a quota. Two approvals against
  the same amount are both true and together too many.
- **Effects outside the weave.** A merge, a payment, a message to a person.
  The record can be checked again; the world cannot be asked to forget.

For the last two, decision 0009 already gives the remedy when one is needed:
that record has one home.
