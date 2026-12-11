# 0036 — A leaf may be a request; a deploy checks and goes back; a sto watches the others

Date: 2026-12-11. Decided by the owner, in two parts. The owner agreed
to what is under "Agreed in the session" as it was said. Of what is
under "Chosen by the writer", shown as a list of open points and asked
to agree or change each, the owner said: "don't care - pick something
good. you're good enough." So those points are the writer's choice, made
on the owner's word, and the owner may change any of them. Adds to
decisions 0015, 0017, 0025, 0029 and 0031.

## Context

The owner, 2026-12-11, on site reliability for every weave: "immediately
needs are deployment scripts and health checks".

Read from the tree on 2026-12-11:

- `scripts/deploy` (item 23.18) checks its variables and the place's
  secrets, deploys, and asks `GET /health` until the weave's SHA-256 is
  the one it sent. It asks nothing after that, and it cannot put back
  what ran before.
- A leaf is a command (decision 0015). On a laptop it is a process, or a
  container of the weave's image. On a Worker it is a container started
  for that one command (`design/hosts.md`).
- A threading already names an address with headers, each a string or
  `{ "env": "NAME" }`, for an adapter (decisions 0025 and 0031). No leaf
  may be an address.
- A weave already says when to ask again (`after`), may come back round
  (decision 0005), and reads what a `query` brought back in a guard,
  beside a field of the record (`cue/weavecode.cue`, `#Sides`).
- `GET /health` replies `status`, `releaseId`, `version` and `weave`,
  the weave's name and SHA-256 (`crates/host/src/serve.rs`).
- Nothing watches a deployed sto.

## Agreed in the session

The owner's words, each on 2026-12-11.

1. **Whether a deploy worked is three questions, asked in order.** Did
   it arrive: the place serves the weave that was sent. Did it start: it
   answers and says it is running. Is it doing its job: a record posted
   through the front door ends where it should. The owner: "these are
   good."

2. **A change is not done when it is deployed.** It is checked, and what
   ran before is put back when a check fails. The owner, of the list
   that said so: "ok. so there's a workflow around shipping".

3. **A deploy refuses before it starts what would only fail after.**
   The owner, of commands that are present and secrets that can be read:
   "yah".

4. **Health is a weave.** A sto asks each thing it watches, on the
   weave's own timer, and tells the owner when one stays down. The
   owner: "timed health check for a weave? doesn't the 'health' weave
   allow that to be configured?"

5. **The health sto does not run where what it watches runs.** The
   owner: "yep. just a worker most likely then."

