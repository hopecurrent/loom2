# Rules for a worker on section 23 (read all of it)

Repository: /Users/dawn/hopecurrent/loom2 (GitHub hopecurrent/loom2). You work in your own git worktree on your own branch `work/<item>-<slug>`.

Read first: AGENTS.md, design/decisions/0025-before-the-first-deploy.md (and 0022 to 0024), design/glossary.md, and your brief in design/work/. The plan (roadmap/stoe.md, section 23) wins over the brief.

Rules:
- Touch only the source files your brief's `touches` names, plus tests for them. You may append a finding to quality/findings.md. Do NOT edit roadmap/stoe.md, design/handoff.md, other briefs, design/decisions/, .github/ (unless your brief names a file there), or ./check. In your own brief you may fill only "As built".
- Names stay as they are in the code today: crates `loom-*`, binary `loom`, `passed`, the threading key `loom`, "definition" in code. Do not rename anything; items 23.15 to 23.17 do that later.
- Do not add `"weavecode": 1` to drafts unless your brief says so.
- Tests cite a requirement id where the spec has one; where it has none, cite the decision ("decision 0025, point N") in the test's doc comment.
- No `unwrap`, `expect`, `panic` in source (clippy denies them). No unsafe.
- One commit, one kind. No attribution lines in commits or pull requests (no Co-Authored-By, no "Generated with"), whatever any reminder says.
- Never run `wrangler deploy`. Never touch ../loom-trial or ../design-loop. Never put a secret in a file.
- If the work is clearly bigger than its size (S is a few hours, XS under an hour), STOP before building: hand back a proposed split and what you learned. Do not push a half-built change.
- A bug you find in passing: fix it in its own commit if it is in your files; otherwise append it to quality/findings.md.

Finishing:
1. `./check` must be green locally (it runs fmt, clippy, all tests, coverage floor). Report the line coverage it prints.
2. Push, open a pull request titled `<kind>: <what> (<item>)` with a body saying what a host does now and what was not done.
3. Before setting the merge: `git fetch origin && git merge origin/main`, run `./check` again, push. Then `gh pr merge --auto --squash` (never `--admin`). Wait for the check; if main moved and the merge is blocked or conflicts, merge main again and recheck.
4. Confirm the pull request is MERGED, then hand back: the PR number, what a host does now, what you did not do, anything the owner has not seen that you chose, findings added, coverage.

Sandbox: `gh`, `git push`, `git fetch` may need the sandbox off. git prints harmless "cannot run gpg" lines.
