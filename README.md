# Loom

A loom checks one thing. Several looms together move work from start to
finish, with no central server and no step that can be skipped or weakened.

---

Say you're hiring. An application goes through stages: received, phone
screen, interview, offer. Each stage has rules. The phone screen happens
after the application is reviewed. The interview only happens if the phone
screen passed. The offer only goes out if the interview panel approved and
the reference check came back.

You could track this in a spreadsheet and hope nobody skips the rules. Or
you could give it to a loom.

A loom is three declarations:

- **What comes in** — the kind of record it handles (an application)
- **The rules** — what must be true to move from one stage to the next
  (phone screen passed, panel approved, references checked)
- **What comes out** — the permanent record it produces (an offer letter,
  a rejection with reasons)

Everything between entry and exit — who's holding it, whether it timed out,
whether it got resubmitted — is the loom's own business. The rest of the
system only sees what enters and what leaves.

## Why you'd use it

A checklist works once. A loom works every time, mechanically, without
anyone having to remember the rules.

A pipeline breaks when you add a step — you have to wire it in, test the
wiring, make sure you didn't break the step before it. A loom doesn't
touch existing looms when you add a new one. It declares what it reads and
what it writes, and plugs in.

No loom trusts any other. If the interview loom says the candidate passed,
the offer loom still checks that the references came back. Every step
re-verifies.

## The weave

One loom gates one thing. Connect several and you have a weave.

A hiring weave: the application loom feeds the interview loom. The
interview loom feeds the offer loom. The offer loom produces the final
decision. Each runs independently. Each checks its own rules. If you add a
background check step, you deploy a new loom and point it between interview
and offer — nothing else changes.

The same pattern works for code (a dev loom feeds a CI loom feeds a
retrospective loom), for design (a proposal loom feeds a spec loom feeds a
dev loom), for experiments, for procurement, for anything with stages and
rules.

Looms find each other by declaring what they consume and what they produce.
The graph emerges from those declarations. No orchestrator. No pipeline
config.

## When a loom fails

Four things can fail, and each is answered differently. **Input** goes back
to the caller: the record is not accepted, and the response carries the
gate's own message. An **upstream** is retried: the cursor stays where it
was, so nothing is skipped and nothing is invented. A **local** failure
(the store) fails the step, and the transition is not
committed. A **construction** failure stops the process: a loom either
starts valid, or does not start.

Nothing fails quietly. There is no fifth answer that means "nothing
happened".

## Quick start

```bash
cargo test --workspace       # 91 tests, all passing
cargo clippy --workspace --all-targets -- -D warnings
cargo run --bin loom -- --loom dev --port 3000   # /.well-known/loom.json
```

## Run it yourself

Three looms on one machine do a piece of work from start to finish: `dev`
hands the work out and gates what comes back, `runner` has the work done,
and `ci` admits the result. Start each in its own terminal:

```bash
cargo run --bin loom -- --loom dev --port 3000 \
    --upstream http://localhost:3001 --upstream http://localhost:3002
cargo run --bin loom -- --loom ci --port 3001 --upstream http://localhost:3000
LOOM_AGENT='your-agent-command' cargo run --bin loom -- --loom runner --port 3002 \
    --upstream http://localhost:3000 --run work=scripts/work
```

Then post a work item to the dev loom:

```bash
curl -X POST http://localhost:3000/records -H 'content-type: application/json' -d '{
  "id": "wi-1", "type": "work-item", "schemaVersion": 1,
  "producedBy": "me", "producedAt": 1, "dependsOn": [],
  "record": {
    "id": "wi-1", "kind": "fix",
    "repository": "/path/to/your/repository.git",
    "base": "the commit to start from",
    "brief_path": "briefs/wi-1.md",
    "red_tests": ["./check"],
    "allowed_paths": ["src/"]
  }
}'
```

`curl http://localhost:3000/records/work-item` shows where it stands, and
`curl http://localhost:3000/records/candidate` shows the commit once the
work has passed the gate.

`--run work=scripts/work` tells the runner's host which command does the
work. [`scripts/work`](scripts/work) clones the repository, starts the
branch `work/<id>` from `base`, runs `LOOM_AGENT` in the checkout, commits
what it changed, runs each red test, and pushes the branch. It needs `git`
and `jq`, and the repository must be one you can push to.

The agent is whatever command you set `LOOM_AGENT` to. It is run with
`sh -c` in the checkout, with the brief's text on stdin and its path in
`$LOOM_BRIEF`; what it leaves changed is the work. Nothing is bundled and
nothing is assumed about it, so start with something free, a script of
your own. The dev loom's lease is one minute: work that takes longer is
not started a second time while it runs, and its result is taken when it
comes. If your agent can hang, give it a time limit of its own.

## How it is built

The engine is a table-driven state machine. Write a table of legal
transitions, each behind the rule that opens it, and connect an adapter
for storage and communication. Both are swappable. Each step the engine
tries each record that is due against its table and takes the one
transition whose rule passes; nothing else has to say what to try next.

That is the whole specification: the tables in `crates/server/src/domains/`
say what each loom allows, `crates/core/src/walk.rs` enforces it,
`crates/engine/src/step.rs` moves the records, and
`crates/server/src/weave.rs` is the host that serves any of them and
calls `step`. There is no other
document.
