# 0009 — One writer per record

Date: 2026-12-08. Decided by the owner. Superseded in part by decisions 0010,
0013 and 0014.

## Decision

1. **The unit that needs a single writer is the record, not the loom.** At
   any moment one place decides what happens to a given record.
2. **A loom may run in many places.** Records in a loom do not interact: each
   walks the table alone, and a guard sees only its own record and the time.
   Narrowed by decision 0014, point 7: a guard also sees the input.
   So copies of one loom, on different machines, are fine as long as each
   record has one home.
3. **Any number of senders.** Who may deliver to a loom is not limited by
   this. A loom applies what arrives one at a time for each record.
4. **Three properties are kept, so that more than one writer for the same
   record stays possible later:**
   - a record arrives with an identity, and delivering it twice is safe;
   - a step is a pure function of the record and the time;
     narrowed by decision 0013, point 3: and of when it entered its state and
     what arrived for it;
   - everything a loom sends out is itself a record.
5. **More than one writer for the same record is not built now.** It is the
   direction that suits data living on people's own devices, and it is worth
   returning to.

## Why

"One writer per loom" would make a loom a single place, which is more central
than the owner wants and more than the design needs. Nothing in a table lets
one record affect another, so the stricter rule buys nothing.

## Consequences

- A host guarantees one writer per record, not per loom. A Durable Object does
  (one live instance per name, one thing at a time); a loom may be one object,
  or many, split by record.
- A guard or an effect that reads another record would break point 2. None
  does; a later item that wants one must come back to this decision.
- What is hard about point 5, for whoever returns to it: a record already sent
  out cannot be taken back if two copies decided differently before they met.
  Replaced by decision 0010.
