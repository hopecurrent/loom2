# Issues

A draft that holds issues (decision 0025, point 10). An issue is posted to
`open`, waits there to be taken by `work`, and is `done` when `work` passes,
`failed` when it fails, and `stale` when nothing has taken it in seven days.

- `issues.json` — the draft.
- `threading.json` — the laptop host's threading. Its `work` stands in for
  whoever takes an issue: it hands the issue back as it came, and fails one
  that says `"wontfix":true`. It ends at once, so here no issue goes
  stale.

From the root of the repository:

```sh
cargo run --bin loom -- --host examples/issues/threading.json
```

Post an issue, post one that will fail, and see where each is held:

```sh
curl -X POST localhost:3000/records -H 'content-type: application/json' -H 'Idempotency-Key: "issue-1"' -d '{"title":"The login page is slow"}'
curl -X POST localhost:3000/records -H 'content-type: application/json' -H 'Idempotency-Key: "issue-2"' -d '{"title":"Make it purple","wontfix":true}'
curl localhost:3000/held
```

The body is the issue itself: any JSON object. `Idempotency-Key` is the
post's own ID, a string in double quotes: sent again with the same key, a
post is answered as it was the first time and no second issue is held. It
may be left out, and then every post is a new issue.

The first two answer `{"id":"1"}` and `{"id":"2"}`, the IDs the loom gave
them. The last answers the first issue in `done` and the second in `failed`.
