# 0022 — The names: Stoelzl, a loom, a weave, a draft, weavecode

Date: 2026-12-10. Decided by the owner. Supersedes the names in decisions
0003, 0019 and 0020: what "loom", "definition", "loomcode" and "weave"
mean. What those decisions say the language does is not changed.

The owner wanted a new name for the project: another project in use is
called clickhouse-loom. The owner then asked what the words of the craft
mean. A loom is a machine. A weave is the pattern the threads cross in,
not the cloth. A draft is the written plan a weaver follows.

## Decision

1. **The project is Stoelzl.** The owner: "stoelzl is the project name".
   It is named for Gunta Stölzl (1897 to 1983), who led the weaving
   workshop at the Bauhaus. It is written `stoelzl` wherever plain letters
   are needed.

2. **The loom is the binary.** The owner: "so the loom is the binary." A
   loom is the program that runs. The project's name and the binary's name
   are not the same word, and need not be.

3. **A weave is what is written, a file of it is a draft, and the language
   is weavecode.** The owner: "the weave is what we write in loomcode.
   those are called drafts. the drafting language is called weavecode."

4. **The deployment is the threading.** The owner: "the deployment is the
   threading."

5. **Dressing is the act of deploying.** The owner: "dressing - the act of
   deploying,etc. not really a specific technical thing, maybe helper
   scripts, adapters."

6. **Warp, weft and shuttle are not used.** The owner: "warp/weft no, not
   applicable"; "shuttle - nothing applicable".

## Read without asking

- **"Definition" gives way to "draft"**, and "loomcode" to "weavecode".
  What decisions 0019 to 0021 say of a definition and of loomcode is said
  of a draft and of weavecode. Those files keep their names: a decision is
  not rewritten.
- **The host document is a threading**: the file that says, for one host,
  the draft, the port, where the records are kept and what each command
  is. The owner said the deployment is the threading, and did not say this
  of the file.
- **"Weave" no longer means looms chained together.** Nothing chains them
  since decision 0019.
- **"Host" stands**: what a loom runs as on one machine.
- **"Envelope" is not a word of the project.** The owner, the same day:
  "not a part of loomcode, not sure why it's in the glossary."

## Not decided

- Whether the binary is still typed `loom`.
- The names of the Rust crates and of the repository. They are `loom-*`
  and `loom2` today.

## Consequences

- The glossary says these words from today. The code, the plan, the
  briefs, the README and the spec still say the old ones. One sweep
  changes them, and it is not done.
- The org's glossary rule says a word that changes in the glossary
  changes in the code and the docs the same day. This decision breaks it
  until the sweep is done.

## How the words sit against the craft

The owner asked to be corrected where the craft says otherwise.

- A loom is a machine, a weave is the pattern the threads cross in, and a
  draft is the written plan. These are used as the craft uses them.
- "Weavecode" is the project's own word. The craft calls it draft
  notation.
- In the craft the threading is one part of a draft: which thread goes
  through which part of the loom. Here it is kept out of the draft on
  purpose, so that one draft may be threaded on a laptop and on
  Cloudflare. The word is used for the setup of one loom for one draft,
  which is the same idea, written in a different place.
- Dressing the loom is the craft's word for the whole setup before
  weaving. It is used as the craft uses it.
