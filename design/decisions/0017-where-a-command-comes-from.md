# 0017 — Where an effect's command comes from

Date: 2026-12-08. Decided by the owner. Adds to decisions 0015 and 0016.
Supersedes part of decisions 0012 (point 4) and 0015. Point 3 is superseded by decision 0018.

## Decision

1. **An effect's command is found in three places, the first that has one:**
   1. the host document, when it names a command for the effect;
   2. the definition, when the run carries its command:

      ```rust
      .go("checking").run("check", ["green", "red"]).sh("./check")
      ```

   3. the file with the effect's name in the `leaves` folder beside the
      definition: `leaves/check` runs for `run("check", ...)`.

   Only that folder is looked in, never the machine's own command path.
2. **A host document is not needed to run a command.** It is for where
   things are: upstreams, the entry state each source's records arrive in,
   the port, the data file, who to notify. A loom with no upstreams is a
   definition, and perhaps a folder of commands.
3. **A command's exit status picks its result when it prints none.** Status
   0 is the first result in the run's list, 1 the second, and so on. A status
   with no result in the list is the host's `failed`. A command that prints a
   record names its result as decision 0016 says.
4. **A definition is data, with or without commands in it, and it is not
   made safe by leaving them out.** A host runs every definition it is given
   the same way. There is no rule that treats a definition differently by
   where it came from.

## Why

The owner on the host document's leaf section: "kinda question it though
b/c of the extra plumbing". The definition said `run("check")` and the host
document said the command was `ci/check`, which is the same thing twice. A
folder of commands named for their effects is the convention git's hooks
folder uses. A command written in the definition makes one file a whole
working loom, which is the lowest way in.

On safety, the owner: "definition is still data. it's not more dangerous
like this. it was dangerous before too. you shouldn't run looms you don't
trust. the only safety we had before is the adversary would have had to
guess your hostfile." A definition could already run any command a host had
bound, with records of its choosing.

## Consequences

- `./check` is a whole leaf: pass is the first result, fail the second, a
  crash is `failed`.
- A definition with a shell command in it runs only where those tools are.
  That is its author's choice; the other two places remain for a definition
  meant to travel.
- On a Worker the `leaves` folder and the shell are the image's.
- Do not run a loom you do not trust. The README says so.
