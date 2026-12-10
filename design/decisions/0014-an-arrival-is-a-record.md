# 0014 — An arrival is a record, and may be the input to the one it names

Date: 2026-12-08. Decided by the owner. Supersedes two parts of decision
0006: that a returning record replaces or is merged into the one held, and
that the definition chooses an entry state by the upstream's name. The rest of
0006 stands: guards move records, and there is no trigger. Supersedes part of
decisions 0003, 0007, 0009, 0011 and 0012 (the start state, the builder's
entry states, what a condition reads, and what a host may know). Superseded in part by decisions 0016 and 0018 (points 3 and 4, for a
command that replaces its record), and by decision 0019 (points 5, 6 and 7:
a record no longer names another or is its input).

## Decision

1. **A record** is an identity, its data, a state, and the time it entered
   that state. Nothing else is kept about it.
2. **Every arriving record is a record of its own.** It is placed in an entry
   state and held under its own identity.
3. **The same identity again is the same record, and nothing happens.** No
   step is taken and it is shown to nothing. A record is never the same record
   but changed: a correction or a newer version is a new record that names
   the old one.
4. **Nothing is copied from one record to another, and nothing is replaced.**
5. **A record may name one existing record.** Naming something a record
   produced names that record.
6. **An arrival steps the records it is about: itself, and the one it
   names.** For that one step the named record's ways out are tried with the
   arriving record as the input. Afterwards the input is gone from its view;
   nothing about it is kept on the named record.
7. **A way out is conditioned on three things:** the record's own data, the
   time since it entered its state, and the input. The first building block
   is "a record of this type arrived"; a condition may also read the input's
   fields, and never writes them.
8. **The definition names its entry states; the host binds sources to them.**
   A definition says which of its states a record may arrive in. The host
   says, for each upstream and for records handed to it directly, which of
   those states a record of each type is placed in. A definition knows no
   upstream by name. A record from a source with no binding is refused. There
   is no default entry state.
   Narrowed by decision 0016, point 6: a result with no binding is not refused;
   it is the input to the record that ran the effect, and is not kept.

All of it, as code:

```c
void arrive(Record in, Time now) {
    if (store.has(in.id)) return;            // the same record again

    State *entry = entry_state(in.source, in.type);
    if (entry) {                             // an unbound result is not kept (0016)
        in.state      = *entry;
        in.entered_at = now;
        store.put(in);                       // being placed produces nothing
        move(&in, NULL, now);
    }

    // in.names: the record its dependsOn names; for a result, the record
    // that ran the effect (0016, point 6)
    Record *named = store.get(in.names);
    if (named) move(named, &in, now);
}

void move(Record *r, const Record *input, Time now) {
    for (Way w : ways_out[r->state])         // in written order
        if (w.condition(r, input, now)) {
            r->state      = w.to;
            r->entered_at = now;
            emit(effects_run_by(w, r, input));   // only a move produces
            emit(produced_on_entering(w.to, r));
            store.put(*r);
            return;
        }
}
```

## Why

The engine had no input. A record moved on its own data and the clock, and an
arrival could only start a record. So a record could not say "I sent
something out and I am waiting to hear back"; reply-or-timeout had the
timeout and not the reply. Decision 0006 worked around that by copying the
reply's fields onto the waiting record and keeping a list of what had been
copied. That let a sender overwrite a record's own terms, and the list was
there only to prop the copying up.

With the input passed to the step, a held record can move because another
arrived, and nothing has to be copied or remembered. A repeat is harmless
because the arriving record is already held (point 3), which is a lookup by
key.

This is the textbook transition function, state and input to state, which the
engine did not have. Erlang's `gen_statem` is the nearest thing in use: a
state, an event, and a state timeout.

## Consequences

- A record already in the loom that has no way out conditioned on an input is
  not moved by any arrival. Whether a late reply counts is written in the
  definition: a state either has a way out that listens, or it does not.
- A record that passes through a state with no listening way out misses a
  reply that arrives at that moment. The reply itself is held as a record.
- The one place two records touch is routing an arrival to the record it
  names: one lookup by key. Where the two are kept apart, it is one message,
  and a repeat of it is harmless.
- The three built-in definitions are rewritten: a reply is a record with its
  own way through, and the record waiting for it listens.
- The list of arrivals kept on a held record goes.