6. **A weave does not need a container.** The owner: "a weave doesn't
   need a container. we could also have a typescript back-end that
   doesn't do commands, just http in/out". Asked whether this is a kind
   of leaf every host carries out, and not a second host in another
   language, the owner went on from it ("ok. we can run rust code in a
   worker? cool.").

7. **What every weave can use lives in Stoe.** The owner: "i kinda want
   everything that can be re-used for each weave inside stoe". A weave's
   repository holds the weave, its commands, its tools and its test
   records.

## Chosen by the writer

8. **A threading's leaf is a command or a request.** A leaf with a `url`
   is a request:

   ```json
   "leaves": {
     "tell": {
       "url": { "env": "TELL_URL" },
       "headers": { "Authorization": { "env": "TELL_KEY" } },
       "limit": "10s"
     }
   }
   ```

   - `url` and `headers` are read as an adapter's are: a string, or
     `{ "env": "NAME" }`. A host never says an address or a header it
     read from a variable (decision 0031).
   - `method` is `"POST"`, or `"GET"`; `"POST"` when left out. A `POST`
     carries the record as JSON, as a command is handed it on its
     standard input. A `GET` carries no body.
   - An answer of 200 to 299 is the command completed, and its body is
     what the command printed: what `take` replaces the record with, and
     what `query` hands the ways out. Any other answer is the command
     failed. No answer within the leaf's `limit` is the command failed,
     as a command at its limit is. A redirect is not followed: it is an
     answer that is not 200 to 299.
   - The record's log (decision 0024) keeps the answer's status where it
     keeps a command's exit status, and the end of the body, to
     `log_keep`, where it keeps the stderr.
   - `body`, when written, is any JSON value, and is sent in place of
     the record. It is for an address that asks for a body of its own
     shape. A `GET` with a `body` is refused.
   - A leaf with both `command` and `url` is refused when the threading
     is read.
   - The events are the two a command has, `started` and `ended`.

9. **A request has one address, for now.** The owner, 2026-12-11, of a
   table of addresses a record would name one from: "maybe. up to
   health. not your problem. just one for now". A leaf's `url` is a
   string or `{ "env": "NAME" }` and nothing else. The health sto
   watches one thing. See "Not decided here".

10. **No place needs a container for a request.** The laptop makes the
    request itself, also when the threading names an `image`. A Worker
    makes it itself, with its own `fetch`, and starts no container. A
    Worker whose weave has only requests names no container in its
    `wrangler.jsonc`.

11. **The health weave is one of Stoe's examples**, `examples/health`,
    with a threading for a Worker. One record, `{ "watch": "<name>" }`,
    for the one thing watched. It asks the thing's `GET /health` every
    five minutes. One failure is asked again after a minute before
    anyone is told. It tells once when a thing goes down and once when
    it is back. Both leaves are requests.

12. **The timed check asks only whether the thing answers and says
    `pass`.** It does not ask which weave is served. See "Not decided
    here".

13. **`scripts/deploy` asks all three questions, and goes back.** It
    stays the one way in (decisions 0027 and 0029). In order:
    - before: it asks the place's `GET /held` and refuses a weave that
      has no state a held record is in;
    - before: it notes what the place runs now;
    - after the weave it sent is served: it posts each record under the
      directory's `after-deploy/<state>/` and waits until each is held
      in `<state>`;
    - when a check after the deploy fails: it deploys what it noted, and
      asks `/health` for that;
    - when all hold: it posts `{ "watch": "<name>" }` to the health sto,
      when it is told where that is.

14. **The records posted after a deploy are ordinary records.** They are
    kept, as proof the deploy was checked. A weave whose commands cost
    money or send something has none until it has a record that ends
    without either.

15. **`tell-down` and `tell-back` each write a comment on one GitHub
    issue that stays open.** The design loop already tells the owner of
    its stuck records in a GitHub issue (its brief 35), so this adds no
    new place to look. Each is a request to the issue's comments
    address, held in a variable, with a `body` of its own:
    `{ "body": "down" }` and `{ "body": "back" }`, worded for a person.
    The whole history of a thing is then one issue, and nothing has to
    be closed. GitHub sends no notice to an account of its own comment,
    so the token is not the owner's own.

## Not decided here

- **Watching more than one thing.** A leaf has one address, so one
  health sto watches one thing. How a record would say which address is
  asked is the health weave's to settle when a second thing is watched,
  and no address is to be written in a record (decision 0031).

- **A mark on a record** that says it is a test: set at the post,
  carried to what the record produces, left out of what is counted. The
  owner: "marked records as in records i just delete or ignore later".
  Put off until a count needs it.
- **Which weave a watched thing should serve.** A held record cannot be
  told its thing was deployed again, so a record that expected a SHA-256
  would say "down" after every deploy. The deploy asks that question;
  the timed check does not.
- **Asking the third question on a timer.** A record posted every five
  minutes is 288 a day in each sto watched. The count is small; the
  question is only the weaves whose commands cost or send.
- **A weave that deploys weaves.** The owner: "a weave for deploying
  weaves is good." `scripts/deploy` is grown first: each step in point
  13 is one state later, with a part of the script as its command.
- **Shipping to a part first.** Fly.io runs one machine with the volume,
  so there is nothing to split there.
- **Test records that take every way out, and a stand-in for each
  command**, as a thing Stoe hands every weave. Agreed in the session
  and not planned here.
- **Workflows in Stoe's `.github/` that only weaves call.** The owner:
  "these workflows are for the weavs". Decisions 0027 and 0029 keep
  Stoe's own `.github/` untouched; a decision of its own would say this
  is allowed.

## Consequences

- Plan section 29.
- Decision 0015's "a leaf is a command" gains "or a request". The
  glossary's row for **leaf** says so once 29.1 to 29.3 are on `main`
  (item 29.9).
- `cue/threading.cue` and `schema/threading.schema.json` gain the leaf's
  new keys.
- `scripts/deploy` needs the sto's token in its environment, to ask
  `/held` and to post. Today it only checks that the place has one. The
  value is never an argument of a command it runs or prints, as now.
- The design loop weave is the first thing watched: its brief 42.
